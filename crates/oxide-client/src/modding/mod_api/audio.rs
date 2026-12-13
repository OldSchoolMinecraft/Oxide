//! `oxide.audio`: the game's own sounds, played where a mod says. A mod has no sounds of its
//! own yet.

use mlua::{Lua, Table};

use super::Context;
use crate::modding::mod_events::{SOUND_RATE, SoundRequest};

/// A sound's name is Beta's: words of letters and digits joined by dots.
fn sound_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let audio = lua.create_table()?;
    let playing = context.clone();
    audio.raw_set(
        "play",
        lua.create_function(move |_, (name, options): (String, Option<Table>)| {
            if !sound_name(&name) {
                return Err(mlua::Error::runtime(format!(
                    "\"{name}\" is not a sound's name, such as \"random.click\""
                )));
            }
            let number = |key: &str| -> mlua::Result<Option<f64>> {
                match &options {
                    Some(options) => Ok(options
                        .get::<Option<f64>>(key)?
                        .filter(|value| value.is_finite())),
                    None => Ok(None),
                }
            };
            let position = match (number("x")?, number("y")?, number("z")?) {
                (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                (None, None, None) => None,
                _ => {
                    return Err(mlua::Error::runtime(
                        "a sound's place is all of x, y and z, or none of them",
                    ));
                }
            };
            let volume = number("volume")?.unwrap_or(1.).clamp(0., 4.) as f32;
            let pitch = number("pitch")?.unwrap_or(1.).clamp(0.5, 2.) as f32;
            let view = playing.view.borrow();
            let mut state = playing.state.borrow_mut();
            if !view.in_world || !state.sound_rate.allow(view.now, 1., SOUND_RATE) {
                return Ok(false);
            }
            state.sounds.push(SoundRequest {
                name,
                volume,
                pitch,
                position,
            });
            Ok(true)
        })?,
    )?;
    oxide.raw_set("audio", audio)
}
