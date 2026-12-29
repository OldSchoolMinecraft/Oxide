//! Persistent client options. Never writes the reference Java installation.
use crate::minimap::{PLAYER_MARKER_COLORS, PLAYER_MARKER_SHAPES};
use crate::sound_rules::Category;
use anyhow::{Context, Result};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use winit::keyboard::KeyCode;

static OFFLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The most chunks to each side the game loads and draws in full. Past it there is only the
/// land at less detail (`far_land`), in singleplayer's Overworld.
pub(crate) const MAX_VIEW_CHUNKS: i32 = 32;
/// The first four IDs are the saved Far, Normal, Short and Tiny options.
const VIEW_CHUNKS: [i32; 13] = [
    16,
    8,
    4,
    2,
    12,
    20,
    24,
    28,
    MAX_VIEW_CHUNKS,
    48,
    64,
    96,
    128,
];
/// Beta's own choices, by their saved IDs, which are all there are on a server.
const SERVER_VIEWS: [(&str, i32); 4] = [("Far", 16), ("Normal", 8), ("Short", 4), ("Tiny", 2)];
/// How much of the view is drawn in full where the rest can be drawn at less detail. The
/// first is Auto.
const FULL_CHUNKS: [i32; 7] = [AUTO_FULL_CHUNKS, 8, 12, 16, 20, 24, MAX_VIEW_CHUNKS];
/// Auto's: see DocOps docs/PERFORMANCE.md, "Far land built in", for what it was chosen by.
const AUTO_FULL_CHUNKS: i32 = 12;
/// How far each level of the land's detail reaches beside what the window's size asks for.
const LAND_DETAILS: [(&str, f32); 4] = [("Auto", 1.), ("Low", 0.5), ("High", 2.), ("Ultra", 4.)];
/// How many times Beta's own distance entities are drawn to.
const ENTITY_DISTANCES: [(&str, f64); 5] = [
    ("Beta", 1.),
    ("1.5x", 1.5),
    ("2x", 2.),
    ("3x", 3.),
    ("4x", 4.),
];
pub(crate) const KEEP_EXTRA_CHUNKS: i32 = 2;

/// Offline mode (`--offline`): nothing is downloaded, neither textures nor sounds.
pub fn set_offline(offline: bool) {
    OFFLINE.store(offline, std::sync::atomic::Ordering::Relaxed);
}

pub fn offline() -> bool {
    OFFLINE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn root() -> PathBuf {
    data_root(
        std::env::consts::OS,
        |key| std::env::var_os(key).map(PathBuf::from),
        crate::fs::exists,
    )
}
fn data_root(
    os: &str,
    mut env: impl FnMut(&str) -> Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    // Launchers from before the rename to Oxide set HYDRA_HOME.
    if let Some(path) = ["OXIDE_HOME", "HYDRA_HOME"]
        .into_iter()
        .find_map(|key| env(key).filter(|p| p.is_absolute()))
    {
        return path;
    }
    let (parent, folder, legacy) = match os {
        "windows" => (
            env("LOCALAPPDATA").or_else(|| env("APPDATA")),
            "OxideClient",
            "HydraClient",
        ),
        "macos" => (
            env("HOME").map(|p| p.join("Library/Application Support")),
            "OxideClient",
            "HydraClient",
        ),
        _ => (
            env("XDG_DATA_HOME")
                .filter(|p| p.is_absolute())
                .or_else(|| env("HOME").map(|p| p.join(".local/share"))),
            "oxide-client",
            "hydra-client",
        ),
    };
    let Some(parent) = parent else {
        return PathBuf::from(".local");
    };
    // Data saved before the rename stays in its old folder until an Oxide one exists.
    let (path, legacy) = (parent.join(folder), parent.join(legacy));
    if !exists(&path) && exists(&legacy) {
        legacy
    } else {
        path
    }
}
pub fn path() -> PathBuf {
    root().join("options.txt")
}

fn map_text_size(size: u8) -> &'static str {
    ["Small", "Medium", "Large"][usize::from(size)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// One of the Music & Sounds screen's sliders.
    Volume(Category),
    InvertMouse,
    InvertFrontMouse,
    Sensitivity,
    Difficulty,
    Graphics,
    RenderDistance,
    SmoothLighting,
    Anaglyph,
    ViewBobbing,
    GuiScale,
    ChatScale,
    ChatVisible,
    ChatColors,
    ChatLinks,
    ChatLinkPrompt,
    ChatOpacity,
    ChatFocusedHeight,
    ChatUnfocusedHeight,
    ChatWidth,
    SmoothZoom,
    Fullscreen,
    VSync,
    LowLatency,
    FrameLimit,
    Particles,
    Animations,
    FrustumCulling,
    ChunkUploads,
    MeshThreads,
    ChunkBudget,
    GpuPreference,
    Clouds,
    EntityShadows,
    /// Whether the view goes on past the chunks drawn in full, at less detail (`far_land`).
    DistantLand,
    FullDetail,
    LandDetail,
    EntityDistance,
    /// Beta's render distance, for servers, wherever it is asked for.
    ServerDistance,
    GraphicsQuality,
    CloudHeight,
    Fov,
    HandFov,
    Brightness,
    DebugWatermark,
    DebugPerformance,
    DisableOsmCosmetics,
    ClassicWalk,
    ChatOxideMark,
    ItemTooltips,
    CreativeMenu,
    DroppedItems,
    RaytracedAudio,
    RaytracedEchoes,
    RaytracedReverb,
    RaytracedLength,
    RaytracedMuffling,
    VoiceChat,
    VoiceMode,
    VoiceThreshold,
    VoiceMicVolume,
    VoiceVolume,
    VoiceQuality,
    VoiceIndicator,
    VoiceMicMute,
    MenuLogo,
    PetAge,
    DiscordPresence,
    Renderer,
    Minimap,
    MapZoom,
    MapShape,
    MapCorner,
    MapOrientation,
    MapPlayerMarkerShape,
    MapPlayerMarkerColor,
    MapCoordinates,
    MapCave,
    MapRadar,
    MapRadarHeading,
    MapRadarPlayers,
    MapRadarAnimals,
    MapRadarMobs,
    MapRadarSlimes,
    MapRadarSquid,
    MapWaypoints,
    MapDeathPoint,
    MapMenuHint,
    MapTransparent,
    MapRelief,
    MapBiome,
    MapDepth,
    MapLighting,
    MapSnow,
    MapSlime,
    MapFiltering,
    MapScale,
    MapCompassSize,
    MapCoordinateSize,
    MapMenuHintSize,
    MapRadarPlayerSize,
    MapRadarUnannounced,
}
impl Setting {
    pub const GENERAL: [Self; 4] = [
        Self::Fov,
        Self::Difficulty,
        Self::InvertMouse,
        Self::Sensitivity,
    ];
    pub const MAP: [Self; 4] = [
        Self::Minimap,
        Self::MapCave,
        Self::MapDeathPoint,
        Self::MapRadarUnannounced,
    ];
    pub const MAP_DISPLAY: [Self; 15] = [
        Self::MapShape,
        Self::MapCorner,
        Self::MapOrientation,
        Self::MapPlayerMarkerShape,
        Self::MapPlayerMarkerColor,
        Self::MapScale,
        Self::MapCompassSize,
        Self::MapTransparent,
        Self::MapFiltering,
        Self::MapCoordinates,
        Self::MapCoordinateSize,
        Self::MapMenuHint,
        Self::MapMenuHintSize,
        Self::MapZoom,
        Self::MapWaypoints,
    ];
    pub const MAP_SURFACE: [Self; 6] = [
        Self::MapLighting,
        Self::MapRelief,
        Self::MapDepth,
        Self::MapBiome,
        Self::MapSnow,
        Self::MapSlime,
    ];
    pub const MAP_RADAR: [Self; 8] = [
        Self::MapRadar,
        Self::MapRadarPlayers,
        Self::MapRadarPlayerSize,
        Self::MapRadarAnimals,
        Self::MapRadarMobs,
        Self::MapRadarSlimes,
        Self::MapRadarSquid,
        Self::MapRadarHeading,
    ];

    pub fn radar_category(self) -> Option<(u8, &'static str)> {
        use crate::minimap::*;
        Some(match self {
            Self::MapRadarPlayers => (RADAR_PLAYER, "Players"),
            Self::MapRadarAnimals => (RADAR_ANIMAL, "Animals"),
            Self::MapRadarMobs => (RADAR_MOB, "Monsters"),
            Self::MapRadarSlimes => (RADAR_SLIME, "Slimes"),
            Self::MapRadarSquid => (RADAR_SQUID, "Squid"),
            _ => return None,
        })
    }
    pub fn is_player_marker(self) -> bool {
        matches!(
            self,
            Self::MapPlayerMarkerShape | Self::MapPlayerMarkerColor
        )
    }
    /// The pet and its age are set on the Pets screen (`pets_menu`).
    pub const OXIDE: [Self; 9] = [
        Self::MenuLogo,
        Self::DebugWatermark,
        Self::DiscordPresence,
        Self::ClassicWalk,
        Self::ItemTooltips,
        Self::CreativeMenu,
        Self::DroppedItems,
        Self::ChatOxideMark,
        Self::InvertFrontMouse,
    ];
    /// The Raytraced Audio screen's sliders, in its order; its switch is over them.
    pub const RAYTRACED: [Self; 4] = [
        Self::RaytracedEchoes,
        Self::RaytracedReverb,
        Self::RaytracedLength,
        Self::RaytracedMuffling,
    ];
    /// The Voice Chat screen's switches and sliders, in its order (`gui::layout`); its devices,
    /// keys, test and players have buttons of their own.
    pub const VOICE: [Self; 6] = [
        Self::VoiceChat,
        Self::VoiceMode,
        Self::VoiceVolume,
        Self::VoiceMicVolume,
        Self::VoiceThreshold,
        Self::VoiceQuality,
    ];
    pub const MULTIPLAYER: [Self; 10] = [
        Self::ChatVisible,
        Self::ChatColors,
        Self::ChatLinks,
        Self::ChatOpacity,
        Self::ChatLinkPrompt,
        Self::ChatScale,
        Self::ChatFocusedHeight,
        Self::ChatUnfocusedHeight,
        Self::ChatWidth,
        Self::ServerDistance,
    ];
    pub const VIDEO: [Self; 13] = [
        Self::CloudHeight,
        Self::HandFov,
        Self::Brightness,
        Self::SmoothZoom,
        Self::Renderer,
        Self::Graphics,
        Self::RenderDistance,
        Self::SmoothLighting,
        Self::Anaglyph,
        Self::ViewBobbing,
        Self::GuiScale,
        Self::Fullscreen,
        Self::VSync,
    ];
    /// The Distance & Detail screen, which the Performance screen opens.
    pub const DETAIL: [Self; 6] = [
        Self::RenderDistance,
        Self::DistantLand,
        Self::FullDetail,
        Self::LandDetail,
        Self::EntityDistance,
        Self::ChunkBudget,
    ];
    pub const PERFORMANCE: [Self; 12] = [
        Self::RenderDistance,
        Self::MeshThreads,
        Self::GpuPreference,
        Self::FrameLimit,
        Self::LowLatency,
        Self::ChunkUploads,
        Self::FrustumCulling,
        Self::EntityShadows,
        Self::Clouds,
        Self::Particles,
        Self::Animations,
        Self::DebugPerformance,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum GraphicsBackend {
    #[default]
    Auto,
    Vulkan,
    Dx12,
    Metal,
    #[value(name = "opengl", alias = "gl")]
    OpenGl,
}

/// The renderers newer hardware does best with, on this system.
pub const MODERN_RENDERERS: &str = if cfg!(target_os = "windows") {
    "DX12 or Vulkan"
} else if cfg!(target_os = "macos") {
    "Metal"
} else {
    "Vulkan"
};

impl GraphicsBackend {
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::Dx12 => "dx12",
            Self::Metal => "metal",
            Self::OpenGl => "opengl",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Vulkan => "Vulkan",
            Self::Dx12 => "DX12",
            Self::Metal => "Metal",
            Self::OpenGl => "OpenGL",
        }
    }

    /// The wgpu backends this choice allows.
    pub fn backends(self) -> wgpu::Backends {
        match self {
            Self::Auto => wgpu::Backends::all(),
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Metal => wgpu::Backends::METAL,
            Self::OpenGl => wgpu::Backends::GL,
        }
    }

    /// Whether a build with `enabled` backends can run this choice. macOS
    /// builds have only Metal, so a Vulkan choice there could never start.
    fn available(self, enabled: wgpu::Backends) -> bool {
        enabled.intersects(self.backends())
    }

    fn available_or_auto(self, enabled: wgpu::Backends) -> Self {
        if self.available(enabled) {
            self
        } else {
            Self::Auto
        }
    }

    /// The next choice in the Renderer button cycle that this build has.
    fn next(self, enabled: wgpu::Backends) -> Self {
        const CYCLE: [GraphicsBackend; 5] = [
            GraphicsBackend::Auto,
            GraphicsBackend::Vulkan,
            GraphicsBackend::Dx12,
            GraphicsBackend::Metal,
            GraphicsBackend::OpenGl,
        ];
        let at = CYCLE.iter().position(|&b| b == self).unwrap_or(0);
        (1..=CYCLE.len())
            .map(|step| CYCLE[(at + step) % CYCLE.len()])
            .find(|b| *b == Self::Auto || b.available(enabled))
            .unwrap_or(Self::Auto)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuLogo {
    #[default]
    Original,
    Classic,
    Oxide,
}
impl MenuLogo {
    fn key(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Classic => "classic",
            Self::Oxide => "oxide",
        }
    }
}
pub fn logo_text(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || " -.!?".contains(*c))
        .take(20)
        .collect();
    if text.trim().is_empty() {
        "oxide".into()
    } else {
        text.trim().into()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub minimap: bool,
    pub map_zoom: u8,
    pub map_corner: u8,
    pub map_round: bool,
    pub map_heading_up: bool,
    pub map_player_marker_shape: u8,
    pub map_player_marker_color: u8,
    pub map_coordinates: bool,
    pub map_cave: bool,
    pub map_radar: bool,
    pub map_radar_heading: bool,
    pub map_radar_player_size: u8,
    pub map_radar_unannounced: bool,
    pub map_radar_categories: u8,
    pub map_waypoints: bool,
    pub map_death_point: bool,
    pub map_menu_hint: bool,
    pub map_transparent: bool,
    pub map_relief: bool,
    pub map_biome: bool,
    pub map_depth: bool,
    pub map_lighting: bool,
    pub map_snow: bool,
    pub map_slime: bool,
    pub map_filtering: bool,
    pub map_scale: u8,
    pub map_compass_size: u8,
    pub map_coordinate_size: u8,
    pub map_menu_hint_size: u8,
    pub graphics_backend: GraphicsBackend,
    /// How loud each [`Category`] is, in percent, in their order ([`Self::volume`]).
    pub volumes: [u8; Category::ALL.len()],
    pub invert_mouse: bool,
    /// Looking up and down is the other way round in the front camera view, which faces the
    /// player: the mouse then moves what is seen as it does in the other views.
    pub invert_front_mouse: bool,
    pub sensitivity: f32,
    pub difficulty: u8,
    pub fancy: bool,
    /// Singleplayer's render distance: its place in `VIEW_CHUNKS`.
    pub render_distance: u8,
    /// The render distance on servers: its place in `SERVER_VIEWS`.
    pub server_distance: u8,
    /// The player is on a server, so that is the one in use. Not saved.
    pub on_server: bool,
    pub smooth_lighting: bool,
    pub anaglyph: bool,
    pub view_bobbing: bool,
    pub gui_scale: u8,
    pub chat_scale: u8,
    pub chat_visible: bool,
    pub chat_colors: bool,
    pub chat_links: bool,
    pub chat_link_prompt: bool,
    pub chat_opacity: u8,
    pub chat_focused_height: u8,
    pub chat_unfocused_height: u8,
    /// How wide chat may be, in GUI pixels; a narrower screen makes it narrower.
    pub chat_width: u16,
    pub smooth_zoom: bool,
    pub fullscreen: bool,
    pub vsync: bool,
    /// One queued frame instead of two: less input lag, less CPU/GPU overlap.
    pub low_latency: bool,
    pub frame_limit: u16,
    pub particles: u8,
    pub animations: bool,
    pub frustum_culling: bool,
    pub chunk_uploads: u8,
    pub mesh_threads: u8,
    pub chunk_budget: u8,
    /// How much of the view is drawn in full: its place in `FULL_CHUNKS`.
    pub full_detail: u8,
    /// The view goes on past those at less detail. Without it every chunk of the view is
    /// drawn in full, and it ends at `MAX_VIEW_CHUNKS`.
    pub distant_land: bool,
    /// How fine that land is: its place in `LAND_DETAILS`.
    pub land_detail: u8,
    /// How far entities are drawn: its place in `ENTITY_DISTANCES`.
    pub entity_distance: u8,
    pub prefer_integrated_gpu: bool,
    pub clouds: bool,
    pub entity_shadows: bool,
    pub render_scale: u8,
    pub texture_pack: String,
    pub cloud_height: u16,
    pub fov: u16,
    pub hand_fov: u16,
    /// Display gamma as a percentage, 50 to 150. 100 leaves the frame untouched.
    pub gamma: u8,
    pub flight_speed: u16,
    pub debug_watermark: bool,
    /// Oxide's F3 performance panel and Shift+F3 breakdown. Off by default.
    pub debug_performance: bool,
    pub disable_osm_cosmetics: bool,
    /// This player walks with the classic animation. A Hydra server passes it on, so other
    /// Oxide players see it too.
    pub classic_walk: bool,
    /// An Oxide player's chat lines start with the Oxide mark, as their head does in the tab
    /// list. Off by default; the tab list and nameplates have the mark whatever this says.
    pub chat_oxide_mark: bool,
    /// Launching with OpenGL says what it can do to performance, until the player asks it not to.
    pub opengl_warning: bool,
    /// The note that names the item under the pointer is release 1.6.4's, a dark box with a
    /// purple edge, on every screen that has one; off, it is Beta's on every one (`tooltip`).
    pub modern_tooltips: bool,
    /// The Creative inventory is release 1.0's one list; off, it is release 1.6.4's, with its
    /// tabs (`creative_inventory::Style`).
    pub classic_creative: bool,
    /// A dropped item that isn't a block is its sprite with a thickness, turning as blocks do,
    /// as release 1.12 draws it; off, it is Beta's flat sprite facing the viewer
    /// (`object_mesh::set_items_3d`).
    pub dropped_items_3d: bool,
    /// Sounds are muffled by the blocks between them and the listener, each by its material,
    /// and ring in the space around; off, they are heard as Beta plays them (`acoustics`).
    pub raytraced_audio: bool,
    /// How strongly raytraced audio's parts play, in percent of what they are worked out to
    /// be ([`Self::audio_tuning`]).
    pub raytraced_echoes: u16,
    pub raytraced_reverb: u16,
    pub raytraced_length: u16,
    pub raytraced_muffling: u16,
    /// Voice chat with the other Oxide players on a Hydra server that has it (`voice`); off, the
    /// microphone is never opened and no voice is heard.
    pub voice_chat: bool,
    /// The voice is sent while the push-to-talk key is held; off, whenever the microphone is
    /// louder than `voice_threshold` (voice activation).
    pub voice_push_to_talk: bool,
    /// Voice activation's threshold, in decibels below full scale: 10 to 70.
    pub voice_threshold: u8,
    /// The microphone's volume, in percent: 0 to 200.
    pub voice_mic_volume: u8,
    /// The other players' voices' volume, in percent: 0 to 200.
    pub voice_volume: u8,
    /// The microphone by its device name; empty for the system's default.
    pub voice_input: String,
    /// Where voices play, by device name; empty for wherever the game's sound plays.
    pub voice_output: String,
    /// The microphone is muted: nothing is sent, and it is not even opened.
    pub voice_mic_muted: bool,
    /// How many bits a second the voice is coded with: `voice::codec::BITRATES`' index.
    pub voice_quality: u8,
    /// Where the list of who is talking is drawn: 0 nowhere, 1 top left, 2 top right.
    pub voice_indicator: u8,
    /// Each other player's voice as this player has set it, by their name in lower case.
    pub voice_players: BTreeMap<String, VoicePlayer>,
    /// Playing with friends without a server: the relay to host through, as host or
    /// host:port (empty for none); whether the players' games may connect directly, which
    /// shows them each other's IP address; and whether the warning about that has been read.
    pub p2p_relay: String,
    pub p2p_direct: bool,
    pub p2p_warned: bool,
    pub menu_logo: MenuLogo,
    pub classic_logo_text: String,
    /// The name last typed where the game asked for one, to offer it again; empty for none. A
    /// name given at launch is not kept.
    pub username: String,
    /// The animal that follows the player, drawn by this client alone (`pet`).
    pub pet: crate::pet::Pet,
    /// Whether the pet is a young one.
    pub pet_kitten: bool,
    /// The pet's name as typed, `&` color codes and all; empty for none (`pet::name_text`).
    pub pet_name: String,
    /// Whether Discord shows the game (`discord`): what is being played, with the world's
    /// name or the server's address.
    pub discord_presence: bool,
    /// The language the screens are drawn in, by release 1.6.4's code (`lang`).
    pub language: String,
    /// The emote wheel's slots in order, by clip id; an empty name is an empty slot.
    pub emote_wheel: Vec<String>,
    /// Clip id to physical key name; bindings follow emotes when pages move.
    pub emote_keys: BTreeMap<String, String>,
    /// Which arrangement of the wheel `emote_wheel` was saved under (`EMOTE_WHEEL_VERSION`).
    pub emote_wheel_version: u8,
    pub bindings: Vec<KeyCode>,
}
/// How this player hears another's voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoicePlayer {
    pub muted: bool,
    /// In percent: 0 to 200.
    pub volume: u8,
}
/// The loudest another player's voice can be turned up to, in percent.
pub const VOICE_PLAYER_MAX_VOLUME: u8 = 200;
impl Default for VoicePlayer {
    fn default() -> Self {
        Self {
            muted: false,
            volume: 100,
        }
    }
}
pub const CHAT_BINDING: usize = 8;
pub const ZOOM_BINDING: usize = 12;
/// Oxide's minimap keys follow the Controls screen's; they have their own page.
pub const MINIMAP_BINDINGS: std::ops::Range<usize> = 13..17;
/// The wheel's arrangement now: 3 since the rat dance took the hat tip's place on the first
/// page, the hat tip going to the page after.
pub const EMOTE_WHEEL_VERSION: u8 = 3;
/// Held to open the emote wheel. It follows the minimap's keys, so files saved before it
/// existed keep every key they had.
pub const EMOTE_BINDING: usize = 17;
/// Voice chat's keys, held to talk and pressed to mute the microphone. They are newer than the
/// emote wheel's and have their place on the Voice Chat screen.
pub const PUSH_TO_TALK_BINDING: usize = 18;
pub const MIC_MUTE_BINDING: usize = 19;
/// Flight speed is changed with the wheel while this is held.
pub const FLIGHT_SPEED_BINDING: usize = 11;
/// Held to show the tab list, as release 1.6.4's List Players key is; Tab as there. It took Tab
/// from Flight speed.
pub const LIST_BINDING: usize = 20;
/// Opens chat with a slash typed, as release 1.6.4's Open Command key does.
pub const COMMAND_BINDING: usize = 21;
/// The keys from here on were fixed before they could be bound.
pub const HIDE_HUD_BINDING: usize = 22;
pub const SCREENSHOT_BINDING: usize = 23;
pub const DEBUG_BINDING: usize = 24;
pub const CAMERA_BINDING: usize = 25;
pub const FULLSCREEN_BINDING: usize = 26;
/// The hotbar's nine slots.
pub const HOTBAR_BINDINGS: std::ops::Range<usize> = 27..36;
/// Turns the 360 camera on and off (`camera::Orbit`).
pub const ORBIT_BINDING: usize = 36;
pub const CONTROLS: [(&str, KeyCode); 37] = [
    ("Forward", KeyCode::KeyW),
    ("Back", KeyCode::KeyS),
    ("Left", KeyCode::KeyA),
    ("Right", KeyCode::KeyD),
    ("Jump", KeyCode::Space),
    ("Sneak", KeyCode::ShiftLeft),
    ("Inventory", KeyCode::KeyE),
    ("Drop", KeyCode::KeyQ),
    ("Open Chat", KeyCode::KeyT),
    ("Toggle Fog", KeyCode::KeyF),
    ("Toggle flight", KeyCode::KeyR),
    ("Flight speed", KeyCode::KeyG),
    ("Zoom", KeyCode::ControlLeft),
    ("Minimap menu", KeyCode::KeyM),
    ("Minimap zoom", KeyCode::KeyZ),
    ("Large map", KeyCode::KeyX),
    ("Add waypoint", KeyCode::KeyC),
    ("Emote wheel", KeyCode::KeyB),
    ("Push to talk", KeyCode::KeyV),
    ("Mute microphone", KeyCode::KeyN),
    ("List Players", KeyCode::Tab),
    ("Open Command", KeyCode::Slash),
    ("Hide HUD", KeyCode::F1),
    ("Screenshot", KeyCode::F2),
    ("Debug Screen", KeyCode::F3),
    ("Camera View", KeyCode::F5),
    ("Fullscreen", KeyCode::F11),
    ("Hotbar Slot 1", KeyCode::Digit1),
    ("Hotbar Slot 2", KeyCode::Digit2),
    ("Hotbar Slot 3", KeyCode::Digit3),
    ("Hotbar Slot 4", KeyCode::Digit4),
    ("Hotbar Slot 5", KeyCode::Digit5),
    ("Hotbar Slot 6", KeyCode::Digit6),
    ("Hotbar Slot 7", KeyCode::Digit7),
    ("Hotbar Slot 8", KeyCode::Digit8),
    ("Hotbar Slot 9", KeyCode::Digit9),
    ("360 Camera", KeyCode::F6),
];
/// One of the keys at the top of the keyboard, which type nothing.
pub fn function_key(key: KeyCode) -> bool {
    use KeyCode::*;
    matches!(
        key,
        F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12
    )
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            minimap: true,
            map_zoom: 1,
            map_corner: 1,
            map_round: false,
            map_heading_up: false,
            map_player_marker_shape: 0,
            map_player_marker_color: 0,
            map_coordinates: true,
            map_cave: false,
            map_radar: true,
            map_radar_heading: false,
            map_radar_player_size: 1,
            map_radar_unannounced: true,
            map_radar_categories: crate::minimap::RADAR_PLAYER,
            map_waypoints: true,
            map_death_point: false,
            map_menu_hint: true,
            map_transparent: false,
            map_relief: true,
            map_biome: true,
            map_depth: true,
            map_lighting: true,
            map_snow: true,
            map_slime: false,
            map_filtering: true,
            map_scale: 0,
            map_compass_size: 0,
            map_coordinate_size: 0,
            map_menu_hint_size: 0,
            graphics_backend: GraphicsBackend::Auto,
            volumes: [100; Category::ALL.len()],
            invert_mouse: false,
            invert_front_mouse: false,
            sensitivity: 0.5,
            difficulty: 2,
            fancy: true,
            render_distance: 0,
            server_distance: 0,
            on_server: false,
            smooth_lighting: true,
            anaglyph: false,
            view_bobbing: true,
            gui_scale: 0,
            chat_scale: 100,
            chat_visible: true,
            chat_colors: true,
            chat_links: true,
            chat_link_prompt: true,
            chat_opacity: 100,
            chat_focused_height: 180,
            chat_unfocused_height: 90,
            chat_width: 480,
            smooth_zoom: true,
            fullscreen: false,
            vsync: false,
            low_latency: true,
            frame_limit: 0,
            particles: 0,
            animations: true,
            frustum_culling: true,
            cloud_height: 108,
            fov: 70,
            hand_fov: 70,
            gamma: 0,
            flight_speed: 10,
            debug_watermark: true,
            debug_performance: false,
            disable_osm_cosmetics: false,
            classic_walk: false,
            chat_oxide_mark: false,
            opengl_warning: true,
            modern_tooltips: false,
            classic_creative: false,
            dropped_items_3d: false,
            raytraced_audio: false,
            raytraced_echoes: 100,
            // As worked out, the ringing is often hard to hear and walls let much through.
            raytraced_reverb: 200,
            raytraced_length: 200,
            raytraced_muffling: 200,
            voice_chat: true,
            voice_push_to_talk: true,
            voice_threshold: 40,
            voice_mic_volume: 100,
            voice_volume: 100,
            voice_input: String::new(),
            voice_output: String::new(),
            voice_mic_muted: false,
            voice_quality: 1,
            voice_indicator: 1,
            voice_players: BTreeMap::new(),
            p2p_relay: String::new(),
            p2p_direct: true,
            p2p_warned: false,
            menu_logo: MenuLogo::Original,
            classic_logo_text: "oxide".into(),
            username: String::new(),
            pet: crate::pet::Pet::None,
            pet_kitten: false,
            pet_name: String::new(),
            discord_presence: true,
            language: crate::lang::ENGLISH.into(),
            chunk_uploads: 2,
            mesh_threads: 0,
            chunk_budget: 0,
            full_detail: 0,
            distant_land: true,
            land_detail: 0,
            entity_distance: 0,
            prefer_integrated_gpu: false,
            clouds: true,
            entity_shadows: true,
            render_scale: 100,
            texture_pack: String::new(),
            emote_wheel: Vec::new(),
            emote_keys: BTreeMap::new(),
            emote_wheel_version: 0,
            bindings: CONTROLS.iter().map(|c| c.1).collect(),
        }
    }
}
/// The widest chat can be set, in GUI pixels.
const MAX_CHAT_WIDTH: u16 = 640;
pub const FRAME_LIMITS: [u16; 9] = [0, 30, 60, 90, 120, 144, 165, 240, 360];
struct GraphicsLevel {
    name: &'static str,
    resolution: u8,
    distance: u8,
    particles: u8,
    fancy: bool,
}

const GRAPHICS_LEVELS: [GraphicsLevel; 4] = [
    GraphicsLevel {
        name: "Low",
        resolution: 55,
        distance: 2,
        particles: 2,
        fancy: false,
    },
    GraphicsLevel {
        name: "Medium",
        resolution: 70,
        distance: 1,
        particles: 1,
        fancy: false,
    },
    GraphicsLevel {
        name: "High",
        resolution: 85,
        distance: 1,
        particles: 0,
        fancy: true,
    },
    GraphicsLevel {
        name: "Ultra",
        resolution: 100,
        distance: 0,
        particles: 0,
        fancy: true,
    },
];

/// The volumes in an options file. One from before there was a volume a category has two:
/// `music`, and `sound` for everything else. The louder of them becomes the master volume and
/// the others are set under it, so all is as loud as it was, and a silent game stays silent.
fn read_volumes(values: &BTreeMap<String, String>) -> [u8; Category::ALL.len()] {
    let read = |key: &str| {
        let value = values.get(key)?.parse::<u8>().ok()?;
        Some(value.min(100))
    };
    if Category::ALL.iter().any(|c| read(c.key()).is_some()) {
        return Category::ALL.map(|c| read(c.key()).unwrap_or(100));
    }
    let music = read("music").unwrap_or(100);
    let sound = read("sound").unwrap_or(100);
    let master = music.max(sound);
    let under = |volume: u8| match master {
        0 => 100,
        master => (f32::from(volume) * 100. / f32::from(master)).round() as u8,
    };
    Category::ALL.map(|c| match c {
        Category::Master => master,
        Category::Music => under(music),
        _ => under(sound),
    })
}

impl Settings {
    fn graphics_level(&self) -> Option<usize> {
        GRAPHICS_LEVELS.iter().position(|level| {
            self.render_scale == level.resolution
                && self.distance_in_use() == level.distance
                && self.particles == level.particles
                && self.fancy == level.fancy
                && self.smooth_lighting == level.fancy
                && self.clouds == level.fancy
                && self.entity_shadows == level.fancy
                && self.frustum_culling
        })
    }

    pub fn audio_tuning(&self) -> crate::acoustics::Tuning {
        let share = |percent: u16| f32::from(percent) / 100.;
        crate::acoustics::Tuning {
            muffling: share(self.raytraced_muffling),
            echoes: share(self.raytraced_echoes),
            reverb: share(self.raytraced_reverb),
            length: share(self.raytraced_length),
        }
    }
    /// GameSettings.getSoundLevel, in percent.
    pub fn volume(&self, category: Category) -> u8 {
        self.volumes[category as usize]
    }
    pub fn adjust_flight_speed(&mut self, increase: bool) {
        let speed = self.flight_speed.clamp(1, 100);
        self.flight_speed = if increase {
            (speed + if speed < 5 { 1 } else { 5 }).min(100)
        } else if speed <= 5 {
            speed.saturating_sub(1).max(1)
        } else {
            speed.saturating_sub(5).max(5)
        };
    }
    pub fn slider(&self, setting: Setting) -> Option<f32> {
        match setting {
            Setting::Volume(category) => Some(f32::from(self.volume(category)) / 100.),
            Setting::Sensitivity => Some(self.sensitivity),
            Setting::ChatScale => Some(f32::from(self.chat_scale) / 100. - 0.5),
            Setting::ChatOpacity => Some(f32::from(self.chat_opacity) / 100.),
            Setting::ChatFocusedHeight => Some(f32::from(self.chat_focused_height - 20) / 160.),
            Setting::ChatUnfocusedHeight => Some(f32::from(self.chat_unfocused_height - 20) / 160.),
            Setting::ChatWidth => {
                Some(f32::from(self.chat_width - 20) / f32::from(MAX_CHAT_WIDTH - 20))
            }
            Setting::CloudHeight => Some(f32::from(self.cloud_height.saturating_sub(108)) / 148.),
            Setting::Fov => Some(f32::from(self.fov.saturating_sub(30)) / 80.),
            Setting::HandFov => Some(f32::from(self.hand_fov.saturating_sub(30)) / 80.),
            Setting::Brightness => Some(f32::from(self.gamma) / 100.),
            Setting::RaytracedEchoes => Some(f32::from(self.raytraced_echoes) / 400.),
            Setting::RaytracedReverb => Some(f32::from(self.raytraced_reverb) / 400.),
            Setting::RaytracedLength => {
                Some(f32::from(self.raytraced_length.saturating_sub(50)) / 250.)
            }
            Setting::RaytracedMuffling => Some(f32::from(self.raytraced_muffling) / 200.),
            Setting::VoiceVolume => Some(f32::from(self.voice_volume) / 200.),
            Setting::VoiceMicVolume => Some(f32::from(self.voice_mic_volume) / 200.),
            // Left is the most sensitive: the quietest sound that opens the microphone.
            Setting::VoiceThreshold => {
                Some(f32::from(70 - self.voice_threshold.clamp(10, 70)) / 60.)
            }
            Setting::GraphicsQuality => Some(
                GRAPHICS_LEVELS
                    .iter()
                    .position(|level| self.render_scale == level.resolution)
                    .unwrap_or(GRAPHICS_LEVELS.len() - 1) as f32
                    / (GRAPHICS_LEVELS.len() - 1) as f32,
            ),
            _ => None,
        }
    }
    pub fn set_slider(&mut self, setting: Setting, value: f32) {
        let value = value.clamp(0., 1.);
        match setting {
            Setting::Volume(category) => {
                self.volumes[category as usize] = (value * 100.).round() as u8
            }
            Setting::Sensitivity => self.sensitivity = value,
            Setting::ChatScale => self.chat_scale = 50 + (value * 100.).round() as u8,
            Setting::ChatOpacity => self.chat_opacity = (value * 100.).round() as u8,
            Setting::ChatFocusedHeight => {
                self.chat_focused_height = 20 + (value * 160.).round() as u8
            }
            Setting::ChatUnfocusedHeight => {
                self.chat_unfocused_height = 20 + (value * 160.).round() as u8
            }
            Setting::ChatWidth => {
                self.chat_width = 20 + (value * f32::from(MAX_CHAT_WIDTH - 20)).round() as u16
            }
            Setting::CloudHeight => self.cloud_height = 108 + (value * 148.).round() as u16,
            Setting::Fov => self.fov = 30 + (value * 80.).round() as u16,
            Setting::HandFov => self.hand_fov = 30 + (value * 80.).round() as u16,
            // Steps of 5 so the untouched 100% is easy to drag back to.
            Setting::Brightness => self.gamma = (value * 100.).round() as u8,
            Setting::RaytracedEchoes => self.raytraced_echoes = (value * 40.).round() as u16 * 10,
            Setting::RaytracedReverb => self.raytraced_reverb = (value * 40.).round() as u16 * 10,
            Setting::RaytracedLength => {
                self.raytraced_length = 50 + (value * 25.).round() as u16 * 10
            }
            Setting::RaytracedMuffling => {
                self.raytraced_muffling = (value * 40.).round() as u16 * 5
            }
            // Steps of 5, so 100% is easy to drag back to.
            Setting::VoiceVolume => self.voice_volume = ((value * 40.).round() * 5.) as u8,
            Setting::VoiceMicVolume => self.voice_mic_volume = ((value * 40.).round() * 5.) as u8,
            Setting::VoiceThreshold => self.voice_threshold = 70 - (value * 60.).round() as u8,
            Setting::GraphicsQuality => {
                let level =
                    &GRAPHICS_LEVELS[(value * (GRAPHICS_LEVELS.len() - 1) as f32).round() as usize];
                self.render_scale = level.resolution;
                // The first four IDs are the same four distances in both.
                if self.on_server {
                    self.server_distance = level.distance;
                } else {
                    self.render_distance = level.distance;
                }
                self.particles = level.particles;
                self.fancy = level.fancy;
                self.smooth_lighting = level.fancy;
                self.clouds = level.fancy;
                self.entity_shadows = level.fancy;
                self.frustum_culling = true;
            }
            _ => {}
        }
    }
    /// The ID of the render distance for where the player is.
    fn distance_in_use(&self) -> u8 {
        if self.on_server {
            self.server_distance
        } else {
            self.render_distance
        }
    }
    /// How many chunks to each side the view goes, where the player is.
    pub fn view_chunks(&self) -> i32 {
        let id = usize::from(self.distance_in_use());
        if self.on_server {
            SERVER_VIEWS.get(id).map_or(16, |&(_, chunks)| chunks)
        } else {
            VIEW_CHUNKS
                .get(id)
                .copied()
                .unwrap_or(16)
                .min(self.furthest_view())
        }
    }

    /// The longest view there is to choose in singleplayer.
    fn furthest_view(&self) -> i32 {
        if self.distant_land {
            VIEW_CHUNKS[VIEW_CHUNKS.len() - 1]
        } else {
            MAX_VIEW_CHUNKS
        }
    }

    /// How far each level of the land's detail reaches, beside the window's own measure.
    pub fn land_detail_times(&self) -> f32 {
        LAND_DETAILS[usize::from(self.land_detail).min(LAND_DETAILS.len() - 1)].1
    }

    /// How many times Beta's distance entities are drawn to.
    pub fn entity_distance_times(&self) -> f64 {
        ENTITY_DISTANCES[usize::from(self.entity_distance).min(ENTITY_DISTANCES.len() - 1)].1
    }

    /// Chooses the land's detail by its name, if there is one so called.
    pub fn set_land_detail(&mut self, name: &str) -> bool {
        let found = LAND_DETAILS
            .iter()
            .position(|(level, _)| level.eq_ignore_ascii_case(name));
        self.land_detail = found.map_or(self.land_detail, |id| id as u8);
        found.is_some()
    }

    /// Chooses how far entities are drawn, nearest to so many times Beta's distance.
    pub fn set_entity_distance(&mut self, times: f64) {
        self.entity_distance = (0..ENTITY_DISTANCES.len())
            .min_by(|&a, &b| {
                let off = |id: usize| (ENTITY_DISTANCES[id].1 - times).abs();
                off(a).total_cmp(&off(b))
            })
            .unwrap() as u8;
    }

    /// Chooses how much is drawn in full, nearest to `chunks`.
    pub fn set_full_chunks(&mut self, chunks: i32) {
        self.full_detail = (1..FULL_CHUNKS.len())
            .min_by_key(|&id| (FULL_CHUNKS[id] - chunks).abs())
            .unwrap_or(0) as u8;
    }

    /// Chooses the render distance nearest to `chunks`.
    pub fn set_view_chunks(&mut self, chunks: i32) {
        self.render_distance = (0..VIEW_CHUNKS.len())
            .min_by_key(|&id| (VIEW_CHUNKS[id] - chunks).abs())
            .unwrap_or(0) as u8;
    }

    /// How far the chunks are drawn, in blocks, where they are all there is.
    pub fn distance(&self) -> f32 {
        (self.view_chunks().min(MAX_VIEW_CHUNKS) * 16) as f32
    }

    /// How far the view goes, in blocks, and how many chunks of it to each side are drawn in
    /// full, if the land past them is to be drawn at less detail. None where the whole view
    /// is drawn in full.
    pub fn far_land(&self) -> Option<(f32, i32)> {
        let full = FULL_CHUNKS[usize::from(self.full_detail).min(FULL_CHUNKS.len() - 1)];
        let view = self.view_chunks();
        (self.distant_land && !self.on_server && view > full).then_some(((view * 16) as f32, full))
    }

    /// The chunks singleplayer loads to each side of the player's, and those it keeps:
    /// fewer where `far_land` draws the rest of the view.
    pub fn local_view(&self, far_land: bool) -> (i32, i32) {
        let view = match self.far_land().filter(|_| far_land) {
            Some((_, full)) => full,
            None => self.view_chunks().min(MAX_VIEW_CHUNKS),
        };
        let retention = match self.chunk_budget {
            1 => 9,
            2 => 11,
            3 => 13,
            _ => (view + KEEP_EXTRA_CHUNKS).max(9),
        };
        (view, retention)
    }
    pub fn mouse_factor(&self) -> f64 {
        // EntityRenderer.updateCameraAndRender: evaluate the cubic gain in float precision.
        let base = self.sensitivity * 0.6 + 0.2;
        f64::from(base * base * base * 8.)
    }
    /// Which way the mouse's up and down turn the player: 1, or -1 inverted. The front view's
    /// own setting turns round whatever Invert Mouse makes of the other views.
    pub fn look_direction(&self, view: crate::camera::Perspective) -> f64 {
        let front = view == crate::camera::Perspective::Front;
        if self.invert_mouse != (front && self.invert_front_mouse) {
            -1.
        } else {
            1.
        }
    }
    pub fn label(&self, setting: Setting) -> String {
        use Setting::*;
        let on = |v| if v { "ON" } else { "OFF" };
        match setting {
            Minimap => format!("Minimap: {}", on(self.minimap)),
            MapZoom => format!("Zoom: {}x", crate::minimap::ZOOM[self.map_zoom as usize]),
            MapShape => format!("Shape: {}", if self.map_round { "Round" } else { "Square" }),
            MapCorner => format!(
                "Corner: {}",
                ["Top left", "Top right", "Bottom left", "Bottom right"][self.map_corner as usize]
            ),
            MapOrientation => format!(
                "Orientation: {}",
                if self.map_heading_up {
                    "Heading up"
                } else {
                    "North up"
                }
            ),
            MapPlayerMarkerShape => format!(
                "Player indicator: {}",
                PLAYER_MARKER_SHAPES[usize::from(self.map_player_marker_shape)].0
            ),
            MapPlayerMarkerColor => format!(
                "Indicator colour: {}",
                PLAYER_MARKER_COLORS[usize::from(self.map_player_marker_color)].0
            ),
            MapCoordinates => format!("Coordinates: {}", on(self.map_coordinates)),
            MapCave => format!(
                "Map layer: {}",
                if self.map_cave { "Cave" } else { "Surface" }
            ),
            MapRadar => format!("Entity radar: {}", on(self.map_radar)),
            MapRadarPlayerSize => format!(
                "Player head size: {}",
                map_text_size(self.map_radar_player_size)
            ),
            MapRadarUnannounced => format!(
                "Radar without server flags: {}",
                on(self.map_radar_unannounced)
            ),
            MapRadarHeading => format!("Entity headings: {}", on(self.map_radar_heading)),
            MapRadarPlayers | MapRadarAnimals | MapRadarMobs | MapRadarSlimes | MapRadarSquid => {
                let (category, name) = setting.radar_category().unwrap();
                format!("{name}: {}", on(self.map_radar_categories & category != 0))
            }
            MapWaypoints => format!("Show waypoints: {}", on(self.map_waypoints)),
            MapDeathPoint => format!("Death waypoint: {}", on(self.map_death_point)),
            MapMenuHint => format!("Menu hint: {}", on(self.map_menu_hint)),
            MapTransparent => format!("Transparent map: {}", on(self.map_transparent)),
            MapRelief => format!("Terrain shading: {}", on(self.map_relief)),
            MapBiome => format!("Biome colors: {}", on(self.map_biome)),
            MapDepth => format!("Water depth: {}", on(self.map_depth)),
            MapLighting => format!("World lighting: {}", on(self.map_lighting)),
            MapSnow => format!("Show snow: {}", on(self.map_snow)),
            MapSlime => format!("Slime chunks: {}", on(self.map_slime)),
            MapFiltering => format!("Map filtering: {}", on(self.map_filtering)),
            MapCompassSize => format!("Compass size: {}", map_text_size(self.map_compass_size)),
            MapCoordinateSize => format!(
                "Coordinate size: {}",
                map_text_size(self.map_coordinate_size)
            ),
            MapMenuHintSize => {
                format!("Menu hint size: {}", map_text_size(self.map_menu_hint_size))
            }
            MapScale => format!(
                "Map scale: {}",
                ["Match GUI", "Classic", "Small", "Medium", "Large"][usize::from(self.map_scale)]
            ),
            Renderer => format!("Renderer: {}", self.graphics_backend.label()),
            // GuiScreenOptionsSounds (release 1.8.9).
            Volume(category) => match self.volume(category) {
                0 => format!("{}: OFF", category.label()),
                value => format!("{}: {value}%", category.label()),
            },
            InvertMouse => format!("Invert mouse: {}", on(self.invert_mouse)),
            InvertFrontMouse => {
                format!("Invert Front View: {}", on(self.invert_front_mouse))
            }
            Sensitivity => match self.sensitivity {
                0. => "Sensitivity: *yawn*".into(),
                1. => "Sensitivity: HYPERSPEED!!!".into(),
                value => format!("Sensitivity: {}%", (value * 200.) as u32),
            },
            Difficulty => format!(
                "Difficulty: {}",
                ["Peaceful", "Easy", "Normal", "Hard"][self.difficulty as usize]
            ),
            CloudHeight => format!("Cloud Height: {}", self.cloud_height),
            Fov if self.fov == 110 => "FOV: Quake Pro".into(),
            Fov => format!("FOV: {}", self.fov),
            HandFov => format!("Playermodel FOV: {}", self.hand_fov),
            // GameSettings.getKeyBinding (release 1.6): Moody, +N%, Bright.
            Brightness => match self.gamma {
                0 => "Brightness: Moody".into(),
                100 => "Brightness: Bright".into(),
                value => format!("Brightness: +{value}%"),
            },
            DisableOsmCosmetics => {
                format!("Show OSM Cosmetics: {}", on(!self.disable_osm_cosmetics))
            }
            ClassicWalk => format!("Classic Walk: {}", on(self.classic_walk)),
            ChatOxideMark => format!("Chat Omega: {}", on(self.chat_oxide_mark)),
            ItemTooltips => format!(
                "Item Tooltips: {}",
                if self.modern_tooltips {
                    "Modern"
                } else {
                    "Classic"
                }
            ),
            CreativeMenu => format!(
                "Creative Menu: {}",
                if self.classic_creative {
                    "1.0"
                } else {
                    "1.6.4"
                }
            ),
            DroppedItems => format!(
                "Dropped Items: {}",
                if self.dropped_items_3d { "3D" } else { "Flat" }
            ),
            RaytracedAudio => format!("Raytraced Audio: {}", on(self.raytraced_audio)),
            RaytracedEchoes | RaytracedReverb | RaytracedLength | RaytracedMuffling => {
                let (name, percent) = match setting {
                    RaytracedEchoes => ("Echoes", self.raytraced_echoes),
                    RaytracedReverb => ("Reverb", self.raytraced_reverb),
                    RaytracedLength => ("Reverb Length", self.raytraced_length),
                    _ => ("Muffling", self.raytraced_muffling),
                };
                match percent {
                    0 => format!("{name}: OFF"),
                    percent => format!("{name}: {percent}%"),
                }
            }
            VoiceChat => format!("Voice Chat: {}", on(self.voice_chat)),
            VoiceMode => format!(
                "Mode: {}",
                if self.voice_push_to_talk {
                    "Push to Talk"
                } else {
                    "Voice Activation"
                }
            ),
            VoiceThreshold => format!("Activation Level: -{} dB", self.voice_threshold),
            VoiceMicVolume => format!("Mic Volume: {}%", self.voice_mic_volume),
            VoiceVolume => format!("Voice Volume: {}%", self.voice_volume),
            VoiceQuality => format!(
                "Quality: {}",
                ["Low", "Normal", "High"][usize::from(self.voice_quality.min(2))]
            ),
            VoiceIndicator => format!(
                "Talking List: {}",
                ["Hidden", "Top Left", "Top Right"][usize::from(self.voice_indicator.min(2))]
            ),
            VoiceMicMute => format!("Mute Microphone: {}", on(self.voice_mic_muted)),
            DebugWatermark => format!("F3 Watermark: {}", on(self.debug_watermark)),
            PetAge => format!(
                "Pet Age: {}",
                if self.pet_kitten { "Young" } else { "Adult" }
            ),
            DiscordPresence => format!("Discord Status: {}", on(self.discord_presence)),
            DebugPerformance => format!("F3 Performance Panel: {}", on(self.debug_performance)),
            MenuLogo => format!(
                "Logo: {}",
                match self.menu_logo {
                    self::MenuLogo::Original => "Original PNG",
                    self::MenuLogo::Classic => "Classic 3D",
                    self::MenuLogo::Oxide => "Oxide PNG",
                }
            ),
            Graphics => format!("Graphics: {}", if self.fancy { "Fancy" } else { "Fast" }),
            RenderDistance if !self.on_server => {
                format!("Render Distance: {} chunks", self.view_chunks())
            }
            RenderDistance | ServerDistance => format!(
                "Render Distance: {}",
                SERVER_VIEWS[usize::from(self.server_distance.min(3))].0
            ),
            FullDetail => match self.full_detail {
                0 => "Full Detail: Auto".into(),
                id => format!("Full Detail: {} chunks", FULL_CHUNKS[usize::from(id)]),
            },
            DistantLand => format!("Distant Land: {}", on(self.distant_land)),
            LandDetail => format!(
                "Land Detail: {}",
                LAND_DETAILS[usize::from(self.land_detail).min(LAND_DETAILS.len() - 1)].0
            ),
            EntityDistance => format!(
                "Entity Distance: {}",
                ENTITY_DISTANCES[usize::from(self.entity_distance).min(ENTITY_DISTANCES.len() - 1)]
                    .0
            ),
            SmoothLighting => format!("Smooth Lighting: {}", on(self.smooth_lighting)),
            Anaglyph => format!("3D Anaglyph: {}", on(self.anaglyph)),
            ViewBobbing => format!("View Bobbing: {}", on(self.view_bobbing)),
            GuiScale => format!(
                "GUI Scale: {}",
                ["Auto", "Small", "Normal", "Large", "4x"][self.gui_scale as usize]
            ),
            ChatScale => format!("Chat Scale: {}%", self.chat_scale),
            ChatVisible => format!(
                "Chat: {}",
                if self.chat_visible { "Shown" } else { "Hidden" }
            ),
            ChatColors => format!("Colors: {}", on(self.chat_colors)),
            ChatLinks => format!("Web Links: {}", on(self.chat_links)),
            ChatLinkPrompt => format!("Prompt on Links: {}", on(self.chat_link_prompt)),
            ChatOpacity => format!("Opacity: {}%", self.chat_opacity),
            ChatFocusedHeight => format!("Focused Height: {}px", self.chat_focused_height),
            ChatUnfocusedHeight => format!("Unfocused Height: {}px", self.chat_unfocused_height),
            ChatWidth => format!("Width: {}px", self.chat_width),
            SmoothZoom => format!("Smooth Zoom: {}", on(self.smooth_zoom)),
            Fullscreen => format!("Fullscreen: {}", on(self.fullscreen)),
            VSync => format!("VSync: {}", on(self.vsync)),
            LowLatency => format!("Low Latency: {}", on(self.low_latency)),
            FrameLimit => format!(
                "Max FPS: {}",
                if self.frame_limit == 0 {
                    "Unlimited".into()
                } else {
                    self.frame_limit.to_string()
                }
            ),
            Particles => format!(
                "Particles: {}",
                ["All", "Reduced", "Off"][self.particles as usize]
            ),
            Animations => format!("Texture Animations: {}", on(self.animations)),
            FrustumCulling => format!("Frustum Culling: {}", on(self.frustum_culling)),
            ChunkUploads => format!("Chunk Uploads: {}/frame", self.chunk_uploads),
            MeshThreads => {
                if self.mesh_threads == 0 {
                    "Mesh Threads: Auto".into()
                } else {
                    format!("Mesh Threads: {}", self.mesh_threads)
                }
            }
            ChunkBudget => format!(
                "Local Chunks: {}",
                ["Auto", "Low", "Medium", "High"][self.chunk_budget as usize]
            ),
            GpuPreference => format!(
                "GPU: {}",
                if self.prefer_integrated_gpu {
                    "Integrated"
                } else {
                    "Discrete"
                }
            ),
            Clouds => format!("Clouds: {}", on(self.clouds)),
            EntityShadows => format!("Entity Shadows: {}", on(self.entity_shadows)),
            GraphicsQuality => format!(
                "Graphics Quality: {}",
                self.graphics_level()
                    .map_or("Custom", |index| GRAPHICS_LEVELS[index].name)
            ),
        }
    }
    pub fn cycle_player_marker(&mut self, setting: Setting, forward: bool) {
        let (value, count) = match setting {
            Setting::MapPlayerMarkerShape => (
                &mut self.map_player_marker_shape,
                PLAYER_MARKER_SHAPES.len() as u8,
            ),
            Setting::MapPlayerMarkerColor => (
                &mut self.map_player_marker_color,
                PLAYER_MARKER_COLORS.len() as u8,
            ),
            _ => return,
        };
        let step = if forward { 1 } else { count - 1 };
        *value = (*value + step) % count;
    }

    pub fn change(&mut self, setting: Setting) {
        use Setting::*;
        match setting {
            Minimap => self.minimap = !self.minimap,
            MapZoom => self.map_zoom = (self.map_zoom + 1) % crate::minimap::ZOOM.len() as u8,
            MapShape => self.map_round = !self.map_round,
            MapCorner => self.map_corner = (self.map_corner + 1) % 4,
            MapOrientation => self.map_heading_up = !self.map_heading_up,
            MapPlayerMarkerShape | MapPlayerMarkerColor => self.cycle_player_marker(setting, true),
            MapCoordinates => self.map_coordinates = !self.map_coordinates,
            MapCave => self.map_cave = !self.map_cave,
            MapRadar => self.map_radar = !self.map_radar,
            MapRadarPlayerSize => self.map_radar_player_size = (self.map_radar_player_size + 1) % 3,
            MapRadarUnannounced => self.map_radar_unannounced = !self.map_radar_unannounced,
            MapRadarHeading => self.map_radar_heading = !self.map_radar_heading,
            MapRadarPlayers | MapRadarAnimals | MapRadarMobs | MapRadarSlimes | MapRadarSquid => {
                self.map_radar_categories ^= setting.radar_category().unwrap().0;
            }
            MapWaypoints => self.map_waypoints = !self.map_waypoints,
            MapDeathPoint => self.map_death_point = !self.map_death_point,
            MapMenuHint => self.map_menu_hint = !self.map_menu_hint,
            MapTransparent => self.map_transparent = !self.map_transparent,
            MapRelief => self.map_relief = !self.map_relief,
            MapBiome => self.map_biome = !self.map_biome,
            MapDepth => self.map_depth = !self.map_depth,
            MapLighting => self.map_lighting = !self.map_lighting,
            MapSnow => self.map_snow = !self.map_snow,
            MapSlime => self.map_slime = !self.map_slime,
            MapFiltering => self.map_filtering = !self.map_filtering,
            MapCompassSize => self.map_compass_size = (self.map_compass_size + 1) % 3,
            MapCoordinateSize => self.map_coordinate_size = (self.map_coordinate_size + 1) % 3,
            MapMenuHintSize => self.map_menu_hint_size = (self.map_menu_hint_size + 1) % 3,
            MapScale => self.map_scale = (self.map_scale + 1) % 5,
            Renderer => {
                self.graphics_backend = self
                    .graphics_backend
                    .next(wgpu::Instance::enabled_backend_features())
            }
            Volume(category) => {
                let volume = &mut self.volumes[category as usize];
                *volume = if *volume >= 100 {
                    0
                } else {
                    (*volume + 10).min(100)
                }
            }
            InvertMouse => self.invert_mouse = !self.invert_mouse,
            InvertFrontMouse => self.invert_front_mouse = !self.invert_front_mouse,
            Sensitivity => {}
            Difficulty => self.difficulty = (self.difficulty + 1) % 4,
            Graphics => self.fancy = !self.fancy,
            RenderDistance if !self.on_server => {
                let (current, furthest) = (self.view_chunks(), self.furthest_view());
                self.render_distance = VIEW_CHUNKS
                    .iter()
                    .enumerate()
                    .filter(|&(_, &radius)| radius <= furthest)
                    .min_by_key(|&(_, &radius)| (radius <= current, radius))
                    .unwrap()
                    .0 as u8;
            }
            SmoothLighting => self.smooth_lighting = !self.smooth_lighting,
            Anaglyph => self.anaglyph = !self.anaglyph,
            ViewBobbing => self.view_bobbing = !self.view_bobbing,
            GuiScale => self.gui_scale = (self.gui_scale + 1) % 5,
            ChatVisible => self.chat_visible = !self.chat_visible,
            ChatColors => self.chat_colors = !self.chat_colors,
            ChatLinks => self.chat_links = !self.chat_links,
            ChatLinkPrompt => self.chat_link_prompt = !self.chat_link_prompt,
            ChatOpacity | ChatFocusedHeight | ChatUnfocusedHeight | ChatWidth => {}
            ChatScale => {
                self.chat_scale = if self.chat_scale == 150 {
                    50
                } else {
                    (self.chat_scale + 10).min(150)
                }
            }
            SmoothZoom => self.smooth_zoom = !self.smooth_zoom,
            Fullscreen => self.fullscreen = !self.fullscreen,
            VSync => self.vsync = !self.vsync,
            LowLatency => self.low_latency = !self.low_latency,
            FrameLimit => {
                self.frame_limit = FRAME_LIMITS[(FRAME_LIMITS
                    .iter()
                    .position(|v| *v == self.frame_limit)
                    .unwrap_or(0)
                    + 1)
                    % FRAME_LIMITS.len()]
            }
            Particles => self.particles = (self.particles + 1) % 3,
            Animations => self.animations = !self.animations,
            FrustumCulling => self.frustum_culling = !self.frustum_culling,
            ChunkUploads => self.chunk_uploads = self.chunk_uploads % 8 + 1,
            MeshThreads => self.mesh_threads = (self.mesh_threads + 1) % 9,
            RenderDistance | ServerDistance => {
                self.server_distance = (self.server_distance + 1) % SERVER_VIEWS.len() as u8;
            }
            ChunkBudget => self.chunk_budget = (self.chunk_budget + 1) % 4,
            FullDetail => {
                self.full_detail = (self.full_detail + 1) % FULL_CHUNKS.len() as u8;
            }
            DistantLand => self.distant_land = !self.distant_land,
            LandDetail => {
                // From Auto up, and then Low.
                self.land_detail = match self.land_detail {
                    0 => 2,
                    2 => 3,
                    3 => 1,
                    _ => 0,
                }
            }
            EntityDistance => {
                self.entity_distance = (self.entity_distance + 1) % ENTITY_DISTANCES.len() as u8;
            }
            GpuPreference => self.prefer_integrated_gpu = !self.prefer_integrated_gpu,
            Clouds => self.clouds = !self.clouds,
            EntityShadows => self.entity_shadows = !self.entity_shadows,
            GraphicsQuality => {}
            CloudHeight => {
                self.cloud_height = if self.cloud_height >= 256 {
                    108
                } else {
                    (self.cloud_height + 16).min(256)
                }
            }
            DisableOsmCosmetics => self.disable_osm_cosmetics = !self.disable_osm_cosmetics,
            ClassicWalk => self.classic_walk = !self.classic_walk,
            ChatOxideMark => self.chat_oxide_mark = !self.chat_oxide_mark,
            ItemTooltips => self.modern_tooltips = !self.modern_tooltips,
            CreativeMenu => self.classic_creative = !self.classic_creative,
            DroppedItems => self.dropped_items_3d = !self.dropped_items_3d,
            RaytracedAudio => self.raytraced_audio = !self.raytraced_audio,
            VoiceChat => self.voice_chat = !self.voice_chat,
            VoiceMode => self.voice_push_to_talk = !self.voice_push_to_talk,
            VoiceQuality => self.voice_quality = (self.voice_quality + 1) % 3,
            VoiceIndicator => self.voice_indicator = (self.voice_indicator + 1) % 3,
            VoiceMicMute => self.voice_mic_muted = !self.voice_mic_muted,
            // Sliders: a click sets them where it is.
            VoiceThreshold | VoiceMicVolume | VoiceVolume => {}
            RaytracedEchoes | RaytracedReverb | RaytracedLength | RaytracedMuffling => {}
            DebugWatermark => self.debug_watermark = !self.debug_watermark,
            PetAge => self.pet_kitten = !self.pet_kitten,
            DiscordPresence => self.discord_presence = !self.discord_presence,
            DebugPerformance => self.debug_performance = !self.debug_performance,
            MenuLogo => {
                self.menu_logo = match self.menu_logo {
                    self::MenuLogo::Original => self::MenuLogo::Classic,
                    self::MenuLogo::Classic => self::MenuLogo::Oxide,
                    self::MenuLogo::Oxide => self::MenuLogo::Original,
                }
            }
            Fov => {
                self.fov = if self.fov >= 110 {
                    30
                } else {
                    (self.fov + 5).min(110)
                }
            }
            HandFov => {
                self.hand_fov = if self.hand_fov >= 110 {
                    30
                } else {
                    (self.hand_fov + 5).min(110)
                }
            }
            Brightness => {
                self.gamma = if self.gamma >= 100 {
                    0
                } else {
                    (self.gamma + 25).min(100)
                }
            }
        }
    }
    /// Existing controls always win, including controls rebound after an emote was assigned.
    pub fn emote_key_conflict(&self, key: KeyCode) -> Option<String> {
        if matches!(
            key,
            KeyCode::Escape
                | KeyCode::Enter
                | KeyCode::Backspace
                | KeyCode::Delete
                | KeyCode::ShiftLeft
                | KeyCode::ShiftRight
                | KeyCode::ControlLeft
                | KeyCode::ControlRight
                | KeyCode::AltLeft
                | KeyCode::AltRight
                | KeyCode::SuperLeft
                | KeyCode::SuperRight
        ) {
            return Some("Reserved key".into());
        }
        self.bindings
            .iter()
            .position(|k| *k == key)
            .map(|i| format!("Used by {}", CONTROLS[i].0))
    }

    pub fn emote_for_key(&self, key: KeyCode) -> Option<&str> {
        if self.emote_key_conflict(key).is_some() {
            return None;
        }
        let name = format!("{key:?}");
        self.emote_keys
            .iter()
            .find(|(_, k)| **k == name)
            .map(|(id, _)| id.as_str())
    }

    pub fn bind(&mut self, index: usize, key: KeyCode) {
        if index >= self.bindings.len() {
            return;
        }
        // Swap conflicts; no action silently loses its binding.
        let old = self.bindings[index];
        for (i, k) in self.bindings.iter_mut().enumerate() {
            if i != index && *k == key {
                *k = old;
            }
        }
        self.bindings[index] = key;
    }
    pub fn command_key(&self, key: KeyCode) -> Option<KeyCode> {
        if let Some(i) = self.bindings.iter().position(|k| *k == key) {
            return Some(CONTROLS[i].1);
        }
        if CONTROLS.iter().any(|(_, k)| *k == key) {
            return None;
        }
        Some(key)
    }
    pub fn sneaking(&self, keys: &std::collections::HashSet<KeyCode>) -> bool {
        keys.contains(&self.bindings[5])
            || (self.bindings[5] == KeyCode::ShiftLeft && keys.contains(&KeyCode::ShiftRight))
    }
    pub fn movement_keys(
        &self,
        keys: &std::collections::HashSet<KeyCode>,
    ) -> std::collections::HashSet<KeyCode> {
        let mut mapped = std::collections::HashSet::new();
        for (binding, control) in self.bindings.iter().zip(&CONTROLS).take(5) {
            if keys.contains(binding) {
                mapped.insert(control.1);
            }
        }
        if self.sneaking(keys) {
            mapped.insert(KeyCode::ShiftLeft);
        }

        mapped
    }
    pub fn load(path: &Path) -> Self {
        let values = read(path);
        let mut s = Self {
            // A choice this build lacks (Vulkan saved on macOS, or a file
            // copied from Windows) falls back to Auto instead of failing startup.
            graphics_backend: match values.get("graphics_backend").map(String::as_str) {
                Some("vulkan") => GraphicsBackend::Vulkan,
                Some("dx12") => GraphicsBackend::Dx12,
                Some("metal") => GraphicsBackend::Metal,
                Some("opengl") => GraphicsBackend::OpenGl,
                _ => GraphicsBackend::Auto,
            }
            .available_or_auto(wgpu::Instance::enabled_backend_features()),
            ..Self::default()
        };
        macro_rules! number {
            ($field:ident,$max:expr) => {
                if let Some(v) = values.get(stringify!($field)).and_then(|v| v.parse().ok()) {
                    s.$field = v;
                    s.$field = s.$field.min($max);
                }
            };
        }
        macro_rules! boolean {
            ($field:ident,$key:expr) => {
                if let Some(v) = values.get($key).and_then(|v| v.parse().ok()) {
                    s.$field = v;
                }
            };
        }
        s.volumes = read_volumes(&values);
        if let Some(value) = values
            .get("mouse_sensitivity")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
        {
            s.sensitivity = value.clamp(0., 1.);
        } else if let Some(percent) = values
            .get("sensitivity")
            .and_then(|v| v.parse::<u16>().ok())
        {
            s.sensitivity = f32::from(percent.min(200)) / 200.;
        }
        number!(difficulty, 3);
        if let Some(id) = values
            .get("render_distance")
            .and_then(|v| v.parse::<u8>().ok())
            && usize::from(id) < VIEW_CHUNKS.len()
        {
            s.render_distance = id;
            // From before servers had their own: the same, or Beta's furthest.
            s.server_distance = if id < 4 { id } else { 0 };
        }
        number!(server_distance, 3);
        number!(gui_scale, 4);
        number!(chat_scale, 150);
        s.chat_scale = s.chat_scale.max(50);
        boolean!(chat_visible, "chat_visible");
        boolean!(chat_colors, "chat_colors");
        boolean!(chat_links, "chat_links");
        boolean!(chat_link_prompt, "chat_link_prompt");
        number!(chat_opacity, 100);
        number!(chat_focused_height, 180);
        s.chat_focused_height = s.chat_focused_height.max(20);
        number!(chat_unfocused_height, 180);
        s.chat_unfocused_height = s.chat_unfocused_height.max(20);
        let chat_width = s.chat_width;
        number!(chat_width, MAX_CHAT_WIDTH);
        s.chat_width = s.chat_width.max(20);
        // 320 was the default and the widest there was: kept from then, it is the default.
        if s.chat_width == 320 && !values.contains_key("wide_chat") {
            s.chat_width = chat_width;
        }
        boolean!(smooth_zoom, "smooth_zoom");
        number!(particles, 2);
        number!(chunk_uploads, 8);
        number!(mesh_threads, 8);
        number!(chunk_budget, 3);
        number!(full_detail, FULL_CHUNKS.len() as u8 - 1);
        boolean!(distant_land, "distant_land");
        number!(land_detail, LAND_DETAILS.len() as u8 - 1);
        number!(entity_distance, ENTITY_DISTANCES.len() as u8 - 1);
        boolean!(prefer_integrated_gpu, "prefer_integrated_gpu");
        boolean!(clouds, "clouds");
        boolean!(entity_shadows, "entity_shadows");
        number!(render_scale, 100);
        if !matches!(s.render_scale, 55 | 70 | 85 | 100) {
            s.render_scale = 100;
        }
        number!(cloud_height, 256);
        s.cloud_height = s.cloud_height.max(108);
        number!(flight_speed, 100);
        s.flight_speed = s.flight_speed.max(1);
        number!(fov, 110);
        s.fov = s.fov.max(30);
        number!(hand_fov, 110);
        s.hand_fov = s.hand_fov.max(30);
        number!(gamma, 100);
        s.chunk_uploads = s.chunk_uploads.max(1);
        boolean!(minimap, "minimap");
        number!(map_zoom, crate::minimap::ZOOM.len() as u8 - 1);
        number!(map_corner, 3);
        boolean!(map_round, "map_round");
        boolean!(map_heading_up, "map_heading_up");
        number!(
            map_player_marker_shape,
            PLAYER_MARKER_SHAPES.len() as u8 - 1
        );
        number!(
            map_player_marker_color,
            PLAYER_MARKER_COLORS.len() as u8 - 1
        );
        boolean!(map_coordinates, "map_coordinates");
        boolean!(map_cave, "map_cave");
        boolean!(map_radar, "map_radar");
        boolean!(map_radar_heading, "map_radar_heading");
        number!(map_radar_categories, crate::minimap::RADAR_ALL);
        s.map_radar_categories &= crate::minimap::RADAR_ALL;
        boolean!(map_waypoints, "map_waypoints");
        boolean!(map_death_point, "map_death_point");
        boolean!(map_menu_hint, "map_menu_hint");
        boolean!(map_transparent, "map_transparent");
        boolean!(map_relief, "map_relief");
        boolean!(map_biome, "map_biome");
        boolean!(map_depth, "map_depth");
        boolean!(map_lighting, "map_lighting");
        boolean!(map_snow, "map_snow");
        boolean!(map_slime, "map_slime");
        boolean!(map_filtering, "map_filtering");
        if values
            .get("map_follow_gui")
            .is_some_and(|value| value == "false")
        {
            s.map_scale = 1;
        }
        number!(map_scale, 4);
        number!(map_compass_size, 2);
        number!(map_radar_player_size, 2);
        boolean!(map_radar_unannounced, "map_radar_unannounced");
        number!(map_coordinate_size, 2);
        number!(map_menu_hint_size, 2);
        boolean!(disable_osm_cosmetics, "disable_osm_cosmetics");
        boolean!(classic_walk, "classic_walk");
        boolean!(chat_oxide_mark, "chat_oxide_mark");
        boolean!(opengl_warning, "opengl_warning");
        boolean!(modern_tooltips, "modern_tooltips");
        boolean!(classic_creative, "classic_creative");
        boolean!(dropped_items_3d, "dropped_items_3d");
        boolean!(raytraced_audio, "raytraced_audio");
        number!(raytraced_echoes, 400);
        number!(raytraced_reverb, 400);
        number!(raytraced_length, 300);
        s.raytraced_length = s.raytraced_length.max(50);
        number!(raytraced_muffling, 200);
        boolean!(voice_chat, "voice_chat");
        boolean!(voice_push_to_talk, "voice_push_to_talk");
        boolean!(voice_mic_muted, "voice_mic_muted");
        number!(voice_threshold, 70);
        s.voice_threshold = s.voice_threshold.max(10);
        number!(voice_mic_volume, 200);
        number!(voice_volume, 200);
        number!(voice_quality, 2);
        number!(voice_indicator, 2);
        for (field, key) in [
            (&mut s.voice_input, "voice_input"),
            (&mut s.voice_output, "voice_output"),
        ] {
            if let Some(v) = values
                .get(key)
                .and_then(|v| serde_json::from_str::<String>(v).ok())
            {
                *field = v;
            }
        }
        if let Some(v) = values.get("voice_players") {
            s.voice_players = voice_players_from_json(v);
        }
        if let Some(v) = values
            .get("p2p_relay")
            .and_then(|v| serde_json::from_str::<String>(v).ok())
        {
            s.p2p_relay = relay_text(&v);
        }
        boolean!(p2p_direct, "p2p_direct");
        boolean!(p2p_warned, "p2p_warned");
        boolean!(debug_watermark, "debug_watermark");
        boolean!(pet_kitten, "pet_kitten");
        if let Some(v) = values.get("pet") {
            s.pet = crate::pet::Pet::from_key(v);
        }
        if let Some(v) = values
            .get("pet_name")
            .and_then(|v| serde_json::from_str::<String>(v).ok())
        {
            s.pet_name = crate::pet::clean_name(&v);
        }
        // Once a level, 0 for nothing and 1 or 2 for how much was shown: either is on now.
        if let Some(v) = values.get("discord_presence") {
            let level = v.parse::<u8>().ok().map(|level| level > 0);
            if let Some(shown) = v.parse().ok().or(level) {
                s.discord_presence = shown;
            }
        }
        if let Some(v) = values.get("lang").filter(|v| crate::lang::valid_code(v)) {
            s.language = v.to_string();
        }
        boolean!(debug_performance, "debug_performance");
        boolean!(invert_mouse, "invert_mouse");
        boolean!(invert_front_mouse, "invert_front_mouse");
        boolean!(fancy, "fancy");
        boolean!(smooth_lighting, "ao");
        boolean!(anaglyph, "anaglyph");
        boolean!(view_bobbing, "view_bobbing");
        boolean!(fullscreen, "fullscreen");
        boolean!(vsync, "vsync");
        boolean!(low_latency, "low_latency");
        boolean!(animations, "animations");
        boolean!(frustum_culling, "frustum_culling");
        if let Some(v) = values
            .get("frame_limit")
            .and_then(|v| v.parse().ok())
            .filter(|v| FRAME_LIMITS.contains(v))
        {
            s.frame_limit = v;
        }
        if let Some(v) = values.get("texture_pack") {
            s.texture_pack = serde_json::from_str(v).unwrap_or_default();
        }
        if let Some(v) = values.get("emote_wheel") {
            s.emote_wheel = serde_json::from_str(v).unwrap_or_default();
        }
        if let Some(v) = values.get("emote_keys") {
            s.emote_keys = serde_json::from_str(v).unwrap_or_default();
            s.emote_keys
                .retain(|id, key| !id.is_empty() && parse_key(key).is_some());
        }
        if let Some(v) = values.get("emote_wheel_version") {
            s.emote_wheel_version = v.parse().unwrap_or(0);
        }
        s.menu_logo = match values.get("menu_logo").map(String::as_str) {
            Some("classic") => MenuLogo::Classic,
            Some("oxide") => MenuLogo::Oxide,
            _ => MenuLogo::Original,
        };
        if let Some(v) = values
            .get("classic_logo_text")
            .and_then(|v| serde_json::from_str::<String>(v).ok())
        {
            s.classic_logo_text = logo_text(&v);
        }
        if let Some(v) =
            (values.get("username")).filter(|name| crate::player_appearance::valid_name(name))
        {
            s.username = v.clone();
        }
        let (bindings, zoom) = s.bindings.split_at_mut(ZOOM_BINDING);
        // Options saved before the rename to Oxide name the key hydra_flight_bindings.
        let keep_flight_bindings = ["oxide_flight_bindings", "hydra_flight_bindings"]
            .iter()
            .any(|key| values.get(*key).map(String::as_str) == Some("true"));
        for (i, key) in bindings.iter_mut().enumerate() {
            if i >= 10 && !keep_flight_bindings {
                continue;
            }
            if let Some(v) = values.get(&format!("key_{i}")).and_then(|v| parse_key(v)) {
                *key = v;
            }
        }
        zoom[0] =
            values
                .get(&format!("key_{ZOOM_BINDING}"))
                .and_then(|v| parse_key(v))
                .unwrap_or_else(|| {
                    // Old options can already use Left Ctrl for another action.
                    [CONTROLS[ZOOM_BINDING].1, KeyCode::ControlRight]
                        .into_iter()
                        .chain(bindable_keys().filter(|key| {
                            !CONTROLS[MINIMAP_BINDINGS].iter().any(|(_, k)| k == key)
                        }))
                        .find(|key| !bindings.contains(key))
                        .expect("more bindable keys than actions")
                });
        // The minimap keys were fixed before they could be bound, so an older file may
        // already use one for another action: that keeps it, and the minimap takes a free key.
        for i in MINIMAP_BINDINGS {
            let saved = values.get(&format!("key_{i}")).and_then(|v| parse_key(v));
            let earlier = &s.bindings[..i];
            let key = saved.unwrap_or_else(|| {
                std::iter::once(CONTROLS[i].1)
                    .chain(bindable_keys().filter(|key| {
                        !CONTROLS[i + 1..MINIMAP_BINDINGS.end]
                            .iter()
                            .any(|(_, k)| k == key)
                    }))
                    .find(|key| !earlier.contains(key))
                    .expect("more bindable keys than actions")
            });
            s.bindings[i] = key;
        }
        // The emote wheel's key is newer than any of those: where an older file already uses
        // it, that action keeps it and the wheel takes a free key.
        let earlier = &s.bindings[..EMOTE_BINDING];
        let emote = values
            .get(&format!("key_{EMOTE_BINDING}"))
            .and_then(|v| parse_key(v))
            .unwrap_or_else(|| {
                std::iter::once(CONTROLS[EMOTE_BINDING].1)
                    .chain(bindable_keys())
                    .find(|key| !earlier.contains(key))
                    .expect("more bindable keys than actions")
            });
        s.bindings[EMOTE_BINDING] = emote;
        // Voice chat's keys came later still, in the same way.
        for i in [PUSH_TO_TALK_BINDING, MIC_MUTE_BINDING] {
            let earlier = &s.bindings[..i];
            let key = values
                .get(&format!("key_{i}"))
                .and_then(|v| parse_key(v))
                .unwrap_or_else(|| {
                    std::iter::once(CONTROLS[i].1)
                        .chain(bindable_keys())
                        .find(|key| !earlier.contains(key))
                        .expect("more bindable keys than actions")
                });
            s.bindings[i] = key;
        }
        // The tab list's key is newer than those. It takes Tab, as in release 1.6.4, from Flight
        // speed, which had it before and goes to G or a free key. Another action the
        // player put on Tab keeps it, and the list takes a free key.
        let list = match values
            .get(&format!("key_{LIST_BINDING}"))
            .and_then(|v| parse_key(v))
        {
            Some(key) => key,
            None => {
                let tab = CONTROLS[LIST_BINDING].1;
                if s.bindings[FLIGHT_SPEED_BINDING] == tab {
                    let taken = &s.bindings[..LIST_BINDING];
                    s.bindings[FLIGHT_SPEED_BINDING] =
                        std::iter::once(CONTROLS[FLIGHT_SPEED_BINDING].1)
                            .chain(bindable_keys())
                            .find(|key| !taken.contains(key))
                            .expect("more bindable keys than actions");
                }
                let earlier = &s.bindings[..LIST_BINDING];
                std::iter::once(tab)
                    .chain(bindable_keys())
                    .find(|key| !earlier.contains(key))
                    .expect("more bindable keys than actions")
            }
        };
        s.bindings[LIST_BINDING] = list;
        // Most of the last were fixed keys. Another action the player put on one keeps it, as
        // it did then, and what the key did takes a free one; so do actions newer than the file.
        for i in COMMAND_BINDING..CONTROLS.len() {
            let earlier = &s.bindings[..i];
            let saved = values.get(&format!("key_{i}")).and_then(|v| parse_key(v));
            s.bindings[i] = saved.unwrap_or_else(|| {
                std::iter::once(CONTROLS[i].1)
                    .chain(bindable_keys())
                    .find(|key| !earlier.contains(key))
                    .expect("more bindable keys than actions")
            });
        }
        s
    }
    /// How this player hears the player named `name`.
    pub fn voice_player(&self, name: &str) -> VoicePlayer {
        self.voice_players
            .get(&name.to_lowercase())
            .copied()
            .unwrap_or_default()
    }
    /// Sets how this player hears `name`; the default is not kept.
    pub fn set_voice_player(&mut self, name: &str, player: VoicePlayer) {
        let key = name.to_lowercase();
        if player == VoicePlayer::default() {
            self.voice_players.remove(&key);
        } else {
            self.voice_players.insert(key, player);
        }
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut values = read(path);
        values.remove("december_snow");
        values.remove("hydra_flight_bindings");
        values.remove("sensitivity");
        values.insert("mouse_sensitivity".into(), self.sensitivity.to_string());
        values.insert("oxide_flight_bindings".into(), "true".into());
        values.insert("wide_chat".into(), "true".into());
        for category in Category::ALL {
            values.insert(category.key().into(), self.volume(category).to_string());
        }
        macro_rules! put {($($field:ident),*)=>{$(values.insert(stringify!($field).into(),self.$field.to_string());)*};}
        put!(
            invert_mouse,
            invert_front_mouse,
            difficulty,
            fancy,
            render_distance,
            server_distance,
            anaglyph,
            view_bobbing,
            gui_scale,
            chat_scale,
            chat_visible,
            chat_colors,
            chat_links,
            chat_link_prompt,
            chat_opacity,
            chat_focused_height,
            chat_unfocused_height,
            chat_width,
            smooth_zoom,
            fullscreen,
            vsync,
            low_latency,
            frame_limit,
            particles,
            animations,
            frustum_culling,
            chunk_uploads,
            mesh_threads,
            chunk_budget,
            full_detail,
            distant_land,
            land_detail,
            entity_distance,
            prefer_integrated_gpu,
            clouds,
            entity_shadows,
            render_scale,
            cloud_height,
            fov,
            hand_fov,
            gamma,
            debug_watermark,
            debug_performance,
            disable_osm_cosmetics,
            classic_walk,
            chat_oxide_mark,
            opengl_warning,
            modern_tooltips,
            classic_creative,
            dropped_items_3d,
            raytraced_audio,
            raytraced_echoes,
            raytraced_reverb,
            raytraced_length,
            raytraced_muffling,
            flight_speed,
            discord_presence,
            voice_chat,
            voice_push_to_talk,
            voice_threshold,
            voice_mic_volume,
            voice_volume,
            voice_mic_muted,
            voice_quality,
            voice_indicator,
            p2p_direct,
            p2p_warned
        );
        values.insert(
            "voice_input".into(),
            serde_json::to_string(&self.voice_input)?,
        );
        values.insert(
            "voice_output".into(),
            serde_json::to_string(&self.voice_output)?,
        );
        values.insert(
            "p2p_relay".into(),
            serde_json::to_string(&relay_text(&self.p2p_relay))?,
        );
        values.insert(
            "voice_players".into(),
            voice_players_to_json(&self.voice_players),
        );
        values.insert("ao".into(), self.smooth_lighting.to_string());
        put!(
            minimap,
            map_zoom,
            map_corner,
            map_round,
            map_heading_up,
            map_player_marker_shape,
            map_player_marker_color,
            map_coordinates
        );
        put!(
            map_cave,
            map_radar,
            map_radar_heading,
            map_radar_player_size,
            map_radar_unannounced,
            map_radar_categories,
            map_waypoints,
            map_death_point,
            map_menu_hint,
            map_transparent,
            map_relief,
            map_biome,
            map_depth,
            map_lighting,
            map_snow,
            map_slime,
            map_filtering,
            map_scale,
            map_compass_size,
            map_coordinate_size,
            map_menu_hint_size
        );
        values.insert(
            "graphics_backend".into(),
            self.graphics_backend.key().into(),
        );
        values.insert(
            "texture_pack".into(),
            serde_json::to_string(&self.texture_pack)?,
        );
        values.insert(
            "emote_wheel".into(),
            serde_json::to_string(&self.emote_wheel)?,
        );
        values.insert(
            "emote_keys".into(),
            serde_json::to_string(&self.emote_keys)?,
        );
        values.insert(
            "emote_wheel_version".into(),
            self.emote_wheel_version.to_string(),
        );
        values.insert("menu_logo".into(), self.menu_logo.key().into());
        values.insert("username".into(), self.username.clone());
        values.insert("lang".into(), self.language.clone());
        values.insert("pet".into(), self.pet.key().into());
        values.insert("pet_kitten".into(), self.pet_kitten.to_string());
        values.insert(
            "pet_name".into(),
            serde_json::to_string(&crate::pet::clean_name(&self.pet_name))?,
        );
        values.insert(
            "classic_logo_text".into(),
            serde_json::to_string(&logo_text(&self.classic_logo_text))?,
        );
        for (i, k) in self.bindings.iter().enumerate() {
            values.insert(format!("key_{i}"), format!("{k:?}"));
        }
        if let Some(parent) = path.parent() {
            crate::fs::create_dir_all(parent)?;
        }
        let text = values
            .into_iter()
            .map(|(k, v)| format!("{k}:{v}\n"))
            .collect::<String>();
        let tmp = path.with_extension("txt.tmp");
        crate::fs::write(&tmp, text).context("Writing options")?;
        crate::fs::rename(tmp, path).context("Saving options")
    }
}
/// The longest relay address kept, in letters.
pub const RELAY_LENGTH: usize = 120;
/// A relay's address as it is kept: without what no address has in it, and not too long.
pub fn relay_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(RELAY_LENGTH)
        .collect()
}
/// The voice players as a JSON object on one line: `{"name":{"muted":true,"volume":80}}`.
fn voice_players_to_json(players: &BTreeMap<String, VoicePlayer>) -> String {
    let object: serde_json::Map<String, serde_json::Value> = players
        .iter()
        .map(|(name, player)| {
            (
                name.clone(),
                serde_json::json!({ "muted": player.muted, "volume": player.volume }),
            )
        })
        .collect();
    serde_json::Value::Object(object).to_string()
}
fn voice_players_from_json(text: &str) -> BTreeMap<String, VoicePlayer> {
    let Ok(serde_json::Value::Object(object)) = serde_json::from_str(text) else {
        return BTreeMap::new();
    };
    object
        .into_iter()
        .filter(|(name, _)| !name.is_empty() && name.len() <= 16)
        .map(|(name, value)| {
            let player = VoicePlayer {
                muted: value["muted"].as_bool().unwrap_or(false),
                volume: value["volume"].as_u64().map_or(100, |v| v.min(200) as u8),
            };
            (name.to_lowercase(), player)
        })
        .filter(|(_, player)| *player != VoicePlayer::default())
        .collect()
}
fn read(path: &Path) -> BTreeMap<String, String> {
    crate::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.to_owned(), v.to_owned())))
        .collect()
}
pub fn parse_key(name: &str) -> Option<KeyCode> {
    bindable_keys().find(|k| format!("{k:?}") == name)
}
fn bindable_keys() -> impl Iterator<Item = KeyCode> {
    use KeyCode::*;
    let keys = [
        KeyA,
        KeyB,
        KeyC,
        KeyD,
        KeyE,
        KeyF,
        KeyG,
        KeyH,
        KeyI,
        KeyJ,
        KeyK,
        KeyL,
        KeyM,
        KeyN,
        KeyO,
        KeyP,
        KeyQ,
        KeyR,
        KeyS,
        KeyT,
        KeyU,
        KeyV,
        KeyW,
        KeyX,
        KeyY,
        KeyZ,
        Digit0,
        Digit1,
        Digit2,
        Digit3,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        Space,
        ShiftLeft,
        ShiftRight,
        ControlLeft,
        ControlRight,
        AltLeft,
        AltRight,
        Tab,
        CapsLock,
        ArrowUp,
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        Insert,
        Delete,
        Home,
        End,
        PageUp,
        PageDown,
        Backquote,
        Minus,
        Equal,
        BracketLeft,
        BracketRight,
        Backslash,
        Semicolon,
        Quote,
        Comma,
        Period,
        Slash,
        Numpad0,
        Numpad1,
        Numpad2,
        Numpad3,
        Numpad4,
        Numpad5,
        Numpad6,
        Numpad7,
        Numpad8,
        Numpad9,
        NumpadAdd,
        NumpadSubtract,
        NumpadMultiply,
        NumpadDivide,
        NumpadDecimal,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
    ];
    keys.into_iter()
}
#[cfg(test)]
mod tests;
