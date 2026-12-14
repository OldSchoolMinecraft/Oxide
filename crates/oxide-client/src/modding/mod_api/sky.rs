//! `oxide.sky`: a sky of the mod's own. The mod fixes stars and lines among them once, and
//! says each frame how the sky is turned and what else is in it; the game builds and draws
//! it (`modding::mod_sky`).

use std::sync::Arc;

use glam::Vec3;
use mlua::{Lua, Table, Value};

use super::Context;
use crate::modding::mod_sky::{
    MAX_HAZE, MAX_LINES, MAX_SPRITES, MAX_STARS, Mask, Place, SkyFrame, SkySpec, Sprite, Star,
    Texture,
};

/// A number a table may hold under `key`; one that is no number at all (NaN, infinity) is
/// taken for left out.
fn number(table: &Table, key: &str) -> mlua::Result<Option<f32>> {
    Ok(table
        .get::<Option<f64>>(key)?
        .filter(|value| value.is_finite())
        .map(|value| value as f32))
}

fn share(table: &Table, key: &str, default: f32) -> mlua::Result<f32> {
    Ok(number(table, key)?.map_or(default, |value| value.clamp(0., 1.)))
}

fn rgb(color: f32) -> [f32; 3] {
    let color = color.clamp(0., 16_777_215.) as u32;
    [color >> 16, color >> 8 & 255, color & 255].map(|part| part as f32 / 255.)
}

/// Where a table says something is: `ra` and `dec` among the stars, or `x`, `y`, `z` by the
/// world's axes.
fn place(table: &Table) -> mlua::Result<Option<Place>> {
    if let (Some(ra), Some(dec)) = (number(table, "ra")?, number(table, "dec")?) {
        return Ok(Some(Place::Equatorial(ra, dec.clamp(-90., 90.))));
    }
    let direction = Vec3::new(
        number(table, "x")?.unwrap_or(0.),
        number(table, "y")?.unwrap_or(0.),
        number(table, "z")?.unwrap_or(0.),
    );
    Ok((direction.length_squared() > 1e-12).then_some(Place::Horizon(direction)))
}

fn texture(value: Value) -> mlua::Result<Texture> {
    let layer = |name: &str| {
        crate::assets::UI_FILES
            .iter()
            .position(|file| *file == name)
            .map_or(0, |layer| layer as u8)
    };
    match value {
        Value::Nil => Ok(Texture::Dot),
        Value::Integer(tile) if (0..=255).contains(&tile) => Ok(Texture::Tile(tile as u8)),
        Value::Number(tile) if tile.fract() == 0. && (0. ..=255.).contains(&tile) => {
            Ok(Texture::Tile(tile as u8))
        }
        Value::String(name) => match &*name.to_str()? {
            "dot" => Ok(Texture::Dot),
            "square" => Ok(Texture::Square),
            "disc" => Ok(Texture::Disc),
            "glow" => Ok(Texture::Glow),
            "streak" => Ok(Texture::Streak),
            "sun" => Ok(Texture::Game(layer("terrain/sun.png"))),
            "moon" => Ok(Texture::Game(layer("terrain/moon.png"))),
            other => Err(mlua::Error::runtime(format!(
                "a sprite's texture is dot, square, disc, glow, streak, sun, moon or a tile, not {other:?}"
            ))),
        },
        _ => Err(mlua::Error::runtime(
            "a sprite's texture is a name, or a tile such as oxide.assets.tile gives",
        )),
    }
}

fn sprite(table: &Table) -> mlua::Result<Sprite> {
    let Some(place_) = place(table)? else {
        return Err(mlua::Error::runtime(
            "a sprite needs its place: ra and dec, or x, y and z",
        ));
    };
    let size = number(table, "size")?.unwrap_or(1.);
    let color = number(table, "color")?.map_or([1.; 3], rgb);
    let alpha = number(table, "alpha")?.map_or(1., |alpha| alpha.clamp(0., 4.));
    let toward = match table.get::<Option<Table>>("toward")? {
        Some(target) => place(&target)?,
        None => None,
    };
    let mask = match table.get::<Option<Table>>("mask")? {
        Some(mask) => place(&mask)?.map(|place| -> mlua::Result<Mask> {
            Ok(Mask {
                place,
                size: number(&mask, "size")?.unwrap_or(size).max(0.),
                round: mask.get::<Option<bool>>("round")?.unwrap_or(false),
            })
        }),
        None => None,
    }
    .transpose()?;
    Ok(Sprite {
        place: place_,
        width: number(table, "width")?.unwrap_or(size).max(0.),
        height: number(table, "height")?.unwrap_or(size).max(0.),
        rotation: number(table, "rotation")?.unwrap_or(0.),
        toward,
        texture: texture(table.get("texture")?)?,
        color: [color[0], color[1], color[2], alpha],
        solid: table.get::<Option<bool>>("solid")?.unwrap_or(false),
        phase: match number(table, "phase")? {
            Some(lit) => Some((lit, number(table, "body")?.unwrap_or(1.))),
            None => None,
        },
        dark: share(table, "dark", 0.)?,
        round: table.get::<Option<bool>>("round")?.unwrap_or(false),
        mask,
    })
}

fn frame(table: &Table) -> mlua::Result<SkyFrame> {
    let default = SkyFrame::default();
    let mut sprites = Vec::new();
    if let Some(list) = table.get::<Option<Table>>("sprites")? {
        for index in 1..=list.raw_len().min(MAX_SPRITES) {
            sprites.push(sprite(&list.raw_get::<Table>(index)?)?);
        }
    }
    Ok(SkyFrame {
        latitude: number(table, "latitude")?.map_or(0., |degrees| degrees.clamp(-90., 90.)),
        sidereal: number(table, "sidereal")?,
        stars: number(table, "stars")?.map(|light| light.clamp(0., 1.)),
        twinkle: share(table, "twinkle", 0.)?,
        lines: share(table, "lines", 0.)?,
        line_color: number(table, "line_color")?.map_or(default.line_color, rgb),
        sun: table.get::<Option<bool>>("sun")?.unwrap_or(true),
        moon: table.get::<Option<bool>>("moon")?.unwrap_or(true),
        darkness: share(table, "darkness", 0.)?,
        glow: number(table, "glow")?.unwrap_or(0.),
        sprites,
    })
}

/// The stars a table holds under `key`, four numbers each, or its patches of haze: `most`
/// of them at most, none more than `widest` degrees across.
fn points(table: &Table, key: &str, most: usize, widest: f64) -> mlua::Result<Option<Vec<Star>>> {
    let Some(numbers) = table.get::<Option<Vec<f64>>>(key)? else {
        return Ok(None);
    };
    if numbers.len() % 4 != 0 || numbers.len() / 4 > most {
        return Err(mlua::Error::runtime(format!(
            "the sky's {key} are four numbers each (ra, dec, size, color), {most} at most"
        )));
    }
    Ok(Some(
        numbers
            .chunks_exact(4)
            .filter(|star| star.iter().all(|value| value.is_finite()))
            .map(|star| Star {
                ra: star[0] as f32,
                dec: star[1].clamp(-90., 90.) as f32,
                size: star[2].clamp(0.02, widest) as f32,
                color: rgb(star[3] as f32),
            })
            .collect(),
    ))
}

fn spec(table: &Table) -> mlua::Result<SkySpec> {
    let stars = points(table, "stars", MAX_STARS, 8.)?;
    let haze = points(table, "haze", MAX_HAZE, 40.)?.unwrap_or_default();
    let lines = match table.get::<Option<Vec<f64>>>("lines")? {
        Some(numbers) => {
            if numbers.len() % 4 != 0 || numbers.len() / 4 > MAX_LINES {
                return Err(mlua::Error::runtime(format!(
                    "the sky's lines are four numbers each (ra, dec, ra, dec), {MAX_LINES} lines at most"
                )));
            }
            numbers
                .chunks_exact(4)
                .filter(|line| line.iter().all(|value| value.is_finite()))
                .map(|line| [line[0], line[1], line[2], line[3]].map(|value| value as f32))
                .collect()
        }
        None => Vec::new(),
    };
    Ok(SkySpec { stars, haze, lines })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let sky = lua.create_table()?;
    let setting = context.clone();
    sky.raw_set(
        "set",
        lua.create_function(move |_, options: Value| {
            let spec = match options {
                Value::Nil => None,
                Value::Table(table) => Some(Arc::new(spec(&table)?)),
                _ => {
                    return Err(mlua::Error::runtime(
                        "the sky is a table, or nil for the game's own",
                    ));
                }
            };
            let mut state = setting.state.borrow_mut();
            if state.sky.as_deref() != spec.as_deref() {
                state.sky = spec;
                state.sky_changed = true;
            }
            Ok(())
        })?,
    )?;
    let drawing = context.clone();
    sky.raw_set(
        "draw",
        lua.create_function(move |_, options: Value| {
            let frame = match options {
                Value::Nil => None,
                Value::Table(table) => Some(Arc::new(frame(&table)?)),
                _ => {
                    return Err(mlua::Error::runtime(
                        "what is drawn in the sky is a table, or nil for nothing",
                    ));
                }
            };
            drawing.state.borrow_mut().sky_frame = frame;
            Ok(())
        })?,
    )?;
    oxide.raw_set("sky", sky)
}
