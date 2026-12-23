//! Numeric vanilla data extracted by executing a SHA-1 checked Beta 1.7.3 client.
use crate::geometry::BoundingBox;
use serde_json::Value;
use std::{collections::BTreeMap, sync::OnceLock};
#[derive(Debug)]
pub struct Block {
    pub hardness: f32,
    /// blockResistance; explosions see a fifth of it.
    pub resistance: f32,
    pub harvest_by_hand: bool,
    pub opaque: bool,
    pub solid: bool,
    pub bounds: [BoundingBox; 16],
    pub pickable: [bool; 16],
    pub textures: [[i16; 6]; 16],
    pub sound: String,
    pub volume: f32,
    pub pitch: f32,
}
struct Registry {
    blocks: Vec<Option<Block>>,
    smelting: BTreeMap<u16, crate::inventory::ItemStack>,
    /// FurnaceRecipes.getSmeltingList in its own iteration order.
    smelting_list: Vec<(u16, crate::inventory::ItemStack)>,
    max_damage: BTreeMap<u16, u16>,
    max_stack: BTreeMap<u16, u8>,
    tools: BTreeMap<(u16, u8), (f32, bool)>,
}
fn registry() -> &'static Registry {
    static DATA: OnceLock<Registry> = OnceLock::new();
    DATA.get_or_init(|| {
        let data: Value =
            serde_json::from_str(include_str!("../../../../data/beta-reference.json"))
                .expect("checked-in Beta data");
        let mut r = Registry {
            blocks: (0..256).map(|_| None).collect(),
            smelting: BTreeMap::new(),
            smelting_list: Vec::new(),
            max_damage: BTreeMap::new(),
            max_stack: BTreeMap::new(),
            tools: BTreeMap::new(),
        };
        for b in data["blocks"].as_array().unwrap() {
            let f = |key: &str| b[key].as_f64().unwrap() as f32;
            let bounds = std::array::from_fn(|m| {
                let a = &b["bounds"][m];
                BoundingBox::new(
                    a[0].as_f64().unwrap(),
                    a[1].as_f64().unwrap(),
                    a[2].as_f64().unwrap(),
                    a[3].as_f64().unwrap(),
                    a[4].as_f64().unwrap(),
                    a[5].as_f64().unwrap(),
                )
            });
            r.blocks[b["id"].as_u64().unwrap() as usize] = Some(Block {
                hardness: f("hardness"),
                resistance: f("resistance"),
                harvest_by_hand: b["harvest_by_hand"].as_bool().unwrap(),
                opaque: b["opaque"].as_bool().unwrap(),
                solid: b["solid"].as_bool().unwrap(),
                bounds,
                pickable: std::array::from_fn(|m| b["pickable"][m].as_bool().unwrap()),
                textures: std::array::from_fn(|m| {
                    std::array::from_fn(|f| b["textures"][m][f].as_i64().unwrap_or(1) as i16)
                }),
                sound: b["sound"].as_str().unwrap().into(),
                volume: f("sound_volume"),
                pitch: f("sound_pitch"),
            });
        }
        // GrassBlockRenderFix: Beta's BlockGrass leaves getBlockTextureFromSide at
        // its side tile, so its digging particles (side 0) show grass sides. The
        // fix returns dirt below and the grass top above, keeping the side tile.
        if let Some(grass) = &mut r.blocks[usize::from(crate::block::GRASS)] {
            grass.textures = [[2, 0, 3, 3, 3, 3]; 16];
        }
        for i in data["items"].as_array().unwrap() {
            r.max_stack.insert(
                i["id"].as_u64().unwrap() as u16,
                i["max_stack"].as_u64().unwrap() as u8,
            );
            r.max_damage.insert(
                i["id"].as_u64().unwrap() as u16,
                i["max_damage"].as_u64().unwrap() as u16,
            );
        }
        for s in data["smelting"].as_array().unwrap() {
            let out = &s["output"];
            let input = s["input"].as_u64().unwrap() as u16;
            let output = crate::inventory::ItemStack {
                id: out["id"].as_u64().unwrap() as u16,
                count: out["count"].as_u64().unwrap() as u8,
                damage: out["damage"].as_u64().unwrap() as u16,
                enchants: Default::default(),
            };
            r.smelting.insert(input, output);
            r.smelting_list.push((input, output));
        }
        for t in data["tools"].as_array().unwrap() {
            for b in t["blocks"].as_array().unwrap() {
                r.tools.insert(
                    (
                        t["id"].as_u64().unwrap() as u16,
                        b["block"].as_u64().unwrap() as u8,
                    ),
                    (
                        b["speed"].as_f64().unwrap() as f32,
                        b["harvest"].as_bool().unwrap(),
                    ),
                );
            }
        }
        r
    })
}
/// A block by its id: one of Beta's, or one a mod added.
pub fn block(id: u8) -> Option<&'static Block> {
    registry().blocks[id as usize]
        .as_ref()
        .or_else(|| crate::content::block(id))
}
/// How fast one of Beta's tools digs one of Beta's blocks, and whether it harvests it.
pub fn beta_tool(tool: u16, id: u8) -> Option<(f32, bool)> {
    registry().tools.get(&(tool, id)).copied()
}
/// The same for any tool and block, a mod's among them.
fn tool_on(tool: u16, id: u8) -> Option<(f32, bool)> {
    beta_tool(tool, id).or_else(|| crate::content::tool(tool, id))
}
/// FurnaceRecipes.getSmeltingResult.
pub fn smelted(input: u16) -> Option<crate::inventory::ItemStack> {
    (registry().smelting.get(&input).copied()).or_else(|| crate::content::smelted(input))
}
/// Every furnace recipe as an input ID and its result, in FurnaceRecipes' map order.
pub fn smelting_list() -> &'static [(u16, crate::inventory::ItemStack)] {
    &registry().smelting_list
}
/// Whether food stacks as Beta 1.8's does, in the singleplayer world that is open
/// (`mechanics.food_stacking`). No server's world, and no world of Beta 1.7.3's rules, has it.
static FOOD_STACKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set as a singleplayer world opens, by its rules, and unset when there is none.
pub fn set_food_stacking(stacks: bool) {
    FOOD_STACKS.store(stacks, std::sync::atomic::Ordering::Relaxed);
}

/// Whether armour and bows wear as Release 1.0's do, in the singleplayer world that is open
/// (`mechanics.durability`). Never on a server. Each test has its own, on its own thread:
/// others beside it ask what Beta 1.7.3's armour lasts.
#[cfg(not(test))]
static LATE_WEAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    static LATE_WEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Set as a singleplayer world opens, by its rules, and unset when there is none.
pub fn set_late_wear(late: bool) {
    #[cfg(not(test))]
    LATE_WEAR.store(late, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    LATE_WEAR.set(late);
}

pub fn late_wear() -> bool {
    #[cfg(not(test))]
    return LATE_WEAR.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    return LATE_WEAR.get();
}

pub fn max_stack(id: u16) -> u8 {
    // Item.maxStackSize of Beta 1.8, which ItemFood leaves at 64; ItemSoup keeps its 1.
    if matches!(id, 260 | 297 | 319 | 320 | 322 | 349 | 350 | 357)
        && FOOD_STACKS.load(std::sync::atomic::Ordering::Relaxed)
    {
        return 64;
    }
    (registry().max_stack.get(&id).copied())
        .or_else(|| crate::content::item(id).map(|item| item.max_stack))
        .unwrap_or(64)
}
pub fn max_damage(id: u16) -> u16 {
    if late_wear()
        && let Some(uses) = crate::late::durability(id)
    {
        return uses;
    }
    (registry().max_damage.get(&id).copied())
        .or_else(|| crate::content::item(id).map(|item| item.max_damage))
        .unwrap_or(0)
}
/// Block.getExplosionResistance.
pub fn explosion_resistance(id: u8) -> f32 {
    block(id).map_or(0., |b| b.resistance / 5.)
}
pub fn harvest(tool: u16, id: u8) -> bool {
    block(id).is_some_and(|b| b.harvest_by_hand || tool_on(tool, id).is_some_and(|t| t.1))
}
pub fn strength(tool: u16, id: u8, in_water: bool, on_ground: bool) -> f32 {
    strength_with(tool, id, in_water, on_ground, 0.)
}
/// `strength`, with what efficiency adds to a tool that can harvest the block
/// (`enchanting::efficiency`).
pub fn strength_with(tool: u16, id: u8, in_water: bool, on_ground: bool, more: f32) -> f32 {
    let Some(b) = block(id) else {
        return 0.;
    };
    if b.hardness < 0. {
        return 0.;
    }
    if !harvest(tool, id) {
        return 1. / b.hardness / 100.;
    }
    let mut speed = tool_on(tool, id).map_or(1., |t| t.0) + more;
    if in_water {
        speed /= 5.;
    }
    if !on_ground {
        speed /= 5.;
    }
    speed / b.hardness / 30.
}

#[cfg(test)]
mod tests;
