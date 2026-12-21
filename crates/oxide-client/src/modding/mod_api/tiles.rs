//! `oxide.tiles`: data of a mod's own kept with one of its blocks in a singleplayer world, as
//! a tile entity is kept with a chest. The game saves it with the block's chunk and gives it
//! back when the chunk is loaded again (`tile_loaded`); it goes when the block does
//! (`tile_removed`). What it means, and what the block does with it, is the mod's.

use mlua::{Lua, Table, Value};

use super::{Context, blocks::boxes, content::order, convert};
use crate::{chunk::PlaceLook, content::WorldOrder};

/// The most a tile's data may be, written out as JSON.
pub const MAX_TILE_DATA: usize = 256 * 1024;

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let tiles = lua.create_table()?;
    let setting = context.clone();
    tiles.raw_set(
        "set",
        lua.create_function(move |_, (x, y, z, data): (f64, f64, f64, Value)| {
            if ![x, y, z]
                .iter()
                .all(|value| value.is_finite() && value.abs() < 3.0e7)
            {
                return Err(mlua::Error::runtime(
                    "a place is three numbers within the world",
                ));
            }
            let data = match data {
                Value::Nil => None,
                data => {
                    let data = convert::to_json(&data)?;
                    if data.to_string().len() > MAX_TILE_DATA {
                        return Err(mlua::Error::runtime(format!(
                            "a tile's data is at most {MAX_TILE_DATA} bytes written out"
                        )));
                    }
                    Some(data)
                }
            };
            let at = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
            Ok(order(
                &setting,
                WorldOrder::SetTile {
                    at,
                    owner: String::new(),
                    data,
                },
            ))
        })?,
    )?;
    let looking = context.clone();
    tiles.raw_set(
        "look",
        lua.create_function(
            move |_, (x, y, z, parts, solid): (f64, f64, f64, Option<Table>, Option<bool>)| {
                if ![x, y, z]
                    .iter()
                    .all(|value| value.is_finite() && value.abs() < 3.0e7)
                {
                    return Err(mlua::Error::runtime(
                        "a place is three numbers within the world",
                    ));
                }
                let look = match parts {
                    None => None,
                    Some(parts) => Some(std::sync::Arc::new(PlaceLook {
                        boxes: boxes(&parts)?,
                        solid: solid.unwrap_or(true),
                    })),
                };
                let at = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
                Ok(order(
                    &looking,
                    WorldOrder::SetLook {
                        at,
                        owner: String::new(),
                        look,
                    },
                ))
            },
        )?,
    )?;
    oxide.raw_set("tiles", tiles)
}
