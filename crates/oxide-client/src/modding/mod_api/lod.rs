//! `oxide.lod`: what drew the land beyond the chunks before the game did so itself
//! (`far_land`, the Render Distance setting). It is kept so that a mod written for it still
//! loads, the Distant Lands mod among them: it takes what it took and changes nothing.

use mlua::{Lua, Table};

pub(super) fn install(lua: &Lua, oxide: &Table) -> mlua::Result<()> {
    let lod = lua.create_table()?;
    lod.raw_set("set", lua.create_function(|_, _: Option<Table>| Ok(()))?)?;
    // Nothing is wanted of it and nothing is left to do, so nothing is said of it.
    lod.raw_set("progress", lua.create_function(|_, ()| Ok((0, 0, 0)))?)?;
    oxide.raw_set("lod", lod)
}
