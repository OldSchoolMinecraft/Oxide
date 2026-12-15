//! Raytraced audio: what the blocks between and around a sound and the listener do to it.
//!
//! Three things are worked out, all by walking lines through the block grid:
//! - the blocks on the straight line from the listener to the sound muffle it, each by its
//!   material and by how much of it the line passes through (`Blocks::muffling`);
//! - where that line is blocked, the open way round is looked for, through air from cell to
//!   cell (`Paths`): a sound comes by it less muffled the less it has to turn, and from the
//!   side the way opens to. It is searched for, not left to rays: few rays ever find a
//!   doorway, and a sound must not come and go with them;
//! - rays sent out from the listener and thrown back by what they hit measure the space the
//!   listener is in, how far its walls are and how much they throw back, which is how long
//!   and how loud it rings (`Probe`, `Room`).
//!
//! Nothing here plays anything: `acoustic_filter` does to the samples what `Heard` says.
//! Original to Oxide; Beta has none of it, so it is off unless chosen on Oxide Settings.
use crate::{
    block::*,
    chunk::{CHUNK_HEIGHT, Chunk},
    geometry::BoundingBox,
    terrain::Terrain,
};
use glam::{DVec3, IVec3};
use std::{cmp::Reverse, collections::BinaryHeap, sync::OnceLock};

/// A low-pass corner at or above this is no filter at all.
pub const OPEN: f32 = 20_000.;
/// However much is in the way, what is left of a sound keeps this much of its range.
const DULLEST: f32 = 300.;
/// Rays the listener sends out, evenly over the sphere.
pub const RAYS: usize = 32;
/// How many times each is thrown back before it is dropped.
const BOUNCES: usize = 4;
/// How far a ray goes without hitting anything before it counts as gone into the open.
const REACH: f64 = 48.;
/// Rays walked again each time the listener's surroundings are asked after; the rest keep
/// what they found, so the whole set is fresh every eighth call.
const RAYS_A_CALL: usize = 4;
/// Muffling past this leaves nothing to hear, so a line is walked no further.
const SILENT: f32 = 5.;
/// How far apart a sound and the listener may be for a way round to be looked for, how far
/// to the side of the two it may go, and how many cells are looked at before giving up.
const PATH_RANGE: f64 = 32.;
const PATH_MARGIN: i32 = 6;
const PATH_CELLS: usize = 1200;
/// Muffling that shuts the way from one cell to the next: leaves and water do not, glass does.
const SHUT: f32 = 0.25;
/// A line with less than this in its way is clear.
const CLEAR: f32 = 0.05;
const STEPS: [IVec3; 6] = [
    IVec3::X,
    IVec3::NEG_X,
    IVec3::Y,
    IVec3::NEG_Y,
    IVec3::Z,
    IVec3::NEG_Z,
];

/// What a block does to sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Material {
    /// How much a block of it muffles a sound passing through it. Stone is 1.
    pub absorption: f32,
    /// The share of a sound that it throws back: what a room made of it rings with.
    pub reflection: f32,
    /// It fills its cell, so its shape need not be looked up.
    cube: bool,
}

pub fn material(id: u8) -> Material {
    static TABLE: OnceLock<[Material; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|id| describe(id as u8)))[usize::from(id)]
}

fn liquid(id: u8) -> bool {
    matches!(id, WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL)
}

fn describe(id: u8) -> Material {
    let Some(block) = crate::registry::block(id) else {
        return Material::default();
    };
    // What cannot be walked into cannot be heard through either: flowers, torches, rails.
    let shaped = (0..16).any(|meta| crate::shapes::collision(IVec3::ZERO, id, meta).len() > 0);
    if !shaped && !liquid(id) {
        return Material::default();
    }
    let (absorption, reflection) = match id {
        // Sound carries well in water; it is the surface that stops it (`Probe::hear`).
        WATER_MOVING | WATER_STILL => (0.08, 0.),
        LAVA_MOVING | LAVA_STILL => (0.3, 0.),
        GLASS => (0.45, 0.9),
        ICE => (0.6, 0.85),
        GLOWSTONE => (0.5, 0.8),
        BEDROCK | OBSIDIAN => (1.6, 0.9),
        GOLD_BLOCK | IRON_BLOCK | DIAMOND_BLOCK => (1.3, 0.95),
        NETHERRACK => (0.9, 0.7),
        SANDSTONE => (1., 0.75),
        // A cage of bars.
        SPAWNER => (0.2, 0.4),
        // Thin, but shut they are what keeps a room's sound in.
        WOOD_DOOR | TRAPDOOR => (1.4, 0.6),
        IRON_DOOR => (2., 0.9),
        // Mostly gaps.
        FENCE => (0.1, 0.),
        LADDER => (0.05, 0.),
        NOTE_BLOCK | JUKEBOX => (0.7, 0.65),
        BOOKSHELF => (1.1, 0.35),
        BED => (1.2, 0.2),
        GRASS => (0.9, 0.4),
        LEAVES => (0.15, 0.15),
        SPONGE => (1.8, 0.05),
        TNT => (0.8, 0.5),
        CLAY => (0.9, 0.7),
        WOOL => (1.8, 0.1),
        SNOW => (0.6, 0.15),
        SNOW_BLOCK => (1.2, 0.15),
        CACTUS => (0.5, 0.3),
        CAKE => (0.3, 0.2),
        // The rest by what they sound like underfoot.
        _ => match block.sound.as_str() {
            "step.wood" => (0.7, 0.65),
            "step.grass" => (0.9, 0.4),
            "step.gravel" => (0.9, 0.45),
            "step.sand" => (0.9, 0.35),
            "step.cloth" => (1.8, 0.1),
            _ => (1., 0.85),
        },
    };
    Material {
        absorption,
        reflection,
        cube: liquid(id) || block.opaque || matches!(id, GLASS | ICE | LEAVES | SPAWNER),
    }
}

/// How much `length` blocks of a material muffle: something for going in at all, so that a
/// door counts, and the rest by the length. A whole block of stone comes to 1.
fn loss(material: Material, length: f64) -> f32 {
    let length = length as f32;
    material.absorption * (0.4 * (1. - (-length / 0.15).exp()) + 0.6 * length)
}

/// What is left of a sound after `muffling`: 1 is all of it.
fn openness(muffling: f32) -> f32 {
    (-muffling).exp()
}

/// The terrain's blocks, remembering the chunk last read: a ray stays in one for many cells.
struct Blocks<'a> {
    terrain: &'a Terrain,
    key: (i32, i32),
    chunk: Option<&'a Chunk>,
}

impl<'a> Blocks<'a> {
    fn new(terrain: &'a Terrain) -> Self {
        Self {
            terrain,
            key: (i32::MIN, i32::MIN),
            chunk: None,
        }
    }

    fn at(&mut self, cell: IVec3) -> (u8, u8) {
        if !(0..CHUNK_HEIGHT as i32).contains(&cell.y) {
            return (AIR, 0);
        }
        let key = (cell.x >> 4, cell.z >> 4);
        if key != self.key {
            self.key = key;
            self.chunk = self.terrain.chunks.get(&key).map(|chunk| &**chunk);
        }
        self.chunk.map_or((AIR, 0), |chunk| chunk.get_block(cell))
    }

    /// How much the blocks on the line from `from` to `to` muffle a sound, stopping once it
    /// is past `SILENT`. The cells the two ends are in do not count: a block's own sound is
    /// at its middle, and the listener's head may be in water.
    fn muffling(&mut self, from: DVec3, to: DVec3) -> f32 {
        let offset = to - from;
        let length = offset.length();
        if length < 1e-6 {
            return 0.;
        }
        let direction = offset / length;
        let ends = [from.floor().as_ivec3(), to.floor().as_ivec3()];
        let mut total = 0.;
        walk(from, direction, length, |cell, enter, exit, _| {
            if ends.contains(&cell) {
                return true;
            }
            let (id, meta) = self.at(cell);
            if id == AIR {
                return true;
            }
            let material = material(id);
            if material.absorption == 0. {
                return true;
            }
            let inside = if material.cube {
                exit - enter
            } else {
                crate::shapes::collision(cell, id, meta)
                    .filter_map(|bounds| span(from, direction, bounds))
                    .map(|(near, far, _)| (far.min(exit) - near.max(enter)).max(0.))
                    .sum()
            };
            if inside > 0. {
                total += loss(material, inside);
            }
            total < SILENT
        });
        total
    }

    /// How much a sound loses going from the middle of `cell` to the middle of the next one
    /// by `step`. Two lines are tried, a quarter of a block to either side of the middles,
    /// and the better one counts: sound gets over a slab and past an open door. The cells
    /// in `free` are not in the way, as in `muffling`.
    fn passage(&mut self, cell: IVec3, step: IVec3, free: [IVec3; 2]) -> f32 {
        let cells = [cell, cell + step];
        let states = cells.map(|cell| {
            if free.contains(&cell) {
                (AIR, 0)
            } else {
                self.at(cell)
            }
        });
        let materials = states.map(|state| material(state.0));
        if materials.iter().all(|material| material.absorption == 0.) {
            return 0.;
        }
        if materials
            .iter()
            .all(|material| material.cube || material.absorption == 0.)
        {
            return materials
                .iter()
                .filter(|material| material.absorption > 0.)
                .map(|material| loss(*material, 0.5))
                .sum();
        }
        let direction = step.as_dvec3();
        let aside = (DVec3::ONE - direction.abs()) * 0.25;
        let mut least = f32::INFINITY;
        for aside in [aside, -aside] {
            let from = cell.as_dvec3() + 0.5 + aside;
            let mut total = 0.;
            for (index, material) in materials.into_iter().enumerate() {
                if material.absorption == 0. {
                    continue;
                }
                // The half of the line that is in this cell.
                let (enter, exit) = [(0., 0.5), (0.5, 1.)][index];
                let inside = if material.cube {
                    0.5
                } else {
                    crate::shapes::collision(cells[index], states[index].0, states[index].1)
                        .filter_map(|bounds| span(from, direction, bounds))
                        .map(|(near, far, _)| (far.min(exit) - near.max(enter)).max(0.))
                        .sum()
                };
                if inside > 0. {
                    total += loss(material, inside);
                }
            }
            least = least.min(total);
        }
        least
    }

    /// The first thing a ray from `from` meets that throws sound back: how far off, which
    /// axis its face is across, and what it is made of. `None` is the open.
    fn first_hit(&mut self, from: DVec3, direction: DVec3) -> Option<(f64, usize, Material)> {
        let start = from.floor().as_ivec3();
        let mut hit = None;
        walk(from, direction, REACH, |cell, enter, exit, axis| {
            // Out of the world, and going further out.
            if (cell.y >= CHUNK_HEIGHT as i32 && direction.y >= 0.)
                || (cell.y < 0 && direction.y <= 0.)
            {
                return false;
            }
            if cell == start {
                return true;
            }
            let (id, meta) = self.at(cell);
            if id == AIR {
                return true;
            }
            let material = material(id);
            if material.reflection == 0. {
                return true;
            }
            if material.cube {
                hit = Some((enter, axis, material));
                return false;
            }
            for bounds in crate::shapes::collision(cell, id, meta) {
                let Some((near, far, face)) = span(from, direction, bounds) else {
                    continue;
                };
                // A shape that reaches out of its cell is met where the ray comes in.
                let (near, face) = if near < enter {
                    (enter, axis)
                } else {
                    (near, face)
                };
                if near <= exit && far > enter && hit.is_none_or(|(nearest, _, _)| near < nearest) {
                    hit = Some((near, face, material));
                }
            }
            hit.is_none()
        });
        hit
    }
}

/// Calls `visit` for each cell a ray passes, in order: the cell, how far along the ray it is
/// entered and left, and the axis of the face it was entered by (that of the last step; the
/// first cell has none and gets 1). Stops at `length`, or when `visit` says so with `false`.
fn walk(
    origin: DVec3,
    direction: DVec3,
    length: f64,
    mut visit: impl FnMut(IVec3, f64, f64, usize) -> bool,
) {
    let mut cell = origin.floor().as_ivec3();
    let mut next = DVec3::INFINITY;
    let mut pace = DVec3::INFINITY;
    let mut step = IVec3::ZERO;
    for axis in 0..3 {
        let along = direction[axis];
        if along.abs() < 1e-12 {
            continue;
        }
        step[axis] = if along > 0. { 1 } else { -1 };
        let plane = f64::from(cell[axis]) + if along > 0. { 1. } else { 0. };
        next[axis] = (plane - origin[axis]) / along;
        pace[axis] = 1. / along.abs();
    }
    let (mut enter, mut entered) = (0., 1);
    loop {
        let axis = if next.x < next.y && next.x < next.z {
            0
        } else if next.y < next.z {
            1
        } else {
            2
        };
        if !visit(cell, enter, next[axis].min(length), entered) || next[axis] >= length {
            return;
        }
        enter = next[axis];
        entered = axis;
        cell[axis] += step[axis];
        next[axis] += pace[axis];
    }
}

/// Where along a ray it is inside a box, and the axis of the face it goes in by.
fn span(origin: DVec3, direction: DVec3, bounds: BoundingBox) -> Option<(f64, f64, usize)> {
    let (mut near, mut far, mut face) = (f64::NEG_INFINITY, f64::INFINITY, 1);
    for axis in 0..3 {
        let along = direction[axis];
        if along.abs() < 1e-12 {
            if origin[axis] < bounds.min[axis] || origin[axis] > bounds.max[axis] {
                return None;
            }
            continue;
        }
        let a = (bounds.min[axis] - origin[axis]) / along;
        let b = (bounds.max[axis] - origin[axis]) / along;
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        if a > near {
            near = a;
            face = axis;
        }
        far = far.min(b);
    }
    (near < far && far > 0.).then_some((near, far, face))
}

/// The directions the listener's rays set out in: a spiral that covers the sphere evenly,
/// the same every time, so that standing still nothing changes.
fn directions() -> &'static [DVec3; RAYS] {
    static DIRECTIONS: OnceLock<[DVec3; RAYS]> = OnceLock::new();
    DIRECTIONS.get_or_init(|| {
        let turn = std::f64::consts::PI * (3. - 5_f64.sqrt());
        std::array::from_fn(|index| {
            let y = 1. - (2 * index + 1) as f64 / RAYS as f64;
            let radius = (1. - y * y).sqrt();
            let angle = turn * index as f64;
            DVec3::new(angle.cos() * radius, y, angle.sin() * radius)
        })
    })
}

/// One of the listener's rays, as last walked.
#[derive(Clone, Copy, Default)]
struct Ray {
    /// The faces it was thrown back by.
    hits: usize,
    /// The sum of the lengths of its legs that ended on a face.
    travelled: f32,
    /// The sum of what those faces throw back.
    reflected: f32,
    /// It ended in the open.
    escaped: bool,
}

fn trace(blocks: &mut Blocks, origin: DVec3, index: usize) -> Ray {
    let mut ray = Ray::default();
    let (mut from, mut direction) = (origin, directions()[index]);
    let mut energy = 1_f32;
    for bounce in 0..BOUNCES {
        let Some((distance, axis, material)) = blocks.first_hit(from, direction) else {
            ray.escaped = true;
            break;
        };
        energy *= material.reflection;
        ray.hits += 1;
        ray.travelled += distance as f32;
        ray.reflected += material.reflection;
        if energy < 0.02 {
            break;
        }
        let mut normal = DVec3::ZERO;
        normal[axis] = -direction[axis].signum();
        // From just off the face, thrown back as a mirror would and then turned somewhat:
        // on flat faces square to one another a mirror alone would send every ray down the
        // same few lines.
        from += direction * distance + normal * 0.02;
        direction[axis] = -direction[axis];
        direction =
            (direction + directions()[(index * 5 + bounce * 11 + 3) % RAYS] * 0.5).normalize();
        if direction.dot(normal) < 0.1 {
            direction = (direction + normal * (0.2 - direction.dot(normal))).normalize();
        }
    }
    ray
}

/// The search for the open way from the listener to a sound, and what it keeps between one
/// search and the next so as not to ask for memory each time.
#[derive(Default)]
struct Paths {
    /// For each cell of the box searched: the search that last reached it, what the way to
    /// it cost, and the step (of `STEPS`) it was reached by.
    reached: Vec<u32>,
    cost: Vec<f32>,
    by: Vec<u8>,
    search: u32,
    /// Cells to look at next, the most promising first.
    open: BinaryHeap<(Reverse<u32>, u32)>,
    /// The way found, from the listener to the sound.
    route: Vec<DVec3>,
}

/// A way round, as `Paths::find` gives it.
struct Way {
    /// What is left of a sound that comes by it: 1 is all of it.
    open: f32,
    /// The first place it turns at, which is where it seems to come from.
    toward: DVec3,
}

impl Paths {
    /// The shortest way through open cells from `listener` to `source` (A* over the grid,
    /// in a box around the two), pulled straight where one of its cells can be seen from
    /// another. `None` if there is none short enough to be found.
    fn find(&mut self, blocks: &mut Blocks, listener: DVec3, source: DVec3) -> Option<Way> {
        let (start, goal) = (listener.floor().as_ivec3(), source.floor().as_ivec3());
        let through = self.search(blocks, start, goal)?;
        let last = self.route.len() - 1;
        self.route[last] = source;
        let (mut at, mut index) = (listener, 0);
        let (mut length, mut toward) = (0., source);
        while index < last {
            // The furthest cell of the way that this one has a clear line to.
            let next = (index + 2..=last)
                .rev()
                .find(|&far| blocks.muffling(at, self.route[far]) < CLEAR)
                .unwrap_or(index + 1);
            if index == 0 {
                toward = self.route[next];
            }
            length += at.distance(self.route[next]);
            (at, index) = (self.route[next], next);
        }
        // Less for every block further than the straight line, and for what leaves and
        // water there were to go through; never quite all of it.
        let further = (length - listener.distance(source)).max(0.) as f32;
        Some(Way {
            open: 0.9 * (-further / 8. - through).exp(),
            toward,
        })
    }

    /// Fills `route` with the middles of the cells from `start` to `goal`, and gives the
    /// muffling met on the way.
    fn search(&mut self, blocks: &mut Blocks, start: IVec3, goal: IVec3) -> Option<f32> {
        let low = (start.min(goal) - PATH_MARGIN).max(IVec3::new(i32::MIN, 0, i32::MIN));
        let high = (start.max(goal) + PATH_MARGIN).min(IVec3::new(
            i32::MAX,
            CHUNK_HEIGHT as i32 - 1,
            i32::MAX,
        ));
        let size = high - low + 1;
        if size.min_element() <= 0 {
            return None;
        }
        let cells = (size.x * size.y * size.z) as usize;
        if self.reached.len() < cells {
            self.reached.resize(cells, 0);
            self.cost.resize(cells, 0.);
            self.by.resize(cells, 0);
        }
        self.search = self.search.wrapping_add(1);
        if self.search == 0 {
            self.reached.fill(0);
            self.search = 1;
        }
        let index = |cell: IVec3| {
            let cell = cell - low;
            ((cell.x * size.y + cell.y) * size.z + cell.z) as usize
        };
        let cell = |index: usize| {
            let index = index as i32;
            low + IVec3::new(
                index / (size.y * size.z),
                index / size.z % size.y,
                index % size.z,
            )
        };
        // A step costs 1, so the steps still to go are the least a way can cost.
        let ahead = |cell: IVec3| (goal - cell).abs().element_sum() as f32;
        let rank = |cost: f32| Reverse((cost * 64.) as u32);
        self.open.clear();
        self.reached[index(start)] = self.search;
        self.cost[index(start)] = 0.;
        self.open.push((rank(ahead(start)), index(start) as u32));
        let mut looked = 0;
        while let Some((ranked, at)) = self.open.pop() {
            let at = at as usize;
            let (here, cost) = (cell(at), self.cost[at]);
            // A better way to this cell was found after this one was put by.
            if rank(cost + ahead(here)) > ranked {
                continue;
            }
            if here == goal {
                self.route.clear();
                let mut back = goal;
                while back != start {
                    self.route.push(back.as_dvec3() + 0.5);
                    back -= STEPS[usize::from(self.by[index(back)])];
                }
                self.route.push(start.as_dvec3() + 0.5);
                self.route.reverse();
                return Some((cost - (self.route.len() - 1) as f32) / 4.);
            }
            looked += 1;
            if looked > PATH_CELLS {
                return None;
            }
            for (way, step) in STEPS.into_iter().enumerate() {
                let next = here + step;
                if next.cmplt(low).any() || next.cmpgt(high).any() {
                    continue;
                }
                let lost = blocks.passage(here, step, [start, goal]);
                if lost >= SHUT {
                    continue;
                }
                // Going through leaves is a longer way than going through air.
                let cost = cost + 1. + 4. * lost;
                let to = index(next);
                if self.reached[to] == self.search && self.cost[to] <= cost {
                    continue;
                }
                self.reached[to] = self.search;
                self.cost[to] = cost;
                self.by[to] = way as u8;
                self.open.push((rank(cost + ahead(next)), to as u32));
            }
        }
        None
    }
}

/// The space the listener is in, as a reverb's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// How loud the ringing is beside the sound itself.
    pub wet: f32,
    /// Seconds for the ringing to fall by 60 dB.
    pub decay: f32,
    /// How big the space is, as a scale for the reverb's delays: 1 is walls some 12 blocks off.
    pub size: f32,
}

impl Room {
    pub const NONE: Self = Self {
        wet: 0.,
        decay: 0.1,
        size: 0.5,
    };
}

/// A sound as it reaches the listener.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// How loud what is in the way leaves it: 1 is untouched.
    pub gain: f32,
    /// The low-pass corner in Hz that muffles it; `OPEN` is none.
    pub cutoff: f32,
    /// Where it seems to come from: its own place, or toward where the way round to it opens.
    pub from: DVec3,
    /// How loud and how long the listener's space rings with it.
    pub wet: f32,
    pub decay: f32,
}

/// The listener: where it is, its rays and what they found.
pub struct Probe {
    listener: DVec3,
    rays: [Ray; RAYS],
    paths: Paths,
    /// The ray to walk next.
    turn: usize,
    traced: bool,
    /// The listener's head is in water or lava.
    submerged: bool,
    /// What the faces around throw back, the open counting as a face that throws back
    /// nothing; and how far off they are. Both eased, so the ringing does not jump.
    reflection: f32,
    free_path: f32,
}

impl Default for Probe {
    fn default() -> Self {
        Self {
            listener: DVec3::ZERO,
            rays: [Ray::default(); RAYS],
            paths: Paths::default(),
            turn: 0,
            traced: false,
            submerged: false,
            reflection: 0.,
            free_path: 1.,
        }
    }
}

impl Probe {
    /// Forgets the surroundings: the next `update` walks every ray.
    pub fn clear(&mut self) {
        self.traced = false;
    }

    /// Walks some of the rays again from where the listener now is; all of them the first
    /// time and after a jump. `seconds` is the time since the last call.
    pub fn update(&mut self, terrain: &Terrain, listener: DVec3, seconds: f32) {
        let mut blocks = Blocks::new(terrain);
        let all = !self.traced || listener.distance_squared(self.listener) > 36.;
        self.listener = listener;
        self.submerged = liquid(blocks.at(listener.floor().as_ivec3()).0);
        for _ in 0..if all { RAYS } else { RAYS_A_CALL } {
            self.rays[self.turn] = trace(&mut blocks, listener, self.turn);
            self.turn = (self.turn + 1) % RAYS;
        }
        let (mut hits, mut ends, mut travelled, mut reflected) = (0, 0, 0., 0.);
        for ray in &self.rays {
            hits += ray.hits;
            ends += usize::from(ray.escaped);
            travelled += ray.travelled;
            reflected += ray.reflected;
        }
        let reflection = reflected / (hits + ends).max(1) as f32;
        let free_path = if hits > 0 {
            travelled / hits as f32
        } else {
            REACH as f32
        };
        let ease = if all {
            1.
        } else {
            1. - (-seconds.max(0.) / 0.25).exp()
        };
        self.reflection += (reflection - self.reflection) * ease;
        self.free_path += (free_path - self.free_path) * ease;
        self.traced = true;
    }

    /// The listener's space as a reverb's settings: Eyring's reverberation time from the
    /// mean free path (a block is a metre), and louder the more the faces throw back.
    pub fn room(&self) -> Room {
        if !self.traced {
            return Room::NONE;
        }
        let reflection = self.reflection.clamp(0.01, 0.97);
        Room {
            wet: 0.4 * reflection.powf(1.5),
            decay: (0.04 * self.free_path / -reflection.ln()).clamp(0.05, 3.5),
            size: (self.free_path / 12.).clamp(0.2, 1.5),
        }
    }

    /// How a sound at `source` reaches the listener.
    pub fn hear(&mut self, terrain: &Terrain, source: DVec3) -> Heard {
        let mut blocks = Blocks::new(terrain);
        let listener = self.listener;
        let offset = source - listener;
        let distance = offset.length();
        let mut open = openness(blocks.muffling(listener, source));
        let mut from = source;
        if open < 0.9
            && distance > 0.5
            && distance < PATH_RANGE
            && let Some(way) = self.paths.find(&mut blocks, listener, source)
        {
            // Turned toward the way round by as much as it outdoes the straight line.
            let direction = offset / distance * f64::from(open * open)
                + (way.toward - listener).normalize_or_zero() * f64::from(way.open * way.open);
            if direction.length_squared() > 1e-12 {
                from = listener + direction.normalize() * distance;
            }
            open = open.max(way.open);
        }
        // The water's surface lets little through, either way.
        if self.submerged != liquid(blocks.at(source.floor().as_ivec3()).0) {
            open *= 0.5;
        }
        let mut gain = open.powf(0.6);
        let mut cutoff = if open >= 0.98 {
            OPEN
        } else {
            (OPEN * open.powf(2.5)).max(DULLEST)
        };
        if self.submerged {
            gain *= 0.8;
            cutoff = cutoff.min(1200.);
        }
        let room = self.room();
        Heard {
            gain,
            cutoff,
            from,
            // The ringing is the same wherever the sound is; the sound itself fades with
            // distance, so a far one is more ringing than sound.
            wet: room.wet * (0.6 + 0.4 * (distance as f32 / 12.).min(1.)),
            decay: room.decay,
        }
    }
}

#[cfg(test)]
mod tests;
