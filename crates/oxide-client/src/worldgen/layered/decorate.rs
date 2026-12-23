//! ChunkProviderGenerate.populate and BiomeDecorator.decorate of Beta 1.9 pre6 (Release 1.0),
//! for the layered terrain: the structures, lakes, dungeons, the biome's decoration, the
//! animals made with the chunk, then snow and ice. The order of the draws is that of the port
//! that was checked against the Java classes.
//!
//! The world's rules have their say as they do in `decoration::populate_climate`. A feature
//! the rules leave out is skipped whole, with its random draws, so what comes after it in the
//! chunk moves; but an ore or the clay left out still draws, and only places nothing, so that
//! the rest stays where it was. Lily pads, huge mushrooms and the vines of swamp
//! trees that the rules leave out draw as Java does too, and are not placed.
//!
//! Beta 1.8.1's decorator (the `adventure` terrain) has no lily pads to draw for, and both its
//! flowers are dandelions.
use super::{
    features::{self, HEIGHT, id, int, top_solid_block},
    table::{self, Biome, Spawn},
    trees,
};
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, ChunkKey, Level, liquid, normal},
    decoration::bound,
    generation::Generator,
    rules::{Mobs, TerrainKind, WorldGen},
    world_mobs::Species,
    worldgen::{big_mushroom, structures::Edition},
};
use glam::{DVec3, IVec3};

/// ChunkProviderGenerate.populate for chunk `(cx, cz)` of layered terrain. Its +X, +Z and +XZ
/// neighbours must be loaded. BlockSand.fallInstantly is true for the whole call.
pub(crate) fn populate(level: &mut impl Level, generator: &Generator, (cx, cz): ChunkKey) {
    let Some(land) = generator.land.as_deref() else {
        return;
    };
    let rules = &*generator.rules;
    let sea = rules.sea_level;
    let seed = generator.seed;
    let (bx, bz) = (cx * 16, cz * 16);
    // One biome for the whole decoration; lakes, lily pads and snow ask each column's.
    let biome = table::biome(land.biome_at(bx + 16, bz + 16));
    let mut random = JavaRandom::new(seed);
    let salt_x = random.long() / 2 * 2 + 1;
    let salt_z = random.long() / 2 * 2 + 1;
    let mixed = i64::from(cx)
        .wrapping_mul(salt_x)
        .wrapping_add(i64::from(cz).wrapping_mul(salt_z));
    let mut random = JavaRandom::new(mixed ^ seed);
    // MapGenStronghold, MapGenMineshaft and MapGenVillage's generateStructuresInChunk.
    let village = crate::worldgen::structures::populate(&mut *level, generator, (cx, cz), &mut random);
    // Whether animals come with the chunk is the world's to say, not the terrain's.
    let animals = spawn_list(&level.rules().mobs, biome);
    let mut w = Blocks::new(
        level,
        random,
        // World.rand, which Java does not seed: the springs' nested ticks draw from it.
        JavaRandom::new(mixed ^ seed ^ 0x5DEE_CE66),
    );
    w.fall_instantly = true;
    let base = (bx, bz);
    if !village && rules.water_lakes && w.int(bound(rules.water_lake_rarity)) == 0 {
        let p = w.at(base, 8, |w| w.int(128));
        features::lake(&mut w, land, p.x, p.y, p.z, block::WATER_STILL, rules.snow_and_ice, rules.mycelium());
    }
    if !village && rules.lava_lakes && w.int(bound(rules.lava_lake_rarity)) == 0 {
        let p = w.at(base, 8, |w| w.spring_y());
        // World.field_35470_e, the sea level: 63 in this version.
        if p.y < sea || w.int(10) == 0 {
            features::lake(&mut w, land, p.x, p.y, p.z, block::LAVA_STILL, rules.snow_and_ice, rules.mycelium());
        }
    }
    if rules.dungeons {
        for _ in 0..rules.dungeon_attempts {
            let p = w.at(base, 8, |w| w.int(128));
            w.dungeon(p);
        }
    }
    decorate(&mut w, rules, bx, bz, biome);
    if let Some(list) = animals {
        spawn_animals(&mut w, &list, bx + 8, bz + 8, 16, 16);
    }
    if rules.snow_and_ice {
        features::snow_and_ice(&mut w, land, cx, cz);
    }
}

/// `chunk + nextInt(16) + 8`.
fn spot<L: Level>(w: &mut Blocks<L>, chunk: i32) -> i32 {
    chunk + int(w, 16) + 8
}

/// BiomeDecorator.generateOres, with the rules' numbers for Java's own. Note there is no `+ 8`
/// on x and z here: WorldGenMinable adds it.
///
/// This version's WorldGenMinable draws both ends of a vein at `y + nextInt(3) - 2`, where
/// Beta 1.7.3's has `+ 2`, and is the same in everything else: `decoration`'s vein, begun four
/// blocks lower, is this version's to the bit.
fn generate_ores<L: Level>(w: &mut Blocks<L>, rules: &WorldGen, base: (i32, i32)) {
    const LOWER: IVec3 = IVec3::new(0, -4, 0);
    // genStandardOre1: `count` veins at `nextInt(max - min) + min`, and every min is 0.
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
            w.ore(p + LOWER, ore, rule.size.max(1), rule.enabled);
        }
    }
    // genStandardOre2: `nextInt(spread) + nextInt(spread) + (centre - spread)`, with the
    // centre and the spread both the rule's height (16).
    let lapis = rules.lapis;
    for _ in 0..lapis.attempts {
        let p = w.at(base, 0, |w| {
            let a = w.int(bound(lapis.max_height));
            a + w.int(bound(lapis.max_height))
        });
        w.ore(p + LOWER, block::LAPIS_ORE, lapis.size.max(1), lapis.enabled);
    }
}

/// BiomeDecorator.decorate (decorate_do): `chunk_x` and `chunk_z` are block coordinates of the
/// chunk's corner (chunk * 16), as populate passes them. `biome` is the one populate looked up.
fn decorate<L: Level>(w: &mut Blocks<L>, rules: &WorldGen, chunk_x: i32, chunk_z: i32, biome: &Biome) {
    let d = &biome.decorator;
    let base = (chunk_x, chunk_z);
    let adventure = rules.generator == TerrainKind::Adventure;
    // BlockReed.canPlaceBlockAt takes sand from Beta 1.8 on. The land made before there were
    // these editions is without it, and keeps so.
    let sandy_reeds = Edition::of(rules) != Edition::Pre6;
    generate_ores(w, rules, base);
    // WorldGenSand's discs under shallow water are this version's own, and no rule leaves them
    // out: `terrain.beaches` is the noise shores of Alpha and Beta, which Beta 1.8's presets
    // have off.
    for _ in 0..d.sand2 {
        let x = spot(w, chunk_x);
        let z = spot(w, chunk_z);
        let y = top_solid_block(w, x, z);
        features::sand(w, x, y, z, 7, block::SAND, true);
    }
    // BiomeDecorator.clayPerChunk is 1 in every biome and the disc is WorldGenClay(4): the
    // rules' attempts and size for this terrain. A disc is kept inside the four chunks
    // populate has (a size of 9 at most: a radius of 8).
    let clay = rules.clay;
    let clay_discs = if d.clay > 0 { clay.attempts } else { 0 };
    for _ in 0..clay_discs {
        let x = spot(w, chunk_x);
        let z = spot(w, chunk_z);
        let y = top_solid_block(w, x, z);
        features::clay(w, x, y, z, clay.size.clamp(3, 9), clay.enabled);
    }
    for _ in 0..d.sand {
        let x = spot(w, chunk_x);
        let z = spot(w, chunk_z);
        let y = top_solid_block(w, x, z);
        features::sand(w, x, y, z, 7, block::SAND, true);
    }
    if rules.trees {
        let mut tree_count = d.trees;
        if int(w, 10) == 0 {
            tree_count += 1;
        }
        tree_count += rules.tree_density;
        for _ in 0..tree_count {
            let x = spot(w, chunk_x);
            let z = spot(w, chunk_z);
            let kind = table::pick_tree(biome, &mut w.random);
            let y = w.height(x, z);
            trees::decorator_tree(w, rules, x, y, z, kind);
        }
    }
    for _ in 0..d.big_mushrooms {
        let x = spot(w, chunk_x);
        let z = spot(w, chunk_z);
        let y = w.height(x, z);
        if rules.big_mushrooms {
            big_mushroom::grow(&mut *w.level, &mut w.random, IVec3::new(x, y, z), None);
        } else {
            // Its kind and its height: all it draws.
            int(w, 2);
            int(w, 3);
        }
    }
    if rules.flowers {
        for _ in 0..d.flowers {
            let p = w.at(base, 8, |w| w.int(128));
            w.flowers(p, block::DANDELION);
            if int(w, 4) == 0 {
                let p = w.at(base, 8, |w| w.int(128));
                w.flowers(p, if adventure { block::DANDELION } else { block::POPPY });
            }
        }
    }
    if rules.tall_grass {
        for _ in 0..d.grass {
            let p = w.at(base, 8, |w| w.int(128));
            // Always metadata 1: generation makes no ferns in this version.
            w.grass(p, block::TALL_GRASS, 1, 128);
        }
    }
    if rules.dead_bush {
        for _ in 0..d.dead_bush {
            let p = w.at(base, 8, |w| w.int(128));
            w.grass(p, block::DEAD_BUSH, 0, 4);
        }
    }
    let lily_pads = if adventure && !rules.lily_pads { 0 } else { d.waterlily };
    for _ in 0..lily_pads {
        let x = spot(w, chunk_x);
        let z = spot(w, chunk_z);
        let mut y = int(w, HEIGHT);
        while y > 0 && id(w, x, y - 1, z) == 0 {
            y -= 1;
        }
        features::waterlily(w, x, y, z, rules.lily_pads);
    }
    if rules.mushrooms {
        for _ in 0..d.mushrooms {
            if int(w, 4) == 0 {
                let x = spot(w, chunk_x);
                let z = spot(w, chunk_z);
                let y = w.height(x, z);
                w.flowers(IVec3::new(x, y, z), block::BROWN_MUSHROOM);
            }
            if int(w, 8) == 0 {
                // x, z, then y: not the usual order.
                let x = spot(w, chunk_x);
                let z = spot(w, chunk_z);
                let y = int(w, HEIGHT);
                w.flowers(IVec3::new(x, y, z), block::RED_MUSHROOM);
            }
        }
        if int(w, 4) == 0 {
            let p = w.at(base, 8, |w| w.int(128));
            w.flowers(p, block::BROWN_MUSHROOM);
        }
        if int(w, 8) == 0 {
            let p = w.at(base, 8, |w| w.int(128));
            w.flowers(p, block::RED_MUSHROOM);
        }
    }
    if rules.reeds {
        for _ in 0..d.reeds {
            // x, z, then y.
            let x = spot(w, chunk_x);
            let z = spot(w, chunk_z);
            let y = int(w, HEIGHT);
            w.reeds_on(IVec3::new(x, y, z), sandy_reeds);
        }
        for _ in 0..10 {
            let p = w.at(base, 8, |w| w.int(128));
            w.reeds_on(p, sandy_reeds);
        }
    }
    if rules.pumpkins && int(w, 32) == 0 {
        let p = w.at(base, 8, |w| w.int(128));
        w.pumpkins(p);
    }
    if rules.cactus {
        for _ in 0..d.cacti {
            let p = w.at(base, 8, |w| w.int(128));
            w.cacti(p);
        }
    }
    if d.liquids {
        // The 50 and the 20 of BiomeDecorator are the rules' springs.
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
    }
}

/// One SpawnListEntry of the chunk's animals: the mob, its weight, and the fewest and the most
/// of a group.
type Listed = (Species, i32, i32, i32);

/// BiomeGenBase.getSpawnableList(EnumCreatureType.creature) of the biome, for the animals
/// made with a chunk: None where the rules have none made (`mobs.spawn_with_chunks`). A mob
/// the rules switch off is left out.
///
/// These groups are the ones Beta 1.8 reads a SpawnListEntry's least and most for, so the
/// rules' `group_min` and `group_max` are theirs (4 and 4 in every list of Java's that is
/// used here). A weight of the rules' that is the mob's own in BiomeGenBase leaves each
/// biome its weight (the wolf's is 5 in the forest and 8 in the taiga); any other is used
/// in every biome.
fn spawn_list(mobs: &Mobs, biome: &Biome) -> Option<Vec<Listed>> {
    if !mobs.spawn_with_chunks {
        return None;
    }
    let listed = |spawn: &Spawn| {
        let (species, rule, own) = match spawn.entity {
            "EntitySheep" => (Species::Sheep, &mobs.sheep, 12),
            "EntityPig" => (Species::Pig, &mobs.pig, 10),
            "EntityChicken" => (Species::Chicken, &mobs.chicken, 10),
            "EntityCow" => (Species::Cow, &mobs.cow, 8),
            "EntityWolf" => (Species::Wolf, &mobs.wolf, 5),
            "EntityMooshroom" => (Species::Mooshroom, &mobs.mooshroom, 8),
            _ => return None,
        };
        let weight = if rule.weight == own {
            spawn.weight
        } else {
            rule.weight
        };
        // The rules' biomes are Beta 1.7.3's, one of which each of this terrain's counts as.
        (rule.enabled && rule.biomes.allow(super::beta(biome.id)))
            .then_some((species, weight, rule.group_min, rule.group_max))
    };
    Some(biome.creatures.iter().filter_map(listed).collect())
}

/// SpawnerAnimals.canCreatureTypeSpawnAtLocation for a creature: a normal cube below, and
/// neither one nor liquid here, nor a normal cube above.
fn can_spawn_at<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> bool {
    normal(id(w, x, y - 1, z))
        && !normal(id(w, x, y, z))
        && !liquid(id(w, x, y, z))
        && !normal(id(w, x, y + 1, z))
}

/// SpawnerAnimals.func_35957_a: the animals made with a chunk, in the 16 by 16 blocks that
/// populate decorates. One time in ten, and again while that draw allows: a kind by the
/// biome's weights, a group of its size, and for each of the group up to four places, the
/// first of which it can stand at.
///
/// Java draws the kind and a sheep's fleece from World.rand, which is seeded by nothing. Here
/// they come from populate's random, and so does the seed of the animal's own random: the
/// animals of a chunk follow from the world's seed and its rules. They are the last to draw
/// from it, so no block is moved by them.
fn spawn_animals<L: Level>(w: &mut Blocks<L>, list: &[Listed], x0: i32, z0: i32, width: i32, depth: i32) {
    let total = list.iter().map(|listed| listed.1).sum::<i32>();
    if list.is_empty() || total <= 0 {
        return;
    }
    // BiomeGenBase.getSpawningChance: 0.1F for every biome.
    while w.random.float() < 0.1 {
        // WeightedRandom.func_35733_a.
        let mut pick = int(w, total);
        let mut entry = list[0];
        for &listed in list {
            pick -= listed.1;
            if pick < 0 {
                entry = listed;
                break;
            }
        }
        let (species, _, least, most) = entry;
        let count = least + int(w, 1 + most - least);
        let mut x = x0 + int(w, width);
        let mut z = z0 + int(w, depth);
        let start_x = x;
        let start_z = z;
        for _ in 0..count {
            let mut spawned = false;
            let mut tries = 0;
            while !spawned && tries < 4 {
                let y = top_solid_block(w, x, z);
                if can_spawn_at(w, x, y, z) {
                    let fx = x as f32 + 0.5;
                    let fy = y as f32;
                    let fz = z as f32 + 0.5;
                    let seed = w.random.long() as u64;
                    let yaw = w.random.float() * 360.;
                    // creatureSpecificInit: EntitySheep.getRandomFleeceColor.
                    let fleece = if species == Species::Sheep {
                        crate::world_mobs::fleece(&mut w.random)
                    } else {
                        0
                    };
                    let at = DVec3::new(f64::from(fx), f64::from(fy), f64::from(fz));
                    w.level.spawn_animal(species, at, yaw, seed, fleece);
                    spawned = true;
                }
                x += int(w, 5) - int(w, 5);
                z += int(w, 5) - int(w, 5);
                // Java tests z against the width as well: both are 16.
                while x < x0 || x >= x0 + width || z < z0 || z >= z0 + width {
                    x = start_x + int(w, 5) - int(w, 5);
                    z = start_z + int(w, 5) - int(w, 5);
                }
                tries += 1;
            }
        }
    }
}
