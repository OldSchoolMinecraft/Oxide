//! `oxide.player`: the local player. Reading gives nothing outside a world. A mod changes how
//! the player moves by saying how it should be, not by moving them: the game's own physics
//! does the rest, so what several mods say can be put together and taken back.

use mlua::{IntoLuaMulti, Lua, Table};

use super::Context;
use crate::modding::mod_events::{
    MAX_COMMANDS, ModCommand, MovementChange, PlayerView, next_sequence,
};

/// A function returning what `read` takes from the player, or nothing outside a world.
fn reader<R: IntoLuaMulti + 'static>(
    lua: &Lua,
    context: &Context,
    read: fn(&PlayerView) -> R,
) -> mlua::Result<mlua::Function> {
    let view = context.view.clone();
    lua.create_function(move |lua, ()| {
        let view = view.borrow();
        if view.in_world {
            read(&view.player).into_lua_multi(lua)
        } else {
            Ok(mlua::MultiValue::new())
        }
    })
}

/// A number from a script's table, kept between `low` and `high`.
fn number(table: &Table, key: &str, low: f64, high: f64) -> mlua::Result<Option<f64>> {
    match table.get::<Option<f64>>(key)? {
        Some(value) if !value.is_finite() => Err(mlua::Error::runtime(format!(
            "{key} is a number from {low} to {high}"
        ))),
        value => Ok(value.map(|value| value.clamp(low, high))),
    }
}

/// The keys `set_movement` takes; another is a mistake worth hearing of.
const MOVEMENT: [&str; 11] = [
    "speed",
    "fly_speed",
    "jump",
    "gravity",
    "step",
    "fly",
    "fall_damage",
    "dig",
    "reach",
    "drown",
    "fireproof",
];

fn movement(table: &Table) -> mlua::Result<MovementChange> {
    for pair in table.pairs::<mlua::Value, mlua::Value>() {
        let key = pair?.0;
        if !key
            .as_string()
            .and_then(|key| key.to_str().ok().map(|key| MOVEMENT.contains(&&*key)))
            .unwrap_or(false)
        {
            return Err(mlua::Error::runtime(format!(
                "the player's movement has {}; not {}",
                MOVEMENT.join(", "),
                key.to_string()?
            )));
        }
    }
    Ok(MovementChange {
        speed: number(table, "speed", 0., 10.)?,
        fly_speed: number(table, "fly_speed", 0., 10.)?,
        jump: number(table, "jump", 0., 10.)?,
        gravity: number(table, "gravity", 0., 10.)?,
        step: number(table, "step", 0., 2.)?.map(|step| step as f32),
        fly: table.get("fly")?,
        fall_damage: table.get("fall_damage")?,
        dig: number(table, "dig", 0., 10.)?,
        reach: number(table, "reach", 1., 32.)?,
        drown: table.get("drown")?,
        fireproof: table.get("fireproof")?,
    })
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let player = lua.create_table()?;
    player.raw_set(
        "position",
        reader(lua, context, |p| {
            (p.position[0], p.position[1], p.position[2])
        })?,
    )?;
    player.raw_set("look", reader(lua, context, |p| (p.yaw, p.pitch))?)?;
    player.raw_set(
        "velocity",
        reader(lua, context, |p| {
            (p.velocity[0], p.velocity[1], p.velocity[2])
        })?,
    )?;
    player.raw_set("on_ground", reader(lua, context, |p| p.on_ground)?)?;
    player.raw_set("health", reader(lua, context, |p| p.health)?)?;
    player.raw_set("dimension", reader(lua, context, |p| p.dimension)?)?;
    player.raw_set("sneaking", reader(lua, context, |p| p.sneaking)?)?;
    player.raw_set("sprinting", reader(lua, context, |p| p.sprinting)?)?;
    player.raw_set("flying", reader(lua, context, |p| p.flying)?)?;
    player.raw_set("can_fly", reader(lua, context, |p| p.can_fly)?)?;
    let state = context.state.clone();
    player.raw_set(
        "set_sprinting",
        lua.create_function(move |_, sprinting: Option<bool>| {
            state.borrow_mut().sprint = sprinting.map(|sprinting| (next_sequence(), sprinting));
            Ok(())
        })?,
    )?;
    let state = context.state.clone();
    player.raw_set(
        "set_movement",
        lua.create_function(move |_, changes: Option<Table>| {
            let changes = changes.as_ref().map(movement).transpose()?;
            state.borrow_mut().movement = changes.map(|changes| (next_sequence(), changes));
            Ok(())
        })?,
    )?;
    let flight = context.clone();
    player.raw_set(
        "set_flying",
        lua.create_function(move |_, flying: bool| {
            let mut state = flight.state.borrow_mut();
            let allowed = {
                let view = flight.view.borrow();
                let mine = state.movement.and_then(|(_, change)| change.fly);
                view.in_world && mine.unwrap_or(view.player.can_fly)
            };
            if !allowed || state.commands.len() >= MAX_COMMANDS {
                return Ok(false);
            }
            state.commands.push(ModCommand::Fly(flying));
            Ok(true)
        })?,
    )?;
    let state = context.state.clone();
    player.raw_set(
        "set_sneaking",
        lua.create_function(move |_, sneaking: Option<bool>| {
            state.borrow_mut().sneak = sneaking.map(|sneaking| (next_sequence(), sneaking));
            Ok(())
        })?,
    )?;
    oxide.raw_set("player", player)
}
