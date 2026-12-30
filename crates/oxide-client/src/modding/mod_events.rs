//! What passes between the game and a mod, as plain data: the view of the game a mod may
//! read, the events it is told of, and the changes it asks for. Nothing here holds a
//! reference into the game, so a script can keep none.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use winit::keyboard::KeyCode;

use super::{mod_store::Storage, mod_ui::DrawList};
use crate::mesh::BlockModel;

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
    /// Sprinting, which only a mod starts, as of the last tick.
    pub sprinting: bool,
    /// In Creative flight, and whether a second press of jump would start it.
    pub flying: bool,
    pub can_fly: bool,
}

/// What one mod changes of the player's movement (`oxide.player.set_movement`). What it
/// leaves out is left to the other mods, and then to the game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovementChange {
    pub speed: Option<f64>,
    pub fly_speed: Option<f64>,
    pub jump: Option<f64>,
    pub gravity: Option<f64>,
    pub step: Option<f32>,
    pub fly: Option<bool>,
    pub fall_damage: Option<bool>,
    pub dig: Option<f64>,
    pub reach: Option<f64>,
    pub drown: Option<bool>,
    pub fireproof: Option<bool>,
}

impl MovementChange {
    /// Puts what this mod says over what was said before.
    pub fn over(self, movement: &mut crate::player::Movement) {
        movement.speed = self.speed.unwrap_or(movement.speed);
        movement.fly_speed = self.fly_speed.unwrap_or(movement.fly_speed);
        movement.jump = self.jump.unwrap_or(movement.jump);
        movement.gravity = self.gravity.unwrap_or(movement.gravity);
        movement.step = self.step.or(movement.step);
        movement.fly = self.fly.or(movement.fly);
        movement.fall_damage = self.fall_damage.unwrap_or(movement.fall_damage);
        movement.dig = self.dig.unwrap_or(movement.dig);
        movement.reach = self.reach.or(movement.reach);
        movement.drown = self.drown.unwrap_or(movement.drown);
        movement.fireproof = self.fireproof.unwrap_or(movement.fireproof);
    }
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
    /// The game draws nothing of it.
    pub invisible: bool,
    /// A living thing's pose as the frame sees it; `None` for the rest.
    pub pose: Option<PoseView>,
}

/// How a creature stands just now, for a mod that draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PoseView {
    /// Degrees: where the body faces, how far the head is turned from it, and its tilt.
    pub body_yaw: f32,
    pub head_turn: f32,
    pub pitch: f32,
    /// EntityLiving's limb swing: where the legs are in their stride, and how far they
    /// swing.
    pub limb_phase: f32,
    pub limb_amount: f32,
    /// EntityLiving.hurtTime and deathTime, and what is left of its health.
    pub hurt: u8,
    pub death: Option<u8>,
    pub health: u8,
    pub flags: u8,
    pub burning: bool,
    /// How far the frame is into the tick, from 0 to 1.
    pub partial: f32,
    /// A mod's creature's shown numbers, on the last tick and on this one.
    pub shown: ([f32; 8], [f32; 8]),
}

/// The camera a frame is drawn from, for placing a point of the world on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    /// From a place relative to `eye` to clip space.
    pub matrix: glam::Mat4,
    pub eye: glam::DVec3,
}

/// What one mod makes of the view (`oxide.camera.set`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewSpec {
    pub change: crate::camera::ViewChange,
    /// The field of view glides to what is asked for, rather than jumping.
    pub smooth: bool,
    pub perspective: Option<crate::camera::Perspective>,
}

/// A shake of the view that dies away (`oxide.camera.shake`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shake {
    /// The mods' clock when it began.
    pub started: f64,
    pub seconds: f64,
    /// Degrees, at its start.
    pub strength: f32,
}

/// What a mod asks of the player's own animation (`oxide.anim`).
#[derive(Clone, Debug, PartialEq)]
pub enum EmoteRequest {
    /// One the client knows, by its id.
    Known(String),
    /// One from the mod's pack.
    Own(Arc<crate::emote::Clip>),
    Stop,
}

/// A sound from a mod's pack to be played once (`oxide.audio.play_file`).
#[derive(Clone, Debug, PartialEq)]
pub struct ClipRequest {
    /// The host's name for it: no other clip has it while this one is held.
    pub name: String,
    pub clip: Arc<Vec<u8>>,
    pub volume: f32,
    pub pitch: f32,
    pub position: Option<[f64; 3]>,
}

/// What the player carries and has open, as a mod may read it (`oxide.inventory`).
#[derive(Clone, Debug, PartialEq)]
pub struct InventoryView {
    /// Window 0's: crafting 0 to 4, armour 5 to 8, storage 9 to 35, hotbar 36 to 44.
    pub slots: [Option<crate::inventory::ItemStack>; 45],
    /// The hotbar slot in hand, from 0.
    pub selected: u8,
    pub cursor: Option<crate::inventory::ItemStack>,
    pub window: Option<WindowView>,
}

impl Default for InventoryView {
    fn default() -> Self {
        Self {
            slots: [None; 45],
            selected: 0,
            cursor: None,
            window: None,
        }
    }
}

/// The container that is open.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowView {
    pub kind: &'static str,
    pub title: String,
    /// Its own slots, the player's left out.
    pub slots: Vec<Option<crate::inventory::ItemStack>>,
}

/// The blocks near the player, as a mod may read them, and the weather. The chunks are the
/// world's own, shared and not copied: a mod reads them as they were when the game last
/// filled this in, a tick ago at most.
#[derive(Clone, Default)]
pub struct WorldView {
    pub chunks: crate::chunk_map::ChunkMap,
    /// How hard it rains and thunders, from 0 to 1, as the sky is drawn.
    pub rain: f32,
    pub thunder: f32,
}

impl WorldView {
    /// The block at a place and its metadata; `None` where no chunk is loaded.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<(u8, u8)> {
        let chunk = self.chunks.get(&(x >> 4, z >> 4))?;
        if !(0..crate::chunk::CHUNK_HEIGHT as i32).contains(&y) {
            return Some((0, 0));
        }
        Some(chunk.get_block(glam::IVec3::new(x & 15, y, z & 15)))
    }

    /// The light the blocks give a place and the light the sky gives it, each 0 to 15, as
    /// the chunk holds them; `None` where no chunk is loaded.
    pub fn light(&self, x: i32, y: i32, z: i32) -> Option<(u8, u8)> {
        let chunk = self.chunks.get(&(x >> 4, z >> 4))?;
        if y < 0 {
            return Some((0, 0));
        }
        if y >= crate::chunk::CHUNK_HEIGHT as i32 {
            return Some((0, 15));
        }
        let at = glam::IVec3::new(x & 15, y, z & 15);
        Some((chunk.get_block_light(at), chunk.get_sky_light(at)))
    }
}

impl std::fmt::Debug for WorldView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorldView")
            .field("chunks", &self.chunks.len())
            .field("rain", &self.rain)
            .field("thunder", &self.thunder)
            .finish()
    }
}

/// The weather of a mod's own making (`oxide.weather.set`) where the camera is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherHere {
    /// How much of the ground within six blocks is rained on, from 0 to 1; snow is not
    /// rain.
    pub rain: f32,
    /// Something is overhead: the rain does not reach the camera.
    pub roof: bool,
    /// How far inside a cloud the camera is, from 0 to 1.
    pub cloud: f32,
}

/// What a mod asks of a sound of its own that plays over and over (`oxide.audio.loop`).
#[derive(Clone, Debug, PartialEq)]
pub enum LoopCommand {
    /// The sound is to be made ready, silent until its volume is set.
    Start {
        id: u32,
        clip: Arc<Vec<u8>>,
    },
    /// How loud it is beside the volume of its category, and how fast it plays.
    Set {
        id: u32,
        volume: f32,
        pitch: f32,
    },
    Stop {
        id: u32,
    },
}

/// What a mod may read of the game. The game fills it in before each batch of callbacks.
#[derive(Clone, Debug)]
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
    /// The blocks near the player. Filled only while a mod reads them; a view without
    /// them keeps the last one's.
    pub blocks: Option<Arc<WorldView>>,
    /// The weather at the camera, while a mod's weather is set.
    pub weather: Option<WeatherHere>,
    /// The world's time in ticks, with the part of a tick, as the sky is drawn.
    pub time: Option<f64>,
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
    pub inventory: InventoryView,
    /// `entities` is filled in: an entity that is not there is not in the world.
    pub entities_known: bool,
    /// The climate the world's biomes come from; `None` outside a world.
    pub climate: Option<Arc<crate::biome::Climate>>,
    /// How far the hour and the weather darken the sky's light, from 0 to 11.
    pub darkness: u8,
    /// The layer the renderer holds each player's skin in, by the player's name in lower
    /// case. Filled only while a mod draws heads.
    pub heads: Arc<HashMap<String, u32>>,
    /// What the minimap that was built into the game left behind for the world being played.
    pub old_minimap: Option<Arc<super::old_minimap::OldMinimap>>,
    /// The emote the player is playing, by its id, and those the client knows: each its id
    /// and its name.
    pub emote: Option<String>,
    pub emotes: Arc<Vec<(String, String)>>,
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
            blocks: None,
            weather: None,
            time: None,
            controls: [false; CONTROLS.len()],
            keys: Vec::new(),
            taken: Vec::new(),
            mod_keys: Vec::new(),
            glyph_widths: [6; 256],
            inventory: InventoryView::default(),
            entities_known: false,
            heads: Arc::default(),
            old_minimap: None,
            climate: None,
            darkness: 0,
            emote: None,
            emotes: Arc::default(),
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
    Join {
        server: String,
        singleplayer: bool,
    },
    /// The player left it.
    Leave,
    /// A line of chat from the server, passwords already blanked.
    Chat(String),
    /// The player is in another dimension, or back from the dead.
    Dimension(i8),
    Respawn,
    /// The GUI is another size, in its units.
    Resize(f32, f32),
    /// A chunk came within the reach of a mod's reads, or left it.
    ChunkLoaded(i32, i32),
    ChunkUnloaded(i32, i32),
    /// A block in that reach is another than it was: each an id and its metadata.
    BlockChanged {
        at: [i32; 3],
        now: (u8, u8),
        before: (u8, u8),
    },
    EntityAdded(EntityView),
    EntityRemoved(i32),
    /// The player's own emote, by its id.
    EmoteStarted(String),
    EmoteEnded(String),
    /// What happened to a block or an item of a mod's in the singleplayer world.
    World(crate::content::WorldEvent),
    /// What a mod told the others (`oxide.events.emit`): `name` begins with its id.
    Message {
        name: String,
        data: serde_json::Value,
    },
}

impl Event {
    /// The one mod the event is for, where it is that mod's own data.
    pub fn owner(&self) -> Option<&str> {
        match self {
            Self::World(event) => event.owner(),
            _ => None,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Tick => "tick",
            Self::Frame(_) => "frame",
            Self::Join { .. } => "join",
            Self::Leave => "leave",
            Self::Chat(_) => "chat",
            Self::Dimension(_) => "dimension",
            Self::Respawn => "respawn",
            Self::Resize(..) => "resize",
            Self::ChunkLoaded(..) => "chunk_loaded",
            Self::ChunkUnloaded(..) => "chunk_unloaded",
            Self::BlockChanged { .. } => "block_changed",
            Self::EntityAdded(_) => "entity_added",
            Self::EntityRemoved(_) => "entity_removed",
            Self::EmoteStarted(_) => "emote_started",
            Self::EmoteEnded(_) => "emote_ended",
            Self::World(event) => match event {
                crate::content::WorldEvent::Ticked { .. } => "block_ticked",
                crate::content::WorldEvent::Broken { .. } => "block_broken",
                crate::content::WorldEvent::Used { .. } => "block_used",
                crate::content::WorldEvent::Placed { .. } => "block_placed",
                crate::content::WorldEvent::ItemUsed { .. } => "item_used",
                crate::content::WorldEvent::Arrived { .. } => "arrived",
                crate::content::WorldEvent::WorldTick { .. } => "world_tick",
                crate::content::WorldEvent::ChunkGenerated { .. } => "chunk_generated",
                crate::content::WorldEvent::TileLoaded { .. } => "tile_loaded",
                crate::content::WorldEvent::TileUnloaded { .. } => "tile_unloaded",
                crate::content::WorldEvent::TileRemoved { .. } => "tile_removed",
                crate::content::WorldEvent::EntityHurt { .. } => "entity_hurt",
                crate::content::WorldEvent::EntityAttacked { .. } => "entity_attacked",
                crate::content::WorldEvent::EntityDied { .. } => "entity_died",
                crate::content::WorldEvent::EntityUsed { .. } => "entity_used",
                crate::content::WorldEvent::PlayerHurt { .. } => "player_hurt",
                crate::content::WorldEvent::PlayerAttack { .. } => "attack",
            },
            Self::Message { name, .. } => name,
        }
    }
}

/// The names `oxide.events.on` accepts.
pub const EVENTS: [&str; 32] = [
    "tick",
    "frame",
    "join",
    "leave",
    "chat",
    "dimension",
    "respawn",
    "resize",
    "chunk_loaded",
    "chunk_unloaded",
    "block_changed",
    "entity_added",
    "entity_removed",
    "emote_started",
    "emote_ended",
    "block_ticked",
    "block_broken",
    "block_used",
    "block_placed",
    "item_used",
    "arrived",
    "world_tick",
    "chunk_generated",
    "tile_loaded",
    "tile_unloaded",
    "tile_removed",
    "entity_hurt",
    "entity_attacked",
    "entity_died",
    "entity_used",
    "player_hurt",
    "attack",
];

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
    /// Creative flight is to start or end.
    Fly(bool),
    Emote(EmoteRequest),
    /// The other mods are to be told something: the event's full name, and its data.
    Emit(String, serde_json::Value),
    /// Something asked of the singleplayer world.
    World(crate::content::WorldOrder),
}

/// One of the game's sounds a mod asked to be played (`oxide.audio.play`).
#[derive(Clone, Debug, PartialEq)]
pub struct SoundRequest {
    /// Beta's name for it, such as `ambient.cave.cave` or `random.click`.
    pub name: String,
    pub volume: f32,
    pub pitch: f32,
    /// Where in the world it sounds; at the player's ears if nowhere.
    pub position: Option<[f64; 3]>,
}

/// A tile of the terrain atlas a mod filled with a picture of its own
/// (`oxide.assets.tile`). The host gives it one of the atlas's unused tiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileSlot {
    /// The number the mod knows it by: the atlas tile, once the host has chosen one.
    pub tile: u16,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    /// The picture the texture pack in use may give in its place.
    pub pack: Option<PackPicture>,
    /// Its frames, where it moves: `rgba` is the first of them.
    pub frames: Option<Arc<TileFrames>>,
}

/// A mod's tile that moves, as a texture's `.mcmeta` animation does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileFrames {
    /// Every frame, `side` pixels square, one under another.
    pub rgba: Vec<u8>,
    pub side: u32,
    pub count: u32,
    /// The frames in the order they show; each in turn if empty.
    pub order: Vec<u32>,
    /// Ticks each shows.
    pub time: u32,
}

/// A picture in a texture pack that stands in for one of a mod's own, as ModLoader read a
/// mod's textures through the pack: a pack made for the mod brings its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackPicture {
    /// The file's path in the pack, such as `betterleaves/blocks/better_leaves_oak.png`.
    pub path: String,
    /// The part of the mod's own image the tile shows (x, y, width, height) and that
    /// image's size: the same part of the pack's file is shown, whatever its size.
    pub part: [u32; 4],
    pub of: [u32; 2],
}

thread_local! {
    /// Which of `FREE_TILES` are taken. The mods run on the game's thread alone.
    static TILES_TAKEN: std::cell::RefCell<[bool; FREE_TILES.len()]> =
        const { std::cell::RefCell::new([false; FREE_TILES.len()]) };
}

/// The atlas tiles a mod holds. They are free again when this is dropped, with the mod.
#[derive(Debug, Default)]
pub struct TileClaims(Vec<u16>);

impl TileClaims {
    /// One more tile, or `None` when every free tile of the atlas is taken.
    pub fn claim(&mut self) -> Option<u16> {
        let tile = TILES_TAKEN.with_borrow_mut(|taken| {
            let index = taken.iter().position(|taken| !taken)?;
            taken[index] = true;
            Some(FREE_TILES[index])
        })?;
        self.0.push(tile);
        Some(tile)
    }
}

impl Drop for TileClaims {
    fn drop(&mut self) {
        // The thread's own store may already be gone when the game is closing.
        let _ = TILES_TAKEN.try_with(|taken| {
            let mut taken = taken.borrow_mut();
            for tile in &self.0 {
                if let Some(index) = FREE_TILES.iter().position(|free| free == tile) {
                    taken[index] = false;
                }
            }
        });
    }
}

thread_local! {
    /// Which of `FREE_ITEM_TILES` are taken.
    static ITEM_TILES_TAKEN: std::cell::RefCell<[bool; FREE_ITEM_TILES.len()]> =
        const { std::cell::RefCell::new([false; FREE_ITEM_TILES.len()]) };
}

/// The tiles of the sheet of items a mod holds. They are free again when this is dropped.
#[derive(Debug, Default)]
pub struct ItemTileClaims(Vec<u8>);

impl ItemTileClaims {
    /// One more tile, or `None` when every free tile of the sheet is taken.
    pub fn claim(&mut self) -> Option<u8> {
        let tile = ITEM_TILES_TAKEN.with_borrow_mut(|taken| {
            let index = taken.iter().position(|taken| !taken)?;
            taken[index] = true;
            Some(FREE_ITEM_TILES[index])
        })?;
        self.0.push(tile);
        Some(tile)
    }
}

impl Drop for ItemTileClaims {
    fn drop(&mut self) {
        let _ = ITEM_TILES_TAKEN.try_with(|taken| {
            let mut taken = taken.borrow_mut();
            for tile in &self.0 {
                if let Some(index) = FREE_ITEM_TILES.iter().position(|free| free == tile) {
                    taken[index] = false;
                }
            }
        });
    }
}

/// The tiles of `gui/items.png` nothing of Beta's is drawn from, in the order mods are
/// given them: its lower rows, but for the dyes' two columns and the two records.
pub const FREE_ITEM_TILES: [u8; 102] = {
    let mut tiles = [0; 102];
    let (mut at, mut tile) = (0, 144_u16);
    while tile < 256 {
        let dye = tile < 192 && tile % 16 >= 14;
        if tile != 151 && tile != 167 && !dye && tile != 240 && tile != 241 {
            tiles[at] = tile as u8;
            at += 1;
        }
        tile += 1;
    }
    tiles
};

/// The atlas tiles of Beta's 16 rows nothing of Beta's is drawn from. The rows of the first
/// half of the atlas are left alone: texture packs paint there.
const BETA_FREE_TILES: [u16; 70] = [
    136, 137, 138, 139, 141, 142, 143, 148, 153, 154, 155, 156, 157, 158, 159, 166, 167, 168, 169,
    170, 171, 172, 173, 174, 175, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 196, 197, 198,
    199, 200, 201, 202, 203, 204, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 226, 227,
    228, 229, 230, 231, 232, 233, 234, 235, 236, 250, 251, 252, 253,
];

/// The atlas tiles mods are given, in order: those of Beta's rows nothing is drawn from, which
/// even the far land can show, then every tile of the 16 rows below them (`assets::ATLAS_ROWS`).
pub const FREE_TILES: [u16; 70 + 256] = {
    let mut tiles = [0; 70 + 256];
    let mut at = 0;
    while at < 70 {
        tiles[at] = BETA_FREE_TILES[at];
        at += 1;
    }
    while at < 70 + 256 {
        tiles[at] = 256 + (at - 70) as u16;
        at += 1;
    }
    tiles
};

/// A picture of the terrain from above, one texel a block, as Rei's Minimap draws it or in
/// the texture pack's colours.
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
    /// Each block in the colour of its tile in the texture pack in use (`mod_map/pack.rs`),
    /// not in Rei's.
    pub pack: bool,
    /// What shows where there is nothing to draw and through what is seen through, as
    /// `0xRRGGBB`; those parts are left clear if `None`.
    pub background: Option<u32>,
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
    /// The land the last picture was asked of.
    pub asked: Option<MapArea>,
    /// Something in it has changed since, or the picture could not be drawn.
    pub stale: bool,
}

/// The land of a map's picture, and how dark the sky over it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapArea {
    pub center: [i32; 2],
    /// How many blocks out from the centre it goes.
    pub reach: i32,
    pub darkness: u8,
}

impl MapArea {
    /// Whether a chunk is in it.
    pub fn holds(&self, (x, z): (i32, i32)) -> bool {
        [(x, self.center[0]), (z, self.center[1])]
            .iter()
            .all(|&(chunk, at)| ((at - self.reach) >> 4..=(at + self.reach) >> 4).contains(&chunk))
    }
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
/// Chat commands a mod may add.
pub const MAX_CHAT_COMMANDS: usize = 32;
pub const MAX_HUD_LAYERS: usize = 32;
pub const MAX_SUBSCRIPTIONS: usize = 256;
pub const MAX_TIMERS: usize = 256;
pub const MAX_COMMANDS: usize = 64;
/// Images and maps a mod may hold, the decoded bytes of all of them, and an image's side.
pub const MAX_TEXTURES: usize = 256;
pub const MAX_TEXTURE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_TEXTURE_SIDE: u32 = 1024;
pub const MAX_MAPS: usize = 4;
/// Atlas tiles a mod may fill, the side of the picture it fills one with, and the blocks
/// it may draw its own way.
pub const MAX_TILES: usize = 256;
/// Tiles of the sheet of items a mod may fill.
pub const MAX_ITEM_TILES: usize = 102;
/// Blocks, items, recipes and dimensions a mod may add.
pub const MAX_BLOCKS: usize = 96;
pub const MAX_ITEMS: usize = 512;
pub const MAX_RECIPES: usize = 1024;
pub const MAX_DIMENSIONS: usize = 4;
pub const MAX_TILE_SIDE: u32 = 256;
pub const MAX_BLOCK_MODELS: usize = 32;
/// The blocks a mod may give shapes of its own, and the boxes of one.
pub const MAX_BLOCK_SHAPES: usize = 32;
pub const MAX_SHAPE_BOXES: usize = 64;
/// The blocks, or kinds of a block, whose light a mod may colour.
pub const MAX_LIGHT_COLORS: usize = 64;
/// Sounds of its own a mod may have playing over and over.
pub const MAX_LOOPS: usize = 4;
/// Shakes of the view a mod may have going at once.
pub const MAX_SHAKES: usize = 8;
/// Functions a mod may offer the others.
pub const MAX_EXPORTS: usize = 64;
/// Particles a mod may ask for between two of the game's turns, sounds a second, and the
/// blocks' display ticks it is told of in one tick.
pub const MAX_PARTICLE_SPAWNS: usize = 256;
pub const SOUND_RATE: u32 = 20;
pub const MAX_DISPLAY_TICKS: usize = 256;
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
    /// What the mod asked of the world since the game's last turn (`MAX_WORLD_ORDERS`).
    pub world_asked: usize,
    pub name: String,
    pub version: String,
    pub commands: Vec<ModCommand>,
    pub bindings: Vec<Binding>,
    /// Keys the mod gave its own bindings, for the host to remember.
    pub rebinds: Vec<(String, Option<KeyCode>)>,
    /// What the mod holds the sneak control at, and when it said so: the latest of all the
    /// mods' wins.
    pub sneak: Option<(u64, bool)>,
    /// The same for sprinting, and for the player's movement.
    pub sprint: Option<(u64, bool)>,
    pub movement: Option<(u64, MovementChange)>,
    /// What the mod makes of the view, and the shakes it gave it that are not over.
    pub view: Option<(u64, ViewSpec)>,
    pub shakes: Vec<Shake>,
    /// This frame's drawing in the world.
    pub world_draw: super::mod_world::WorldList,
    /// What it has standing in the world until it takes it away.
    pub things: super::mod_placed::Things,
    /// The blocks the mod gives shapes of its own, by id, and the colours it has the light
    /// of blocks spread, by id and, for one kind of a block alone, metadata.
    pub shapes: BTreeMap<u8, Arc<crate::mesh::BlockShape>>,
    pub glows: BTreeMap<(u8, Option<u8>), u32>,
    pub looks_changed: bool,
    pub shading: Option<(u64, crate::lighting::Shading)>,
    /// The halo the mod has about the blocks whose light has a colour.
    pub halo: Option<(u64, crate::glow::Halo)>,
    /// Particles with pictures of the mod's own, asked for as `particles` are.
    pub pictures: Vec<crate::ambient_particles::PictureParticle>,
    /// Sounds of the mod's own asked for and not yet handed to the game.
    pub clips: Vec<ClipRequest>,
    /// The other running mods, and what each lets the rest call.
    pub peers: super::mod_api::Peers,
    pub storage: Storage,
    /// This frame's drawing, layer after layer.
    pub draw: DrawList,
    /// This frame's drawing of the mod's screen, over everything else.
    pub screen_draw: DrawList,
    /// The mod has a screen it means to be open.
    pub screen: bool,
    pub textures: Vec<TextureSlot>,
    /// Its textures that are one of the game's own pictures (`game:mob/cow.png`), by their
    /// path among `assets::SKIN_FILES`, with the height of the picture the model was made for
    /// over its width: the host fills them from the texture pack in use.
    pub game_textures: Vec<(u32, String, f32)>,
    /// Pixels the renderer has still to be given.
    pub uploads: Vec<TextureUpload>,
    pub maps: Vec<MapSlot>,
    /// The mod read the entities lately: the game goes on filling them in.
    pub reads_entities: bool,
    /// The mod drew a player's head lately: the game goes on saying where the skins are.
    pub reads_heads: bool,
    /// The mod read the blocks or the weather lately: the game goes on filling them in.
    pub reads_world: bool,
    /// The atlas tiles the mod filled, and whether the host has still to take them up.
    pub tiles: Vec<TileSlot>,
    pub tile_claims: TileClaims,
    pub tiles_changed: bool,
    /// The tiles of the sheet of items the mod filled.
    pub item_tiles: Vec<TileSlot>,
    pub item_tile_claims: ItemTileClaims,
    pub item_tiles_changed: bool,
    /// The blocks, items, recipes and dimensions the mod adds to the game's own.
    pub content: crate::content::Content,
    pub content_changed: bool,
    /// The blocks the mod draws its own way, by id.
    pub models: BTreeMap<u8, BlockModel>,
    pub models_changed: bool,
    /// The colours the mod gives the light of blocks, as `0xRRGGBB`, by id and, for one
    /// kind of a block alone, metadata.
    pub light_colors: BTreeMap<(u8, Option<u8>), u32>,
    pub lights_changed: bool,
    /// The weather the mod puts in the game's place, if it does.
    pub weather: Option<Arc<super::mod_weather::WeatherSpec>>,
    pub weather_changed: bool,
    /// The stars and lines the mod fixes in the sky, if it does, and what it draws there
    /// for the time being.
    pub sky: Option<Arc<super::mod_sky::SkySpec>>,
    pub sky_changed: bool,
    pub sky_frame: Option<Arc<super::mod_sky::SkyFrame>>,
    /// Where the mod has the fog over the land begin and be whole, as shares of the render
    /// distance, if it says (`oxide.fog.set`).
    pub fog: Option<(f32, f32)>,
    /// The looping sounds the mod holds, by the host's name for each, and what it has
    /// asked of them since the host last took it.
    pub loops: Vec<u32>,
    pub loop_commands: Vec<LoopCommand>,
    /// Those of its sounds that are rain, by their files' names.
    pub rain_loops: Vec<u32>,
    /// The blocks whose display ticks the mod listens for, by id.
    pub display_blocks: Vec<u8>,
    /// Particles and sounds asked for and not yet handed to the game.
    pub particles: Vec<crate::ambient_particles::ModParticle>,
    pub sounds: Vec<SoundRequest>,
    pub sound_rate: Rate,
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
