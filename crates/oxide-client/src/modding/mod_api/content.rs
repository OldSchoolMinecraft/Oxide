//! `oxide.blocks.add`, `oxide.items.add`, `oxide.recipes.add` and `oxide.dimensions.add`:
//! what a mod adds to the game's own lists. A script says what a thing is, once; the game
//! digs, drops, places, crafts, lights, draws and generates it as it does Beta's own, with
//! no script running while it does (`crate::content`, `crate::dimension`).

use mlua::{Lua, Table, Value};

use super::Context;
use crate::{
    content::{BlockKind, Drop, ItemKind, LiquidKind, Recipe, Shape, Tool, ToolKind, WorldOrder},
    dimension::{Dimension, Feature, Land, Placed, Tree},
    inventory::ItemStack,
    modding::mod_events::{
        MAX_BLOCKS, MAX_DIMENSIONS, MAX_ITEM_TILES, MAX_ITEMS, MAX_RECIPES, MAX_TILE_SIDE,
        ModCommand, TileSlot,
    },
};

/// What a mod asks of the world between two of the game's turns, at most.
pub(super) const MAX_WORLD_ORDERS: usize = 8192;

/// Asks something of a singleplayer world, for after the script returns. False on a server,
/// outside a world, or when the mod has asked too much since the game's last turn.
pub(super) fn order(context: &Context, mut order: WorldOrder) -> bool {
    let singleplayer = {
        let view = context.view.borrow();
        view.in_world && view.singleplayer
    };
    if !singleplayer {
        return false;
    }
    let mut state = context.state.borrow_mut();
    if let Some(owner) = order.owner_mut() {
        owner.clone_from(&state.id);
    }
    // In the game's turn the world is at hand, and it is done at once; counted all the same.
    if state.world_asked >= MAX_WORLD_ORDERS {
        return false;
    }
    state.world_asked += 1;
    if crate::modding::mod_live::lent() {
        drop(state);
        return crate::modding::mod_live::with(|world| world.order(order)).is_some();
    }
    if state.commands.len() < MAX_WORLD_ORDERS {
        state.commands.push(ModCommand::World(order));
        return true;
    }
    false
}

/// A script's number, whichever way Luau holds it.
fn num(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(*number),
        Value::Integer(number) => Some(*number as f64),
        _ => None,
    }
}

fn fail<T>(message: impl Into<String>) -> mlua::Result<T> {
    Err(mlua::Error::runtime(message.into()))
}

/// A whole number from `least` to `most`, or the error that `what` is one.
fn whole(value: f64, least: f64, most: f64, what: &str) -> mlua::Result<f64> {
    if value.fract() == 0. && (least..=most).contains(&value) {
        Ok(value)
    } else {
        fail(format!("{what} is a whole number from {least} to {most}"))
    }
}

fn number(table: &Table, key: &str, least: f64, most: f64) -> mlua::Result<Option<f64>> {
    match table.get::<Option<f64>>(key)? {
        None => Ok(None),
        Some(value) if value.is_finite() && (least..=most).contains(&value) => Ok(Some(value)),
        Some(_) => fail(format!("{key} is a number from {least} to {most}")),
    }
}

fn count(table: &Table, key: &str, least: f64, most: f64) -> mlua::Result<Option<f64>> {
    match table.get::<Option<f64>>(key)? {
        None => Ok(None),
        Some(value) => whole(value, least, most, key).map(Some),
    }
}

/// A block's `usable`: true for every metadata, or a list of those that are, as a mask.
fn usable_metadata(spec: &Table) -> mlua::Result<u16> {
    match spec.get::<Value>("usable")? {
        Value::Nil | Value::Boolean(false) => Ok(0),
        Value::Boolean(true) => Ok(u16::MAX),
        Value::Table(list) => list.sequence_values::<f64>().try_fold(0, |mask, value| {
            Ok(mask | 1 << whole(value?, 0., 15., "usable metadata")? as u16)
        }),
        _ => fail("usable is true or a list of metadata"),
    }
}

/// A new block's id: past Beta's own.
fn new_block(value: f64) -> mlua::Result<u8> {
    let first = f64::from(crate::content::FIRST_BLOCK);
    Ok(whole(value, first, 255., "a new block's id")? as u8)
}

/// The id of any block there is or is about to be.
fn any_block(value: f64, what: &str) -> mlua::Result<u8> {
    Ok(whole(value, 0., 255., what)? as u8)
}

/// A new item's id: past Beta's items, and not one of its two records.
fn new_item(value: f64) -> mlua::Result<u16> {
    let id = whole(value, 360., 31999., "a new item's id")? as u16;
    if (2256..=2257).contains(&id) {
        return fail("items 2256 and 2257 are Beta's records");
    }
    Ok(id)
}

/// A block and its metadata, from a number or `{ id, metadata }`.
fn placed(value: Value, what: &str) -> mlua::Result<Placed> {
    match value {
        Value::Number(_) | Value::Integer(_) => {
            let id = num(&value).unwrap_or(-1.);
            Ok((any_block(id, what)?, 0))
        }
        Value::Table(pair) => {
            let id = any_block(pair.raw_get::<f64>(1)?, what)?;
            let metadata = pair.raw_get::<Option<f64>>(2)?.unwrap_or(0.);
            Ok((id, whole(metadata, 0., 15., "a block's metadata")? as u8))
        }
        _ => fail(format!("{what} is a block's id, or {{ id, metadata }}")),
    }
}

/// An item and its damage, from a number or `{ id, damage }`; -1 for any damage where
/// `any` allows it.
fn ingredient(value: Value) -> mlua::Result<(u16, i32)> {
    match value {
        Value::Number(_) | Value::Integer(_) => {
            let id = num(&value).unwrap_or(-1.);
            Ok((whole(id, 1., 31999., "an item's id")? as u16, -1))
        }
        Value::Table(pair) => {
            let id = whole(pair.raw_get::<f64>(1)?, 1., 31999., "an item's id")? as u16;
            let damage = pair.raw_get::<Option<f64>>(2)?.unwrap_or(-1.);
            Ok((id, whole(damage, -1., 32767., "an item's damage")? as i32))
        }
        _ => fail("an ingredient is an item's id, or { id, damage }"),
    }
}

/// A stack, from a number, `{ id, count, damage }`, or a stack as `inventory.slots` gives
/// one (`{ id = .., count = .., damage = .. }`).
pub(super) fn stack(value: Value) -> mlua::Result<ItemStack> {
    if let Value::Table(parts) = &value
        && parts.raw_get::<Value>(1)?.is_nil()
        && let Some(id) = parts.raw_get::<Option<f64>>("id")?
    {
        let count = parts.raw_get::<Option<f64>>("count")?.unwrap_or(1.);
        let damage = parts.raw_get::<Option<f64>>("damage")?.unwrap_or(0.);
        return Ok(ItemStack {
            id: whole(id, 1., 31999., "an item's id")? as u16,
            count: whole(count, 1., 64., "how many")? as u8,
            damage: whole(damage, 0., 32767., "an item's damage")? as u16,
        });
    }
    match value {
        Value::Number(_) | Value::Integer(_) => {
            let id = num(&value).unwrap_or(-1.);
            Ok(ItemStack {
                id: whole(id, 1., 31999., "an item's id")? as u16,
                count: 1,
                damage: 0,
            })
        }
        Value::Table(parts) => {
            let id = whole(parts.raw_get::<f64>(1)?, 1., 31999., "an item's id")? as u16;
            let count = parts.raw_get::<Option<f64>>(2)?.unwrap_or(1.);
            let damage = parts.raw_get::<Option<f64>>(3)?.unwrap_or(0.);
            Ok(ItemStack {
                id,
                count: whole(count, 1., 64., "how many")? as u8,
                damage: whole(damage, 0., 32767., "an item's damage")? as u16,
            })
        }
        _ => fail("what is made is an item's id, or { id, count, damage }"),
    }
}

/// The faces of a block as a mod names them, each with its places in Beta's order of
/// faces: bottom, top, north, south, west, east.
const FACES: [(&str, &[usize]); 7] = [
    ("bottom", &[0]),
    ("top", &[1]),
    ("side", &[2, 3, 4, 5]),
    ("north", &[2]),
    ("south", &[3]),
    ("west", &[4]),
    ("east", &[5]),
];

fn tile(value: f64) -> mlua::Result<u16> {
    let most = f64::from(crate::assets::ATLAS_TILES - 1);
    Ok(whole(value, 0., most, "a tile")? as u16)
}

/// Lays the faces a table names over `faces`.
fn faces(named: &Table, faces: &mut [u16; 6]) -> mlua::Result<()> {
    for (name, places) in FACES {
        if let Some(given) = named.get::<Option<f64>>(name)? {
            let given = tile(given)?;
            for &place in places {
                faces[place] = given;
            }
        }
    }
    Ok(())
}

fn tiles(spec: &Table) -> mlua::Result<[[u16; 6]; 16]> {
    let every = spec.get::<Option<f64>>("tile")?.map(tile).transpose()?;
    let mut all = [[every.unwrap_or(1); 6]; 16];
    let Some(named) = spec.get::<Option<Table>>("tiles")? else {
        if every.is_none() {
            return fail("a block has a tile, or tiles by face");
        }
        return Ok(all);
    };
    let mut shared = all[0];
    faces(&named, &mut shared)?;
    all = [shared; 16];
    for pair in named.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let Some(metadata) = num(&key) else {
            continue;
        };
        let metadata = whole(metadata, 0., 15., "a block's metadata")? as usize;
        match value {
            Value::Table(own) => {
                if let Some(given) = own.get::<Option<f64>>("tile")? {
                    all[metadata] = [tile(given)?; 6];
                }
                faces(&own, &mut all[metadata])?;
            }
            other => {
                let given = num(&other).ok_or_else(|| {
                    mlua::Error::runtime("a metadata's tiles are a tile, or tiles by face")
                })?;
                all[metadata] = [tile(given)?; 6];
            }
        }
    }
    Ok(all)
}

/// A block's colour, for all of it (`color`) and by metadata (`colors`).
fn colors(spec: &Table) -> mlua::Result<[[f32; 3]; 16]> {
    let every = color(spec.get("color")?, "a block's colour")?;
    let mut all = [every.unwrap_or([1.; 3]); 16];
    if let Some(by_metadata) = spec.get::<Option<Table>>("colors")? {
        for pair in by_metadata.pairs::<f64, f64>() {
            let (metadata, given) = pair?;
            let metadata = whole(metadata, 0., 15., "a block's metadata")? as usize;
            if let Some(given) = color(Some(given), "a block's colour")? {
                all[metadata] = given;
            }
        }
    }
    Ok(all)
}

fn names<K: Copy>(
    spec: &Table,
    most: f64,
    key: impl Fn(f64) -> K,
) -> mlua::Result<Vec<(K, String)>> {
    let mut all = Vec::new();
    if let Some(named) = spec.get::<Option<Table>>("names")? {
        for pair in named.pairs::<f64, String>() {
            let (damage, name) = pair?;
            all.push((key(whole(damage, 0., most, "a name's damage")?), name));
        }
    }
    Ok(all)
}

fn one_drop(table: &Table) -> mlua::Result<Drop> {
    let item = count(table, "item", 0., 31999.)?.unwrap_or(0.) as u16;
    let count_of = match table.get::<Value>("count")? {
        Value::Nil => (1, 1),
        Value::Table(range) => {
            let least = whole(range.raw_get::<f64>(1)?, 0., 64., "a count")? as u8;
            let most = whole(range.raw_get::<f64>(2)?, 0., 64., "a count")? as u8;
            (least, most.max(least))
        }
        other => {
            let exact = num(&other).unwrap_or(-1.);
            let exact = whole(exact, 0., 64., "a count")? as u8;
            (exact, exact)
        }
    };
    Ok(Drop {
        metadata: count(table, "metadata", 0., 15.)?.map(|value| value as u8),
        item,
        count: count_of,
        damage: count(table, "damage", 0., 32767.)?.map(|value| value as u16),
    })
}

fn drops(spec: &Table) -> mlua::Result<Vec<Drop>> {
    Ok(match spec.get::<Value>("drops")? {
        Value::Nil => Vec::new(),
        // Nothing at all.
        Value::Boolean(false) => vec![Drop {
            metadata: None,
            item: 0,
            count: (0, 0),
            damage: None,
        }],
        Value::Table(table) => {
            if table.raw_len() == 0 {
                vec![one_drop(&table)?]
            } else {
                let mut all = Vec::new();
                for each in table.sequence_values::<Table>() {
                    all.push(one_drop(&each?)?);
                }
                all
            }
        }
        _ => return fail("drops is a table, a list of them, or false for nothing"),
    })
}

fn block(spec: &Table) -> mlua::Result<BlockKind> {
    let usual = BlockKind::default();
    let shape = match spec.get::<Option<String>>("shape")?.as_deref() {
        None | Some("cube") => Shape::Cube,
        Some("cutout") => Shape::Cutout,
        Some("clear") => Shape::Clear,
        Some("cross") => Shape::Cross,
        Some("torch") => Shape::Torch,
        Some("pane") => Shape::Pane,
        Some(other) => {
            return fail(format!(
                "\"{other}\" is no shape: cube, cutout, clear, cross, torch or pane"
            ));
        }
    };
    let sound = match spec.get::<Option<String>>("sound")?.as_deref() {
        None => usual.sound.clone(),
        Some(name @ ("stone" | "wood" | "gravel" | "grass" | "cloth" | "sand")) => {
            format!("step.{name}")
        }
        // Beta's glass steps as stone does.
        Some("glass") => "step.stone".into(),
        Some(other) => {
            return fail(format!(
                "\"{other}\" is no sound: stone, wood, gravel, grass, cloth, sand or glass"
            ));
        }
    };
    let tool = match spec.get::<Option<String>>("tool")? {
        None => None,
        Some(name) => {
            let Some(tool) = Tool::named(&name) else {
                return fail(format!(
                    "\"{name}\" is no tool: pickaxe, shovel, axe, sword or hoe"
                ));
            };
            Some((tool, count(spec, "level", 0., 3.)?.unwrap_or(0.) as u8))
        }
    };
    let mut stands_on = Vec::new();
    if let Some(list) = spec.get::<Option<Table>>("on")? {
        for id in list.sequence_values::<f64>() {
            stands_on.push(any_block(id?, "a block to stand on")?);
        }
    }
    let opaque = shape == Shape::Cube;
    Ok(BlockKind {
        name: spec.get::<Option<String>>("name")?.unwrap_or_default(),
        names: names(spec, 15., |damage| damage as u8)?,
        subtypes: spec.get::<Option<bool>>("subtypes")?.unwrap_or(false),
        shape,
        solid: (spec.get::<Option<bool>>("solid")?)
            .unwrap_or(!matches!(shape, Shape::Cross | Shape::Torch | Shape::Pane)),
        hardness: number(spec, "hardness", -1., 1000.)?.map_or(usual.hardness, |v| v as f32),
        resistance: (number(spec, "resistance", 0., 6_000_000.)?)
            .map_or(usual.resistance, |v| v as f32),
        sound,
        tiles: tiles(spec)?,
        colors: colors(spec)?,
        opacity: (count(spec, "opacity", 0., 255.)?)
            .map_or(if opaque { 255 } else { 0 }, |v| v as u8),
        emission: count(spec, "light", 0., 15.)?.map_or(0, |v| v as u8),
        drops: drops(spec)?,
        tool,
        needs_tool: spec.get::<Option<bool>>("needs_tool")?.unwrap_or(false),
        slipperiness: (number(spec, "slipperiness", 0.1, 1.2)?)
            .map_or(usual.slipperiness, |v| v as f32),
        stands_on,
        placed: count(spec, "placed", 0., 15.)?.map_or(0, |v| v as u8),
        fuel: count(spec, "fuel", 0., 32000.)?.map_or(0, |v| v as u16),
        ticks: spec.get::<Option<bool>>("ticks")?.unwrap_or(false),
        usable: usable_metadata(spec)?,
        lets_place: spec.get::<Option<bool>>("lets_place")?.unwrap_or(false),
        redstone: spec.get::<Option<bool>>("redstone")?.unwrap_or(false),
        item_shape: match spec.get::<Option<Table>>("item")? {
            Some(table) => super::blocks::item_shape(&table)?,
            None => crate::mesh::BlockShape::default(),
        },
    })
}

fn item(spec: &Table) -> mlua::Result<ItemKind> {
    let usual = ItemKind::default();
    let tool = match spec.get::<Option<Table>>("tool")? {
        None => None,
        Some(table) => {
            let name: String = table.get("kind")?;
            let Some(tool) = Tool::named(&name) else {
                return fail(format!(
                    "\"{name}\" is no tool: pickaxe, shovel, axe, sword or hoe"
                ));
            };
            Some(ToolKind {
                tool,
                speed: number(&table, "speed", 0.1, 100.)?.map_or(2., |v| v as f32),
                level: count(&table, "level", 0., 3.)?.unwrap_or(0.) as u8,
            })
        }
    };
    let places = match spec.get::<Value>("places")? {
        Value::Nil => None,
        value => Some(placed(value, "the block an item places")?),
    };
    // Its picture is a tile of the sheet of items (`icon`) or of the terrain atlas (`tile`).
    let sheet = spec.get::<Option<f64>>("icon")?;
    let terrain = spec.get::<Option<f64>>("tile")?;
    let (icon, atlas, by_damage) = match (sheet, terrain) {
        (Some(_), Some(_)) => return fail("an item has an icon or a tile, not both"),
        (Some(icon), None) => (icon, false, "icons"),
        (None, Some(tile)) => (tile, true, "tiles"),
        (None, None) => {
            return fail(
                "an item has an icon, a tile from oxide.assets.item_tile, or a tile of the terrain atlas",
            );
        }
    };
    let other = if atlas { "icons" } else { "tiles" };
    if spec.get::<Option<Table>>(other)?.is_some() {
        return fail(format!(
            "an item with `{by_damage}` by damage has no `{other}`"
        ));
    }
    let mut icons = Vec::new();
    if let Some(by_damage) = spec.get::<Option<Table>>(by_damage)? {
        for pair in by_damage.pairs::<f64, f64>() {
            let (damage, icon) = pair?;
            icons.push((
                whole(damage, 0., 32767., "an icon's damage")? as u16,
                tile(icon)?.into(),
            ));
        }
    }
    let armor = match spec.get::<Option<Table>>("armor")? {
        None => None,
        Some(armor) => {
            let slot = match armor.get::<Option<String>>("slot")?.as_deref() {
                Some("head") => 0,
                Some("chest") => 1,
                Some("legs") => 2,
                Some("feet") => 3,
                _ => return fail("armor.slot is head, chest, legs or feet"),
            };
            let like = match armor.get::<Option<String>>("like")?.as_deref() {
                Some("leather") => 0,
                Some("chain") => 1,
                None | Some("iron") => 2,
                Some("diamond") => 3,
                Some("gold") => 4,
                Some(_) => return fail("armor.like is leather, chain, iron, diamond or gold"),
            };
            Some(crate::content::ArmorKind {
                slot,
                points: count(&armor, "points", 0., 20.)?.unwrap_or([3., 8., 6., 3.][slot as usize])
                    as u8,
                like,
                color: color(armor.get::<Option<f64>>("color")?, "armor.color")?,
            })
        }
    };
    Ok(ItemKind {
        armor,
        name: spec.get::<Option<String>>("name")?.unwrap_or_default(),
        names: names(spec, 32767., |damage| damage as u16)?,
        subtypes: spec.get::<Option<bool>>("subtypes")?.unwrap_or(false),
        icon: tile(icon)?.into(),
        icons,
        atlas,
        max_stack: count(spec, "stack", 1., 64.)?.map_or(usual.max_stack, |v| v as u8),
        max_damage: count(spec, "durability", 0., 32000.)?.map_or(0, |v| v as u16),
        tool,
        attack: count(spec, "attack", 0., 1000.)?.map(|v| v as i16),
        food: count(spec, "food", 0., 20.)?.map(|v| v as i16),
        places,
        fuel: count(spec, "fuel", 0., 32000.)?.map(|v| v as u16),
        usable: spec.get::<Option<bool>>("usable")?.unwrap_or(false),
        handheld: (spec.get::<Option<bool>>("handheld")?).unwrap_or(tool.is_some()),
        shape: match spec.get::<Option<Table>>("shape")? {
            None => crate::mesh::BlockShape::default(),
            Some(table) => {
                let shape = super::blocks::item_shape(&table)?;
                // A face left out is drawn with the item's own tile: only a tile of the
                // terrain atlas can be.
                let bare = (shape.boxes.iter())
                    .chain(shape.states.values().flatten())
                    .any(|part| part.tiles.contains(&None));
                if bare && !atlas {
                    return fail(
                        "an item's shape takes its faces' tiles from the terrain atlas: give it `tile`, or each box a tile",
                    );
                }
                shape
            }
        },
    })
}

/// What a recipe adds: something crafted, or something smelted.
enum Made {
    Crafted(Recipe),
    Smelted(u16, ItemStack),
}

fn recipe(spec: &Table) -> mlua::Result<Made> {
    let output = stack(spec.get::<Value>("output")?)?;
    if let Some(input) = count(spec, "smelt", 1., 31999.)? {
        return Ok(Made::Smelted(input as u16, output));
    }
    if let Some(list) = spec.get::<Option<Table>>("ingredients")? {
        let mut ingredients = Vec::new();
        for each in list.sequence_values::<Value>() {
            ingredients.push(Some(ingredient(each?)?));
        }
        if ingredients.is_empty() || ingredients.len() > 9 {
            return fail("a shapeless recipe has from 1 to 9 ingredients");
        }
        return Ok(Made::Crafted(Recipe {
            width: 0,
            height: 0,
            ingredients,
            output,
        }));
    }
    let Some(rows) = spec.get::<Option<Table>>("shape")? else {
        return fail("a recipe has a shape and a key, or ingredients, or smelt");
    };
    let key: Table = spec.get("key")?;
    let rows: Vec<String> = rows.sequence_values().collect::<mlua::Result<_>>()?;
    let width = rows.first().map_or(0, |row| row.chars().count());
    if !(1..=3).contains(&rows.len())
        || !(1..=3).contains(&width)
        || rows.iter().any(|row| row.chars().count() != width)
    {
        return fail("a recipe's shape is 1 to 3 rows of 1 to 3 letters, all as long");
    }
    let mut ingredients = Vec::new();
    for row in &rows {
        for letter in row.chars() {
            if letter == ' ' {
                ingredients.push(None);
                continue;
            }
            let of = key.get::<Value>(letter.to_string())?;
            if of.is_nil() {
                return fail(format!("the key has no \"{letter}\""));
            }
            ingredients.push(Some(ingredient(of)?));
        }
    }
    Ok(Made::Crafted(Recipe {
        width,
        height: rows.len(),
        ingredients,
        output,
    }))
}

fn color(value: Option<f64>, what: &str) -> mlua::Result<Option<[f32; 3]>> {
    match value {
        None => Ok(None),
        Some(value) => {
            let rgb = whole(value, 0., f64::from(0xFF_FFFF), what)? as u32;
            Ok(Some(crate::biome::rgb(rgb)))
        }
    }
}

fn feature(spec: &Table) -> mlua::Result<Feature> {
    let kind: String = spec.get("kind")?;
    let chance = count(spec, "chance", 1., 100_000.)?.unwrap_or(1.) as u32;
    let tries = count(spec, "count", 0., 256.)?.unwrap_or(1.) as u32;
    let liquid = || -> mlua::Result<u8> {
        let liquid = spec.get::<f64>("liquid")?;
        any_block(liquid, "a liquid")
    };
    Ok(match kind.as_str() {
        "lake" => Feature::Lake {
            liquid: liquid()?,
            chance,
        },
        "vein" => Feature::Vein {
            block: placed(spec.get("block")?, "a vein's block")?,
            size: count(spec, "size", 1., 64.)?.unwrap_or(8.) as i32,
            count: tries,
            below: count(spec, "below", 1., 128.)?.unwrap_or(128.) as u32,
        },
        "plants" => Feature::Plants {
            block: placed(spec.get("block")?, "a plant")?.0,
            count: tries,
            chance,
        },
        "cloud" => Feature::Cloud {
            block: placed(spec.get("block")?, "a cloud's block")?,
            size: count(spec, "size", 1., 128.)?.unwrap_or(8.) as u32,
            flat: spec.get::<Option<bool>>("flat")?.unwrap_or(false),
            chance,
            from: count(spec, "from", 0., 127.)?.unwrap_or(32.) as u32,
            span: count(spec, "span", 1., 128.)?.unwrap_or(64.) as u32,
        },
        "shelf" => Feature::Shelf {
            block: placed(spec.get("block")?, "a shelf's block")?.0,
            chance,
            below: count(spec, "below", 1., 128.)?.unwrap_or(48.) as u32,
        },
        "trees" => {
            let mut kinds = Vec::new();
            let list: Table = spec.get("kinds")?;
            for each in list.sequence_values::<Table>() {
                let each = each?;
                kinds.push((
                    Tree {
                        log: placed(each.get("log")?, "a tree's log")?,
                        leaves: placed(each.get("leaves")?, "a tree's leaves")?,
                        tall: each.get::<Option<bool>>("tall")?.unwrap_or(false),
                    },
                    count(&each, "weight", 1., 100_000.)?.unwrap_or(1.) as u32,
                ));
            }
            if kinds.is_empty() || kinds.len() > 16 {
                return fail("trees are of 1 to 16 kinds");
            }
            Feature::Trees {
                count: count(spec, "count", 0., 64.)?.unwrap_or(0.) as u32,
                kinds,
            }
        }
        "spring" => Feature::Spring {
            liquid: liquid()?,
            count: tries,
        },
        other => {
            return fail(format!(
                "\"{other}\" is no feature: lake, vein, plants, cloud, shelf, trees or spring"
            ));
        }
    })
}

fn dimension(spec: &Table) -> mlua::Result<Dimension> {
    let usual = Dimension::default();
    let land: Table = spec.get("land")?;
    let part = |key: &str| -> mlua::Result<u8> {
        let id = land.get::<f64>(key)?;
        any_block(id, "a block of the land")
    };
    let mut features = Vec::new();
    if let Some(list) = spec.get::<Option<Table>>("features")? {
        for each in list.sequence_values::<Table>() {
            features.push(feature(&each?)?);
        }
        if features.len() > 64 {
            return fail("a dimension has at most 64 features");
        }
    }
    let clouds = match spec.get::<Value>("clouds")? {
        Value::Nil => usual.clouds,
        Value::Boolean(false) => None,
        other => {
            let height = num(&other).unwrap_or(f64::NAN);
            if !(-64. ..=512.).contains(&height) {
                return fail("clouds is their height, from -64 to 512, or false for none");
            }
            Some(height as f32)
        }
    };
    let below = match spec.get::<Option<Table>>("below")? {
        None => None,
        Some(table) => {
            let to = table.get::<f64>("dimension")?;
            let to = whole(to, -128., 127., "the dimension below")? as i8;
            let height = number(&table, "y", 0., 256.)?.unwrap_or(127.);
            Some((to, height))
        }
    };
    Ok(Dimension {
        name: spec.get::<Option<String>>("name")?.unwrap_or_default(),
        land: Land {
            stone: part("stone")?,
            top: part("top")?,
            filler: part("filler")?,
        },
        features,
        sky: color(spec.get("sky")?, "the sky's colour")?,
        fog: color(spec.get("fog")?, "the fog's colour")?,
        time: count(spec, "time", 0., 23999.)?.map(|value| value as i64),
        clouds,
        weather: spec
            .get::<Option<bool>>("weather")?
            .unwrap_or(usual.weather),
        below,
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let blocks: Table = oxide.raw_get("blocks")?;
    let adding = context.clone();
    blocks.raw_set(
        "add",
        lua.create_function(move |_, (id, spec): (f64, Option<Table>)| {
            let id = new_block(id)?;
            let mut state = adding.state.borrow_mut();
            match spec {
                None => {
                    state.content_changed |= state.content.blocks.remove(&id).is_some();
                }
                Some(spec) => {
                    let kind = block(&spec)?;
                    if !state.content.blocks.contains_key(&id)
                        && state.content.blocks.len() >= MAX_BLOCKS
                    {
                        return fail(format!("a mod adds at most {MAX_BLOCKS} blocks"));
                    }
                    crate::content::claim(id);
                    state.content.blocks.insert(id, kind);
                    state.content_changed = true;
                }
            }
            Ok(())
        })?,
    )?;

    let items = lua.create_table()?;
    let adding = context.clone();
    items.raw_set(
        "add",
        lua.create_function(move |_, (id, spec): (f64, Option<Table>)| {
            let id = new_item(id)?;
            let mut state = adding.state.borrow_mut();
            match spec {
                None => {
                    state.content_changed |= state.content.items.remove(&id).is_some();
                }
                Some(spec) => {
                    let kind = item(&spec)?;
                    if !state.content.items.contains_key(&id)
                        && state.content.items.len() >= MAX_ITEMS
                    {
                        return fail(format!("a mod adds at most {MAX_ITEMS} items"));
                    }
                    state.content.items.insert(id, kind);
                    state.content_changed = true;
                }
            }
            Ok(())
        })?,
    )?;
    items.raw_set(
        "burn_time",
        lua.create_function(move |_, item: Value| {
            let burning = stack(item)?;
            Ok(crate::world_tiles::burn_time(Some(burning)))
        })?,
    )?;
    items.raw_set(
        "info",
        lua.create_function(|lua, item: Value| {
            let of = stack(item)?;
            item_info(lua, of.id, of.damage)
        })?,
    )?;
    items.raw_set(
        "find",
        lua.create_function(|lua, name: String| {
            let wanted = name.trim().to_lowercase();
            let found = lua.create_table()?;
            for &item in crate::item_browser::all_items() {
                let named = crate::item_names::name(item).unwrap_or("");
                if !wanted.is_empty() && named.trim().to_lowercase() == wanted {
                    found.raw_push(item_info(lua, item.id, item.damage)?)?;
                }
            }
            Ok(found)
        })?,
    )?;
    items.raw_set(
        "list",
        lua.create_function(|lua, of: Option<String>| {
            let listed = lua.create_table()?;
            for &item in crate::item_browser::all_items() {
                let owner = crate::content::owner(item.id);
                let shown = match of.as_deref() {
                    None => true,
                    Some("") => owner.is_none(),
                    Some(id) => owner == Some(id),
                };
                if shown {
                    listed.raw_push(item_info(lua, item.id, item.damage)?)?;
                }
            }
            Ok(listed)
        })?,
    )?;
    oxide.raw_set("items", items)?;

    let recipes = lua.create_table()?;
    let adding = context.clone();
    recipes.raw_set(
        "add",
        lua.create_function(move |_, spec: Table| {
            let made = recipe(&spec)?;
            let mut state = adding.state.borrow_mut();
            if state.content.recipes.len() + state.content.smelting.len() >= MAX_RECIPES {
                return fail(format!("a mod adds at most {MAX_RECIPES} recipes"));
            }
            match made {
                Made::Crafted(recipe) => state.content.recipes.push(recipe),
                Made::Smelted(input, output) => {
                    state.content.smelting.insert(input, output);
                }
            }
            state.content_changed = true;
            Ok(())
        })?,
    )?;
    let crafting = context.clone();
    recipes.raw_set(
        "craft",
        lua.create_function(move |lua, grid: Table| {
            let cells = grid.raw_get::<Option<f64>>("size")?;
            let size = match cells {
                Some(size) => whole(size, 1., 3., "a grid's size")? as usize,
                None => 3,
            };
            let mut stacks = vec![None; size * size];
            for (cell, slot) in stacks.iter_mut().enumerate() {
                *slot = match grid.raw_get::<Value>(cell + 1)? {
                    Value::Nil | Value::Boolean(false) => None,
                    value => Some(stack(value)?),
                };
            }
            for pair in grid.pairs::<Value, Value>() {
                let (key, _) = pair?;
                if let Some(at) = num(&key)
                    && (at < 1. || at > stacks.len() as f64)
                {
                    return fail(format!(
                        "a {size} by {size} grid has cells 1 to {}",
                        size * size
                    ));
                }
            }
            // Beta's recipes first, then the mod's own, then those of the mods the game has.
            let made = crate::crafting::result(&stacks, size).or_else(|| {
                let state = crafting.state.borrow();
                (state.content.recipes.iter())
                    .find(|recipe| recipe.matches(&stacks, size))
                    .map(|recipe| recipe.output)
            });
            made.map(|made| super::inventory::stack(lua, made))
                .transpose()
        })?,
    )?;
    recipes.raw_set(
        "smelt",
        lua.create_function(move |lua, item: Value| {
            let input = stack(item)?;
            crate::registry::smelted(input.id)
                .map(|made| super::inventory::stack(lua, made))
                .transpose()
        })?,
    )?;
    oxide.raw_set("recipes", recipes)?;

    let dimensions = lua.create_table()?;
    let adding = context.clone();
    dimensions.raw_set(
        "add",
        lua.create_function(move |_, (id, spec): (f64, Option<Table>)| {
            let id = whole(id, 1., 127., "a new dimension's number")? as i8;
            let mut state = adding.state.borrow_mut();
            match spec {
                None => {
                    state.content_changed |= state.content.dimensions.remove(&id).is_some();
                }
                Some(spec) => {
                    let made = dimension(&spec)?;
                    if !state.content.dimensions.contains_key(&id)
                        && state.content.dimensions.len() >= MAX_DIMENSIONS
                    {
                        return fail(format!("a mod adds at most {MAX_DIMENSIONS} dimensions"));
                    }
                    state.content.dimensions.insert(id, made);
                    state.content_changed = true;
                }
            }
            Ok(())
        })?,
    )?;
    oxide.raw_set("dimensions", dimensions)?;

    let liquids = lua.create_table()?;
    let adding = context.clone();
    liquids.raw_set(
        "add",
        lua.create_function(move |_, (id, spec): (f64, Option<Table>)| {
            let id = new_block(id)?;
            if id == u8::MAX {
                return fail("a liquid takes two blocks, its id and the next: 254 at most");
            }
            let mut state = adding.state.borrow_mut();
            match spec {
                None => {
                    let gone = state.content.liquids.remove(&id).is_some();
                    if gone {
                        state.content.blocks.remove(&id);
                        state.content.blocks.remove(&(id + 1));
                    }
                    state.content_changed |= gone;
                }
                Some(spec) => {
                    let (made, block) = liquid(&spec)?;
                    let new = [id, id + 1]
                        .iter()
                        .filter(|b| !state.content.blocks.contains_key(b))
                        .count();
                    if state.content.blocks.len() + new > MAX_BLOCKS {
                        return fail(format!("a mod adds at most {MAX_BLOCKS} blocks"));
                    }
                    for each in [id, id + 1] {
                        crate::content::claim(each);
                        state.content.blocks.insert(each, block.clone());
                    }
                    state.content.liquids.insert(id, made);
                    state.content_changed = true;
                }
            }
            Ok(())
        })?,
    )?;
    oxide.raw_set("liquids", liquids)?;

    let claiming = context.clone();
    let items: Table = oxide.raw_get("items")?;
    items.raw_set(
        "claim",
        lua.create_function(move |_, (item, on): (f64, Option<f64>)| {
            let item = whole(item, 1., 31999., "an item's id")? as u16;
            let on = on.map(|on| any_block(on, "a block")).transpose()?;
            let mut state = claiming.state.borrow_mut();
            if !state.content.claims.contains(&(item, on)) {
                if state.content.claims.len() >= 256 {
                    return fail("a mod takes at most 256 uses of items for its own");
                }
                state.content.claims.push((item, on));
                state.content_changed = true;
            }
            Ok(())
        })?,
    )?;

    let place = |x: f64, y: f64, z: f64| -> mlua::Result<[i32; 3]> {
        if ![x, y, z]
            .iter()
            .all(|value| value.is_finite() && value.abs() < 3.0e7)
        {
            return fail("a place is three numbers within the world");
        }
        Ok([x.floor() as i32, y.floor() as i32, z.floor() as i32])
    };
    let world: Table = oxide.raw_get("world")?;
    let setting = context.clone();
    world.raw_set(
        "set_block",
        lua.create_function(
            move |_, (x, y, z, id, metadata): (f64, f64, f64, f64, Option<f64>)| {
                let block = (
                    any_block(id, "a block's id")?,
                    whole(metadata.unwrap_or(0.), 0., 15., "a block's metadata")? as u8,
                );
                Ok(order(
                    &setting,
                    WorldOrder::SetBlock {
                        at: place(x, y, z)?,
                        block,
                    },
                ))
            },
        )?,
    )?;
    let filling = context.clone();
    world.raw_set(
        "fill",
        lua.create_function(
            move |_,
                  (x0, y0, z0, x1, y1, z1, id, metadata): (
                f64,
                f64,
                f64,
                f64,
                f64,
                f64,
                f64,
                Option<f64>,
            )| {
                let block = (
                    any_block(id, "a block's id")?,
                    whole(metadata.unwrap_or(0.), 0., 15., "a block's metadata")? as u8,
                );
                let (a, b) = (place(x0, y0, z0)?, place(x1, y1, z1)?);
                let from: [i32; 3] = std::array::from_fn(|axis| a[axis].min(b[axis]));
                let to: [i32; 3] = std::array::from_fn(|axis| a[axis].max(b[axis]));
                let cells: i64 = (0..3)
                    .map(|axis| i64::from(to[axis]) - i64::from(from[axis]) + 1)
                    .product();
                if cells > crate::content::MAX_FILL {
                    return fail(format!(
                        "a fill is at most {} blocks",
                        crate::content::MAX_FILL
                    ));
                }
                Ok(order(&filling, WorldOrder::Fill { from, to, block }))
            },
        )?,
    )?;
    let growing = context.clone();
    world.raw_set(
        "grow_tree",
        lua.create_function(move |_, (x, y, z, spec): (f64, f64, f64, Table)| {
            let tree = Tree {
                log: placed(spec.get("log")?, "a tree's log")?,
                leaves: placed(spec.get("leaves")?, "a tree's leaves")?,
                tall: spec.get::<Option<bool>>("tall")?.unwrap_or(false),
            };
            let on: Table = spec.get("soil")?;
            let top = any_block(on.raw_get::<f64>(1)?, "the soil a tree grows on")?;
            let filler = match on.raw_get::<Option<f64>>(2)? {
                Some(under) => any_block(under, "the soil a tree grows on")?,
                None => top,
            };
            let soil = Land {
                stone: filler,
                top,
                filler,
            };
            Ok(order(
                &growing,
                WorldOrder::Grow {
                    at: place(x, y, z)?,
                    tree,
                    soil,
                },
            ))
        })?,
    )?;
    let dropping = context.clone();
    world.raw_set(
        "drop",
        lua.create_function(
            move |_,
                  (x, y, z, item, motion, delay): (
                f64,
                f64,
                f64,
                Value,
                Option<Table>,
                Option<f64>,
            )| {
                if ![x, y, z]
                    .iter()
                    .all(|value| value.is_finite() && value.abs() < 3.0e7)
                {
                    return fail("a place is three numbers within the world");
                }
                let stack = stack(item)?;
                let motion = match motion {
                    Some(speed) => {
                        let mut out = [0.; 3];
                        for (n, axis) in out.iter_mut().enumerate() {
                            let value: f64 = speed.raw_get(n + 1)?;
                            if !value.is_finite() || value.abs() > 10. {
                                return fail(
                                    "a speed is three numbers of at most 10 blocks a tick",
                                );
                            }
                            *axis = value;
                        }
                        Some(out)
                    }
                    None => None,
                };
                let delay = match delay {
                    Some(ticks) => whole(ticks, 0., 32767., "a pickup delay in ticks")? as i32,
                    None => 10,
                };
                Ok(order(
                    &dropping,
                    WorldOrder::Drop {
                        at: [x, y, z],
                        stack,
                        motion,
                        delay,
                    },
                ))
            },
        )?,
    )?;
    let player: Table = oxide.raw_get("player")?;
    let travelling = context.clone();
    player.raw_set(
        "travel",
        lua.create_function(
            move |_, (to, x, y, z): (f64, Option<f64>, Option<f64>, Option<f64>)| {
                let to = whole(to, -128., 127., "a dimension's number")? as i8;
                let known = matches!(to, 0 | -1)
                    || travelling
                        .state
                        .borrow()
                        .content
                        .dimensions
                        .contains_key(&to)
                    || crate::content::dimension(to).is_some();
                if !known {
                    return Ok(false);
                }
                for value in [x, y, z].into_iter().flatten() {
                    if !value.is_finite() || value.abs() > 3.0e7 {
                        return fail("a place is numbers within the world");
                    }
                }
                Ok(order(&travelling, WorldOrder::Travel { to, x, y, z }))
            },
        )?,
    )?;
    let launching = context.clone();
    player.raw_set(
        "launch",
        lua.create_function(move |_, (x, y, z): (f64, f64, f64)| {
            if ![x, y, z]
                .iter()
                .all(|value| value.is_finite() && value.abs() <= 10.)
            {
                return fail("a speed is three numbers of at most 10 blocks a tick");
            }
            Ok(order(&launching, WorldOrder::Launch([x, y, z])))
        })?,
    )?;
    let inventory: Table = oxide.raw_get("inventory")?;
    let giving = context.clone();
    inventory.raw_set(
        "give",
        lua.create_function(move |_, item: Value| {
            Ok(order(&giving, WorldOrder::Give(stack(item)?)))
        })?,
    )?;
    let slotting = context.clone();
    inventory.raw_set(
        "set",
        lua.create_function(move |_, (slot, item): (f64, Value)| {
            let slot = whole(slot, 5., 44., "a slot of the player's")? as u8;
            let stack = match item {
                Value::Nil => None,
                item => Some(stack(item)?),
            };
            Ok(order(&slotting, WorldOrder::SetSlot { slot, stack }))
        })?,
    )?;

    // A picture from the pack on the sheet of items, as `assets.tile` puts one on the
    // terrain atlas.
    let assets: Table = oxide.raw_get("assets")?;
    let tiling = context.clone();
    let tiled: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, u8>>> =
        std::rc::Rc::default();
    assets.raw_set(
        "item_tile",
        lua.create_function(move |_, path: String| {
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            if let Some(tile) = tiled.borrow().get(&name) {
                return Ok(*tile);
            }
            let Some(bytes) = tiling.images.get(&name) else {
                return fail(format!("the pack has no image assets/{name}"));
            };
            let image = super::assets::decode(bytes)
                .map_err(|problem| mlua::Error::runtime(format!("assets/{name}: {problem}")))?;
            if image.width() > MAX_TILE_SIDE || image.height() > MAX_TILE_SIDE {
                return fail(format!(
                    "an item's picture is at most {MAX_TILE_SIDE} pixels a side"
                ));
            }
            let mut state = tiling.state.borrow_mut();
            if state.item_tiles.len() >= MAX_ITEM_TILES {
                return fail(format!("a mod fills at most {MAX_ITEM_TILES} item tiles"));
            }
            let Some(tile) = state.item_tile_claims.claim() else {
                return fail(
                    "the sheet of items has no free tile left: the mods running hold them all",
                );
            };
            state.item_tiles.push(TileSlot {
                frames: None,
                tile: tile.into(),
                width: image.width(),
                height: image.height(),
                rgba: std::sync::Arc::new(image.into_raw()),
                pack: None,
            });
            state.item_tiles_changed = true;
            tiled.borrow_mut().insert(name, tile);
            Ok(tile)
        })?,
    )?;
    Ok(())
}

/// What `items.info`, `items.find` and `items.list` say of one item: nil for a number no
/// item has.
fn item_info(lua: &Lua, id: u16, damage: u16) -> mlua::Result<Value> {
    let item = ItemStack {
        id,
        count: 1,
        damage,
    };
    let block = u8::try_from(id)
        .ok()
        .filter(|&b| crate::registry::block(b).is_some());
    let Some(name) = crate::item_names::name(item).or(block.map(|_| "")) else {
        return Ok(Value::Nil);
    };
    let row = lua.create_table()?;
    row.raw_set("id", id)?;
    row.raw_set("damage", damage)?;
    row.raw_set("name", name)?;
    row.raw_set("mod", crate::content::owner(id))?;
    row.raw_set("block", block.is_some())?;
    row.raw_set("subtypes", crate::item_names::has_subtypes(id))?;
    row.raw_set("stack", crate::registry::max_stack(id))?;
    row.raw_set("durability", crate::registry::max_damage(id))?;
    Ok(Value::Table(row))
}

/// A liquid of a mod's own and the block both of its blocks are.
fn liquid(spec: &Table) -> mlua::Result<(LiquidKind, BlockKind)> {
    let like_lava = match spec.get::<Option<String>>("like")?.as_deref() {
        None | Some("water") => false,
        Some("lava") => true,
        Some(other) => {
            return fail(format!(
                "\"{other}\" is no liquid to be like: water or lava"
            ));
        }
    };
    let Some(still) = spec.get::<Option<f64>>("still")?.map(tile).transpose()? else {
        return fail("a liquid has a `still` tile");
    };
    let flowing = spec
        .get::<Option<f64>>("flowing")?
        .map(tile)
        .transpose()?
        .unwrap_or(still);
    let rate = count(spec, "rate", 1., 255.)?.map_or(if like_lava { 30 } else { 5 }, |r| r as u8);
    let reach = count(spec, "reach", 1., 7.)?.map_or(if like_lava { 3 } else { 7 }, |r| r as u8);
    let bucket = spec
        .get::<Option<f64>>("bucket")?
        .map(new_item)
        .transpose()?;
    let infinite = spec.get::<Option<bool>>("infinite")?.unwrap_or(!like_lava);
    let light = count(spec, "light", 0., 15.)?.map_or(if like_lava { 15 } else { 0 }, |l| l as u8);
    let opacity =
        count(spec, "opacity", 0., 255.)?.map_or(if like_lava { 255 } else { 3 }, |o| o as u8);
    let name = spec
        .get::<Option<String>>("name")?
        .unwrap_or_else(|| "Liquid".into());
    if name.chars().count() > 64 {
        return fail("a liquid's name is 64 letters at most");
    }
    let kind = LiquidKind {
        lava: like_lava,
        still,
        flowing,
        rate,
        // Seven levels of spreading: so many blocks it reaches, as lava's 2 a block gives 3.
        step: 7_u8.div_ceil(reach),
        bucket,
        infinite,
    };
    let block = BlockKind {
        name,
        shape: Shape::Liquid,
        solid: false,
        // Beta's water and lava: setHardness(100), and a resistance of five times that.
        hardness: 100.,
        resistance: 500.,
        tiles: [[still; 6]; 16],
        opacity,
        emission: light,
        drops: vec![Drop {
            metadata: None,
            item: 0,
            count: (0, 0),
            damage: None,
        }],
        ..BlockKind::default()
    };
    Ok((kind, block))
}
