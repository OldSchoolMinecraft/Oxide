//! `oxide.storage`: a mod's own small store of plain values, kept between runs.

use mlua::{Lua, Table, Value};

use super::{Context, convert};

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let storage = lua.create_table()?;
    let state = context.state.clone();
    storage.raw_set(
        "get",
        lua.create_function(
            move |lua, key: String| match state.borrow().storage.get(&key) {
                Some(value) => convert::from_json(lua, value),
                None => Ok(Value::Nil),
            },
        )?,
    )?;
    let state = context.state.clone();
    storage.raw_set(
        "set",
        lua.create_function(move |_, (key, value): (String, Value)| {
            if value.is_nil() {
                state.borrow_mut().storage.delete(&key);
                return Ok(());
            }
            let value = convert::to_json(&value)?;
            state
                .borrow_mut()
                .storage
                .set(&key, value)
                .map_err(|error| mlua::Error::runtime(format!("{error:#}")))
        })?,
    )?;
    let state = context.state.clone();
    storage.raw_set(
        "delete",
        lua.create_function(move |_, key: String| {
            state.borrow_mut().storage.delete(&key);
            Ok(())
        })?,
    )?;
    let state = context.state.clone();
    storage.raw_set(
        "keys",
        lua.create_function(move |lua, ()| {
            let keys = lua.create_table()?;
            for (index, key) in state.borrow().storage.keys().enumerate() {
                keys.raw_seti(index + 1, key)?;
            }
            Ok(keys)
        })?,
    )?;
    oxide.raw_set("storage", storage)
}
