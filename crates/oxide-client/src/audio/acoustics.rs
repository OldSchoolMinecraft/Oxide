//! Raytraced audio: what the blocks between and around a sound and the listener do to it.
//!
//! Three things are worked out, all by walking lines through the block grid:
//! - the blocks on the straight line from the listener to the sound muffle it, each by its
//!   material and by how much of it the line passes through (`Blocks::muffling`);
//! - where that line is blocked, the open way round is looked for, through air from cell to
//!   cell (`Paths`): a sound comes by it less muffled the less it has to turn, and from the
//!   side the way opens to. It is searched for, not left to rays: few rays ever find a
//!   doorway, and a sound must not come and go with them;
//! - rays sent out from the listener and thrown back by what they hit find how the space
//!   around rings, and how it answers each sound (`echoes`).
//!
//! Nothing here plays anything: `acoustic_filter` does to the samples what `Heard` says,
//! and `hall` does the ringing.
//! Original to Oxide; Beta has none of it, so it is off unless chosen on Oxide Settings.
use crate::{
    block::*,
    chunk::{CHUNK_HEIGHT, Chunk},
    echoes::{Detail, Space, Survey, View},
    geometry::BoundingBox,
    terrain::Terrain,
};
use glam::{DVec3, IVec3};
use std::{cmp::Reverse, collections::BinaryHeap};

/// A low-pass corner at or above this is no filter at all.
pub const OPEN: f32 = 20_000.;
/// However much is in the way, what is left of a sound keeps this much of its range.
const DULLEST: f32 = 300.;
/// Muffling past this leaves nothing to hear, so a line is walked no further.
const SILENT: f32 = 5.;
/// How far apart a sound and the listener may be for a way round to be looked for, how far
/// to the side of the two it may go, and how many cells are looked at before giving up.
const PATH_RANGE: f64 = 32.;
const PATH_MARGIN: i32 = 6;
const PATH_CELLS: usize = 1200;
/// Muffling that shuts the way from one cell to the next: leaves and water do not, glass does.
const SHUT: f32 = 0.25;
/// How far behind an edge, in blocks, a sound is still partly in view.
const ASIDE: f64 = 1.5;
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

impl Material {
    pub fn fills_its_cell(&self) -> bool {
        self.cube
    }
}

/// The bands a sound's ringing is worked out in, and the middle of each in Hz.
pub const BANDS: usize = 3;
pub const BAND_MIDDLES: [f32; BANDS] = [250., 1000., 4000.];

/// What a block's faces throw back of a sound's energy, by band: the middle is the
/// material's `reflection`, and the others lie to either side of it as they do for measured
/// walls, panes, boards, curtains and soils. `tilt` is what the low and the high band lose
/// beside the middle one.
pub fn reflection(id: u8) -> [f32; BANDS] {
    let back = material(id).reflection;
    if back == 0. {
        return [0.; BANDS];
    }
    let sound = crate::registry::block(id).map_or("", |block| block.sound.as_str());
    let tilt = match (id, sound) {
        // A pane gives way to the lows and throws back the highs.
        (GLASS | ICE | GLOWSTONE, _) => [2., 0.5],
        (WOOL | SPONGE | BED | CAKE, _) | (_, "step.cloth") => [0.833, 1.022],
        (_, "step.sand") => [0.615, 1.154],
        (GRASS | SNOW | SNOW_BLOCK | LEAVES, _) | (_, "step.grass" | "step.gravel") => {
            [0.583, 1.25]
        }
        // Boards sound along with the lows, which takes from them.
        (BOOKSHELF | NOTE_BLOCK | JUKEBOX | WOOD_DOOR | TRAPDOOR, _) | (_, "step.wood") => {
            [1.4286, 1.086]
        }
        _ => [0.667, 1.667],
    };
    [tilt[0], 1., tilt[1]].map(|tilt| (1. - (1. - back) * tilt).clamp(0.02, 0.98))
}

/// How much more or less of the low and the high band than of the middle one a block takes
/// from a sound that passes through it. Mass stops highs first; boards give way to lows,
/// panes pass highs on, and cloth swallows them.
pub fn taking(id: u8) -> [f32; BANDS] {
    static TABLE: crate::content::Table<[[f32; BANDS]; 256]> = crate::content::Table::new();
    TABLE.get(|| {
        std::array::from_fn(|id| {
            let id = id as u8;
            let sound = crate::registry::block(id).map_or("", |block| block.sound.as_str());
            match (id, sound) {
                (GLASS | ICE | GLOWSTONE, _) => [0.6, 1., 1.1],
                (GOLD_BLOCK | IRON_BLOCK | DIAMOND_BLOCK | IRON_DOOR, _) => [0.8, 1., 1.2],
                (WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL, _) => [0.5, 1., 2.],
                (LEAVES, _) => [0.3, 1., 2.5],
                (WOOL | SPONGE | BED | SNOW | SNOW_BLOCK, _) | (_, "step.cloth") => [0.4, 1., 1.9],
                (_, "step.wood") => [0.5, 1., 1.5],
                (_, "step.grass" | "step.gravel" | "step.sand") => [0.55, 1., 1.8],
                _ => [0.65, 1., 1.6],
            }
        })
    })[usize::from(id)]
}

pub fn material(id: u8) -> Material {
    static TABLE: crate::content::Table<[Material; 256]> = crate::content::Table::new();
    TABLE.get(|| std::array::from_fn(|id| describe(id as u8)))[usize::from(id)]
}

pub fn liquid(id: u8) -> bool {
    matches!(id, WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL)
}

/// Whether a head at `at` is under the liquid of the cell it is in, and not over where that
/// stands: Entity.isInsideOfMaterial, as what is seen under water goes by.
pub fn under((id, meta): (u8, u8), at: DVec3) -> bool {
    let level = if meta >= 8 { 0 } else { meta };
    liquid(id) && at.y - at.y.floor() < 1. - f64::from(level) / 9.
}

/// Where a splash at `at` is heard from by one whose head is out of the water: just over the
/// surface, which is what splashes, and not the feet or whatever else went in.
pub fn surface(ground: &impl Ground, at: DVec3) -> DVec3 {
    /// What falls fast is some way down by the time it is found to be in the water.
    const DEEPEST: i32 = 6;
    let mut blocks = Blocks::new(ground);
    let cell = at.floor().as_ivec3();
    if !liquid(blocks.at(cell).0) {
        return at;
    }
    (1..=DEEPEST)
        .map(|up| cell + IVec3::Y * up)
        .find(|&over| !liquid(blocks.at(over).0))
        .filter(|&over| blocks.solid(over.as_dvec3() + 0.5) < CLEAR)
        .map_or(at, |over| DVec3::new(at.x, f64::from(over.y) + 0.1, at.z))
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

/// Somewhere chunks are found: the game's world, or a view of it taken elsewhere.
pub trait Ground {
    fn chunk(&self, key: (i32, i32)) -> Option<&Chunk>;
}
impl Ground for Terrain {
    fn chunk(&self, key: (i32, i32)) -> Option<&Chunk> {
        self.chunks.get(&key).map(|chunk| &**chunk)
    }
}

/// The ground's blocks, remembering the chunk last read: a ray stays in one for many cells.
struct Blocks<'a, G> {
    ground: &'a G,
    key: (i32, i32),
    chunk: Option<&'a Chunk>,
}

impl<'a, G: Ground> Blocks<'a, G> {
    fn new(ground: &'a G) -> Self {
        Self {
            ground,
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
            self.chunk = self.ground.chunk(key);
        }
        self.chunk.map_or((AIR, 0), |chunk| chunk.get_block(cell))
    }

    /// How much the blocks on the line from `from` to `to` muffle a sound, stopping once it
    /// is past `SILENT`. The cells the two ends are in do not count: a block's own sound is
    /// at its middle, and the listener's head may be in water.
    fn muffling(&mut self, from: DVec3, to: DVec3) -> f32 {
        self.muffling_by_band(from, to)[1]
    }

    /// The same for each band: what a wall is made of tells in what it takes most of.
    fn muffling_by_band(&mut self, from: DVec3, to: DVec3) -> [f32; BANDS] {
        let offset = to - from;
        let length = offset.length();
        if length < 1e-6 {
            return [0.; BANDS];
        }
        let direction = offset / length;
        let ends = [from.floor().as_ivec3(), to.floor().as_ivec3()];
        let mut total = [0.; BANDS];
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
                let loss = loss(material, inside);
                for (total, share) in total.iter_mut().zip(taking(id)) {
                    *total += loss * share;
                }
            }
            total[1] < SILENT
        });
        total
    }

    /// How near a blocked line is to being a clear one, from 0 to just under 1: by how
    /// little either end would have to be moved aside to be in view of the other.
    fn glimpse(&mut self, listener: DVec3, source: DVec3) -> f32 {
        let along = (source - listener).normalize();
        let up = if along.y.abs() < 0.9 {
            DVec3::Y
        } else {
            DVec3::X
        };
        let (across, over) = (
            along.cross(up).normalize(),
            along.cross(up).cross(along).normalize(),
        );
        let mut nearest = ASIDE;
        for (end, other) in [(listener, source), (source, listener)] {
            for turn in 0..8 {
                let (sin, cos) = (f64::from(turn) * std::f64::consts::FRAC_PI_4).sin_cos();
                let aside = across * cos + over * sin;
                let mut seen = |by: f64| {
                    let moved = end + aside * by;
                    self.muffling(end, moved) < CLEAR
                        // A source lies on a face as often as not: not from inside of it.
                        && self.solid(moved) < CLEAR
                        && self.muffling(moved, other) < CLEAR
                };
                let mut before = 0.;
                for step in 1..=4 {
                    let by = ASIDE * f64::from(step) / 4.;
                    if before >= nearest {
                        break;
                    }
                    if seen(by) {
                        // Between the last that was not and this: closer in on it.
                        let (mut near, mut far) = (before, by);
                        for _ in 0..4 {
                            let middle = (near + far) / 2.;
                            if seen(middle) {
                                far = middle;
                            } else {
                                near = middle;
                            }
                        }
                        nearest = nearest.min(far);
                        break;
                    }
                    before = by;
                }
            }
        }
        (1. - nearest / ASIDE) as f32
    }

    /// How much what fills the cell at a place would muffle.
    fn solid(&mut self, place: DVec3) -> f32 {
        let material = material(self.at(place.floor().as_ivec3()).0);
        if material.cube {
            material.absorption
        } else {
            0.
        }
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
pub fn span(origin: DVec3, direction: DVec3, bounds: BoundingBox) -> Option<(f64, f64, usize)> {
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
    fn find(
        &mut self,
        blocks: &mut Blocks<'_, impl Ground>,
        listener: DVec3,
        source: DVec3,
    ) -> Option<Way> {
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
    fn search(
        &mut self,
        blocks: &mut Blocks<'_, impl Ground>,
        start: IVec3,
        goal: IVec3,
    ) -> Option<f32> {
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

    fn of(space: &Space) -> Self {
        Self {
            wet: (0.2 * space.level(1.).sqrt()).min(0.4),
            decay: space.decay[1].clamp(0.05, 3.5),
            size: (space.free_path / 12.).clamp(0.2, 1.5),
        }
    }
}

/// How strongly the player has each part of raytraced audio play (the Raytraced Audio
/// screen): 1 is as it is worked out to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// How much what is in the way takes: at 0 nothing, at 2 as if it were there twice.
    pub muffling: f32,
    /// How loud the single echoes are, and the ringing after them.
    pub echoes: f32,
    pub reverb: f32,
    /// How long it rings.
    pub length: f32,
}
impl Default for Tuning {
    fn default() -> Self {
        Self {
            muffling: 1.,
            echoes: 1.,
            reverb: 1.,
            length: 1.,
        }
    }
}
impl Tuning {
    /// What it makes of how a sound is heard.
    pub fn of(&self, heard: Heard) -> Heard {
        let muffled = |share: f32| share.powf(self.muffling);
        Heard {
            gain: muffled(heard.gain),
            clear: muffled(heard.clear),
            cutoff: OPEN * muffled(heard.cutoff / OPEN),
            tone: heard.tone.map(muffled),
            from: heard.from,
            wet: heard.wet * self.reverb,
            decay: heard.decay * self.length,
        }
    }
}

/// A sound as it reaches the listener.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// How loud what is in the way leaves it: 1 is untouched.
    pub gain: f32,
    /// The low-pass corner in Hz that muffles it; `OPEN` is none.
    pub cutoff: f32,
    /// What is left of each band beside the middle one, by what the sound came through.
    pub tone: [f32; BANDS],
    /// `gain` but for what water over the listener's own ears takes.
    pub clear: f32,
    /// Where it seems to come from: its own place, or toward where the way round to it opens.
    pub from: DVec3,
    /// How loud and how long the listener's space rings with it.
    pub wet: f32,
    pub decay: f32,
}

/// The listener: where it is, and what its rays (`echoes`) found of the space around it.
pub struct Probe {
    listener: DVec3,
    paths: Paths,
    survey: Survey,
    traced: bool,
    /// Seconds since the rays were last followed, and where from.
    #[cfg(test)]
    since: f32,
    #[cfg(test)]
    surveyed: DVec3,
    /// The listener's head is in water or lava.
    submerged: bool,
    /// The space, eased toward what the rays last found so the ringing does not jump.
    room: Room,
}

impl Default for Probe {
    fn default() -> Self {
        Self {
            listener: DVec3::ZERO,
            paths: Paths::default(),
            survey: Survey::default(),
            traced: false,
            #[cfg(test)]
            since: 0.,
            #[cfg(test)]
            surveyed: DVec3::ZERO,
            submerged: false,
            room: Room::NONE,
        }
    }
}

/// Seconds between one look at the surroundings and the next: at least, while the listener
/// moves, and at most, in which a door may have opened.
pub const SURVEY_SOONEST: f32 = 0.2;
pub const SURVEY_LATEST: f32 = 1.;

impl Probe {
    pub fn set_detail(&mut self, detail: Detail) {
        self.survey.set_detail(detail);
    }

    pub fn survey(&self) -> &Survey {
        &self.survey
    }

    /// Moves the listener without looking around.
    pub fn stand<G: Ground>(&mut self, ground: &G, listener: DVec3) {
        self.listener = listener;
        self.submerged = under(
            Blocks::new(ground).at(listener.floor().as_ivec3()),
            listener,
        );
    }

    /// Looks at the surroundings from where the listener now is.
    pub fn look(&mut self, view: &View, listener: DVec3) {
        self.stand(view, listener);
        self.survey.take(view, listener);
        #[cfg(test)]
        {
            (self.surveyed, self.since) = (listener, 0.);
        }
        self.room = Room::of(&self.survey.space());
        self.traced = true;
    }

    /// Looks at the surroundings when it is time to, as `Effects::trace` has it done: at once the first time and after a
    /// jump. `seconds` is the time since the last call.
    #[cfg(test)]
    pub fn update(&mut self, terrain: &Terrain, listener: DVec3, seconds: f32) {
        let all = !self.traced || listener.distance_squared(self.listener) > 36.;
        self.since += seconds;
        let moved = listener.distance_squared(self.surveyed) > 0.25;
        let before = self.room;
        if all || self.since > if moved { SURVEY_SOONEST } else { SURVEY_LATEST } {
            self.look(&View::new(terrain, listener), listener);
        } else {
            self.stand(terrain, listener);
        }
        if !all {
            let found = Room::of(&self.survey.space());
            self.room = before;
            let ease = 1. - (-seconds.max(0.) / 0.25).exp();
            self.room.wet += (found.wet - self.room.wet) * ease;
            self.room.decay += (found.decay - self.room.decay) * ease;
            self.room.size += (found.size - self.room.size) * ease;
        }
    }

    /// The listener's space as a lone sound's own reverb has it (`acoustic_filter`).
    pub fn room(&self) -> Room {
        if self.traced { self.room } else { Room::NONE }
    }

    /// How a sound at `source` reaches the listener.
    pub fn hear<G: Ground>(&mut self, ground: &G, source: DVec3) -> Heard {
        let mut blocks = Blocks::new(ground);
        let listener = self.listener;
        let offset = source - listener;
        let distance = offset.length();
        let muffling = blocks.muffling_by_band(listener, source);
        let straight = openness(muffling[1]);
        let mut open = straight;
        let mut from = source;
        if open < 0.97 && distance > 0.5 {
            // Nearly in view is nearly unmuffled, so that going behind a corner or under a
            // roof dulls a sound by degrees and not at a step.
            open += (0.97 - open).max(0.) * blocks.glimpse(listener, source);
        }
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
        // What comes straight through takes on the colour of what it came through; what
        // comes round it does not.
        let through = (straight / open.max(1e-6)).min(1.);
        let tone = std::array::from_fn(|band| {
            let colour = (muffling[1] - muffling[band]).clamp(-1.5, 1.5).exp();
            1. + (colour.sqrt() - 1.) * through
        });
        // The water's surface lets little through, either way.
        if self.submerged != liquid(blocks.at(source.floor().as_ivec3()).0) {
            open *= 0.5;
        }
        let clear = open.powf(0.6);
        let mut gain = clear;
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
            tone,
            clear,
            from,
            // The ringing is the same wherever the sound is; the sound itself fades with
            // distance, so a far one is more ringing than sound.
            wet: room.wet * (0.6 + 0.4 * (distance as f32 / 12.).min(1.)),
            decay: room.decay,
        }
    }
}

#[cfg(test)]
mod quality;
#[cfg(test)]
mod tests;
