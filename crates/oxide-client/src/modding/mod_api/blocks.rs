//! `oxide.blocks`: how a block is drawn, and the display ticks Beta gives the blocks near
//! the player. `oxide.particles`: particles in the world.
//!
//! A mod never runs while the terrain is meshed, which is done on workers: it says how a
//! block is to be drawn and the game's mesher draws it so.

use crate::glow::Halo;
use mlua::{Function, Lua, Table, Value};

use super::Context;
use crate::{
    ambient_particles::ModParticle,
    ambient_particles::PictureParticle,
    lighting::Shading,
    mesh::{BlockModel, BlockShape, Cross, ShapeBox},
    modding::mod_events::{
        MAX_BLOCK_MODELS, MAX_BLOCK_SHAPES, MAX_LIGHT_COLORS, MAX_PARTICLE_SPAWNS, MAX_SHAPE_BOXES,
        MAX_SUBSCRIPTIONS, next_sequence,
    },
};

/// The faces of a block as a mod names them, in the mesher's order.
const FACE_NAMES: [&str; 6] = ["east", "west", "top", "bottom", "south", "north"];

/// The boxes of a shape: each six numbers, the least x, y and z and then the greatest, with
/// `tile` for all its faces or `tiles` by their names, false for a face not drawn.
pub(super) fn boxes(list: &Table) -> mlua::Result<Vec<ShapeBox>> {
    let count = list.raw_len();
    if count > MAX_SHAPE_BOXES {
        return Err(mlua::Error::runtime(format!(
            "a block's shape has at most {MAX_SHAPE_BOXES} boxes"
        )));
    }
    let mut boxes = Vec::with_capacity(count);
    for at in 1..=count {
        let part: Table = list.raw_get(at)?;
        let mut numbers = [0_f32; 6];
        for (at, number) in numbers.iter_mut().enumerate() {
            *number = part
                .raw_get::<f32>(at + 1)
                .ok()
                .filter(|number| (-1. ..=2.).contains(number))
                .ok_or_else(|| {
                    mlua::Error::runtime(
                        "a box is six numbers from -1 to 2: the least x, y and z, then the greatest",
                    )
                })?;
        }
        let [x0, y0, z0, x1, y1, z1] = numbers;
        if x0 > x1 || y0 > y1 || z0 > z1 {
            return Err(mlua::Error::runtime(
                "a box's least corner comes first, then its greatest",
            ));
        }
        let every = part.get::<Option<f64>>("tile")?.map(tile).transpose()?;
        let mut tiles = [every; 6];
        if let Some(named) = part.get::<Option<Table>>("tiles")? {
            for (slot, name) in tiles.iter_mut().zip(FACE_NAMES) {
                match named.get::<Value>(name)? {
                    Value::Nil => {}
                    Value::Boolean(false) => *slot = Some(crate::mesh::NO_FACE),
                    Value::Integer(given) => *slot = Some(tile(given as f64)?),
                    Value::Number(given) => *slot = Some(tile(given)?),
                    _ => {
                        return Err(mlua::Error::runtime(
                            "a face's tile is a number, or false for none",
                        ));
                    }
                }
            }
        }
        boxes.push(ShapeBox {
            low: [x0, y0, z0],
            high: [x1, y1, z1],
            tiles,
        });
    }
    Ok(boxes)
}

fn shape(id: u8, table: &Table) -> mlua::Result<BlockShape> {
    // The blocks beside an opaque cube draw no face against it: drawn smaller, it would
    // leave holes to see through the ground by.
    if crate::block::material::is_opaque_cube(id) {
        return Err(mlua::Error::runtime(format!(
            "block {id} is a whole, opaque cube, which keeps its faces: give it a model instead"
        )));
    }
    if crate::movement_environment::water(id) || crate::movement_environment::lava(id) {
        return Err(mlua::Error::runtime("a liquid has the shape it flows in"));
    }
    item_shape(table)
}

/// The look of a block's item (`item` in `oxide.blocks.add`): boxes as a shape's, by
/// metadata where it has `states`.
pub(super) fn item_shape(table: &Table) -> mlua::Result<BlockShape> {
    let mut shape = BlockShape {
        boxes: match table.get::<Option<Table>>("boxes")? {
            Some(list) => boxes(&list)?,
            None => Vec::new(),
        },
        ..BlockShape::default()
    };
    if let Some(states) = table.get::<Option<Table>>("states")? {
        for pair in states.pairs::<f64, Table>() {
            let (state, list) = pair?;
            if state.fract() != 0. || !(0. ..=15.).contains(&state) {
                return Err(mlua::Error::runtime("a block's metadata is from 0 to 15"));
            }
            shape.states.insert(state as u8, boxes(&list)?);
        }
    }
    Ok(shape)
}

fn shading(table: &Table) -> mlua::Result<Shading> {
    let share = |key: &str, usual: f32| -> mlua::Result<f32> {
        match table.get::<Option<f32>>(key)? {
            None => Ok(usual),
            Some(value) if value.is_finite() => Ok(value.clamp(0., 1.)),
            Some(_) => Err(mlua::Error::runtime(format!(
                "{key} is a number from 0 to 1"
            ))),
        }
    };
    let [top, north, east, bottom] = crate::lighting::FACE_FACTORS;
    Ok(Shading {
        faces: [
            share("top", top)?,
            share("north_south", north)?,
            share("east_west", east)?,
            share("bottom", bottom)?,
        ],
        corners: share("corners", 1.)?,
    })
}

/// A `Halo` from the script's table.
fn halo(table: &Table) -> mlua::Result<Halo> {
    let number = |key: &str, usual: f32, most: f32| -> mlua::Result<f32> {
        match table.get::<Option<f32>>(key)? {
            None => Ok(usual),
            Some(value) if value.is_finite() => Ok(value.clamp(0., most)),
            Some(_) => Err(mlua::Error::runtime(format!(
                "{key} is a number from 0 to {most}"
            ))),
        }
    };
    Ok(Halo {
        strength: number("strength", 1., 4.)?,
        spread: number("spread", 0.8, 1.)?,
        sky: number("sky", 1., 4.)?,
    })
}

/// A block's id from a script's number: a block Beta has, not air.
/// What the game knows of a block of Beta's or of a mod's: nil for an id no block has.
fn block_info(lua: &Lua, id: u8, metadata: u16) -> mlua::Result<Option<Table>> {
    let Some(found) = crate::registry::block(id) else {
        return Ok(None);
    };
    let row = lua.create_table_with_capacity(0, 10)?;
    let stack = crate::inventory::ItemStack {
        id: u16::from(id),
        count: 1,
        damage: metadata,
        enchants: Default::default(),
    };
    if let Some(name) = crate::item_names::name(stack) {
        row.raw_set("name", name)?;
    }
    row.raw_set("hardness", found.hardness)?;
    row.raw_set("resistance", found.resistance)?;
    // Material.isSolid: what stops a liquid and what is walked on.
    row.raw_set("solid", found.solid)?;
    row.raw_set("opaque", crate::block::material::is_opaque_cube(id))?;
    let liquid = crate::block_update::liquid_of(id);
    if let Some(liquid) = liquid {
        row.raw_set("liquid", liquid)?;
    }
    let light = crate::lighting::properties(id);
    row.raw_set("light", light.emission)?;
    row.raw_set("opacity", light.opacity)?;
    row.raw_set("by_hand", found.harvest_by_hand)?;
    row.raw_set("mod", crate::content::kind(id).is_some())?;
    Ok(Some(row))
}

fn block_id(value: f64) -> mlua::Result<u8> {
    if value.fract() != 0. || !(1. ..=255.).contains(&value) {
        return Err(mlua::Error::runtime("a block's id is from 1 to 255"));
    }
    let id = value as u8;
    if !crate::content::known_block(id) {
        return Err(mlua::Error::runtime(format!("there is no block {id}")));
    }
    Ok(id)
}

/// A tile of the terrain atlas from a script's number.
fn tile(value: f64) -> mlua::Result<u16> {
    let most = f64::from(crate::assets::MOD_TILES - 1);
    if value.fract() != 0. || !(0. ..=most).contains(&value) {
        return Err(mlua::Error::runtime(format!(
            "a tile is a number from 0 to {most}: one of the terrain atlas's, or one from oxide.assets.tile"
        )));
    }
    Ok(value as u16)
}

/// The tiles a model or its cross names, by the block's metadata: `tile` for all of them,
/// `tiles` for some over it, and `usual` where neither names one.
fn model_tiles(table: &Table, usual: [Option<u16>; 16]) -> mlua::Result<[Option<u16>; 16]> {
    let mut tiles = usual;
    if let Some(all) = table.get::<Option<f64>>("tile")? {
        tiles = [Some(tile(all)?); 16];
    }
    if let Some(by_metadata) = table.get::<Option<Table>>("tiles")? {
        for pair in by_metadata.pairs::<f64, f64>() {
            let (metadata, value) = pair?;
            if metadata.fract() != 0. || !(0. ..=15.).contains(&metadata) {
                return Err(mlua::Error::runtime(
                    "a model's tiles are named by metadata, from 0 to 15",
                ));
            }
            tiles[metadata as usize] = Some(tile(value)?);
        }
    }
    Ok(tiles)
}

fn model(id: u8, table: &Table) -> mlua::Result<BlockModel> {
    let block = crate::registry::block(id).expect("checked by block_id");
    let unit = |bounds: &crate::geometry::BoundingBox| {
        bounds.min.abs_diff_eq(glam::DVec3::ZERO, 1e-6)
            && bounds.max.abs_diff_eq(glam::DVec3::ONE, 1e-6)
    };
    // The cubes that fill their block: the opaque ones, and the few that are seen through.
    let cube = crate::block::material::is_opaque_cube(id)
        || matches!(
            id,
            crate::block::LEAVES | crate::block::GLASS | crate::block::ICE | 52
        );
    if !cube || !block.bounds.iter().all(unit) {
        return Err(mlua::Error::runtime(format!(
            "block {id} is not a whole cube: only whole cubes can be given a model"
        )));
    }
    let tiles = model_tiles(table, [None; 16])?;
    let cross = match table.get::<Option<Table>>("cross")? {
        Some(cross) => {
            let number = |key: &str, default: f64, low: f64, high: f64| -> mlua::Result<f32> {
                let value = cross.get::<Option<f64>>(key)?.unwrap_or(default);
                Ok(if value.is_finite() {
                    value.clamp(low, high) as f32
                } else {
                    default as f32
                })
            };
            let jitter = match cross.get::<Option<Vec<f64>>>("jitter")? {
                Some(jitter) if jitter.len() == 3 => {
                    [0, 1, 2].map(|axis| (jitter[axis].clamp(0., 1.)) as f32)
                }
                Some(_) => {
                    return Err(mlua::Error::runtime(
                        "a cross's jitter is three numbers: x, y and z",
                    ));
                }
                None => [0.; 3],
            };
            Some(Cross {
                tiles: model_tiles(&cross, tiles)?,
                size: number("size", 0.5, 0.05, 1.5)?,
                jitter: jitter.map(|value| if value.is_finite() { value } else { 0. }),
                shade: number("shade", 1., 0., 1.)?,
            })
        }
        None => None,
    };
    let flag = |key: &str, default: bool| -> mlua::Result<bool> {
        Ok(table.get::<Option<bool>>(key)?.unwrap_or(default))
    };
    let cube = flag("cube", true)?;
    // An opaque block without its faces would show what is behind it: caves and ores
    // through the ground. Only the blocks that are seen through anyway may go without.
    if !cube && crate::block::material::is_opaque_cube(id) {
        return Err(mlua::Error::runtime(format!(
            "block {id} is opaque and keeps its cube: only a block that is seen through can be drawn without it"
        )));
    }
    if !cube && cross.is_none() {
        return Err(mlua::Error::runtime(
            "a model without its cube needs a cross: there would be nothing to draw",
        ));
    }
    Ok(BlockModel {
        tiles,
        cube,
        rotate: flag("rotate", false)?,
        cross,
        hide_enclosed: flag("hide_enclosed", false)?,
    })
}

/// A particle drawn from an image of the mod's, or the part of one.
fn picture(table: &Table, image: &mlua::AnyUserData) -> mlua::Result<PictureParticle> {
    let image = image
        .borrow::<super::assets::Handle>()
        .map(|handle| handle.image())
        .map_err(|_| {
            mlua::Error::runtime("a particle's image is what oxide.assets.image returned")
        })?;
    let share = |key: &str, usual: f32| -> mlua::Result<f32> {
        Ok(table
            .get::<Option<f32>>(key)?
            .filter(|value| value.is_finite())
            .unwrap_or(usual))
    };
    Ok(PictureParticle {
        motion: motion(table, 0)?,
        image,
        part: [
            share("u0", 0.)?,
            share("v0", 0.)?,
            share("u1", 1.)?,
            share("v1", 1.)?,
        ],
        bright: table.get::<Option<bool>>("bright")?.unwrap_or(false),
    })
}

fn particle(table: &Table) -> mlua::Result<ModParticle> {
    let number = table
        .get::<Option<f64>>("tile")?
        .filter(|value| value.is_finite())
        .ok_or_else(|| mlua::Error::runtime("a particle needs its tile"))?;
    motion(table, tile(number)?)
}

/// Where a particle starts, how it moves and how long it lasts.
fn motion(table: &Table, tile: u16) -> mlua::Result<ModParticle> {
    let number = |key: &str| -> mlua::Result<Option<f64>> {
        Ok(table
            .get::<Option<f64>>(key)?
            .filter(|value| value.is_finite()))
    };
    let place = |key: &str| -> mlua::Result<f64> {
        number(key)?
            .filter(|value| value.abs() <= 32_000_000.)
            .ok_or_else(|| mlua::Error::runtime(format!("a particle needs its {key}")))
    };
    let speed = |key: &str| -> mlua::Result<f64> { Ok(number(key)?.unwrap_or(0.).clamp(-4., 4.)) };
    let color = number("color")?
        .unwrap_or(16_777_215.)
        .clamp(0., 16_777_215.) as u32;
    let lifetime = number("lifetime")?.unwrap_or(20.).clamp(1., 1200.) as u32;
    Ok(ModParticle {
        position: glam::DVec3::new(place("x")?, place("y")?, place("z")?),
        velocity: glam::DVec3::new(speed("vx")?, speed("vy")?, speed("vz")?),
        tile,
        size: number("size")?.unwrap_or(1.).clamp(0.05, 8.) as f32,
        lifetime,
        gravity: number("gravity")?.unwrap_or(0.).clamp(-1., 1.),
        drag: number("drag")?.unwrap_or(0.98).clamp(0., 1.),
        fade: (number("fade")?.unwrap_or(0.).clamp(0., 1200.) as u32).min(lifetime),
        tint: crate::biome::rgb(color),
        flip: table.get::<Option<bool>>("flip")?.unwrap_or(false),
        collide: table.get::<Option<bool>>("collide")?.unwrap_or(true),
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let blocks = lua.create_table()?;
    let modelling = context.clone();
    blocks.raw_set(
        "model",
        lua.create_function(move |_, (id, spec): (f64, Value)| {
            let id = block_id(id)?;
            let mut state = modelling.state.borrow_mut();
            match spec {
                Value::Nil => {
                    state.models_changed |= state.models.remove(&id).is_some();
                }
                Value::Table(table) => {
                    let model = model(id, &table)?;
                    if !state.models.contains_key(&id) && state.models.len() >= MAX_BLOCK_MODELS {
                        return Err(mlua::Error::runtime(format!(
                            "a mod gives at most {MAX_BLOCK_MODELS} blocks a model"
                        )));
                    }
                    if state.models.insert(id, model) != Some(model) {
                        state.models_changed = true;
                    }
                }
                _ => {
                    return Err(mlua::Error::runtime(
                        "a block's model is a table, or nil to draw it as the game does",
                    ));
                }
            }
            Ok(())
        })?,
    )?;
    let lighting = context.clone();
    blocks.raw_set(
        "light",
        lua.create_function(
            move |_, (id, color, metadata): (f64, Option<f64>, Option<f64>)| {
                let id = block_id(id)?;
                if crate::lighting::properties(id).emission == 0 {
                    return Err(mlua::Error::runtime(format!(
                        "block {id} gives no light: only a block that does can have its light coloured"
                    )));
                }
                let metadata = match metadata {
                    None => None,
                    Some(value) if value.fract() == 0. && (0. ..=15.).contains(&value) => {
                        Some(value as u8)
                    }
                    Some(_) => {
                        return Err(mlua::Error::runtime(
                            "a block's metadata is from 0 to 15",
                        ));
                    }
                };
                let key = (id, metadata);
                let mut state = lighting.state.borrow_mut();
                match color {
                    None => {
                        state.lights_changed |= state.light_colors.remove(&key).is_some();
                    }
                    Some(color) if color.fract() == 0. && (0. ..=16_777_215.).contains(&color) => {
                        if !state.light_colors.contains_key(&key)
                            && state.light_colors.len() >= MAX_LIGHT_COLORS
                        {
                            return Err(mlua::Error::runtime(format!(
                                "a mod colours the light of at most {MAX_LIGHT_COLORS} blocks"
                            )));
                        }
                        if state.light_colors.insert(key, color as u32) != Some(color as u32) {
                            state.lights_changed = true;
                        }
                    }
                    Some(_) => {
                        return Err(mlua::Error::runtime(
                            "a light's colour is 0xRRGGBB, or nil for none",
                        ));
                    }
                }
                Ok(())
            },
        )?,
    )?;
    let shaping = context.clone();
    blocks.raw_set(
        "shape",
        lua.create_function(move |_, (id, spec): (f64, Option<Table>)| {
            let id = block_id(id)?;
            let spec = spec.map(|spec| shape(id, &spec)).transpose()?;
            let mut state = shaping.state.borrow_mut();
            match spec {
                None => state.looks_changed |= state.shapes.remove(&id).is_some(),
                Some(shape) => {
                    if !state.shapes.contains_key(&id) && state.shapes.len() >= MAX_BLOCK_SHAPES {
                        return Err(mlua::Error::runtime(format!(
                            "a mod gives at most {MAX_BLOCK_SHAPES} blocks a shape"
                        )));
                    }
                    if state.shapes.get(&id).is_none_or(|old| **old != shape) {
                        state.shapes.insert(id, std::sync::Arc::new(shape));
                        state.looks_changed = true;
                    }
                }
            }
            Ok(())
        })?,
    )?;
    let glowing = context.clone();
    blocks.raw_set(
        "glow",
        lua.create_function(
            move |_, (id, color, metadata): (f64, Option<f64>, Option<f64>)| {
                let id = block_id(id)?;
                if crate::lighting::properties(id).emission == 0 {
                    return Err(mlua::Error::runtime(format!(
                        "block {id} gives no light: only a block that does can have its light coloured"
                    )));
                }
                let whole = |value: f64, most: f64| {
                    (value.fract() == 0. && (0. ..=most).contains(&value)).then_some(value as u32)
                };
                let metadata = match metadata {
                    None => None,
                    Some(value) => Some(whole(value, 15.).ok_or_else(|| {
                        mlua::Error::runtime("a block's metadata is from 0 to 15")
                    })? as u8),
                };
                let color = match color {
                    None => None,
                    Some(value) => Some(whole(value, 16_777_215.).ok_or_else(|| {
                        mlua::Error::runtime("a light's colour is 0xRRGGBB, or nil for none")
                    })?),
                };
                let key = (id, metadata);
                let mut state = glowing.state.borrow_mut();
                match color {
                    None => state.looks_changed |= state.glows.remove(&key).is_some(),
                    Some(color) => {
                        if !state.glows.contains_key(&key) && state.glows.len() >= MAX_LIGHT_COLORS
                        {
                            return Err(mlua::Error::runtime(format!(
                                "a mod colours the light of at most {MAX_LIGHT_COLORS} blocks"
                            )));
                        }
                        state.looks_changed |= state.glows.insert(key, color) != Some(color);
                    }
                }
                Ok(())
            },
        )?,
    )?;
    let shades = context.state.clone();
    blocks.raw_set(
        "shading",
        lua.create_function(move |_, spec: Option<Table>| {
            let spec = spec.as_ref().map(shading).transpose()?;
            shades.borrow_mut().shading = spec.map(|spec| (next_sequence(), spec));
            Ok(())
        })?,
    )?;
    let halos = context.state.clone();
    blocks.raw_set(
        "halo",
        lua.create_function(move |_, spec: Option<Table>| {
            let spec = spec.as_ref().map(halo).transpose()?;
            halos.borrow_mut().halo = spec.map(|spec| (next_sequence(), spec));
            Ok(())
        })?,
    )?;
    let watching = context.clone();
    blocks.raw_set(
        "on_display_tick",
        lua.create_function(move |_, (ids, handler): (Vec<f64>, Function)| {
            let ids = ids
                .into_iter()
                .map(block_id)
                .collect::<mlua::Result<Vec<u8>>>()?;
            if ids.is_empty() {
                return Err(mlua::Error::runtime(
                    "on_display_tick needs the ids of the blocks to listen for",
                ));
            }
            let mut callbacks = watching.callbacks.borrow_mut();
            if callbacks.display.len() >= MAX_SUBSCRIPTIONS {
                return Err(mlua::Error::runtime(format!(
                    "a mod listens for display ticks at most {MAX_SUBSCRIPTIONS} times"
                )));
            }
            let mut state = watching.state.borrow_mut();
            for id in &ids {
                if !state.display_blocks.contains(id) {
                    state.display_blocks.push(*id);
                }
            }
            callbacks.display.push((ids, handler));
            Ok(())
        })?,
    )?;
    blocks.raw_set(
        "info",
        lua.create_function(|lua, (id, metadata): (f64, Option<f64>)| {
            if id.fract() != 0. || !(0. ..=255.).contains(&id) {
                return Err(mlua::Error::runtime("a block's id is from 0 to 255"));
            }
            let metadata = match metadata {
                Some(m) if m.fract() == 0. && (0. ..=15.).contains(&m) => m as u16,
                Some(_) => return Err(mlua::Error::runtime("metadata is from 0 to 15")),
                None => 0,
            };
            block_info(lua, id as u8, metadata)
        })?,
    )?;
    oxide.raw_set("blocks", blocks)?;

    let particles = lua.create_table()?;
    let spawning = context.clone();
    particles.raw_set(
        "spawn",
        lua.create_function(move |_, spec: Table| {
            if let Some(image) = spec.get::<Option<mlua::AnyUserData>>("image")? {
                let spec = picture(&spec, &image)?;
                let mut state = spawning.state.borrow_mut();
                if !spawning.view.borrow().in_world || state.pictures.len() >= MAX_PARTICLE_SPAWNS {
                    return Ok(false);
                }
                state.pictures.push(spec);
                return Ok(true);
            }
            let spec = particle(&spec)?;
            let mut state = spawning.state.borrow_mut();
            if !spawning.view.borrow().in_world || state.particles.len() >= MAX_PARTICLE_SPAWNS {
                return Ok(false);
            }
            state.particles.push(spec);
            Ok(true)
        })?,
    )?;
    oxide.raw_set("particles", particles)
}
