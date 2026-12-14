//! `oxide.lod`: the land drawn beyond the chunks, out to a distance of the mod's choosing
//! and at less detail the farther off it is. The game builds and draws it
//! (`modding::mod_lod`, `Renderer::set_lod`); the mod says how far and how finely.

use mlua::{Lua, Table};

use super::Context;
use crate::modding::mod_lod::{LodSpec, MAX_DETAIL, MAX_DISTANCE, MIN_DETAIL, MIN_DISTANCE};

/// How far the land is drawn if the mod does not say.
const DISTANCE: f32 = 1024.;

fn number(table: &Table, name: &str, default: f32, range: (f32, f32)) -> mlua::Result<f32> {
    match table.get::<Option<f64>>(name)? {
        None => Ok(default),
        Some(value) if value.is_finite() => Ok((value as f32).clamp(range.0, range.1)),
        Some(_) => Err(mlua::Error::runtime(format!(
            "the far land's {name} is a number from {} to {}",
            range.0, range.1
        ))),
    }
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let lod = lua.create_table()?;
    let setting = context.clone();
    lod.raw_set(
        "set",
        lua.create_function(move |_, options: Option<Table>| {
            let spec = match options {
                None => None,
                Some(options) => Some(LodSpec {
                    distance: number(&options, "distance", DISTANCE, (MIN_DISTANCE, MAX_DISTANCE))?,
                    detail: number(&options, "detail", 1., (MIN_DETAIL, MAX_DETAIL))?,
                }),
            };
            setting.state.borrow_mut().lod = spec;
            Ok(())
        })?,
    )?;
    let asking = context.clone();
    lod.raw_set(
        "progress",
        lua.create_function(move |_, ()| {
            let progress = asking.view.borrow().lod;
            Ok((progress.built, progress.wanted, progress.generating))
        })?,
    )?;
    oxide.raw_set("lod", lod)
}
