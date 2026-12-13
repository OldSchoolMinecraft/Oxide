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
    oxide.raw_set("client", client)
}
