//! `oxide.client`: the client itself, its window and what it is showing.

use mlua::{Lua, Table};

use super::Context;

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let client = lua.create_table()?;
    client.raw_set(
        "version",
        lua.create_function(|_, ()| Ok(env!("CARGO_PKG_VERSION")))?,
    )?;
    client.raw_set(
        "platform",
        lua.create_function(|_, ()| Ok(std::env::consts::OS))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "username",
        lua.create_function(move |_, ()| Ok(view.borrow().username.clone()))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "window_size",
        lua.create_function(move |_, ()| Ok(view.borrow().window))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "gui_size",
        lua.create_function(move |_, ()| Ok(view.borrow().gui))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "screen",
        lua.create_function(move |_, ()| Ok(view.borrow().screen))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "in_world",
        lua.create_function(move |_, ()| Ok(view.borrow().in_world))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "singleplayer",
        lua.create_function(move |_, ()| {
            let view = view.borrow();
            Ok(view.in_world && view.singleplayer)
        })?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "server",
        lua.create_function(move |_, ()| {
            let view = view.borrow();
            Ok((view.in_world && !view.singleplayer).then(|| view.server.clone()))
        })?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "friend",
        lua.create_function(move |_, ()| {
            let view = view.borrow();
            Ok(view.friend.clone().filter(|_| view.in_world))
        })?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "gui_scale",
        lua.create_function(move |_, ()| Ok(view.borrow().gui_scale))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "debug_shown",
        lua.create_function(move |_, ()| Ok(view.borrow().debug_shown))?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "world",
        lua.create_function(move |_, ()| {
            let view = view.borrow();
            Ok(
                (view.in_world && view.singleplayer && !view.world.is_empty())
                    .then(|| view.world.clone()),
            )
        })?,
    )?;
    let view = context.view.clone();
    client.raw_set(
        "old_minimap",
        lua.create_function(move |lua, ()| {
            let view = view.borrow();
            let Some(old) = view.old_minimap.as_ref().filter(|_| view.in_world) else {
                return Ok(None);
            };
            let row = lua.create_table()?;
            row.raw_set("options", lua.create_table_from(old.options.clone())?)?;
            row.raw_set("keys", lua.create_table_from(old.keys.clone())?)?;
            let waypoints = lua.create_table_with_capacity(old.waypoints.len(), 0)?;
            for point in &old.waypoints {
                let entry = lua.create_table_with_capacity(0, 5)?;
                entry.raw_set("name", point.name.as_str())?;
                for (key, value) in ["x", "y", "z"].into_iter().zip(point.position) {
                    entry.raw_set(key, value)?;
                }
                entry.raw_set("dimension", point.dimension)?;
                waypoints.raw_push(entry)?;
            }
            row.raw_set("waypoints", waypoints)?;
            Ok(Some(row))
        })?,
    )?;
    oxide.raw_set("client", client)
}
