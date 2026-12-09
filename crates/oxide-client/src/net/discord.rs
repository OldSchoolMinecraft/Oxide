//! Discord Rich Presence: what the player is doing, shown on their Discord profile.
//!
//! The Discord desktop app listens on a local pipe (`discord-ipc-0` to `-9`). A client sends
//! frames there: a little-endian opcode and length, then JSON. The first is a handshake naming
//! the application, and `SET_ACTIVITY` commands follow. Nothing leaves the machine from here;
//! Discord itself publishes the activity.
//!
//! The talking happens on a thread of its own (`run`), so a Discord that is absent, slow or
//! closing never holds up a frame. It looks for Discord again every `RETRY`, and pings it so a
//! restarted Discord is noticed and told the activity again.
//!
//! The application. An activity belongs to a Discord application, made at
//! <https://discord.com/developers/applications>; its name is the "Playing ..." title, and
//! the picture is its Rich Presence art asset named `LARGE_IMAGE`
//! (`assets/discord-presence.png` here), or its icon if it has no such asset. Its ID is read
//! from, in order, the `OXIDE_DISCORD_APP_ID` environment variable, `discord-app-id.txt` in
//! the data folder, and `APPLICATION_ID` below: Oxide's own, unless a build names another
//! with the same variable. Were there none there would be no presence: the game says so on
//! Oxide Settings (`Presence::needs_application`), and looks for an ID again every `RETRY`,
//! so one put in the data folder while the game runs is taken up.
use std::{
    io::{Read, Write},
    sync::mpsc,
    time::Duration,
};

/// Oxide's Discord application, unless a build names another.
const APPLICATION_ID: &str = match option_env!("OXIDE_DISCORD_APP_ID") {
    Some(id) => id,
    None => OXIDE_APPLICATION,
};
/// The application Oxide is on Discord: an ID is public, as the name it shows is.
const OXIDE_APPLICATION: &str = "1579530089236930771";
/// The key of the application's art asset every activity shows as its picture. Discord
/// resolves it among the application's own assets, and falls back to its icon without one.
const LARGE_IMAGE: &str = "oxide";
/// How often Discord is looked for while it is not there, and pinged while it is.
const RETRY: Duration = Duration::from_secs(15);
/// Discord takes five activities in twenty seconds; changes closer together than this wait.
const SPACING: Duration = Duration::from_secs(4);
/// No frame Discord sends is anywhere near this long.
const MAX_FRAME: usize = 64 * 1024;
/// What an activity's lines may hold: 128 UTF-16 units.
const MAX_TEXT: usize = 128;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

/// What the profile shows under the application's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    /// The first line: "Playing singleplayer".
    pub details: String,
    /// The second line, empty for none: the world or the server.
    pub state: String,
    /// When this began, in seconds since 1970, from which Discord counts "elapsed".
    pub start: u64,
}

/// Where the player is, as far as an activity says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place<'a> {
    Menus,
    Singleplayer {
        world: &'a str,
        nether: bool,
        creative: bool,
    },
    Multiplayer {
        server: &'a str,
    },
}

impl Activity {
    /// The activity for `place`, begun at `start`. Only `detailed` names the world or the
    /// server: an address is not everyone's to see.
    pub fn of(place: Place<'_>, detailed: bool, start: u64) -> Self {
        let (details, state) = match place {
            Place::Menus => ("In the menus".to_owned(), String::new()),
            Place::Singleplayer {
                world,
                nether,
                creative,
            } => {
                let mode = if creative { "Creative" } else { "Survival" };
                let realm = if nether { ", in the Nether" } else { "" };
                let state = if detailed && !world.trim().is_empty() {
                    format!("{} ({mode}{realm})", world.trim())
                } else {
                    format!("{mode}{realm}")
                };
                ("Playing singleplayer".to_owned(), state)
            }
            Place::Multiplayer { server } => {
                let state = if detailed {
                    server.trim().to_owned()
                } else {
                    String::new()
                };
                ("Playing multiplayer".to_owned(), state)
            }
        };
        Self {
            details,
            state,
            start,
        }
    }
}

/// A valid application ID: a Discord snowflake, all digits.
fn valid_id(id: &str) -> bool {
    (15..=21).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The first usable ID among the places one may be given.
fn pick_id(candidates: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    candidates
        .into_iter()
        .flatten()
        .map(|id| id.trim().to_owned())
        .find(|id| valid_id(id))
}

/// The Discord application this client reports as, if one is configured.
pub fn application_id() -> Option<String> {
    pick_id([
        std::env::var("OXIDE_DISCORD_APP_ID").ok(),
        crate::fs::read_to_string(crate::settings::root().join("discord-app-id.txt")).ok(),
        Some(APPLICATION_ID.to_owned()),
    ])
}

/// One line of an activity as Discord takes it: at least two characters, at most 128 units.
fn line(text: &str) -> Option<String> {
    let text = text.trim();
    let mut kept = String::new();
    let mut units = 0;
    for c in text.chars().filter(|c| !c.is_control()) {
        units += c.len_utf16();
        if units > MAX_TEXT {
            break;
        }
        kept.push(c);
    }
    (kept.chars().count() >= 2).then_some(kept)
}

/// The `SET_ACTIVITY` command for `activity`, or the one that clears it.
fn activity_command(activity: Option<&Activity>, pid: u32, nonce: u64) -> serde_json::Value {
    let activity = activity.map_or(serde_json::Value::Null, |a| {
        let mut shown = serde_json::json!({
            "timestamps": { "start": a.start },
            "assets": { "large_image": LARGE_IMAGE },
            "buttons": [{
                "label": "Get Oxide",
                "url": "https://github.com/OldSchoolMinecraft/Oxide",
            }],
        });
        if let Some(details) = line(&a.details) {
            shown["details"] = details.into();
        }
        if let Some(state) = line(&a.state) {
            shown["state"] = state.into();
        }
        shown
    });
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": activity },
        "nonce": nonce.to_string(),
    })
}

fn write_frame(pipe: &mut impl Write, opcode: u32, payload: &[u8]) -> std::io::Result<()> {
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    pipe.write_all(&frame)?;
    pipe.flush()
}

fn read_frame(pipe: &mut impl Read) -> std::io::Result<(u32, Vec<u8>)> {
    let mut header = [0; 8];
    pipe.read_exact(&mut header)?;
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if length > MAX_FRAME {
        return Err(std::io::Error::other("Discord sent an oversized frame"));
    }
    let mut payload = vec![0; length];
    pipe.read_exact(&mut payload)?;
    Ok((opcode, payload))
}

/// Reads until a frame that answers a command, answering Discord's own pings on the way.
fn read_answer(pipe: &mut (impl Read + Write)) -> std::io::Result<serde_json::Value> {
    loop {
        let (opcode, payload) = read_frame(pipe)?;
        match opcode {
            PING => write_frame(pipe, PONG, &payload)?,
            PONG => return Ok(serde_json::Value::Null),
            CLOSE => {
                let reason = String::from_utf8_lossy(&payload).into_owned();
                return Err(std::io::Error::other(format!("Discord closed: {reason}")));
            }
            _ => {
                return serde_json::from_slice(&payload).map_err(std::io::Error::other);
            }
        }
    }
}

/// The handshake: Discord answers READY, or closes on an application it does not know.
fn handshake(pipe: &mut (impl Read + Write), id: &str) -> std::io::Result<()> {
    let hello = serde_json::json!({ "v": 1, "client_id": id }).to_string();
    write_frame(pipe, HANDSHAKE, hello.as_bytes())?;
    let answer = read_answer(pipe)?;
    if answer["evt"] == "READY" {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "Discord did not accept the application: {answer}"
        )))
    }
}

fn send_activity(
    pipe: &mut (impl Read + Write),
    activity: Option<&Activity>,
    nonce: u64,
) -> std::io::Result<()> {
    let command = activity_command(activity, std::process::id(), nonce).to_string();
    write_frame(pipe, FRAME, command.as_bytes())?;
    let answer = read_answer(pipe)?;
    if answer["evt"] == "ERROR" {
        // Discord refused this activity; the pipe itself is fine.
        eprintln!("Discord presence: {}", answer["data"]["message"]);
    }
    Ok(())
}

fn ping(pipe: &mut (impl Read + Write)) -> std::io::Result<()> {
    write_frame(pipe, PING, b"{}")?;
    read_answer(pipe).map(drop)
}

/// The pipe Discord listens on, the first of its ten that opens.
#[cfg(windows)]
fn connect() -> Option<std::fs::File> {
    (0..10).find_map(|n| {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!(r"\\.\pipe\discord-ipc-{n}"))
            .ok()
    })
}

/// The socket Discord listens on: in the runtime or temporary folder, or where a Flatpak or
/// Snap install keeps its own.
#[cfg(unix)]
fn connect() -> Option<std::os::unix::net::UnixStream> {
    let folders: Vec<std::path::PathBuf> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(|key| std::env::var_os(key).map(std::path::PathBuf::from))
        .chain([std::path::PathBuf::from("/tmp")])
        .flat_map(|folder| {
            [
                folder.clone(),
                folder.join("app/com.discordapp.Discord"),
                folder.join("snap.discord"),
            ]
        })
        .collect();
    folders.iter().find_map(|folder| {
        (0..10).find_map(|n| {
            let stream =
                std::os::unix::net::UnixStream::connect(folder.join(format!("discord-ipc-{n}")))
                    .ok()?;
            // A Discord that stops answering must not hold the thread for good.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
            Some(stream)
        })
    })
}

/// The thread: keeps Discord showing the last activity it was handed, until the sender goes.
fn run(id: String, wanted: mpsc::Receiver<Option<Activity>>) {
    let mut pipe = None;
    let mut target: Option<Activity> = None;
    // What Discord was last told, once it has been told anything on this pipe.
    let mut shown: Option<Option<Activity>> = None;
    let mut refused = false;
    let mut nonce = 0_u64;
    let mut last_sent: Option<std::time::Instant> = None;
    loop {
        // A change Discord has not been told waits out the spacing; otherwise the thread
        // sleeps until the next change, waking now and then to look for or ping Discord.
        let pending = pipe.is_some() && shown.as_ref() != Some(&target);
        let wait = if pending {
            last_sent.map_or(Duration::ZERO, |at| SPACING.saturating_sub(at.elapsed()))
        } else {
            RETRY
        };
        let idle = match wanted.recv_timeout(wait) {
            Ok(activity) => {
                target = activity;
                false
            }
            Err(mpsc::RecvTimeoutError::Timeout) => true,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        // Only the newest of a burst matters.
        loop {
            match wanted.try_recv() {
                Ok(activity) => target = activity,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if pipe.is_none() {
            // Nothing to show: no need for Discord at all.
            if target.is_none() {
                continue;
            }
            let Some(mut opened) = connect() else {
                continue;
            };
            match handshake(&mut opened, &id) {
                Ok(()) => {
                    pipe = Some(opened);
                    shown = None;
                    refused = false;
                }
                Err(error) => {
                    if !std::mem::replace(&mut refused, true) {
                        eprintln!("Discord presence: {error}");
                    }
                    continue;
                }
            }
        }
        let Some(open) = pipe.as_mut() else {
            continue;
        };
        let result = if shown.as_ref() != Some(&target) {
            if last_sent.is_some_and(|at| at.elapsed() < SPACING) {
                continue;
            }
            nonce += 1;
            last_sent = Some(std::time::Instant::now());
            let sent = send_activity(open, target.as_ref(), nonce);
            if sent.is_ok() {
                shown = Some(target.clone());
            }
            sent
        } else if idle {
            ping(open)
        } else {
            Ok(())
        };
        if result.is_err() {
            // Discord went away; it is looked for again, and told again.
            pipe = None;
        }
    }
}

/// The presence shown on Discord, as the game sets it.
pub struct Presence {
    /// The thread's inbox, once the first activity started it.
    thread: Option<mpsc::Sender<Option<Activity>>>,
    /// No application was configured when one was last looked for, and when that was.
    unavailable: Option<std::time::Instant>,
    /// The thread could not be started at all: nothing is tried again.
    broken: bool,
    last: Option<Activity>,
    /// Where the application's ID is looked for: `application_id`, but for a test.
    application: fn() -> Option<String>,
}

impl Presence {
    pub fn new() -> Self {
        Self::of(application_id)
    }

    fn of(application: fn() -> Option<String>) -> Self {
        Self {
            thread: None,
            unavailable: None,
            broken: false,
            last: None,
            application,
        }
    }

    /// Whether there is something to show and no Discord application to show it as: the one
    /// thing a presence needs that the game cannot supply itself.
    pub fn needs_application(&self) -> bool {
        self.unavailable.is_some()
    }

    /// Shows `activity` (none clears it). Cheap to call with what is already shown.
    pub fn set(&mut self, activity: Option<Activity>) {
        if self.broken || (self.thread.is_some() && activity == self.last) {
            return;
        }
        if self.thread.is_none() {
            // Nothing was ever shown, so there is nothing to clear, and nothing is missing.
            if activity.is_none() {
                self.unavailable = None;
                return;
            }
            // An application that was not there is looked for again now and then.
            if self.unavailable.is_some_and(|at| at.elapsed() < RETRY) {
                return;
            }
            let Some(id) = (self.application)() else {
                if self.unavailable.is_none() {
                    println!(
                        "Discord presence is off: no application ID (set OXIDE_DISCORD_APP_ID, \
                         or put it in discord-app-id.txt in the data folder)"
                    );
                }
                self.unavailable = Some(std::time::Instant::now());
                return;
            };
            self.unavailable = None;
            let (sender, receiver) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("discord-presence".into())
                .spawn(move || run(id, receiver));
            if spawned.is_err() {
                self.broken = true;
                return;
            }
            self.thread = Some(sender);
        }
        if let Some(thread) = &self.thread
            && thread.send(activity.clone()).is_err()
        {
            self.thread = None;
        }
        self.last = activity;
    }
}

impl Default for Presence {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
