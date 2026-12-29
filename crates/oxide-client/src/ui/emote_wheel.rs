//! The emote wheel: held open by its key, steered by the mouse, and played on release. Each
//! slot shows its emote playing, and dragging one slot onto another rearranges the wheel.
//! Manage stays open for click-to-move organization, whole-page ordering and shortcuts.

use crate::{
    emote::{Library, Playing},
    hud::Builder,
    mesh::Mesh,
};
mod organizer;

use glam::Vec2;
use std::f32::consts::TAU;
use web_time::Instant;

/// Emotes on one page of the wheel; the mouse wheel turns the pages.
pub const SLOTS: usize = 8;
const INNER: f32 = 30.;
const OUTER: f32 = 104.;
/// How far the pointer travels from the middle, in GUI pixels.
const REACH: f32 = 84.;
/// Inside this the wheel picks nothing, so letting go there cancels.
const DEAD_ZONE: f32 = 18.;
/// GUI pixels to a block of a slot's player.
const PREVIEW: f32 = 19.;

/// The emotes on the wheel's first page when the player has not arranged it.
pub const DEFAULT_WHEEL: [&str; SLOTS] = [
    "wave",
    "clap",
    "dance",
    "sit",
    "facepalm",
    "shrug",
    "bow",
    "rat_dance",
];

/// Which emote sits in which slot, by clip id, a page of `SLOTS` at a time. The first page is
/// the wheel as it opens; the pages after it hold every other emote. A slot may be empty, and
/// may name a clip that is not loaded just now (its file is being edited, say): that slot
/// shows empty and takes the clip back when it returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    slots: Vec<Option<String>>,
}
impl Layout {
    /// From the saved list, where an empty name is an empty slot.
    pub fn from_saved(saved: &[String]) -> Self {
        let mut layout = Self {
            slots: saved
                .iter()
                .map(|id| (!id.is_empty()).then(|| id.clone()))
                .collect(),
        };
        layout.trim();
        layout
    }

    pub fn saved(&self) -> Vec<String> {
        self.slots
            .iter()
            .map(|slot| slot.clone().unwrap_or_default())
            .collect()
    }

    /// Gives every clip of the library a slot. A wheel nobody has arranged starts with the
    /// default emotes on its first page. Emotes new to the wheel go to the pages after the
    /// first, which stays as the player left it.
    pub fn sync(&mut self, library: &Library) {
        if self.slots.is_empty() {
            self.slots = DEFAULT_WHEEL
                .iter()
                .map(|id| library.find(id).map(|clip| clip.id.clone()))
                .collect();
        }
        for clip in &library.clips {
            if self.has(&clip.id) {
                continue;
            }
            if self.slots.len() < SLOTS {
                self.slots.resize(SLOTS, None);
            }
            match self.slots[SLOTS..].iter_mut().find(|slot| slot.is_none()) {
                Some(slot) => *slot = Some(clip.id.clone()),
                None => self.slots.push(Some(clip.id.clone())),
            }
        }
        self.trim();
    }

    /// Brings `to` to the first page in place of `from`, which takes the slot `to` had on a
    /// later page. Nothing changes if `from` is not on the first page or `to` already is.
    pub fn replace(&mut self, from: &str, to: &str) {
        let find = |slots: &[Option<String>], id: &str| {
            slots.iter().position(|slot| slot.as_deref() == Some(id))
        };
        let Some(at) = find(&self.slots, from).filter(|at| *at < SLOTS) else {
            return;
        };
        match find(&self.slots, to) {
            Some(other) if other < SLOTS => {}
            Some(other) => self.slots.swap(at, other),
            None => self.slots[at] = Some(to.to_owned()),
        }
    }

    fn trim(&mut self) {
        while self.slots.last().is_some_and(Option::is_none) {
            self.slots.pop();
        }
    }

    pub fn get(&self, slot: usize) -> Option<&str> {
        self.slots.get(slot)?.as_deref()
    }

    fn has(&self, id: &str) -> bool {
        self.slots.iter().flatten().any(|known| known == id)
    }

    /// Exchanges two slots, either of which may be empty or past the last page.
    fn swap(&mut self, a: usize, b: usize) {
        let needed = a.max(b) + 1;
        if self.slots.len() < needed {
            self.slots.resize(needed, None);
        }
        self.slots.swap(a, b);
        self.trim();
    }

    /// Moves a whole page, retaining the order and empty slots within every page.
    fn move_page(&mut self, from: usize, to: usize) {
        let pages = self.pages();
        if from >= pages || to >= pages || from == to {
            return;
        }
        self.slots.resize(pages * SLOTS, None);
        let page: Vec<_> = self.slots.drain(from * SLOTS..(from + 1) * SLOTS).collect();
        self.slots.splice(to * SLOTS..to * SLOTS, page);
        self.trim();
    }

    fn pages(&self) -> usize {
        self.slots.len().div_ceil(SLOTS).max(1)
    }
}

/// What letting go of the mouse button did.
#[derive(Debug, PartialEq, Eq)]
pub enum Released {
    Nothing,
    /// The pressed emote was let go where it was: play it.
    Play(String),
    /// An emote was dropped on another slot: the layout changed.
    Moved,
}

#[derive(Default)]
pub struct Wheel {
    pub open: bool,
    pointer: Vec2,
    page: usize,
    /// The slot the mouse button went down on, held to be dropped on another.
    grabbed: Option<usize>,
    /// When the wheel opened: its previews play from then.
    opened: Option<Instant>,
    organizer: Option<organizer::Organizer>,
    scroll_lines: f32,
    scroll_pixels: f64,
    scroll_at: Option<Instant>,
    scrolled_gesture: bool,
}
impl Wheel {
    pub fn open(&mut self, now: Instant) {
        self.open = true;
        self.pointer = Vec2::ZERO;
        self.grabbed = None;
        self.opened = Some(now);
        self.page = 0;
        self.organizer = None;
        self.scroll_lines = 0.;
        self.scroll_pixels = 0.;
        self.scroll_at = None;
        self.scrolled_gesture = false;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.grabbed = None;
        self.organizer = None;
    }

    /// Mouse movement in window pixels, at this GUI scale.
    pub fn moved(&mut self, dx: f64, dy: f64, scale: f32) {
        let point = self.pointer + Vec2::new(dx as f32, dy as f32) / scale.max(1.);
        self.pointer = if self.organizing() {
            point.clamp(Vec2::new(-152., -116.), Vec2::new(152., 116.))
        } else {
            point.clamp_length_max(REACH)
        };
    }

    /// The pages there are to turn to. While an emote is held there is an empty one after the
    /// last, to start a new page with it.
    fn pages(&self, layout: &Layout) -> usize {
        layout.pages()
            + usize::from(
                self.grabbed.is_some()
                    || self
                        .organizer
                        .as_ref()
                        .is_some_and(|o| o.selected.is_some()),
            )
    }

    /// Turns the page: scrolling down goes on, up goes back, round from either end.
    pub fn scroll(&mut self, steps: i32, layout: &Layout) {
        let pages = self.pages(layout) as i32;
        self.page = (self.page(layout) as i32 - steps).rem_euclid(pages) as usize;
    }

    /// Mouse notches retain their full count. Pixel input turns once per gesture, after a
    /// deliberate distance; a pause starts a fresh gesture. It never leaks into the hotbar.
    pub fn wheel_input(
        &mut self,
        delta: winit::event::MouseScrollDelta,
        layout: &Layout,
        now: Instant,
    ) {
        use winit::event::MouseScrollDelta;
        if self.organizer.as_ref().is_some_and(|o| o.binding.is_some()) {
            return;
        }
        match delta {
            MouseScrollDelta::LineDelta(_, y) => {
                self.scroll_lines += y;
                let steps = self.scroll_lines.trunc() as i32;
                self.scroll_lines -= steps as f32;
                self.scroll(steps, layout);
            }
            MouseScrollDelta::PixelDelta(p) => {
                let delta = if p.y.abs() >= p.x.abs() { p.y } else { p.x };
                if !delta.is_finite() || delta == 0. {
                    return;
                }
                if self
                    .scroll_at
                    .is_none_or(|at| now.duration_since(at).as_millis() > 250)
                {
                    self.scroll_pixels = 0.;
                    self.scrolled_gesture = false;
                }
                self.scroll_at = Some(now);
                if !self.scrolled_gesture {
                    if self.scroll_pixels.signum() != delta.signum() {
                        self.scroll_pixels = 0.;
                    }
                    self.scroll_pixels += delta;
                    if self.scroll_pixels.abs() >= 40. {
                        self.scroll(self.scroll_pixels.signum() as i32, layout);
                        self.scrolled_gesture = true;
                    }
                }
            }
        }
    }

    fn page(&self, layout: &Layout) -> usize {
        self.page.min(self.pages(layout) - 1)
    }

    /// The slot of the page the pointer is over, counted clockwise from the top.
    fn slot(&self) -> Option<usize> {
        if self.organizing() || self.control().is_some() || self.pointer.length() < DEAD_ZONE {
            return None;
        }
        let turn = self.pointer.x.atan2(-self.pointer.y) / TAU;
        Some((turn * SLOTS as f32).round().rem_euclid(SLOTS as f32) as usize)
    }

    /// The slot the pointer is over, among all the pages'.
    fn hovered(&self, layout: &Layout) -> Option<usize> {
        Some(self.page(layout) * SLOTS + self.slot()?)
    }

    /// The emote the pointer is over, by its id.
    pub fn selected<'a>(&self, layout: &'a Layout) -> Option<&'a str> {
        layout.get(self.hovered(layout)?)
    }

    fn control(&self) -> Option<i32> {
        let [x, y] = self.pointer.to_array();
        if (-10. ..=7.).contains(&y) {
            if (-29. ..=-15.).contains(&x) {
                return Some(-1);
            }
            if (15. ..=29.).contains(&x) {
                return Some(1);
            }
        }
        if (-25. ..=25.).contains(&x) && (15. ..=28.).contains(&y) {
            return Some(0);
        }
        None
    }

    /// The mouse button going down picks up the emote under the pointer.
    pub fn press(&mut self, layout: &Layout) {
        match self.control() {
            Some(-1) => {
                self.scroll(1, layout);
                return;
            }
            Some(1) => {
                self.scroll(-1, layout);
                return;
            }
            Some(_) => {
                self.organize();
                return;
            }
            None => {}
        }
        self.grabbed = self
            .hovered(layout)
            .filter(|&slot| layout.get(slot).is_some());
    }

    /// The mouse button coming up: on the slot it went down on that plays it, on another
    /// (of any page) it exchanges the two, and in the middle it leaves the emote where it was.
    pub fn release(&mut self, layout: &mut Layout) -> Released {
        // Found while the emote is still held, when there is a page more to be over.
        let hovered = self.hovered(layout);
        let page = self.page(layout);
        let Some(from) = self.grabbed.take() else {
            return Released::Nothing;
        };
        let released = match hovered {
            Some(to) if to == from => match layout.get(from) {
                Some(id) => Released::Play(id.to_owned()),
                None => Released::Nothing,
            },
            Some(to) => {
                layout.swap(from, to);
                Released::Moved
            }
            None => Released::Nothing,
        };
        self.page = page.min(layout.pages() - 1);
        released
    }

    pub fn dragging(&self) -> bool {
        self.grabbed.is_some()
    }

    /// Draws the wheel in the middle of a `w` by `h` GUI screen.
    pub fn build(
        &self,
        b: &mut Builder<'_>,
        (w, h): (f32, f32),
        layout: &Layout,
        library: &Library,
        look: Option<crate::player_appearance::Look>,
        now: Instant,
    ) {
        let center = Vec2::new((w / 2.).floor(), (h / 2.).floor());
        let pages = self.pages(layout);
        let page = self.page(layout);
        let hovered = self.hovered(layout);
        let point = |turn: f32, radius: f32| {
            let angle = turn * TAU;
            center + Vec2::new(angle.sin(), -angle.cos()) * radius
        };
        let slot_turn = 1. / SLOTS as f32;
        let clip = |slot: usize| layout.get(slot).and_then(|id| library.find(id));
        // The name of the emote pointed at, when its slot has no room for all of it.
        let mut cut_short = None;
        for slot in 0..SLOTS {
            let index = page * SLOTS + slot;
            let chosen = hovered == Some(index);
            let held = self.grabbed == Some(index);
            let filled = clip(index).is_some();
            // A held emote can be dropped on any slot, an empty one too.
            let (color, alpha) = if chosen && (filled || self.grabbed.is_some()) {
                ([1.; 3], 0.45)
            } else if filled {
                ([0.; 3], 0.55)
            } else {
                ([0.; 3], 0.25)
            };
            // Each slot is an arc of short straight pieces, with a gap to its neighbours.
            const PIECES: usize = 6;
            let (from, to) = (
                (slot as f32 - 0.5) * slot_turn + 0.004,
                (slot as f32 + 0.5) * slot_turn - 0.004,
            );
            for piece in 0..PIECES {
                let a = from + (to - from) * piece as f32 / PIECES as f32;
                let c = from + (to - from) * (piece + 1) as f32 / PIECES as f32;
                b.alpha_corners(
                    [
                        point(a, INNER),
                        point(c, INNER),
                        point(c, OUTER),
                        point(a, OUTER),
                    ]
                    .map(|corner| corner.to_array()),
                    color,
                    alpha,
                );
            }
            // The held emote travels with the pointer instead.
            if let Some(clip) = clip(index).filter(|_| !held) {
                let at = point(slot as f32 * slot_turn, (INNER + OUTER) / 2.);
                cut_short = self
                    .draw_emote(b, clip, at, chosen, look, now)
                    .or(cut_short);
            }
        }
        if let Some(clip) = self.grabbed.and_then(clip) {
            let at = center + self.pointer;
            cut_short = self.draw_emote(b, clip, at, true, look, now);
        }
        // Written in full over its neighbours, on a dark plate, and kept on the screen.
        if let Some((name, at)) = cut_short {
            let width = b.width(&name);
            let x = at.x.min(w - width / 2. - 3.).max(width / 2. + 3.).floor();
            b.alpha(
                [x - width / 2. - 3., at.y - 2., width + 5., 12.],
                [0.; 3],
                0.8,
            );
            b.center(&name, x, at.y, [1., 1., 0.63]);
        }
        // The middle says which page this is, in words and as a row of marks, one a page.
        if library.clips.is_empty() {
            b.center("No emotes", center.x, center.y - 4., [0.75; 3]);
        } else {
            b.center("Page", center.x, center.y - 23., [0.75; 3]);
            b.center(
                &format!("{}/{}", page + 1, pages),
                center.x,
                center.y - 4.,
                [1., 1., 0.63],
            );
            let shown = pages.min(9);
            let left = center.x - (shown as f32 * 6. - 2.) / 2.;
            for mark in 0..shown {
                let here = mark == page.min(shown - 1);
                let color = if here { [1., 1., 0.63] } else { [0.5; 3] };
                b.solid([left + mark as f32 * 6., center.y + 9., 4., 4.], color);
            }
        }
        for (label, x, y, width, action) in [
            ("<", -29., -10., 14., -1),
            (">", 15., -10., 14., 1),
            ("Manage", -25., 15., 50., 0),
        ] {
            let hot = self.control() == Some(action);
            b.solid(
                [center.x + x, center.y + y, width, 13.],
                if hot { [0.4; 3] } else { [0.18; 3] },
            );
            b.center(label, center.x + x + width / 2., center.y + y + 3., [1.; 3]);
        }
        let below = center.y + OUTER + 4.;
        if below + 9. <= h {
            let hint = if self.grabbed.is_some() {
                "Scroll / arrows: page. Let go on a slot"
            } else if pages > 1 {
                "Scroll / arrows: page. Manage: slots & keys"
            } else {
                "Drag to move. Manage: slots & keys"
            };
            b.center(hint, center.x, below, [0.63; 3]);
        }
        // A file that would not load, so its author sees why without leaving the game.
        if let Some(problem) = library.problems.first()
            && below + 20. <= h
        {
            let text = crate::hud::fit(problem, b, w - 8.);
            b.center(&text, center.x, below + 11., [1., 0.33, 0.33]);
        }
        if self.grabbed.is_none() {
            let pointer = center + self.pointer;
            b.solid([pointer.x - 1., pointer.y - 1., 3., 3.], [1.; 3]);
        }
    }

    /// One emote, playing, with its name under it, about `at`. The name of the `chosen` one
    /// that does not fit is left for the caller to write in full, and returned with its place.
    fn draw_emote(
        &self,
        b: &mut Builder<'_>,
        clip: &std::sync::Arc<crate::emote::Clip>,
        at: Vec2,
        chosen: bool,
        look: Option<crate::player_appearance::Look>,
        now: Instant,
    ) -> Option<(String, Vec2)> {
        let playing = Playing::preview(clip.clone(), self.opened.unwrap_or(now));
        let mut doll = crate::entity_mesh::emote_portrait(look, playing, now);
        doll.indices = far_to_near(&doll);
        let feet = at + Vec2::new(0., 9.);
        for vertex in &mut doll.vertices {
            let [x, y, z] = vertex.position;
            vertex.position = [
                (feet.x + x * PREVIEW) * b.scale,
                (feet.y - y * PREVIEW) * b.scale,
                z,
            ];
        }
        b.mesh.append(doll);
        let text = crate::hud::fit(&clip.name, b, 58.);
        if chosen && text != clip.name {
            return Some((clip.name.clone(), Vec2::new(at.x, feet.y + 2.)));
        }
        let color = if chosen { [1., 1., 0.63] } else { [1.; 3] };
        b.center(&text, at.x, feet.y + 2., color);
        None
    }
}

/// The HUD has no depth buffer: the faces turned toward the viewer, the farthest first. A bent
/// limb's faces are not a box's six, so they are ordered one by one, by their middles.
fn far_to_near(doll: &Mesh) -> Vec<u32> {
    let point = |i: u32| glam::Vec3::from_array(doll.vertices[i as usize].position);
    let mut quads: Vec<(f32, &[u32; 6])> = doll
        .indices
        .as_chunks::<6>()
        .0
        .iter()
        .filter(|q| {
            (point(q[1]) - point(q[0]))
                .cross(point(q[2]) - point(q[0]))
                .z
                > 0.
        })
        .map(|q| (q.iter().map(|&i| point(i).z).sum::<f32>(), q))
        .collect();
    quads.sort_by(|a, b| a.0.total_cmp(&b.0));
    quads.into_iter().flat_map(|(_, q)| *q).collect()
}

#[cfg(test)]
mod tests;
