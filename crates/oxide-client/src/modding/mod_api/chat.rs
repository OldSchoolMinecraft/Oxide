//! `oxide.chat`: a line for the player's own chat, or one sent as the player. Chat that
//! arrives is the `chat` event.

use mlua::{Lua, Table};

use super::Context;
use crate::modding::mod_events::{CHAT_SEND_RATE, MAX_COMMANDS, ModCommand};

/// Beta's chat packet carries at most this many characters.
const CHAT_CHARS: usize = 100;
const PRINT_CHARS: usize = 256;

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let chat = lua.create_table()?;
    let state = context.state.clone();
    chat.raw_set(
        "print",
        lua.create_function(move |_, text: String| {
            let text: String = text
                .chars()
                .filter(|c| !c.is_control())
                .take(PRINT_CHARS)
                .collect();
            let mut state = state.borrow_mut();
            if state.commands.len() < MAX_COMMANDS {
                state.commands.push(ModCommand::ChatPrint(text));
            }
            Ok(())
        })?,
    )?;
    let sent = context.clone();
    chat.raw_set(
        "send",
        lua.create_function(move |_, text: String| {
            // What the server would refuse or read as formatting is left out: control
            // characters, and each colour code with its sign.
            let mut clean = String::new();
            let mut letters = text.chars().filter(|c| !c.is_control());
            while let Some(letter) = letters.next() {
                if letter == '§' {
                    letters.next();
                } else if clean.chars().count() < CHAT_CHARS {
                    clean.push(letter);
                }
            }
            let text = clean.trim().to_owned();
            if text.is_empty() {
                return Ok(false);
            }
            let now = sent.view.borrow().now;
            let mut state = sent.state.borrow_mut();
            if !sent.view.borrow().in_world
                || !state.chat_rate.allow(now, 10., CHAT_SEND_RATE)
                || state.commands.len() >= MAX_COMMANDS
            {
                return Ok(false);
            }
            state.commands.push(ModCommand::ChatSend(text));
            Ok(true)
        })?,
    )?;
    oxide.raw_set("chat", chat)
}
