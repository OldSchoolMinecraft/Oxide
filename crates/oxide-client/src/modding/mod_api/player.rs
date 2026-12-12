//! `oxide.player`: the local player. Reading gives nothing outside a world; the one change
//! a mod can make is to hold the sneak control down or up.

use mlua::{IntoLuaMulti, Lua, Table};

use super::Context;
use crate::modding::mod_events::{PlayerView, next_sequence};

/// A function returning what `read` takes from the player, or nothing outside a world.
fn reader<R: IntoLuaMulti + 'static>(
    lua: &Lua,
    context: &Context,
    read: fn(&PlayerView) -> R,
) -> mlua::Result<mlua::Function> {
    let view = context.view.clone();
    lua.create_function(move |lua, ()| {
        let view = view.borrow();
        if view.in_world {
            read(&view.player).into_lua_multi(lua)
        } else {
            Ok(mlua::MultiValue::new())
        }
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let player = lua.create_table()?;
    player.raw_set(
        "position",
        reader(lua, context, |p| {
            (p.position[0], p.position[1], p.position[2])
        })?,
    )?;
    player.raw_set("look", reader(lua, context, |p| (p.yaw, p.pitch))?)?;
    player.raw_set(
        "velocity",
        reader(lua, context, |p| {
            (p.velocity[0], p.velocity[1], p.velocity[2])
        })?,
    )?;
    player.raw_set("on_ground", reader(lua, context, |p| p.on_ground)?)?;
    player.raw_set("health", reader(lua, context, |p| p.health)?)?;
    player.raw_set("dimension", reader(lua, context, |p| p.dimension)?)?;
    player.raw_set("sneaking", reader(lua, context, |p| p.sneaking)?)?;
    let state = context.state.clone();
    player.raw_set(
        "set_sneaking",
        lua.create_function(move |_, sneaking: Option<bool>| {
            state.borrow_mut().sneak = sneaking.map(|sneaking| (next_sequence(), sneaking));
            Ok(())
        })?,
    )?;
    oxide.raw_set("player", player)
}
