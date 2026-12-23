//! `oxide.inventory`: what the player carries and the container they have open. It is read
//! and no more: a mod cannot click for the player.

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value};

use super::Context;
use crate::{inventory::ItemStack, modding::mod_events::InventoryView};

pub(super) fn stack(lua: &Lua, stack: ItemStack) -> mlua::Result<Table> {
    let row = lua.create_table_with_capacity(0, 5)?;
    row.raw_set("id", stack.id)?;
    row.raw_set("count", stack.count)?;
    row.raw_set("damage", stack.damage)?;
    if let Some(name) = crate::item_names::name(stack) {
        row.raw_set("name", name)?;
    }
    let most = crate::registry::max_damage(stack.id);
    if most > 0 {
        row.raw_set("max_damage", most)?;
    }
    Ok(row)
}

/// Slots by their own numbers, which begin at 0; an empty one is nil.
fn slots(lua: &Lua, slots: &[Option<ItemStack>]) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (number, held) in slots.iter().enumerate() {
        if let Some(held) = held {
            table.raw_set(number, stack(lua, *held)?)?;
        }
    }
    Ok(table)
}

/// A function of what the player carries: nothing outside a world.
fn reader<R: IntoLuaMulti + 'static>(
    lua: &Lua,
    context: &Context,
    read: fn(&Lua, &InventoryView) -> mlua::Result<R>,
) -> mlua::Result<mlua::Function> {
    let view = context.view.clone();
    lua.create_function(move |lua, ()| {
        let view = view.borrow();
        if !view.in_world {
            return Ok(MultiValue::new());
        }
        read(lua, &view.inventory)?.into_lua_multi(lua)
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let inventory = lua.create_table()?;
    inventory.raw_set(
        "slots",
        reader(lua, context, |lua, held| slots(lua, &held.slots))?,
    )?;
    inventory.raw_set(
        "selected",
        reader(lua, context, |_, held| Ok(held.selected + 1))?,
    )?;
    inventory.raw_set(
        "held",
        reader(lua, context, |lua, held| {
            held.slots
                .get(36 + usize::from(held.selected))
                .copied()
                .flatten()
                .map(|held| stack(lua, held))
                .transpose()
        })?,
    )?;
    inventory.raw_set(
        "cursor",
        reader(lua, context, |lua, held| {
            held.cursor.map(|held| stack(lua, held)).transpose()
        })?,
    )?;
    inventory.raw_set(
        "window",
        reader(lua, context, |lua, held| {
            let Some(window) = &held.window else {
                return Ok(None);
            };
            let table = lua.create_table()?;
            table.raw_set("kind", window.kind)?;
            table.raw_set("title", window.title.as_str())?;
            table.raw_set("size", window.slots.len())?;
            table.raw_set("slots", slots(lua, &window.slots)?)?;
            Ok(Some(table))
        })?,
    )?;
    inventory.raw_set(
        "item",
        lua.create_function(|lua, (id, damage): (f64, Option<f64>)| {
            let whole = |value: f64| {
                (value.fract() == 0. && (0. ..=65_535.).contains(&value)).then_some(value as u16)
            };
            let (Some(id), Some(damage)) = (whole(id), whole(damage.unwrap_or(0.))) else {
                return Err(mlua::Error::runtime(
                    "an item is a whole number from 0 to 65535, and so is its damage",
                ));
            };
            if !crate::item_names::ids().any(|known| known == id) {
                return Ok(Value::Nil);
            }
            let held = ItemStack {
                id,
                count: 1,
                damage,
                enchants: Default::default(),
            };
            let row = stack(lua, held)?;
            row.raw_set("count", Value::Nil)?;
            row.raw_set("max_stack", crate::registry::max_stack(id))?;
            row.raw_set("block", id < 256)?;
            Ok(Value::Table(row))
        })?,
    )?;
    oxide.raw_set("inventory", inventory)
}
