//! The land past the full-detail chunks in singleplayer: the rest of the Render Distance,
//! at less detail only where it is too far off to tell.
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
//! is played. Singleplayer only: a server's world is not the client's to generate. Nothing
//! here writes to the world: it is read, and generated apart.
//!
//! Tiles are sampled and meshed on worker threads; the renderer draws them
//! (`renderer::lod`) wherever it has no chunk of its own. A tile's faces are grouped by the
//! way they face (`FACINGS`), so those turned from the camera are never drawn.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use glam::{DVec3, IVec3};
use web_time::{Duration, Instant};

use crate::{
    biome::{ColorMaps, rgb},
    block_update::{ChunkKey, Level, Ticks},
    chunk::Chunk,
    generation::{Biome, Generator},
    light_queue,
    nbt::Tag,
    rules::WorldGen,
    terrain::Terrain,
    world_tick::Weather,
};

mod columns;
mod mesh;

use columns::{ChunkLod, Layer, PINE, WHITE, bytes, tiles};
pub use mesh::{
    CURTAINS, DOWN, EAST, FACINGS, LodFace, NORTH, PLANTS, SOUTH, TileMesh, UP, WEST, shades,
};
use mesh::{tile_cells, tile_mesh};

/// Cells along a tile's side.
pub const TILE: i32 = 64;
/// The coarsest tiles: 32 blocks a cell, 2048 a tile.
pub const MAX_LEVEL: u8 = 5;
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
/// Changed chunks handed over to be read each update, and how many may be waiting for it.
const CHUNKS_A_TURN: usize = 8;
const READING: usize = 32;
/// A chunk that left before it was read is read from the save this long after, once the
/// game has written it.
const RECALL: Duration = Duration::from_secs(3);
/// Bytes of built tiles handed to the renderer in one update: the rest wait for the next,
/// so that no frame uploads a whole ring of tiles.
const UPLOAD: usize = 768 << 10;
/// Saved regions this far past the land's edge are let go of, to be read again if need be.
const FORGET: f64 = 768.;
/// A tile whose chunks changed is built again this long after the first change.
const SETTLE: Duration = Duration::from_millis(1000);
/// Chunks are generated in squares of this many a side.
const BATCH: i32 = 8;
/// Chunks along a saved region's side, and how often what has changed is saved.
const REGION: i32 = 32;
const SAVE_EVERY: Duration = Duration::from_secs(15);

/// How far the land is drawn, and how finely.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodSpec {
    /// How far the land is drawn, in blocks.
    pub distance: f32,
    /// How far each level of detail reaches beside the default: 2 is twice as far.
    pub detail: f32,
    /// How many chunks about the player's the game loads itself: those are read as they
    /// load, not generated.
    pub loaded: i32,
}

impl LodSpec {
    /// How far off chunks are generated for real. Coarser cells than usual show them all the
    /// same: the estimate's hills and trees are not where the world's are.
    fn generated(self) -> f64 {
        f64::from((GENERATED * self.detail.max(1.)).min(self.distance))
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
    #[cfg(test)]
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

/// What to draw of the tiles `built`, where those `wanted` are to be: no land twice, and
/// none that anything built covers left out. A tile built but no longer wanted stands in
/// until all that replace it are built; the second list is those that no longer have to.
pub fn arrange(wanted: &[TileKey], built: &HashSet<TileKey>) -> (Vec<TileKey>, Vec<TileKey>) {
    // Every tile that holds one of these, itself among them.
    let holders = |tiles: &mut dyn Iterator<Item = TileKey>| -> HashSet<TileKey> {
        tiles
            .flat_map(|tile| (tile.level..=MAX_LEVEL).map(move |level| tile.ancestor(level)))
            .collect()
    };
    let within = |tile: TileKey, set: &HashSet<TileKey>| {
        (tile.level..=MAX_LEVEL).any(|level| set.contains(&tile.ancestor(level)))
    };
    let sought: HashSet<TileKey> = wanted.iter().copied().collect();
    let missing: HashSet<TileKey> = sought.difference(built).copied().collect();
    let over_missing = holders(&mut missing.iter().copied());
    let (mut standing, mut dropped) = (HashSet::new(), Vec::new());
    for &tile in built.difference(&sought) {
        if over_missing.contains(&tile) || within(tile, &missing) {
            standing.insert(tile);
        } else {
            dropped.push(tile);
        }
    }
    // Of those standing in for the same land, the widest: it leaves no gaps.
    let over: HashSet<TileKey> = standing
        .iter()
        .copied()
        .filter(|tile| {
            !(tile.level < MAX_LEVEL && within(tile.ancestor(tile.level + 1), &standing))
        })
        .collect();
    let over_standing = holders(&mut over.iter().copied());
    let mut shown: Vec<TileKey> = wanted
        .iter()
        .copied()
        .filter(|tile| {
            built.contains(tile) && !over_standing.contains(tile) && !within(*tile, &over)
        })
        .collect();
    shown.extend(over);
    (shown, dropped)
}

/// What a camera zoomed in looks at: land there is seen as if it were nearer, and is drawn
/// as finely as it would be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// How many times nearer.
    pub times: f64,
    /// The way it looks over the ground, and how far to each side it sees, in radians.
    pub toward: f64,
    pub within: f64,
}

impl Zoom {
    /// The zoom of a camera that looks along `forward`, if it has one, with a field of view
    /// so many radians across from corner to corner.
    pub fn new(times: f64, forward: glam::Vec3, across: f64) -> Option<Self> {
        let level = f64::from(forward.x).hypot(f64::from(forward.z));
        (times > 1.).then(|| Self {
            times,
            toward: f64::from(forward.z).atan2(f64::from(forward.x)),
            // A little more than is seen, so that looking about finds land that is ready;
            // and looking up or down, more of the ground lies to each side.
            within: ((across / 2. + 0.06) / level.max(0.05)).min(std::f64::consts::PI),
        })
    }
    /// Whether any of a tile may be in sight from `x`, `z`.
    fn sees(self, tile: TileKey, x: f64, z: f64) -> bool {
        let (least_x, least_z) = tile.origin();
        let half = f64::from(tile.side()) / 2.;
        let (dx, dz) = (f64::from(least_x) + half - x, f64::from(least_z) + half - z);
        let (away, radius) = (dx.hypot(dz), half * std::f64::consts::SQRT_2);
        if away <= radius {
            return true;
        }
        let off = (dz.atan2(dx) - self.toward + std::f64::consts::PI)
            .rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        off.abs() <= self.within + (radius / away).asin()
    }
    /// Whether what it has chosen will do for another.
    fn will_do(self, other: Self) -> bool {
        let turned = (self.toward - other.toward + std::f64::consts::PI)
            .rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        self.times == other.times
            && turned.abs() < 0.02
            && (self.within - other.within).abs() < 0.03
    }
}

/// The tiles to draw around a camera at `x`, `z`.
pub fn select(spec: LodSpec, x: f64, z: f64, zoom: Option<Zoom>) -> Vec<TileKey> {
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
        let nearer = zoom
            .filter(|zoom| zoom.sees(tile, x, z))
            .map_or(1., |zoom| zoom.times);
        if tile.level > 0 && distance < f64::from(tile.side()) * split * nearer {
            open.extend(tile.children());
        } else {
            tiles.push(tile);
        }
    }
    tiles.sort_unstable();
    tiles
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
    /// The regions changed since they were saved, and those handed over to be saved.
    changed: BTreeSet<(i32, i32)>,
    saving: BTreeSet<(i32, i32)>,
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

const MAGIC: &[u8; 8] = b"OXLOD\x06\0\0";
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
        let saved = self.write(region);
        self.lock().saving.remove(&region);
        saved
    }

    fn write(&self, region: (i32, i32)) -> std::io::Result<()> {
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
                        kept.lod.write(&mut body);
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
        let mut chunks = self.lock();
        let changed = std::mem::take(&mut chunks.changed);
        chunks.saving.extend(&changed);
        changed
    }

    /// Lets go of the regions wholly further than `reach` from a place, unless what they
    /// hold is not yet saved: their files are read again if they are asked for.
    fn forget_beyond(&self, (x, z): (f64, f64), reach: f64) {
        if self.folder.is_none() {
            return;
        }
        let mut chunks = self.lock();
        let side = f64::from(REGION * 16);
        let beyond = |&(rx, rz): &(i32, i32)| {
            let off = |region: i32, at: f64| {
                let least = f64::from(region) * side;
                (least - at).max(at - least - side).max(0.)
            };
            off(rx, x).hypot(off(rz, z)) > reach
        };
        let gone: HashSet<(i32, i32)> = chunks
            .read
            .iter()
            .copied()
            .filter(|region| {
                beyond(region)
                    && !chunks.changed.contains(region)
                    && !chunks.saving.contains(region)
            })
            .collect();
        if !gone.is_empty() {
            chunks
                .kept
                .retain(|&key, _| !gone.contains(&region_of(key)));
            chunks.read.retain(|region| !gone.contains(region));
        }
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
    // Far more than a region of the most broken land takes.
    let most = 1 << 27;
    let mut body = Vec::new();
    flate2::read::ZlibDecoder::new(packed)
        .take(most)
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
        let (lod, after) = ChunkLod::parse(rest)?;
        rest = after;
        chunks.push((index, lod, kind == SEEN_CHUNK));
    }
    rest.is_empty().then_some(chunks)
}

/// What tells a world's saved chunks from another's: its seed, its biome colours and the
/// rules its land is made by. Beta 1.7.3's rules add nothing, so that what was saved before
/// there were rules is still that world's.
fn stamp(seed: i64, colors: &ColorMaps, rules: &WorldGen) -> u64 {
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
    if !rules.is_default() {
        feed(&rules.fingerprint().to_le_bytes());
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
        let light = level.bytes("BlockLight");
        if light.len() == 16384 {
            held.block_light.inner.copy_from_slice(light);
        }
        Some(chunk)
    }
}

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

    /// An estimate of the column of `level` whose corner of least x and z is the block `x`,
    /// `z`, without generating its chunk.
    fn column(&self, memo: &mut HashMap<(i32, i32), f32>, x: i32, z: i32, level: u8) -> Vec<Layer> {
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
        // The column's temperature, humidity and biome, and whether it is snowy. Layered
        // terrain is read at the quarter scale its land is shaped by, each biome at its own
        // temperature and rainfall: the layers' blended ones cost a chunk's worth a column.
        let (temperature, humidity, biome, snowy) = match &self.generator.land {
            None => {
                let (temperature, humidity) = self.generator.climate.at(mid_x, mid_z);
                let biome = Biome::at(temperature, humidity);
                (temperature, humidity, biome, temperature < 0.5)
            }
            Some(land) => {
                let id = land.quarter_at(mid_x >> 2, mid_z >> 2);
                let own = crate::layered::table::biome(id);
                (
                    f64::from(own.temperature.clamp(0., 1.)),
                    f64::from(own.rainfall.clamp(0., 1.)),
                    crate::layered::beta(id),
                    crate::layered::layers::is_cold(own.temperature),
                )
            }
        };
        // What the world's rules make of the land: its sea level, which water fills the land
        // below, and whether it freezes, has shores of sand, and grows trees.
        let rules = &*self.generator.rules;
        let sea = rules.sea_level;
        let cold = snowy && rules.snow_and_ice;
        if height < sea {
            return if cold {
                vec![Layer::ice(sea, height, tiles::SAND)]
            } else {
                vec![Layer::sea(sea, height, tiles::SAND)]
            };
        }
        let shore = rules.beaches && height <= sea + 2 && self.generator.sandy(mid_x, mid_z);
        if biome == Biome::Desert || shore {
            let sides = [(tiles::SAND, 3), (tiles::SANDSTONE_SIDE, 2)];
            return vec![Layer::stacked(
                (0, height),
                tiles::SAND,
                WHITE,
                &sides,
                tiles::STONE,
            )];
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
        let cover = if rules.trees { cover } else { 0. };
        let crown = (4 >> level).max(1);
        let chance = hash(x.div_euclid(size * crown), z.div_euclid(size * crown));
        let snow = |tile: u8| if cold { tiles::SNOW } else { tile };
        let grass = bytes(self.colors.color(false, temperature, humidity));
        let side = if cold {
            tiles::SNOWY_SIDE
        } else {
            tiles::GRASS_SIDE
        };
        let sides = [(side, 1), (tiles::DIRT, 3)];
        let top = snow(tiles::GRASS);
        let ground = Layer::stacked((0, height), top, grass, &sides, tiles::STONE);
        if f64::from(chance & 0xFFFF) / 65536. >= cover {
            return vec![ground];
        }
        let (leaves, log, tint) = if biome == Biome::Taiga && rules.spruce {
            (tiles::PINE_LEAVES, tiles::PINE_LOG, rgb(PINE))
        } else {
            let foliage = self.colors.color(true, temperature, humidity);
            (tiles::LEAVES, tiles::LOG, foliage)
        };
        let crown = height + 4 + (chance >> 16 & 1) as i32;
        // Its trunk, where a block is fine enough for one.
        if level == 0 && x.rem_euclid(4) == 1 && z.rem_euclid(4) == 1 {
            let trunk = Layer::stacked(
                (height, crown),
                snow(leaves),
                bytes(tint),
                &[(leaves, 2), (log, 8)],
                log,
            );
            return vec![trunk, ground];
        }
        let crown = Layer::stacked(
            (height + 2, crown),
            snow(leaves),
            bytes(tint),
            &[(leaves, 3)],
            leaves,
        );
        vec![crown, ground]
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
    fn snows(&self, x: i32, z: i32) -> bool {
        self.generator.snows(x, z)
    }
}

/// The tile that is the same land as a square of `BATCH` by `BATCH` chunks.
fn square_tile((x, z): (i32, i32)) -> TileKey {
    const { assert!(TILE << 1 == BATCH * 16) };
    TileKey { level: 1, x, z }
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

enum Job {
    Tile {
        key: TileKey,
        world: u32,
        store: Arc<Store>,
        land: Arc<Land>,
        fancy: bool,
        smooth: bool,
    },
    Chunk {
        key: (i32, i32),
        world: u32,
        chunk: Arc<Chunk>,
        store: Arc<Store>,
        land: Arc<Land>,
    },
    /// Reads a chunk the game has let go of from the save.
    Recall {
        key: (i32, i32),
        world: u32,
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

/// Puts the thread behind the game's own: the far land takes what time they leave.
fn step_back() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        // SAFETY: the calls take the calling thread's own pseudo handle and no pointers.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}

fn work(queue: &Queue, done: &mpsc::Sender<Done>) {
    step_back();
    while let Some(job) = queue.next() {
        let result = match job {
            Job::Tile {
                key,
                world,
                store,
                land,
                fancy,
                smooth,
            } => {
                let cells = tile_cells(key, &store, Some(&land));
                Done::Tile(world, tile_mesh(key, &cells, fancy, smooth))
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
            Job::Recall {
                key,
                world,
                store,
                land,
            } => {
                store.read_around(key, key);
                let saved = land.level.as_ref().and_then(|level| {
                    Saved {
                        level,
                        regions: HashMap::new(),
                    }
                    .chunk(key)
                });
                let differs = saved.is_some_and(|chunk| {
                    store.put(key, ChunkLod::read(&chunk, key.0, key.1, &land), true)
                });
                Done::Chunk(world, key, differs)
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
    /// The rules its land is made by.
    pub rules: Arc<WorldGen>,
    pub colors: Arc<ColorMaps>,
    /// The folder its chunks are saved in as they show from afar, if they are to be.
    pub folder: Option<PathBuf>,
    /// The level's own folder, whose saved chunks are read where the game has not had
    /// them loaded.
    pub level: Option<PathBuf>,
    /// Fancy graphics: leaves have holes in them.
    pub fancy: bool,
    /// Smooth lighting: blocks are darker where they meet.
    pub smooth: bool,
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

/// How much of the land is ready.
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
    smooth: bool,
    store: Arc<Store>,
    land: Option<Arc<Land>>,
    wanted: Vec<TileKey>,
    /// Where the camera was when the tiles were chosen, and how it was zoomed in.
    chosen_at: Option<(f64, f64)>,
    zoom: Option<Zoom>,
    built: HashSet<TileKey>,
    /// Tiles a worker has, and chunks being read.
    building: HashSet<TileKey>,
    reading: usize,
    /// Built tiles whose chunks have changed, and since when.
    stale: BTreeMap<TileKey, Instant>,
    /// Loaded chunks that have changed since they were read, and those that left before
    /// they could be, with when.
    unread: BTreeSet<(i32, i32)>,
    left: VecDeque<((i32, i32), Instant)>,
    /// Tiles built that the last update had no room for.
    waiting: VecDeque<TileMesh>,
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
        // Where they give way to the game's threads (`step_back`) there can be more of them.
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let wanted = if cfg!(windows) {
            (cores / 2).clamp(1, 8)
        } else {
            (cores / 3).clamp(1, 4)
        };
        let mut workers = 0;
        for _ in 0..wanted {
            let (queue, send) = (Arc::clone(&queue), send.clone());
            // Without a worker no land is built, and nothing else is the worse. The stack
            // is for populate's springs, whose water flows as deep as Java's calls do:
            // twice what the game's own thread has for them.
            let spawned = std::thread::Builder::new()
                .name("far-land".into())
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
            smooth: true,
            store: Arc::default(),
            land: None,
            wanted: Vec::new(),
            chosen_at: None,
            zoom: None,
            built: HashSet::new(),
            building: HashSet::new(),
            reading: 0,
            stale: BTreeMap::new(),
            unread: BTreeSet::new(),
            left: VecDeque::new(),
            waiting: VecDeque::new(),
            plan: Vec::new(),
            planned_at: None,
            generating: HashSet::new(),
            generated: HashSet::new(),
            saved: Instant::now(),
            reset: true,
        }
    }

    /// What is asked for from now on.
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
            stamp(world.seed, &world.colors, &world.rules),
        ));
        self.land = Some(Arc::new(Land {
            generator: Generator::ruled(world.seed, world.rules.clone()),
            colors: Arc::clone(&world.colors),
            level: world.level.clone(),
        }));
        self.wanted.clear();
        self.chosen_at = None;
        self.built.clear();
        self.building.clear();
        self.reading = 0;
        self.stale.clear();
        self.unread.clear();
        self.left.clear();
        self.waiting.clear();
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
    /// are `terrain`'s, `zoom` being what it is zoomed in on: looks at some of the chunks again, takes what the workers have
    /// finished, and asks them for the nearest tiles and chunks still missing.
    pub fn update(
        &mut self,
        eye: DVec3,
        zoom: Option<Zoom>,
        world: &World,
        terrain: &Terrain,
    ) -> LodChanges {
        let same = self.land.as_ref().is_some_and(|land| {
            land.generator.seed == world.seed
                && (Arc::ptr_eq(&land.generator.rules, &world.rules)
                    || land.generator.rules == world.rules)
                && Arc::ptr_eq(&land.colors, &world.colors)
        }) && self.folder == world.folder;
        if !same {
            self.enter(world);
            self.unread.extend(terrain.chunks.keys());
        }
        let mut changes = LodChanges {
            reset: std::mem::take(&mut self.reset),
            ..Default::default()
        };
        let mut changed = changes.reset;
        let now = Instant::now();
        if (self.fancy, self.smooth) != (world.fancy, world.smooth) {
            // Other leaves or other shades: every tile is built again, at once.
            (self.fancy, self.smooth) = (world.fancy, world.smooth);
            let due = now.checked_sub(SETTLE).unwrap_or(now);
            self.stale
                .extend(self.built.iter().map(|&tile| (tile, due)));
        }
        while let Ok(done) = self.done.try_recv() {
            match done {
                Done::Tile(world, mesh) if world == self.world => self.waiting.push_back(mesh),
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
        let mut bytes = 0;
        while bytes < UPLOAD
            && let Some(mesh) = self.waiting.pop_front()
        {
            bytes += size_of_val(&mesh.faces[..]);
            self.building.remove(&mesh.key);
            changed |= self.built.insert(mesh.key);
            changes.built.push(mesh);
        }
        self.read_chunks(terrain, now);
        if self
            .chosen_at
            .is_none_or(|(x, z)| (eye.x - x).hypot(eye.z - z) >= RESELECT)
            || match (self.zoom, zoom) {
                (Some(chosen), Some(now)) => !chosen.will_do(now),
                (chosen, now) => chosen.is_some() != now.is_some(),
            }
        {
            self.zoom = zoom;
            self.wanted = select(self.spec, eye.x, eye.z, zoom);
            self.chosen_at = Some((eye.x, eye.z));
            changed = true;
        }
        if changed {
            let (shown, dropped) = arrange(&self.wanted, &self.built);
            for tile in &dropped {
                self.built.remove(tile);
                self.stale.remove(tile);
            }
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
        // Each chunk is read by the tiles it lies in, one a level, and by those beside it.
        let mut touched = HashSet::new();
        for &(cx, cz) in chunks {
            for level in 0..=MAX_LEVEL {
                let shift = level + TILE.trailing_zeros() as u8 - 4;
                for (dx, dz) in [(-1, -1), (-1, 1), (1, -1), (1, 1), (0, 0)] {
                    touched.insert(TileKey {
                        level,
                        x: (cx + dx) >> shift,
                        z: (cz + dz) >> shift,
                    });
                }
            }
        }
        for tile in touched {
            if (self.built.contains(&tile) || self.building.contains(&tile))
                && chunks.iter().any(|&chunk| tile.reads(chunk))
            {
                self.stale.entry(tile).or_insert(now);
            }
        }
    }

    /// Notes loaded chunks that changed, arrived or left since this was last called.
    pub fn note_changed(&mut self, chunks: impl Iterator<Item = (i32, i32)>) {
        self.unread.extend(chunks);
    }

    /// Hands a few of the loaded chunks that have changed to the workers to be read, so
    /// what is kept of one is as it was when the game let it go.
    fn read_chunks(&mut self, terrain: &Terrain, now: Instant) {
        let Some(land) = &self.land else {
            return;
        };
        if self.workers == 0 {
            return;
        }
        while let Some(&(key, since)) = self.left.front()
            && now.saturating_duration_since(since) >= RECALL
        {
            self.left.pop_front();
            if terrain.chunks.contains_key(&key) {
                continue;
            }
            self.reading += 1;
            self.queue.push(Job::Recall {
                key,
                world: self.world,
                store: Arc::clone(&self.store),
                land: Arc::clone(land),
            });
        }
        for _ in 0..CHUNKS_A_TURN {
            if self.reading >= READING {
                break;
            }
            let Some(key) = self.unread.pop_first() else {
                break;
            };
            let Some(chunk) = terrain.chunks.get(&key) else {
                self.left.push_back((key, now));
                continue;
            };
            self.reading += 1;
            self.queue.push(Job::Chunk {
                key,
                world: self.world,
                chunk: Arc::clone(chunk),
                store: Arc::clone(&self.store),
                land: Arc::clone(land),
            });
        }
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
                    .filter(|(tile, since)| {
                        // No waiting for more of it where the player is looking closely.
                        now.saturating_duration_since(**since) >= SETTLE
                            || self
                                .zoom
                                .is_some_and(|zoom| zoom.sees(**tile, eye.x, eye.z))
                    })
                    .map(|(tile, _)| *tile),
            )
            .filter(|tile| !self.building.contains(tile))
            .collect();
        // What is zoomed in on comes first, then what is nearest.
        let zoom = self.zoom;
        next.sort_by_cached_key(|tile| {
            let unseen = zoom.is_some_and(|zoom| !zoom.sees(*tile, eye.x, eye.z));
            (unseen, tile.distance(eye.x, eye.z) as i64)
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
                smooth: self.smooth,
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
            self.store
                .forget_beyond((eye.x, eye.z), f64::from(self.spec.distance) + FORGET);
        }
        // Those the game is loading itself are read as they load.
        let (cx, cz) = ((eye.x / 16.).floor() as i32, (eye.z / 16.).floor() as i32);
        let loaded = self.spec.loaded;
        let inside = |(x, z): (i32, i32)| {
            let within = |least: i32, middle: i32| {
                least >= middle - loaded && least + BATCH - 1 <= middle + loaded
            };
            within(x * BATCH, cx) && within(z * BATCH, cz)
        };
        let most = self.workers.saturating_sub(1).max(1);
        while self.generating.len() < most {
            // What is zoomed in on before what is nearest, or it would be the last to come.
            let looked_at = self.zoom.and_then(|zoom| {
                self.plan
                    .iter()
                    .rposition(|&batch| zoom.sees(square_tile(batch), eye.x, eye.z))
            });
            let next = match looked_at {
                Some(index) => Some(self.plan.remove(index)),
                None => self.plan.pop(),
            };
            let Some(batch) = next else {
                break;
            };
            if inside(batch) || self.generated.contains(&batch) || !self.generating.insert(batch) {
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
            && self.unread.is_empty()
            && self.reading == 0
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
