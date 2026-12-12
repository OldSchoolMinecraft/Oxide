//! The Dogs screen, which the Pets screen's Dog square opens: the dogs come by the hundred,
//! too many for the row under the grid.
//!
//! On the left are the pack's breeds by name, a screen's worth at a time: the wheel and the
//! two arrows beside the list go through them. A click on a breed chooses its first skin.
//! Under the list are the chosen breed's skins, each drawn as its own model, to click the
//! one wanted; and on the right the chosen dog, turning under its name. Only the chosen
//! breed's skins are drawn at once, for each is a model with a texture layer of its own and
//! there are few of those.

use super::{PREVIEW_SIZE, Showcase, TURN, WIDTH, add, edge, fit, inside, model};
use crate::{
    hud::Builder,
    pet::{Pet, dog::Breed},
};
use glam::Quat;
use web_time::Instant;

/// A breed's line in the list, and how wide the list is.
const ROW: f32 = 11.;
const LIST: f32 = 150.;
/// An arrow's square beside the list.
const ARROW: f32 = 14.;
/// A skin's square under the list, and the space between two.
const TILE: f32 = 24.;
const GAP: f32 = 2.;
/// The fewest and the most breeds the list shows at once.
const ROWS: (usize, usize) = (6, 16);

/// Where the screen's parts are, in GUI pixels, on a screen `w` by `h`.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    left: f32,
    top: f32,
    /// How many breeds the list shows at once.
    pub rows: usize,
}

impl Layout {
    pub fn new(w: f32, h: f32) -> Self {
        // The title, the list, the skins under it and Done.
        let around = 14. + 4. + TILE + 6. + 20.;
        let rows = (((h - around - 8.) / ROW).floor() as usize).clamp(ROWS.0, ROWS.1);
        let height = around + rows as f32 * ROW;
        Self {
            left: (w / 2.).floor() - WIDTH / 2.,
            top: ((h - height) / 2.).floor().max(2.),
            rows,
        }
    }

    /// The middle of the screen's width, and the title's line.
    pub fn title(&self) -> [f32; 2] {
        [self.left + WIDTH / 2., self.top]
    }

    /// The list's height.
    fn list(&self) -> f32 {
        self.rows as f32 * ROW
    }

    /// The `row`th line of the list, counted from the first one shown.
    pub fn row(&self, row: usize) -> [f32; 4] {
        [self.left, self.top + 14. + row as f32 * ROW, LIST, ROW]
    }

    /// The arrow that goes back through the list (`up`) or on through it, beside its top or
    /// its bottom.
    pub fn arrow(&self, up: bool) -> [f32; 4] {
        let y = if up {
            self.top + 14.
        } else {
            self.top + 14. + self.list() - ARROW
        };
        [self.left + LIST + 2., y, ARROW, ARROW]
    }

    /// The chosen dog's picture, beside the list and as tall as it.
    pub fn preview(&self) -> [f32; 4] {
        let x = self.left + LIST + ARROW + 6.;
        [x, self.top + 14., self.left + WIDTH - x, self.list()]
    }

    /// The square of the `index`th of the chosen breed's skins, under the list.
    pub fn skin(&self, index: usize) -> [f32; 4] {
        [
            self.left + index as f32 * (TILE + GAP),
            self.top + 14. + self.list() + 4.,
            TILE,
            TILE,
        ]
    }

    /// How many skins the row under the list has room for.
    pub fn skins(&self) -> usize {
        ((WIDTH + GAP) / (TILE + GAP)) as usize
    }

    pub fn done(&self) -> [f32; 4] {
        [
            self.left + WIDTH / 2. - 100.,
            self.top + 14. + self.list() + 4. + TILE + 6.,
            200.,
            20.,
        ]
    }

    /// The furthest the list of `count` breeds scrolls: its last line at the list's foot.
    pub fn most(&self, count: usize) -> usize {
        count.saturating_sub(self.rows)
    }

    /// `scroll` moved as little as has the `breed`th line among those shown.
    pub fn showing(&self, scroll: usize, breed: usize, count: usize) -> usize {
        let scroll = scroll.min(breed).max((breed + 1).saturating_sub(self.rows));
        scroll.min(self.most(count))
    }

    /// The breed whose line the pointer is on, with the list scrolled `scroll` lines.
    pub fn breed_at(&self, p: [f32; 2], scroll: usize, count: usize) -> Option<usize> {
        (0..self.rows)
            .find(|&row| inside(p, self.row(row)))
            .map(|row| row + scroll.min(self.most(count)))
            .filter(|breed| *breed < count)
    }

    /// Which of the chosen breed's `count` skins the pointer is on.
    pub fn skin_at(&self, p: [f32; 2], count: usize) -> Option<usize> {
        (0..count.min(self.skins())).find(|&index| inside(p, self.skin(index)))
    }

    /// The arrow the pointer is on: true for the one that goes back.
    pub fn arrow_at(&self, p: [f32; 2]) -> Option<bool> {
        [true, false]
            .into_iter()
            .find(|up| inside(p, self.arrow(*up)))
    }
}

/// The breed a pet is of, among `breeds`: none for a pet that is no dog of theirs.
pub fn breed_of(breeds: &[Breed], pet: Pet) -> Option<usize> {
    let Pet::Dog(skin) = pet else {
        return None;
    };
    breeds.iter().position(|breed| breed.skins.contains(&skin))
}

/// What a click at `p` chooses, with `chosen` the pet there is now: a breed's line its
/// first skin, or the chosen one where that is of the breed already, and a square under the
/// list that skin of the chosen breed.
pub fn pet_at(
    layout: &Layout,
    breeds: &[Breed],
    chosen: Pet,
    scroll: usize,
    p: [f32; 2],
) -> Option<Pet> {
    let of = breed_of(breeds, chosen);
    if let Some(breed) = layout.breed_at(p, scroll, breeds.len()) {
        return Some(if of == Some(breed) {
            chosen
        } else {
            Pet::Dog(*breeds[breed].skins.first()?)
        });
    }
    let skins = &breeds[of?].skins;
    layout
        .skin_at(p, skins.len())
        .map(|index| Pet::Dog(skins[index]))
}

/// `text` as much of it as is no wider than `width`, with two dots where it was cut.
fn fitted(b: &Builder<'_>, text: &str, width: f32) -> String {
    if b.width(text) <= width {
        return text.to_owned();
    }
    let mut cut = text.to_owned();
    while !cut.is_empty() && b.width(&format!("{cut}..")) > width {
        cut.pop();
    }
    format!("{}..", cut.trim_end())
}

/// What the screen draws under its Done button: the title, the breeds, the chosen breed's
/// skins and the chosen dog.
pub fn draw(
    b: &mut Builder<'_>,
    layout: &Layout,
    showcase: &Showcase,
    breeds: &[Breed],
    (pet, young): (Pet, bool),
    scroll: usize,
    mouse: [f32; 2],
) {
    let now = Instant::now();
    let [middle, top] = layout.title();
    b.center("Dogs", middle, top, [1.; 3]);
    let of = breed_of(breeds, pet);
    let scroll = scroll.min(layout.most(breeds.len()));
    // The breeds: the chosen one's line is lit, and the pointer's edged.
    let [x, y, w, _] = layout.row(0);
    b.alpha([x, y, w, layout.rows as f32 * ROW], [0.; 3], 0.45);
    for row in 0..layout.rows {
        let Some(breed) = breeds.get(row + scroll) else {
            break;
        };
        let rect = layout.row(row);
        let [x, y, w, h] = rect;
        let chosen = of == Some(row + scroll);
        if chosen {
            b.alpha(rect, [1.; 3], 0.25);
        } else if inside(mouse, rect) {
            b.alpha(rect, [1.; 3], 0.1);
        }
        // How many skins it has, at the line's end, where it has more than one.
        let count = if breed.skins.len() > 1 {
            breed.skins.len().to_string()
        } else {
            String::new()
        };
        let room = w - 6. - b.width(&count) - if count.is_empty() { 0. } else { 4. };
        let color = if chosen { [1.; 3] } else { [0.8; 3] };
        b.text(
            &fitted(b, breed.name, room),
            x + 3.,
            y + (h - 8.) / 2.,
            color,
        );
        b.text(
            &count,
            x + w - 3. - b.width(&count),
            y + (h - 8.) / 2.,
            [0.5; 3],
        );
    }
    // The arrows, lit where there is further to go their way.
    for (up, mark) in [(true, "^"), (false, "v")] {
        let rect = layout.arrow(up);
        let [x, y, w, h] = rect;
        let further = if up {
            scroll > 0
        } else {
            scroll < layout.most(breeds.len())
        };
        b.alpha(rect, [0.; 3], 0.45);
        let lit = further && inside(mouse, rect);
        edge(b, rect, if lit { [0.75; 3] } else { [0.25; 3] });
        let color = if further { [0.88; 3] } else { [0.3; 3] };
        b.center(mark, x + w / 2., y + (h - 8.) / 2., color);
    }
    // Every dog is seen from the same side, as every pet is on the Pets screen.
    let side = Quat::from_rotation_x(14_f32.to_radians()) * Quat::from_rotation_y(-0.65);
    showcase.with(now, |entities, open| {
        // The chosen breed's skins.
        let skins = of.map_or(&[][..], |breed| &breeds[breed].skins[..]);
        for (index, skin) in skins.iter().take(layout.skins()).enumerate() {
            let rect = layout.skin(index);
            let [x, y, w, h] = rect;
            let shown = Pet::Dog(*skin);
            b.alpha(rect, [0.; 3], if shown == pet { 0.7 } else { 0.45 });
            match model(entities, shown, false, side, now) {
                Some(mesh) => fit(b, mesh, [x + 2., y + 2., w - 4., h - 4.]),
                // Its texture waits for a layer: its number holds its place.
                None => b.center(
                    &(index + 1).to_string(),
                    x + w / 2.,
                    y + h / 2. - 4.,
                    [0.5; 3],
                ),
            }
            let color = if shown == pet {
                [1.; 3]
            } else if inside(mouse, rect) {
                [0.75; 3]
            } else {
                [0.25; 3]
            };
            edge(b, rect, color);
        }
        // The chosen dog, turning, over its name.
        let rect = layout.preview();
        let [x, y, w, h] = rect;
        b.alpha(rect, [0.; 3], 0.45);
        edge(b, rect, [0.25; 3]);
        if of.is_none() {
            b.center("No dog", x + w / 2., y + h / 2. - 4., [0.63; 3]);
            return;
        }
        let turn =
            Quat::from_rotation_x(12_f32.to_radians()) * Quat::from_rotation_y(-0.65 + open * TURN);
        if let Some(mesh) = model(entities, pet, young, turn, now) {
            add(b, mesh, [x + w / 2., y + h - 26.], PREVIEW_SIZE);
        }
        let label = fitted(b, pet.label(), w - 6.);
        if young {
            b.center("Young", x + w / 2., y + h - 22., [0.88; 3]);
        }
        b.center(&label, x + w / 2., y + h - 12., [0.88; 3]);
    });
}

/// The note beside the pointer, over everything else: the skin its square is of, or a
/// breed's name in full where its line cut it short.
pub fn draw_note(
    b: &mut Builder<'_>,
    layout: &Layout,
    breeds: &[Breed],
    chosen: Pet,
    scroll: usize,
    mouse: [f32; 2],
    size: [f32; 2],
) {
    let skin = breed_of(breeds, chosen).and_then(|breed| {
        let skins = &breeds[breed].skins;
        Some(Pet::Dog(skins[layout.skin_at(mouse, skins.len())?]).label())
    });
    let breed = || {
        let breed = breeds.get(layout.breed_at(mouse, scroll, breeds.len())?)?;
        (b.width(breed.name) > LIST - 20.).then_some(breed.name)
    };
    let Some(line) = skin.or_else(breed) else {
        return;
    };
    crate::tooltip::draw(b, &[line], mouse.map(|v| v as i32), size.map(|v| v as i32));
}

#[cfg(test)]
mod tests;
