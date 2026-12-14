//! The land beyond the chunks, for a mod (`oxide.lod.set`): drawn out to a distance of
//! the mod's choosing, at less detail the farther off it is.
//!
//! The land is cut into square tiles of 32 by 32 cells. A tile of level 0 has cells one
//! block across, and each level above doubles them, so a tile of level 5 is a kilometre
//! wide. Around the camera the tiles form a quadtree: one is split into its four children
//! while the camera is nearer to it than a few of its own widths.
//!
//! A cell is a column: how high the land stands in it and what colour it shows from above.
//! It is read from the chunks the game has had loaded (`Store`), and where it never had
//! one, from the world's own generator (`Land`): the height the seed gives the land there,
//! and the colour of its biome. Caves, ores and whatever was built in a chunk never loaded
//! are not in it. Singleplayer only: a server's world is not the client's to generate.
//!
//! Tiles are sampled and meshed on worker threads; the renderer draws them
//! (`renderer::lod`) wherever it has no chunk of its own.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    ops::Bound,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use bytemuck::{Pod, Zeroable};
use glam::DVec3;
use web_time::{Duration, Instant};

use super::mod_map::{FAR_GRASS, FAR_WATER, far_color};
use crate::{
    biome::{Climate, ColorMaps, rgb},
    chunk::Chunk,
    generation::{Biome, Generator},
    terrain::Terrain,
};

/// Cells along a tile's side.
pub const TILE: i32 = 32;
/// The coarsest tiles: 64 blocks a cell, 2048 a tile.
pub const MAX_LEVEL: u8 = 6;
/// The nearest and the farthest a mod may have the land drawn to, in blocks.
pub const MIN_DISTANCE: f32 = 128.;
pub const MAX_DISTANCE: f32 = 4096.;
/// The camera moves this far before the tiles are chosen again.
const RESELECT: f64 = 8.;
/// Loaded chunks looked at again each update, in turn.
const CHUNKS_A_TURN: usize = 4;
/// A tile whose chunks changed is built again this long after the first change.
const SETTLE: Duration = Duration::from_millis(1000);

/// What a mod asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodSpec {
    /// How far the land is drawn, in blocks.
    pub distance: f32,
    /// How far each level of detail reaches beside the default: 2 is twice as far.
    pub detail: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    pub level: u8,
    /// The tile's place among those of its level.
    pub x: i32,
    pub z: i32,
}

impl TileKey {
    /// Blocks along one of its cells.
    pub fn cell(self) -> i32 {
        1 << self.level
    }
    /// Blocks along its side.
    pub fn side(self) -> i32 {
        TILE << self.level
    }
    /// Its corner of least x and z, in blocks.
    pub fn origin(self) -> (i32, i32) {
        (self.x * self.side(), self.z * self.side())
    }
    /// The tile of `level`, its own or a coarser one, that it lies in.
    fn ancestor(self, level: u8) -> Self {
        let shift = level - self.level;
        Self {
            level,
            x: self.x >> shift,
            z: self.z >> shift,
        }
    }
    /// Whether the two share any land: one is the other, or lies in it.
    pub fn overlaps(self, other: Self) -> bool {
        if self.level >= other.level {
            other.ancestor(self.level) == self
        } else {
            self.ancestor(other.level) == other
        }
    }
    fn children(self) -> [Self; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| Self {
            level: self.level - 1,
            x: self.x * 2 + x,
            z: self.z * 2 + z,
        })
    }
    /// How far the nearest of its land is from a place, level with it.
    fn distance(self, x: f64, z: f64) -> f64 {
        let (min_x, min_z) = self.origin();
        let side = f64::from(self.side());
        let dx = (f64::from(min_x) - x)
            .max(x - f64::from(min_x) - side)
            .max(0.);
        let dz = (f64::from(min_z) - z)
            .max(z - f64::from(min_z) - side)
            .max(0.);
        dx.hypot(dz)
    }
    /// Whether the chunk has any column in the tile or in the ring of cells around it.
    fn reads(self, (cx, cz): (i32, i32)) -> bool {
        let (min_x, min_z) = self.origin();
        let (cell, side) = (self.cell(), self.side());
        let within =
            |min: i32, chunk: i32| chunk * 16 + 15 >= min - cell && chunk * 16 < min + side + cell;
        within(min_x, cx) && within(min_z, cz)
    }
}

/// The tiles to draw around a camera at `x`, `z`.
pub fn select(spec: LodSpec, x: f64, z: f64) -> Vec<TileKey> {
    let reach = f64::from(spec.distance);
    let split = 2. * f64::from(spec.detail);
    let side = f64::from(TILE << MAX_LEVEL);
    let root = |v: f64| (v / side).floor() as i32;
    let mut tiles = Vec::new();
    let mut open = Vec::new();
    for tile_x in root(x - reach)..=root(x + reach) {
        for tile_z in root(z - reach)..=root(z + reach) {
            open.push(TileKey {
                level: MAX_LEVEL,
                x: tile_x,
                z: tile_z,
            });
        }
    }
    while let Some(tile) = open.pop() {
        let distance = tile.distance(x, z);
        if distance > reach {
            continue;
        }
        if tile.level > 0 && distance < f64::from(tile.side()) * split {
            open.extend(tile.children());
        } else {
            tiles.push(tile);
        }
    }
    tiles.sort_unstable();
    tiles
}

/// A column of the land: one above its highest block that shows from afar (0 where there
/// is nothing), and that block's colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct Cell {
    pub height: u8,
    pub rgb: [u8; 3],
}

impl Cell {
    fn new(height: i32, color: [f32; 3]) -> Self {
        Self {
            height: height.clamp(1, 128) as u8,
            rgb: color.map(|c| (c.clamp(0., 1.) * 255.) as u8),
        }
    }
}

/// Where each level of a chunk's cells begins: 16 by 16 of one block, then 8 by 8 of two,
/// down to the one cell that is the whole chunk.
const LEVELS: [usize; 5] = [0, 256, 320, 336, 340];
const CELLS: usize = 341;

/// A chunk as it shows from afar, at each cell size up to its own width.
#[derive(Clone, PartialEq, Eq)]
pub struct ChunkLod(Box<[Cell; CELLS]>);

impl ChunkLod {
    /// The cell of `level` (4 at most) that holds the chunk's column `x`, `z`.
    pub fn cell(&self, level: u8, x: i32, z: i32) -> Cell {
        let level = usize::from(level.min(4));
        let side = 16 >> level;
        let (x, z) = ((x & 15) as usize >> level, (z & 15) as usize >> level);
        self.0[LEVELS[level] + x * side + z]
    }

    /// Reads the chunk at (`cx`, `cz`). `tints` gives the grass and the leaf colour of a
    /// column of the world.
    pub fn read(chunk: &Chunk, cx: i32, cz: i32, tints: &Tints) -> Self {
        let mut cells = Box::new([Cell::default(); CELLS]);
        // The climate changes slowly: one reading serves four blocks by four.
        let mut climate = [([0.; 3], [0.; 3]); 16];
        for (i, tint) in climate.iter_mut().enumerate() {
            let (x, z) = ((i / 4) as i32 * 4 + 2, (i % 4) as i32 * 4 + 2);
            *tint = tints.at(cx * 16 + x, cz * 16 + z);
        }
        for x in 0..16 {
            for z in 0..16 {
                let (grass, foliage) = climate[(x / 4) * 4 + z / 4];
                let column = (x * 16 + z) * 128;
                for y in (0..128).rev() {
                    let id = chunk.block[column + y];
                    if id == 0 {
                        continue;
                    }
                    let metadata = chunk.metadata.get(column + y);
                    if let Some(color) = far_color(id, metadata, grass, foliage) {
                        cells[x * 16 + z] = Cell::new(y as i32 + 1, color);
                        break;
                    }
                }
            }
        }
        // A coarser cell takes after the second highest of its four: one tree does not
        // make a forest of a meadow, nor one pit a hole of a hill.
        for level in 1..5 {
            let side = 16 >> level;
            for x in 0..side {
                for z in 0..side {
                    let finer = |dx: usize, dz: usize| {
                        cells[LEVELS[level - 1] + (x * 2 + dx) * side * 2 + z * 2 + dz]
                    };
                    let mut four = [finer(0, 0), finer(1, 0), finer(0, 1), finer(1, 1)];
                    four.sort_unstable_by_key(|cell| std::cmp::Reverse(cell.height));
                    cells[LEVELS[level] + x * side + z] = four[1];
                }
            }
        }
        Self(cells)
    }
}

/// The biome's colours for the chunks read.
pub struct Tints {
    pub climate: Arc<Climate>,
    pub colors: Arc<ColorMaps>,
}

impl Tints {
    /// The grass and the leaf colour of a column.
    fn at(&self, x: i32, z: i32) -> ([f32; 3], [f32; 3]) {
        let (temperature, humidity) = self.climate.at(x, z);
        (
            self.colors.color(false, temperature, humidity),
            self.colors.color(true, temperature, humidity),
        )
    }
}

/// The chunks the game has had loaded in this world, as they show from afar.
#[derive(Default)]
pub struct Store(Mutex<HashMap<(i32, i32), Arc<ChunkLod>>>);

impl Store {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(i32, i32), Arc<ChunkLod>>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    /// Keeps `lod` for the chunk. False if it is what was kept already.
    pub fn put(&self, key: (i32, i32), lod: ChunkLod) -> bool {
        let mut chunks = self.lock();
        if chunks.get(&key).is_some_and(|held| **held == lod) {
            return false;
        }
        chunks.insert(key, Arc::new(lod));
        true
    }
}

/// The land as the seed makes it, where no chunk was ever loaded.
pub struct Land {
    pub generator: Generator,
    pub colors: Arc<ColorMaps>,
}

/// BiomeGenBase's snow and ice, and sand as the map has it.
const SNOW: u32 = 0xEBEFEF;
const ICE: u32 = 0x7CACFD;
const SAND: u32 = 0xDDD7A0;
/// World's sea level: water fills the land below it.
const SEA: i32 = 64;

impl Land {
    /// The grid's height at a point of it, worked out once for a tile.
    fn grid(&self, memo: &mut HashMap<(i32, i32), f32>, gx: i32, gz: i32) -> f32 {
        *memo
            .entry((gx, gz))
            .or_insert_with(|| self.generator.grid_height(gx, gz))
    }

    /// The cell of `level` whose corner of least x and z is the block `x`, `z`.
    fn cell(&self, memo: &mut HashMap<(i32, i32), f32>, x: i32, z: i32, level: u8) -> Cell {
        let size = 1 << level;
        let (mid_x, mid_z) = (x + size / 2, z + size / 2);
        let height = if level >= 2 {
            self.grid(memo, (mid_x + 2) >> 2, (mid_z + 2) >> 2)
        } else {
            // Between the grid's points the land slopes evenly, as generateTerrain's does.
            let (gx, gz) = (mid_x >> 2, mid_z >> 2);
            let (fx, fz) = ((mid_x & 3) as f32 / 4., (mid_z & 3) as f32 / 4.);
            let west = self.grid(memo, gx, gz) * (1. - fz) + self.grid(memo, gx, gz + 1) * fz;
            let east =
                self.grid(memo, gx + 1, gz) * (1. - fz) + self.grid(memo, gx + 1, gz + 1) * fz;
            west * (1. - fx) + east * fx
        };
        let height = height.round() as i32;
        let (temperature, humidity) = self.generator.climate.at(mid_x, mid_z);
        if height < SEA {
            let color = if temperature < 0.5 {
                rgb(ICE)
            } else {
                FAR_WATER
            };
            return Cell::new(SEA, color);
        }
        let biome = Biome::at(temperature, humidity);
        if biome == Biome::Desert || height <= SEA + 2 && self.generator.sandy(mid_x, mid_z) {
            return Cell::new(height, rgb(SAND));
        }
        let ground = if temperature < 0.5 {
            rgb(SNOW)
        } else {
            self.colors
                .color(false, temperature, humidity)
                .map(|c| c * FAR_GRASS)
        };
        // BiomeGenBase's trees, as the share of the ground their leaves cover.
        let cover = match biome {
            Biome::Forest | Biome::Rainforest | Biome::Taiga => 0.5,
            Biome::SeasonalForest => 0.25,
            Biome::Swampland | Biome::Savanna | Biome::Shrubland => 0.06,
            Biome::Plains | Biome::Tundra | Biome::Desert => 0.,
        };
        if cover == 0. {
            return Cell::new(height, ground);
        }
        let leaves = if biome == Biome::Taiga {
            rgb(0x619961)
        } else {
            self.colors.color(true, temperature, humidity)
        }
        .map(|c| c * 0.5);
        if level >= 3 {
            // A cell this wide holds trees and ground between them: something of both.
            let mixed = std::array::from_fn(|i| ground[i] + (leaves[i] - ground[i]) * cover);
            return Cell::new(height + (cover * 5.).round() as i32, mixed);
        }
        // Finer cells are a tree's crown or the ground, as chance has it for the crown's
        // place: crowns are some four blocks across.
        let crown = 4 >> level;
        let chance = hash(x.div_euclid(size * crown), z.div_euclid(size * crown));
        if f64::from(chance & 0xFFFF) / 65536. < f64::from(cover) {
            Cell::new(height + 4 + (chance >> 16 & 1) as i32, leaves)
        } else {
            Cell::new(height, ground)
        }
    }
}

/// A number for a place, the same each time.
fn hash(x: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ h >> 12
}

/// A corner of a tile's mesh: where it is from the tile's corner of least x and z at
/// height 0, in blocks, and its colour with its face's shade in it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct LodVertex {
    pub position: [f32; 3],
    pub color: [u8; 4],
}

/// A tile ready to draw: four corners a face.
pub struct TileMesh {
    pub key: TileKey,
    pub vertices: Vec<LodVertex>,
    /// The lowest and the highest its faces reach.
    pub heights: (f32, f32),
}

/// The most faces a tile can have: a top and four sides for every cell.
pub const MAX_FACES: usize = (TILE * TILE * 5) as usize;

/// A tile's cells with a ring of its neighbours' around them, 34 by 34.
const RING: usize = TILE as usize + 2;

/// Reads the cells of a tile and the ring around it: from the chunks kept, and else from
/// the land as generated, if it can be.
pub fn tile_cells(key: TileKey, store: &Store, land: Option<&Land>) -> Vec<Cell> {
    let (origin_x, origin_z) = key.origin();
    let size = key.cell();
    let place = |index: usize| {
        (
            origin_x + ((index / RING) as i32 - 1) * size,
            origin_z + ((index % RING) as i32 - 1) * size,
        )
    };
    // The store is held only to look the chunks up: the generating is done after.
    let kept: Vec<Option<Arc<ChunkLod>>> = {
        let chunks = store.lock();
        (0..RING * RING)
            .map(|index| {
                let (x, z) = place(index);
                chunks
                    .get(&((x + size / 2) >> 4, (z + size / 2) >> 4))
                    .cloned()
            })
            .collect()
    };
    let mut memo = HashMap::new();
    kept.into_iter()
        .enumerate()
        .map(|(index, chunk)| {
            let (x, z) = place(index);
            match (chunk, land) {
                (Some(chunk), _) => chunk.cell(key.level, x + size / 2, z + size / 2),
                (None, Some(land)) => land.cell(&mut memo, x, z, key.level),
                (None, None) => Cell::default(),
            }
        })
        .collect()
}

/// Notch's shade for a block's faces: the top's whole light, 0.8 of it north and south,
/// 0.6 east and west.
const SHADES: [f32; 3] = [1., 0.6, 0.8];

/// The mesh of a tile from its cells and the ring around them (`tile_cells`): a top for
/// each run of like cells, and a side wherever a cell stands above its neighbour. At the
/// tile's edge the sides go further down, to close what a coarser neighbour leaves open.
pub fn tile_mesh(key: TileKey, cells: &[Cell]) -> TileMesh {
    let size = key.cell() as f32;
    let at = |x: i32, z: i32| cells[(x + 1) as usize * RING + (z + 1) as usize];
    let mut vertices = Vec::new();
    let mut heights = (f32::MAX, f32::MIN);
    let mut face = |corners: [[f32; 3]; 4], cell: Cell, shade: f32| {
        let color = cell.rgb.map(|c| (f32::from(c) * shade) as u8);
        for [x, y, z] in corners {
            heights = (heights.0.min(y), heights.1.max(y));
            vertices.push(LodVertex {
                position: [x * size, y, z * size],
                color: [color[0], color[1], color[2], 255],
            });
        }
    };
    let mut done = [false; (TILE * TILE) as usize];
    let mark = |x: i32, z: i32| (x * TILE + z) as usize;
    for x in 0..TILE {
        for z in 0..TILE {
            let cell = at(x, z);
            if done[mark(x, z)] || cell.height == 0 {
                continue;
            }
            // As far along z as the cells are alike, then as far along x as whole rows are.
            let mut deep = 1;
            while z + deep < TILE && !done[mark(x, z + deep)] && at(x, z + deep) == cell {
                deep += 1;
            }
            let mut wide = 1;
            while x + wide < TILE
                && (z..z + deep).all(|z| !done[mark(x + wide, z)] && at(x + wide, z) == cell)
            {
                wide += 1;
            }
            for x in x..x + wide {
                for z in z..z + deep {
                    done[mark(x, z)] = true;
                }
            }
            let (x0, z0, x1, z1) = (x as f32, z as f32, (x + wide) as f32, (z + deep) as f32);
            let y = f32::from(cell.height);
            face(
                [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]],
                cell,
                SHADES[0],
            );
        }
    }
    let skirt = (2 << key.level).min(32);
    for x in 0..TILE {
        for z in 0..TILE {
            let cell = at(x, z);
            if cell.height == 0 {
                continue;
            }
            let top = f32::from(cell.height);
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, nz) = (x + dx, z + dz);
                let beside = i32::from(at(nx, nz).height);
                let edge = !(0..TILE).contains(&nx) || !(0..TILE).contains(&nz);
                let bottom = if edge {
                    (beside.min(i32::from(cell.height)) - skirt).max(0)
                } else {
                    beside
                } as f32;
                if bottom >= top {
                    continue;
                }
                let (x0, z0) = (x as f32, z as f32);
                let (x1, z1) = (x0 + 1., z0 + 1.);
                let (corners, shade) = match (dx, dz) {
                    (-1, 0) => (
                        [
                            [x0, bottom, z0],
                            [x0, bottom, z1],
                            [x0, top, z1],
                            [x0, top, z0],
                        ],
                        SHADES[1],
                    ),
                    (1, 0) => (
                        [
                            [x1, bottom, z1],
                            [x1, bottom, z0],
                            [x1, top, z0],
                            [x1, top, z1],
                        ],
                        SHADES[1],
                    ),
                    (0, -1) => (
                        [
                            [x1, bottom, z0],
                            [x0, bottom, z0],
                            [x0, top, z0],
                            [x1, top, z0],
                        ],
                        SHADES[2],
                    ),
                    _ => (
                        [
                            [x0, bottom, z1],
                            [x1, bottom, z1],
                            [x1, top, z1],
                            [x0, top, z1],
                        ],
                        SHADES[2],
                    ),
                };
                face(corners, cell, shade);
            }
        }
    }
    if vertices.is_empty() {
        heights = (0., 0.);
    }
    TileMesh {
        key,
        vertices,
        heights,
    }
}

enum Job {
    Tile {
        key: TileKey,
        world: u32,
        store: Arc<Store>,
        land: Option<Arc<Land>>,
    },
    Chunk {
        key: (i32, i32),
        world: u32,
        chunk: Arc<Chunk>,
        store: Arc<Store>,
        tints: Arc<Tints>,
    },
}

enum Done {
    Tile(u32, TileMesh),
    /// A chunk was read; whether it shows otherwise than it did.
    Chunk(u32, (i32, i32), bool),
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    ready: Condvar,
    stop: AtomicBool,
}

impl Queue {
    fn push(&self, job: Job) {
        self.jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(job);
        self.ready.notify_one();
    }
    /// The next job, or nothing once the land is no longer wanted.
    fn next(&self) -> Option<Job> {
        let mut jobs = self
            .jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(job) = jobs.pop_front() {
                return Some(job);
            }
            jobs = self
                .ready
                .wait(jobs)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

fn work(queue: &Queue, done: &mpsc::Sender<Done>) {
    while let Some(job) = queue.next() {
        let result = match job {
            Job::Tile {
                key,
                world,
                store,
                land,
            } => {
                let cells = tile_cells(key, &store, land.as_deref());
                Done::Tile(world, tile_mesh(key, &cells))
            }
            Job::Chunk {
                key,
                world,
                chunk,
                store,
                tints,
            } => {
                let lod = ChunkLod::read(&chunk, key.0, key.1, &tints);
                // The chunk is let go before the game next changes it, where it can be.
                drop(chunk);
                Done::Chunk(world, key, store.put(key, lod))
            }
        };
        if done.send(result).is_err() {
            break;
        }
    }
}

/// The world the land is of: nothing is kept from one to the next.
#[derive(Clone)]
pub struct World {
    pub seed: i64,
    pub colors: Arc<ColorMaps>,
}

/// What the renderer is to do with its tiles after an update.
#[derive(Default)]
pub struct LodChanges {
    /// Every tile is to be forgotten first: the world or what was asked changed.
    pub reset: bool,
    /// Tiles built, new or again.
    pub built: Vec<TileMesh>,
    /// Tiles no longer needed.
    pub dropped: Vec<TileKey>,
    /// The tiles to draw from now on, if that changed. The others are held until dropped:
    /// a tile stands in for those that replace it until all of them are built.
    pub shown: Option<Vec<TileKey>>,
}

/// The land around the camera: which tiles are wanted and built, and the workers.
pub struct Lod {
    spec: LodSpec,
    queue: Arc<Queue>,
    done: mpsc::Receiver<Done>,
    workers: usize,
    /// Counts the worlds, so that what a worker made for the last one is told apart.
    world: u32,
    seed: Option<i64>,
    store: Arc<Store>,
    land: Option<Arc<Land>>,
    tints: Option<Arc<Tints>>,
    wanted: Vec<TileKey>,
    /// Where the camera was when the tiles were chosen.
    chosen_at: Option<(f64, f64)>,
    built: HashSet<TileKey>,
    /// Tiles a worker has, and chunks being read.
    building: HashSet<TileKey>,
    reading: usize,
    /// Built tiles whose chunks have changed, and since when.
    stale: BTreeMap<TileKey, Instant>,
    /// The loaded chunk last looked at.
    cursor: Option<(i32, i32)>,
    reset: bool,
}

impl Drop for Lod {
    fn drop(&mut self) {
        self.queue.stop.store(true, Ordering::Relaxed);
        self.queue.ready.notify_all();
    }
}

impl Lod {
    pub fn new(spec: LodSpec) -> Self {
        let queue = Arc::new(Queue::default());
        let (send, done) = mpsc::channel();
        let wanted = std::thread::available_parallelism().map_or(1, |n| n.get() / 4);
        let mut workers = 0;
        for _ in 0..wanted.clamp(1, 3) {
            let (queue, send) = (Arc::clone(&queue), send.clone());
            // Without a worker no land is built, and nothing else is the worse.
            let spawned = std::thread::Builder::new()
                .name("mod-lod".into())
                .spawn(move || work(&queue, &send));
            workers += usize::from(spawned.is_ok());
        }
        Self {
            spec,
            queue,
            done,
            workers,
            world: 0,
            seed: None,
            store: Arc::default(),
            land: None,
            tints: None,
            wanted: Vec::new(),
            chosen_at: None,
            built: HashSet::new(),
            building: HashSet::new(),
            reading: 0,
            stale: BTreeMap::new(),
            cursor: None,
            reset: true,
        }
    }

    /// What the mod asks for from now on.
    pub fn set_spec(&mut self, spec: LodSpec) {
        if spec != self.spec {
            self.spec = spec;
            self.chosen_at = None;
        }
    }

    /// Starts over for another world, or the same one with other colours.
    fn enter(&mut self, world: &World, climate: &Arc<Climate>) {
        self.world = self.world.wrapping_add(1);
        self.seed = Some(world.seed);
        self.store = Arc::default();
        self.land = Some(Arc::new(Land {
            generator: Generator::new(world.seed),
            colors: Arc::clone(&world.colors),
        }));
        self.tints = Some(Arc::new(Tints {
            climate: Arc::clone(climate),
            colors: Arc::clone(&world.colors),
        }));
        self.wanted.clear();
        self.chosen_at = None;
        self.built.clear();
        self.building.clear();
        self.reading = 0;
        self.stale.clear();
        self.cursor = None;
        self.reset = true;
        self.queue
            .jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    /// The land as it should be with the camera at `eye` in `world`, whose loaded chunks
    /// are `terrain`'s: looks at some of the chunks again, takes what the workers have
    /// finished, and asks them for the nearest tiles still missing.
    pub fn update(&mut self, eye: DVec3, world: &World, terrain: &Terrain) -> LodChanges {
        let same = self.seed == Some(world.seed)
            && self.tints.as_ref().is_some_and(|tints| {
                Arc::ptr_eq(&tints.colors, &world.colors)
                    && Arc::ptr_eq(&tints.climate, &terrain.lighting.climate)
            });
        if !same {
            self.enter(world, &terrain.lighting.climate);
        }
        let mut changes = LodChanges {
            reset: std::mem::take(&mut self.reset),
            ..Default::default()
        };
        let mut changed = changes.reset;
        let now = Instant::now();
        while let Ok(done) = self.done.try_recv() {
            match done {
                Done::Tile(world, mesh) if world == self.world => {
                    self.building.remove(&mesh.key);
                    changed |= self.built.insert(mesh.key);
                    changes.built.push(mesh);
                }
                Done::Chunk(world, key, differs) if world == self.world => {
                    self.reading = self.reading.saturating_sub(1);
                    if differs {
                        for &tile in self.built.iter().chain(&self.building) {
                            if tile.reads(key) {
                                self.stale.entry(tile).or_insert(now);
                            }
                        }
                    }
                }
                Done::Tile(..) | Done::Chunk(..) => {}
            }
        }
        self.read_chunks(terrain);
        if self
            .chosen_at
            .is_none_or(|(x, z)| (eye.x - x).hypot(eye.z - z) >= RESELECT)
        {
            self.wanted = select(self.spec, eye.x, eye.z);
            self.chosen_at = Some((eye.x, eye.z));
            changed = true;
        }
        if changed {
            // A tile built but no longer wanted stands in until all that replace it are built.
            let wanted: HashSet<TileKey> = self.wanted.iter().copied().collect();
            let missing: Vec<TileKey> = self
                .wanted
                .iter()
                .copied()
                .filter(|tile| !self.built.contains(tile))
                .collect();
            let (mut standing, mut dropped) = (Vec::new(), Vec::new());
            for &tile in &self.built {
                if wanted.contains(&tile) {
                    continue;
                }
                if missing.iter().any(|other| other.overlaps(tile)) {
                    standing.push(tile);
                } else {
                    dropped.push(tile);
                }
            }
            for tile in &dropped {
                self.built.remove(tile);
                self.stale.remove(tile);
            }
            let mut shown: Vec<TileKey> = self
                .wanted
                .iter()
                .copied()
                .filter(|tile| {
                    self.built.contains(tile) && !standing.iter().any(|old| old.overlaps(*tile))
                })
                .collect();
            shown.extend(&standing);
            changes.dropped = dropped;
            changes.shown = Some(shown);
        }
        self.ask(eye, now);
        changes
    }

    /// Hands the next few loaded chunks to the workers to be read, in turn: a chunk is
    /// read again every few seconds while it is loaded, so what is kept of it is as it was
    /// when the game let it go.
    fn read_chunks(&mut self, terrain: &Terrain) {
        let Some(tints) = &self.tints else {
            return;
        };
        if self.workers == 0 || self.reading > CHUNKS_A_TURN * 4 {
            return;
        }
        let after = match self.cursor {
            Some(key) => Bound::Excluded(key),
            None => Bound::Unbounded,
        };
        let mut last = None;
        for (&key, chunk) in terrain
            .chunks
            .range((after, Bound::Unbounded))
            .take(CHUNKS_A_TURN)
        {
            last = Some(key);
            self.reading += 1;
            self.queue.push(Job::Chunk {
                key,
                world: self.world,
                chunk: Arc::clone(chunk),
                store: Arc::clone(&self.store),
                tints: Arc::clone(tints),
            });
        }
        self.cursor = last;
    }

    /// Asks the workers for tiles: the nearest of those wanted and not built, and of those
    /// built whose chunks have since changed.
    fn ask(&mut self, eye: DVec3, now: Instant) {
        let room = (self.workers + 2).saturating_sub(self.building.len());
        if self.workers == 0 || room == 0 {
            return;
        }
        let mut next: Vec<TileKey> = self
            .wanted
            .iter()
            .copied()
            .filter(|tile| !self.built.contains(tile))
            .chain(
                self.stale
                    .iter()
                    .filter(|(_, since)| now.saturating_duration_since(**since) >= SETTLE)
                    .map(|(tile, _)| *tile),
            )
            .filter(|tile| !self.building.contains(tile))
            .collect();
        next.sort_by(|a, b| {
            a.distance(eye.x, eye.z)
                .total_cmp(&b.distance(eye.x, eye.z))
        });
        for key in next.into_iter().take(room) {
            self.stale.remove(&key);
            self.building.insert(key);
            self.queue.push(Job::Tile {
                key,
                world: self.world,
                store: Arc::clone(&self.store),
                land: self.land.clone(),
            });
        }
    }

    /// How many tiles are built and how many are wanted, for a mod to show.
    pub fn progress(&self) -> (usize, usize) {
        let built = self
            .wanted
            .iter()
            .filter(|tile| self.built.contains(tile))
            .count();
        (built, self.wanted.len())
    }
}

#[cfg(test)]
mod tests;
