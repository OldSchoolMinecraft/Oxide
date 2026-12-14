//! `oxide.blocks`: how a block is drawn, and the display ticks Beta gives the blocks near
//! the player. `oxide.particles`: particles in the world.
//!
//! A mod never runs while the terrain is meshed, which is done on workers: it says how a
//! block is to be drawn and the game's mesher draws it so.

use mlua::{Function, Lua, Table, Value};

use super::Context;
use crate::{
    ambient_particles::ModParticle,
    mesh::{BlockModel, Cross},
    modding::mod_events::{
        MAX_BLOCK_MODELS, MAX_LIGHT_COLORS, MAX_PARTICLE_SPAWNS, MAX_SUBSCRIPTIONS,
    },
};

/// A block's id from a script's number: a block Beta has, not air.
fn block_id(value: f64) -> mlua::Result<u8> {
    if value.fract() != 0. || !(1. ..=255.).contains(&value) {
        return Err(mlua::Error::runtime("a block's id is from 1 to 255"));
    }
    let id = value as u8;
    if crate::registry::block(id).is_none() {
        return Err(mlua::Error::runtime(format!("Beta has no block {id}")));
    }
    Ok(id)
}

/// A tile of the terrain atlas from a script's number.
fn tile(value: f64) -> mlua::Result<u8> {
    if value.fract() != 0. || !(0. ..=255.).contains(&value) {
        return Err(mlua::Error::runtime(
            "a tile is a number from 0 to 255: one of the terrain atlas's, or one from oxide.assets.tile",
        ));
    }
    Ok(value as u8)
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
    let mut tiles = [None; 16];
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

fn particle(table: &Table) -> mlua::Result<ModParticle> {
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
    let Some(tile_number) = number("tile")? else {
        return Err(mlua::Error::runtime("a particle needs its tile"));
    };
    let color = number("color")?
        .unwrap_or(16_777_215.)
        .clamp(0., 16_777_215.) as u32;
    let lifetime = number("lifetime")?.unwrap_or(20.).clamp(1., 1200.) as u32;
    Ok(ModParticle {
        position: glam::DVec3::new(place("x")?, place("y")?, place("z")?),
        velocity: glam::DVec3::new(speed("vx")?, speed("vy")?, speed("vz")?),
        tile: tile(tile_number)?,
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
    oxide.raw_set("blocks", blocks)?;

    let particles = lua.create_table()?;
    let spawning = context.clone();
    particles.raw_set(
        "spawn",
        lua.create_function(move |_, spec: Table| {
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
