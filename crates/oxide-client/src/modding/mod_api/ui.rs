//! `oxide.ui`: HUD layers. A layer is a function the game calls each frame with a canvas
//! `d`, which draws text and rectangles in GUI units from the window's top left.

use mlua::{Function, Lua, Table, Value};

use super::Context;
use crate::modding::{mod_events::MAX_HUD_LAYERS, mod_ui};

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let ui = lua.create_table()?;
    let callbacks = context.callbacks.clone();
    ui.raw_set(
        "hud",
        lua.create_function(move |_, (name, function): (String, Function)| {
            if name.is_empty() || name.len() > 32 {
                return Err(mlua::Error::runtime("a HUD layer's name is 1 to 32 bytes"));
            }
            let mut callbacks = callbacks.borrow_mut();
            // The same name again replaces the layer and keeps its place.
            if let Some(layer) = callbacks.hud.iter_mut().find(|(other, _)| *other == name) {
                layer.1 = function;
                return Ok(());
            }
            if callbacks.hud.len() >= MAX_HUD_LAYERS {
                return Err(mlua::Error::runtime(format!(
                    "a mod has at most {MAX_HUD_LAYERS} HUD layers"
                )));
            }
            callbacks.hud.push((name, function));
            Ok(())
        })?,
    )?;
    let callbacks = context.callbacks.clone();
    ui.raw_set(
        "remove_hud",
        lua.create_function(move |_, name: String| {
            let mut callbacks = callbacks.borrow_mut();
            let before = callbacks.hud.len();
            callbacks.hud.retain(|(other, _)| *other != name);
            Ok(callbacks.hud.len() != before)
        })?,
    )?;
    oxide.raw_set("ui", ui)
}

/// The canvas a draw callback is given: `d:text`, `d:rect`, `d:measure`, and the GUI's
/// `d.width` and `d.height`, which the host sets before each frame's callbacks.
pub(super) fn canvas(lua: &Lua, context: &Context) -> mlua::Result<Table> {
    let canvas = lua.create_table()?;
    let state = context.state.clone();
    canvas.raw_set(
        "text",
        lua.create_function(
            move |_,
                  (_, x, y, text, color, options): (
                Value,
                f32,
                f32,
                String,
                Option<u32>,
                Option<Table>,
            )| {
                let shadow = match options {
                    Some(options) => options.get::<Option<bool>>("shadow")?.unwrap_or(true),
                    None => true,
                };
                state
                    .borrow_mut()
                    .draw
                    .text(&text, [x, y], color.unwrap_or(0xFFFFFF), shadow);
                Ok(())
            },
        )?,
    )?;
    let state = context.state.clone();
    canvas.raw_set(
        "rect",
        lua.create_function(
            move |_,
                  (_, x, y, width, height, color, alpha): (
                Value,
                f32,
                f32,
                f32,
                f32,
                Option<u32>,
                Option<f32>,
            )| {
                state.borrow_mut().draw.rect(
                    [x, y, width, height],
                    color.unwrap_or(0xFFFFFF),
                    alpha.unwrap_or(1.),
                );
                Ok(())
            },
        )?,
    )?;
    let view = context.view.clone();
    canvas.raw_set(
        "measure",
        lua.create_function(move |_, (_, text): (Value, String)| {
            let text: String = text.chars().take(mod_ui::MAX_TEXT).collect();
            Ok(mod_ui::measure(&text, &view.borrow().glyph_widths))
        })?,
    )?;
    canvas.raw_set("width", 0.)?;
    canvas.raw_set("height", 0.)?;
    Ok(canvas)
}
