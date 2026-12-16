//! `oxide.audio`: the game's own sounds, played where a mod says, and sounds from the
//! mod's own pack that play over and over until they are stopped.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use mlua::{Lua, Table, UserData, UserDataMethods};

use super::Context;
use crate::modding::mod_events::{
    ClipRequest, LoopCommand, MAX_LOOPS, ModState, SOUND_RATE, SoundRequest,
};

/// A sound of the mod's that plays over and over, as its script holds it.
struct Loop {
    id: u32,
    state: Rc<RefCell<ModState>>,
    /// What was last asked of it: the same again is not asked twice.
    last: Cell<Option<(f32, f32)>>,
    stopped: Cell<bool>,
}

fn next_loop() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl UserData for Loop {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set", |_, this, (volume, pitch): (f64, Option<f64>)| {
            if this.stopped.get() {
                return Ok(());
            }
            let volume = if volume.is_finite() {
                volume.clamp(0., 4.) as f32
            } else {
                0.
            };
            let pitch = pitch
                .filter(|pitch| pitch.is_finite())
                .unwrap_or(1.)
                .clamp(0.25, 2.) as f32;
            if this.last.get() != Some((volume, pitch)) {
                this.last.set(Some((volume, pitch)));
                let mut state = this.state.borrow_mut();
                // What is waiting to be asked of it is out of date.
                state.loop_commands.retain(
                    |command| !matches!(command, LoopCommand::Set { id, .. } if *id == this.id),
                );
                state.loop_commands.push(LoopCommand::Set {
                    id: this.id,
                    volume,
                    pitch,
                });
            }
            Ok(())
        });
        methods.add_method("stop", |_, this, ()| {
            if !this.stopped.replace(true) {
                let mut state = this.state.borrow_mut();
                state.loops.retain(|id| *id != this.id);
                state.loop_commands.push(LoopCommand::Stop { id: this.id });
            }
            Ok(())
        });
    }
}

/// A sound's name is Beta's: words of letters and digits joined by dots.
fn sound_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// How a sound is to be played: its volume, its pitch and its place.
fn options(options: Option<&Table>) -> mlua::Result<(f32, f32, Option<[f64; 3]>)> {
    let number = |key: &str| -> mlua::Result<Option<f64>> {
        match options {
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
    Ok((
        number("volume")?.unwrap_or(1.).clamp(0., 4.) as f32,
        number("pitch")?.unwrap_or(1.).clamp(0.5, 2.) as f32,
        position,
    ))
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let audio = lua.create_table()?;
    let playing = context.clone();
    audio.raw_set(
        "play",
        lua.create_function(move |_, (name, how): (String, Option<Table>)| {
            if !sound_name(&name) {
                return Err(mlua::Error::runtime(format!(
                    "\"{name}\" is not a sound's name, such as \"random.click\""
                )));
            }
            let (volume, pitch, position) = options(how.as_ref())?;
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
    let own = context.clone();
    audio.raw_set(
        "play_file",
        lua.create_function(move |_, (path, how): (String, Option<Table>)| {
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            let Some(clip) = own.sounds.get(&name) else {
                return Err(mlua::Error::runtime(format!(
                    "the pack has no sound assets/{name}: a sound is an .ogg file under assets/"
                )));
            };
            let (volume, pitch, position) = options(how.as_ref())?;
            let view = own.view.borrow();
            let mut state = own.state.borrow_mut();
            if !view.in_world || !state.sound_rate.allow(view.now, 1., SOUND_RATE) {
                return Ok(false);
            }
            // The mod loaded again may have another sound under the name.
            let name = format!("{}/{:p}/{name}", state.id, Rc::as_ptr(&own.sounds));
            state.clips.push(ClipRequest {
                name,
                clip: clip.clone(),
                volume,
                pitch,
                position,
            });
            Ok(true)
        })?,
    )?;
    let looping = context.clone();
    audio.raw_set(
        "loop",
        lua.create_function(move |_, path: String| {
            let name = path.trim_start_matches("assets/").replace('\\', "/");
            let Some(clip) = looping.sounds.get(&name) else {
                return Err(mlua::Error::runtime(format!(
                    "the pack has no sound assets/{name}: a sound is an .ogg file under assets/"
                )));
            };
            let mut state = looping.state.borrow_mut();
            if state.loops.len() >= MAX_LOOPS {
                return Err(mlua::Error::runtime(format!(
                    "a mod has at most {MAX_LOOPS} sounds playing over and over"
                )));
            }
            let id = next_loop();
            state.loops.push(id);
            // Rain is heard through roofs and walls where audio is raytraced.
            let file = name.rsplit('/').next().unwrap_or_default();
            if file.starts_with("rain") {
                state.rain_loops.push(id);
            }
            state.loop_commands.push(LoopCommand::Start {
                id,
                clip: clip.clone(),
            });
            Ok(Loop {
                id,
                state: looping.state.clone(),
                last: Cell::new(None),
                stopped: Cell::new(false),
            })
        })?,
    )?;
    oxide.raw_set("audio", audio)
}
