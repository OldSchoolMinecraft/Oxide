//! `oxide.commands`: chat commands of the mod's own. A line the player types that begins with
//! `/` and a command's name is the mod's: it is answered here and sent nowhere. Any mod may
//! add commands; where two add the same name, the one that started first answers it.

use mlua::{Function, Lua, Table};

use super::Context;
use crate::modding::mod_events::MAX_CHAT_COMMANDS;

/// The client's own command, which no mod can take.
const OWN: &str = "mods";

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name != OWN
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let commands = lua.create_table()?;
    let adding = context.clone();
    commands.raw_set(
        "add",
        lua.create_function(
            move |_, (name, run, help): (String, Function, Option<String>)| {
                if !valid_name(&name) {
                    return Err(mlua::Error::runtime(format!(
                        "a command's name is 1 to 32 of a-z, 0-9, _ and -, and not \"{OWN}\"; \"{name}\" is not"
                    )));
                }
                let help: String = help
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect();
                let mut callbacks = adding.callbacks.borrow_mut();
                if let Some(command) = callbacks.chat_commands.iter_mut().find(|c| c.0 == name) {
                    // Added again, as a reloaded script does: the new function answers it.
                    *command = (name, help, run);
                    return Ok(());
                }
                if callbacks.chat_commands.len() >= MAX_CHAT_COMMANDS {
                    return Err(mlua::Error::runtime(format!(
                        "a mod has at most {MAX_CHAT_COMMANDS} commands"
                    )));
                }
                callbacks.chat_commands.push((name, help, run));
                Ok(())
            },
        )?,
    )?;
    let removing = context.clone();
    commands.raw_set(
        "remove",
        lua.create_function(move |_, name: String| {
            let mut callbacks = removing.callbacks.borrow_mut();
            let before = callbacks.chat_commands.len();
            callbacks.chat_commands.retain(|command| command.0 != name);
            Ok(callbacks.chat_commands.len() < before)
        })?,
    )?;
    oxide.raw_set("commands", commands)?;
    Ok(())
}
