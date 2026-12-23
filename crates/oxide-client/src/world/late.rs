//! What came after Beta 1.7.3: the blocks and items of Beta 1.8 and Release 1.0, for worlds
//! whose rules have them.
//!
//! They are a layer of `content`, under the mods' own: `data/late-content.json` holds what
//! the game's own classes say of them (`scripts/DumpLateContent.java`), and `content` makes
//! blocks, items and recipes of it as it does of a mod's. What they *do* beyond that (a gate
//! that opens, a stem that grows) is in the simulation, by the ids here.
//!
//! The layer is in place only while such a world is open (`open`). A world of Beta 1.7.3 and
//! a server's world never have it, so an id from 97 on means there what it always did. Which
//! of the things can be come by is the rules' (`Group`): one that is off keeps its blocks,
//! which a world may hold, and loses its recipes, its drops and its place in the lists.
//!
//! The ids are Release 1.0's own, which the mod API also gives to mods (97 to 255, 360 on). A
//! mod that takes one of them and a world that needs it can't be had at once, and nothing is
//! guessed: such a world is not opened (`conflict`), and says which ids are the trouble.
use crate::{
    assets::late_textures::{ITEM_PAGE, TERRAIN_PAGE},
    content::{BlockKind, Content, Drop, Fixed, ItemKind, Recipe, Shape},
    geometry::BoundingBox,
    inventory::ItemStack,
};
use serde_json::Value;
use std::{collections::BTreeMap, sync::OnceLock};

// Every id is named, whether anything asks for it by name yet or not.
#[allow(dead_code)]
mod ids {
    pub const SILVERFISH_STONE: u8 = 97;
    pub const STONE_BRICK: u8 = 98;
    pub const BROWN_CAP: u8 = 99;
    pub const RED_CAP: u8 = 100;
    pub const IRON_BARS: u8 = 101;
    pub const GLASS_PANE: u8 = 102;
    pub const MELON_BLOCK: u8 = 103;
    pub const PUMPKIN_STEM: u8 = 104;
    pub const MELON_STEM: u8 = 105;
    pub const VINE: u8 = 106;
    pub const FENCE_GATE: u8 = 107;
    pub const BRICK_STAIR: u8 = 108;
    pub const STONE_BRICK_STAIR: u8 = 109;
    pub const MYCELIUM: u8 = 110;
    pub const LILY_PAD: u8 = 111;
    pub const NETHER_BRICK: u8 = 112;
    pub const NETHER_FENCE: u8 = 113;
    pub const NETHER_BRICK_STAIR: u8 = 114;
    pub const NETHER_WART: u8 = 115;
    pub const ENCHANTMENT_TABLE: u8 = 116;
    pub const BREWING_STAND: u8 = 117;
    pub const CAULDRON: u8 = 118;
    pub const END_PORTAL: u8 = 119;
    pub const END_PORTAL_FRAME: u8 = 120;
    pub const END_STONE: u8 = 121;
    pub const DRAGON_EGG: u8 = 122;

    pub const MELON: u16 = 360;
    pub const PUMPKIN_SEEDS: u16 = 361;
    pub const MELON_SEEDS: u16 = 362;
    pub const RAW_BEEF: u16 = 363;
    pub const STEAK: u16 = 364;
    pub const RAW_CHICKEN: u16 = 365;
    pub const COOKED_CHICKEN: u16 = 366;
    pub const ROTTEN_FLESH: u16 = 367;
    pub const ENDER_PEARL: u16 = 368;
    pub const BLAZE_ROD: u16 = 369;
    pub const GHAST_TEAR: u16 = 370;
    pub const GOLD_NUGGET: u16 = 371;
    pub const NETHER_WART_ITEM: u16 = 372;
    pub const POTION: u16 = 373;
    pub const GLASS_BOTTLE: u16 = 374;
    pub const SPIDER_EYE: u16 = 375;
    pub const FERMENTED_SPIDER_EYE: u16 = 376;
    pub const BLAZE_POWDER: u16 = 377;
    pub const MAGMA_CREAM: u16 = 378;
    pub const BREWING_STAND_ITEM: u16 = 379;
    pub const CAULDRON_ITEM: u16 = 380;
    pub const EYE_OF_ENDER: u16 = 381;
    pub const GLISTERING_MELON: u16 = 382;
    /// The records Beta has no item for, "blocks" to "11".
    pub const RECORDS: std::ops::RangeInclusive<u16> = 2258..=2266;
}
pub use ids::*;

macro_rules! groups {
    ($($(#[$about:meta])* $name:ident = $key:literal),+ $(,)?) => {
        /// A set of these things that one rule gives. The key is the rule's in the catalog.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Group { $($(#[$about])* $name),+ }
        impl Group {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];
            pub fn key(self) -> &'static str {
                match self { $(Self::$name => $key),+ }
            }
        }
    };
}
groups! {
    StoneBricks = "content.stone_bricks",
    BrickStairs = "content.brick_stairs",
    /// Glass panes and iron bars.
    Panes = "content.panes",
    FenceGates = "content.fence_gates",
    /// Melons, and pumpkins grown from seed.
    Melons = "content.melons",
    HugeMushrooms = "content.huge_mushrooms",
    Vines = "content.vines",
    LilyPads = "content.lily_pads",
    Mycelium = "content.mycelium",
    /// Beef, chicken and rotten flesh, and the animals and zombies that leave them.
    Meats = "content.meats",
    NetherBrick = "content.nether_brick",
    NetherWart = "content.nether_wart",
    /// What monsters leave for brewing: blaze rods, ghast tears, nuggets, eyes, cream.
    MonsterItems = "content.monster_items",
    /// Ender pearls and eyes of ender.
    EnderItems = "content.ender_items",
    EndBlocks = "content.end_blocks",
    Records = "content.records",
    /// Coal, redstone, lapis and diamond smelted from their ores.
    OreSmelting = "content.ore_smelting",
    StewAnyOrder = "content.stew_any_order",
    Enchanting = "mechanics.enchanting",
    Brewing = "mechanics.brewing",
}

/// The groups a world's rules have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Groups(u32);

impl Groups {
    pub fn has(self, group: Group) -> bool {
        self.0 & 1 << group as u32 != 0
    }
    pub fn with(self, group: Group) -> Self {
        Self(self.0 | 1 << group as u32)
    }
    #[cfg(test)]
    pub fn all() -> Self {
        (Group::ALL.iter()).fold(Self::default(), |groups, group| groups.with(*group))
    }
}

struct Data {
    /// Everything, with no rule asked.
    content: Content,
    groups: BTreeMap<u16, Group>,
    recipes: Vec<(Recipe, Groups)>,
    smelting: Vec<(u16, ItemStack, Groups)>,
    fire: BTreeMap<u8, (i32, i32)>,
    durability: BTreeMap<u16, u16>,
    foods: BTreeMap<u16, Food>,
}

/// ItemFood's numbers of Release 1.0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Food {
    pub heal: i32,
    pub saturation: f32,
    pub meat: bool,
}

fn number(value: &Value) -> f64 {
    value.as_f64().expect("a number in late-content.json")
}

fn stack(value: &Value) -> ItemStack {
    ItemStack {
        id: number(&value[0]) as u16,
        count: number(&value[1]) as u8,
        damage: number(&value[2]) as u16,
        enchants: Default::default(),
    }
}

fn array(value: &Value) -> &[Value] {
    value.as_array().expect("a list in late-content.json")
}

fn text(value: &Value) -> String {
    value.as_str().expect("a name in late-content.json").into()
}

fn group(value: &Value) -> Group {
    let key = value.as_str().expect("a group in late-content.json");
    (Group::ALL.iter().copied())
        .find(|group| group.key() == key)
        .unwrap_or_else(|| panic!("{key} is no group"))
}

fn groups(value: &Value) -> Groups {
    (array(value).iter()).fold(Groups::default(), |all, one| all.with(group(one)))
}

fn block_kind(id: u8, b: &Value) -> BlockKind {
    let flag = |key: &str| b[key].as_bool().expect("a flag");
    let (low, high) = (array(&b["min"]), array(&b["max"]));
    let bounds = BoundingBox::new(
        number(&low[0]),
        number(&low[1]),
        number(&low[2]),
        number(&high[0]),
        number(&high[1]),
        number(&high[2]),
    );
    let mut drops = Vec::new();
    for (metadata, drop) in array(&b["drops"]).iter().enumerate() {
        let [item, least, most, damage] = std::array::from_fn(|at| number(&drop[at]) as i32);
        drops.push(Drop {
            metadata: Some(metadata as u8),
            item: item.max(0) as u16,
            count: (least as u8, most as u8),
            damage: Some(damage as u16),
        });
    }
    BlockKind {
        name: text(&b["name"]),
        names: match id {
            STONE_BRICK => vec![
                (0, "Stone Bricks".into()),
                (1, "Mossy Stone Bricks".into()),
                (2, "Cracked Stone Bricks".into()),
            ],
            _ => Vec::new(),
        },
        subtypes: id == STONE_BRICK,
        shape: match id {
            NETHER_WART | PUMPKIN_STEM | MELON_STEM => Shape::Cross,
            _ if flag("opaque") => Shape::Cube,
            _ => Shape::Cutout,
        },
        solid: flag("solid"),
        hardness: number(&b["hardness"]) as f32,
        resistance: number(&b["resistance"]) as f32,
        sound: text(&b["sound"]),
        tiles: std::array::from_fn(|metadata| {
            std::array::from_fn(|face| {
                let tile = number(&b["tiles"][metadata][face]);
                TERRAIN_PAGE + (tile.max(0.) as u16).min(255)
            })
        }),
        colors: std::array::from_fn(|metadata| crate::late_blocks::color(id, metadata as u8)),
        item_shape: crate::late_blocks::item_shape(id),
        opacity: number(&b["opacity"]) as u8,
        emission: number(&b["light"]) as u8,
        drops,
        needs_tool: !flag("by_hand"),
        slipperiness: number(&b["slip"]) as f32,
        stands_on: match id {
            PUMPKIN_STEM | MELON_STEM => vec![crate::block::FARMLAND],
            NETHER_WART => vec![crate::block::SOULSAND],
            _ => Vec::new(),
        },
        fixed: Some(Fixed {
            opaque: flag("opaque"),
            bounds,
            volume: number(&b["volume"]) as f32,
            pitch: number(&b["pitch"]) as f32,
        }),
        ..BlockKind::default()
    }
}

fn item_kind(id: u16, i: &Value) -> ItemKind {
    ItemKind {
        name: text(&i["name"]),
        subtypes: i["subtypes"].as_bool() == Some(true),
        icon: ITEM_PAGE + number(&i["icon"]) as u16,
        atlas: true,
        max_stack: number(&i["max_stack"]) as u8,
        max_damage: number(&i["max_damage"]) as u16,
        food: i.get("heal").map(|heal| number(heal) as i16),
        places: match id {
            PUMPKIN_SEEDS => Some((PUMPKIN_STEM, 0)),
            MELON_SEEDS => Some((MELON_STEM, 0)),
            NETHER_WART_ITEM => Some((NETHER_WART, 0)),
            BREWING_STAND_ITEM => Some((BREWING_STAND, 0)),
            CAULDRON_ITEM => Some((CAULDRON, 0)),
            _ => None,
        },
        // TileEntityFurnace.getItemBurnTime.
        fuel: (id == BLAZE_ROD).then_some(2400),
        handheld: i["full3d"].as_bool() == Some(true) || id == BLAZE_ROD,
        ..ItemKind::default()
    }
}

fn read() -> Data {
    let root: Value =
        serde_json::from_str(include_str!("../../../../data/late-content.json")).expect("JSON");
    let mut content = Content::default();
    let mut of = BTreeMap::new();
    let mut foods = BTreeMap::new();
    for b in array(&root["blocks"]) {
        let id = number(&b["id"]) as u8;
        content.blocks.insert(id, block_kind(id, b));
        of.insert(u16::from(id), group(&b["group"]));
    }
    for i in array(&root["items"]) {
        let id = number(&i["id"]) as u16;
        content.items.insert(id, item_kind(id, i));
        of.insert(id, group(&i["group"]));
        if let Some(heal) = i.get("heal") {
            let food = Food {
                heal: number(heal) as i32,
                saturation: number(&i["saturation"]) as f32,
                meat: i["meat"].as_bool() == Some(true),
            };
            foods.insert(id, food);
        }
    }
    content.tools = (array(&root["tools"]).iter())
        .map(|t| {
            let harvests = t[3].as_bool() == Some(true);
            let key = (number(&t[0]) as u16, number(&t[1]) as u8);
            (key, (number(&t[2]) as f32, harvests))
        })
        .collect();
    let recipes = (array(&root["recipes"]).iter())
        .map(|r| {
            let recipe = Recipe {
                width: number(&r["w"]) as usize,
                height: number(&r["h"]) as usize,
                ingredients: (array(&r["in"]).iter())
                    .map(|cell| {
                        (!cell.is_null())
                            .then(|| (number(&cell[0]) as u16, number(&cell[2]) as i32))
                    })
                    .collect(),
                output: stack(&r["out"]),
            };
            (recipe, groups(&r["groups"]))
        })
        .collect();
    let smelting = (array(&root["smelting"]).iter())
        .map(|s| {
            (
                number(&s["in"]) as u16,
                stack(&s["out"]),
                groups(&s["groups"]),
            )
        })
        .collect();
    let fire = (array(&root["fire"]).iter())
        .map(|f| {
            (
                number(&f[0]) as u8,
                (number(&f[1]) as i32, number(&f[2]) as i32),
            )
        })
        .collect();
    let durability = (array(&root["durability"]).iter())
        .map(|d| (number(&d[0]) as u16, number(&d[1]) as u16))
        .collect();
    Data {
        content,
        groups: of,
        recipes,
        smelting,
        fire,
        durability,
        foods,
    }
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(read)
}

/// The group a block or an item is of; `None` for Beta's and the mods'.
pub fn group_of(id: u16) -> Option<Group> {
    data().groups.get(&id).copied()
}

/// BlockFire's chanceToEncourageFire and abilityToCatchFire of one of the blocks here.
pub fn burns(id: u8) -> Option<(i32, i32)> {
    data().fire.get(&id).copied()
}

/// What Release 1.0 made of a Beta item's durability (its armour and bow).
pub fn durability(id: u16) -> Option<u16> {
    data().durability.get(&id).copied()
}

pub fn food(id: u16) -> Option<Food> {
    data().foods.get(&id).copied()
}

/// The layer for a world with these groups. Everything is known; what no group gives is
/// `hidden`, and no recipe makes it.
fn layer(on: Groups) -> Content {
    let data = data();
    let mut content = data.content.clone();
    let given = |needs: Groups| needs.0 & on.0 == needs.0;
    content.hidden = (data.groups.iter())
        .filter(|(_, group)| !on.has(**group))
        .map(|(&id, _)| id)
        .collect();
    // Blocks that are never an item: a silverfish's stone, stems, the plant of the wart, the
    // blocks of the stand and the cauldron, whose items are others, and the portal.
    content.hidden.extend(
        [
            SILVERFISH_STONE,
            PUMPKIN_STEM,
            MELON_STEM,
            NETHER_WART,
            BREWING_STAND,
            CAULDRON,
            END_PORTAL,
        ]
        .map(u16::from),
    );
    content.recipes = (data.recipes.iter())
        .filter(|(_, needs)| given(*needs))
        .map(|(recipe, _)| recipe.clone())
        .collect();
    content.smelting = (data.smelting.iter())
        .filter(|(.., needs)| given(*needs))
        .map(|(input, output, _)| (*input, *output))
        .collect();
    content
}

/// The layer goes in, or changes, or goes out (`None`) for the singleplayer world that is
/// open: `Rules::late` of it.
pub fn open(groups: Option<Groups>) {
    crate::content::set_native(groups.map(layer));
}

/// Whether the world that is open has these blocks and items at all.
pub fn known() -> bool {
    crate::content::has_native()
}

/// Whether a block is one of these, in a world that has them. A mod's block never is.
pub fn is(id: u8, wanted: u8) -> bool {
    id == wanted && known()
}

/// Whether a block is one of these' stairs, which are lit as Beta's are, by the brightest
/// block beside them (Block.useNeighborBrightness).
pub fn stair(id: u8) -> bool {
    matches!(id, BRICK_STAIR | STONE_BRICK_STAIR | NETHER_BRICK_STAIR) && one(id)
}

/// Whether a block is any of these, in a world that has them.
pub fn one(id: u8) -> bool {
    id >= SILVERFISH_STONE && crate::content::kind(id).is_some_and(|kind| kind.fixed.is_some())
}

/// The kinds of slab the world's rules let be made beside Beta's four: brick (4) and stone
/// brick (5).
pub fn slabs() -> impl Iterator<Item = u16> {
    let made = (crate::content::current().filter(|_| known()).into_iter())
        .flat_map(|content| &content.recipes)
        .map(|recipe| recipe.output);
    let mut kinds: Vec<u16> = made
        .filter(|made| made.id == u16::from(crate::block::SLAB) && made.damage > 3)
        .map(|made| made.damage)
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds.into_iter()
}

/// What a mod has taken that a world with these things needs, in words; `None` if nothing.
pub fn conflict() -> Option<String> {
    let taken = crate::content::mods_ids(|id| data().groups.contains_key(&id));
    if taken.is_empty() {
        return None;
    }
    let list: Vec<String> = (taken.iter())
        .map(|(id, owner)| match owner {
            Some(owner) => format!("{id} ({owner})"),
            None => id.to_string(),
        })
        .collect();
    Some(format!(
        "This world has blocks and items of Beta 1.8 and Release 1.0, and a mod has taken the \
         numbers of some of them: {}. Turn that mod off, or the world's newer blocks and items.",
        list.join(", ")
    ))
}

/// Holds the layer in place for a test, as `content::Installing` holds a mod's content.
#[cfg(test)]
pub struct Opened(#[allow(dead_code)] crate::content::Installing);

#[cfg(test)]
impl Opened {
    pub fn new(groups: Groups) -> Self {
        let held = crate::content::Installing::new(Content::default());
        open(Some(groups));
        Self(held)
    }
}

#[cfg(test)]
mod tests;
