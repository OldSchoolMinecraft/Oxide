//! `oxide.weather`: weather of a mod's own in the game's place. The mod gives the maps the
//! clouds and the rain fronts are read from; the game builds and draws them
//! (`modding::mod_weather`).

use std::sync::Arc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value};

use super::Context;
use crate::modding::mod_weather::{Sampler, WeatherSpec};

/// A tile of the terrain atlas from a script's number.
fn tile(value: f64) -> mlua::Result<u8> {
    if value.fract() != 0. || !(0. ..=255.).contains(&value) {
        return Err(mlua::Error::runtime(
            "a tile is a number from 0 to 255, such as oxide.assets.tile gives",
        ));
    }
    Ok(value as u8)
}

fn spec(context: &Context, table: &Table) -> mlua::Result<WeatherSpec> {
    let map = |key: &str, smooth: bool| -> mlua::Result<Option<Sampler>> {
        let Some(path) = table.get::<Option<String>>(key)? else {
            return Ok(None);
        };
        let name = path.trim_start_matches("assets/").replace('\\', "/");
        let Some(bytes) = context.images.get(&name) else {
            return Err(mlua::Error::runtime(format!(
                "the pack has no image assets/{name}"
            )));
        };
        let image = super::assets::decode(bytes)
            .map_err(|problem| mlua::Error::runtime(format!("assets/{name}: {problem}")))?;
        Sampler::new(&image, smooth)
            .map(Some)
            .ok_or_else(|| mlua::Error::runtime(format!("assets/{name}: a weather map is square")))
    };
    let needed = |key: &str| -> mlua::Result<Sampler> {
        map(key, false)?
            .ok_or_else(|| mlua::Error::runtime(format!("the weather needs its {key} map")))
    };
    let flag =
        |key: &str| -> mlua::Result<bool> { Ok(table.get::<Option<bool>>(key)?.unwrap_or(false)) };
    let share = |key: &str, default: f32| -> mlua::Result<f32> {
        let value = table.get::<Option<f64>>(key)?;
        Ok(value
            .filter(|value| value.is_finite())
            .map_or(default, |value| value.clamp(0., 1.) as f32))
    };
    let Some(cloud) = table.get::<Option<f64>>("cloud")? else {
        return Err(mlua::Error::runtime(
            "the weather needs its cloud: the tile a cloud's cell is drawn from",
        ));
    };
    let circle_tiles = match table.get::<Option<Vec<f64>>>("circles")? {
        Some(tiles) if tiles.len() == 6 => {
            let mut frames = [0; 6];
            for (frame, value) in frames.iter_mut().zip(tiles) {
                *frame = tile(value)?;
            }
            Some(frames)
        }
        Some(_) => {
            return Err(mlua::Error::runtime(
                "the weather's circles are six tiles: the frames of a ring on water",
            ));
        }
        None => None,
    };
    let speed = table.get::<Option<f64>>("clouds_speed")?.unwrap_or(0.001);
    Ok(WeatherSpec {
        main_shape: needed("main_shape")?,
        large_details: needed("large_details")?,
        variation: needed("variation")?,
        fronts: needed("fronts")?,
        rain_density: needed("rain_density")?,
        vanilla_clouds: map("vanilla_clouds", true)?,
        clouds_speed: if speed.is_finite() {
            speed.clamp(0., 0.1)
        } else {
            0.001
        },
        eternal_rain: flag("eternal_rain")?,
        frequent_rain: flag("frequent_rain")?,
        cloud_tile: tile(cloud)?,
        circle_tiles,
        storm_front: share("storm_front", 0.25)?,
        rain_fog: share("rain_fog", 0.75)?,
        rain_darkness: share("rain_darkness", 0.75)?,
        sunset_glow: share("sunset_glow", 0.)?,
        cloud_height: table
            .get::<Option<f64>>("cloud_height")?
            .filter(|height| height.is_finite())
            .map(|height| height.round().clamp(0., 512.) as i32),
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let weather = lua.create_table()?;
    let setting = context.clone();
    weather.raw_set(
        "set",
        lua.create_function(move |_, options: Value| {
            let spec = match options {
                Value::Nil => None,
                Value::Table(table) => Some(Arc::new(spec(&setting, &table)?)),
                _ => {
                    return Err(mlua::Error::runtime(
                        "the weather is a table, or nil for the game's own",
                    ));
                }
            };
            let mut state = setting.state.borrow_mut();
            if state.weather.as_deref() != spec.as_deref() {
                state.weather = spec;
                state.weather_changed = true;
            }
            Ok(())
        })?,
    )?;
    let reading = context.clone();
    weather.raw_set(
        "here",
        lua.create_function(move |lua, ()| {
            let view = reading.view.borrow();
            match view.weather.filter(|_| view.in_world) {
                Some(here) => (here.rain, here.roof, here.cloud).into_lua_multi(lua),
                None => Ok(MultiValue::new()),
            }
        })?,
    )?;
    oxide.raw_set("weather", weather)
}
