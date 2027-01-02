//! `oxide.ui`: HUD layers and screens. A layer is a function the game calls each frame with
//! a canvas `d`; a screen is a table of functions that draws over everything and is given
//! the pointer and the keys while it is open. Both draw in GUI units from the window's top
//! left.

use mlua::{AnyUserData, Function, Lua, Table, Value};

use super::{
    Context, Screen, Target,
    assets::{FontHandle, Handle},
};
use crate::modding::{
    mod_events::{MAX_COMMANDS, MAX_HUD_LAYERS, ModCommand},
    mod_ui::{self, DrawList},
};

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
    let opening = context.clone();
    ui.raw_set(
        "open",
        lua.create_function(move |_, screen: Table| {
            if opening.state.borrow().for_guest {
                crate::modding::mod_live::with(|world| {
                    world.tell("Only the host can open this so far.".into());
                });
                return Ok(false);
            }
            // A screen opens over the game or over the mod's own screen, not over a menu.
            {
                let view = opening.view.borrow();
                let free = matches!(view.screen, None | Some("released"));
                if !view.in_world || !(free || opening.state.borrow().screen) {
                    return Ok(false);
                }
            }
            let function = |name: &str| screen.get::<Option<Function>>(name);
            let callbacks = Screen {
                draw: function("draw")?,
                mouse_pressed: function("mouse_pressed")?,
                mouse_released: function("mouse_released")?,
                mouse_scrolled: function("mouse_scrolled")?,
                key_pressed: function("key_pressed")?,
                closed: function("closed")?,
            };
            let mut state = opening.state.borrow_mut();
            if !state.screen {
                if state.commands.len() >= MAX_COMMANDS {
                    return Ok(false);
                }
                state.commands.push(ModCommand::OpenScreen);
                state.screen = true;
            }
            opening.callbacks.borrow_mut().screen = Some(callbacks);
            Ok(true)
        })?,
    )?;
    let closing = context.clone();
    ui.raw_set(
        "close",
        lua.create_function(move |_, ()| {
            let mut state = closing.state.borrow_mut();
            if !state.screen || state.for_guest {
                return Ok(false);
            }
            state.screen = false;
            state.commands.push(ModCommand::CloseScreen);
            closing.callbacks.borrow_mut().screen = None;
            Ok(true)
        })?,
    )?;
    let state = context.state.clone();
    ui.raw_set(
        "is_open",
        lua.create_function(move |_, ()| Ok(state.borrow().screen))?,
    )?;
    oxide.raw_set("ui", ui)
}

/// `oxide.ui.form`: a screen of buttons, fields and lists. It is written in Luau over the
/// same functions every mod has, and runs in the mod's own VM.
pub(super) fn install_forms(lua: &Lua, oxide: &Table) -> mlua::Result<()> {
    let forms: Function = lua
        .load(include_str!("forms.luau"))
        .set_name("=oxide/forms")
        .set_mode(mlua::chunk::ChunkMode::Text)
        .eval()?;
    let ui: Table = oxide.raw_get("ui")?;
    ui.raw_set("form", forms.call::<Function>(oxide)?)
}

fn font(value: Option<AnyUserData>) -> mlua::Result<Option<std::rc::Rc<mod_ui::Font>>> {
    value
        .map(|data| {
            data.borrow::<FontHandle>()
                .map(|handle| handle.font.clone())
                .map_err(|_| mlua::Error::runtime("a font is what oxide.assets.font returned"))
        })
        .transpose()
}

/// The list a draw call goes to: the open screen's while it draws, the HUD's otherwise.
fn with_list<R>(context: &Context, draw: impl FnOnce(&mut DrawList) -> R) -> R {
    let mut state = context.state.borrow_mut();
    match context.target.get() {
        Target::Hud => draw(&mut state.draw),
        Target::Screen => draw(&mut state.screen_draw),
    }
}

fn image(value: &Value) -> mlua::Result<Option<mod_ui::Image>> {
    match value {
        Value::Nil => Ok(None),
        Value::UserData(data) => Ok(Some(handle(data)?)),
        _ => Err(mlua::Error::runtime(
            "an image is what oxide.assets.image or oxide.world.map returned",
        )),
    }
}

fn handle(data: &AnyUserData) -> mlua::Result<mod_ui::Image> {
    data.borrow::<Handle>()
        .map(|handle| handle.image())
        .map_err(|_| {
            mlua::Error::runtime("an image is what oxide.assets.image or oxide.world.map returned")
        })
}

/// The canvas a draw callback is given: the drawing functions, and the GUI's `d.width` and
/// `d.height`, which the host sets before each frame's callbacks.
pub(super) fn canvas(lua: &Lua, context: &Context) -> mlua::Result<Table> {
    let canvas = lua.create_table()?;
    let drawing = context.clone();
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
                let (shadow, alpha, own) = match options {
                    Some(options) => (
                        options.get::<Option<bool>>("shadow")?.unwrap_or(true),
                        options.get::<Option<f32>>("alpha")?.unwrap_or(1.),
                        font(options.get("font")?)?,
                    ),
                    None => (true, 1., None),
                };
                if let Some(own) = own {
                    with_list(&drawing, |list| {
                        list.text_in(
                            &own,
                            &text,
                            [x, y],
                            color.unwrap_or(0xFFFFFF),
                            alpha,
                            shadow,
                        );
                    });
                    return Ok(());
                }
                let widths = drawing.view.borrow().glyph_widths;
                with_list(&drawing, |list| {
                    list.text(
                        &text,
                        [x, y],
                        color.unwrap_or(0xFFFFFF),
                        alpha,
                        shadow,
                        &widths,
                    );
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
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
                with_list(&drawing, |list| {
                    list.rect(
                        [x, y, width, height],
                        color.unwrap_or(0xFFFFFF),
                        alpha.unwrap_or(1.),
                    );
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "item",
        lua.create_function(
            move |_, (_, item, x, y, options): (Value, Value, f32, f32, Option<Table>)| {
                let held = super::content::stack(item)?;
                let (mut size, mut alpha) = (16., 1.);
                if let Some(options) = options {
                    size = options.get::<Option<f32>>("size")?.unwrap_or(size);
                    alpha = options.get::<Option<f32>>("alpha")?.unwrap_or(alpha);
                }
                let widths = drawing.view.borrow().glyph_widths;
                with_list(&drawing, |list| {
                    list.item(
                        held,
                        [x, y, size.clamp(0., 1024.)],
                        alpha.clamp(0., 1.),
                        &widths,
                    );
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "head",
        lua.create_function(
            move |_, (_, name, x, y, size, alpha): (Value, String, f32, f32, f32, Option<f32>)| {
                drawing.state.borrow_mut().reads_heads = true;
                // A name the client has no skin for has the texture pack's.
                let skin = (drawing.view.borrow().heads)
                    .get(&name.to_ascii_lowercase())
                    .map_or(mod_ui::DEFAULT_SKIN, |layer| mod_ui::PLAYER_SHEET + layer);
                with_list(&drawing, |list| {
                    list.head(skin, [x, y, size], alpha.unwrap_or(1.));
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "image",
        lua.create_function(
            move |_,
                  (_, picture, x, y, width, height, options): (
                Value,
                AnyUserData,
                f32,
                f32,
                f32,
                f32,
                Option<Table>,
            )| {
                let mut picture = handle(&picture)?;
                let (mut uv, mut color, mut alpha) = ([0., 0., 1., 1.], 0xFFFFFF, 1.);
                if let Some(options) = options {
                    for (at, key) in ["u0", "v0", "u1", "v1"].into_iter().enumerate() {
                        if let Some(value) = options.get::<Option<f32>>(key)? {
                            uv[at] = value;
                        }
                    }
                    color = options.get::<Option<u32>>("color")?.unwrap_or(color);
                    alpha = options.get::<Option<f32>>("alpha")?.unwrap_or(alpha);
                    picture.filter = super::assets::filter(
                        options.get::<Option<String>>("filter")?.as_deref(),
                        picture.filter,
                    )?;
                }
                with_list(&drawing, |list| {
                    list.image(picture, [x, y, width, height], uv, color, alpha);
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "quad",
        lua.create_function(
            move |lua,
                  (_, picture, corners, color, alpha): (
                Value,
                Value,
                Table,
                Option<u32>,
                Option<f32>,
            )| {
                let picture = image(&picture)?;
                let numbers = super::render::numbers::<16>(lua, &corners).ok_or_else(|| {
                    mlua::Error::runtime(
                        "a quad's corners are 16 numbers: x, y, u, v for each of four",
                    )
                })?;
                let corners = std::array::from_fn(|corner| {
                    std::array::from_fn(|part| numbers[corner * 4 + part] as f32)
                });
                with_list(&drawing, |list| {
                    list.quad(
                        picture,
                        corners,
                        color.unwrap_or(0xFFFFFF),
                        alpha.unwrap_or(1.),
                    );
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "push",
        lua.create_function(move |_, _: Value| {
            if with_list(&drawing, DrawList::push) {
                Ok(())
            } else {
                Err(mlua::Error::runtime(format!(
                    "d:push is nested more than {} deep",
                    mod_ui::MAX_TRANSFORMS
                )))
            }
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "pop",
        lua.create_function(move |_, _: Value| {
            if with_list(&drawing, DrawList::pop) {
                Ok(())
            } else {
                Err(mlua::Error::runtime("d:pop without a d:push"))
            }
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "translate",
        lua.create_function(move |_, (_, x, y): (Value, f32, f32)| {
            with_list(&drawing, |list| list.translate(x, y));
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "rotate",
        lua.create_function(move |_, (_, degrees): (Value, f32)| {
            with_list(&drawing, |list| list.rotate(degrees));
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "scale",
        lua.create_function(move |_, (_, x, y): (Value, f32, Option<f32>)| {
            with_list(&drawing, |list| list.scale(x, y.unwrap_or(x)));
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "mask",
        lua.create_function(
            move |_,
                  (_, picture, x, y, width, height, keep): (
                Value,
                AnyUserData,
                f32,
                f32,
                f32,
                f32,
                Option<String>,
            )| {
                let picture = handle(&picture)?;
                let solid = match keep.as_deref() {
                    None | Some("clear") => false,
                    Some("solid") => true,
                    Some(other) => {
                        return Err(mlua::Error::runtime(format!(
                            "a mask keeps \"clear\" or \"solid\", not \"{other}\""
                        )));
                    }
                };
                with_list(&drawing, |list| {
                    list.set_mask(picture.texture, [x, y, width, height], solid);
                });
                Ok(())
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "unmask",
        lua.create_function(move |_, _: Value| {
            with_list(&drawing, DrawList::clear_mask);
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "clip",
        lua.create_function(
            move |_, (_, x, y, width, height): (Value, f32, f32, f32, f32)| {
                if with_list(&drawing, |list| list.clip([x, y, width, height])) {
                    Ok(())
                } else {
                    Err(mlua::Error::runtime(format!(
                        "d:clip is nested more than {} deep",
                        mod_ui::MAX_CLIPS
                    )))
                }
            },
        )?,
    )?;
    let drawing = context.clone();
    canvas.raw_set(
        "unclip",
        lua.create_function(move |_, _: Value| {
            if with_list(&drawing, DrawList::unclip) {
                Ok(())
            } else {
                Err(mlua::Error::runtime("d:unclip without a d:clip"))
            }
        })?,
    )?;
    let view = context.view.clone();
    canvas.raw_set(
        "measure",
        lua.create_function(
            move |_, (_, text, own): (Value, String, Option<AnyUserData>)| {
                if let Some(own) = font(own)? {
                    return Ok(own.measure(&text));
                }
                let text: String = text.chars().take(mod_ui::MAX_TEXT).collect();
                Ok(mod_ui::measure(&text, &view.borrow().glyph_widths))
            },
        )?,
    )?;
    canvas.raw_set("width", 0.)?;
    canvas.raw_set("height", 0.)?;
    Ok(canvas)
}
