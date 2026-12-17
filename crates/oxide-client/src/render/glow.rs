//! Coloured light (`oxide.blocks.glow`): the light of the blocks that give it, spread through
//! the world in colour and kept apart from the terrain's meshes.
//!
//! A `Field` holds the chunks as they were last told of and works out the light in them, a
//! square of columns at a time, as `Brick`s: the light of one 16-block section and of the
//! cells right around it, ready for a 3D texture. `Worker` does that on a thread of its own.
//! The renderer samples the bricks for every pixel (`renderer::glow`), so a light that comes
//! or goes meshes nothing again, and the meshes are those the game has without any of this.
//!
//! The light goes as far as Beta's does, but in a round: a step costs its own length, not the
//! blocks it takes along the axes. It goes round corners and never between two blocks that
//! touch along an edge.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{
        Arc, Weak,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
};

use glam::IVec3;

use crate::{
    block,
    chunk::{CHUNK_HEIGHT, Chunk},
    lighting,
    terrain::{ALL_SECTIONS, ChunkPos, SECTIONS},
};

/// A section's side with the cells around it, which filtering reads across its faces.
pub const SIDE: usize = 18;
/// Bytes of a brick: red, green, blue and whether light enters the cell, by X, then Y, then Z.
pub const BRICK_BYTES: usize = SIDE * SIDE * SIDE * 4;
/// The light of one section.
pub type Brick = Box<[u8; BRICK_BYTES]>;
/// A section of the world: its column and its place in it.
pub type SectionKey = (ChunkPos, u8);

/// Parts of a level of light: a step along an axis takes one level, one across a face's
/// diagonal 1.41 of them, one across a block's 1.73.
const PARTS: u8 = 12;
const STEPS: [u8; 3] = [PARTS, 17, 21];
/// The most light there is: Beta's 15 levels.
const FULL: usize = 15 * PARTS as usize;
/// How far around a section the blocks can have a say in its light and its border's.
const MARGIN: i32 = 16;
/// Columns worked out at once, along X and along Z.
const BATCH: i32 = 4;
/// A cell that lets no light in.
const CLOSED: u8 = 15;

/// The soft light about what glows (`oxide.blocks.halo`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Halo {
    /// How bright it is; 1 is a good eye's.
    pub strength: f32,
    /// How much of it lies far out, from 0 to 1.
    pub spread: f32,
    /// How much the sky's lights glow beside the lamps: the sun, the moon, the stars and the
    /// glow of sunrise and sunset, a mod's sky's among them.
    pub sky: f32,
}

/// The colours of the lights, and what of a block matters to light.
pub struct Lamps {
    /// The colours in use; the first is white, for the lights no mod gave one.
    colors: Vec<[f32; 3]>,
    /// By block id and metadata: which colour.
    color: Box<[u8; 4096]>,
    emission: [u8; 256],
    /// What each block is to light: its place in `COSTS`.
    kind: [u8; 256],
}

/// How much light a step into a cell costs, in levels, for the four kinds of block there are
/// to light: those it goes through (air, and leaves as Beta has them), water and ice, those
/// that let none in, and slabs, stairs and fields, which let none in either but are drawn
/// smaller than their cell and show the light beside them.
const COSTS: [u8; 4] = [1, 3, CLOSED, CLOSED];
const PARTIAL: u8 = 3;

impl Lamps {
    /// `glows` by block id and, for one kind of a block alone, its metadata.
    pub fn new(glows: impl IntoIterator<Item = ((u8, Option<u8>), [f32; 3])>) -> Self {
        let mut lamps = Self {
            colors: vec![[1.; 3]],
            color: Box::new([0; 4096]),
            emission: std::array::from_fn(|id| lighting::properties(id as u8).emission.min(15)),
            kind: std::array::from_fn(|id| match lighting::properties(id as u8).opacity {
                0 | 1 => 0,
                2..CLOSED => 1,
                _ if block::material::is_opaque_cube(id as u8) => 2,
                _ => PARTIAL,
            }),
        };
        let mut glows: Vec<_> = glows.into_iter().collect();
        // A colour for one metadata goes over the block's colour for all of them.
        glows.sort_by_key(|((_, metadata), _)| metadata.is_some());
        for ((id, metadata), color) in glows {
            let index = match lamps.colors.iter().position(|have| *have == color) {
                Some(index) => index,
                None if lamps.colors.len() < 256 => {
                    lamps.colors.push(color);
                    lamps.colors.len() - 1
                }
                None => 0,
            };
            for state in 0..16 {
                if metadata.is_none_or(|metadata| metadata & 15 == state) {
                    lamps.color[usize::from(id) * 16 + usize::from(state)] = index as u8;
                }
            }
        }
        lamps
    }

    /// The colour of a block's light.
    pub fn color(&self, id: u8, state: u8) -> [f32; 3] {
        self.colors[usize::from(self.color[usize::from(id) * 16 + usize::from(state & 15)])]
    }
}

/// One light of a chunk: where its block is in the chunk's arrays, its level and colour.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Lamp {
    index: u16,
    level: u8,
    color: u8,
}

struct Column {
    /// Which chunk this was made from, to know it by: not held, so that its memory goes when
    /// the game is done with it and a change to it needs no copy.
    from: Weak<Chunk>,
    /// The kinds of its blocks, two bits each: 8 KB for the chunk's 82.
    kinds: Box<[u8]>,
    lamps: Vec<Lamp>,
    /// What light depends on in each section, as a hash: a change that leaves it alone (a
    /// leaf's decay, a crop's growth, other light) has nothing worked out again.
    signature: [u64; SECTIONS],
}

impl Column {
    fn new(lamps: &Lamps, chunk: &Arc<Chunk>) -> Self {
        let mut found = Vec::new();
        let mut kinds = Vec::with_capacity(chunk.block.len() / 4);
        let mut signature = [0xcbf2_9ce4_8422_2325_u64; SECTIONS];
        let mix = |hash: &mut u64, value: u64| {
            *hash = (*hash ^ value)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .rotate_left(29);
        };
        for (column, ids) in chunk.block.chunks_exact(CHUNK_HEIGHT).enumerate() {
            for (part, ids) in ids.as_chunks::<8>().0.iter().enumerate() {
                let section = part / 2;
                let word = (ids.iter().rev()).fold(0_u16, |word, id| {
                    word << 2 | u16::from(lamps.kind[usize::from(*id)])
                });
                kinds.extend(word.to_le_bytes());
                mix(&mut signature[section], word.into());
                for (y, &id) in ids.iter().enumerate() {
                    let level = lamps.emission[usize::from(id)];
                    if level == 0 {
                        continue;
                    }
                    let index = column * CHUNK_HEIGHT + part * 8 + y;
                    let state = chunk.metadata.get(index);
                    let lamp = Lamp {
                        index: index as u16,
                        level,
                        color: lamps.color[usize::from(id) * 16 + usize::from(state & 15)],
                    };
                    let word = u64::from(lamp.index)
                        | u64::from(lamp.level) << 16
                        | u64::from(lamp.color) << 24
                        | 1 << 63;
                    mix(&mut signature[section], word);
                    found.push(lamp);
                }
            }
        }
        Self {
            from: Arc::downgrade(chunk),
            kinds: kinds.into(),
            lamps: found,
            signature,
        }
    }
}

/// The world's coloured light, and which of it is still to be worked out.
pub struct Field {
    lamps: Arc<Lamps>,
    columns: HashMap<ChunkPos, Column>,
    dirty: BTreeMap<ChunkPos, u8>,
    /// Sections given out with light in them: told when they go dark.
    lit: BTreeSet<SectionKey>,
    /// Sections given out at all.
    known: HashMap<ChunkPos, u8>,
    scratch: Scratch,
}

/// The sections beside those in `mask`, above and below, and themselves.
fn around(mask: u8) -> u8 {
    mask | mask << 1 | mask >> 1
}

impl Field {
    pub fn new(lamps: Arc<Lamps>) -> Self {
        Self {
            lamps,
            columns: HashMap::new(),
            dirty: BTreeMap::new(),
            lit: BTreeSet::new(),
            known: HashMap::new(),
            scratch: Scratch::default(),
        }
    }

    /// Takes a chunk as it is now.
    pub fn set(&mut self, key: ChunkPos, chunk: Arc<Chunk>) {
        // The same one again: while it is known here, even weakly, a change to it moves it.
        let known = |old: &Column| std::ptr::eq(old.from.as_ptr(), Arc::as_ptr(&chunk));
        if self.columns.get(&key).is_some_and(known) {
            return;
        }
        let column = Column::new(&self.lamps, &chunk);
        let changed = match self.columns.get(&key) {
            Some(old) => (0..SECTIONS).fold(0, |mask, section| {
                mask | u8::from(old.signature[section] != column.signature[section]) << section
            }),
            None => ALL_SECTIONS,
        };
        self.columns.insert(key, column);
        if changed != 0 {
            self.touch(key, around(changed));
        }
    }

    /// Forgets a chunk; the light it let out goes with it.
    pub fn remove(&mut self, key: ChunkPos) {
        if self.columns.remove(&key).is_none() {
            return;
        }
        self.dirty.remove(&key);
        self.known.remove(&key);
        self.lit.retain(|(column, _)| *column != key);
        self.touch(key, ALL_SECTIONS);
    }

    /// Has a section worked out again and given out, though nothing in it changed.
    pub fn redo(&mut self, (key, section): SectionKey) {
        if self.columns.contains_key(&key) {
            *self.dirty.entry(key).or_default() |= 1 << section;
            if let Some(known) = self.known.get_mut(&key) {
                *known &= !(1 << section);
            }
        }
    }

    fn touch(&mut self, (x, z): ChunkPos, sections: u8) {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let key = (x + dx, z + dz);
                if self.columns.contains_key(&key) {
                    *self.dirty.entry(key).or_default() |= sections;
                }
            }
        }
    }

    pub fn idle(&self) -> bool {
        self.dirty.is_empty()
    }

    /// Lets go of the grid the light is spread on, tens of megabytes, until it is next needed.
    pub fn rest(&mut self) {
        self.scratch = Scratch::default();
    }

    /// Works out the sections that wait nearest `centre`, a square of columns of them:
    /// `None` for a section without light. Each is given out once for each change.
    pub fn work(&mut self, centre: ChunkPos) -> Vec<(SectionKey, Option<Brick>)> {
        let distance = |key: ChunkPos| {
            let (dx, dz) = (
                i64::from(key.0) - i64::from(centre.0),
                i64::from(key.1) - i64::from(centre.1),
            );
            dx * dx + dz * dz
        };
        let Some(&nearest) = self.dirty.keys().min_by_key(|key| (distance(**key), **key)) else {
            return Vec::new();
        };
        // A square on a fixed grid: the neighbours a lone column would read are shared.
        let corner = (
            nearest.0.div_euclid(BATCH) * BATCH,
            nearest.1.div_euclid(BATCH) * BATCH,
        );
        let mut wanted = Vec::new();
        for x in corner.0..corner.0 + BATCH {
            for z in corner.1..corner.1 + BATCH {
                if let Some(sections) = self.dirty.remove(&(x, z)) {
                    wanted.push(((x, z), sections));
                }
            }
        }
        let mut done = Vec::new();
        let bricks = self.scratch.light(&self.lamps, &self.columns, &wanted);
        for (key, brick) in bricks {
            let (column, section) = key;
            let known = self.known.entry(column).or_default();
            let first = *known & 1 << section == 0;
            *known |= 1 << section;
            let was = if brick.is_some() {
                !self.lit.insert(key)
            } else {
                self.lit.remove(&key)
            };
            // Dark before and dark now: nothing to tell, but the first time.
            if brick.is_some() || was || first {
                done.push((key, brick));
            }
        }
        done
    }
}

/// Every step to one of the 26 cells around: its offset in the grid, its cost, and the cells
/// it passes between, which must all let light in.
struct Step {
    offset: i32,
    cost: u8,
    between: [i32; 6],
    count: u8,
}

/// The grid light is spread on, kept between batches for its memory.
#[derive(Default)]
struct Scratch {
    /// Cost of a step into each cell, in levels, with `CLOSED` cells all round the grid.
    opacity: Vec<u8>,
    /// Light of one colour, in parts of a level.
    level: Vec<u8>,
    /// The squares of the light of every colour so far.
    light: Vec<[f32; 3]>,
    /// Cells by their light, the brightest done first.
    buckets: Vec<Vec<u32>>,
    partial: Vec<u32>,
}

/// Where the grid of a batch lies. It has a shell of closed cells, one thick.
#[derive(Clone, Copy)]
struct Grid {
    low: IVec3,
    size: IVec3,
}

impl Grid {
    fn index(&self, at: IVec3) -> usize {
        let at = at - self.low + 1;
        (((at.x * (self.size.z + 2)) + at.z) * (self.size.y + 2) + at.y) as usize
    }
    fn holds(&self, at: IVec3) -> bool {
        (at - self.low).cmpge(IVec3::ZERO).all() && (at - self.low).cmplt(self.size).all()
    }
    fn cells(&self) -> usize {
        let size = self.size + 2;
        (size.x * size.y * size.z) as usize
    }
    fn steps(&self) -> [Step; 26] {
        let offset = |d: IVec3| ((d.x * (self.size.z + 2)) + d.z) * (self.size.y + 2) + d.y;
        let mut steps = Vec::with_capacity(26);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let d = IVec3::new(x, y, z);
                    let axes = d.abs().element_sum();
                    if axes == 0 {
                        continue;
                    }
                    let mut between = [0; 6];
                    let mut count = 0;
                    for part in 1..7 {
                        let mask = IVec3::new(part & 1, part >> 1 & 1, part >> 2);
                        let cell = d * mask;
                        // Each cell of the block the step crosses, but its two ends, once.
                        if cell == IVec3::ZERO || cell == d || (d.abs() * mask) != mask {
                            continue;
                        }
                        between[count] = offset(cell);
                        count += 1;
                    }
                    steps.push(Step {
                        offset: offset(d),
                        cost: STEPS[axes as usize - 1],
                        between,
                        count: count as u8,
                    });
                }
            }
        }
        // The nearest first: they leave the least for the others to do.
        steps.sort_by_key(|step| step.cost);
        steps
            .try_into()
            .unwrap_or_else(|_| unreachable!("26 neighbours"))
    }
}

/// How bright a level of light is drawn, as `lighting::brightness` without its floor.
fn glow_curve() -> &'static [f32; FULL + 1] {
    static TABLE: std::sync::OnceLock<[f32; FULL + 1]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|part| {
            let dark = 1. - part as f32 / FULL as f32;
            (1. - dark) / (dark * 3. + 1.)
        })
    })
}

impl Scratch {
    /// The light of the sections of `wanted`, all of whose columns lie within one batch.
    fn light(
        &mut self,
        lamps: &Lamps,
        columns: &HashMap<ChunkPos, Column>,
        wanted: &[(ChunkPos, u8)],
    ) -> Vec<(SectionKey, Option<Brick>)> {
        let mut result = Vec::new();
        let sections =
            |mask: u8| (0..SECTIONS as u8).filter(move |section| mask & 1 << section != 0);
        let Some(all) = wanted.iter().map(|(_, mask)| *mask).reduce(|a, b| a | b) else {
            return result;
        };
        let (first, last) = (all.trailing_zeros() as i32, 7 - all.leading_zeros() as i32);
        let x = |f: fn(i32, i32) -> i32| wanted.iter().map(|((x, _), _)| *x).reduce(f).unwrap();
        let z = |f: fn(i32, i32) -> i32| wanted.iter().map(|((_, z), _)| *z).reduce(f).unwrap();
        let low = IVec3::new(
            x(i32::min) * 16 - MARGIN,
            (first * 16 - MARGIN).max(0),
            z(i32::min) * 16 - MARGIN,
        );
        let high = IVec3::new(
            x(i32::max) * 16 + 16 + MARGIN,
            (last * 16 + 16 + MARGIN).min(CHUNK_HEIGHT as i32),
            z(i32::max) * 16 + 16 + MARGIN,
        );
        let grid = Grid {
            low,
            size: high - low,
        };
        // The lights that reach: none is the rule, and costs next to nothing.
        let mut lit = Vec::new();
        for cx in low.x >> 4..high.x >> 4 {
            for cz in low.z >> 4..high.z >> 4 {
                for lamp in columns
                    .get(&(cx, cz))
                    .map_or(&[][..], |column| &column.lamps)
                {
                    let index = i32::from(lamp.index);
                    let at = IVec3::new(
                        cx * 16 + (index >> 11),
                        index & 127,
                        cz * 16 + (index >> 7 & 15),
                    );
                    if grid.holds(at) {
                        lit.push((*lamp, grid.index(at)));
                    }
                }
            }
        }
        if lit.is_empty() {
            for &(key, mask) in wanted {
                result.extend(sections(mask).map(|section| ((key, section), None)));
            }
            return result;
        }

        self.fill(columns, grid);
        self.light.clear();
        self.light.resize(grid.cells(), [0.; 3]);
        let steps = grid.steps();
        let curve = glow_curve();
        // Each colour by itself, so that the order the lights are met in changes nothing.
        lit.sort_unstable_by_key(|(lamp, index)| (lamp.color, *index));
        for lit in lit.chunk_by(|(a, _), (b, _)| a.color == b.color) {
            self.spread(lit, &steps);
            let color = lamps.colors[usize::from(lit[0].0.color)].map(|channel| channel * channel);
            for (light, level) in self.light.iter_mut().zip(&self.level) {
                if *level > 0 {
                    let bright = curve[usize::from(*level)].powi(2);
                    for (light, channel) in light.iter_mut().zip(color) {
                        *light += channel * bright;
                    }
                }
            }
        }
        self.show_beside_partial(grid);

        for &(key, mask) in wanted {
            for section in sections(mask) {
                result.push(((key, section), self.brick(grid, key, section)));
            }
        }
        result
    }

    /// The grid's blocks, as light meets them.
    fn fill(&mut self, columns: &HashMap<ChunkPos, Column>, grid: Grid) {
        self.opacity.clear();
        self.opacity.resize(grid.cells(), CLOSED);
        self.partial.clear();
        let height = grid.size.y as usize;
        for x in grid.low.x..grid.low.x + grid.size.x {
            for z in grid.low.z..grid.low.z + grid.size.z {
                let start = grid.index(IVec3::new(x, grid.low.y, z));
                let cells = &mut self.opacity[start..start + height];
                // Where no chunk is, nothing stands in the light's way.
                let Some(column) = columns.get(&(x >> 4, z >> 4)) else {
                    cells.fill(1);
                    continue;
                };
                let from =
                    (((x & 15) * 16 + (z & 15)) as usize) * CHUNK_HEIGHT + grid.low.y as usize;
                // The grid begins and ends at whole sections: at whole bytes.
                let kinds = &column.kinds[from / 4..][..height / 4];
                for (four, (cells, kinds)) in cells
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(kinds)
                    .enumerate()
                {
                    for (n, cell) in cells.iter_mut().enumerate() {
                        let kind = kinds >> (2 * n) & 3;
                        *cell = COSTS[usize::from(kind)];
                        if kind == PARTIAL {
                            self.partial.push((start + four * 4 + n) as u32);
                        }
                    }
                }
            }
        }
    }

    /// Spreads lights of one colour over the grid, the brightest cells first.
    fn spread(&mut self, lit: &[(Lamp, usize)], steps: &[Step; 26]) {
        self.level.clear();
        self.level.resize(self.opacity.len(), 0);
        self.buckets.resize_with(FULL + 1, Vec::new);
        for (lamp, index) in lit {
            let level = lamp.level * PARTS;
            if level > self.level[*index] {
                self.level[*index] = level;
                self.buckets[usize::from(level)].push(*index as u32);
            }
        }
        for level in (usize::from(PARTS) + 1..=FULL).rev() {
            let mut cells = std::mem::take(&mut self.buckets[level]);
            for &index in &cells {
                // Found brighter since it was put here.
                if usize::from(self.level[index as usize]) != level {
                    continue;
                }
                for step in steps {
                    let to = (index as i32 + step.offset) as usize;
                    // Most cells around are as bright already: told before anything is read.
                    let Some(left) = (level as u8).checked_sub(step.cost) else {
                        continue;
                    };
                    if self.level[to] >= left {
                        continue;
                    }
                    let opacity = self.opacity[to];
                    if opacity >= CLOSED {
                        continue;
                    }
                    let left = level as i32 - i32::from(opacity) * i32::from(step.cost);
                    if left <= i32::from(self.level[to]) {
                        continue;
                    }
                    if step.between[..usize::from(step.count)]
                        .iter()
                        .any(|between| self.opacity[(index as i32 + between) as usize] >= CLOSED)
                    {
                        continue;
                    }
                    self.level[to] = left as u8;
                    self.buckets[left as usize].push(to as u32);
                }
            }
            cells.clear();
            self.buckets[level] = cells;
        }
        for bucket in &mut self.buckets {
            bucket.clear();
        }
    }

    /// A slab, a stair or a field is smaller than the cell it shuts: its faces inside the
    /// cell take the brightest light beside it, as Beta's do.
    fn show_beside_partial(&mut self, grid: Grid) {
        let offset = |d: IVec3| ((d.x * (grid.size.z + 2)) + d.z) * (grid.size.y + 2) + d.y;
        let beside = [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z].map(offset);
        let shown: Vec<_> = self
            .partial
            .iter()
            .map(|&index| {
                beside.iter().fold([0_f32; 3], |most, offset| {
                    let light = self.light[(index as i32 + offset) as usize];
                    std::array::from_fn(|channel| most[channel].max(light[channel]))
                })
            })
            .collect();
        for (&index, light) in self.partial.iter().zip(shown) {
            let cell = &mut self.light[index as usize];
            *cell = std::array::from_fn(|channel| cell[channel].max(light[channel]));
            // Open to whoever samples it; the spreading is over.
            self.opacity[index as usize] = 1;
        }
    }

    /// The brick of a section, or `None` if it and the cells around it are all dark.
    fn brick(&self, grid: Grid, (cx, cz): ChunkPos, section: u8) -> Option<Brick> {
        let low = IVec3::new(cx * 16 - 1, i32::from(section) * 16 - 1, cz * 16 - 1);
        let mut any = false;
        let mut brick: Brick = vec![0; BRICK_BYTES].into_boxed_slice().try_into().unwrap();
        for x in 0..SIDE as i32 {
            for z in 0..SIDE as i32 {
                for y in 0..SIDE as i32 {
                    let mut at = low + IVec3::new(x, y, z);
                    // Past the world's top and floor, what is at them.
                    at.y = at.y.clamp(0, CHUNK_HEIGHT as i32 - 1);
                    let index = grid.index(at);
                    let light = self.light[index];
                    let dark = light == [0.; 3];
                    // A lamp that is a whole cube lets no light in, but is bright itself.
                    if dark && self.opacity[index] >= CLOSED {
                        continue;
                    }
                    let out = ((z as usize * SIDE + y as usize) * SIDE + x as usize) * 4;
                    for (byte, light) in brick[out..].iter_mut().zip(light) {
                        *byte = (light.sqrt().min(1.) * 255. + 0.5) as u8;
                    }
                    brick[out + 3] = 255;
                    any |= !dark;
                }
            }
        }
        any.then_some(brick)
    }
}

/// What the game tells the worker.
enum Told {
    /// The lights' colours, for a world that starts anew: every chunk is told again.
    Lamps(Arc<Lamps>),
    Forget,
    Chunk(ChunkPos, Option<Arc<Chunk>>),
    Centre(ChunkPos),
    Redo(SectionKey),
}

/// Sections whose light was worked out.
pub struct Done {
    pub world: u64,
    pub sections: Vec<(SectionKey, Option<Brick>)>,
}

/// Batches of sections worked out that the game has not taken, at most. The worker never waits
/// for the game to take one: while this many wait it still reads what it is told, so that the
/// chunks told of are let go, but works nothing out.
const MOST_WAITING: usize = 8;

/// A thread that keeps a `Field`.
pub struct Worker {
    told: Option<Sender<(u64, Told)>>,
    done: Receiver<Done>,
    /// Batches sent and not taken.
    waiting: Arc<AtomicUsize>,
    handle: Option<thread::JoinHandle<()>>,
    world: u64,
    centre: Option<ChunkPos>,
}

impl Worker {
    pub fn new(lamps: Lamps) -> std::io::Result<Self> {
        let (told, orders) = mpsc::channel::<(u64, Told)>();
        let (send, done) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let sent = Arc::clone(&waiting);
        let lamps = Arc::new(lamps);
        let handle = thread::Builder::new().name("glow".into()).spawn(move || {
            let mut field = Field::new(lamps);
            let mut centre = (0, 0);
            let mut world = 0;
            loop {
                // A game that takes nothing (its window down, so that it draws no frames) still
                // tells of chunks as they change.
                let full = sent.load(Ordering::Acquire) >= MOST_WAITING;
                let first = if full {
                    match orders.recv_timeout(std::time::Duration::from_millis(20)) {
                        Ok(order) => Some(order),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                } else if field.idle() {
                    match orders.recv() {
                        Ok(order) => Some(order),
                        Err(_) => return,
                    }
                } else {
                    None
                };
                // Chunks are told of again and again as they load: the last word counts.
                let mut chunks = BTreeMap::new();
                for (number, order) in first.into_iter().chain(orders.try_iter()) {
                    world = number;
                    match order {
                        Told::Lamps(lamps) => {
                            field = Field::new(lamps);
                            chunks.clear();
                        }
                        Told::Forget => {
                            field = Field::new(Arc::clone(&field.lamps));
                            chunks.clear();
                        }
                        Told::Chunk(key, Some(chunk)) => {
                            chunks.insert(key, chunk);
                        }
                        Told::Chunk(key, None) => {
                            chunks.remove(&key);
                            field.remove(key);
                        }
                        Told::Centre(key) => centre = key,
                        Told::Redo(key) => field.redo(key),
                    }
                }
                for (key, chunk) in chunks {
                    field.set(key, chunk);
                }
                if full {
                    continue;
                }
                let sections = field.work(centre);
                if field.idle() {
                    field.rest();
                }
                if !sections.is_empty() {
                    sent.fetch_add(1, Ordering::AcqRel);
                    if send.send(Done { world, sections }).is_err() {
                        return;
                    }
                }
            }
        })?;
        Ok(Self {
            told: Some(told),
            done,
            waiting,
            handle: Some(handle),
            world: 0,
            centre: None,
        })
    }

    fn tell(&self, order: Told) {
        // A worker that is gone has said why on its way out; the light stays as it is.
        if let Some(told) = &self.told {
            let _ = told.send((self.world, order));
        }
    }

    /// Starts over, with these lights and no chunks. What is still to come of the light
    /// before is dropped.
    pub fn restart(&mut self, lamps: Lamps) {
        self.world += 1;
        self.centre = None;
        self.tell(Told::Lamps(Arc::new(lamps)));
    }
    /// Forgets every chunk, as `restart` does, and keeps the lights' colours.
    pub fn forget(&mut self) {
        self.world += 1;
        self.centre = None;
        self.tell(Told::Forget);
    }
    pub fn chunk(&self, key: ChunkPos, chunk: Option<Arc<Chunk>>) {
        self.tell(Told::Chunk(key, chunk));
    }
    pub fn redo(&self, key: SectionKey) {
        self.tell(Told::Redo(key));
    }
    /// The light nearest this column is worked out first.
    pub fn centre(&mut self, key: ChunkPos) {
        if self.centre.replace(key) != Some(key) {
            self.tell(Told::Centre(key));
        }
    }
    /// The next sections worked out, if there are any.
    pub fn next_done(&self) -> Option<Done> {
        loop {
            let done = self.done.try_recv().ok()?;
            self.waiting.fetch_sub(1, Ordering::AcqRel);
            if done.world == self.world {
                return Some(done);
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Told nothing more, it stops.
        self.told = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests;
