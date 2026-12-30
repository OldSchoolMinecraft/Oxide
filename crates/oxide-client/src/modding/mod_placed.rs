//! What a mod has standing in the world (`oxide.render.place`): things it puts down once and
//! the game goes on drawing, with no call into the mod for a frame of it. Shapes are kept on
//! the graphics card and drawn as instances, their gliding and the working of their parts
//! done in the vertex shader; items, boxes and lines, which are few or face the camera, are
//! made into the frame's own list. Nothing is made anew or uploaded while nothing changes.

use std::{
    ops::Range,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};

use super::{
    mod_events::{HostView, WorldView},
    mod_ui::{self, Image, Material, Source},
    mod_world::{Look, Pass, WorldList},
};
use crate::inventory::ItemStack;

/// The things a mod may have standing at once.
pub const MAX_PLACED: usize = 65_536;
/// The quads one shape may have, and all of a mod's shapes together.
pub const MAX_SHAPE_QUADS: usize = 4_096;
pub const MAX_QUADS: usize = 65_536;
/// The places a part's track may name.
pub const TRACK: usize = 4;
/// The instances' places are counted from an anchor, and their times from an epoch, that
/// keep both small enough for the card's numbers: how far either may get.
const ANCHOR_REACH: f64 = 256.;
const EPOCH_REACH: f64 = 512.;

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A corner of a shape, in blocks from its middle.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ShapeVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// The place on its image at phase 1, where `uv` is that at 0.
    pub uv_goal: [f32; 2],
    /// The least and most phase its part shows at.
    pub shown: [f32; 2],
    /// Where its part is at each of the track's phases: the phase, then how far along each
    /// axis. The last is repeated where there are fewer.
    pub track: [[f32; 4]; TRACK],
}

/// One thing of a shape, as the card reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Instance {
    /// Where it glides from, from the anchor, and when it set out, from the epoch.
    pub from: [f32; 4],
    /// Where to, and how much of the way it goes a second; 0 when it is there.
    pub to: [f32; 4],
    /// Its phase in the same way: from, to, when, how much a second.
    pub phase: [f32; 4],
    pub color: [u8; 4],
    /// The way its up points, by the protocol's order of sides.
    pub facing: u32,
}

/// A shape as a mod holds it: its quads count against the mod's until neither its script nor
/// anything standing has it, though the frame last drawn may have its geometry a while yet.
#[derive(Debug)]
pub struct Shape {
    geometry: Arc<Geometry>,
    /// The quads of all the mod's shapes there are, this one's among them.
    tally: Arc<AtomicUsize>,
}

impl std::ops::Deref for Shape {
    type Target = Geometry;
    fn deref(&self) -> &Geometry {
        &self.geometry
    }
}

/// A shape's corners, and the stretch of its indices each image is on.
#[derive(Debug)]
pub struct Geometry {
    pub id: u64,
    pub vertices: Vec<ShapeVertex>,
    pub indices: Vec<u32>,
    pub parts: Vec<(Material, Range<u32>)>,
}

impl Drop for Shape {
    fn drop(&mut self) {
        self.tally
            .fetch_sub(self.vertices.len() / 4, Ordering::Relaxed);
    }
}

/// Four corners, each its place and that on the image.
pub type Quad = [([f32; 3], [f32; 2]); 4];

/// A part of a shape as a script gives it: quads on one image that move together.
#[derive(Clone, Debug)]
pub struct Part {
    pub image: Option<Image>,
    pub quads: Vec<Quad>,
    /// The same quads as they are at phase 1, where `quads` are as at 0; empty if they keep
    /// their form.
    pub goals: Vec<Quad>,
    pub shown: [f32; 2],
    pub track: Vec<[f32; 4]>,
}

/// What stands there.
#[derive(Clone, Debug)]
pub enum What {
    Shape(Arc<Shape>),
    Item(ItemStack),
    /// A box of one picture, once a block along each side; of a plain colour with none.
    Box(Option<Image>),
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    Fixed(f32),
    /// As bright as a block at the place, or at the block named, would be.
    World(Option<[i32; 3]>),
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub what: What,
    /// A place, or a box's or line's two corners.
    pub from: [f64; 6],
    pub to: [f64; 6],
    /// When it set out and how long it takes; 0 seconds when it is there.
    pub moved: (f64, f64),
    pub phase: [f32; 2],
    pub phased: (f64, f64),
    pub rgb: u32,
    pub alpha: f32,
    pub through: bool,
    pub light: Light,
    /// Lines and edges: how wide.
    pub width: f32,
    pub edges: bool,
    /// Items: how many blocks across.
    pub size: f32,
    pub facing: u8,
    /// How far from the player along each axis it is still drawn.
    pub reach: Option<f64>,
    pub shown: bool,
    /// Within reach when last looked at, and how bright it was there.
    near: bool,
    bright: f32,
}

impl Placed {
    pub fn new(what: What, at: [f64; 6]) -> Self {
        Self {
            what,
            from: at,
            to: at,
            moved: (0., 0.),
            phase: [0.; 2],
            phased: (0., 0.),
            rgb: 0xFFFFFF,
            alpha: 1.,
            through: false,
            light: Light::Fixed(1.),
            width: 0.03,
            edges: false,
            size: 0.25,
            facing: 1,
            reach: None,
            shown: true,
            near: false,
            bright: 1.,
        }
    }

    fn look(&self) -> Look {
        let light = match self.light {
            Light::Fixed(light) => light,
            Light::World(_) => self.bright,
        };
        Look {
            rgb: lit(self.rgb, light),
            alpha: self.alpha,
            through: self.through,
        }
    }

    /// Its corners as far as it has glided.
    fn at(&self, now: f64) -> [f64; 6] {
        let (start, seconds) = self.moved;
        if seconds <= 0. {
            return self.to;
        }
        let part = ((now - start) / seconds).clamp(0., 1.);
        std::array::from_fn(|axis| self.from[axis] + (self.to[axis] - self.from[axis]) * part)
    }
}

/// A colour under a light from 0 to 1.
pub fn lit(rgb: u32, light: f32) -> u32 {
    let dim = |shift: u32| ((rgb >> shift & 255) as f32 * light) as u32;
    dim(16) << 16 | dim(8) << 8 | dim(0)
}

/// The things of one shape in one pass, as a stretch of the instances.
#[derive(Clone, Debug)]
pub struct Group {
    pub shape: Arc<Geometry>,
    pub pass: Pass,
    pub instances: Range<u32>,
}

/// The shapes a mod has standing, as the card is given them: again only when `version` is
/// another.
#[derive(Clone, Debug, Default)]
pub struct Standing {
    pub version: u64,
    pub groups: Vec<Group>,
    pub instances: Vec<Instance>,
}

/// `Standing` in one frame: its anchor from the eye, and the time since its epoch.
#[derive(Clone, Debug)]
pub struct Seen {
    pub standing: Arc<Standing>,
    pub anchor: [f32; 3],
    pub clock: f32,
}

#[derive(Debug, Default)]
struct Slot {
    generation: u32,
    placed: Option<Placed>,
}

/// The name of a thing placed: a slot, and which of the things it has held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name {
    slot: u32,
    generation: u32,
}

/// All a mod has standing in the world.
#[derive(Debug, Default)]
pub struct Things {
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// The quads of the shapes there are.
    quads: Arc<AtomicUsize>,
    /// Something about a shape's thing changed since `standing` was made.
    changed: bool,
    /// Something about any of them did since they were last looked at.
    stale: bool,
    standing: Arc<Standing>,
    anchor: DVec3,
    epoch: f64,
    /// The slots of those not drawn as instances, that are shown and within reach.
    listed: Vec<u32>,
    /// What the light and the reach were last worked out from.
    feet: Option<DVec3>,
    world: Weak<WorldView>,
    dark: (u8, i8, u8),
    /// How many are lit by the world: while there are any, the game keeps it in view.
    world_lit: usize,
}

impl Things {
    /// Makes a shape of parts. `None` when the mod's shapes would have too many quads.
    pub fn shape(&self, parts: &[Part]) -> Option<Arc<Shape>> {
        let count: usize = parts.iter().map(|part| part.quads.len()).sum();
        let held = self.quads.fetch_add(count, Ordering::Relaxed);
        let mut shape = Geometry {
            id: next_id(),
            vertices: Vec::with_capacity(count * 4),
            indices: Vec::with_capacity(count * 6),
            parts: Vec::new(),
        };
        if held + count > MAX_QUADS {
            self.quads.fetch_sub(count, Ordering::Relaxed);
            return None;
        }
        for part in parts {
            let material = Material {
                source: part
                    .image
                    .map_or(Source::White, |image| Source::Texture(image.texture)),
                linear: part.image.is_some_and(|image| image.filter.linear()),
                mask: None,
            };
            let mut track = [[0.; 4]; TRACK];
            for (at, key) in track.iter_mut().enumerate() {
                if let Some(held) = part.track.get(at).or(part.track.last()) {
                    *key = *held;
                }
            }
            let start = shape.indices.len() as u32;
            for (at, quad) in part.quads.iter().enumerate() {
                let base = shape.vertices.len() as u32;
                let goal = part.goals.get(at);
                shape.vertices.extend((0..4).map(|corner| {
                    let (position, uv) = quad[corner];
                    let (mut track, mut uv_goal) = (track, uv);
                    if let Some(goal) = goal {
                        // Each corner goes its own way to where it ends.
                        let (end, uv) = goal[corner];
                        let way = Vec3::from_array(end) - Vec3::from_array(position);
                        track = [[1., way.x, way.y, way.z]; TRACK];
                        track[0] = [0.; 4];
                        uv_goal = uv;
                    }
                    ShapeVertex {
                        position,
                        uv,
                        uv_goal,
                        shown: part.shown,
                        track,
                    }
                }));
                shape
                    .indices
                    .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
            let end = shape.indices.len() as u32;
            match shape.parts.last_mut() {
                Some((last, range)) if *last == material => range.end = end,
                _ => shape.parts.push((material, start..end)),
            }
        }
        Some(Arc::new(Shape {
            geometry: Arc::new(shape),
            tally: self.quads.clone(),
        }))
    }

    pub fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the brightness of the world's blocks is asked after.
    pub fn reads_world(&self) -> bool {
        self.world_lit > 0
    }

    /// Puts a thing down. `None` when the mod has as many as it may.
    pub fn place(&mut self, mut placed: Placed) -> Option<Name> {
        if self.len() >= MAX_PLACED {
            return None;
        }
        self.world_lit += usize::from(matches!(placed.light, Light::World(_)));
        placed.near = false;
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot::default());
            self.slots.len() as u32 - 1
        });
        let held = &mut self.slots[slot as usize];
        let shape = matches!(placed.what, What::Shape(_));
        held.placed = Some(placed);
        let generation = held.generation;
        self.stale(shape);
        Some(Name { slot, generation })
    }

    /// Everything is looked at again before the next frame, and a shape's thing sent again.
    fn stale(&mut self, shape: bool) {
        self.changed |= shape;
        self.stale = true;
    }

    pub fn get(&self, name: Name) -> Option<&Placed> {
        let slot = self.slots.get(name.slot as usize)?;
        slot.placed
            .as_ref()
            .filter(|_| slot.generation == name.generation)
    }

    /// Changes a thing. False if it was taken away.
    pub fn change(&mut self, name: Name, change: impl FnOnce(&mut Placed)) -> bool {
        let Some(slot) = (self.slots.get_mut(name.slot as usize))
            .filter(|slot| slot.generation == name.generation)
        else {
            return false;
        };
        let Some(placed) = &mut slot.placed else {
            return false;
        };
        let world = matches!(placed.light, Light::World(_));
        change(placed);
        self.world_lit += usize::from(matches!(placed.light, Light::World(_)));
        self.world_lit -= usize::from(world);
        let shape = matches!(placed.what, What::Shape(_));
        self.stale(shape);
        true
    }

    pub fn remove(&mut self, name: Name) -> bool {
        let Some(slot) = (self.slots.get_mut(name.slot as usize))
            .filter(|slot| slot.generation == name.generation)
        else {
            return false;
        };
        let Some(placed) = slot.placed.take() else {
            return false;
        };
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(name.slot);
        self.world_lit -= usize::from(matches!(placed.light, Light::World(_)));
        self.stale(matches!(placed.what, What::Shape(_)));
        true
    }

    /// Before a frame: which things are within reach and how bright each is, where the
    /// player, the world's light or the things themselves are not what they were; and the
    /// instances made again if any of that changed them.
    pub fn look(&mut self, view: &HostView, eye: DVec3) {
        if self.is_empty() && self.standing.groups.is_empty() {
            return;
        }
        let feet = DVec3::from_array(view.player.position);
        // The world is filled in anew when any of it has changed. The last one's place in
        // memory is kept from being given to another by the hold on it.
        let world = view.blocks.as_ref().map_or(std::ptr::null(), Arc::as_ptr);
        let same = if view.blocks.is_some() {
            std::ptr::eq(world, self.world.as_ptr())
        } else {
            self.world.ptr_eq(&Weak::new())
        };
        // The Brightness setting is in it: things follow it as the terrain does.
        let dark = (
            view.darkness,
            view.player.dimension,
            crate::lighting::display_gamma(),
        );
        let relit = self.world_lit > 0 && (!same || dark != self.dark);
        let drifted = (eye - self.anchor).abs().max_element() > ANCHOR_REACH
            || (view.now - self.epoch).abs() > EPOCH_REACH;
        let relight = relit || std::mem::take(&mut self.stale);
        if self.feet != Some(feet) || relight {
            self.feet = Some(feet);
            self.world = view.blocks.as_ref().map_or_else(Weak::new, Arc::downgrade);
            self.dark = dark;
            self.listed.clear();
            for (at, slot) in self.slots.iter_mut().enumerate() {
                let Some(placed) = &mut slot.placed else {
                    continue;
                };
                let near = placed.shown
                    && placed.reach.is_none_or(|reach| {
                        // Of a box or a line, its nearest place.
                        let spans = matches!(placed.what, What::Box(_) | What::Line);
                        (0..3).all(|axis| {
                            let (a, b) = (
                                placed.to[axis],
                                placed.to[if spans { axis + 3 } else { axis }],
                            );
                            (feet[axis].clamp(a.min(b), a.max(b)) - feet[axis]).abs() < reach
                        })
                    });
                let mut bright = placed.bright;
                if near
                    && (relight || !placed.near)
                    && let Light::World(lit_at) = placed.light
                {
                    let [x, y, z] = lit_at.unwrap_or_else(|| {
                        [0, 1, 2].map(|axis: usize| placed.to[axis].floor() as i32)
                    });
                    // As `oxide.world.brightness` has it, and 1 where nothing is loaded.
                    bright = (view.blocks.as_ref())
                        .and_then(|blocks| blocks.light(x, y, z))
                        .map_or(1., |(block, sky)| {
                            crate::lighting::display_brightness(
                                block.max(sky.saturating_sub(view.darkness)),
                                view.player.dimension,
                            )
                        });
                }
                let shape = matches!(placed.what, What::Shape(_));
                self.changed |= shape && (near != placed.near || near && bright != placed.bright);
                (placed.near, placed.bright) = (near, bright);
                if near && !shape {
                    self.listed.push(at as u32);
                }
            }
        }
        if self.changed || drifted && !self.standing.groups.is_empty() {
            self.changed = false;
            if drifted {
                self.anchor = eye.floor();
                self.epoch = view.now;
            }
            self.stand();
        }
    }

    /// Makes the instances again.
    fn stand(&mut self) {
        let mut order: Vec<(Pass, u64, u32)> = (self.slots.iter().enumerate())
            .filter_map(|(at, slot)| {
                let placed = slot.placed.as_ref().filter(|placed| placed.near)?;
                let What::Shape(shape) = &placed.what else {
                    return None;
                };
                Some((placed.look().pass(), shape.id, at as u32))
            })
            .collect();
        order.sort_unstable();
        let mut standing = Standing {
            version: next_id(),
            groups: Vec::new(),
            instances: Vec::with_capacity(order.len()),
        };
        let rate = |(start, seconds): (f64, f64)| {
            if seconds > 0. {
                ((start - self.epoch) as f32, (1. / seconds) as f32)
            } else {
                (0., 0.)
            }
        };
        for (pass, id, at) in order {
            let Some(placed) = &self.slots[at as usize].placed else {
                continue;
            };
            let What::Shape(shape) = &placed.what else {
                continue;
            };
            let place = |at: &[f64; 6]| (DVec3::new(at[0], at[1], at[2]) - self.anchor).as_vec3();
            let (from, to) = (place(&placed.from), place(&placed.to));
            let (start, speed) = rate(placed.moved);
            let (turned, turning) = rate(placed.phased);
            let look = placed.look();
            let next = standing.instances.len() as u32;
            standing.instances.push(Instance {
                from: from.extend(start).to_array(),
                to: to.extend(speed).to_array(),
                phase: [placed.phase[0], placed.phase[1], turned, turning],
                color: mod_ui::color(look.rgb, look.alpha),
                facing: u32::from(placed.facing),
            });
            match standing.groups.last_mut() {
                Some(group) if group.shape.id == id && group.pass == pass => {
                    group.instances.end = next + 1;
                }
                _ => standing.groups.push(Group {
                    shape: shape.geometry.clone(),
                    pass,
                    instances: next..next + 1,
                }),
            }
        }
        self.standing = Arc::new(standing);
    }

    /// The shapes standing, for a frame seen from `eye` at `now`; `None` with none in reach.
    pub fn seen(&self, eye: DVec3, now: f64) -> Option<Seen> {
        (!self.standing.groups.is_empty()).then(|| Seen {
            standing: self.standing.clone(),
            anchor: (self.anchor - eye).as_vec3().to_array(),
            clock: (now - self.epoch) as f32,
        })
    }

    /// The items, boxes and lines standing, into this frame's list.
    pub fn list(&self, now: f64, list: &mut WorldList) {
        for &slot in &self.listed {
            let Some(placed) = &self.slots[slot as usize].placed else {
                continue;
            };
            let at = placed.at(now);
            let (a, b) = (
                DVec3::new(at[0], at[1], at[2]),
                DVec3::new(at[3], at[4], at[5]),
            );
            let look = placed.look();
            match &placed.what {
                What::Shape(_) => {}
                What::Item(stack) => list.item(*stack, a, placed.size, look),
                What::Line => list.line(a, b, placed.width, look),
                What::Box(None) => list.cuboid(a, b, placed.edges.then_some(placed.width), look),
                What::Box(Some(image)) => list.tiled(*image, a.min(b), a.max(b), look),
            }
        }
    }
}

/// How far a part of a track is along at `phase`, as the shader has it.
#[cfg(test)]
pub fn along(track: &[[f32; 4]; TRACK], phase: f32) -> Vec3 {
    let place = |key: [f32; 4]| Vec3::new(key[1], key[2], key[3]);
    if phase <= track[0][0] {
        return place(track[0]);
    }
    for pair in track.windows(2) {
        if phase <= pair[1][0] {
            let part = (phase - pair[0][0]) / (pair[1][0] - pair[0][0]).max(1e-6);
            return place(pair[0]).lerp(place(pair[1]), part);
        }
    }
    place(track[TRACK - 1])
}

#[cfg(test)]
mod tests;
