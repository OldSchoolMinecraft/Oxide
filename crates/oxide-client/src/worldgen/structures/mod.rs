//! The structures of Beta 1.8 and Release 1.0, as Beta 1.9 pre6 makes them: abandoned
//! mineshafts, villages and strongholds in the Overworld, fortresses in the Nether. Each is on
//! only where the world's rules say so (`structures.*`), with either family of terrain.
//!
//! `framework`, `mineshaft`, `stronghold`, `village` with `buildings`, `fortress` and `fluid`
//! are copies of ports that were checked value for value against the Java classes; they keep
//! that version's block ids. This file is what Oxide puts round them: where the starts are
//! kept (`Found`), the world they write to (`LevelBlocks`, which swaps what Oxide lacks by
//! `worldgen::substitute`), and the chests and spawners they ask for.
//!
//! Where a structure starts and how it is laid out follows from the seed and the rules alone.
//! Java learns of a start when a chunk within 8 chunks of it is generated, so there it hangs on
//! the order chunks were made in; here a chunk being populated asks about the four chunks its
//! decoration covers, which is all Java is sure to have asked by then. And where Java builds
//! the structures of a chunk in the order of a HashMap, which the count of starts it knows
//! changes, they are built here in the order of their chunks.
//!
//! What a structure has built is not saved, as Java did not save it before Release 1.6.4: a
//! village's pieces settle on the ground the first time a chunk builds them, and a piece that
//! meets water is given up for good, so a structure whose chunks are populated in two sessions
//! may meet itself a block out.

mod buildings;
mod fluid;
mod fortress;
pub(crate) mod framework;
mod mineshaft;
mod stronghold;
mod village;

use crate::{
    biome::{Climate, JavaRandom},
    block,
    block_update::{self, ChunkKey, Level, key, opaque},
    generation::{Biome, Generator},
    nbt::Tag,
    rules::{TerrainKind, WorldGen},
    worldgen::{
        layered::layers::Layers,
        substitute::{self, Swap},
    },
};
use framework::{
    CHEST_SLOTS, ItemStack, MapGenStructure, StructureBoundingBox, StructureKind, TileSink, World,
};
use glam::IVec3;
use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{Arc, Mutex},
};

#[cfg(test)]
mod tests;

/// The structures a generator has found so far. Nothing is made until a rule asks for one.
#[derive(Default)]
pub(crate) struct Found(Mutex<Option<State>>);

type BiomeLayer = Box<dyn FnMut(i32, i32, i32, i32) -> Vec<i32> + Send>;

struct State {
    mineshafts: mineshaft::MapGenMineshaft,
    villages: village::MapGenVillage,
    strongholds: stronghold::MapGenStronghold<BiomeLayer>,
    fortresses: fortress::MapGenNetherBridge,
    /// The chunks MapGenBase.generate has been run for.
    asked: HashSet<ChunkKey>,
}

/// Whose structures a world has, where the versions differ: where they start, how strongholds and
/// mineshafts are laid out, and in what order populate builds the kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edition {
    /// Beta 1.8.1's: the `adventure` terrain.
    Adventure,
    /// Beta 1.9 pre6's, which every world had whose structures are of Beta 1.7.3's blocks. They
    /// keep them, as what they have built follows from it.
    Pre6,
    /// Release 1.0's, for the worlds that build of its own blocks: strongholds in cold biomes too
    /// and never without a portal room, and built after the villages and not before all else.
    Release,
}

impl Edition {
    pub(crate) fn of(rules: &WorldGen) -> Self {
        if rules.generator == TerrainKind::Adventure {
            Self::Adventure
        } else if rules.own_blocks {
            Self::Release
        } else {
            Self::Pre6
        }
    }
}

/// BiomeGenBase.plains and desert: MapGenVillage.villageSpawnBiomes.
const VILLAGE_BIOMES: [u8; 2] = [1, 2];

/// WorldChunkManager as the structures ask it, for either family of terrain.
enum Biomes {
    /// Alpha and Beta's biomes, by temperature and humidity, named as Release 1.0's.
    Climate(Climate),
    /// The GenLayer stack itself.
    Layered(Layers),
}

impl Biomes {
    fn of(generator: &Generator) -> Self {
        match generator.rules.generator {
            TerrainKind::Climate | TerrainKind::Alpha => {
                Self::Climate(Climate::new(generator.seed))
            }
            kind => Self::Layered(Layers::of(kind, generator.seed)),
        }
    }

    /// The Release 1.0 biome a Beta biome stands for: plains (1), desert (2), forest (4),
    /// taiga (5), swampland (6), ice plains (12). Villages want the first two; strongholds
    /// want desert, forest, swampland or extreme hills, which Beta has not.
    fn release(biome: Biome) -> u8 {
        match biome {
            Biome::Plains | Biome::Savanna | Biome::Shrubland => 1,
            Biome::Desert => 2,
            Biome::Forest | Biome::SeasonalForest | Biome::Rainforest => 4,
            Biome::Taiga => 5,
            Biome::Swampland => 6,
            Biome::Tundra => 12,
        }
    }

    /// GenLayer.func_35500_a of WorldChunkManager.field_34903_b: the biomes of the cells of
    /// four blocks square from cell (x, z), `w` across and `h` deep, indexed `i + j * w`. A
    /// cell of the climate's is the biome in its middle.
    fn quarter(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        match self {
            Self::Layered(layers) => layers
                .biomes_quarter(x, z, w, h)
                .into_iter()
                .map(i32::from)
                .collect(),
            Self::Climate(climate) => (0..h)
                .flat_map(|j| (0..w).map(move |i| (i, j)))
                .map(|(i, j)| {
                    let bx = x.wrapping_add(i).wrapping_mul(4).wrapping_add(2);
                    let bz = z.wrapping_add(j).wrapping_mul(4).wrapping_add(2);
                    i32::from(Self::release(Biome::of(climate, bx, bz)))
                })
                .collect(),
        }
    }

    /// WorldChunkManager.areBiomesViable: every cell of the square of `radius` blocks round
    /// the block (x, z) has one of the `allowed` biomes.
    fn viable(&self, x: i32, z: i32, radius: i32, allowed: &[u8]) -> bool {
        match self {
            Self::Layered(layers) => layers.are_biomes_viable(x, z, radius, allowed),
            Self::Climate(_) => {
                let x0 = x.wrapping_sub(radius) >> 2;
                let z0 = z.wrapping_sub(radius) >> 2;
                let x1 = x.wrapping_add(radius) >> 2;
                let z1 = z.wrapping_add(radius) >> 2;
                self.quarter(x0, z0, x1 - x0 + 1, z1 - z0 + 1)
                    .iter()
                    .all(|&id| allowed.contains(&(id as u8)))
            }
        }
    }
}

impl State {
    fn new(generator: &Generator) -> Self {
        let biomes = Arc::new(Biomes::of(generator));
        let viable = biomes.clone();
        let villages = village::VillageKind::new(Box::new(move |x, z, radius| {
            viable.viable(x, z, radius, &VILLAGE_BIOMES)
        }));
        let layer: BiomeLayer = Box::new(move |x, z, w, h| biomes.quarter(x, z, w, h));
        let mut strongholds = stronghold::StrongholdKind::new(layer);
        // Java's 63 is the level its sea is filled to: the rules' own here.
        let sea_level = generator.rules.sea_level;
        strongholds.sea_level = sea_level;
        let edition = Edition::of(&generator.rules);
        strongholds.edition = edition;
        strongholds.portal = generator.rules.end;
        if generator.rules.strongholds && generator.hell.is_none() {
            // Java places the three the first time a chunk is asked about, with the random
            // numbers that chunk was to have, which it then goes without. They are placed
            // here before any chunk is asked, so that no chunk's start hangs on being first.
            strongholds.locate(generator.seed, &mut JavaRandom::new(0));
        }
        Self {
            mineshafts: MapGenStructure::new(mineshaft::MineshaftKind {
                sea_level,
                adventure: edition == Edition::Adventure,
            }),
            villages: MapGenStructure::new(villages),
            strongholds: MapGenStructure::new(strongholds),
            fortresses: MapGenStructure::new(fortress::NetherBridgeKind),
            asked: HashSet::new(),
        }
    }

    /// MapGenBase.generate for the chunks whose generation Java is sure to have behind it
    /// when (cx, cz) is populated, the four its decoration covers, and for the ring around
    /// them. `each` runs it for every kind of structure the rules have.
    ///
    /// The four alone know every start within 8 chunks of them, which is short of a
    /// village's longest road by a few blocks (112 from its well to a road's start, and a
    /// road of up to 35): the end of one would be built or not by which chunks were
    /// populated first. Java has the same gap, and hides it by generating land well ahead of
    /// what it populates. The ring closes it, so what is built is the same from every side.
    fn ask(&mut self, (cx, cz): ChunkKey, mut each: impl FnMut(&mut Self, ChunkKey)) {
        for x in cx - 1..=cx + 2 {
            for z in cz - 1..=cz + 2 {
                if self.asked.insert((x, z)) {
                    each(self, (x, z));
                }
            }
        }
    }
}

/// MapGenStructure.generateStructuresInChunk, but for the order: the starts that reach the
/// chunk are built by their chunk's x, then z, not as Java's HashMap happens to hold them.
fn build<K: StructureKind>(
    found: &mut MapGenStructure<K>,
    world: &mut World,
    random: &mut JavaRandom,
    (cx, cz): ChunkKey,
) -> bool {
    let x = (cx << 4) + 8;
    let z = (cz << 4) + 8;
    let clip = StructureBoundingBox::new_xz(x, z, x + 15, z + 15);
    let mut starts: Vec<(i32, i32, usize)> = found
        .coord_map
        .order()
        .into_iter()
        .map(|entry| {
            let chunk = found.coord_map.key_at(entry);
            (chunk as i32, (chunk >> 32) as i32, entry)
        })
        .collect();
    starts.sort_unstable();
    let mut generated = false;
    for (_, _, entry) in starts {
        let start = found.coord_map.value_at_mut(entry);
        if start.sizeable
            && start
                .bounding_box
                .is_inside_structure_bb(x, z, x + 15, z + 15)
        {
            start.generate_structure(world, random, &clip);
            generated = true;
        }
    }
    generated
}

/// The structures' part of Beta 1.9 pre6's ChunkProviderGenerate.populate, with the random
/// numbers of the chunk: strongholds, mineshafts, then villages, each if the rules have it, or in
/// Release 1.0's order: mineshafts, villages, strongholds.
/// Whether a village reaches the chunk, where populate then makes no lakes.
pub fn populate(
    level: &mut impl Level,
    generator: &Generator,
    chunk: ChunkKey,
    random: &mut JavaRandom,
) -> bool {
    let rules = &*generator.rules;
    if !(rules.strongholds || rules.mineshafts || rules.villages) {
        return false;
    }
    let seed = generator.seed;
    let mut found = generator.structures.0.lock().expect("structures");
    let state = found.get_or_insert_with(|| State::new(generator));
    state.ask(chunk, |state, (x, z)| {
        if rules.mineshafts {
            state.mineshafts.generate(seed, x, z);
        }
        if rules.villages {
            state.villages.generate(seed, x, z);
        }
        if rules.strongholds {
            state.strongholds.generate(seed, x, z);
        }
    });
    let release = Edition::of(rules) == Edition::Release;
    let late = level.rules().mobs.late;
    let mut blocks = LevelBlocks::new(level, seed, rules, chunk);
    let mut tiles = Tiles {
        late,
        ..Tiles::new(rules)
    };
    let mut world = World::new(&mut blocks, &mut tiles);
    if rules.strongholds && !release {
        build(&mut state.strongholds, &mut world, random, chunk);
    }
    if rules.mineshafts {
        build(&mut state.mineshafts, &mut world, random, chunk);
    }
    let village = rules.villages && build(&mut state.villages, &mut world, random, chunk);
    if rules.strongholds && release {
        build(&mut state.strongholds, &mut world, random, chunk);
    }
    // The villagers the houses ask for, taken whether the world has any or not.
    let villagers = std::mem::take(&mut *state.villages.kind.villagers.lock().expect("villagers"));
    tiles.place(&mut blocks);
    if late.villager {
        settle(blocks.w.get_mut().level, seed, &villagers);
    }
    village
}

/// ComponentVillage.func_40044_a's villagers join the world. Each one's own random is seeded
/// by the world and where it stands: nothing is drawn for it from what makes the land.
fn settle(level: &mut impl Level, seed: i64, villagers: &[village::VillagerSpawn]) {
    for villager in villagers {
        let mixed = i64::from(villager.x)
            .wrapping_mul(341_873_128_712)
            .wrapping_add(i64::from(villager.z).wrapping_mul(132_897_987_541))
            .wrapping_add(i64::from(villager.y));
        let own = JavaRandom::new(mixed ^ seed).long() as u64;
        let at = glam::DVec3::new(
            f64::from(villager.x) + 0.5,
            f64::from(villager.y),
            f64::from(villager.z) + 0.5,
        );
        let profession = villager.profession.clamp(0, 255) as u8;
        level.spawn_animal(crate::world_mobs::Species::Villager, at, 0., own, profession);
    }
}

/// The fortresses' part of ChunkProviderHell.populate, which comes before the rest of it.
/// No piece of a fortress draws from hellRNG, so none is taken.
pub fn populate_nether(level: &mut impl Level, generator: &Generator, chunk: ChunkKey) {
    if !generator.rules.nether_fortresses {
        return;
    }
    let seed = generator.seed;
    let mut found = generator.structures.0.lock().expect("structures");
    let state = found.get_or_insert_with(|| State::new(generator));
    state.ask(chunk, |state, (x, z)| state.fortresses.generate(seed, x, z));
    let late = level.rules().mobs.late;
    let mut blocks = LevelBlocks::new(level, seed, &generator.rules, chunk);
    let mut tiles = Tiles {
        late,
        ..Tiles::new(&generator.rules)
    };
    let mut world = World::new(&mut blocks, &mut tiles);
    build(
        &mut state.fortresses,
        &mut world,
        &mut JavaRandom::new(0),
        chunk,
    );
    tiles.place(&mut blocks);
}

/// World.func_40477_b("Stronghold"): the middle of the nearest stronghold, as an eye of ender
/// looks for it. `None` in a world without them, and out of the Overworld.
pub(crate) fn nearest_stronghold(generator: &Generator, at: IVec3) -> Option<IVec3> {
    let overworld =
        generator.hell.is_none() && generator.islands.is_none() && generator.end.is_none();
    if !generator.rules.strongholds || !overworld {
        return None;
    }
    let mut found = generator.structures.0.lock().expect("structures");
    let state = found.get_or_insert_with(|| State::new(generator));
    (state.strongholds)
        .find_nearest(generator.seed, at.x, at.y, at.z)
        .map(IVec3::from)
}

/// MapGenStructure.func_40483_a of the fortresses: whether the block is inside one of their
/// pieces, where Release 1.0's Nether has other monsters spawn.
pub(crate) fn in_fortress(generator: &Generator, p: IVec3) -> bool {
    if !generator.rules.nether_fortresses || generator.hell.is_none() {
        return false;
    }
    let seed = generator.seed;
    let mut found = generator.structures.0.lock().expect("structures");
    let state = found.get_or_insert_with(|| State::new(generator));
    state.ask(key(p), |state, (x, z)| state.fortresses.generate(seed, x, z));
    state.fortresses.is_inside_structure(p.x, p.y, p.z)
}

/// The world as the structures write it: Oxide's, through the block rules that decoration
/// goes through, so that a chest gets its tile entity, a furnace turns to face the room, gravel
/// asks to fall and light follows. Blocks come in by Beta 1.9 pre6's ids and are written as
/// what `substitute` gives for them.
struct LevelBlocks<'a, L: Level> {
    /// The framework reads through `&self`, and Oxide's chunks are read through `&mut`.
    w: RefCell<block_update::Blocks<'a, L>>,
    /// The rules' sea level, which a village's ground is no lower than.
    sea_level: i32,
    swap: Swap,
}

impl<'a, L: Level> LevelBlocks<'a, L> {
    fn new(level: &'a mut L, seed: i64, rules: &WorldGen, (cx, cz): ChunkKey) -> Self {
        // World.rand stands in for itself as in the rest of decoration.
        let mixed = i64::from(cx)
            .wrapping_mul(341_873_128_712)
            .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541));
        let mut w = block_update::Blocks::new(
            level,
            JavaRandom::new(0),
            JavaRandom::new(mixed ^ seed ^ 0x5DEE_CE66),
        );
        w.fall_instantly = true;
        Self {
            w: RefCell::new(w),
            sea_level: rules.sea_level,
            swap: Swap::of(rules),
        }
    }
}

impl<L: Level> framework::Blocks for LevelBlocks<'_, L> {
    fn get(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        let mut w = self.w.borrow_mut();
        let p = IVec3::new(x, y, z);
        if !w.level.loaded(key(p)) {
            return (block::AIR, 0);
        }
        match (w.id(p), w.meta(p)) {
            // The structures' own blocks, as they are.
            (id @ 97..=122, meta) if self.swap.block(id, meta).0 == id => (id, meta),
            // A mod's block, whose number Beta 1.9 pre6 has for a block of its own: stone if
            // it fills its place, or nothing.
            (97.., _) if opaque(w.id(p)) => (block::STONE, 0),
            (97.., _) => (block::AIR, 0),
            found => found,
        }
    }

    fn set(&mut self, x: i32, y: i32, z: i32, id: u8, meta: u8) {
        let (put, put_meta) = self.swap.block(id, meta);
        if id != block::AIR && (put, put_meta) == substitute::SKIP {
            return;
        }
        let w = self.w.get_mut();
        let p = IVec3::new(x, y, z);
        // A piece is built a chunk at a time, inside what is loaded; lava let loose is not.
        if !w.level.loaded(key(p)) {
            return;
        }
        if put != block::TORCH {
            w.set_with_meta(p, put, put_meta);
            return;
        }
        // BlockTorch.onBlockAdded: the pieces write torches with no side, and the torch takes
        // the first it can hold on to, or falls off (dropTorchIfCantStay; nothing is dropped).
        let below = w.id(p - IVec3::Y);
        let side = if w.normal(p - IVec3::X) {
            1
        } else if w.normal(p + IVec3::X) {
            2
        } else if w.normal(p - IVec3::Z) {
            3
        } else if w.normal(p + IVec3::Z) {
            4
        } else if block_update::normal(below) || below == block::FENCE {
            5
        } else {
            w.set(p, block::AIR);
            return;
        };
        w.set_with_meta(p, block::TORCH, side);
    }

    fn chunk_exists(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.w.borrow().level.loaded((chunk_x, chunk_z))
    }

    fn sea_level(&self) -> i32 {
        self.sea_level
    }

    fn world_rand_next_int(&mut self, bound: i32) -> i32 {
        self.w.get_mut().world_random.int(bound.max(1) as u32) as i32
    }

    fn schedule_block_update(&mut self, x: i32, y: i32, z: i32, id: i32, delay: i32) {
        self.w
            .get_mut()
            .schedule_in(IVec3::new(x, y, z), id as u8, i64::from(delay));
    }
}

/// The chests and spawners the pieces asked for, given their tile entities once the pieces
/// are done: the last asked for at a place has it, if its block is still there.
struct Tiles {
    swap: Swap,
    chests: Vec<(IVec3, Vec<Tag>)>,
    spawners: Vec<(IVec3, &'static str)>,
    /// The mobs after Beta 1.7.3 the world has.
    late: crate::rules::LateMobs,
}

impl TileSink for Tiles {
    fn chest(&mut self, x: i32, y: i32, z: i32, slots: &[Option<ItemStack>; CHEST_SLOTS]) {
        let items = slots
            .iter()
            .enumerate()
            .filter_map(|(slot, stack)| {
                let stack = (*stack)?;
                let (id, damage) = self.swap.item(stack.id, stack.damage)?;
                Some(Tag::Compound(vec![
                    ("Slot".into(), Tag::Byte(slot as i8)),
                    ("id".into(), Tag::Short(id)),
                    ("Count".into(), Tag::Byte(stack.count as i8)),
                    ("Damage".into(), Tag::Short(damage)),
                ]))
            })
            .collect();
        self.chests.push((IVec3::new(x, y, z), items));
    }

    fn spawner(&mut self, x: i32, y: i32, z: i32, mob: &str) {
        // Of the mobs the world has, unless its structures are their own: then Java's names.
        let named = match self.swap.own {
            true => self.swap.spawner_mob(mob),
            false if mob == "Blaze" && self.late.blaze => "Blaze",
            false => substitute::spawner_mob_among(mob, &self.late),
        };
        self.spawners.push((IVec3::new(x, y, z), named));
    }
}

impl Tiles {
    fn new(rules: &WorldGen) -> Self {
        Self {
            swap: Swap::of(rules),
            chests: Vec::new(),
            spawners: Vec::new(),
            late: Default::default(),
        }
    }

    fn place<L: Level>(self, blocks: &mut LevelBlocks<L>) {
        let w = blocks.w.get_mut();
        for (p, items) in self.chests {
            if w.id(p) == block::CHEST {
                let mut tag = tile_entity("Chest", p);
                tag.set("Items", Tag::List(10, items));
                w.level.add_tile_entity(key(p), tag);
            }
        }
        for (p, mob) in self.spawners {
            if w.id(p) == block::SPAWNER {
                let mut tag = tile_entity("MobSpawner", p);
                tag.set("EntityId", Tag::String(mob.into()));
                tag.set("Delay", Tag::Short(20));
                w.level.add_tile_entity(key(p), tag);
            }
        }
    }
}

fn tile_entity(id: &str, p: IVec3) -> Tag {
    Tag::Compound(vec![
        ("id".into(), Tag::String(id.into())),
        ("x".into(), Tag::Int(p.x)),
        ("y".into(), Tag::Int(p.y)),
        ("z".into(), Tag::Int(p.z)),
    ])
}

/// For a test that goes looking for a structure: the starts of `kind` ("mineshaft",
/// "village", "stronghold" or "fortress") that are built, among those MapGenBase.generate
/// finds from every chunk within `reach` of `centre`, as their chunk and their box (least x,
/// y and z, then greatest). Strongholds are looked for round the first of the world's three.
/// A generator of its own does the looking: `generator` has found nothing by it.
#[cfg(test)]
pub(crate) fn starts_near(
    generator: &Generator,
    kind: &str,
    centre: ChunkKey,
    reach: i32,
) -> Vec<(ChunkKey, [i32; 6])> {
    fn found<K: StructureKind>(
        map: &mut MapGenStructure<K>,
        seed: i64,
        (cx, cz): ChunkKey,
        reach: i32,
    ) -> Vec<(ChunkKey, [i32; 6])> {
        // Each call looks 8 chunks round its own.
        for x in (cx - reach..=cx + reach).step_by(16) {
            for z in (cz - reach..=cz + reach).step_by(16) {
                map.generate(seed, x, z);
            }
        }
        let mut starts = Vec::new();
        for entry in map.coord_map.order() {
            let (key, start) = (map.coord_map.key_at(entry), map.coord_map.value_at(entry));
            let b = &start.bounding_box;
            if start.sizeable {
                starts.push((
                    (key as i32, (key >> 32) as i32),
                    [b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z],
                ));
            }
        }
        starts.sort_unstable();
        starts
    }
    let mut state = State::new(generator);
    let seed = generator.seed;
    match kind {
        "mineshaft" => found(&mut state.mineshafts, seed, centre, reach),
        "village" => found(&mut state.villages, seed, centre, reach),
        "fortress" => found(&mut state.fortresses, seed, centre, reach),
        "stronghold" => {
            let first = state.strongholds.kind.structure_coords.expect("placed")[0];
            found(&mut state.strongholds, seed, first, reach)
        }
        other => panic!("no structure is a {other}"),
    }
}
