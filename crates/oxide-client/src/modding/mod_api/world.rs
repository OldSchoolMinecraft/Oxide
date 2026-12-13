//! `oxide.world`: maps of the terrain. A mod asks for a picture of an area from above and
//! is given a texture the game draws it into, on a worker; it never reads the blocks itself.
//! `oxide.entities`: the other entities the client knows of.

use std::cell::Cell;

use mlua::{Lua, Table};

use super::{
    Context,
    assets::{Handle, reserve},
};
use crate::modding::mod_events::{MAX_MAPS, MapSlot, TextureSlot, TextureUpload, next_texture};

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let world = lua.create_table()?;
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
