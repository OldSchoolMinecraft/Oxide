//! `oxide.assets`: the images in the mod's own pack. An image is decoded once and held by
//! the host as a texture; the mod keeps a handle to draw it with.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::Cursor,
    rc::Rc,
};

use mlua::{Lua, Table, UserData, UserDataFields, UserDataMethods};

use super::Context;
use crate::modding::{
    mod_events::{
        HostView, MAX_COMMANDS, MAX_TEXTURE_BYTES, MAX_TEXTURE_SIDE, MAX_TEXTURES, MapRequest,
        ModCommand, ModState, TextureSlot, TextureUpload, next_texture,
    },
    mod_ui,
};

/// A texture of the mod's as its script holds it: an image, or a map (`oxide.world.map`).
pub(super) struct Handle {
    pub texture: u32,
    pub width: u32,
    pub height: u32,
    pub linear: Cell<bool>,
    /// Which of the mod's maps this is, if it is one.
    pub map: Option<usize>,
    pub state: Rc<RefCell<ModState>>,
    pub view: Rc<RefCell<HostView>>,
}

impl Handle {
    pub fn image(&self) -> mod_ui::Image {
        mod_ui::Image {
            texture: self.texture,
            linear: self.linear.get(),
        }
    }
}

/// `"nearest"` or `"linear"`, as a filter's name.
pub(super) fn filter(name: Option<&str>, default: bool) -> mlua::Result<bool> {
    match name {
        None => Ok(default),
        Some("nearest") => Ok(false),
        Some("linear") => Ok(true),
        Some(other) => Err(mlua::Error::runtime(format!(
            "a filter is \"nearest\" or \"linear\", not \"{other}\""
        ))),
    }
}

fn map_request(handle: &Handle, options: &Table) -> mlua::Result<MapRequest> {
    let number = |key: &str| -> mlua::Result<i32> {
        let value: f64 = options.get(key)?;
        if !value.is_finite() || value.abs() > 32_000_000. {
            return Err(mlua::Error::runtime(format!(
                "a map's {key} is a block coordinate"
            )));
        }
        Ok(value.floor() as i32)
    };
    let flag = |key: &str, default: bool| -> mlua::Result<bool> {
        Ok(options.get::<Option<bool>>(key)?.unwrap_or(default))
    };
    let cave = match options.get::<Option<String>>("mode")?.as_deref() {
        None | Some("surface") => false,
        Some("cave") => true,
        Some(other) => {
            return Err(mlua::Error::runtime(format!(
                "a map's mode is \"surface\" or \"cave\", not \"{other}\""
            )));
        }
    };
    let lighting = match options.get::<Option<String>>("lighting")?.as_deref() {
        None | Some("dynamic") => 0,
        Some("day") => 1,
        Some("night") => 2,
        Some("none") => 3,
        Some(other) => {
            return Err(mlua::Error::runtime(format!(
                "a map's lighting is \"dynamic\", \"day\", \"night\" or \"none\", not \"{other}\""
            )));
        }
    };
    let radius = options.get::<Option<f64>>("radius")?.unwrap_or(8.);
    let light_angle = options.get::<Option<f32>>("light_angle")?.unwrap_or(-45.);
    Ok(MapRequest {
        texture: handle.texture,
        side: handle.width,
        center: [number("x")?, number("y")?.clamp(-64, 320), number("z")?],
        radius: if radius.is_finite() {
            radius.clamp(0., 16.) as u32
        } else {
            8
        },
        cave,
        lighting,
        undulate: flag("undulate", true)?,
        depth: flag("depth", true)?,
        transparency: flag("transparency", true)?,
        environment: flag("environment", true)?,
        omit_height: flag("omit_height", true)?,
        hide_snow: flag("hide_snow", false)?,
        slime: flag("slime", false)?,
        light_angle: if light_angle.is_finite() {
            light_angle
        } else {
            -45.
        },
    })
}

impl UserData for Handle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("width", |_, this| Ok(this.width));
        fields.add_field_method_get("height", |_, this| Ok(this.height));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_filter", |_, this, name: String| {
            this.linear.set(filter(Some(&name), false)?);
            Ok(())
        });
        methods.add_method("render", |_, this, options: Table| {
            let Some(map) = this.map else {
                return Err(mlua::Error::runtime(
                    "only a map from oxide.world.map can be rendered",
                ));
            };
            let request = map_request(this, &options)?;
            if !this.view.borrow().in_world {
                return Ok(false);
            }
            let mut state = this.state.borrow_mut();
            if state.maps[map].busy || state.commands.len() >= MAX_COMMANDS {
                return Ok(false);
            }
            state.maps[map].busy = true;
            state.commands.push(ModCommand::RenderMap(request));
            Ok(true)
        });
        methods.add_method("busy", |_, this, ()| {
            Ok(this
                .map
                .is_some_and(|map| this.state.borrow().maps[map].busy))
        });
        methods.add_method("drawn", |_, this, ()| {
            let drawn = this.map.and_then(|map| this.state.borrow().maps[map].drawn);
            Ok(match drawn {
                Some(([x, z], count)) => (Some(x), Some(z), Some(count)),
                None => (None, None, None),
            })
        });
    }
}

/// Makes room in the mod's textures for one more of this size, or says why not.
pub(super) fn reserve(state: &ModState, width: u32, height: u32) -> mlua::Result<()> {
    if state.textures.len() >= MAX_TEXTURES {
        return Err(mlua::Error::runtime(format!(
            "a mod holds at most {MAX_TEXTURES} images and maps"
        )));
    }
    let held: usize = state
        .textures
        .iter()
        .map(|texture| texture.width as usize * texture.height as usize * 4)
        .sum();
    if held + width as usize * height as usize * 4 > MAX_TEXTURE_BYTES {
        return Err(mlua::Error::runtime(format!(
            "a mod's images and maps hold at most {} MiB",
            MAX_TEXTURE_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_TEXTURE_SIDE);
    limits.max_image_height = Some(MAX_TEXTURE_SIDE);
    limits.max_alloc = Some(u64::from(MAX_TEXTURE_SIDE * MAX_TEXTURE_SIDE) * 8);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| format!("it is not a PNG this client can read ({error})"))?
        .into_rgba8();
    if image.width() == 0 || image.height() == 0 {
        return Err("it is empty".into());
    }
    Ok(image)
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let assets = lua.create_table()?;
    let loading = context.clone();
    // The same file asked for again is the same texture.
    let loaded: Rc<RefCell<BTreeMap<String, TextureSlot>>> = Rc::default();
    assets.raw_set(
        "image",
        lua.create_function(move |_, (path, options): (String, Option<Table>)| {
            let linear = match &options {
                Some(options) => {
                    filter(options.get::<Option<String>>("filter")?.as_deref(), false)?
                }
                None => false,
            };
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            let handle = |slot: TextureSlot| Handle {
                texture: slot.id,
                width: slot.width,
                height: slot.height,
                linear: Cell::new(linear),
                map: None,
                state: loading.state.clone(),
                view: loading.view.clone(),
            };
            if let Some(slot) = loaded.borrow().get(&name) {
                return Ok(handle(*slot));
            }
            let Some(bytes) = loading.images.get(&name) else {
                return Err(mlua::Error::runtime(format!(
                    "the pack has no image assets/{name}"
                )));
            };
            let image = decode(bytes)
                .map_err(|problem| mlua::Error::runtime(format!("assets/{name}: {problem}")))?;
            let mut state = loading.state.borrow_mut();
            reserve(&state, image.width(), image.height())?;
            let slot = TextureSlot {
                id: next_texture(),
                width: image.width(),
                height: image.height(),
                linear,
            };
            state.textures.push(slot);
            state.uploads.push(TextureUpload {
                id: slot.id,
                width: slot.width,
                height: slot.height,
                rgba: image.into_raw(),
            });
            loaded.borrow_mut().insert(name, slot);
            Ok(handle(slot))
        })?,
    )?;
    oxide.raw_set("assets", assets)
}
