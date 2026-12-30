//! `oxide.world`: the blocks, their light and the weather, as the client has them; and maps
//! of the terrain, where a mod asks for a picture of an area from above and is given a
//! texture the game draws it into, on a worker.
//! `oxide.entities`: the other entities the client knows of.

use std::cell::Cell;

use glam::{DVec3, IVec3};
use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value, Variadic};

use super::{
    Context,
    assets::{Handle, reserve},
};
use crate::{
    generation::Biome,
    geometry::BoundingBox,
    modding::mod_events::{
        EntityView, MAX_MAPS, MapSlot, TextureSlot, TextureUpload, WorldView, next_texture,
    },
};

/// The longest ray a mod may send, and the longest side of a box it may ask about.
const MAX_RAY: f64 = 128.;
const MAX_BOX: f64 = 16.;

/// The side of a block a ray met, by the order the protocol counts them in.
const SIDES: [&str; 6] = ["bottom", "top", "north", "south", "west", "east"];

/// An entity as a mod reads it.
pub(super) fn entity_row(lua: &Lua, entity: &EntityView) -> mlua::Result<Table> {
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
    if entity.invisible {
        row.raw_set("invisible", true)?;
    }
    if let Some(pose) = &entity.pose {
        row.raw_set("body_yaw", pose.body_yaw)?;
        row.raw_set("head_turn", pose.head_turn)?;
        row.raw_set("pitch", pose.pitch)?;
        row.raw_set("limb_phase", pose.limb_phase)?;
        row.raw_set("limb_amount", pose.limb_amount)?;
        row.raw_set("hurt", pose.hurt)?;
        row.raw_set("dying", pose.death)?;
        row.raw_set("health", pose.health)?;
        row.raw_set("flags", pose.flags)?;
        row.raw_set("burning", pose.burning)?;
        row.raw_set("partial", pose.partial)?;
        if entity.kind == "mod" {
            row.raw_set("shown", pose.shown.1.to_vec())?;
            row.raw_set("shown_before", pose.shown.0.to_vec())?;
        }
    }
    Ok(row)
}

/// A place in the world from a script's numbers.
fn place([x, y, z]: [f64; 3]) -> Option<DVec3> {
    let place = DVec3::new(x, y, z);
    (place.is_finite() && place.abs().max_element() <= 32_000_000.).then_some(place)
}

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
    lua.create_function(move |_, (x, y, z): (f64, f64, f64)| {
        context.state.borrow_mut().reads_world = true;
        let view = context.view.borrow();
        let (Some(world), true) = (&view.blocks, view.in_world) else {
            return Ok(Variadic::new());
        };
        let (Some(x), Some(y), Some(z)) = (coordinate(x), coordinate(y), coordinate(z)) else {
            return Ok(Variadic::new());
        };
        Ok(
            read(world, x, y, z).map_or_else(Variadic::new, |(first, second)| {
                [first, second].into_iter().collect()
            }),
        )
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
    let bright = context.clone();
    world.raw_set(
        "brightness",
        lua.create_function(move |_, (x, y, z): (f64, f64, f64)| {
            bright.state.borrow_mut().reads_world = true;
            let view = bright.view.borrow();
            let (Some(world), true) = (&view.blocks, view.in_world) else {
                return Ok(None);
            };
            let (Some(x), Some(y), Some(z)) = (coordinate(x), coordinate(y), coordinate(z)) else {
                return Ok(None);
            };
            Ok(world.light(x, y, z).map(|(block, sky)| {
                crate::lighting::display_brightness(
                    block.max(sky.saturating_sub(view.darkness)),
                    view.player.dimension,
                )
            }))
        })?,
    )?;
    let climate = context.clone();
    world.raw_set(
        "biome",
        lua.create_function(move |lua, (x, z): (f64, f64)| {
            let view = climate.view.borrow();
            let (Some(x), Some(z), Some(climate), true) =
                (coordinate(x), coordinate(z), &view.climate, view.in_world)
            else {
                return Ok(MultiValue::new());
            };
            if view.player.dimension < 0 {
                // BiomeGenHell, the same everywhere.
                return ("Hell", 1., 0.).into_lua_multi(lua);
            }
            let (temperature, humidity) = climate.at(x, z);
            (
                Biome::at(temperature, humidity).name(),
                temperature,
                humidity,
            )
                .into_lua_multi(lua)
        })?,
    )?;
    let heights = context.clone();
    world.raw_set(
        "height",
        lua.create_function(move |_, (x, z, solid): (f64, f64, Option<bool>)| {
            heights.state.borrow_mut().reads_world = true;
            let view = heights.view.borrow();
            let (Some(x), Some(z), Some(world), true) =
                (coordinate(x), coordinate(z), &view.blocks, view.in_world)
            else {
                return Ok(None);
            };
            let Some(chunk) = world.chunks.get(&(x >> 4, z >> 4)) else {
                return Ok(None);
            };
            let counts = |id: u8| {
                id != 0
                    && (!solid.unwrap_or(false)
                        || crate::registry::block(id).is_some_and(|block| block.solid))
            };
            let top = chunk
                .column(x & 15, z & 15)
                .iter()
                .rposition(|id| counts(*id));
            Ok(Some(top.map_or(0, |y| y + 1)))
        })?,
    )?;
    let rays = context.clone();
    world.raw_set(
        "raycast",
        lua.create_function(
            move |lua,
                  (x, y, z, dx, dy, dz, reach, options): (
                f64,
                f64,
                f64,
                f64,
                f64,
                f64,
                Option<f64>,
                Option<Table>,
            )| {
                let liquids = match &options {
                    Some(options) => options.get::<Option<bool>>("liquids")?.unwrap_or(false),
                    None => false,
                };
                let direction = DVec3::new(dx, dy, dz);
                let reach = reach.unwrap_or(5.);
                if !reach.is_finite() {
                    return Err(mlua::Error::runtime("a ray reaches from 0 to 128 blocks"));
                }
                let reach = reach.clamp(0., MAX_RAY);
                let (Some(from), Some(direction), Some(terrain)) =
                    (place([x, y, z]), direction.try_normalize(), rays.terrain())
                else {
                    return Ok(None);
                };
                let Some(hit) =
                    crate::targeting::trace(&terrain, from, from + direction * reach, liquids)
                else {
                    return Ok(None);
                };
                let row = lua.create_table_with_capacity(0, 10)?;
                row.raw_set("x", hit.pos.x)?;
                row.raw_set("y", hit.pos.y)?;
                row.raw_set("z", hit.pos.z)?;
                row.raw_set("id", hit.state.0)?;
                row.raw_set("metadata", hit.state.1)?;
                row.raw_set("side", SIDES[usize::from(hit.face.min(5))])?;
                row.raw_set("distance", hit.distance)?;
                let at = from + direction * hit.distance;
                row.raw_set("hit_x", at.x)?;
                row.raw_set("hit_y", at.y)?;
                row.raw_set("hit_z", at.z)?;
                Ok(Some(row))
            },
        )?,
    )?;
    let shapes = context.clone();
    world.raw_set(
        "boxes",
        lua.create_function(move |lua, (x, y, z): (f64, f64, f64)| {
            let (Some(x), Some(y), Some(z), Some(terrain)) = (
                coordinate(x),
                coordinate(y),
                coordinate(z),
                shapes.terrain(),
            ) else {
                return Ok(None);
            };
            if !terrain.chunks.contains_key(&(x >> 4, z >> 4)) {
                return Ok(None);
            }
            let list = lua.create_table()?;
            for bounds in terrain.collision(IVec3::new(x, y, z)) {
                let row = lua.create_table_with_capacity(6, 0)?;
                for number in bounds
                    .min
                    .to_array()
                    .into_iter()
                    .chain(bounds.max.to_array())
                {
                    row.raw_push(number)?;
                }
                list.raw_push(row)?;
            }
            Ok(Some(list))
        })?,
    )?;
    let touching = context.clone();
    world.raw_set(
        "collides",
        lua.create_function(
            move |_, (x0, y0, z0, x1, y1, z1): (f64, f64, f64, f64, f64, f64)| {
                let (Some(a), Some(b)) = (place([x0, y0, z0]), place([x1, y1, z1])) else {
                    return Ok(None);
                };
                let body = BoundingBox {
                    min: a.min(b),
                    max: a.max(b),
                };
                if body.size().max_element() > MAX_BOX {
                    return Err(mlua::Error::runtime(
                        "a box to ask about is at most 16 blocks a side",
                    ));
                }
                let Some(terrain) = touching.terrain() else {
                    return Ok(None);
                };
                if !terrain.area_loaded(body.min, body.max) {
                    return Ok(None);
                }
                // A fence's box reaches half a block over its own.
                let (low, high) = (
                    body.min.floor().as_ivec3() - IVec3::Y,
                    body.max.floor().as_ivec3(),
                );
                for x in low.x..=high.x {
                    for y in low.y.max(0)..=high.y.min(127) {
                        for z in low.z..=high.z {
                            if terrain
                                .collision(IVec3::new(x, y, z))
                                .any(|bounds| bounds.intersects(body))
                            {
                                return Ok(Some(true));
                            }
                        }
                    }
                }
                Ok(Some(false))
            },
        )?,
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
                asked: None,
                stale: true,
            });
            Ok(Handle {
                texture: slot.id,
                width: side,
                height: side,
                filter: Cell::default(),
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
        lua.create_function(move |lua, kinds: Value| {
            // A row is a table to make, and there may be thousands: those not asked for are
            // passed over before that.
            let kinds: Option<Vec<String>> = match kinds {
                Value::Nil => None,
                Value::String(kind) => Some(vec![kind.to_str()?.to_owned()]),
                Value::Table(kinds) => Some(kinds.sequence_values().collect::<mlua::Result<_>>()?),
                _ => {
                    return Err(mlua::Error::runtime(
                        "the kinds of entity to list are a string or a list of them",
                    ));
                }
            };
            listing.state.borrow_mut().reads_entities = true;
            let view = listing.view.borrow();
            let list = lua.create_table()?;
            if !view.in_world {
                return Ok(list);
            }
            for entity in &view.entities {
                if kinds
                    .as_ref()
                    .is_some_and(|kinds| !kinds.iter().any(|kind| kind == entity.kind))
                {
                    continue;
                }
                list.raw_push(entity_row(lua, entity)?)?;
            }
            Ok(list)
        })?,
    )?;
    oxide.raw_set("entities", entities)
}
