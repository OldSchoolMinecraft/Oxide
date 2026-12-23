//! World rules: what a singleplayer world plays by, option by option. Its mechanics, how its
//! land is made and what spawns in it are data (`catalog`), with a set of values for each
//! version of the game (`preset`), and a world keeps its own choice beside its level (`store`).
//!
//! A world with no rules is Beta 1.7.3 as it always was: `Rules::default()`, which is written
//! out here and held equal to `data/rulesets/b1.7.3.json` by a test. A server's world never
//! has rules of ours: `Rules::for_server` is that default, with Alpha's ways where the
//! server's version has them.
//!
//! The game reads the typed structs, filled once from the resolved values, never a key.

// The foundation only: the stages that read each rule, and the screens that list the catalog
// and the presets, come after it. This goes when they have.
#![allow(dead_code, unused_imports)]

pub mod catalog;
#[cfg(test)]
mod combinations;
#[cfg(test)]
mod evidence;
pub mod idle;
pub mod preset;
pub mod store;
#[cfg(test)]
mod tests;

pub use catalog::{Catalog, Category, Entry, Kind, catalog};
pub use preset::{Preset, RuleSet};

use crate::generation::Biome;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::sync::{Arc, OnceLock};

/// An option that takes one of a few names.
pub trait Choice: Copy + PartialEq + 'static {
    /// The catalog's names and what each is here.
    const NAMES: &'static [(&'static str, Self)];

    fn name(self) -> &'static str {
        let named = Self::NAMES.iter().find(|(_, choice)| *choice == self);
        named.map_or("", |(name, _)| name)
    }

    fn named(name: &str) -> Option<Self> {
        let found = Self::NAMES.iter().find(|(known, _)| *known == name);
        found.map(|(_, choice)| *choice)
    }
}

macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($(#[$about:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$about])* $variant),+
        }
        impl Choice for $name {
            const NAMES: &'static [(&'static str, Self)] = &[$(($text, Self::$variant)),+];
        }
    };
}

choice! {
    /// `mechanics.eating`.
    Eating {
        /// ItemFood.onItemRightClick of Beta 1.7.3: eaten at the click.
        Instant = "instant",
        /// ItemFood.getMaxItemUseDuration of Beta 1.8: 32 ticks of eating.
        Timed = "timed",
    }
}
choice! {
    /// `mechanics.bow`.
    Bow {
        /// ItemBow.onItemRightClick of Beta 1.7.3: an arrow at every click.
        Instant = "instant",
        /// ItemBow.onPlayerStoppedUsing of Beta 1.8: drawn, then released.
        Charged = "charged",
    }
}
choice! {
    /// `mechanics.sword_damage`.
    SwordDamage {
        /// ItemSword of Beta 1.7.3: 4 + 2 a material tier.
        Classic = "classic",
        /// ItemSword of Release 1.0: 4 + 1 a tier.
        Modern = "modern",
    }
}
choice! {
    /// `mechanics.regeneration`.
    Regeneration {
        None = "none",
        /// EntityPlayer.onLivingUpdate: on Peaceful, a half heart every 20 ticks.
        Peaceful = "peaceful",
        /// That, and FoodStats.onUpdate's healing while well fed, if hunger is on.
        Hunger = "hunger",
    }
}
choice! {
    /// `mechanics.critical_hits`.
    CriticalHits {
        /// EntityPlayer.attackTargetEntityWithCurrentItem of Alpha 1.2.6: the item's, and no more.
        None = "none",
        /// Beta 1.7.3's: one more while falling.
        Classic = "classic",
        /// Beta 1.8.1's: half as much again and one, while falling through the air.
        Strong = "strong",
        /// Release 1.0's: a random bonus while falling through the air.
        Modern = "modern",
    }
}
choice! {
    /// `mechanics.easy_damage`.
    EasyDamage {
        /// EntityPlayer.attackEntityFrom of Beta 1.7.3: a third and one on Easy.
        Classic = "classic",
        /// Release 1.0's: a half and one.
        Modern = "modern",
    }
}
choice! {
    /// `mechanics.golden_apple` and `mechanics.durability`: Beta 1.7.3's way or Release 1.0's.
    Age {
        Classic = "classic",
        Modern = "modern",
    }
}
choice! {
    /// `mechanics.movement`, `mining` and `crafting`: Alpha 1.2.6's way or Beta 1.7.3's.
    Style {
        Alpha = "alpha",
        Beta = "beta",
    }
}
choice! {
    /// `terrain.generator`.
    TerrainKind {
        /// ChunkProviderGenerate of Beta 1.7.3: land shaped by temperature and humidity.
        Climate = "climate",
        /// The same family as Alpha 1.2.6 has it, whose shores, veins, lakes and trees come
        /// out otherwise from the same seed.
        Alpha = "alpha",
        /// Beta 1.8.1's own GenLayer stack: no snow, no mushroom islands and no shores, and
        /// its strongholds and mineshafts (`structures::Edition`).
        Adventure = "adventure",
        /// Beta 1.8's GenLayer biomes and biome heights, as Beta 1.9 pre6 has them
        /// (`worldgen::layered`).
        Layered = "layered",
    }
}

impl TerrainKind {
    /// Beta 1.8's family, whose biomes come from layers (`worldgen::layered`).
    pub fn is_layered(self) -> bool {
        matches!(self, Self::Adventure | Self::Layered)
    }
}

/// How the game is played. These may be changed in a world that exists.
#[derive(Clone, Debug, PartialEq)]
pub struct Mechanics {
    pub hunger: bool,
    pub eating: Eating,
    pub food_stacking: bool,
    pub bow: Bow,
    pub sprinting: bool,
    pub sword_blocking: bool,
    pub sword_damage: SwordDamage,
    pub regeneration: Regeneration,
    pub critical_hits: CriticalHits,
    pub easy_damage: EasyDamage,
    pub sprint_knockback: bool,
    pub movement: Style,
    pub mining: Style,
    pub crafting: Style,
    pub recipe_book: bool,
    pub beds: bool,
    pub weather: bool,
    pub experience: bool,
    pub golden_apple: Age,
    pub durability: Age,
    /// What of Beta 1.8's and Release 1.0's blocks and items there is to have, enchanting
    /// and brewing among them.
    pub late: crate::late::Groups,
}

impl Default for Mechanics {
    /// Beta 1.7.3.
    fn default() -> Self {
        Self {
            hunger: false,
            eating: Eating::Instant,
            food_stacking: false,
            bow: Bow::Instant,
            sprinting: false,
            sword_blocking: false,
            sword_damage: SwordDamage::Classic,
            regeneration: Regeneration::Peaceful,
            critical_hits: CriticalHits::Classic,
            easy_damage: EasyDamage::Classic,
            sprint_knockback: false,
            movement: Style::Beta,
            mining: Style::Beta,
            crafting: Style::Beta,
            recipe_book: true,
            beds: true,
            weather: true,
            experience: false,
            golden_apple: Age::Classic,
            durability: Age::Classic,
            late: crate::late::Groups::default(),
        }
    }
}

/// One of ChunkProviderGenerate.populate's WorldGenMinable loops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ore {
    pub enabled: bool,
    /// Veins tried in a chunk.
    pub attempts: i32,
    /// WorldGenMinable.numberOfBlocks.
    pub size: i32,
    /// The bound of the height's nextInt. Lapis draws it twice and adds them.
    pub max_height: i32,
}

const fn ore(attempts: i32, size: i32, max_height: i32) -> Ore {
    Ore {
        enabled: true,
        attempts,
        size,
        max_height,
    }
}

/// How the land is made: the options of terrain, structures, ores and vegetation. A world's
/// are fixed when it is made, and what it generates follows from its seed and these alone.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldGen {
    pub generator: TerrainKind,
    pub sea_level: i32,
    pub caves: bool,
    /// MapGenCaves.recursiveGenerate's 40.
    pub cave_frequency: i32,
    pub ravines: bool,
    /// MapGenRavine.recursiveGenerate's 50.
    pub ravine_rarity: i32,
    pub sandstone: bool,
    pub beaches: bool,
    pub bedrock: bool,
    pub water_lakes: bool,
    pub water_lake_rarity: i32,
    pub lava_lakes: bool,
    pub lava_lake_rarity: i32,
    pub water_springs: i32,
    pub lava_springs: i32,
    pub snow_and_ice: bool,
    pub dungeons: bool,
    pub dungeon_attempts: i32,
    /// Beta 1.8's villages, strongholds and abandoned mineshafts (MapGenVillage,
    /// MapGenStronghold, MapGenMineshaft), built of Beta 1.7.3's blocks.
    pub villages: bool,
    pub strongholds: bool,
    pub mineshafts: bool,
    /// Release 1.0's MapGenNetherBridge, in the Nether.
    pub nether_fortresses: bool,
    /// The structures are built of their own blocks (`late`), not of Beta 1.7.3's.
    pub own_blocks: bool,
    /// Release 1.0's End, and the way into it from a stronghold.
    pub end: bool,
    pub vines: bool,
    pub lily_pads: bool,
    pub big_mushrooms: bool,
    pub dirt: Ore,
    pub gravel: Ore,
    pub coal: Ore,
    pub iron: Ore,
    pub gold: Ore,
    pub redstone: Ore,
    pub diamond: Ore,
    pub lapis: Ore,
    pub clay: Ore,
    pub trees: bool,
    /// Added to the trees each biome grows in a chunk.
    pub tree_density: i32,
    pub birch: bool,
    pub spruce: bool,
    pub big_trees: bool,
    pub flowers: bool,
    pub tall_grass: bool,
    pub dead_bush: bool,
    pub mushrooms: bool,
    pub reeds: bool,
    pub cactus: bool,
    pub pumpkins: bool,
}

impl Default for WorldGen {
    /// Beta 1.7.3: ChunkProviderGenerate's own numbers.
    fn default() -> Self {
        Self {
            generator: TerrainKind::Climate,
            sea_level: 64,
            caves: true,
            cave_frequency: 40,
            ravines: false,
            ravine_rarity: 50,
            sandstone: true,
            beaches: true,
            bedrock: true,
            water_lakes: true,
            water_lake_rarity: 4,
            lava_lakes: true,
            lava_lake_rarity: 8,
            water_springs: 50,
            lava_springs: 20,
            snow_and_ice: true,
            dungeons: true,
            dungeon_attempts: 8,
            villages: false,
            strongholds: false,
            mineshafts: false,
            nether_fortresses: false,
            own_blocks: false,
            end: false,
            vines: false,
            lily_pads: false,
            big_mushrooms: false,
            dirt: ore(20, 32, 128),
            gravel: ore(10, 32, 128),
            coal: ore(20, 16, 128),
            iron: ore(20, 8, 64),
            gold: ore(2, 8, 32),
            redstone: ore(8, 7, 16),
            diamond: ore(1, 7, 16),
            lapis: ore(1, 6, 16),
            clay: ore(10, 32, 128),
            trees: true,
            tree_density: 0,
            birch: true,
            spruce: true,
            big_trees: true,
            flowers: true,
            tall_grass: true,
            dead_bush: true,
            mushrooms: true,
            reeds: true,
            cactus: true,
            pumpkins: true,
        }
    }
}

impl WorldGen {
    /// Beta 1.7.3's, the same one each time: what a generator made without rules holds.
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<WorldGen>> = OnceLock::new();
        SHARED.get_or_init(Arc::default).clone()
    }

    /// The land knows mycelium: mushroom islands are of it, and not of grass.
    pub fn mycelium(&self) -> bool {
        self.own_blocks || self.big_mushrooms
    }

    fn ores(&self) -> [(&'static str, &Ore); 9] {
        [
            ("dirt", &self.dirt),
            ("gravel", &self.gravel),
            ("coal", &self.coal),
            ("iron", &self.iron),
            ("gold", &self.gold),
            ("redstone", &self.redstone),
            ("diamond", &self.diamond),
            ("lapis", &self.lapis),
            ("clay", &self.clay),
        ]
    }

    /// The options added after worlds were made without them, all of them off before.
    fn added(&self) -> [(&'static str, bool); 5] {
        [
            ("structures.own_blocks", self.own_blocks),
            ("structures.end", self.end),
            ("vegetation.vines", self.vines),
            ("vegetation.lily_pads", self.lily_pads),
            ("vegetation.big_mushrooms", self.big_mushrooms),
        ]
    }

    /// Every option of world generation Oxide has, by key, as resolved: what `read` reads.
    pub fn values(&self) -> Vec<(String, Value)> {
        let mut values: Vec<(String, Value)> = [
            ("terrain.generator", json!(self.generator.name())),
            ("terrain.sea_level", json!(self.sea_level)),
            ("terrain.caves", json!(self.caves)),
            ("terrain.cave_frequency", json!(self.cave_frequency)),
            ("terrain.ravines", json!(self.ravines)),
            ("terrain.ravine_rarity", json!(self.ravine_rarity)),
            ("terrain.sandstone", json!(self.sandstone)),
            ("terrain.beaches", json!(self.beaches)),
            ("terrain.bedrock", json!(self.bedrock)),
            ("terrain.water_lakes", json!(self.water_lakes)),
            ("terrain.water_lake_rarity", json!(self.water_lake_rarity)),
            ("terrain.lava_lakes", json!(self.lava_lakes)),
            ("terrain.lava_lake_rarity", json!(self.lava_lake_rarity)),
            ("terrain.water_springs", json!(self.water_springs)),
            ("terrain.lava_springs", json!(self.lava_springs)),
            ("terrain.snow_and_ice", json!(self.snow_and_ice)),
            ("structures.dungeons", json!(self.dungeons)),
            ("structures.dungeon_attempts", json!(self.dungeon_attempts)),
            ("structures.villages", json!(self.villages)),
            ("structures.strongholds", json!(self.strongholds)),
            ("structures.mineshafts", json!(self.mineshafts)),
            (
                "structures.nether_fortresses",
                json!(self.nether_fortresses),
            ),
            ("vegetation.trees", json!(self.trees)),
            ("vegetation.tree_density", json!(self.tree_density)),
            ("vegetation.birch", json!(self.birch)),
            ("vegetation.spruce", json!(self.spruce)),
            ("vegetation.big_trees", json!(self.big_trees)),
            ("vegetation.flowers", json!(self.flowers)),
            ("vegetation.tall_grass", json!(self.tall_grass)),
            ("vegetation.dead_bush", json!(self.dead_bush)),
            ("vegetation.mushrooms", json!(self.mushrooms)),
            ("vegetation.reeds", json!(self.reeds)),
            ("vegetation.cactus", json!(self.cactus)),
            ("vegetation.pumpkins", json!(self.pumpkins)),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        values.extend(self.added().map(|(key, on)| (key.to_owned(), json!(on))));
        for (name, ore) in self.ores() {
            values.extend([
                (format!("ores.{name}.enabled"), json!(ore.enabled)),
                (format!("ores.{name}.attempts"), json!(ore.attempts)),
                (format!("ores.{name}.size"), json!(ore.size)),
                (format!("ores.{name}.max_height"), json!(ore.max_height)),
            ]);
        }
        values
    }

    /// What tells the land of these rules from the land of others: FNV-1a over every option
    /// of `values`, in the order of their keys. Far land's saved chunks and its reuse of a
    /// generator go by it.
    pub fn fingerprint(&self) -> u64 {
        let mut values = self.values();
        // One that is off leaves the land as it was before there was the option: its
        // fingerprint is the one it had, and the far land saved under it is kept.
        let off = self.added().map(|(key, on)| if on { "" } else { key });
        values.retain(|(key, _)| !off.contains(&key.as_str()));
        values.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        let mut feed = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
            }
        };
        for (key, value) in values {
            feed(key.as_bytes());
            feed(b"=");
            feed(value.to_string().as_bytes());
            feed(b"\n");
        }
        hash
    }

    /// These are Beta 1.7.3's own, as every world's were before there were rules.
    pub fn is_default(&self) -> bool {
        *self == *Self::shared()
    }

    fn read(values: &Reader) -> Result<Self> {
        let ore = |name: &str| -> Result<Ore> {
            Ok(Ore {
                enabled: values.bool(&format!("ores.{name}.enabled"))?,
                attempts: values.int(&format!("ores.{name}.attempts"))?,
                size: values.int(&format!("ores.{name}.size"))?,
                max_height: values.int(&format!("ores.{name}.max_height"))?,
            })
        };
        Ok(Self {
            generator: values.choice("terrain.generator")?,
            sea_level: values.int("terrain.sea_level")?,
            caves: values.bool("terrain.caves")?,
            cave_frequency: values.int("terrain.cave_frequency")?,
            ravines: values.bool("terrain.ravines")?,
            ravine_rarity: values.int("terrain.ravine_rarity")?,
            sandstone: values.bool("terrain.sandstone")?,
            beaches: values.bool("terrain.beaches")?,
            bedrock: values.bool("terrain.bedrock")?,
            water_lakes: values.bool("terrain.water_lakes")?,
            water_lake_rarity: values.int("terrain.water_lake_rarity")?,
            lava_lakes: values.bool("terrain.lava_lakes")?,
            lava_lake_rarity: values.int("terrain.lava_lake_rarity")?,
            water_springs: values.int("terrain.water_springs")?,
            lava_springs: values.int("terrain.lava_springs")?,
            snow_and_ice: values.bool("terrain.snow_and_ice")?,
            dungeons: values.bool("structures.dungeons")?,
            dungeon_attempts: values.int("structures.dungeon_attempts")?,
            villages: values.bool("structures.villages")?,
            strongholds: values.bool("structures.strongholds")?,
            mineshafts: values.bool("structures.mineshafts")?,
            nether_fortresses: values.bool("structures.nether_fortresses")?,
            own_blocks: values.bool("structures.own_blocks")?,
            end: values.bool("structures.end")?,
            vines: values.bool("vegetation.vines")?,
            lily_pads: values.bool("vegetation.lily_pads")?,
            big_mushrooms: values.bool("vegetation.big_mushrooms")?,
            dirt: ore("dirt")?,
            gravel: ore("gravel")?,
            coal: ore("coal")?,
            iron: ore("iron")?,
            gold: ore("gold")?,
            redstone: ore("redstone")?,
            diamond: ore("diamond")?,
            lapis: ore("lapis")?,
            clay: ore("clay")?,
            trees: values.bool("vegetation.trees")?,
            tree_density: values.int("vegetation.tree_density")?,
            birch: values.bool("vegetation.birch")?,
            spruce: values.bool("vegetation.spruce")?,
            big_trees: values.bool("vegetation.big_trees")?,
            flowers: values.bool("vegetation.flowers")?,
            tall_grass: values.bool("vegetation.tall_grass")?,
            dead_bush: values.bool("vegetation.dead_bush")?,
            mushrooms: values.bool("vegetation.mushrooms")?,
            reeds: values.bool("vegetation.reeds")?,
            cactus: values.bool("vegetation.cactus")?,
            pumpkins: values.bool("vegetation.pumpkins")?,
        })
    }
}

/// Where a mob may spawn by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Biomes {
    /// Wherever its kind does: BiomeGenBase's lists, which every biome but the Nether shares.
    #[default]
    Default,
    /// In these biomes alone.
    Only(Vec<Biome>),
}

impl Biomes {
    pub fn allow(&self, biome: Biome) -> bool {
        match self {
            Self::Default => true,
            Self::Only(biomes) => biomes.contains(&biome),
        }
    }
}

/// The catalog's name of a biome.
pub fn biome_id(biome: Biome) -> &'static str {
    match biome {
        Biome::Rainforest => "rainforest",
        Biome::Swampland => "swampland",
        Biome::SeasonalForest => "seasonal_forest",
        Biome::Forest => "forest",
        Biome::Savanna => "savanna",
        Biome::Shrubland => "shrubland",
        Biome::Taiga => "taiga",
        Biome::Desert => "desert",
        Biome::Plains => "plains",
        Biome::Tundra => "tundra",
    }
}

/// The biome of a name of the catalog's.
pub fn biome_named(id: &str) -> Option<Biome> {
    use Biome::*;
    [
        Rainforest,
        Swampland,
        SeasonalForest,
        Forest,
        Savanna,
        Shrubland,
        Taiga,
        Desert,
        Plains,
        Tundra,
    ]
    .into_iter()
    .find(|biome| biome_id(*biome) == id)
}

/// One SpawnListEntry of BiomeGenBase's lists.
#[derive(Clone, Debug, PartialEq)]
pub struct Mob {
    pub enabled: bool,
    /// SpawnListEntry.spawnRarityRate: its share of its list.
    pub weight: i32,
    /// The fewest and the most tried in a pack: SpawnerAnimals' loop of four in Beta 1.7.3.
    pub group_min: i32,
    pub group_max: i32,
    pub biomes: Biomes,
}

fn mob(weight: i32) -> Mob {
    Mob {
        enabled: true,
        weight,
        group_min: 4,
        group_max: 4,
        biomes: Biomes::Default,
    }
}

/// The mobs that came after Beta 1.7.3, and whether the world has each (`LATE_MOBS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LateMobs {
    pub enderman: bool,
    pub silverfish: bool,
    pub cave_spider: bool,
    pub blaze: bool,
    pub magma_cube: bool,
    pub mooshroom: bool,
    pub snow_golem: bool,
    pub villager: bool,
    pub ender_dragon: bool,
}

/// What spawns by itself, and how much of it. These may be changed in a world that exists.
#[derive(Clone, Debug, PartialEq)]
pub struct Mobs {
    pub pig: Mob,
    pub sheep: Mob,
    pub cow: Mob,
    pub chicken: Mob,
    pub wolf: Mob,
    pub squid: Mob,
    pub zombie: Mob,
    pub skeleton: Mob,
    pub spider: Mob,
    pub creeper: Mob,
    pub slime: Mob,
    pub ghast: Mob,
    pub zombie_pigman: Mob,
    pub enderman: Mob,
    pub mooshroom: Mob,
    /// Release 1.0's, in the Nether's list where `late.magma_cube` has it.
    pub magma_cube: Mob,
    /// EnumCreatureType.maxNumberOfCreature, for monsters, creatures and water creatures.
    pub cap_monster: i32,
    pub cap_creature: i32,
    pub cap_water: i32,
    /// EntityAnimal.canDespawn of Beta 1.8: animals stay.
    pub animals_persist: bool,
    /// Ticks between tries at spawning animals: World.tick's 400 from Beta 1.8, 1 before.
    pub animal_spawn_interval: i32,
    /// SpawnerAnimals.func_35957_a of Beta 1.8: animals are made with each new chunk of the
    /// layered terrain, from its biome's list.
    pub spawn_with_chunks: bool,
    /// EntityAnimal of Release 1.0: animals fed wheat have young.
    pub breeding: bool,
    /// EntityAnimal.attackEntityFrom of Beta 1.8: a hurt animal runs.
    pub animals_flee: bool,
    pub late: LateMobs,
}

impl Default for Mobs {
    /// Beta 1.7.3: BiomeGenBase's lists, BiomeGenForest and BiomeGenTaiga's wolves, and
    /// BiomeGenHell's.
    fn default() -> Self {
        Self {
            pig: mob(10),
            sheep: mob(12),
            cow: mob(8),
            chicken: mob(10),
            wolf: Mob {
                biomes: Biomes::Only(vec![Biome::Forest, Biome::Taiga]),
                ..mob(2)
            },
            squid: mob(10),
            zombie: mob(10),
            skeleton: mob(10),
            spider: mob(10),
            creeper: mob(10),
            slime: mob(10),
            ghast: mob(10),
            zombie_pigman: mob(10),
            // Release 1.0's entries, of mobs that are not there.
            enderman: Mob {
                enabled: false,
                group_min: 1,
                ..mob(1)
            },
            mooshroom: Mob {
                enabled: false,
                group_max: 8,
                ..mob(8)
            },
            magma_cube: Mob {
                enabled: false,
                ..mob(1)
            },
            cap_monster: 70,
            cap_creature: 15,
            cap_water: 5,
            animals_persist: false,
            animal_spawn_interval: 1,
            spawn_with_chunks: false,
            breeding: false,
            animals_flee: false,
            late: LateMobs::default(),
        }
    }
}

impl Mobs {
    fn read(values: &Reader) -> Result<Self> {
        let mob = |name: &str| -> Result<Mob> {
            let (least, most) = (
                format!("mobs.{name}.group_min"),
                format!("mobs.{name}.group_max"),
            );
            let mob = Mob {
                enabled: values.bool(&format!("mobs.{name}.enabled"))?,
                weight: values.int(&format!("mobs.{name}.weight"))?,
                group_min: values.int(&least)?,
                group_max: values.int(&most)?,
                // The magma cube is only in the Nether's list, which has no biomes.
                biomes: match name {
                    "magma_cube" => Biomes::Default,
                    _ => values.biomes(&format!("mobs.{name}.biomes"))?,
                },
            };
            ensure!(
                mob.group_min <= mob.group_max,
                "{least} must not be more than {most}"
            );
            Ok(mob)
        };
        Ok(Self {
            pig: mob("pig")?,
            sheep: mob("sheep")?,
            cow: mob("cow")?,
            chicken: mob("chicken")?,
            wolf: mob("wolf")?,
            squid: mob("squid")?,
            zombie: mob("zombie")?,
            skeleton: mob("skeleton")?,
            spider: mob("spider")?,
            creeper: mob("creeper")?,
            slime: mob("slime")?,
            ghast: mob("ghast")?,
            zombie_pigman: mob("zombie_pigman")?,
            enderman: mob("enderman")?,
            mooshroom: mob("mooshroom")?,
            magma_cube: mob("magma_cube")?,
            cap_monster: values.int("mobs.cap.monster")?,
            cap_creature: values.int("mobs.cap.creature")?,
            cap_water: values.int("mobs.cap.water")?,
            animals_persist: values.bool("mobs.animals_persist")?,
            animal_spawn_interval: values.int("mobs.animal_spawn_interval")?,
            spawn_with_chunks: values.bool("mobs.spawn_with_chunks")?,
            breeding: values.bool("mobs.breeding")?,
            animals_flee: values.bool("mobs.animals_flee")?,
            late: LateMobs {
                enderman: values.bool("mobs.enderman.enabled")?,
                silverfish: values.bool("mobs.silverfish.enabled")?,
                cave_spider: values.bool("mobs.cave_spider.enabled")?,
                blaze: values.bool("mobs.blaze.enabled")?,
                magma_cube: values.bool("mobs.magma_cube.enabled")?,
                mooshroom: values.bool("mobs.mooshroom.enabled")?,
                snow_golem: values.bool("mobs.snow_golem.enabled")?,
                villager: values.bool("mobs.villager.enabled")?,
                ender_dragon: values.bool("mobs.ender_dragon.enabled")?,
            },
        })
    }
}

impl Mechanics {
    fn read(values: &Reader) -> Result<Self> {
        Ok(Self {
            hunger: values.bool("mechanics.hunger")?,
            eating: values.choice("mechanics.eating")?,
            food_stacking: values.bool("mechanics.food_stacking")?,
            bow: values.choice("mechanics.bow")?,
            sprinting: values.bool("mechanics.sprinting")?,
            sword_blocking: values.bool("mechanics.sword_blocking")?,
            sword_damage: values.choice("mechanics.sword_damage")?,
            regeneration: values.choice("mechanics.regeneration")?,
            critical_hits: values.choice("mechanics.critical_hits")?,
            easy_damage: values.choice("mechanics.easy_damage")?,
            sprint_knockback: values.bool("mechanics.sprint_knockback")?,
            movement: values.choice("mechanics.movement")?,
            mining: values.choice("mechanics.mining")?,
            crafting: values.choice("mechanics.crafting")?,
            recipe_book: values.bool("mechanics.recipe_book")?,
            beds: values.bool("mechanics.beds")?,
            weather: values.bool("mechanics.weather")?,
            experience: values.bool("mechanics.experience")?,
            golden_apple: values.choice("mechanics.golden_apple")?,
            durability: values.choice("mechanics.durability")?,
            late: {
                let mut groups = crate::late::Groups::default();
                for group in crate::late::Group::ALL {
                    if values.bool(group.key())? {
                        groups = groups.with(*group);
                    }
                }
                groups
            },
        })
    }
}

/// Resolved values by key, for the typed structs to be read from.
struct Reader<'a>(&'a Map<String, Value>);

impl Reader<'_> {
    fn value(&self, key: &str) -> Result<&Value> {
        self.0
            .get(key)
            .with_context(|| format!("{key} has no value"))
    }

    fn bool(&self, key: &str) -> Result<bool> {
        self.value(key)?
            .as_bool()
            .with_context(|| format!("{key} must be true or false"))
    }

    fn int(&self, key: &str) -> Result<i32> {
        self.value(key)?
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .with_context(|| format!("{key} must be a whole number"))
    }

    fn choice<T: Choice>(&self, key: &str) -> Result<T> {
        self.value(key)?
            .as_str()
            .and_then(T::named)
            .with_context(|| format!("{key} is not one of its choices"))
    }

    fn biomes(&self, key: &str) -> Result<Biomes> {
        Ok(match self.value(key)? {
            Value::Array(names) => Biomes::Only(
                names
                    .iter()
                    .map(|name| name.as_str().and_then(biome_named))
                    .collect::<Option<_>>()
                    .with_context(|| format!("{key} names a biome Oxide has not"))?,
            ),
            Value::String(word) if word == "default" => Biomes::Default,
            _ => bail!("{key} must be \"default\" or a list of biomes"),
        })
    }
}

/// Something a rule set asked for that it did not get, for the player to be told.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// The option's key.
    pub key: String,
    pub text: String,
}

/// A rule set's value for every option of the catalog, and what was said in getting there.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub values: Map<String, Value>,
    pub notes: Vec<Note>,
}

/// The value of every option under `set`: its base version's, then its terrain version's for
/// the options of world generation, then its own. A value Oxide can't do falls back to one
/// it can, with a note. A value of the wrong kind is an error that names its key.
///
/// A world's set that holds its fixed values (`RuleSet::worldgen`) has those and nothing else
/// for the options fixed at its making: no version's values and no change of the set's are
/// looked at for them. One of them that Oxide can't do is an error, since the land it would
/// make in its place is not the world's. An option the world's file has no value for, which
/// was added after the world was made, is as the catalog says it was before (`Entry::legacy`).
pub fn resolve_values(set: &RuleSet) -> Result<Resolved> {
    let version = |id: &str| preset::find(id).with_context(|| format!("Unknown version {id}"));
    let base = version(&set.base)?;
    let terrain = version(set.terrain())?;
    let mut values = Map::new();
    let mut notes = Vec::new();
    for entry in catalog().entries() {
        if let Some(pins) = set.worldgen.as_ref().filter(|_| entry.frozen) {
            values.insert(entry.key.clone(), pinned_value(entry, pins)?);
            continue;
        }
        let from = if entry.category.worldgen() {
            terrain
        } else {
            base
        };
        let value = match set.overrides.get(&entry.key) {
            Some(value) => value,
            None => from
                .values
                .get(&entry.key)
                .with_context(|| format!("{} has no {}", from.name, entry.key))?,
        };
        entry.check(value)?;
        let value = if entry.can_be(value) {
            value.clone()
        } else {
            let instead = entry
                .fallback()
                .with_context(|| format!("{} is not in Oxide", entry.key))?;
            notes.push(Note {
                key: entry.key.clone(),
                text: match (value, &instead) {
                    (Value::String(wanted), Value::String(used)) => format!(
                        "{}: \"{wanted}\" is not in Oxide, so \"{used}\" is used",
                        entry.label
                    ),
                    _ => format!("{} is not in Oxide, and stays off", entry.label),
                },
            });
            instead
        };
        values.insert(entry.key.clone(), value);
    }
    for key in set.overrides.keys() {
        if catalog().get(key).is_none() {
            notes.push(Note {
                key: key.clone(),
                text: format!(
                    "{key} is no option this version of Oxide knows; it is kept, and does nothing"
                ),
            });
        }
    }
    Ok(Resolved { values, notes })
}

/// A world's fixed value of `entry`, from the ones its file holds.
fn pinned_value(entry: &Entry, pins: &Map<String, Value>) -> Result<Value> {
    let key = &entry.key;
    let Some(value) = pins.get(key) else {
        // Added after the world was made: as the land was made before there was the option.
        let before = match &entry.legacy {
            Some(value) => value,
            None => preset::find(preset::DEFAULT)
                .and_then(|preset| preset.values.get(key))
                .with_context(|| format!("{key} has no value"))?,
        };
        entry.check(before)?;
        return match entry.can_be(before) {
            true => Ok(before.clone()),
            false => entry
                .fallback()
                .with_context(|| format!("{key} is not in Oxide")),
        };
    };
    entry
        .check(value)
        .context("In the world's fixed values (worldgen)")?;
    ensure!(
        entry.can_be(value),
        "This world was made with {} ({key}) at {value}, which this version of Oxide can't do",
        entry.label
    );
    Ok(value.clone())
}

/// `set` with the value of every option fixed at a world's making written into it, as they
/// resolve now: what a world's rules file holds from its first writing on. A set that has
/// them already keeps them, one of a newer build's that this one does not know included,
/// and gains only the options that were added since.
pub fn pinned(set: &RuleSet) -> Result<RuleSet> {
    let resolved = resolve_values(set)?;
    let mut pins = set.worldgen.clone().unwrap_or_default();
    for entry in catalog().entries().iter().filter(|entry| entry.frozen) {
        if let Some(value) = resolved.values.get(&entry.key) {
            pins.insert(entry.key.clone(), value.clone());
        }
    }
    // Once a world has had newer blocks and items it knows them for good: it may hold some.
    if needs_late(&resolved.values) {
        pins.insert(KNOWS_LATE.into(), Value::Bool(true));
    }
    let mut set = set.clone();
    set.worldgen = Some(pins);
    Ok(set)
}

/// Among a world's fixed values, though no option: it has had the blocks and items of `late`,
/// so they are known in it whatever its rules say now.
const KNOWS_LATE: &str = "late.known";

/// Whether these values have anything that needs the blocks and items of `late`.
fn needs_late(values: &Map<String, Value>) -> bool {
    let on = |key: &str| values.get(key) == Some(&Value::Bool(true));
    let land = [
        "structures.own_blocks",
        "structures.end",
        "vegetation.vines",
        "vegetation.lily_pads",
        "vegetation.big_mushrooms",
    ];
    land.into_iter().any(on)
        || crate::late::Group::ALL.iter().any(|group| on(group.key()))
        || LATE_MOBS.iter().any(|mob| on(&format!("mobs.{mob}.enabled")))
}

/// The mobs that came after Beta 1.7.3, by their names in the catalog.
pub const LATE_MOBS: [&str; 9] = [
    "enderman",
    "silverfish",
    "cave_spider",
    "blaze",
    "magma_cube",
    "mooshroom",
    "snow_golem",
    "villager",
    "ender_dragon",
];

/// What a world plays by.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub mechanics: Mechanics,
    pub worldgen: Arc<WorldGen>,
    pub mobs: Mobs,
    /// The world knows the blocks and items of `late`, or has had them.
    knows_late: bool,
    notes: Vec<Note>,
}

impl Default for Rules {
    /// Beta 1.7.3: a world with no rules.
    fn default() -> Self {
        Self {
            mechanics: Mechanics::default(),
            worldgen: WorldGen::shared(),
            mobs: Mobs::default(),
            knows_late: false,
            notes: Vec::new(),
        }
    }
}

impl Rules {
    /// The default, for where rules are only read.
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<Rules> = OnceLock::new();
        SHARED.get_or_init(Self::default)
    }

    /// A server's world: Beta 1.7.3's rules, with Alpha's movement, mining and crafting where
    /// `Version::alpha_rules` says the server has them. Nothing else of a server's is ours
    /// to choose.
    pub fn for_server(version: crate::protocol::Version) -> Self {
        let mut rules = Self::default();
        if version.alpha_rules() {
            rules.mechanics.movement = Style::Alpha;
            rules.mechanics.mining = Style::Alpha;
            rules.mechanics.crafting = Style::Alpha;
        }
        rules
    }

    /// The rules `set` comes to. See `resolve_values`.
    pub fn resolve(set: &RuleSet) -> Result<Self> {
        let resolved = resolve_values(set)?;
        let values = Reader(&resolved.values);
        let worldgen = WorldGen::read(&values)?;
        Ok(Self {
            mechanics: Mechanics::read(&values)?,
            // The default's own, where it is the default: far land tells by the pointer first.
            worldgen: if worldgen.is_default() {
                WorldGen::shared()
            } else {
                Arc::new(worldgen)
            },
            mobs: Mobs::read(&values)?,
            knows_late: needs_late(&resolved.values)
                || (set.worldgen.as_ref()).is_some_and(|pins| pins.contains_key(KNOWS_LATE)),
            notes: resolved.notes,
        })
    }

    /// These rules take the place of `before` in a world that is open: what it knew it knows.
    pub fn keep_late(&mut self, before: &Self) {
        self.knows_late |= before.knows_late;
    }

    /// The blocks and items of `late` the world has: `None` for a world that knows none.
    pub fn late(&self) -> Option<crate::late::Groups> {
        self.knows_late.then_some(self.mechanics.late)
    }

    /// What the rule set asked for and did not get: each value Oxide can't do, and what
    /// was used in its place.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }
}
