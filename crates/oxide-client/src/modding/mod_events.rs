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

/// Another entity in the world, as a mod may read it.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityView {
    pub id: i32,
    /// `player`, `animal`, `mob`, `slime`, `squid`, `item`, `object` or `painting`.
    pub kind: &'static str,
    /// A mob's number in Beta's entity list (50 a creeper, 56 a ghast); 0 for anything else.
    pub species: u8,
    /// A player's name; empty for anything else.
    pub name: String,
    pub position: [f64; 3],
    /// Degrees.
    pub yaw: f32,
}

/// The camera a frame is drawn from, for placing a point of the world on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    /// From a place relative to `eye` to clip space.
    pub matrix: glam::Mat4,
    pub eye: glam::DVec3,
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
    /// How many pixels a GUI unit is.
    pub gui_scale: f32,
    /// The pointer, in GUI units.
    pub cursor: (f32, f32),
    /// The screen shown over the game or in place of it; `None` while the player has control.
    pub screen: Option<&'static str>,
    /// The F3 debug screen is showing.
    pub debug_shown: bool,
    /// The player is in a world: `player` is theirs.
    pub in_world: bool,
    pub singleplayer: bool,
    /// The address joined, empty in singleplayer.
    pub server: String,
    /// The singleplayer world's folder name, empty on a server.
    pub world: String,
    pub player: PlayerView,
    /// The camera of the frame being drawn; between frames, the last one's.
    pub camera: Option<CameraView>,
    /// The other entities the client knows of. Filled only while a mod reads them.
    pub entities: Vec<EntityView>,
    /// `CONTROLS`, as the game reads them before any mod's override: a screen lets them go.
    pub controls: [bool; CONTROLS.len()],
    /// The keys held while the player has control.
    pub keys: Vec<KeyCode>,
    /// The keys the game's own controls have.
    pub taken: Vec<KeyCode>,
    /// The keys the mods' bindings have, each with its mod's id.
    pub mod_keys: Vec<(String, KeyCode)>,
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
            gui_scale: 1.,
            cursor: (0., 0.),
            screen: None,
            debug_shown: false,
            in_world: false,
            singleplayer: false,
            server: String::new(),
            world: String::new(),
            player: PlayerView::default(),
            camera: None,
            entities: Vec::new(),
            controls: [false; CONTROLS.len()],
            keys: Vec::new(),
            taken: Vec::new(),
            mod_keys: Vec::new(),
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
    /// The mod's screen is to be shown, or shown no longer.
    OpenScreen,
    CloseScreen,
    /// A map of the terrain is to be drawn into one of the mod's textures.
    RenderMap(MapRequest),
}

/// A picture of the terrain from above, one texel a block, as Rei's Minimap draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapRequest {
    /// The host texture the picture goes to, `side` texels square.
    pub texture: u32,
    pub side: u32,
    /// The block at the picture's centre; `y` is the height shading and caves are taken from.
    pub center: [i32; 3],
    /// How many chunks out from the centre's are drawn; the rest stay clear.
    pub radius: u32,
    /// Open space around `y`, in green, instead of the surface.
    pub cave: bool,
    /// 0 the sky as it is, 1 day, 2 night, 3 no lighting.
    pub lighting: u8,
    /// Slopes are lit from one side and shaded on the other.
    pub undulate: bool,
    /// Higher ground than `y` is lighter and lower ground darker.
    pub depth: bool,
    /// Water, glass and the like show what is under them.
    pub transparency: bool,
    /// Grass and leaves take the biome's colour.
    pub environment: bool,
    /// The column is read from its highest lit block down, not from the top of the world.
    pub omit_height: bool,
    pub hide_snow: bool,
    /// Chunks slimes spawn in are tinted, where the world's seed is known.
    pub slime: bool,
    /// The side the slopes are lit from, in degrees.
    pub light_angle: f32,
}

/// A texture of the mod's, held by the host for it: an image from its pack, or a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureSlot {
    /// The host's name for it, never used twice.
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub linear: bool,
}

/// Pixels for one of the host's textures, on their way to the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureUpload {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A map texture, and the last picture drawn into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSlot {
    pub texture: u32,
    pub side: u32,
    /// A picture has been asked for and is not there yet.
    pub busy: bool,
    /// The centre of the picture the texture holds, and how many it has held.
    pub drawn: Option<([i32; 2], u32)>,
}

/// A new id for a host texture.
pub fn next_texture() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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
/// Images and maps a mod may hold, the decoded bytes of all of them, and an image's side.
pub const MAX_TEXTURES: usize = 64;
pub const MAX_TEXTURE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_TEXTURE_SIDE: u32 = 1024;
pub const MAX_MAPS: usize = 4;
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
    /// Keys the mod gave its own bindings, for the host to remember.
    pub rebinds: Vec<(String, Option<KeyCode>)>,
    /// What the mod holds the sneak control at, and when it said so: the latest of all the
    /// mods' wins.
    pub sneak: Option<(u64, bool)>,
    pub storage: Storage,
    /// This frame's drawing, layer after layer.
    pub draw: DrawList,
    /// This frame's drawing of the mod's screen, over everything else.
    pub screen_draw: DrawList,
    /// The mod has a screen it means to be open.
    pub screen: bool,
    pub textures: Vec<TextureSlot>,
    /// Pixels the renderer has still to be given.
    pub uploads: Vec<TextureUpload>,
    pub maps: Vec<MapSlot>,
    /// The mod read the entities lately: the game goes on filling them in.
    pub reads_entities: bool,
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
