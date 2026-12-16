//! `oxide.api`, `oxide.mod`, `oxide.has`, `oxide.blocked`, `oxide.events`, `oxide.timer`
//! and `oxide.log`: what every mod has whatever else it uses.

use mlua::{Function, Lua, Table, Value, Variadic};

use super::{Context, Timer, convert, registry};
use crate::modding::{
    mod_events::{
        EVENTS, LOG_RATE, Level, MAX_COMMANDS, MAX_SUBSCRIPTIONS, MAX_TIMERS, ModCommand,
    },
    mod_pack::{API_VERSION, valid_id},
};

/// Whether `name` is the part of a mod's own event after its id.
fn event_word(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let api = lua.create_table()?;
    api.raw_set("major", API_VERSION.0)?;
    api.raw_set("minor", API_VERSION.1)?;
    api.raw_set("version", format!("{}.{}", API_VERSION.0, API_VERSION.1))?;
    oxide.raw_set("api", api)?;

    let this = lua.create_table()?;
    {
        let state = context.state.borrow();
        this.raw_set("id", state.id.as_str())?;
        this.raw_set("name", state.name.as_str())?;
        this.raw_set("version", state.version.as_str())?;
    }
    oxide.raw_set("mod", this)?;

    oxide.raw_set(
        "has",
        lua.create_function(|_, name: String| Ok(registry::has(&name)))?,
    )?;
    // Nothing blocks a feature yet: a server's blocks arrive with the mod protocol.
    oxide.raw_set(
        "blocked",
        lua.create_function(|_, _name: String| Ok(Value::Nil))?,
    )?;

    let events = lua.create_table()?;
    let callbacks = context.callbacks.clone();
    events.raw_set(
        "on",
        lua.create_function(move |_, (name, function): (String, Function)| {
            // Another mod's events are its id, a colon and a name: it need not be running.
            let theirs = name
                .split_once(':')
                .is_some_and(|(id, name)| valid_id(id) && event_word(name));
            if !theirs && !EVENTS.contains(&name.as_str()) {
                return Err(mlua::Error::runtime(format!(
                    "there is no event \"{name}\"; the events are {}, and other mods' as \"their.id:event\"",
                    EVENTS.join(", ")
                )));
            }
            let mut callbacks = callbacks.borrow_mut();
            if callbacks.handlers.len() >= MAX_SUBSCRIPTIONS {
                return Err(mlua::Error::runtime(format!(
                    "a mod listens to at most {MAX_SUBSCRIPTIONS} events"
                )));
            }
            let handle = callbacks.handle();
            callbacks.handlers.push((handle, name, function));
            Ok(handle)
        })?,
    )?;
    let callbacks = context.callbacks.clone();
    events.raw_set(
        "off",
        lua.create_function(move |_, handle: u32| {
            let mut callbacks = callbacks.borrow_mut();
            let before = callbacks.handlers.len();
            callbacks.handlers.retain(|(other, _, _)| *other != handle);
            Ok(callbacks.handlers.len() != before)
        })?,
    )?;
    let telling = context.clone();
    events.raw_set(
        "emit",
        lua.create_function(move |_, (name, data): (String, Value)| {
            if !event_word(&name) {
                return Err(mlua::Error::runtime(
                    "a mod's event has a name of 1 to 64 letters, digits, _, - and dots; its id is put before it",
                ));
            }
            let data = convert::to_json(&data)?;
            let mut state = telling.state.borrow_mut();
            if state.commands.len() >= MAX_COMMANDS {
                return Ok(false);
            }
            let name = format!("{}:{name}", state.id);
            state.commands.push(ModCommand::Emit(name, data));
            Ok(true)
        })?,
    )?;
    oxide.raw_set("events", events)?;

    let timer = lua.create_table()?;
    for (name, repeats) in [("after", false), ("every", true)] {
        let context = context.clone();
        timer.raw_set(
            name,
            lua.create_function(move |_, (seconds, function): (f64, Function)| {
                if !(0. ..=86_400.).contains(&seconds) {
                    return Err(mlua::Error::runtime(
                        "a timer waits from 0 to 86400 seconds",
                    ));
                }
                // No timer runs more often than the game ticks.
                let seconds = if repeats { seconds.max(0.05) } else { seconds };
                let now = context.view.borrow().now;
                let mut callbacks = context.callbacks.borrow_mut();
                if callbacks.timers.len() >= MAX_TIMERS {
                    return Err(mlua::Error::runtime(format!(
                        "a mod holds at most {MAX_TIMERS} timers"
                    )));
                }
                let handle = callbacks.handle();
                callbacks.timers.push(Timer {
                    handle,
                    due: now + seconds,
                    every: repeats.then_some(seconds),
                    function,
                });
                Ok(handle)
            })?,
        )?;
    }
    let callbacks = context.callbacks.clone();
    timer.raw_set(
        "cancel",
        lua.create_function(move |_, handle: u32| {
            let mut callbacks = callbacks.borrow_mut();
            let before = callbacks.timers.len();
            callbacks.timers.retain(|timer| timer.handle != handle);
            Ok(callbacks.timers.len() != before)
        })?,
    )?;
    let view = context.view.clone();
    timer.raw_set(
        "now",
        lua.create_function(move |_, ()| Ok(view.borrow().now))?,
    )?;
    oxide.raw_set("timer", timer)?;

    let log = lua.create_table()?;
    for (name, level) in [
        ("info", Level::Info),
        ("warn", Level::Warn),
        ("error", Level::Error),
    ] {
        log.raw_set(name, logger(lua, context, level)?)?;
    }
    oxide.raw_set("log", log)?;
    Ok(())
}

/// A function that writes its arguments to the mod's log as one line, as `print` joins them.
fn logger(lua: &Lua, context: &Context, level: Level) -> mlua::Result<Function> {
    let context = context.clone();
    lua.create_function(move |_, values: Variadic<Value>| {
        let now = context.view.borrow().now;
        let mut state = context.state.borrow_mut();
        if !state.log_rate.allow(now, 1., LOG_RATE) {
            if !state.log_rate.warned {
                state.log_rate.warned = true;
                state.log.push((
                    Level::Warn,
                    format!("more than {LOG_RATE} log lines in a second; the rest are dropped"),
                ));
            }
            return Ok(());
        }
        drop(state);
        let mut line = String::new();
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                line.push(' ');
            }
            // `__tostring` may run the mod's own code, so nothing is borrowed here.
            line.push_str(&value.to_string()?);
            if line.len() > 4000 {
                break;
            }
        }
        context.state.borrow_mut().log.push((level, line));
        Ok(())
    })
}

/// `print`, which goes to the mod's log.
pub(super) fn print(lua: &Lua, context: &Context) -> mlua::Result<Function> {
    logger(lua, context, Level::Info)
}
