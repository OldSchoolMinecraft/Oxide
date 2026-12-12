//! What passes between the game and a mod, as plain data: the view of the game a mod may
//! read, the events it is told of, and the changes it asks for. Nothing here holds a
//! reference into the game, so a script can keep none.

use winit::keyboard::KeyCode;

use super::{mod_store::Storage, mod_ui::DrawList};

/// The game's own controls a mod may ask about, by the names `oxide.input.is_down` takes.
pub const CONTROLS: [&str; 6] = ["forward", "back", "left", "right", "jump", "sneak"];

/// The local player, as the game last moved them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerView {
    /// The feet.
    pub position: [f64; 3],
    /// Degrees, as the server is told them.
    pub yaw: f32,
    pub pitch: f32,
    /// Blocks a tick.
    pub velocity: [f64; 3],
    pub on_ground: bool,
    pub health: i16,
    pub dimension: i8,
    /// Sneaking as the game has it now, a mod's override included.
    pub sneaking: bool,
}

/// What a mod may read of the game. The game fills it in before each batch of callbacks.
#[derive(Clone, Debug, PartialEq)]
pub struct HostView {
    /// Seconds since the host started.
    pub now: f64,
    pub username: String,
    /// The window in pixels, and in the GUI's units at its scale.
    pub window: (u32, u32),
    pub gui: (f32, f32),
    /// The screen shown over the game or in place of it; `None` while the player has control.
    pub screen: Option<&'static str>,
    /// The player is in a world: `player` is theirs.
    pub in_world: bool,
    pub singleplayer: bool,
    /// The address joined, empty in singleplayer.
    pub server: String,
    pub player: PlayerView,
    /// `CONTROLS`, as the game reads them before any mod's override: a screen lets them go.
    pub controls: [bool; CONTROLS.len()],
    /// The keys held while the player has control.
    pub keys: Vec<KeyCode>,
    /// The font's widths, to measure text with.
    pub glyph_widths: [u8; 256],
}

impl Default for HostView {
    fn default() -> Self {
        Self {
            now: 0.,
            username: String::new(),
            window: (0, 0),
            gui: (0., 0.),
            screen: None,
            in_world: false,
            singleplayer: false,
            server: String::new(),
            player: PlayerView::default(),
            controls: [false; CONTROLS.len()],
            keys: Vec::new(),
            glyph_widths: [6; 256],
        }
    }
}

/// What the game tells its mods.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A twentieth of a second of play. Not sent while a singleplayer world is paused.
    Tick,
    /// A frame is about to be drawn, this many seconds after the last.
    Frame(f64),
    /// The player entered a world.
    Join { server: String, singleplayer: bool },
    /// The player left it.
    Leave,
    /// A line of chat from the server, passwords already blanked.
    Chat(String),
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Tick => "tick",
            Self::Frame(_) => "frame",
            Self::Join { .. } => "join",
            Self::Leave => "leave",
            Self::Chat(_) => "chat",
        }
    }
}

/// The names `oxide.events.on` accepts.
pub const EVENTS: [&str; 5] = ["tick", "frame", "join", "leave", "chat"];

/// A change a mod asked for. The game applies them in one place, after the callbacks return.
#[derive(Clone, Debug, PartialEq)]
pub enum ModCommand {
    /// A line for the player's own chat, sent nowhere.
    ChatPrint(String),
    /// A line to send as the player.
    ChatSend(String),
}

/// A key a mod asked to be told of.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub id: String,
    /// What the player reads beside the key.
    pub name: String,
    pub default: Option<KeyCode>,
    /// The key now: the player's choice, else the default where nothing else has it.
    pub key: Option<KeyCode>,
    /// The host has still to choose `key`.
    pub pending: bool,
}

/// How much one mod may hold.
pub const MAX_BINDINGS: usize = 32;
pub const MAX_HUD_LAYERS: usize = 32;
pub const MAX_SUBSCRIPTIONS: usize = 256;
pub const MAX_TIMERS: usize = 256;
pub const MAX_COMMANDS: usize = 64;
/// Log lines a second, and chat lines sent in ten.
pub const LOG_RATE: u32 = 20;
pub const CHAT_SEND_RATE: u32 = 5;

/// A number larger than every one given out before: the order in which mods said things.
pub fn next_sequence() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Lets `limit` things through in each window of `seconds`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rate {
    window: f64,
    count: u32,
    /// Whether the one refusal this window has been reported.
    pub warned: bool,
}

impl Rate {
    pub fn allow(&mut self, now: f64, seconds: f64, limit: u32) -> bool {
        if now - self.window >= seconds || now < self.window {
            *self = Self {
                window: now,
                ..Self::default()
            };
        }
        self.count += 1;
        self.count <= limit
    }
}

/// One mod's side of the boundary: everything it registered and everything it asked for.
/// Dropping it with the mod's VM is how the host takes back all a mod held.
#[derive(Debug, Default)]
pub struct ModState {
    pub id: String,
    pub name: String,
    pub version: String,
    pub commands: Vec<ModCommand>,
    pub bindings: Vec<Binding>,
    /// What the mod holds the sneak control at, and when it said so: the latest of all the
    /// mods' wins.
    pub sneak: Option<(u64, bool)>,
    pub storage: Storage,
    /// This frame's drawing, layer after layer.
    pub draw: DrawList,
    /// Lines for the log: level and text.
    pub log: Vec<(Level, String)>,
    pub log_rate: Rate,
    pub chat_rate: Rate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}
