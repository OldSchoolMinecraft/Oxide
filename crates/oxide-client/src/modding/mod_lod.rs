//! The land beyond the chunks, for a mod (`oxide.lod.set`): drawn out to a distance of
//! the mod's choosing, at less detail only where it is too far off to tell.
//!
//! The land is cut into square tiles of 64 by 64 cells. A tile of level 0 has cells one
//! block across, and each level above doubles them, so a tile of level 4 is a kilometre
//! wide. Around the camera the tiles form a quadtree: one is split into its four children
//! while the camera is nearer to it than a few of its own widths.
//!
//! A cell is a column: how high the land stands in it and what colour it shows from above,
//! and, where there is air under what stands highest (a tree's crown, an overhang), where
//! that air begins and the ground under it. Cells come from chunks, kept as they show
//! from afar (`Store`), and the chunks come from three places, as Distant Horizons has it:
//!
//! - those the game has had loaded, read as they were (`Job::Chunk`), and those in the
//!   world's own save that it has not had loaded since (`Saved`);
//! - those it never had, made by the world's own generator and decorated by its own
//!   populate on a worker (`generate`), so that hills, lakes and every tree are where the
//!   game will put them: within `GENERATED` blocks, nearest first;
//! - and until that is done, or farther off, a quick estimate (`Land`): the height the
//!   seed's noise gives the land at every fourth block, and the colour of its biome.
//!
//! The chunks kept are saved beside the game's data and read back the next time the world
//! is played. Singleplayer only: a server's world is not the client's to generate.
//!
//! Tiles are sampled and meshed on worker threads; the renderer draws them
//! (`renderer::lod`) wherever it has no chunk of its own.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    io::{Read, Write},
    ops::Bound,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, IVec3};
use web_time::{Duration, Instant};

use crate::{
    biome::{ColorMaps, rgb},
    block_update::{ChunkKey, Level, Ticks},
    chunk::Chunk,
    generation::{Biome, Generator},
    light_queue,
    nbt::Tag,
    terrain::Terrain,
    world_tick::Weather,
};

/// Cells along a tile's side.
pub const TILE: i32 = 64;
/// The coarsest tiles: 32 blocks a cell, 2048 a tile.
pub const MAX_LEVEL: u8 = 5;
/// The nearest and the farthest a mod may have the land drawn to, in blocks.
pub const MIN_DISTANCE: f32 = 128.;
pub const MAX_DISTANCE: f32 = 4096.;
/// The least and the most detail a mod may ask for.
pub const MIN_DETAIL: f32 = 0.25;
pub const MAX_DETAIL: f32 = 2.;
/// A tile is split while the camera is nearer than this many of its widths, at detail 1:
/// cells of one block reach 512 blocks, of two 1024, of four 2048.
const SPLIT: f64 = 4.;
/// How far off the chunks are generated for real, at detail 1: as far as cells of four
/// blocks reach. Past it the land is the estimate.
const GENERATED: f32 = 2048.;
/// The camera moves this far before the tiles are chosen again, and this far before the
/// chunks to generate are.
const RESELECT: f64 = 8.;
const REPLAN: f64 = 64.;
/// Loaded chunks looked at again each update, in turn.
const CHUNKS_A_TURN: usize = 4;
/// A tile whose chunks changed is built again this long after the first change.
const SETTLE: Duration = Duration::from_millis(1000);
/// Chunks are generated in squares of this many a side.
const BATCH: i32 = 8;
/// Chunks along a saved region's side, and how often what has changed is saved.
const REGION: i32 = 32;
const SAVE_EVERY: Duration = Duration::from_secs(15);

/// What a mod asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodSpec {
    /// How far the land is drawn, in blocks.
    pub distance: f32,
    /// How far each level of detail reaches beside the default: 2 is twice as far.
    pub detail: f32,
}

impl LodSpec {
    /// How far off chunks are generated for real.
    fn generated(self) -> f64 {
        f64::from((GENERATED * self.detail).min(self.distance))
    }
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
    /// The chunks that have a column in the tile or in the ring of cells around it: the
    /// least and the most of them, along x and along z.
    fn chunks(self) -> [(i32, i32); 2] {
        let (min_x, min_z) = self.origin();
        let (cell, side) = (self.cell(), self.side());
        [min_x, min_z].map(|min| ((min - cell) >> 4, (min + side + cell - 1) >> 4))
    }
    /// Whether the chunk is one of those.
    fn reads(self, (cx, cz): (i32, i32)) -> bool {
        let [x, z] = self.chunks();
        (x.0..=x.1).contains(&cx) && (z.0..=z.1).contains(&cz)
    }
}

/// The tiles to draw around a camera at `x`, `z`.
pub fn select(spec: LodSpec, x: f64, z: f64) -> Vec<TileKey> {
    let reach = f64::from(spec.distance);
    let split = SPLIT * f64::from(spec.detail);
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

/// A column of the land, as the faces it shows from afar. `height` is one above its highest
/// block (0 where there is nothing) and `top` the terrain atlas tile of that block's top.
/// Its sides are `bands` from the top down, each a tile and how many blocks of it, and
/// `deep` below them: a grass block's side, three of dirt, then stone. `tint` is the
/// biome's colour for those of its tiles that take one (grass, leaves).
///
/// Where there is air under what stands highest (a tree's crown, an overhang), `bottom` is
/// where that begins (its lowest block) and `under`, `under_top`, `under_side` and
/// `under_tint` are the land below the air, as `height`, `top`, the sides and `tint` are;
/// else `bottom` and `under` are 0 and the column is whole from `height` down.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct Cell {
    pub height: u8,
    pub top: u8,
    pub tint: [u8; 3],
    pub bands: [[u8; 2]; 3],
    pub deep: u8,
    pub bottom: u8,
    pub under: u8,
    pub under_top: u8,
    pub under_tint: [u8; 3],
    pub under_side: u8,
    /// `WATER` if its top is water's, which lies an eighth of a block low. `under` and
    /// `under_top` are then the bed seen through it, no deeper than `DEPTHS` blocks.
    pub flags: u8,
}

pub const WATER: u8 = 1;
/// Water this deep lets no more of its bed through than water deeper still: Beta's light
/// is gone three levels a block.
const DEPTHS: u8 = 5;

/// A column of water `height` high, over a bed of the tile `bed` that is `floor` high.
fn sea(height: i32, floor: i32, bed: u8) -> Cell {
    let height = height.clamp(1, 128) as u8;
    let depth = (i32::from(height) - floor).clamp(1, i32::from(DEPTHS)) as u8;
    let water = [(tiles::WATER, 255)];
    Cell {
        flags: WATER,
        under: height - depth,
        // Too deep to tell what the bed is: one tile for all of it, so the sea is one face.
        under_top: if depth == DEPTHS { tiles::DIRT } else { bed },
        ..Cell::stacked(i32::from(height), tiles::WATER, WHITE, &water, tiles::WATER)
    }
}

/// The terrain atlas tiles the land is made of where it is estimated, and those that are
/// drawn in a way of their own.
pub mod tiles {
    pub const GRASS: u8 = 0;
    pub const STONE: u8 = 1;
    pub const DIRT: u8 = 2;
    pub const GRASS_SIDE: u8 = 3;
    pub const SAND: u8 = 18;
    pub const LOG: u8 = 20;
    pub const LEAVES: u8 = 52;
    pub const SNOW: u8 = 66;
    pub const ICE: u8 = 67;
    pub const SNOWY_SIDE: u8 = 68;
    pub const PINE_LOG: u8 = 116;
    pub const PINE_LEAVES: u8 = 132;
    pub const SANDSTONE_SIDE: u8 = 192;
    pub const WATER: u8 = 205;

    /// Whether the tile is drawn in its biome's colour: grass, a grass block's side (whose
    /// overlay is) and leaves, Fancy's and Fast's.
    pub fn tinted(tile: u8) -> bool {
        matches!(tile, GRASS | GRASS_SIDE | 52 | 53 | 132 | 133)
    }
}

/// No tint.
const WHITE: [u8; 3] = [255; 3];
/// ColorizerFoliage's pine and birch.
const PINE: u32 = 0x619961;
const BIRCH: u32 = 0x80A755;

fn bytes(color: [f32; 3]) -> [u8; 3] {
    color.map(|c| (c.clamp(0., 1.) * 255.) as u8)
}

impl Cell {
    /// A whole column `height` high: its top's tile, its tint, and its sides from the top
    /// down, each a tile and how many blocks of it, with `deep` below them.
    fn stacked(height: i32, top: u8, tint: [u8; 3], sides: &[(u8, u8)], deep: u8) -> Self {
        let mut bands = [[0; 2]; 3];
        for (band, &(tile, tall)) in bands.iter_mut().zip(sides) {
            *band = [tile, tall];
        }
        Self {
            height: height.clamp(1, 128) as u8,
            top,
            tint,
            bands,
            deep,
            under_tint: WHITE,
            ..Self::default()
        }
    }
    /// How high it is whole from the ground up: all of it, or what is under the air.
    fn ground(self) -> u8 {
        if self.bottom > 0 {
            self.under
        } else {
            self.height
        }
    }
    /// The tile of its sides `depth` blocks under its top.
    fn side(self, mut depth: i32) -> u8 {
        for [tile, tall] in self.bands {
            if tall == 0 {
                break;
            }
            if depth < i32::from(tall) {
                return tile;
            }
            depth -= i32::from(tall);
        }
        self.deep
    }
    /// The tile of the underside of what it holds over air.
    fn underside(self) -> u8 {
        self.side(i32::from(self.height) - i32::from(self.bottom) - 1)
    }
    /// Whether the two show alike from above and below, whatever their sides are: their
    /// tops can then be one face.
    fn level_with(self, other: Self) -> bool {
        (self.height, self.top, self.tint, self.flags)
            == (other.height, other.top, other.tint, other.flags)
            && (self.bottom, self.under) == (other.bottom, other.under)
            && (self.under_top, self.under_tint) == (other.under_top, other.under_tint)
            && (self.bottom == 0 || self.underside() == other.underside())
    }
}

/// What a block is to the land seen from afar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Looked through: air, glass, plants, torches, fences and the like.
    Hidden,
    /// A cube, or near enough to one.
    Solid,
    Leaves,
    Water,
    /// A layer of snow: a cover on the block under it, not a block of its own.
    Snow,
}

/// A block's kind, and the tiles of its top and of its sides.
#[derive(Clone, Copy)]
struct Look {
    kind: Kind,
    top: u8,
    side: u8,
}

/// Every block's look, by its id and metadata: the tiles are the mesher's own
/// (`mesh::material`), so the far land is textured as the chunks are.
fn looks() -> &'static [Look] {
    static LOOKS: std::sync::OnceLock<Vec<Look>> = std::sync::OnceLock::new();
    LOOKS.get_or_init(|| {
        use crate::{block, mesh};
        let face = |normal: IVec3| {
            mesh::FACES
                .iter()
                .find(|face| face.normal == normal)
                .expect("a cube has a face each way")
        };
        let (up, across) = (face(IVec3::Y), face(IVec3::NEG_Z));
        (0..=255_u8)
            .flat_map(|id| (0..16_u8).map(move |state| (id, state)))
            .map(|(id, state)| {
                let kind = match id {
                    block::SNOW => Kind::Snow,
                    block::LEAVES => Kind::Leaves,
                    block::WATER_MOVING | block::WATER_STILL => Kind::Water,
                    block::ICE
                    | block::LAVA_MOVING
                    | block::LAVA_STILL
                    | block::SLAB
                    | block::WOOD_STAIR
                    | block::COBBLESTONE_STAIR
                    | block::CACTUS
                    | 60 => Kind::Solid,
                    id if block::material::is_opaque_cube(id) => Kind::Solid,
                    _ => Kind::Hidden,
                };
                let tile = |face: &mesh::Face| mesh::material(id, state, face).0;
                let (top, side) = match kind {
                    // Still water's tile all round: its flowing tile is two tiles wide.
                    Kind::Water => (tiles::WATER, tiles::WATER),
                    _ => (tile(up), tile(across)),
                };
                Look { kind, top, side }
            })
            .collect()
    })
}

/// What stands over air is told from the land under it only when it is no thicker than
/// this: a crown or a ledge, not a hill with a cave in it. And how far down a column's
/// sides are read: past it they are as the last read.
const THICKEST: usize = 16;
const DEEPEST: usize = 24;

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

    /// Reads the chunk at (`cx`, `cz`) of `land`'s world.
    pub fn read(chunk: &Chunk, cx: i32, cz: i32, land: &Land) -> Self {
        let looks = looks();
        let hidden = looks[0];
        let mut cells = Box::new([Cell::default(); CELLS]);
        // The climate changes slowly: one reading serves four blocks by four.
        let mut climate = [([0.; 3], [0.; 3]); 16];
        for (i, tint) in climate.iter_mut().enumerate() {
            let (x, z) = ((i / 4) as i32 * 4 + 2, (i % 4) as i32 * 4 + 2);
            *tint = land.tints(cx * 16 + x, cz * 16 + z);
        }
        for x in 0..16 {
            for z in 0..16 {
                let (grass, foliage) = climate[(x / 4) * 4 + z / 4];
                let column = (x * 16 + z) * 128;
                let id = |y: usize| chunk.block[column + y];
                let look = |y: usize| match id(y) {
                    0 => hidden,
                    id => looks[usize::from(id) << 4 | usize::from(chunk.metadata.get(column + y))],
                };
                // The biome's colour for a block that takes one.
                let tint = |y: usize| match id(y) {
                    crate::block::GRASS => Some(bytes(grass)),
                    crate::block::LEAVES => Some(bytes(match chunk.metadata.get(column + y) & 3 {
                        1 => rgb(PINE),
                        2 => rgb(BIRCH),
                        _ => foliage,
                    })),
                    _ => None,
                };
                // The highest block that shows at or under `from`, and whether a layer of
                // snow lies on it.
                let highest = |from: usize| {
                    (0..=from).rev().find_map(|y| match look(y).kind {
                        Kind::Hidden => None,
                        Kind::Snow => (y > 0
                            && matches!(look(y - 1).kind, Kind::Solid | Kind::Leaves))
                        .then(|| (y - 1, true)),
                        _ => Some((y, false)),
                    })
                };
                let snowy = |y: usize, snowed: bool| snowed && id(y) == crate::block::GRASS;
                let Some((top, snowed)) = highest(127) else {
                    continue;
                };
                let first = look(top);
                let mut cell = Cell {
                    height: top as u8 + 1,
                    top: if snowed { tiles::SNOW } else { first.top },
                    tint: WHITE,
                    under_tint: WHITE,
                    ..Cell::default()
                };
                if first.kind == Kind::Water {
                    // The sea is alike all the way down; what shows of it is its bed.
                    let bed = (0..top).rev().find(|&y| look(y).kind != Kind::Water);
                    let floor = bed.map_or(0, |y| y as i32 + 1);
                    let tile = bed
                        .map(look)
                        .filter(|bed| bed.kind != Kind::Hidden)
                        .map_or(tiles::DIRT, |bed| bed.top);
                    cells[x * 16 + z] = sea(top as i32 + 1, floor, tile);
                    continue;
                }
                // Down through what it stands on, to the first air under it: its sides,
                // run by run.
                let (mut tinted, mut runs, mut deep, mut air) = (false, 0, None, None);
                for y in (0..=top).rev() {
                    let below = look(y);
                    if matches!(below.kind, Kind::Hidden | Kind::Snow) {
                        air = Some(y);
                        break;
                    }
                    if !tinted && let Some(color) = tint(y) {
                        cell.tint = color;
                        tinted = true;
                    }
                    let side = if y == top && snowy(y, snowed) {
                        tiles::SNOWY_SIDE
                    } else {
                        below.side
                    };
                    if deep.is_some() || top - y > DEEPEST {
                        if top - y > THICKEST {
                            break;
                        }
                    } else if runs > 0
                        && cell.bands[runs - 1] == [side, cell.bands[runs - 1][1]]
                        && cell.bands[runs - 1][1] < 255
                    {
                        cell.bands[runs - 1][1] += 1;
                    } else if runs < 3 {
                        cell.bands[runs] = [side, 1];
                        runs += 1;
                    } else {
                        deep = Some(side);
                    }
                }
                cell.deep = deep.unwrap_or(cell.bands[runs.saturating_sub(1)][0]);
                if let Some(air) = air.filter(|air| top - air <= THICKEST) {
                    cell.bottom = air as u8 + 1;
                    if let Some((ground, snowed)) = highest(air) {
                        let under = look(ground);
                        cell.under = ground as u8 + 1;
                        cell.under_top = if snowed { tiles::SNOW } else { under.top };
                        cell.under_side = if snowy(ground, snowed) {
                            tiles::SNOWY_SIDE
                        } else {
                            under.side
                        };
                        cell.under_tint = tint(ground).unwrap_or(WHITE);
                    }
                }
                cells[x * 16 + z] = cell;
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

/// A chunk kept, and whether the game had it loaded: if not, it is as generated.
#[derive(Clone)]
struct Kept {
    lod: Arc<ChunkLod>,
    seen: bool,
}

#[derive(Default)]
struct Chunks {
    kept: HashMap<(i32, i32), Kept>,
    /// The regions read from their files, or found to have none.
    read: HashSet<(i32, i32)>,
    /// The regions changed since they were saved.
    changed: BTreeSet<(i32, i32)>,
}

/// The chunks of a world as they show from afar: those the game has had loaded, and those
/// generated in their place. Saved in files of 32 by 32 chunks under `folder`, if it has one.
#[derive(Default)]
pub struct Store {
    chunks: Mutex<Chunks>,
    folder: Option<PathBuf>,
    /// Tells this world's files, with these colours, from any others of the same name.
    stamp: u64,
}

const MAGIC: &[u8; 8] = b"OXLOD\x04\0\0";
/// A region file's chunk is not there, was generated, or was loaded by the game.
const ABSENT: u8 = 0;
const GENERATED_CHUNK: u8 = 1;
const SEEN_CHUNK: u8 = 2;

fn region_of((cx, cz): (i32, i32)) -> (i32, i32) {
    (cx.div_euclid(REGION), cz.div_euclid(REGION))
}

impl Store {
    pub fn new(folder: Option<PathBuf>, stamp: u64) -> Self {
        Self {
            chunks: Mutex::default(),
            folder,
            stamp,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Chunks> {
        self.chunks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keeps `lod` for the chunk: as the game had it loaded if `seen`, and else as
    /// generated, which never takes the place of one the game had. False if the chunk
    /// shows as it did.
    pub fn put(&self, key: (i32, i32), lod: ChunkLod, seen: bool) -> bool {
        let mut chunks = self.lock();
        if let Some(held) = chunks.kept.get_mut(&key) {
            if held.seen && !seen {
                return false;
            }
            if *held.lod == lod {
                if seen && !held.seen {
                    held.seen = true;
                    chunks.changed.insert(region_of(key));
                }
                return false;
            }
        }
        chunks.kept.insert(
            key,
            Kept {
                lod: Arc::new(lod),
                seen,
            },
        );
        chunks.changed.insert(region_of(key));
        true
    }

    fn path(&self, (rx, rz): (i32, i32)) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(format!("r.{rx}.{rz}.lod")))
    }

    /// Reads the region's file, once: its chunks are kept unless newer ones are.
    fn read(&self, region: (i32, i32)) {
        if self.lock().read.contains(&region) {
            return;
        }
        let saved = self
            .path(region)
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|file| parse_region(&file, self.stamp));
        let mut chunks = self.lock();
        chunks.read.insert(region);
        for (index, lod, seen) in saved.into_iter().flatten() {
            let key = (
                region.0 * REGION + index as i32 / REGION,
                region.1 * REGION + index as i32 % REGION,
            );
            chunks.kept.entry(key).or_insert(Kept {
                lod: Arc::new(lod),
                seen,
            });
        }
    }

    /// Reads the files of every region the chunks from `min` to `max` lie in.
    fn read_around(&self, min: (i32, i32), max: (i32, i32)) {
        if self.folder.is_none() {
            return;
        }
        let (min, max) = (region_of(min), region_of(max));
        for rx in min.0..=max.0 {
            for rz in min.1..=max.1 {
                self.read((rx, rz));
            }
        }
    }

    /// Writes the region's file from the chunks kept now.
    fn save(&self, region: (i32, i32)) -> std::io::Result<()> {
        let Some(path) = self.path(region) else {
            return Ok(());
        };
        // What the file holds and the game has not asked for since is not to be lost.
        self.read(region);
        let mut body = Vec::new();
        {
            let chunks = self.lock();
            for index in 0..REGION * REGION {
                let key = (
                    region.0 * REGION + index / REGION,
                    region.1 * REGION + index % REGION,
                );
                match chunks.kept.get(&key) {
                    None => body.push(ABSENT),
                    Some(kept) => {
                        body.push(if kept.seen {
                            SEEN_CHUNK
                        } else {
                            GENERATED_CHUNK
                        });
                        body.extend_from_slice(bytemuck::cast_slice(&kept.lod.0[..]));
                    }
                }
            }
        }
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&self.stamp.to_le_bytes());
        let mut packer = flate2::write::ZlibEncoder::new(file, flate2::Compression::fast());
        packer.write_all(&body)?;
        let file = packer.finish()?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Written beside it and moved over it, so a file is never left half written.
        let partial = path.with_extension("part");
        std::fs::write(&partial, file)?;
        std::fs::rename(partial, path)
    }

    /// The regions changed since this was last asked.
    fn take_changed(&self) -> BTreeSet<(i32, i32)> {
        if self.folder.is_none() {
            return BTreeSet::new();
        }
        std::mem::take(&mut self.lock().changed)
    }

    /// Saves every region changed, now. For when the world is left.
    fn save_changed(&self) {
        for region in self.take_changed() {
            if let Err(error) = self.save(region) {
                eprintln!("The far land's region {region:?} was not saved: {error}");
            }
        }
    }
}

/// A region file's chunks: each one's place in the region, and whether the game had it
/// loaded. Nothing if the file is another world's, another version's or damaged.
fn parse_region(file: &[u8], stamp: u64) -> Option<Vec<(usize, ChunkLod, bool)>> {
    let body = file.strip_prefix(MAGIC)?;
    let (stamped, packed) = body.split_at_checked(8)?;
    if stamped != stamp.to_le_bytes() {
        return None;
    }
    let most = (REGION * REGION) as usize * (1 + CELLS * size_of::<Cell>());
    let mut body = Vec::new();
    flate2::read::ZlibDecoder::new(packed)
        .take(most as u64 + 1)
        .read_to_end(&mut body)
        .ok()?;
    let mut rest = body.as_slice();
    let mut chunks = Vec::new();
    for index in 0..(REGION * REGION) as usize {
        let (&kind, after) = rest.split_first()?;
        rest = after;
        if kind == ABSENT {
            continue;
        }
        let (cells, after) = rest.split_at_checked(CELLS * size_of::<Cell>())?;
        rest = after;
        let mut lod = Box::new([Cell::default(); CELLS]);
        bytemuck::cast_slice_mut::<Cell, u8>(&mut lod[..]).copy_from_slice(cells);
        chunks.push((index, ChunkLod(lod), kind == SEEN_CHUNK));
    }
    rest.is_empty().then_some(chunks)
}

/// What tells a world's saved chunks from another's: its seed and its biome colours.
fn stamp(seed: i64, colors: &ColorMaps) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
        }
    };
    feed(&seed.to_le_bytes());
    for map in [&colors.grass, &colors.foliage].into_iter().flatten() {
        feed(map.as_raw());
    }
    hash
}

/// The world's generator and its biome colours: the land as the seed makes it. And where
/// its save is, if it has one: a chunk saved there is as it was left, not as generated.
pub struct Land {
    pub generator: Generator,
    pub colors: Arc<ColorMaps>,
    /// The level's folder, which holds `region`.
    pub level: Option<PathBuf>,
}

/// The world's saved chunks, read without the game's knowing: its region files are opened
/// to read only, beside whatever the game has them open for. A chunk the game is writing
/// at that moment reads as damaged, and so as not there: it is generated instead, and
/// read as it is once the game has it loaded.
/// A region file of the save, open to read, and its table of where its chunks are.
type SavedRegion = (std::fs::File, Vec<u32>);

struct Saved<'a> {
    level: &'a std::path::Path,
    /// The region files looked at: each one's file and its table of chunks, if it is there.
    regions: HashMap<(i32, i32), Option<SavedRegion>>,
}

impl Saved<'_> {
    /// The chunk as it was saved, if it was, and populate had been through it: one saved
    /// at the edge of what was loaded has no trees yet, and is better generated.
    fn chunk(&mut self, key: (i32, i32)) -> Option<Arc<Chunk>> {
        use std::io::{Seek, SeekFrom};
        const SECTOR: u64 = 4096;
        let level = self.level;
        let (file, table) = self
            .regions
            .entry(region_of(key))
            .or_insert_with(|| {
                let mut file = std::fs::File::open(crate::region_file::path(level, key)).ok()?;
                let mut header = vec![0; SECTOR as usize];
                file.read_exact(&mut header).ok()?;
                let table = header
                    .chunks_exact(4)
                    .map(|entry| u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]))
                    .collect();
                Some((file, table))
            })
            .as_mut()?;
        let entry = table[(key.0 & 31) as usize + (key.1 & 31) as usize * 32];
        let (start, sectors) = (u64::from(entry >> 8), u64::from(entry & 255));
        if start < 2 || sectors == 0 {
            return None;
        }
        file.seek(SeekFrom::Start(start * SECTOR)).ok()?;
        let mut head = [0; 5];
        file.read_exact(&mut head).ok()?;
        let length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        if length < 2 || length > sectors * SECTOR {
            return None;
        }
        let mut packed = vec![0; length as usize - 1];
        file.read_exact(&mut packed).ok()?;
        let mut data = Vec::new();
        // A chunk's NBT is some 90 KiB: what claims to be far more is damage.
        let most = 1 << 22;
        match head[4] {
            1 => flate2::read::GzDecoder::new(&packed[..])
                .take(most)
                .read_to_end(&mut data)
                .ok()?,
            2 => flate2::read::ZlibDecoder::new(&packed[..])
                .take(most)
                .read_to_end(&mut data)
                .ok()?,
            _ => return None,
        };
        let root = crate::nbt::read(&mut &data[..]).ok()?;
        let level = root.compound("Level")?;
        let (blocks, states) = (level.bytes("Blocks"), level.bytes("Data"));
        if blocks.len() != 32768 || states.len() != 16384 || level.byte("TerrainPopulated") == 0 {
            return None;
        }
        let mut chunk = Chunk::new();
        let held = Arc::make_mut(&mut chunk);
        held.block.copy_from_slice(blocks);
        held.metadata.inner.copy_from_slice(states);
        Some(chunk)
    }
}

/// World's sea level: water fills the land below it.
const SEA: i32 = 64;

impl Land {
    /// The grass and the leaf colour of a column.
    fn tints(&self, x: i32, z: i32) -> ([f32; 3], [f32; 3]) {
        let (temperature, humidity) = self.generator.climate.at(x, z);
        (
            self.colors.color(false, temperature, humidity),
            self.colors.color(true, temperature, humidity),
        )
    }

    /// The grid's height at a point of it, worked out once for a tile.
    fn grid(&self, memo: &mut HashMap<(i32, i32), f32>, gx: i32, gz: i32) -> f32 {
        *memo
            .entry((gx, gz))
            .or_insert_with(|| self.generator.grid_height(gx, gz))
    }

    /// An estimate of the cell of `level` whose corner of least x and z is the block `x`,
    /// `z`, without generating its chunk.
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
        let cold = temperature < 0.5;
        if height < SEA {
            return if cold {
                Cell::stacked(SEA, tiles::ICE, WHITE, &[(tiles::ICE, 1)], tiles::WATER)
            } else {
                sea(SEA, height, tiles::SAND)
            };
        }
        let biome = Biome::at(temperature, humidity);
        if biome == Biome::Desert || height <= SEA + 2 && self.generator.sandy(mid_x, mid_z) {
            let sides = [(tiles::SAND, 3), (tiles::SANDSTONE_SIDE, 2)];
            return Cell::stacked(height, tiles::SAND, WHITE, &sides, tiles::STONE);
        }
        // BiomeGenBase's trees, as the share of the ground their leaves cover: a cell is a
        // tree's crown or the ground, as chance has it for the crown's place. Crowns are
        // some four blocks across.
        let cover = match biome {
            Biome::Forest | Biome::Rainforest | Biome::Taiga => 0.5,
            Biome::SeasonalForest => 0.25,
            Biome::Swampland | Biome::Savanna | Biome::Shrubland => 0.06,
            Biome::Plains | Biome::Tundra | Biome::Desert => 0.,
        };
        let crown = (4 >> level).max(1);
        let chance = hash(x.div_euclid(size * crown), z.div_euclid(size * crown));
        let snow = |tile: u8| if cold { tiles::SNOW } else { tile };
        if f64::from(chance & 0xFFFF) / 65536. < cover {
            let (leaves, log, tint) = if biome == Biome::Taiga {
                (tiles::PINE_LEAVES, tiles::PINE_LOG, rgb(PINE))
            } else {
                let foliage = self.colors.color(true, temperature, humidity);
                (tiles::LEAVES, tiles::LOG, foliage)
            };
            let sides = [(leaves, 3), (log, 2), (tiles::GRASS_SIDE, 1)];
            let height = height + 4 + (chance >> 16 & 1) as i32;
            return Cell::stacked(height, snow(leaves), bytes(tint), &sides, tiles::DIRT);
        }
        let grass = bytes(self.colors.color(false, temperature, humidity));
        let side = if cold {
            tiles::SNOWY_SIDE
        } else {
            tiles::GRASS_SIDE
        };
        let sides = [(side, 1), (tiles::DIRT, 3)];
        Cell::stacked(height, snow(tiles::GRASS), grass, &sides, tiles::STONE)
    }
}

/// A number for a place, the same each time.
fn hash(x: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ h >> 12
}

/// Chunks in memory for the generator's populate to work in, as the world is while its
/// spawn area is made: a chunk asked for is generated. Light is not worked out: nothing
/// that shows from afar is placed by it.
struct Area<'a> {
    generator: &'a Generator,
    chunks: HashMap<ChunkKey, Arc<Chunk>>,
    populated: HashSet<ChunkKey>,
    lights: light_queue::Queue,
    ticks: Ticks,
}

impl Level for Area<'_> {
    fn loaded(&self, key: ChunkKey) -> bool {
        self.chunks.contains_key(&key)
    }
    fn chunk(&mut self, key: ChunkKey) -> &Chunk {
        let generator = self.generator;
        self.chunks
            .entry(key)
            .or_insert_with(|| generator.chunk(key.0, key.1))
    }
    fn chunk_mut(&mut self, key: ChunkKey) -> &mut Chunk {
        self.chunk(key);
        Arc::make_mut(self.chunks.get_mut(&key).expect("the chunk was just made"))
    }
    fn populated(&self, key: ChunkKey) -> bool {
        self.populated.contains(&key)
    }
    fn set_populated(&mut self, key: ChunkKey) {
        self.populated.insert(key);
    }
    fn add_tile_entity(&mut self, _key: ChunkKey, _tag: Tag) {}
    fn remove_tile_entity(&mut self, _p: IVec3) {}
    fn light_queue(&mut self) -> &mut light_queue::Queue {
        &mut self.lights
    }
    fn ticks(&mut self) -> &mut Ticks {
        &mut self.ticks
    }
    fn time(&self) -> i64 {
        0
    }
    fn weather(&self) -> Weather {
        Weather::default()
    }
    fn sky_subtracted(&self) -> i32 {
        0
    }
    fn biome(&self, x: i32, z: i32) -> Biome {
        Biome::of(&self.generator.climate, x, z)
    }
}

/// Generates the square of `BATCH` by `BATCH` chunks whose least are `batch` times
/// `BATCH`, as the game would: ChunkProviderGenerate's terrain and caves, then its
/// populate, for each chunk and for the three that decorate into it. Those the store
/// lacks are kept; one the world has saved is read from its save instead. Gives the chunks
/// that now show otherwise than they did.
pub fn generate(batch: (i32, i32), store: &Store, land: &Land) -> Vec<(i32, i32)> {
    let (x0, z0) = (batch.0 * BATCH, batch.1 * BATCH);
    store.read_around((x0, z0), (x0 + BATCH - 1, z0 + BATCH - 1));
    let wanted: Vec<(i32, i32)> = {
        let chunks = store.lock();
        (x0..x0 + BATCH)
            .flat_map(|cx| (z0..z0 + BATCH).map(move |cz| (cx, cz)))
            .filter(|key| !chunks.kept.contains_key(key))
            .collect()
    };
    // Those the world has saved are as they were left, whatever the seed says.
    let mut changed = Vec::new();
    let mut wanted = wanted;
    if let Some(level) = &land.level {
        let mut saved = Saved {
            level,
            regions: HashMap::new(),
        };
        wanted.retain(|&key| {
            let Some(chunk) = saved.chunk(key) else {
                return true;
            };
            if store.put(key, ChunkLod::read(&chunk, key.0, key.1, land), true) {
                changed.push(key);
            }
            false
        });
    }
    if wanted.is_empty() {
        return changed;
    }
    let mut area = Area {
        generator: &land.generator,
        chunks: HashMap::new(),
        populated: HashSet::new(),
        lights: light_queue::Queue::default(),
        ticks: Ticks::default(),
    };
    // populate decorates the square eight blocks toward +X and +Z of its chunk, so a chunk
    // is whole once it and its three neighbours toward -X and -Z have been populated.
    for cx in x0 - 1..x0 + BATCH {
        for cz in z0 - 1..z0 + BATCH {
            for key in [(cx, cz), (cx + 1, cz), (cx, cz + 1), (cx + 1, cz + 1)] {
                area.chunk(key);
            }
            area.populated.insert((cx, cz));
            crate::decoration::populate(&mut area, &land.generator, (cx, cz));
            area.lights = light_queue::Queue::default();
        }
    }
    changed.extend(wanted.into_iter().filter(|&key| {
        let lod = ChunkLod::read(&area.chunks[&key], key.0, key.1, land);
        store.put(key, lod, false)
    }));
    changed
}

/// A corner of a tile's mesh, in 12 bytes. `position` is where it is from the tile's corner
/// of least x and z: how many cells along x, how many along z, and its height in eighths
/// of a block, low byte first. `tint` is its colour. `info` is its face's atlas tile, its
/// shade out of 255, which way the face lies (`FLAT`, `ACROSS_X` or `ACROSS_Z`), which
/// says how the tile is laid on it, and for water how many blocks deep it is: `tint`'s
/// first byte is then the tile of its bed.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct LodVertex {
    pub position: [u8; 4],
    pub tint: [u8; 4],
    pub info: [u8; 4],
}

impl LodVertex {
    /// Its height, in blocks.
    #[cfg(test)]
    pub fn height(self) -> f32 {
        f32::from(u16::from_le_bytes([self.position[2], self.position[3]])) / 8.
    }
}

pub const FLAT: u8 = 0;
pub const ACROSS_X: u8 = 1;
pub const ACROSS_Z: u8 = 2;

/// A tile ready to draw: four corners a face.
pub struct TileMesh {
    pub key: TileKey,
    pub vertices: Vec<LodVertex>,
    /// The lowest and the highest its faces reach.
    pub heights: (f32, f32),
}

/// The most faces a tile can have. A cell has a top, and with air under it an underside
/// and the ground's top; each of its four sides is ten pieces at most.
pub const MAX_FACES: usize = (TILE * TILE * 43) as usize;

/// A tile's cells with a ring of its neighbours' around them, 34 by 34.
const RING: usize = TILE as usize + 2;

/// Reads the cells of a tile and the ring around it: from the chunks kept, and else from
/// the land's estimate, if there is one.
pub fn tile_cells(key: TileKey, store: &Store, land: Option<&Land>) -> Vec<Cell> {
    let (origin_x, origin_z) = key.origin();
    let size = key.cell();
    let place = |index: usize| {
        (
            origin_x + ((index / RING) as i32 - 1) * size,
            origin_z + ((index % RING) as i32 - 1) * size,
        )
    };
    let [x, z] = key.chunks();
    store.read_around((x.0, z.0), (x.1, z.1));
    // The store is held only to look the chunks up: the estimating is done after.
    let kept: Vec<Option<Arc<ChunkLod>>> = {
        let chunks = store.lock();
        (0..RING * RING)
            .map(|index| {
                let (x, z) = place(index);
                chunks
                    .kept
                    .get(&((x + size / 2) >> 4, (z + size / 2) >> 4))
                    .map(|kept| Arc::clone(&kept.lod))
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

/// Notch's shade for a block's faces: the top's whole light, half of it underneath, 0.8 of
/// it north and south, 0.6 east and west. And the light on ground that has a crown over it.
const TOP: u8 = 255;
const UNDERSIDE: u8 = 127;
const EAST_WEST: f32 = 0.6;
const NORTH_SOUTH: f32 = 0.8;
const SHADED: f32 = 0.7;
/// The light of the top of ground that has a crown over it.
const SHADED_TOP: u8 = 178;

/// A piece of a cell's side that shows: which way it faces, the plane it lies in, from what
/// height up to what, its tile, tint and shade, and how far along the plane it is.
type SidePiece = (u8, i32, i32, i32, u8, [u8; 3], u8, i32);

/// The mesh of a tile from its cells and the ring around them (`tile_cells`): a top for
/// each run of like cells, and a side wherever a cell stands clear of its neighbour, cut
/// where its texture changes. At the tile's edge the sides go further down, to close what
/// a coarser neighbour leaves open. Leaves are Fancy's or Fast's, as `fancy` says.
pub fn tile_mesh(key: TileKey, cells: &[Cell], fancy: bool) -> TileMesh {
    let at = |x: i32, z: i32| cells[(x + 1) as usize * RING + (z + 1) as usize];
    let mut vertices = Vec::new();
    let mut heights = (f32::MAX, f32::MIN);
    // `depth` is how deep the water of a face of it is, and `tint` then its bed's tile.
    let mut face =
        |corners: [[f32; 3]; 4], tile: u8, tint: [u8; 3], shade: u8, lie: u8, depth: u8| {
            // Fast graphics' leaves are the tile after Fancy's, as the mesher has them.
            let leaves = matches!(tile, tiles::LEAVES | tiles::PINE_LEAVES);
            let tile = if leaves && !fancy { tile + 1 } else { tile };
            let tint = if tiles::tinted(tile) || depth > 0 {
                tint
            } else {
                WHITE
            };
            for [x, y, z] in corners {
                heights = (heights.0.min(y), heights.1.max(y));
                let [low, high] = ((y * 8.) as u16).to_le_bytes();
                vertices.push(LodVertex {
                    position: [x as u8, z as u8, low, high],
                    tint: [tint[0], tint[1], tint[2], 255],
                    info: [tile, shade, lie, depth],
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
            let alike = |x: i32, z: i32| !done[mark(x, z)] && at(x, z).level_with(cell);
            let mut deep = 1;
            while z + deep < TILE && alike(x, z + deep) {
                deep += 1;
            }
            let mut wide = 1;
            while x + wide < TILE && (z..z + deep).all(|z| alike(x + wide, z)) {
                wide += 1;
            }
            for x in x..x + wide {
                for z in z..z + deep {
                    done[mark(x, z)] = true;
                }
            }
            let (x0, z0, x1, z1) = (x as f32, z as f32, (x + wide) as f32, (z + deep) as f32);
            let level = |y: f32| [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
            if cell.flags & WATER != 0 {
                // BlockFluid's surface is an eighth of a block under the block's top.
                face(
                    level(f32::from(cell.height) - 0.125),
                    cell.top,
                    [cell.under_top, 0, 0],
                    TOP,
                    FLAT,
                    cell.height - cell.under,
                );
                continue;
            }
            face(
                level(f32::from(cell.height)),
                cell.top,
                cell.tint,
                TOP,
                FLAT,
                0,
            );
            if cell.bottom > 0 {
                face(
                    level(f32::from(cell.bottom)),
                    cell.underside(),
                    cell.tint,
                    UNDERSIDE,
                    FLAT,
                    0,
                );
                if cell.under > 0 {
                    face(
                        level(f32::from(cell.under)),
                        cell.under_top,
                        cell.under_tint,
                        SHADED_TOP,
                        FLAT,
                        0,
                    );
                }
            }
        }
    }
    let skirt = (2 << key.level).min(32);

    let mut sides: Vec<SidePiece> = Vec::new();
    for x in 0..TILE {
        for z in 0..TILE {
            let cell = at(x, z);
            if cell.height == 0 {
                continue;
            }
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, nz) = (x + dx, z + dz);
                let beside = at(nx, nz);
                let edge = !(0..TILE).contains(&nx) || !(0..TILE).contains(&nz);

                // What of the neighbour hides this side: its ground, and what it holds up.
                let ground = i32::from(beside.ground());
                let held = (beside.bottom > 0)
                    .then(|| (i32::from(beside.bottom), i32::from(beside.height)));
                // What shows of a part of this side, from a height up to another: two
                // stretches at most, one under what the neighbour holds up and one over it.
                let showing = |bottom: i32, top: i32| {
                    if edge {
                        // Down past the neighbour's ground, which a coarser tile may have lower.
                        let low = if bottom == 0 {
                            (ground.min(top) - skirt).max(0)
                        } else {
                            bottom
                        };
                        return [(low, top), (0, 0)];
                    }
                    let bottom = bottom.max(ground);
                    match held {
                        Some((low, high)) => [(bottom, top.min(low)), (bottom.max(high), top)],
                        None => [(bottom, top), (0, 0)],
                    }
                };
                let shade = if dx != 0 { EAST_WEST } else { NORTH_SOUTH };
                let mut side = |bottom: i32, top: i32, tile: u8, tint: [u8; 3], shade: f32| {
                    if bottom >= top {
                        return;
                    }
                    let tint = if tiles::tinted(tile) { tint } else { WHITE };
                    let (way, plane, along) = match (dx, dz) {
                        (-1, 0) => (0, x, z),
                        (1, 0) => (1, x + 1, z),
                        (0, -1) => (2, z, x),
                        _ => (3, z + 1, x),
                    };
                    let shade = (shade * 255.) as u8;
                    sides.push((way, plane, bottom, top, tile, tint, shade, along));
                };
                let height = i32::from(cell.height);
                for (low, high) in showing(i32::from(cell.bottom), height) {
                    // Band by band from the top down, and what is deeper under them.
                    let mut top = height;
                    for [tile, tall] in cell.bands {
                        if tall == 0 {
                            break;
                        }
                        let bottom = top - i32::from(tall);
                        side(low.max(bottom), high.min(top), tile, cell.tint, shade);
                        top = bottom;
                    }
                    side(low, high.min(top), cell.deep, cell.tint, shade);
                }
                if cell.bottom > 0 && cell.under > 0 {
                    for (low, high) in showing(0, i32::from(cell.under)) {
                        side(low, high, cell.under_side, cell.under_tint, shade * SHADED);
                    }
                }
            }
        }
    }
    // Pieces alike that follow one another along a plane are one face: a terrace's edge,
    // a shore, a wall.
    sides.sort_unstable();
    let mut next = 0;
    while next < sides.len() {
        let (way, plane, bottom, top, tile, tint, shade, start) = sides[next];
        let mut end = start + 1;
        next += 1;
        while next < sides.len() && sides[next] == (way, plane, bottom, top, tile, tint, shade, end)
        {
            end += 1;
            next += 1;
        }
        let (p, b, t) = (plane as f32, bottom as f32, top as f32);
        let (a0, a1) = (start as f32, end as f32);
        let (corners, lie) = match way {
            0 => ([[p, b, a0], [p, b, a1], [p, t, a1], [p, t, a0]], ACROSS_X),
            1 => ([[p, b, a1], [p, b, a0], [p, t, a0], [p, t, a1]], ACROSS_X),
            2 => ([[a1, b, p], [a0, b, p], [a0, t, p], [a1, t, p]], ACROSS_Z),
            _ => ([[a0, b, p], [a1, b, p], [a1, t, p], [a0, t, p]], ACROSS_Z),
        };
        face(corners, tile, tint, shade, lie, 0);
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
        land: Arc<Land>,
        fancy: bool,
    },
    Chunk {
        key: (i32, i32),
        world: u32,
        chunk: Arc<Chunk>,
        store: Arc<Store>,
        land: Arc<Land>,
    },
    Batch {
        batch: (i32, i32),
        world: u32,
        store: Arc<Store>,
        land: Arc<Land>,
    },
    Save {
        region: (i32, i32),
        store: Arc<Store>,
    },
}

enum Done {
    Tile(u32, TileMesh),
    /// A chunk was read; whether it shows otherwise than it did.
    Chunk(u32, (i32, i32), bool),
    /// A square of chunks was generated; those that show otherwise than they did.
    Batch(u32, (i32, i32), Vec<(i32, i32)>),
}

/// The workers' jobs: what is quick (tiles, reading a chunk) before what is slow
/// (generating, saving).
#[derive(Default)]
struct Queue {
    jobs: Mutex<[VecDeque<Job>; 2]>,
    ready: Condvar,
    stop: AtomicBool,
}

impl Queue {
    fn lock(&self) -> std::sync::MutexGuard<'_, [VecDeque<Job>; 2]> {
        self.jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    fn push(&self, job: Job) {
        let slow = matches!(job, Job::Batch { .. } | Job::Save { .. });
        self.lock()[usize::from(slow)].push_back(job);
        self.ready.notify_one();
    }
    /// The next job, or nothing once the land is no longer wanted.
    fn next(&self) -> Option<Job> {
        let mut jobs = self.lock();
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            let [quick, slow] = &mut *jobs;
            if let Some(job) = quick.pop_front().or_else(|| slow.pop_front()) {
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
                fancy,
            } => {
                let cells = tile_cells(key, &store, Some(&land));
                Done::Tile(world, tile_mesh(key, &cells, fancy))
            }
            Job::Chunk {
                key,
                world,
                chunk,
                store,
                land,
            } => {
                store.read_around(key, key);
                let lod = ChunkLod::read(&chunk, key.0, key.1, &land);
                // The chunk is let go before the game next changes it, where it can be.
                drop(chunk);
                Done::Chunk(world, key, store.put(key, lod, true))
            }
            Job::Batch {
                batch,
                world,
                store,
                land,
            } => {
                // A fault in the generating costs these chunks their detail, not the worker.
                let generating = std::panic::AssertUnwindSafe(|| generate(batch, &store, &land));
                let changed = std::panic::catch_unwind(generating).unwrap_or_default();
                Done::Batch(world, batch, changed)
            }
            Job::Save { region, store } => {
                if let Err(error) = store.save(region) {
                    eprintln!("The far land's region {region:?} was not saved: {error}");
                }
                continue;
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
    /// The folder its chunks are saved in as they show from afar, if they are to be.
    pub folder: Option<PathBuf>,
    /// The level's own folder, whose saved chunks are read where the game has not had
    /// them loaded.
    pub level: Option<PathBuf>,
    /// Fancy graphics: leaves have holes in them.
    pub fancy: bool,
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

/// How much of the land is ready, for a mod to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Tiles built, and tiles wanted for where the camera is.
    pub built: usize,
    pub wanted: usize,
    /// Squares of chunks still to be generated for real within reach.
    pub generating: usize,
}

/// The land around the camera: which tiles are wanted and built, and the workers.
pub struct Lod {
    spec: LodSpec,
    queue: Arc<Queue>,
    done: mpsc::Receiver<Done>,
    workers: usize,
    /// Counts the worlds, so that what a worker made for the last one is told apart.
    world: u32,
    folder: Option<PathBuf>,
    fancy: bool,
    store: Arc<Store>,
    land: Option<Arc<Land>>,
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
    /// The squares of chunks to generate, the farthest first; where the camera was when
    /// they were listed; those a worker has; and those done.
    plan: Vec<(i32, i32)>,
    planned_at: Option<(f64, f64)>,
    generating: HashSet<(i32, i32)>,
    generated: HashSet<(i32, i32)>,
    saved: Instant,
    reset: bool,
}

impl Drop for Lod {
    fn drop(&mut self) {
        self.queue.stop.store(true, Ordering::Relaxed);
        self.queue.ready.notify_all();
        self.store.save_changed();
    }
}

impl Lod {
    pub fn new(spec: LodSpec) -> Self {
        let queue = Arc::new(Queue::default());
        let (send, done) = mpsc::channel();
        let wanted = std::thread::available_parallelism().map_or(1, |n| n.get() / 3);
        let mut workers = 0;
        for _ in 0..wanted.clamp(1, 4) {
            let (queue, send) = (Arc::clone(&queue), send.clone());
            // Without a worker no land is built, and nothing else is the worse. The stack
            // is for populate's springs, whose water flows as deep as Java's calls do:
            // twice what the game's own thread has for them.
            let spawned = std::thread::Builder::new()
                .name("mod-lod".into())
                .stack_size(16 << 20)
                .spawn(move || work(&queue, &send));
            workers += usize::from(spawned.is_ok());
        }
        Self {
            spec,
            queue,
            done,
            workers,
            world: 0,
            folder: None,
            fancy: true,
            store: Arc::default(),
            land: None,
            wanted: Vec::new(),
            chosen_at: None,
            built: HashSet::new(),
            building: HashSet::new(),
            reading: 0,
            stale: BTreeMap::new(),
            cursor: None,
            plan: Vec::new(),
            planned_at: None,
            generating: HashSet::new(),
            generated: HashSet::new(),
            saved: Instant::now(),
            reset: true,
        }
    }

    /// What the mod asks for from now on.
    pub fn set_spec(&mut self, spec: LodSpec) {
        if spec != self.spec {
            self.spec = spec;
            self.chosen_at = None;
            self.planned_at = None;
        }
    }

    /// Starts over for another world, or the same one with other colours.
    fn enter(&mut self, world: &World) {
        self.store.save_changed();
        self.world = self.world.wrapping_add(1);
        self.folder = world.folder.clone();
        self.store = Arc::new(Store::new(
            world.folder.clone(),
            stamp(world.seed, &world.colors),
        ));
        self.land = Some(Arc::new(Land {
            generator: Generator::new(world.seed),
            colors: Arc::clone(&world.colors),
            level: world.level.clone(),
        }));
        self.wanted.clear();
        self.chosen_at = None;
        self.built.clear();
        self.building.clear();
        self.reading = 0;
        self.stale.clear();
        self.cursor = None;
        self.plan.clear();
        self.planned_at = None;
        self.generating.clear();
        self.generated.clear();
        self.reset = true;
        for jobs in self.queue.lock().iter_mut() {
            jobs.clear();
        }
    }

    /// The land as it should be with the camera at `eye` in `world`, whose loaded chunks
    /// are `terrain`'s: looks at some of the chunks again, takes what the workers have
    /// finished, and asks them for the nearest tiles and chunks still missing.
    pub fn update(&mut self, eye: DVec3, world: &World, terrain: &Terrain) -> LodChanges {
        let same = self.land.as_ref().is_some_and(|land| {
            land.generator.seed == world.seed && Arc::ptr_eq(&land.colors, &world.colors)
        }) && self.folder == world.folder;
        if !same {
            self.enter(world);
        }
        let mut changes = LodChanges {
            reset: std::mem::take(&mut self.reset),
            ..Default::default()
        };
        let mut changed = changes.reset;
        let now = Instant::now();
        if self.fancy != world.fancy {
            // The leaves are other tiles: every tile is built again, at once.
            self.fancy = world.fancy;
            let due = now.checked_sub(SETTLE).unwrap_or(now);
            self.stale
                .extend(self.built.iter().map(|&tile| (tile, due)));
        }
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
                        self.outdate(&[key], now);
                    }
                }
                Done::Batch(world, batch, differing) if world == self.world => {
                    self.generating.remove(&batch);
                    self.generated.insert(batch);
                    self.outdate(&differing, now);
                }
                Done::Tile(..) | Done::Chunk(..) | Done::Batch(..) => {}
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
        self.generate(eye);
        if now.saturating_duration_since(self.saved) >= SAVE_EVERY {
            self.saved = now;
            for region in self.store.take_changed() {
                self.queue.push(Job::Save {
                    region,
                    store: Arc::clone(&self.store),
                });
            }
        }
        changes
    }

    /// The tiles that read any of these chunks are to be built again.
    fn outdate(&mut self, chunks: &[(i32, i32)], now: Instant) {
        if chunks.is_empty() {
            return;
        }
        for &tile in self.built.iter().chain(&self.building) {
            if chunks.iter().any(|&chunk| tile.reads(chunk)) {
                self.stale.entry(tile).or_insert(now);
            }
        }
    }

    /// Hands the next few loaded chunks to the workers to be read, in turn: a chunk is
    /// read again every few seconds while it is loaded, so what is kept of it is as it was
    /// when the game let it go.
    fn read_chunks(&mut self, terrain: &Terrain) {
        let Some(land) = &self.land else {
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
                land: Arc::clone(land),
            });
        }
        self.cursor = last;
    }

    /// Asks the workers for tiles: the nearest of those wanted and not built, and of those
    /// built whose chunks have since changed.
    fn ask(&mut self, eye: DVec3, now: Instant) {
        let Some(land) = &self.land else {
            return;
        };
        let room = (self.workers * 8).saturating_sub(self.building.len());
        if room == 0 {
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
                land: Arc::clone(land),
                fancy: self.fancy,
            });
        }
    }

    /// Asks the workers to generate chunks for real: the nearest squares of them within
    /// reach that have not been, one fewer at a time than there are workers, so that a
    /// tile never waits long for one.
    fn generate(&mut self, eye: DVec3) {
        let Some(land) = &self.land else {
            return;
        };
        if self.workers == 0 {
            return;
        }
        let side = f64::from(BATCH * 16);
        if self
            .planned_at
            .is_none_or(|(x, z)| (eye.x - x).hypot(eye.z - z) >= REPLAN)
        {
            self.planned_at = Some((eye.x, eye.z));
            let reach = self.spec.generated();
            let square = |v: f64| (v / side).floor() as i32;
            let away = |&(x, z): &(i32, i32)| {
                let middle = |v: i32| (f64::from(v) + 0.5) * side;
                (middle(x) - eye.x).hypot(middle(z) - eye.z)
            };
            let generated = &self.generated;
            self.plan = (square(eye.x - reach)..=square(eye.x + reach))
                .flat_map(|x| (square(eye.z - reach)..=square(eye.z + reach)).map(move |z| (x, z)))
                .filter(|batch| away(batch) <= reach + side && !generated.contains(batch))
                .collect();
            self.plan.sort_by(|a, b| away(b).total_cmp(&away(a)));
        }
        let most = self.workers.saturating_sub(1).max(1);
        while self.generating.len() < most {
            let Some(batch) = self.plan.pop() else {
                break;
            };
            if self.generated.contains(&batch) || !self.generating.insert(batch) {
                continue;
            }
            self.queue.push(Job::Batch {
                batch,
                world: self.world,
                store: Arc::clone(&self.store),
                land: Arc::clone(land),
            });
        }
    }

    /// Whether all of the land is drawn and none of it is still to change: every tile
    /// wanted is built from chunks generated for real.
    #[cfg(test)]
    pub fn settled(&self) -> bool {
        let progress = self.progress();
        progress.wanted > 0
            && progress.built == progress.wanted
            && progress.generating == 0
            && self.stale.is_empty()
            && self.building.is_empty()
    }

    /// How much of the land is ready.
    pub fn progress(&self) -> Progress {
        Progress {
            built: self
                .wanted
                .iter()
                .filter(|tile| self.built.contains(tile))
                .count(),
            wanted: self.wanted.len(),
            generating: self.plan.len() + self.generating.len(),
        }
    }
}

#[cfg(test)]
mod tests;
