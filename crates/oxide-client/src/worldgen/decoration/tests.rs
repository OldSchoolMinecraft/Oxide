use super::*;
use crate::{
    block_update::Ticks, chunk::Chunk, inventory::ItemStack, light_queue, world_tick::Weather,
};
use glam::DVec3;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Chunks in memory, generated on demand, for decoration tests.
pub(crate) struct Area<'a> {
    pub generator: &'a Generator,
    pub chunks: BTreeMap<ChunkKey, Arc<Chunk>>,
    pub populated: BTreeSet<ChunkKey>,
    pub tiles: Vec<Tag>,
    pub time: i64,
    pub weather: Weather,
    /// Items block code dropped, with where they appeared.
    pub drops: Vec<(DVec3, ItemStack)>,
    /// What the End was made with, and where.
    pub made: Vec<(crate::end::Made, DVec3, f32)>,
    /// What the world plays by, where that is not Beta 1.7.3, and the animals that came with
    /// its chunks.
    pub rules: crate::rules::Rules,
    pub animals: Vec<crate::world_mobs::Species>,
    lights: light_queue::Queue,
    ticks: Ticks,
}
impl<'a> Area<'a> {
    pub fn new(generator: &'a Generator) -> Self {
        Self {
            generator,
            chunks: BTreeMap::new(),
            populated: BTreeSet::new(),
            tiles: Vec::new(),
            time: 0,
            weather: Weather::default(),
            drops: Vec::new(),
            made: Vec::new(),
            rules: crate::rules::Rules::default(),
            animals: Vec::new(),
            lights: light_queue::Queue::default(),
            ticks: Ticks::default(),
        }
    }
    /// ChunkProviderServer.loadChunk with the generator: generate, then decorate around, then
    /// drain the lighting queue as MinecraftServer.initWorld does after each load.
    pub fn load(&mut self, key: ChunkKey) {
        if !self.chunks.contains_key(&key) {
            self.chunk(key);
            let generator = self.generator;
            decorate_around(self, generator, key);
            light_queue::drain(self);
        }
    }
    pub fn block(&self, p: IVec3) -> (u8, u8) {
        self.chunks[&key(p)].get_block(p)
    }
}
impl Level for Area<'_> {
    fn loaded(&self, key: ChunkKey) -> bool {
        self.chunks.contains_key(&key)
    }
    fn hell(&self) -> bool {
        self.generator.hell.is_some()
    }
    fn no_sky(&self) -> bool {
        self.generator.hell.is_some() || self.generator.end.is_some()
    }
    fn spawn_end(&mut self, what: crate::end::Made, at: DVec3, yaw: f32) {
        self.made.push((what, at, yaw));
    }
    fn chunk(&mut self, key: ChunkKey) -> &Chunk {
        if !self.chunks.contains_key(&key) {
            let chunk = self.generator.chunk(key.0, key.1);
            self.generator.provided(key.0, key.1);
            self.chunks.insert(key, chunk);
            light_queue::added(self, key);
        }
        &self.chunks[&key]
    }
    fn chunk_mut(&mut self, key: ChunkKey) -> &mut Chunk {
        self.chunk(key);
        Arc::make_mut(self.chunks.get_mut(&key).unwrap())
    }
    fn populated(&self, key: ChunkKey) -> bool {
        self.populated.contains(&key)
    }
    fn set_populated(&mut self, key: ChunkKey) {
        self.populated.insert(key);
    }
    fn add_tile_entity(&mut self, _key: ChunkKey, tag: Tag) {
        self.tiles.push(tag);
    }
    fn remove_tile_entity(&mut self, _p: IVec3) {}
    fn light_queue(&mut self) -> &mut light_queue::Queue {
        &mut self.lights
    }
    fn ticks(&mut self) -> &mut Ticks {
        &mut self.ticks
    }
    fn time(&self) -> i64 {
        self.time
    }
    fn weather(&self) -> Weather {
        self.weather
    }
    fn sky_subtracted(&self) -> i32 {
        0
    }
    fn biome(&self, x: i32, z: i32) -> Biome {
        Biome::of(&self.generator.climate, x, z)
    }
    fn spawn_item(&mut self, at: DVec3, stack: ItemStack, _: Option<DVec3>, _: i32) {
        self.drops.push((at, stack));
    }
    fn rules(&self) -> &crate::rules::Rules {
        &self.rules
    }
    fn spawn_animal(
        &mut self,
        species: crate::world_mobs::Species,
        _at: DVec3,
        _yaw: f32,
        _seed: u64,
        _fleece: u8,
    ) {
        self.animals.push(species);
    }
}

/// Runs `f` on a thread with room for Java's deeply nested fluid ticks.
pub(crate) fn with_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, f)
            .unwrap()
            .join()
            .unwrap()
    })
}

/// FNV-1a, 64 bits, carried on from `hash`: what the golden tests sum a world's bytes with.
pub(crate) const FNV: u64 = 0xcbf2_9ce4_8422_2325;
pub(crate) fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The 5 by 5 chunks around (0, 0) loaded X outer, Z inner, which decorates the 4 by 4 with
/// the lower coordinates in a fixed order.
fn golden_area(generator: &Generator) -> Area<'_> {
    let mut area = Area::new(generator);
    for x in -2..=2 {
        for z in -2..=2 {
            area.load((x, z));
        }
    }
    area
}

/// What the default generator and populate make today, with no Java world to compare: a
/// hash of the blocks and metadata of every decorated chunk, and how many blocks of some
/// ores and plants are in them, so a change shows what moved. A change that is meant to
/// leave Beta 1.7.3 worlds alone must leave these alone.
#[test]
fn decorated_chunks_are_as_they_were() {
    // Coal, iron, gold, diamond, redstone, lapis, clay, logs, tall grass, spawners.
    let counted = [
        block::COAL_ORE,
        block::IRON_ORE,
        block::GOLD_ORE,
        block::DIAMOND_ORE,
        block::REDSTONE_ORE,
        block::LAPIS_ORE,
        block::CLAY,
        block::LOG,
        block::TALL_GRASS,
        block::SPAWNER,
    ];
    let expected: [(i64, u64, [usize; 10]); 2] = [
        (
            173,
            0x55c4_040a_b392_5e3a,
            [1825, 925, 90, 57, 235, 25, 0, 93, 52, 0],
        ),
        (
            -4_172_144_997_902_289_642,
            0x158e_7656_ec0d_bc17,
            [1697, 1007, 124, 45, 428, 40, 13, 0, 90, 1],
        ),
    ];
    let got = with_stack(|| {
        expected.map(|(seed, ..)| {
            let generator = Generator::new(seed);
            let area = golden_area(&generator);
            assert_eq!(area.populated.len(), 16, "seed {seed}");
            let (mut hash, mut counts) = (FNV, [0; 10]);
            for key in &area.populated {
                let chunk = &area.chunks[key];
                hash = fnv(fnv(hash, &chunk.block), &chunk.metadata.inner);
                for (count, id) in counts.iter_mut().zip(counted) {
                    *count += chunk.block.iter().filter(|&&b| b == id).count();
                }
            }
            (seed, hash, counts)
        })
    });
    assert_eq!(got, expected, "(seed, hash, counts)");
}

/// WorldGenMinable as it was first written here: a read through the level for every cell
/// of every sphere, each write straight after its read.
fn vein_one_read_a_cell<L: Level>(w: &mut Blocks<L>, p: IVec3, ore: u8, size: i32) {
    let (a, b) = w.line(p, size);
    for i in 0..=size {
        let (c, rh, rv) = w.blob(a, b, i, size);
        let lo = |k: usize, r: f64| floor(c[k] - r / 2.);
        let hi = |k: usize, r: f64| floor(c[k] + r / 2.);
        for x in lo(0, rh)..=hi(0, rh) {
            let nx = (f64::from(x) + 0.5 - c[0]) / (rh / 2.);
            if nx * nx >= 1. {
                continue;
            }
            for y in lo(1, rv)..=hi(1, rv) {
                let ny = (f64::from(y) + 0.5 - c[1]) / (rv / 2.);
                if nx * nx + ny * ny >= 1. {
                    continue;
                }
                for z in lo(2, rh)..=hi(2, rh) {
                    let nz = (f64::from(z) + 0.5 - c[2]) / (rh / 2.);
                    let q = IVec3::new(x, y, z);
                    if nx * nx + ny * ny + nz * nz < 1. && w.id(q) == block::STONE {
                        w.level.chunk_mut_at(q).set_block(q, ore, 0);
                        w.added(q, ore);
                    }
                }
            }
        }
    }
}

/// World.findTopSolidBlock as it was first written here: a read through the level a block.
fn top_solid_one_read_a_block<L: Level>(w: &mut Blocks<L>, x: i32, z: i32) -> i32 {
    (1..128)
        .rev()
        .find(|&y| {
            let id = w.id(IVec3::new(x, y, z));
            solid(id) || liquid(id)
        })
        .map_or(-1, |y| y + 1)
}

/// `vein` reads a sphere's cells a chunk at a time and `top_solid` a column at a time: the
/// world they leave, the ticks they queue and the heights they find must be the ones the
/// read-a-block forms give, over decorated land, its edges, unloaded chunks around it and
/// heights out of the world.
#[test]
fn veins_and_top_solid_match_reading_a_block_at_a_time() {
    with_stack(|| {
        for seed in [173_i64, 0, -2_919_873, 0x5DEE_CE66] {
            let generator = Generator::new(seed);
            let area = || {
                let mut area = Area::new(&generator);
                for x in -2..=2 {
                    for z in -2..=2 {
                        area.load((x, z));
                    }
                }
                area
            };
            let (mut chunked, mut each) = (area(), area());
            let mut placements = JavaRandom::new(seed);
            let veins = [
                (block::DIRT, 32),
                (block::GRAVEL, 32),
                (block::COAL_ORE, 16),
                (block::IRON_ORE, 8),
                (block::REDSTONE_ORE, 7),
                (block::LAPIS_ORE, 6),
            ];
            for n in 0..600 {
                // Across the land and past it, from below the world to above it.
                let p = IVec3::new(
                    placements.int(112) as i32 - 56,
                    placements.int(160) as i32 - 16,
                    placements.int(112) as i32 - 56,
                );
                let (ore, size) = veins[n % veins.len()];
                let random = || JavaRandom::new(n as i64 * 31 + seed);
                Blocks::new(&mut chunked, random(), JavaRandom::new(0)).vein(p, ore, size);
                vein_one_read_a_cell(
                    &mut Blocks::new(&mut each, random(), JavaRandom::new(0)),
                    p,
                    ore,
                    size,
                );
            }
            assert_eq!(
                chunked.chunks.keys().collect::<Vec<_>>(),
                each.chunks.keys().collect::<Vec<_>>(),
                "seed {seed}: the same chunks made"
            );
            for (key, chunk) in &chunked.chunks {
                let other = &each.chunks[key];
                assert!(
                    chunk.block == other.block,
                    "seed {seed}: chunk {key:?} blocks"
                );
                for i in 0..16 * 16 * 128 {
                    let p = IVec3::new(i as i32 / 2048, i as i32 % 128, i as i32 / 128 % 16);
                    assert_eq!(
                        chunk.get_block(p),
                        other.get_block(p),
                        "seed {seed} {key:?}"
                    );
                }
            }
            assert_eq!(
                chunked.ticks.scheduled(),
                each.ticks.scheduled(),
                "seed {seed}: the same falling gravel in the same order"
            );
            assert!(!chunked.ticks.scheduled().is_empty());
            let mut w = Blocks::new(&mut chunked, JavaRandom::new(0), JavaRandom::new(0));
            for x in -56..56 {
                for z in -56..56 {
                    let expected = top_solid_one_read_a_block(&mut w, x, z);
                    assert_eq!(w.top_solid(x, z), expected, "seed {seed}: column {x}, {z}");
                }
            }
        }
    });
}

#[test]
fn decoration_waits_for_neighbours() {
    with_stack(|| {
        let generator = Generator::new(173);
        let run = || {
            let mut area = Area::new(&generator);
            area.load((0, 0));
            area.load((1, 0));
            area.load((0, 1));
            assert!(area.populated.is_empty(), "needs all three neighbours");
            area.load((1, 1));
            assert_eq!(area.populated, BTreeSet::from([(0, 0)]));
            area
        };
        let (a, b) = (run(), run());
        let mut ores = [0; 256];
        for key in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            assert!(a.chunks[&key].block == b.chunks[&key].block, "repeatable");
            for (i, &id) in a.chunks[&key].block.iter().enumerate() {
                ores[usize::from(id)] += 1;
                if id == block::DIAMOND_ORE {
                    assert!(i % 128 < 16 + 4, "diamonds stay deep");
                }
            }
        }
        assert!(ores[usize::from(block::COAL_ORE)] > 0 && ores[usize::from(block::IRON_ORE)] > 0);
    });
}

#[test]
fn spring_flows_and_settles() {
    with_stack(|| {
        let generator = Generator::new(1);
        let mut area = Area::new(&generator);
        // A stone tunnel along +X: floor y 63, roof y 65, walls z 7 and 9, closed at x 7.
        for key in [
            (-1, -1),
            (-1, 0),
            (-1, 1),
            (0, -1),
            (0, 0),
            (0, 1),
            (1, -1),
            (1, 0),
            (1, 1),
        ] {
            let chunk = Arc::make_mut(area.chunks.entry(key).or_insert_with(Chunk::new));
            for i in 0..16 {
                for k in 0..16 {
                    chunk.set_block(IVec3::new(i, 63, k), block::STONE, 0);
                }
            }
        }
        let source = IVec3::new(8, 64, 8);
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
        for x in 7..24 {
            w.set(IVec3::new(x, 64, 7), block::STONE);
            w.set(IVec3::new(x, 64, 9), block::STONE);
            w.set(IVec3::new(x, 65, 8), block::STONE);
        }
        w.set(IVec3::new(7, 64, 8), block::STONE);
        w.spring(source, block::WATER_MOVING);
        for d in 0..=9 {
            let expected = if d < 8 {
                (block::WATER_STILL, d as u8)
            } else {
                (block::AIR, 0)
            };
            assert_eq!(
                area.block(source + IVec3::X * d),
                expected,
                "{d} blocks along"
            );
        }
    });
}

/// Decorates a fresh Java server world's spawn area in the server's load order and compares
/// every populated chunk with Java's, block for block, plus the dungeon tile entities.
#[test]
#[ignore = "needs OXIDE_BETA_WORLD: a Java server world saved right after its spawn area"]
fn decorated_chunks_match_java() -> anyhow::Result<()> {
    let (source, dir, keys) = crate::world_save::java_world_copy("decoration")?;
    let mut save = crate::world_save::Save::open(&dir)?;
    let generator = Generator::new(save.seed());
    let mut java = BTreeMap::new();
    for key in keys {
        if let Some(loaded) = save.load_chunk(key)? {
            java.insert(key, loaded);
        }
    }
    // level.dat's spawn can be the Nether's: the server builds that world even with
    // allow-nether off, and both share the file. The saved chunks are exactly the 25 x 25
    // area MinecraftServer.initWorld loaded, so start from their lowest corner instead.
    let low = (
        java.keys().map(|k| k.0).min().unwrap_or(0),
        java.keys().map(|k| k.1).min().unwrap_or(0),
    );
    let area = with_stack(|| {
        let mut area = Area::new(&generator);
        // World.getInitialSpawnLocation starts its walk at (0, 0), so that chunk loads first.
        // The rest of the walk used an unseeded Random and is unknown.
        area.load((0, 0));
        // Then MinecraftServer.initWorld's loop, X outer.
        for dx in 0..25 {
            for dz in 0..25 {
                area.load((low.0 + dx, low.1 + dz));
            }
        }
        area
    });
    let (mut checked, mut total) = (0, 0);
    let mut wrong: BTreeMap<(u8, u8), usize> = BTreeMap::new();
    let mut wrong_meta: BTreeMap<u8, usize> = BTreeMap::new();
    let mut wrong_sky = 0;
    // Positions of differing blocks, and of differing block light.
    let (mut differ, mut wrong_block) = (Vec::new(), Vec::new());
    let mut java_tiles = Vec::new();
    for (key, loaded) in &java {
        let populated = loaded.extra.byte("TerrainPopulated") != 0;
        assert_eq!(
            populated,
            area.populated.contains(key),
            "TerrainPopulated of {key:?}"
        );
        // A dungeon can reach into the undecorated edge, so every chunk's tile entities count.
        java_tiles.extend(loaded.extra.list("TileEntities").iter().cloned());
        if !populated {
            continue;
        }
        checked += 1;
        let ours = &area.chunks[key];
        for i in 0..32768 {
            let p = IVec3::new(i >> 11, i & 127, (i >> 7) & 15);
            let (j, o) = (loaded.chunk.get_block(p), ours.get_block(p));
            total += 1;
            let world = p + IVec3::new(key.0 * 16, 0, key.1 * 16);
            if j != o {
                differ.push(world);
            }
            if loaded.chunk.get_block_light(p) != ours.get_block_light(p) {
                wrong_block.push(world);
            }
            if j.0 != o.0 {
                *wrong.entry((j.0, o.0)).or_default() += 1;
            } else if j.1 != o.1 {
                *wrong_meta.entry(j.0).or_default() += 1;
            }
            wrong_sky += usize::from(loaded.chunk.get_sky_light(p) != ours.get_sky_light(p));
        }
    }
    let differing: usize = wrong.values().sum();
    println!(
        "{checked} populated chunks of {}: {} of {total} blocks equal",
        source.display(),
        total - differing
    );
    let mut biomes = BTreeMap::new();
    for &(x, z) in &area.populated {
        *biomes
            .entry(format!(
                "{:?}",
                Biome::of(&generator.climate, x * 16 + 16, z * 16 + 16)
            ))
            .or_insert(0) += 1;
    }
    println!("decorated as: {biomes:?}");
    println!("(java, ours) block differences: {wrong:?}");
    println!("metadata differences by block: {wrong_meta:?}");
    // Block light reaches 15 blocks, so lava that flowed differently explains differences
    // that close to a differing block.
    let unexplained_light: Vec<_> = wrong_block
        .iter()
        .filter(|&&w| !differ.iter().any(|&d| (d - w).abs().element_sum() <= 15))
        .collect();
    println!(
        "light differences: sky {wrong_sky}, block {} ({} away from differing blocks)",
        wrong_block.len(),
        unexplained_light.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        checked >= 500,
        "expected a whole spawn area, got {checked} chunks"
    );
    // Fluids flow with World.rand, which Java leaves unseeded, and harden to cobblestone or
    // obsidian where lava meets water. Plants and lake grass test light that Java's lighting
    // queue spread sideways between chunk loads.
    let random = |id: u8| {
        liquid(id)
            || matches!(
                id,
                block::AIR
                    | block::COBBLESTONE
                    | block::OBSIDIAN
                    | block::TALL_GRASS
                    | block::DANDELION
                    | block::POPPY
                    | block::BROWN_MUSHROOM
                    | block::RED_MUSHROOM
            )
    };
    // Overlapping veins keep whichever came first, so the unknown walk chunks reorder a few
    // near (0, 0). A vein missing from stone would not be an ordering effect. A spring needs
    // one open side, which a neighbour's lake may only carve after the spring was tried.
    let vein = |id: u8| {
        matches!(
            id,
            block::DIRT
                | block::GRAVEL
                | block::COAL_ORE
                | block::IRON_ORE
                | block::GOLD_ORE
                | block::REDSTONE_ORE
                | block::DIAMOND_ORE
                | block::LAPIS_ORE
        )
    };
    let (mut reordered, mut unexplained) = (0, Vec::new());
    for (&(j, o), &n) in &wrong {
        let spring = |a: u8, b: u8| liquid(a) && b == block::STONE;
        if vein(j) && vein(o) || spring(j, o) || spring(o, j) {
            reordered += n;
        } else if !(random(j) && random(o) || (j, o) == (block::DIRT, block::GRASS) && n <= 2) {
            unexplained.push(((j, o), n));
        }
    }
    assert!(unexplained.is_empty(), "{unexplained:?}");
    assert!(
        reordered * 100_000 < total,
        "{reordered} vein and spring blocks reordered"
    );
    assert!(differing * 20_000 < total, "{differing} differing blocks");
    assert!(wrong_meta.keys().all(|&id| liquid(id)), "{wrong_meta:?}");
    assert_eq!(wrong_sky, 0, "skylight differs");
    // Seeds 173 and 4261323340698881416 each have one enclosed lava pocket whose own blocks
    // hold different light, with every block around them equal; the cause is not known.
    assert!(
        unexplained_light.len() <= 8,
        "block light differs at {unexplained_light:?}"
    );
    let mut ours = area.tiles.clone();
    let mut theirs = java_tiles;
    let position = |t: &Tag| (t.int("x"), t.int("y"), t.int("z"));
    ours.sort_by_key(position);
    theirs.sort_by_key(position);
    assert!(
        !theirs.is_empty() && ours == theirs,
        "dungeon chests and spawners differ"
    );
    Ok(())
}
