//! `oxide.fog`: where the fog over the land begins and where it is whole, as shares of the
//! render distance. The renderer draws it (`Renderer::set_mod_fog`).

use mlua::{Lua, Table};

use super::Context;

/// The most a mod may ask of either share: NoFog's own, at which no fog is left in sight.
pub const MAX_SHARE: f32 = 1000.;

/// EntityRenderer.setupFog's own shares of the far plane, for the one a mod leaves out.
const GAME: (f32, f32) = (0.25, 1.);

fn share(value: Option<f64>, default: f32, name: &str) -> mlua::Result<f32> {
    match value {
        None => Ok(default),
        Some(value) if value.is_finite() && value >= 0. => Ok((value as f32).min(MAX_SHARE)),
        Some(_) => Err(mlua::Error::runtime(format!(
            "the fog's {name} is a share of the render distance, 0 or more"
        ))),
    }
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let fog = lua.create_table()?;
    let setting = context.clone();
    fog.raw_set(
        "set",
        lua.create_function(move |_, (near, far): (Option<f64>, Option<f64>)| {
            let reach = if near.is_none() && far.is_none() {
                None
            } else {
                let near = share(near, GAME.0, "near")?;
                let far = share(far, GAME.1, "far")?;
                if far <= near {
                    return Err(mlua::Error::runtime(
                        "the fog's far is past its near: it is whole after it begins",
                    ));
                }
                Some((near, far))
            };
            setting.state.borrow_mut().fog = reach;
            Ok(())
        })?,
    )?;
    oxide.raw_set("fog", fog)
}
