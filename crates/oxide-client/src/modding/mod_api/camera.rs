//! `oxide.camera`: where the frame's camera puts a point of the world on the screen, so
//! that a HUD layer can mark it.

use glam::DVec3;
use mlua::{IntoLuaMulti, Lua, MultiValue, Table};

use super::Context;

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let camera = lua.create_table()?;
    let view = context.view.clone();
    camera.raw_set(
        "project",
        lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
            let view = view.borrow();
            let Some(camera) = view.camera.filter(|_| view.in_world) else {
                return Ok(MultiValue::new());
            };
            let point = DVec3::new(x, y, z);
            if !point.is_finite() {
                return Ok(MultiValue::new());
            }
            // The camera's matrix is about its own eye: far from the origin nothing is lost.
            let relative = (point - camera.eye).as_vec3();
            let clip = camera.matrix * relative.extend(1.);
            if clip.w <= 0. || !clip.is_finite() {
                return Ok(MultiValue::new());
            }
            let ndc = clip.truncate() / clip.w;
            (
                (ndc.x + 1.) * view.gui.0 / 2.,
                (1. - ndc.y) * view.gui.1 / 2.,
                relative.length(),
            )
                .into_lua_multi(lua)
        })?,
    )?;
    oxide.raw_set("camera", camera)
}
