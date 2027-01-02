//! `oxide.assets`: the images in the mod's own pack. An image is decoded once and held by
//! the host as a texture; the mod keeps a handle to draw it with.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::Cursor,
    rc::Rc,
};

use mlua::{Lua, Table, UserData, UserDataFields, UserDataMethods};

use super::{Context, models::ModelHandle};

/// The most frames a moving tile has.
const MAX_FRAMES: u32 = 256;
use crate::entity_mesh::ReadyModel;
use crate::modding::{
    mod_events::{
        HostView, MAX_COMMANDS, MAX_TEXTURE_BYTES, MAX_TEXTURE_SIDE, MAX_TEXTURES, MAX_TILE_SIDE,
        MAX_TILES, MapArea, MapRequest, ModCommand, ModState, PackPicture, TextureSlot,
        TextureUpload, TileFrames, TileSlot, next_texture,
    },
    mod_ui,
    mod_world::StillModel,
};

/// A texture of the mod's as its script holds it: an image, or a map (`oxide.world.map`).
pub(super) struct Handle {
    pub texture: u32,
    pub width: u32,
    pub height: u32,
    pub filter: Cell<mod_ui::Filter>,
    /// Which of the mod's maps this is, if it is one.
    pub map: Option<usize>,
    pub state: Rc<RefCell<ModState>>,
    pub view: Rc<RefCell<HostView>>,
}

impl Handle {
    pub fn image(&self) -> mod_ui::Image {
        mod_ui::Image {
            texture: self.texture,
            filter: self.filter.get(),
        }
    }
}

/// `"nearest"`, `"linear"` or `"sharp"`, as a filter's name.
pub(super) fn filter(name: Option<&str>, default: mod_ui::Filter) -> mlua::Result<mod_ui::Filter> {
    match name {
        None => Ok(default),
        Some("nearest") => Ok(mod_ui::Filter::Nearest),
        Some("linear") => Ok(mod_ui::Filter::Linear),
        Some("sharp") => Ok(mod_ui::Filter::Sharp),
        Some(other) => Err(mlua::Error::runtime(format!(
            "a filter is \"nearest\", \"linear\" or \"sharp\", not \"{other}\""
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
    let pack = match options.get::<Option<String>>("style")?.as_deref() {
        None | Some("rei") => false,
        Some("pack") => true,
        Some(other) => {
            return Err(mlua::Error::runtime(format!(
                "a map's style is \"rei\" or \"pack\", not \"{other}\""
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
        pack,
        background: options
            .get::<Option<u32>>("background")?
            .map(|rgb| rgb & 0xFFFFFF),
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
            this.filter
                .set(filter(Some(&name), mod_ui::Filter::Nearest)?);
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
            let slot = &mut state.maps[map];
            slot.busy = true;
            slot.stale = false;
            slot.asked = Some(MapArea {
                center: [request.center[0], request.center[2]],
                reach: (request.radius as i32 * 16 + 16).min(request.side as i32 / 2 + 1),
                darkness: this.view.borrow().darkness,
            });
            state.commands.push(ModCommand::RenderMap(request));
            Ok(true)
        });
        methods.add_method("busy", |_, this, ()| {
            Ok(this
                .map
                .is_some_and(|map| this.state.borrow().maps[map].busy))
        });
        methods.add_method("stale", |_, this, ()| {
            let darkness = this.view.borrow().darkness;
            Ok(this.map.is_some_and(|map| {
                let slot = this.state.borrow().maps[map];
                slot.stale || slot.asked.is_none_or(|area| area.darkness != darkness)
            }))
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

pub(super) fn decode(bytes: &[u8]) -> Result<image::RgbaImage, String> {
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

/// A font of the mod's, as its script holds it.
pub(super) struct FontHandle {
    pub font: Rc<mod_ui::Font>,
}

impl UserData for FontHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("height", |_, this| Ok(this.font.height));
    }
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("measure", |_, this, text: String| {
            Ok(this.font.measure(&text))
        });
    }
}

/// Makes a font of a sheet of letters: cells of one size in rows, each letter as wide as
/// what is drawn in its cell.
fn font(context: &Context, name: &str, options: Option<&Table>) -> mlua::Result<FontHandle> {
    let wrong = |problem: &str| mlua::Error::runtime(format!("the font assets/{name}: {problem}"));
    let count = |key: &str, usual: u32, most: u32| -> mlua::Result<u32> {
        let given = match options {
            Some(options) => options.get::<Option<f64>>(key)?,
            None => None,
        };
        match given {
            None => Ok(usual),
            Some(value) if value.fract() == 0. && (1. ..=f64::from(most)).contains(&value) => {
                Ok(value as u32)
            }
            Some(_) => Err(wrong(&format!("{key} is a whole number from 1 to {most}"))),
        }
    };
    let size = |key: &str, usual: f32| -> mlua::Result<f32> {
        let given = match options {
            Some(options) => options.get::<Option<f32>>(key)?,
            None => None,
        };
        match given {
            None => Ok(usual),
            Some(value) if value.is_finite() && (0. ..=256.).contains(&value) => Ok(value),
            Some(_) => Err(wrong(&format!("{key} is a number from 0 to 256"))),
        }
    };
    let (columns, rows) = (count("columns", 16, 64)?, count("rows", 16, 64)?);
    let (height, spacing) = (size("height", 8.)?, size("spacing", 1.)?);
    let filter = match options {
        Some(options) => filter(
            options.get::<Option<String>>("filter")?.as_deref(),
            mod_ui::Filter::Nearest,
        )?,
        None => mod_ui::Filter::Nearest,
    };
    let chars: Vec<char> = match options {
        Some(options) => options.get::<Option<String>>("chars")?,
        None => None,
    }
    .map_or_else(
        // The letters by their own numbers, as Beta's sheet has the first of them.
        || (0..columns * rows).filter_map(char::from_u32).collect(),
        |chars| chars.chars().collect(),
    );
    let bytes = (context.images)
        .get(name)
        .ok_or_else(|| wrong("the pack has no such image"))?;
    let sheet = decode(bytes).map_err(|problem| wrong(&problem))?;
    let (wide, high) = (sheet.width() / columns, sheet.height() / rows);
    if wide == 0 || high == 0 {
        return Err(wrong("the image is smaller than its cells"));
    }
    let scale = height / high as f32;
    let mut letters = BTreeMap::new();
    for (cell, letter) in chars
        .into_iter()
        .enumerate()
        .take((columns * rows) as usize)
    {
        let (left, top) = (cell as u32 % columns * wide, cell as u32 / columns * high);
        let inked = (0..wide)
            .rev()
            .find(|x| (0..high).any(|y| sheet.get_pixel(left + x, top + y)[3] > 0));
        // A space is as wide as Beta's: half a cell.
        let width = inked.map_or(0, |x| x + 1);
        let step = match inked {
            Some(_) => width as f32 * scale + spacing,
            None => height * 0.5,
        };
        let (w, h) = (sheet.width() as f32, sheet.height() as f32);
        letters.insert(
            letter,
            (
                [
                    left as f32 / w,
                    top as f32 / h,
                    (left + width) as f32 / w,
                    (top + high) as f32 / h,
                ],
                width as f32 * scale,
                step,
            ),
        );
    }
    let mut state = context.state.borrow_mut();
    reserve(&state, sheet.width(), sheet.height())?;
    let slot = TextureSlot {
        id: next_texture(),
        width: sheet.width(),
        height: sheet.height(),
        linear: filter.linear(),
    };
    state.textures.push(slot);
    state.uploads.push(TextureUpload {
        id: slot.id,
        width: slot.width,
        height: slot.height,
        rgba: sheet.into_raw(),
    });
    Ok(FontHandle {
        font: Rc::new(mod_ui::Font {
            image: mod_ui::Image {
                texture: slot.id,
                filter,
            },
            height,
            letters,
        }),
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let assets = lua.create_table()?;
    let loading = context.clone();
    // The same file asked for again is the same texture.
    let loaded: Rc<RefCell<BTreeMap<String, TextureSlot>>> = Rc::default();
    assets.raw_set(
        "image",
        lua.create_function(move |_, (path, options): (String, Option<Table>)| {
            let filter = match &options {
                Some(options) => filter(
                    options.get::<Option<String>>("filter")?.as_deref(),
                    mod_ui::Filter::Nearest,
                )?,
                None => mod_ui::Filter::Nearest,
            };
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            let handle = |slot: TextureSlot| Handle {
                texture: slot.id,
                width: slot.width,
                height: slot.height,
                filter: Cell::new(filter),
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
                linear: filter.linear(),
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
    let game = context.clone();
    assets.raw_set(
        "game",
        lua.create_function(move |_, name: String| {
            let texture = match name.as_str() {
                "gui" => mod_ui::GAME_SHEET,
                "icons" => mod_ui::GAME_SHEET + 1,
                "items" => mod_ui::GAME_SHEET + 2,
                "terrain" => mod_ui::TERRAIN_SHEET,
                _ => {
                    return Err(mlua::Error::runtime(format!(
                        "the game's sheets are gui, icons, items and terrain, not \"{name}\""
                    )));
                }
            };
            Ok(Handle {
                texture,
                // As Beta's own are; a texture pack's may be finer, which changes nothing
                // counted in shares of the sheet.
                width: 256,
                height: 256,
                filter: Cell::default(),
                map: None,
                state: game.state.clone(),
                view: game.view.clone(),
            })
        })?,
    )?;
    let lettering = context.clone();
    assets.raw_set(
        "font",
        lua.create_function(move |_, (path, options): (String, Option<Table>)| {
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            font(&lettering, &name, options.as_ref())
        })?,
    )?;
    let modelling = context.clone();
    type Loaded = (
        Rc<StillModel>,
        Rc<crate::emote::model::Model>,
        Rc<ReadyModel>,
    );
    let models: Rc<RefCell<BTreeMap<String, Loaded>>> = Rc::default();
    assets.raw_set(
        "model",
        lua.create_function(move |_, (path, texture): (String, Option<String>)| {
            let clean = |path: &str| path.trim_start_matches("assets/").replace('\\', "/");
            let (name, texture) = (clean(&path), texture.as_deref().map(clean));
            let key = format!("{name}|{}", texture.as_deref().unwrap_or_default());
            if let Some((model, bones, ready)) = models.borrow().get(&key) {
                return Ok(ModelHandle {
                    ready: ready.clone(),
                    model: model.clone(),
                    bones: bones.clone(),
                });
            }
            let (model, bones) = super::models::load(&modelling, &name, texture.as_deref())
                .map_err(|error| {
                    mlua::Error::runtime(format!("the model assets/{name}: {error:#}"))
                })?;
            let ready = Rc::new(ReadyModel::new(&bones));
            let (model, bones) = (Rc::new(model), Rc::new(bones));
            models
                .borrow_mut()
                .insert(key, (model.clone(), bones.clone(), ready.clone()));
            Ok(ModelHandle {
                ready,
                model,
                bones,
            })
        })?,
    )?;
    assets.raw_set(
        "parts",
        lua.create_function(move |_, spec: Table| {
            let (model, bones) = super::models::parts(&spec)?;
            Ok(ModelHandle {
                model: Rc::new(model),
                ready: Rc::new(ReadyModel::new(&bones)),
                bones: Rc::new(bones),
            })
        })?,
    )?;
    let reading = context.clone();
    let text = move |path: &str| -> mlua::Result<(String, String)> {
        let name = path.trim_start_matches("assets/").replace('\\', "/");
        match reading.text(&name).map(str::to_owned) {
            Some(text) => Ok((name, text)),
            None => Err(mlua::Error::runtime(format!(
                "the pack has no text assets/{name}: text is a .json, .csv or .lang file under assets/, in UTF-8 and 1 MiB at most"
            ))),
        }
    };
    let plain = text.clone();
    assets.raw_set(
        "text",
        lua.create_function(move |_, path: String| Ok(plain(&path)?.1))?,
    )?;
    assets.raw_set(
        "json",
        lua.create_function(move |lua, path: String| {
            let (name, text) = text(&path)?;
            let value = serde_json::from_str(&text)
                .map_err(|error| mlua::Error::runtime(format!("assets/{name}: {error}")))?;
            super::convert::from_json(lua, &value)
        })?,
    )?;
    let tiling = context.clone();
    // The same part of the same file asked for again is the same tile.
    let tiled: Rc<RefCell<BTreeMap<String, u16>>> = Rc::default();
    assets.raw_set(
        "tile",
        lua.create_function(move |_, (path, region): (String, Option<Table>)| {
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            let Some(bytes) = tiling.images.get(&name) else {
                return Err(mlua::Error::runtime(format!(
                    "the pack has no image assets/{name}"
                )));
            };
            let image = decode(bytes)
                .map_err(|problem| mlua::Error::runtime(format!("assets/{name}: {problem}")))?;
            let part = |key: &str, default: u32| -> mlua::Result<u32> {
                let value = match &region {
                    Some(region) => region.get::<Option<f64>>(key)?,
                    None => None,
                };
                match value {
                    None => Ok(default),
                    Some(value) if value.fract() == 0. && (0. ..=1024.).contains(&value) => {
                        Ok(value as u32)
                    }
                    Some(_) => Err(mlua::Error::runtime(format!(
                        "a tile's {key} is a whole number of pixels"
                    ))),
                }
            };
            let (x, y) = (part("x", 0)?, part("y", 0)?);
            let width = part("width", image.width().saturating_sub(x))?;
            let height = part("height", image.height().saturating_sub(y))?;
            if width == 0 || height == 0 || x + width > image.width() || y + height > image.height()
            {
                return Err(mlua::Error::runtime(format!(
                    "assets/{name} is {} by {} pixels: the part asked for is not inside it",
                    image.width(),
                    image.height()
                )));
            }
            // A picture that moves: square frames, one under another, as a `.mcmeta`'s.
            let moving = match &region {
                Some(region) => region.get::<Option<Table>>("frames")?,
                None => None,
            };
            let frames = match &moving {
                None => None,
                Some(spec) => {
                    if height % width != 0 || height / width > MAX_FRAMES {
                        return Err(mlua::Error::runtime(format!(
                            "a moving tile's picture is square frames one under another, {MAX_FRAMES} at most: {width} wide, so a whole number of {width} high"
                        )));
                    }
                    let count = height / width;
                    let time = match spec.get::<Option<f64>>("time")? {
                        None => 1,
                        Some(t) if t.fract() == 0. && (1. ..=1200.).contains(&t) => t as u32,
                        Some(_) => {
                            return Err(mlua::Error::runtime(
                                "a frame's time is a whole number of ticks from 1 to 1200",
                            ));
                        }
                    };
                    let mut order = Vec::new();
                    if let Some(listed) = spec.get::<Option<Table>>("order")? {
                        for each in listed.sequence_values::<f64>() {
                            let each = each?;
                            if each.fract() != 0. || each < 0. || each >= f64::from(count) {
                                return Err(mlua::Error::runtime(format!(
                                    "a frame is numbered from 0 to {}",
                                    count - 1
                                )));
                            }
                            order.push(each as u32);
                        }
                        if order.len() > 4 * MAX_FRAMES as usize {
                            return Err(mlua::Error::runtime("a moving tile shows 1024 frames at most"));
                        }
                    }
                    Some((count, time, order))
                }
            };
            let shown_height = if frames.is_some() { width } else { height };
            if width > MAX_TILE_SIDE || shown_height > MAX_TILE_SIDE {
                return Err(mlua::Error::runtime(format!(
                    "a tile's picture is at most {MAX_TILE_SIDE} pixels a side"
                )));
            }
            // A file of the texture pack in use that takes the picture's place.
            let pack = match &region {
                Some(region) => region.get::<Option<String>>("pack")?,
                None => None,
            };
            if let Some(pack) = &pack {
                let inside = pack.len() <= 128
                    && pack.ends_with(".png")
                    && !pack.contains(['\\', ':', '\0'])
                    && pack
                        .split('/')
                        .all(|part| !part.is_empty() && part != "." && part != "..");
                if !inside {
                    return Err(mlua::Error::runtime(format!(
                        "\"{pack}\" is not a PNG's path in a texture pack, such as \"mymod/leaf.png\""
                    )));
                }
            }
            let key = format!(
                "{name}:{x}:{y}:{width}:{height}:{}:{:?}",
                pack.as_deref().unwrap_or_default(),
                frames
            );
            if let Some(tile) = tiled.borrow().get(&key) {
                return Ok(*tile);
            }
            let mut state = tiling.state.borrow_mut();
            if state.tiles.len() >= MAX_TILES {
                return Err(mlua::Error::runtime(format!(
                    "a mod fills at most {MAX_TILES} tiles"
                )));
            }
            let Some(tile) = state.tile_claims.claim() else {
                return Err(mlua::Error::runtime(
                    "the terrain atlas has no free tile left: the mods running hold them all",
                ));
            };
            let strip = image::imageops::crop_imm(&image, x, y, width, height)
                .to_image()
                .into_raw();
            let frames = frames.map(|(count, time, order)| {
                std::sync::Arc::new(TileFrames {
                    rgba: strip.clone(),
                    side: width,
                    count,
                    order,
                    time,
                })
            });
            let rgba = if frames.is_some() {
                strip[..(width * width * 4) as usize].to_vec()
            } else {
                strip
            };
            state.tiles.push(TileSlot {
                tile,
                width,
                height: shown_height,
                frames,
                rgba: std::sync::Arc::new(rgba),
                pack: pack.map(|path| PackPicture {
                    path,
                    part: [x, y, width, height],
                    of: [image.width(), image.height()],
                }),
            });
            state.tiles_changed = true;
            tiled.borrow_mut().insert(key, tile);
            Ok(tile)
        })?,
    )?;
    oxide.raw_set("assets", assets)
}
