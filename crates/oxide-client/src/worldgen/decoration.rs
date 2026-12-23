//! Beta Overworld decoration (ChunkProviderGenerate.populate): lakes, dungeons, ores, trees,
//! plants, springs and snow, written into chunks that are already generated.
//!
//! Decoration goes through the block rules in `block_update`, as Java's world does during
//! population: springs run their fluid flow at once (`World.scheduledUpdatesAreImmediate`), and
//! other scheduled ticks join the world's tick list. Light changes go to the lighting queue
//! (`light_queue`), which the caller drains. Item drops are not kept yet.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{
        Blocks, ChunkKey, Level, SIDES, in_height, key, lava, liquid, opaque, solid, water,
    },
    generation::{Biome, Generator, cos, floor, sin},
    nbt::Tag,
    rules::{TerrainKind, WorldGen},
};
use glam::IVec3;
use std::f32::consts::PI;

/// ChunkProviderServer.loadChunk: once `key` is loaded, decorate each chunk among it and its
/// -X/-Z neighbours whose +X, +Z and +XZ neighbours are all loaded.
pub fn decorate_around(level: &mut impl Level, generator: &Generator, (x, z): ChunkKey) {
    for target in [(x, z), (x - 1, z), (x, z - 1), (x - 1, z - 1)] {
        let (tx, tz) = target;
        let ready = [(tx, tz), (tx + 1, tz), (tx, tz + 1), (tx + 1, tz + 1)]
            .into_iter()
            .all(|k| level.loaded(k));
        if ready && !level.populated(target) {
            level.set_populated(target);
            populate(level, generator, target);
        }
    }
}

impl<L: Level> Blocks<'_, L> {
    pub(crate) fn int(&mut self, bound: u32) -> i32 {
        self.random.int(bound) as i32
    }
    /// A position in the chunk's 16x16 area plus `offset`, drawn X, Y, Z as populate does.
    pub(crate) fn at(
        &mut self,
        base: (i32, i32),
        offset: i32,
        y: impl FnOnce(&mut Self) -> i32,
    ) -> IVec3 {
        let x = base.0 + self.int(16) + offset;
        let y = y(self);
        let z = base.1 + self.int(16) + offset;
        IVec3::new(x, y, z)
    }
    /// `nextInt(nextInt(120) + 8)`: springs and lava lakes favour low heights.
    pub(crate) fn spring_y(&mut self) -> i32 {
        let n = self.int(120) as u32 + 8;
        self.int(n)
    }
    /// `nextInt(4) + 1`, a loot stack size.
    fn loot_count(&mut self) -> i8 {
        self.int(4) as i8 + 1
    }
    /// `x + nextInt(n) - nextInt(n)`, the scatter the plant generators use.
    pub(crate) fn spread(&mut self, centre: i32, n: u32) -> i32 {
        let a = self.int(n);
        centre + a - self.int(n)
    }
    pub(crate) fn scatter(&mut self, p: IVec3, xz: u32, y: u32) -> IVec3 {
        let x = self.spread(p.x, xz);
        let y = self.spread(p.y, y);
        let z = self.spread(p.z, xz);
        IVec3::new(x, y, z)
    }
}

/// ChunkProviderGenerate.populate for one chunk. Its +X, +Z and +XZ neighbours must be loaded.
pub fn populate(level: &mut impl Level, generator: &Generator, (cx, cz): ChunkKey) {
    if let Some(hell) = &generator.hell {
        // Release 1.0's fortresses come first in ChunkProviderHell.populate, and draw nothing
        // from its random numbers. Nothing is done unless the rules have them.
        crate::worldgen::structures::populate_nether(level, generator, (cx, cz));
        return hell.populate(level, (cx, cz));
    }
    if let Some(islands) = &generator.islands {
        return islands.populate(level, (cx, cz));
    }
    if let Some(end) = &generator.end {
        return end.populate(level, (cx, cz));
    }
    // The Overworld's, by the family of terrain the world's rules name.
    match generator.rules.generator {
        TerrainKind::Climate | TerrainKind::Alpha => {
            populate_climate(level, generator, (cx, cz));
        }
        // Beta 1.8's: the biome's own decorator, and the structures.
        TerrainKind::Adventure | TerrainKind::Layered => crate::layered::decorate::populate(level, generator, (cx, cz)),
    }
}

/// ChunkProviderGenerate.populate of Alpha and Beta's terrain, with the world's rules for its
/// numbers. A feature the rules leave out is skipped whole, with its random draws, so what
/// comes after it in the chunk moves; but an ore or the clay left out still draws, and only
/// places nothing, so that the rest stays where it was.
///
/// Where Alpha 1.2.6's populate is another (`alpha`), its own way is in `worldgen::alpha`; an
/// option Alpha had no part of (lapis, birches, tall grass) draws nothing there unless it is on.
fn populate_climate(level: &mut impl Level, generator: &Generator, (cx, cz): ChunkKey) {
    let rules = &*generator.rules;
    let alpha = rules.generator == TerrainKind::Alpha;
    let sea = rules.sea_level;
    let seed = generator.seed;
    let (bx, bz) = (cx * 16, cz * 16);
    let biome = Biome::of(&generator.climate, bx + 16, bz + 16);
    let mut random = JavaRandom::new(seed);
    let salt_x = random.long() / 2 * 2 + 1;
    let salt_z = random.long() / 2 * 2 + 1;
    let mixed = i64::from(cx)
        .wrapping_mul(salt_x)
        .wrapping_add(i64::from(cz).wrapping_mul(salt_z));
    let mut w = Blocks::new(
        level,
        JavaRandom::new(mixed ^ seed),
        JavaRandom::new(mixed ^ seed ^ 0x5DEE_CE66),
    );
    w.fall_instantly = true;
    let base = (bx, bz);
    // Beta 1.8's structures come first, where the rules have any: without them nothing is
    // drawn. A chunk a village reaches gets no lakes, and their chances are not drawn.
    let village = (rules.strongholds || rules.mineshafts || rules.villages)
        && crate::worldgen::structures::populate(&mut *w.level, generator, (cx, cz), &mut w.random);
    if !village && rules.water_lakes && w.int(bound(rules.water_lake_rarity)) == 0 {
        let p = w.at(base, 8, |w| w.int(128));
        w.lake_of(p, block::WATER_STILL, alpha);
    }
    if !village && rules.lava_lakes && w.int(bound(rules.lava_lake_rarity)) == 0 {
        let p = w.at(base, 8, |w| w.spring_y());
        if p.y < sea || w.int(10) == 0 {
            w.lake_of(p, block::LAVA_STILL, alpha);
        }
    }
    if rules.dungeons {
        for _ in 0..rules.dungeon_attempts {
            let p = w.at(base, 8, |w| w.int(128));
            w.dungeon_of(p, alpha);
        }
    }
    let clay = rules.clay;
    for _ in 0..clay.attempts {
        let p = w.at(base, 0, |w| w.int(bound(clay.max_height)));
        if alpha {
            w.alpha_vein(p, (block::SAND, block::CLAY), clay.size.max(1), clay.enabled);
        } else {
            w.clay(p, clay.size.max(1), clay.enabled);
        }
    }
    for (rule, ore) in [
        (rules.dirt, block::DIRT),
        (rules.gravel, block::GRAVEL),
        (rules.coal, block::COAL_ORE),
        (rules.iron, block::IRON_ORE),
        (rules.gold, block::GOLD_ORE),
        (rules.redstone, block::REDSTONE_ORE),
        (rules.diamond, block::DIAMOND_ORE),
    ] {
        for _ in 0..rule.attempts {
            let p = w.at(base, 0, |w| w.int(bound(rule.max_height)));
            if alpha {
                w.alpha_vein(p, (block::STONE, ore), rule.size.max(1), rule.enabled);
            } else {
                w.ore(p, ore, rule.size.max(1), rule.enabled);
            }
        }
    }
    // Lapis: the sum of two draws, so thickest at its height and none at twice it.
    let lapis = rules.lapis;
    let attempts = if alpha && !lapis.enabled { 0 } else { lapis.attempts };
    for _ in 0..attempts {
        let p = w.at(base, 0, |w| {
            let a = w.int(bound(lapis.max_height));
            a + w.int(bound(lapis.max_height))
        });
        w.ore(p, block::LAPIS_ORE, lapis.size.max(1), lapis.enabled);
    }

    use Biome::*;
    if rules.trees {
        let noise = generator.tree_noise(bx, bz) / 8.;
        let tree_noise = ((noise + w.random.double() * 4. + 4.) / 3.) as i32;
        let mut trees = i32::from(w.int(10) == 0);
        trees += match biome {
            Forest | Rainforest | Taiga => tree_noise + 5,
            SeasonalForest => tree_noise + 2,
            Desert | Tundra | Plains => -20,
            _ => 0,
        };
        trees += rules.tree_density;
        // Swamp trees with their vines, as many as BiomeGenSwamp of Release 1.0 has.
        let swamp = biome == Swampland && rules.vines;
        if swamp {
            trees += 2;
        }
        let mut one_kind = (alpha && !rules.birch && !rules.spruce)
            .then(|| crate::worldgen::alpha::Trees::pick(biome, &mut w.random));
        for _ in 0..trees {
            let x = bx + w.int(16) + 8;
            let z = bz + w.int(16) + 8;
            if swamp {
                let y = w.height(x, z);
                crate::layered::trees::swamp_tree(&mut w, x, y, z, true);
                continue;
            }
            if let Some(kind) = &mut one_kind {
                let y = w.height(x, z);
                kind.grow(&mut w, rules, IVec3::new(x, y, z));
                continue;
            }
            let tree = Tree::pick(biome, &mut w.random).allowed(rules);
            let y = w.height(x, z);
            w.tree(tree, IVec3::new(x, y, z));
        }
    }
    let flowers = match biome {
        _ if alpha => 2,
        Forest | Taiga => 2,
        SeasonalForest => 4,
        Plains => 3,
        _ => 0,
    };
    let flowers = if rules.flowers { flowers } else { 0 };
    for _ in 0..flowers {
        let p = w.at(base, 8, |w| w.int(128));
        w.flowers(p, block::DANDELION);
    }
    let grass = match biome {
        Forest | SeasonalForest => 2,
        Rainforest | Plains => 10,
        Taiga => 1,
        _ => 0,
    };
    let grass = if rules.tall_grass { grass } else { 0 };
    for _ in 0..grass {
        let fern = biome == Rainforest && w.int(3) != 0;
        let p = w.at(base, 8, |w| w.int(128));
        w.grass(p, block::TALL_GRASS, if fern { 2 } else { 1 }, 128);
    }
    if biome == Desert && rules.dead_bush {
        for _ in 0..2 {
            let p = w.at(base, 8, |w| w.int(128));
            w.grass(p, block::DEAD_BUSH, 0, 4);
        }
    }
    // Lily pads where BiomeDecorator of Release 1.0 has them, with its four tries.
    if biome == Swampland && rules.lily_pads {
        for _ in 0..4 {
            let x = bx + w.int(16) + 8;
            let z = bz + w.int(16) + 8;
            let mut y = w.int(128);
            while y > 0 && w.id(IVec3::new(x, y - 1, z)) == block::AIR {
                y -= 1;
            }
            crate::layered::features::waterlily(&mut w, x, y, z, true);
        }
    }
    for (chance, plant, grows) in [
        (2, block::POPPY, rules.flowers),
        (4, block::BROWN_MUSHROOM, rules.mushrooms),
        (8, block::RED_MUSHROOM, rules.mushrooms),
    ] {
        if grows && w.int(chance) == 0 {
            let p = w.at(base, 8, |w| w.int(128));
            if alpha && plant != block::POPPY {
                w.alpha_mushrooms(p, plant);
            } else {
                w.flowers(p, plant);
            }
        }
    }
    if rules.reeds {
        for _ in 0..10 {
            let p = w.at(base, 8, |w| w.int(128));
            w.reeds(p);
        }
    }
    if rules.pumpkins && w.int(32) == 0 {
        let p = w.at(base, 8, |w| w.int(128));
        w.pumpkins(p);
    }
    if biome == Desert && rules.cactus {
        for _ in 0..10 {
            let p = w.at(base, 8, |w| w.int(128));
            w.cacti(p);
        }
    }
    for _ in 0..rules.water_springs {
        let p = w.at(base, 8, |w| w.spring_y());
        w.spring(p, block::WATER_MOVING);
    }
    for _ in 0..rules.lava_springs {
        let p = w.at(base, 8, |w| {
            let a = w.int(112) as u32 + 8;
            let b = w.int(a) as u32 + 8;
            w.int(b)
        });
        w.spring(p, block::LAVA_MOVING);
    }
    if !rules.snow_and_ice {
        return;
    }
    for x in bx + 8..bx + 24 {
        for z in bz + 8..bz + 24 {
            let top = w.top_solid(x, z);
            let (t, _) = generator.climate.at(x, z);
            let temperature = t - f64::from(top - sea) / 64. * 0.3;
            let p = IVec3::new(x, top, z);
            if temperature < 0.5 && top > 0 && top < 128 && w.air(p) {
                let below = w.id(p - IVec3::Y);
                if solid(below) && below != block::ICE {
                    w.set_notify(p, block::SNOW);
                }
            }
        }
    }
}

/// A rule's number as the bound of a nextInt, which takes none below 1.
pub(crate) fn bound(value: i32) -> u32 {
    value.max(1) as u32
}

#[derive(Clone, Copy)]
pub(crate) enum Tree {
    /// WorldGenTrees.
    Oak,
    /// WorldGenForest.
    Birch,
    /// WorldGenBigTree with its leaf cluster height: 5 after populate's func_420_a(1, 1, 1),
    /// 4 by default (saplings).
    Big(i32),
    /// WorldGenTaiga1.
    Pine,
    /// WorldGenTaiga2.
    Spruce,
}
impl Tree {
    /// BiomeGenBase.getRandomWorldGenForTrees and its overrides.
    fn pick(biome: Biome, random: &mut JavaRandom) -> Self {
        match biome {
            Biome::Forest if random.int(5) == 0 => Tree::Birch,
            Biome::Forest | Biome::Rainforest if random.int(3) == 0 => Tree::Big(5),
            Biome::Forest | Biome::Rainforest => Tree::Oak,
            Biome::Taiga if random.int(3) == 0 => Tree::Pine,
            Biome::Taiga => Tree::Spruce,
            _ if random.int(10) == 0 => Tree::Big(5),
            _ => Tree::Oak,
        }
    }

    /// This tree, or the plain oak in its place where the world's rules have none of its
    /// kind. It is asked after the tree is picked, so the picking draws the same either way.
    pub(crate) fn allowed(self, rules: &WorldGen) -> Self {
        let grows = match self {
            Tree::Oak => true,
            Tree::Birch => rules.birch,
            Tree::Big(_) => rules.big_trees,
            Tree::Pine | Tree::Spruce => rules.spruce,
        };
        if grows { self } else { Tree::Oak }
    }
}

impl<L: Level> Blocks<'_, L> {
    /// WorldGenLakes.
    pub(crate) fn lake(&mut self, p: IVec3, liquid_id: u8) {
        self.lake_of(p, liquid_id, false);
    }
    /// WorldGenLakes. Alpha's tells the blocks round it of each one it sets, and lays no stone
    /// round its lava.
    pub(crate) fn lake_of(&mut self, p: IVec3, liquid_id: u8, alpha: bool) {
        let (x, mut y, z) = (p.x - 8, p.y, p.z - 8);
        while y > 0 && self.air(IVec3::new(x, y, z)) {
            y -= 1;
        }
        y -= 4;
        let mut shape = [false; 2048];
        let blobs = self.int(4) + 4;
        for _ in 0..blobs {
            let r = &mut self.random;
            let sx = r.double() * 6. + 3.;
            let sy = r.double() * 4. + 2.;
            let sz = r.double() * 6. + 3.;
            let cx = r.double() * (16. - sx - 2.) + 1. + sx / 2.;
            let cy = r.double() * (8. - sy - 4.) + 2. + sy / 2.;
            let cz = r.double() * (16. - sz - 2.) + 1. + sz / 2.;
            for i in 1..15 {
                for k in 1..15 {
                    for j in 1..7 {
                        let nx = (f64::from(i) - cx) / (sx / 2.);
                        let ny = (f64::from(j) - cy) / (sy / 2.);
                        let nz = (f64::from(k) - cz) / (sz / 2.);
                        if nx * nx + ny * ny + nz * nz < 1. {
                            shape[((i * 16 + k) * 8 + j) as usize] = true;
                        }
                    }
                }
            }
        }
        let filled = |i: i32, k: i32, j: i32| shape[((i * 16 + k) * 8 + j) as usize];
        let edge = |i: i32, k: i32, j: i32| {
            !filled(i, k, j)
                && (i < 15 && filled(i + 1, k, j)
                    || i > 0 && filled(i - 1, k, j)
                    || k < 15 && filled(i, k + 1, j)
                    || k > 0 && filled(i, k - 1, j)
                    || j < 7 && filled(i, k, j + 1)
                    || j > 0 && filled(i, k, j - 1))
        };
        let pos = |i, j, k| IVec3::new(x + i, y + j, z + k);
        for i in 0..16 {
            for k in 0..16 {
                for j in 0..8 {
                    if edge(i, k, j) {
                        let id = self.id(pos(i, j, k));
                        if j >= 4 && liquid(id) || j < 4 && !solid(id) && id != liquid_id {
                            return;
                        }
                    }
                }
            }
        }
        for i in 0..16 {
            for k in 0..16 {
                for j in 0..8 {
                    if filled(i, k, j) {
                        let id = if j >= 4 { block::AIR } else { liquid_id };
                        if alpha {
                            self.set_notify(pos(i, j, k), id);
                        } else {
                            self.set(pos(i, j, k), id);
                        }
                    }
                }
            }
        }
        for i in 0..16 {
            for k in 0..16 {
                for j in 4..8 {
                    if filled(i, k, j)
                        && self.id(pos(i, j - 1, k)) == block::DIRT
                        && self.saved_sky(pos(i, j, k)) > 0
                    {
                        if alpha {
                            self.set_notify(pos(i, j - 1, k), block::GRASS);
                        } else {
                            self.set(pos(i, j - 1, k), block::GRASS);
                        }
                    }
                }
            }
        }
        if lava(liquid_id) && !alpha {
            for i in 0..16 {
                for k in 0..16 {
                    for j in 0..8 {
                        if edge(i, k, j)
                            && (j < 4 || self.int(2) != 0)
                            && solid(self.id(pos(i, j, k)))
                        {
                            self.set(pos(i, j, k), block::STONE);
                        }
                    }
                }
            }
        }
    }

    /// WorldGenDungeons.
    pub(crate) fn dungeon(&mut self, p: IVec3) {
        self.dungeon_of(p, false);
    }
    /// WorldGenDungeons, or Alpha's, whose chests have no cocoa beans.
    pub(crate) fn dungeon_of(&mut self, p: IVec3, alpha: bool) {
        let (x, y, z) = (p.x, p.y, p.z);
        let hx = self.int(2) + 2;
        let hz = self.int(2) + 2;
        let mut openings = 0;
        for bx in x - hx - 1..=x + hx + 1 {
            for by in y - 1..=y + 4 {
                for bz in z - hz - 1..=z + hz + 1 {
                    let q = IVec3::new(bx, by, bz);
                    let solid_here = solid(self.id(q));
                    if (by == y - 1 || by == y + 4) && !solid_here {
                        return;
                    }
                    if (bx == x - hx - 1
                        || bx == x + hx + 1
                        || bz == z - hz - 1
                        || bz == z + hz + 1)
                        && by == y
                        && self.air(q)
                        && self.air(q + IVec3::Y)
                    {
                        openings += 1;
                    }
                }
            }
        }
        if !(1..=5).contains(&openings) {
            return;
        }
        for bx in x - hx - 1..=x + hx + 1 {
            for by in (y - 1..=y + 3).rev() {
                for bz in z - hz - 1..=z + hz + 1 {
                    let q = IVec3::new(bx, by, bz);
                    let wall = bx == x - hx - 1
                        || by == y - 1
                        || bz == z - hz - 1
                        || bx == x + hx + 1
                        || bz == z + hz + 1;
                    if !wall || by >= 0 && !solid(self.id(q - IVec3::Y)) {
                        self.set_notify(q, block::AIR);
                    } else if solid(self.id(q)) {
                        if by == y - 1 && self.int(4) != 0 {
                            self.set_notify(q, block::MOSSY_COBBLESTONE);
                        } else {
                            self.set_notify(q, block::COBBLESTONE);
                        }
                    }
                }
            }
        }
        'chests: for _ in 0..2 {
            for _ in 0..3 {
                let cx = x + self.int((hx * 2 + 1) as u32) - hx;
                let cz = z + self.int((hz * 2 + 1) as u32) - hz;
                let c = IVec3::new(cx, y, cz);
                if !self.air(c) {
                    continue;
                }
                let walls = SIDES.iter().filter(|&&s| solid(self.id(c + s))).count();
                if walls != 1 {
                    continue;
                }
                self.set_notify(c, block::CHEST);
                let mut slots: [Option<(i16, i8, i16)>; 27] = [None; 27];
                for _ in 0..8 {
                    if let Some(item) = self.loot(alpha) {
                        slots[self.int(27) as usize] = Some(item);
                    }
                }
                let items = slots
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, item)| {
                        item.map(|(id, count, damage)| {
                            Tag::Compound(vec![
                                ("Slot".into(), Tag::Byte(slot as i8)),
                                ("id".into(), Tag::Short(id)),
                                ("Count".into(), Tag::Byte(count)),
                                ("Damage".into(), Tag::Short(damage)),
                            ])
                        })
                    })
                    .collect();
                let mut tag = tile_entity("Chest", c);
                tag.set("Items", Tag::List(10, items));
                self.level.add_tile_entity(key(c), tag);
                continue 'chests;
            }
        }
        self.set_notify(p, block::SPAWNER);
        let mob = ["Skeleton", "Zombie", "Zombie", "Spider"][self.int(4) as usize];
        let mut tag = tile_entity("MobSpawner", p);
        tag.set("EntityId", Tag::String(mob.into()));
        tag.set("Delay", Tag::Short(20));
        self.level.add_tile_entity(key(p), tag);
    }
    /// WorldGenDungeons.pickCheckLootItem: (item, count, damage).
    fn loot(&mut self, alpha: bool) -> Option<(i16, i8, i16)> {
        Some(match self.int(11) {
            0 => (329, 1, 0),
            1 => (265, self.loot_count(), 0),
            2 => (297, 1, 0),
            3 => (296, self.loot_count(), 0),
            4 => (289, self.loot_count(), 0),
            5 => (287, self.loot_count(), 0),
            6 => (325, 1, 0),
            7 if self.int(100) == 0 => (322, 1, 0),
            8 if self.int(2) == 0 => (331, self.loot_count(), 0),
            9 if self.int(10) == 0 => (2256 + self.int(2) as i16, 1, 0),
            10 if !alpha => (351, 1, 3),
            _ => return None,
        })
    }

    /// WorldGenMinable's start and end points: a line of `size` blocks around (x + 8, z + 8).
    pub(super) fn line(&mut self, p: IVec3, size: i32) -> ([f64; 3], [f64; 3]) {
        let angle = self.random.float() * PI;
        let n = size as f32;
        let (s, c) = (sin(angle) * n / 8., cos(angle) * n / 8.);
        let (x, z) = ((p.x + 8) as f32, (p.z + 8) as f32);
        let y0 = f64::from(p.y + self.int(3) + 2);
        let y1 = f64::from(p.y + self.int(3) + 2);
        (
            [f64::from(x + s), y0, f64::from(z + c)],
            [f64::from(x - s), y1, f64::from(z - c)],
        )
    }
    /// One sphere along the line: its centre and horizontal and vertical radius.
    pub(super) fn blob(&mut self, a: [f64; 3], b: [f64; 3], i: i32, size: i32) -> ([f64; 3], f64, f64) {
        let t = |k: usize| a[k] + (b[k] - a[k]) * f64::from(i) / f64::from(size);
        let spread = self.random.double() * f64::from(size) / 16.;
        let bulge = f64::from(sin(i as f32 * PI / size as f32) + 1.);
        let radius = bulge * spread + 1.;
        ([t(0), t(1), t(2)], radius, radius)
    }
    /// A vein of populate's: WorldGenMinable, or for an ore the rules leave out its random
    /// draws alone (none of which follows from the world), so nothing after it moves.
    pub(crate) fn ore(&mut self, p: IVec3, ore: u8, size: i32, placed: bool) {
        if placed {
            return self.vein(p, ore, size);
        }
        let (a, b) = self.line(p, size);
        for i in 0..=size {
            self.blob(a, b, i, size);
        }
    }
    /// WorldGenMinable: replaces stone along a line of spheres.
    fn vein(&mut self, p: IVec3, ore: u8, size: i32) {
        // All vein materials have the same opacity and emission as stone.
        // No column height or light can change, and stone has no removal hook.
        let light = crate::lighting::properties(ore);
        debug_assert!(light.opacity == 255 && light.emission == 0);
        let (a, b) = self.line(p, size);
        // A sphere's cells, in the order WorldGenMinable visits them, and which are stone.
        let mut cells: Vec<(IVec3, bool)> = Vec::new();
        let mut chunks: Vec<ChunkKey> = Vec::new();
        for i in 0..=size {
            let (c, rh, rv) = self.blob(a, b, i, size);
            let lo = |k: usize, r: f64| floor(c[k] - r / 2.);
            let hi = |k: usize, r: f64| floor(c[k] + r / 2.);
            cells.clear();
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
                        if nx * nx + ny * ny + nz * nz < 1. {
                            cells.push((IVec3::new(x, y, z), false));
                        }
                    }
                }
            }
            // A sphere visits each cell once, and an ore placed in one changes no other
            // (the only hook is gravel's falling tick, queued), so when every chunk the
            // sphere reaches is loaded, and reading one therefore changes nothing, the reads
            // can all come before the writes: one chunk lookup for each chunk, not one a
            // cell. A cell above or below the world is air without asking the level.
            chunks.clear();
            for &(q, _) in &cells {
                if in_height(q) && !chunks.contains(&key(q)) {
                    chunks.push(key(q));
                }
            }
            if chunks.iter().all(|&chunk_key| self.level.loaded(chunk_key)) {
                for &chunk_key in &chunks {
                    let chunk = self.level.chunk(chunk_key);
                    for (q, stone) in cells.iter_mut() {
                        if key(*q) == chunk_key && in_height(*q) {
                            *stone = chunk.block_id(*q) == block::STONE;
                        }
                    }
                }
            } else {
                // A level that makes chunks as they are read (the spawn area's, the far
                // land's) makes them between writes, which decides whether gravel there
                // finds its surroundings loaded: one cell at a time, as WorldGenMinable.
                for &(q, _) in &cells {
                    if self.id(q) == block::STONE {
                        self.level.chunk_mut_at(q).set_block(q, ore, 0);
                        self.added(q, ore); // Gravel still schedules its falling tick.
                    }
                }
                continue;
            }
            for &(q, stone) in &cells {
                if stone {
                    self.level.chunk_mut_at(q).set_block(q, ore, 0);
                    self.added(q, ore); // Gravel still schedules its falling tick.
                }
            }
        }
    }
    /// WorldGenClay: only where the start is water, and only replacing sand. Clay the rules
    /// leave out (`placed` false) looks for the water and draws all the same.
    fn clay(&mut self, p: IVec3, size: i32, placed: bool) {
        if !water(self.id(p)) {
            return;
        }
        let (a, b) = self.line(p, size);
        for i in 0..=size {
            let (c, rh, rv) = self.blob(a, b, i, size);
            if !placed {
                continue;
            }
            let lo = |k: usize, r: f64| floor(c[k] - r / 2.);
            let hi = |k: usize, r: f64| floor(c[k] + r / 2.);
            for x in lo(0, rh)..=hi(0, rh) {
                for y in lo(1, rv)..=hi(1, rv) {
                    for z in lo(2, rh)..=hi(2, rh) {
                        let nx = (f64::from(x) + 0.5 - c[0]) / (rh / 2.);
                        let ny = (f64::from(y) + 0.5 - c[1]) / (rv / 2.);
                        let nz = (f64::from(z) + 0.5 - c[2]) / (rh / 2.);
                        let q = IVec3::new(x, y, z);
                        if nx * nx + ny * ny + nz * nz < 1. && self.id(q) == block::SAND {
                            self.set(q, block::CLAY);
                        }
                    }
                }
            }
        }
    }

    /// The trunk-and-crown clearance check shared by the small trees: every block in reach of
    /// each layer must be air or leaves.
    fn clear(&mut self, p: IVec3, height: i32, reach: impl Fn(i32) -> i32) -> bool {
        if p.y < 1 || p.y + height + 1 > 128 {
            return false;
        }
        for y in p.y..=p.y + 1 + height {
            let r = reach(y);
            for x in p.x - r..=p.x + r {
                for z in p.z - r..=p.z + r {
                    let q = IVec3::new(x, y, z);
                    let id = self.id(q);
                    if !in_height(q) || id != block::AIR && id != block::LEAVES {
                        return false;
                    }
                }
            }
        }
        true
    }
    /// The soil check shared by the small trees; turns the soil to dirt when it passes.
    fn soil(&mut self, p: IVec3, height: i32) -> bool {
        let below = self.id(p - IVec3::Y);
        if matches!(below, block::GRASS | block::DIRT) && p.y < 128 - height - 1 {
            self.set(p - IVec3::Y, block::DIRT);
            true
        } else {
            false
        }
    }
    fn leaf(&mut self, q: IVec3, meta: u8) {
        if !opaque(self.id(q)) {
            self.set_with_meta(q, block::LEAVES, meta);
        }
    }
    fn trunk(&mut self, p: IVec3, height: i32, meta: u8) {
        for dy in 0..height {
            let q = p + IVec3::Y * dy;
            if matches!(self.id(q), block::AIR | block::LEAVES) {
                self.set_with_meta(q, block::LOG, meta);
            }
        }
    }
    /// The tree's WorldGenerator.generate: whether it grew.
    pub(crate) fn tree(&mut self, tree: Tree, p: IVec3) -> bool {
        match tree {
            Tree::Oak => self.round_tree(p, 4, 0),
            Tree::Birch => self.round_tree(p, 5, 2),
            Tree::Big(leaf_distance) => BigTree::grow(self, p, leaf_distance),
            Tree::Pine => self.pine(p),
            Tree::Spruce => self.spruce(p),
        }
    }
    /// WorldGenTrees (meta 0) and WorldGenForest (birch, meta 2): height `min` to `min + 2`.
    fn round_tree(&mut self, p: IVec3, min: i32, meta: u8) -> bool {
        let height = self.int(3) + min;
        let top = p.y + 1 + height;
        let reach = |y: i32| {
            if y >= top - 2 {
                2
            } else if y == p.y {
                0
            } else {
                1
            }
        };
        if !self.clear(p, height, reach) || !self.soil(p, height) {
            return false;
        }
        for y in p.y - 3 + height..=p.y + height {
            let dy = y - (p.y + height);
            let r = 1 - dy / 2;
            for x in p.x - r..=p.x + r {
                for z in p.z - r..=p.z + r {
                    let corner = (x - p.x).abs() == r && (z - p.z).abs() == r;
                    if !corner || self.int(2) != 0 && dy != 0 {
                        self.leaf(IVec3::new(x, y, z), meta);
                    }
                }
            }
        }
        self.trunk(p, height, meta);
        true
    }
    /// WorldGenTaiga1: a tall pine with a short cone at the top.
    fn pine(&mut self, p: IVec3) -> bool {
        let height = self.int(5) + 7;
        let bare = height - self.int(2) - 3;
        let leafy = height - bare;
        let widest = 1 + self.int((leafy + 1) as u32);
        if !self.clear(p, height, |y| if y - p.y < bare { 0 } else { widest })
            || !self.soil(p, height)
        {
            return false;
        }
        let mut r = 0;
        for y in (p.y + bare..=p.y + height).rev() {
            self.layer(p, y, r);
            if r >= 1 && y == p.y + bare + 1 {
                r -= 1;
            } else if r < widest {
                r += 1;
            }
        }
        self.trunk(p, height - 1, 1);
        true
    }
    /// WorldGenTaiga2: a spruce with alternating wider and narrower layers.
    fn spruce(&mut self, p: IVec3) -> bool {
        let height = self.int(4) + 6;
        let bare = 1 + self.int(2);
        let leafy = height - bare;
        let widest = 2 + self.int(2);
        if !self.clear(p, height, |y| if y - p.y < bare { 0 } else { widest })
            || !self.soil(p, height)
        {
            return false;
        }
        let mut r = self.int(2);
        let mut limit = 1;
        let mut next = 0;
        for i in 0..=leafy {
            self.layer(p, p.y + height - i, r);
            if r >= limit {
                r = next;
                next = 1;
                limit = (limit + 1).min(widest);
            } else {
                r += 1;
            }
        }
        let shorter = self.int(3);
        self.trunk(p, height - shorter, 1);
        true
    }
    /// A square layer of spruce leaves without its corners.
    fn layer(&mut self, p: IVec3, y: i32, r: i32) {
        for x in p.x - r..=p.x + r {
            for z in p.z - r..=p.z + r {
                if (x - p.x).abs() != r || (z - p.z).abs() != r || r <= 0 {
                    self.leaf(IVec3::new(x, y, z), 1);
                }
            }
        }
    }

    /// WorldGenFlowers (also mushrooms): 64 tries around the point.
    pub(crate) fn flowers(&mut self, p: IVec3, id: u8) {
        for _ in 0..64 {
            let q = self.scatter(p, 8, 4);
            if self.air(q) && self.can_stay(q, id) {
                self.set(q, id);
            }
        }
    }
    /// WorldGenTallGrass and WorldGenDeadBush: drop to the ground, then `tries` tries around it.
    pub(crate) fn grass(&mut self, mut p: IVec3, id: u8, meta: u8, tries: u32) {
        while matches!(self.id(p), block::AIR | block::LEAVES) && p.y > 0 {
            p.y -= 1;
        }
        for _ in 0..tries {
            let q = self.scatter(p, 8, 4);
            if self.air(q) && self.can_stay(q, id) {
                self.set_with_meta(q, id, meta);
            }
        }
    }
    /// WorldGenReed: canes two to four high beside water.
    pub(crate) fn reeds(&mut self, p: IVec3) {
        self.reeds_on(p, false);
    }
    /// `reeds`, on `sand` too as from Beta 1.8 on.
    pub(crate) fn reeds_on(&mut self, p: IVec3, sand: bool) {
        for _ in 0..20 {
            let x = self.spread(p.x, 4);
            let z = self.spread(p.z, 4);
            let q = IVec3::new(x, p.y, z);
            let wet = SIDES.iter().any(|&s| water(self.id(q - IVec3::Y + s)));
            if self.air(q) && wet {
                let n = self.int(3) as u32 + 1;
                let height = 2 + self.int(n);
                for dy in 0..height {
                    let r = q + IVec3::Y * dy;
                    // The sand under the first cane has the water that was looked for beside it.
                    let stays = if self.id(r - IVec3::Y) == block::SAND {
                        sand && dy == 0
                    } else {
                        self.can_stay(r, block::SUGAR_CANES)
                    };
                    if stays {
                        self.set(r, block::SUGAR_CANES);
                    }
                }
            }
        }
    }
    /// WorldGenPumpkin: on grass, facing a random way.
    pub(crate) fn pumpkins(&mut self, p: IVec3) {
        for _ in 0..64 {
            let q = self.scatter(p, 8, 4);
            if self.air(q) && self.id(q - IVec3::Y) == block::GRASS {
                let facing = self.int(4) as u8;
                self.set_with_meta(q, block::PUMPKIN, facing);
            }
        }
    }
    /// WorldGenCactus: one to three high on sand.
    pub(crate) fn cacti(&mut self, p: IVec3) {
        for _ in 0..10 {
            let q = self.scatter(p, 8, 4);
            if self.air(q) {
                let n = self.int(3) as u32 + 1;
                let height = 1 + self.int(n);
                for dy in 0..height {
                    let r = q + IVec3::Y * dy;
                    if self.can_stay(r, block::CACTUS) {
                        self.set(r, block::CACTUS);
                    }
                }
            }
        }
    }
    /// WorldGenLiquids: a source in a stone wall with one open side, which flows at once.
    pub(crate) fn spring(&mut self, p: IVec3, id: u8) {
        if self.id(p + IVec3::Y) != block::STONE
            || self.id(p - IVec3::Y) != block::STONE
            || !matches!(self.id(p), block::AIR | block::STONE)
        {
            return;
        }
        let stone = SIDES
            .iter()
            .filter(|&&s| self.id(p + s) == block::STONE)
            .count();
        let open = SIDES.iter().filter(|&&s| self.air(p + s)).count();
        if stone == 3 && open == 1 {
            self.set_notify(p, id);
            self.immediate = true;
            self.tick(p, id, false);
            self.immediate = false;
        }
    }
    /// World.findTopSolidBlock: one above the highest solid or liquid block, or -1.
    pub(crate) fn top_solid(&mut self, x: i32, z: i32) -> i32 {
        // The column's ids from one chunk lookup, not one a block.
        let column = self.level.chunk(key(IVec3::new(x, 0, z))).column(x, z);
        (1..128)
            .rev()
            .find(|&y| {
                let id = column[y];
                solid(id) || liquid(id)
            })
            .map_or(-1, |y| y as i32 + 1)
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

/// WorldGenBigTree with populate's scale of 1: a branching oak up to 16 blocks tall.
pub(super) struct BigTree {
    random: JavaRandom,
    base: IVec3,
    limit: i32,
    height: i32,
    /// WorldGenBigTree.field_747_n: how many layers a leaf cluster has.
    leaf_distance: i32,
    /// Leaf clusters and the trunk height their branch starts from.
    nodes: Vec<(IVec3, i32)>,
    /// Alpha's, which rounds towards zero where Beta's rounds down.
    alpha: bool,
}
/// WorldGenBigTree.otherCoordPairs: the two axes other than the given one.
const OTHER: [usize; 6] = [2, 0, 0, 1, 2, 1];

impl BigTree {
    fn grow<L: Level>(w: &mut Blocks<L>, p: IVec3, leaf_distance: i32) -> bool {
        Self::grow_kept(w, p, leaf_distance, None)
    }
    /// `kept`: WorldGenBigTree.heightLimit of Alpha's one object for a chunk's trees, which the
    /// first of them draws and one cut short lowers for the rest; 0 before.
    pub(super) fn grow_kept<L: Level>(
        w: &mut Blocks<L>,
        p: IVec3,
        leaf_distance: i32,
        kept: Option<&mut i32>,
    ) -> bool {
        let mut random = JavaRandom::new(w.random.long());
        let limit = match &kept {
            Some(limit) if **limit != 0 => **limit,
            _ => 5 + random.int(12) as i32,
        };
        let mut tree = BigTree {
            random,
            base: p,
            limit,
            height: 0,
            leaf_distance,
            nodes: Vec::new(),
            alpha: kept.is_some(),
        };
        let valid = tree.valid(w);
        if let Some(kept) = kept {
            *kept = tree.limit;
        }
        if !valid {
            return false;
        }
        tree.node_list(w);
        for i in 0..tree.nodes.len() {
            let node = tree.nodes[i].0;
            for y in 0..tree.leaf_distance {
                let size = if y == 0 || y == tree.leaf_distance - 1 {
                    2.
                } else {
                    3.
                };
                tree.cluster_layer(w, node + IVec3::Y * y, size);
            }
        }
        let top = tree.base + IVec3::Y * tree.height;
        Self::line(w, tree.base, top);
        for i in 0..tree.nodes.len() {
            let (node, from) = tree.nodes[i];
            if f64::from(from - tree.base.y) >= f64::from(tree.limit) * 0.2 {
                Self::line(w, IVec3::new(tree.base.x, from, tree.base.z), node);
            }
        }
        true
    }
    /// WorldGenBigTree.validTreeLocation: dirt or grass below, and room for at least 6 blocks.
    fn valid<L: Level>(&mut self, w: &mut Blocks<L>) -> bool {
        if !matches!(w.id(self.base - IVec3::Y), block::GRASS | block::DIRT) {
            return false;
        }
        match self.check(w, self.base, self.base + IVec3::Y * (self.limit - 1)) {
            None => true,
            Some(n) if n < 6 => false,
            Some(n) => {
                self.limit = n;
                true
            }
        }
    }
    /// WorldGenBigTree.layerSize.
    fn layer_size(&self, y: i32) -> f32 {
        if f64::from(y) < f64::from(self.limit as f32) * 0.3 {
            return -1.618;
        }
        let half = self.limit as f32 / 2.;
        let offset = half - y as f32;
        let size = if offset == 0. {
            half
        } else if offset.abs() >= half {
            0.
        } else {
            let (a, b) = (f64::from(half.abs()), f64::from(offset.abs()));
            (a * a - b * b).sqrt() as f32
        };
        size * 0.5
    }
    /// WorldGenBigTree.generateLeafNodeList.
    fn node_list<L: Level>(&mut self, w: &mut Blocks<L>) {
        self.height = ((f64::from(self.limit) * 0.618) as i32).min(self.limit - 1);
        let spread = f64::from(self.limit) / 13.;
        let per_layer = ((1.382 + spread * spread) as i32).max(1);
        let mut y = self.base.y + self.limit - self.leaf_distance;
        let trunk_top = self.base.y + self.height;
        let mut layer = y - self.base.y;
        self.nodes
            .push((IVec3::new(self.base.x, y, self.base.z), trunk_top));
        y -= 1;
        while layer >= 0 {
            let size = self.layer_size(layer);
            if size >= 0. {
                for _ in 0..per_layer {
                    let distance = f64::from(size) * (f64::from(self.random.float()) + 0.328);
                    // Java's own 3.14159, not PI.
                    #[allow(clippy::approx_constant)]
                    let angle = f64::from(self.random.float()) * 2. * 3.14159;
                    let floor = |v: f64| if self.alpha { v as i32 } else { floor(v) };
                    let nx = floor(distance * angle.sin() + f64::from(self.base.x) + 0.5);
                    let nz = floor(distance * angle.cos() + f64::from(self.base.z) + 0.5);
                    let node = IVec3::new(nx, y, nz);
                    if self.check(w, node, node + IVec3::Y * self.leaf_distance).is_some() {
                        continue;
                    }
                    let dx = f64::from((self.base.x - nx).abs());
                    let dz = f64::from((self.base.z - nz).abs());
                    let drop = (dx * dx + dz * dz).sqrt() * 0.381;
                    let from = if f64::from(y) - drop > f64::from(trunk_top) {
                        trunk_top
                    } else {
                        (f64::from(y) - drop) as i32
                    };
                    if self.check(w, IVec3::new(self.base.x, from, self.base.z), node).is_none() {
                        self.nodes.push((node, from));
                    }
                }
            }
            y -= 1;
            layer -= 1;
        }
    }
    /// WorldGenBigTree.genTreeLayer along Y: a disc of leaves over air and leaves.
    fn cluster_layer<L: Level>(&self, w: &mut Blocks<L>, centre: IVec3, radius: f32) {
        let reach = (f64::from(radius) + 0.618) as i32;
        for a in -reach..=reach {
            for b in -reach..=reach {
                let (da, db) = (f64::from(a.abs()) + 0.5, f64::from(b.abs()) + 0.5);
                if (da * da + db * db).sqrt() > f64::from(radius) {
                    continue;
                }
                let q = centre + IVec3::new(a, 0, b);
                if matches!(w.id(q), block::AIR | block::LEAVES) {
                    w.set(q, block::LEAVES);
                }
            }
        }
    }
    /// The axis with the largest change, the other two, and their slopes along it.
    fn axes(from: IVec3, to: IVec3) -> Option<(usize, usize, usize, i32, f64, f64)> {
        let delta = (to - from).to_array();
        let mut major = 0;
        for i in 1..3 {
            if delta[i].abs() > delta[major].abs() {
                major = i;
            }
        }
        if delta[major] == 0 {
            return None;
        }
        let (a, b) = (OTHER[major], OTHER[major + 3]);
        let d = f64::from(delta[major]);
        Some((
            major,
            a,
            b,
            delta[major],
            f64::from(delta[a]) / d,
            f64::from(delta[b]) / d,
        ))
    }
    /// WorldGenBigTree.placeBlockLine: logs from one point to another.
    fn line<L: Level>(w: &mut Blocks<L>, from: IVec3, to: IVec3) {
        let Some((major, a, b, length, slope_a, slope_b)) = Self::axes(from, to) else {
            return;
        };
        let f = from.to_array();
        let step = length.signum();
        let mut offset = 0;
        while offset != length + step {
            let mut pos = [0; 3];
            pos[major] = floor(f64::from(f[major] + offset) + 0.5);
            pos[a] = floor(f64::from(f[a]) + f64::from(offset) * slope_a + 0.5);
            pos[b] = floor(f64::from(f[b]) + f64::from(offset) * slope_b + 0.5);
            w.set(IVec3::from_array(pos), block::LOG);
            offset += step;
        }
    }
    /// WorldGenBigTree.checkBlockLine: how far the line runs through air and leaves, or None
    /// when it is clear to the end.
    fn check<L: Level>(&self, w: &mut Blocks<L>, from: IVec3, to: IVec3) -> Option<i32> {
        let floor = |v: f64| if self.alpha { v as i32 } else { floor(v) };
        let (major, a, b, length, slope_a, slope_b) = Self::axes(from, to)?;
        let f = from.to_array();
        let step = length.signum();
        let mut offset = 0;
        while offset != length + step {
            let mut pos = [0; 3];
            pos[major] = f[major] + offset;
            pos[a] = floor(f64::from(f[a]) + f64::from(offset) * slope_a);
            pos[b] = floor(f64::from(f[b]) + f64::from(offset) * slope_b);
            if !matches!(w.id(IVec3::from_array(pos)), block::AIR | block::LEAVES) {
                return Some(offset.abs());
            }
            offset += step;
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests;
