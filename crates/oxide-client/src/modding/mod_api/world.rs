//! `oxide.world`: the blocks, their light and the weather, as the client has them; and maps
//! of the terrain, where a mod asks for a picture of an area from above and is given a
//! texture the game draws it into, on a worker.
//! `oxide.entities`: the other entities the client knows of.

use std::cell::Cell;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};

use super::{
    Context,
    assets::{Handle, reserve},
};
use crate::modding::mod_events::{
    MAX_MAPS, MapSlot, TextureSlot, TextureUpload, WorldView, next_texture,
};

/// A block coordinate from a script's number.
fn coordinate(value: f64) -> Option<i32> {
    (value.is_finite() && value.abs() <= 32_000_000.).then(|| value.floor() as i32)
}

/// What a place holds as a pair of numbers: a block and its metadata, or the two lights.
type Read = fn(&WorldView, i32, i32, i32) -> Option<(u8, u8)>;

/// A function that reads the blocks at a place: what `read` gives, or nothing outside a
/// world, where no chunk is loaded, or before the game has filled the blocks in.
fn block_reader(lua: &Lua, context: &Context, read: Read) -> mlua::Result<mlua::Function> {
    let context = context.clone();
    lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
        context.state.borrow_mut().reads_world = true;
        let view = context.view.borrow();
        let (Some(world), true) = (&view.blocks, view.in_world) else {
            return Ok(MultiValue::new());
        };
        let (Some(x), Some(y), Some(z)) = (coordinate(x), coordinate(y), coordinate(z)) else {
            return Ok(MultiValue::new());
        };
        match read(world, x, y, z) {
            Some(pair) => pair.into_lua_multi(lua),
            None => Ok(MultiValue::new()),
        }
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let world = lua.create_table()?;
    world.raw_set("block", block_reader(lua, context, WorldView::block)?)?;
    world.raw_set("light", block_reader(lua, context, WorldView::light)?)?;
    let weather = context.clone();
    world.raw_set(
        "weather",
        lua.create_function(move |lua, ()| {
            weather.state.borrow_mut().reads_world = true;
            let view = weather.view.borrow();
            match (&view.blocks, view.in_world) {
                (Some(world), true) => (world.rain, world.thunder).into_lua_multi(lua),
                _ => Ok(MultiValue::new()),
            }
        })?,
    )?;
    let clock = context.clone();
    world.raw_set(
        "time",
        lua.create_function(move |lua, ()| {
            let view = clock.view.borrow();
            match view.time.filter(|_| view.in_world) {
                Some(time) => time.into_lua_multi(lua),
                None => Ok(MultiValue::new()),
            }
        })?,
    )?;
    let mapping = context.clone();
    world.raw_set(
        "map",
        lua.create_function(move |_, side: Option<u32>| {
            let side = side.unwrap_or(256);
            if ![64, 128, 256, 512].contains(&side) {
                return Err(mlua::Error::runtime(
                    "a map is 64, 128, 256 or 512 texels a side",
                ));
            }
            let mut state = mapping.state.borrow_mut();
            if state.maps.len() >= MAX_MAPS {
                return Err(mlua::Error::runtime(format!(
                    "a mod has at most {MAX_MAPS} maps"
                )));
            }
            reserve(&state, side, side)?;
            let slot = TextureSlot {
                id: next_texture(),
                width: side,
                height: side,
                linear: false,
            };
            state.textures.push(slot);
            // Clear until the first picture is drawn.
            state.uploads.push(TextureUpload {
                id: slot.id,
                width: side,
                height: side,
                rgba: vec![0; (side * side * 4) as usize],
            });
            state.maps.push(MapSlot {
                texture: slot.id,
                side,
                busy: false,
                drawn: None,
            });
            Ok(Handle {
                texture: slot.id,
                width: side,
                height: side,
                linear: Cell::new(false),
                map: Some(state.maps.len() - 1),
                state: mapping.state.clone(),
                view: mapping.view.clone(),
            })
        })?,
    )?;
    oxide.raw_set("world", world)?;

    let entities = lua.create_table()?;
    let listing = context.clone();
    entities.raw_set(
        "list",
        lua.create_function(move |lua, ()| {
            listing.state.borrow_mut().reads_entities = true;
            let view = listing.view.borrow();
            let list = lua.create_table_with_capacity(view.entities.len(), 0)?;
            if !view.in_world {
                return Ok(list);
            }
            for entity in &view.entities {
                let row = lua.create_table_with_capacity(0, 7)?;
                row.raw_set("id", entity.id)?;
                row.raw_set("kind", entity.kind)?;
                if entity.species != 0 {
                    row.raw_set("species", entity.species)?;
                }
                if !entity.name.is_empty() {
                    row.raw_set("name", entity.name.as_str())?;
                }
                row.raw_set("x", entity.position[0])?;
                row.raw_set("y", entity.position[1])?;
                row.raw_set("z", entity.position[2])?;
                row.raw_set("yaw", entity.yaw)?;
                list.raw_push(row)?;
            }
            Ok(list)
        })?,
    )?;
    oxide.raw_set("entities", entities)
}
