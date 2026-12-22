//! Data table of the 16 BiomeGenBase entries of Beta 1.9 pre6 and the per-biome tree choice.

// The whole of the checked port is kept, though the terrain reads a part of it: the rest is
// what decoration, structures and spawning ask.
#![allow(dead_code)]

use crate::biome::JavaRandom;

/// SpawnListEntry: one weighted natural-spawn entry (entity class, weight, min and max group size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spawn {
    /// Java entity class simple name, e.g. "EntitySheep".
    pub entity: &'static str,
    /// WeightedRandomChoice.field_35590_d.
    pub weight: i32,
    /// SpawnListEntry.field_35591_b.
    pub min: i32,
    /// SpawnListEntry.field_35592_c.
    pub max: i32,
}

/// The WorldGenerator class a biome hands out for one tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKind {
    /// WorldGenTrees: the small oak.
    Trees,
    /// WorldGenBigTree: the big oak.
    BigTree,
    /// WorldGenForest: the birch.
    Forest,
    /// WorldGenSwamp: the swamp oak with vines.
    Swamp,
    /// WorldGenTaiga1: the narrow pine.
    Taiga1,
    /// WorldGenTaiga2: the spruce.
    Taiga2,
}

impl TreeKind {
    /// The Java class simple name of the generator.
    pub fn java_class(self) -> &'static str {
        match self {
            TreeKind::Trees => "WorldGenTrees",
            TreeKind::BigTree => "WorldGenBigTree",
            TreeKind::Forest => "WorldGenForest",
            TreeKind::Swamp => "WorldGenSwamp",
            TreeKind::Taiga1 => "WorldGenTaiga1",
            TreeKind::Taiga2 => "WorldGenTaiga2",
        }
    }
}

/// BiomeDecorator's per-biome counts. Negative counts (-999, -100) simply make the loop run zero
/// times; for trees they also swallow the "one extra tree in ten chunks" bonus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decorator {
    /// Java class: "BiomeDecorator", or "BiomeEndDecorator" for Sky (which only places ores and spikes).
    pub java_class: &'static str,
    /// BiomeDecorator.field_40721_y: waterlily attempts.
    pub waterlily: i32,
    /// BiomeDecorator.treesPerChunk.
    pub trees: i32,
    /// BiomeDecorator.flowersPerChunk.
    pub flowers: i32,
    /// BiomeDecorator.grassPerChunk.
    pub grass: i32,
    /// BiomeDecorator.deadBushPerChunk.
    pub dead_bush: i32,
    /// BiomeDecorator.mushroomsPerChunk.
    pub mushrooms: i32,
    /// BiomeDecorator.reedsPerChunk.
    pub reeds: i32,
    /// BiomeDecorator.cactiPerChunk.
    pub cacti: i32,
    /// BiomeDecorator.sandPerChunk: the SECOND sand-disc loop (after clay), WorldGenSand(7, sand).
    pub sand: i32,
    /// BiomeDecorator.sandPerChunk2: the FIRST sand-disc loop, also WorldGenSand(7, sand).
    /// The gravel disc generator (gravelAsSandGen) is constructed but never used.
    pub sand2: i32,
    /// BiomeDecorator.clayPerChunk: WorldGenClay(4) discs.
    pub clay: i32,
    /// BiomeDecorator.field_40718_J: big mushrooms.
    pub big_mushrooms: i32,
    /// BiomeDecorator.field_40719_K: whether the 50 water and 20 lava springs are placed.
    pub liquids: bool,
}

/// BiomeGenBase: one biome's data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Biome {
    /// BiomeGenBase.biomeID.
    pub id: u8,
    /// BiomeGenBase.biomeName.
    pub name: &'static str,
    /// The Java subclass simple name.
    pub java_class: &'static str,
    /// BiomeGenBase.color.
    pub color: i32,
    /// BiomeGenBase.field_6502_q (set by func_4124_a).
    pub field_6502_q: i32,
    /// BiomeGenBase.field_40256_A.
    pub field_40256_a: i32,
    /// BiomeGenBase.minHeight.
    pub min_height: f32,
    /// BiomeGenBase.maxHeight.
    pub max_height: f32,
    /// BiomeGenBase.temperature.
    pub temperature: f32,
    /// BiomeGenBase.rainfall.
    pub rainfall: f32,
    /// BiomeGenBase.topBlock (block id).
    pub top_block: u8,
    /// BiomeGenBase.fillerBlock (block id).
    pub filler_block: u8,
    /// BiomeGenBase.enableSnow: never set in this version, always false.
    pub enable_snow: bool,
    /// BiomeGenBase.enableRain.
    pub enable_rain: bool,
    /// BiomeGenBase.biomeDecorator's counts.
    pub decorator: Decorator,
    /// getRandomWorldGenForTrees as data: tried in order, each entry draws nextInt(one_in) and
    /// wins on 0; later entries draw only if the earlier ones lost.
    pub tree_choices: &'static [(u32, TreeKind)],
    /// The tree used when no entry of `tree_choices` won. No draw is made for it.
    pub tree_default: TreeKind,
    /// BiomeGenBase.spawnableMonsterList.
    pub monsters: &'static [Spawn],
    /// BiomeGenBase.spawnableCreatureList.
    pub creatures: &'static [Spawn],
    /// BiomeGenBase.spawnableWaterCreatureList.
    pub water_creatures: &'static [Spawn],
}

impl Biome {
    /// BiomeGenBase.func_35474_f: temperature as 16.16 fixed point, `(int)(temperature * 65536.0F)`.
    pub fn temperature_int(&self) -> i32 {
        (self.temperature * 65536.0f32) as i32
    }

    /// BiomeGenBase.func_35476_e: rainfall as 16.16 fixed point, `(int)(rainfall * 65536.0F)`.
    pub fn rainfall_int(&self) -> i32 {
        (self.rainfall * 65536.0f32) as i32
    }

    /// BiomeGenBase.canSpawnLightningBolt: `enableSnow ? false : enableRain`.
    pub fn can_spawn_lightning_bolt(&self) -> bool {
        if self.enable_snow {
            false
        } else {
            self.enable_rain
        }
    }

    /// BiomeGenBase.getSpawningChance: 0.1F for every biome.
    pub fn spawning_chance(&self) -> f32 {
        0.1
    }
}

const fn spawn(entity: &'static str, weight: i32, min: i32, max: i32) -> Spawn {
    Spawn { entity, weight, min, max }
}

/// The lists the BiomeGenBase constructor fills in.
const MONSTERS: &[Spawn] = &[
    spawn("EntitySpider", 10, 4, 4),
    spawn("EntityZombie", 10, 4, 4),
    spawn("EntitySkeleton", 10, 4, 4),
    spawn("EntityCreeper", 10, 4, 4),
    spawn("EntitySlime", 10, 4, 4),
    spawn("EntityEnderman", 1, 1, 4),
];
const CREATURES: &[Spawn] = &[
    spawn("EntitySheep", 12, 4, 4),
    spawn("EntityPig", 10, 4, 4),
    spawn("EntityChicken", 10, 4, 4),
    spawn("EntityCow", 8, 4, 4),
];
const CREATURES_FOREST: &[Spawn] = &[
    spawn("EntitySheep", 12, 4, 4),
    spawn("EntityPig", 10, 4, 4),
    spawn("EntityChicken", 10, 4, 4),
    spawn("EntityCow", 8, 4, 4),
    spawn("EntityWolf", 5, 4, 4),
];
const CREATURES_TAIGA: &[Spawn] = &[
    spawn("EntitySheep", 12, 4, 4),
    spawn("EntityPig", 10, 4, 4),
    spawn("EntityChicken", 10, 4, 4),
    spawn("EntityCow", 8, 4, 4),
    spawn("EntityWolf", 8, 4, 4),
];
const WATER: &[Spawn] = &[spawn("EntitySquid", 10, 4, 4)];
const NONE: &[Spawn] = &[];

/// BiomeDecorator's field initialisers.
const DECOR: Decorator = Decorator {
    java_class: "BiomeDecorator",
    waterlily: 0,
    trees: 0,
    flowers: 2,
    grass: 1,
    dead_bush: 0,
    mushrooms: 0,
    reeds: 0,
    cacti: 0,
    sand: 1,
    sand2: 3,
    clay: 1,
    big_mushrooms: 0,
    liquids: true,
};

/// BiomeGenBase.getRandomWorldGenForTrees of the base class: one big oak in ten.
const TREES_BASE: &[(u32, TreeKind)] = &[(10, TreeKind::BigTree)];

/// BiomeGenBase's field initialisers (class BiomeGenBase itself is abstract).
const BASE: Biome = Biome {
    id: 0,
    name: "",
    java_class: "",
    color: 0,
    field_6502_q: 5169201,
    field_40256_a: 16777215,
    min_height: 0.1,
    max_height: 0.3,
    temperature: 0.5,
    rainfall: 0.5,
    top_block: 2,
    filler_block: 3,
    enable_snow: false,
    enable_rain: true,
    decorator: DECOR,
    tree_choices: TREES_BASE,
    tree_default: TreeKind::Trees,
    monsters: MONSTERS,
    creatures: CREATURES,
    water_creatures: WATER,
};

/// BiomeGenMushroomIsland's constructor, shared by ids 14 and 15.
const MUSHROOM: Biome = Biome {
    java_class: "BiomeGenMushroomIsland",
    top_block: 110,
    temperature: 0.9,
    rainfall: 1.0,
    decorator: Decorator { trees: -100, flowers: -100, grass: -100, mushrooms: 1, big_mushrooms: 1, ..DECOR },
    monsters: NONE,
    creatures: &[spawn("EntityMooshroom", 8, 4, 8)],
    water_creatures: NONE,
    ..BASE
};

/// BiomeGenBase.biomeList: the 16 biomes, indexed by id.
pub static BIOMES: [Biome; 16] = [
    Biome { id: 0, name: "Ocean", java_class: "BiomeGenOcean", color: 112, min_height: -1.0, max_height: 0.4, creatures: NONE, ..BASE },
    Biome {
        id: 1,
        name: "Plains",
        java_class: "BiomeGenPlains",
        color: 9286496,
        temperature: 0.8,
        rainfall: 0.4,
        decorator: Decorator { trees: -999, flowers: 4, grass: 10, ..DECOR },
        ..BASE
    },
    Biome {
        id: 2,
        name: "Desert",
        java_class: "BiomeGenDesert",
        color: 16421912,
        enable_rain: false,
        temperature: 2.0,
        rainfall: 0.0,
        min_height: 0.1,
        max_height: 0.2,
        top_block: 12,
        filler_block: 12,
        decorator: Decorator { trees: -999, dead_bush: 2, reeds: 50, cacti: 10, ..DECOR },
        creatures: NONE,
        ..BASE
    },
    Biome {
        id: 3,
        name: "Extreme Hills",
        java_class: "BiomeGenHills",
        color: 6316128,
        min_height: 0.2,
        max_height: 1.8,
        temperature: 0.2,
        rainfall: 0.3,
        ..BASE
    },
    Biome {
        id: 4,
        name: "Forest",
        java_class: "BiomeGenForest",
        color: 353825,
        field_6502_q: 5159473,
        temperature: 0.7,
        rainfall: 0.8,
        decorator: Decorator { trees: 10, grass: 2, ..DECOR },
        tree_choices: &[(5, TreeKind::Forest), (10, TreeKind::BigTree)],
        creatures: CREATURES_FOREST,
        ..BASE
    },
    Biome {
        id: 5,
        name: "Taiga",
        java_class: "BiomeGenTaiga",
        color: 747097,
        field_6502_q: 5159473,
        temperature: 0.3,
        rainfall: 0.8,
        min_height: 0.1,
        max_height: 0.4,
        decorator: Decorator { trees: 10, grass: 1, ..DECOR },
        tree_choices: &[(3, TreeKind::Taiga1)],
        tree_default: TreeKind::Taiga2,
        creatures: CREATURES_TAIGA,
        ..BASE
    },
    Biome {
        id: 6,
        name: "Swampland",
        java_class: "BiomeGenSwamp",
        color: 522674,
        field_6502_q: 9154376,
        field_40256_a: 14745456,
        min_height: -0.2,
        max_height: 0.1,
        temperature: 0.8,
        rainfall: 0.9,
        decorator: Decorator { trees: 2, flowers: -999, dead_bush: 1, mushrooms: 8, reeds: 10, clay: 1, waterlily: 4, ..DECOR },
        tree_choices: &[],
        tree_default: TreeKind::Swamp,
        ..BASE
    },
    Biome { id: 7, name: "River", java_class: "BiomeGenRiver", color: 255, min_height: -0.5, max_height: 0.0, creatures: NONE, ..BASE },
    Biome {
        id: 8,
        name: "Hell",
        java_class: "BiomeGenHell",
        color: 16711680,
        enable_rain: false,
        temperature: 2.0,
        rainfall: 0.0,
        monsters: &[spawn("EntityGhast", 50, 4, 4), spawn("EntityPigZombie", 100, 4, 4), spawn("EntityMagmaCube", 1, 4, 4)],
        creatures: NONE,
        water_creatures: NONE,
        ..BASE
    },
    Biome {
        id: 9,
        name: "Sky",
        java_class: "BiomeGenEnd",
        color: 8421631,
        enable_rain: false,
        top_block: 3,
        filler_block: 3,
        decorator: Decorator { java_class: "BiomeEndDecorator", ..DECOR },
        monsters: &[spawn("EntityEnderman", 10, 4, 4)],
        creatures: NONE,
        water_creatures: NONE,
        ..BASE
    },
    Biome {
        id: 10,
        name: "FrozenOcean",
        java_class: "BiomeGenOcean",
        color: 9474208,
        min_height: -1.0,
        max_height: 0.5,
        temperature: 0.0,
        rainfall: 0.5,
        creatures: NONE,
        ..BASE
    },
    Biome {
        id: 11,
        name: "FrozenRiver",
        java_class: "BiomeGenRiver",
        color: 10526975,
        min_height: -0.5,
        max_height: 0.0,
        temperature: 0.0,
        rainfall: 0.5,
        creatures: NONE,
        ..BASE
    },
    Biome { id: 12, name: "Ice Plains", java_class: "BiomeGenSnow", color: 16777215, temperature: 0.0, rainfall: 0.5, ..BASE },
    Biome {
        id: 13,
        name: "Ice Mountains",
        java_class: "BiomeGenSnow",
        color: 10526880,
        min_height: 0.2,
        max_height: 1.8,
        temperature: 0.0,
        rainfall: 0.5,
        ..BASE
    },
    Biome { id: 14, name: "MushroomIsland", color: 16711935, min_height: 0.2, max_height: 1.0, ..MUSHROOM },
    Biome { id: 15, name: "MushroomIslandShore", color: 10486015, min_height: -1.0, max_height: 0.1, ..MUSHROOM },
];

/// BiomeGenBase.biomeList[id]. Panics for ids above 15, where Java would hit a null entry.
pub fn biome(id: u8) -> &'static Biome {
    &BIOMES[id as usize]
}

/// BiomeGenBase.getRandomWorldGenForTrees and its overrides in BiomeGenForest, BiomeGenTaiga and
/// BiomeGenSwamp: which tree generator the decorator uses for one tree, drawing from `random`
/// exactly as Java does (the base biome draws nextInt(10); the forest draws nextInt(5) and only
/// then nextInt(10); the taiga draws nextInt(3); the swamp draws nothing).
pub fn pick_tree(biome: &Biome, random: &mut JavaRandom) -> TreeKind {
    for &(one_in, kind) in biome.tree_choices {
        if random.int(one_in) == 0 {
            return kind;
        }
    }
    biome.tree_default
}
