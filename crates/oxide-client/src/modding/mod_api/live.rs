//! The functions of `oxide.world` that use the singleplayer world itself while the game's
//! turn runs the mods (`mod_live`): its chests, furnaces and dispensers, its redstone, the
//! blocks a mod breaks and the items lying about. What they change is changed at once. Outside
//! the game's turn (in a frame's `draw`, on a server, outside a world) they do nothing.

use glam::{DVec3, IVec3};
use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value};

use super::{
    Context,
    content::{MAX_WORLD_ORDERS, stack as read_stack},
    inventory::stack,
};
use crate::modding::mod_live;

/// The longest side of a box a mod may look for items in.
const MAX_ITEM_BOX: f64 = 64.;

/// A block's place from a script's numbers.
fn block_at(x: f64, y: f64, z: f64) -> mlua::Result<IVec3> {
    if ![x, y, z]
        .iter()
        .all(|value| value.is_finite() && value.abs() < 3.0e7)
    {
        return Err(mlua::Error::runtime(
            "a place is three numbers within the world",
        ));
    }
    Ok(IVec3::new(
        x.floor() as i32,
        y.floor() as i32,
        z.floor() as i32,
    ))
}

/// Counts a change a mod makes against what it may ask in a turn, as `world.set_block` is.
fn asks(context: &Context) -> bool {
    let mut state = context.state.borrow_mut();
    if state.world_asked >= MAX_WORLD_ORDERS {
        return false;
    }
    state.world_asked += 1;
    true
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let world: Table = oxide.raw_get("world")?;

    // `world.block` reads the world itself while it is lent, so what a mod has just changed
    // is what it reads back; the client's copy of the blocks otherwise.
    let copied: mlua::Function = world.raw_get("block")?;
    world.raw_set(
        "block",
        lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
            if mod_live::lent() {
                let Ok(at) = block_at(x, y, z) else {
                    return Ok(MultiValue::new());
                };
                if let Some(found) = mod_live::with(|world| world.block(at)) {
                    return match found {
                        Some(pair) => pair.into_lua_multi(lua),
                        None => Ok(MultiValue::new()),
                    };
                }
            }
            copied.call::<MultiValue>((x, y, z))
        })?,
    )?;

    world.raw_set(
        "container",
        lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
            let at = block_at(x, y, z)?;
            let Some(Some(found)) = mod_live::with(|world| world.container(at)) else {
                return Ok(None);
            };
            let row = lua.create_table_with_capacity(0, 3)?;
            row.raw_set("kind", found.kind)?;
            row.raw_set("size", found.slots.len())?;
            let slots = lua.create_table()?;
            for (number, held) in found.slots.iter().enumerate() {
                if let Some(held) = held {
                    slots.raw_set(number, stack(lua, *held)?)?;
                }
            }
            row.raw_set("slots", slots)?;
            Ok(Some(row))
        })?,
    )?;

    let setting = context.clone();
    world.raw_set(
        "set_slot",
        lua.create_function(
            move |_, (x, y, z, slot, item): (f64, f64, f64, f64, Value)| {
                let at = block_at(x, y, z)?;
                if !(slot.is_finite() && (0. ..256.).contains(&slot)) {
                    return Err(mlua::Error::runtime("a slot is a number from 0"));
                }
                let item = match item {
                    Value::Nil => None,
                    item => Some(read_stack(item)?),
                };
                if !mod_live::lent() || !asks(&setting) {
                    return Ok(false);
                }
                Ok(
                    mod_live::with(|world| world.set_slot(at, slot as usize, item))
                        .unwrap_or(false),
                )
            },
        )?,
    )?;

    world.raw_set(
        "powered",
        lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
            let at = block_at(x, y, z)?;
            match mod_live::with(|world| world.powered(at)) {
                Some(Some(pair)) => pair.into_lua_multi(lua),
                _ => Ok(MultiValue::new()),
            }
        })?,
    )?;

    let powering = context.clone();
    world.raw_set(
        "set_power",
        lua.create_function(move |_, (x, y, z, on): (f64, f64, f64, bool)| {
            let at = block_at(x, y, z)?;
            if !mod_live::lent() || !asks(&powering) {
                return Ok(false);
            }
            Ok(mod_live::with(|world| world.set_power(at, on)).unwrap_or(false))
        })?,
    )?;

    let harvesting = context.clone();
    world.raw_set(
        "harvest",
        lua.create_function(
            move |lua, (x, y, z, effects): (f64, f64, f64, Option<bool>)| {
                let at = block_at(x, y, z)?;
                if !mod_live::lent() || !asks(&harvesting) {
                    return Ok(None);
                }
                let Some(Some(drops)) =
                    mod_live::with(|world| world.harvest(at, effects.unwrap_or(true)))
                else {
                    return Ok(None);
                };
                let list = lua.create_table_with_capacity(drops.len(), 0)?;
                for (number, dropped) in drops.into_iter().enumerate() {
                    list.raw_set(number + 1, stack(lua, dropped)?)?;
                }
                Ok(Some(list))
            },
        )?,
    )?;

    world.raw_set(
        "items",
        lua.create_function(
            move |lua, (x0, y0, z0, x1, y1, z1): (f64, f64, f64, f64, f64, f64)| {
                let (a, b) = (DVec3::new(x0, y0, z0), DVec3::new(x1, y1, z1));
                if !(a.is_finite() && b.is_finite()) {
                    return Err(mlua::Error::runtime("a box is six numbers"));
                }
                let (min, max) = (a.min(b), a.max(b));
                if (max - min).max_element() > MAX_ITEM_BOX {
                    return Err(mlua::Error::runtime(format!(
                        "a box to look for items in is at most {MAX_ITEM_BOX} blocks a side"
                    )));
                }
                let list = lua.create_table()?;
                let Some(found) = mod_live::with(|world| world.loose_items(min, max)) else {
                    return Ok(list);
                };
                for (number, loose) in found.into_iter().enumerate() {
                    let row = lua.create_table_with_capacity(0, 12)?;
                    row.raw_set("id", loose.id)?;
                    row.raw_set("x", loose.position[0])?;
                    row.raw_set("y", loose.position[1])?;
                    row.raw_set("z", loose.position[2])?;
                    row.raw_set("vx", loose.motion[0])?;
                    row.raw_set("vy", loose.motion[1])?;
                    row.raw_set("vz", loose.motion[2])?;
                    row.raw_set("item", stack(lua, loose.stack)?)?;
                    row.raw_set("delay", loose.delay)?;
                    row.raw_set("age", loose.age)?;
                    if loose.arrow {
                        row.raw_set("arrow", true)?;
                    }
                    list.raw_set(number + 1, row)?;
                }
                Ok(list)
            },
        )?,
    )?;

    let taking = context.clone();
    world.raw_set(
        "take",
        lua.create_function(move |lua, entity: f64| {
            if !(entity.is_finite() && entity.fract() == 0. && entity.abs() < 2.2e9) {
                return Err(mlua::Error::runtime("an entity is its whole number"));
            }
            if !mod_live::lent() || !asks(&taking) {
                return Ok(None);
            }
            match mod_live::with(|world| world.take(entity as i32)) {
                Some(Some(taken)) => Ok(Some(stack(lua, taken)?)),
                _ => Ok(None),
            }
        })?,
    )?;
    Ok(())
}
