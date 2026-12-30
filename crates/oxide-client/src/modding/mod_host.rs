//! The mod host: finds the packs, runs each in its own VM, and stands between them and the
//! game. The game hands it a view of itself and the events; it hands back what the mods
//! asked for. Everything a mod registered is held under the mod and goes when it stops.
//!
//! A mod that raises errors is given strikes and then stopped, and one that is stuck is
//! stopped the first time; a panic in the host itself switches every mod off rather than ending the game.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use winit::keyboard::KeyCode;

use super::{
    mod_api::{Budget, CallError, Failure, Peers, Pointer, Vm},
    mod_console::Console,
    mod_events::{
        ALL_ENTITIES, CameraView, ClipRequest, ENTITY_KINDS, EmoteRequest, Event, HostView, Level,
        LoopCommand, MAX_DISPLAY_TICKS, MapRequest, ModCommand, ModState, SoundRequest,
        TextureUpload, TileSlot, WorldView,
    },
    mod_pack::{self, Pack},
    mod_store::{Choices, Storage},
    mod_ui::Composite,
};
use crate::{
    ambient_particles::ModParticle,
    frame_metrics::mod_time::{Stage, stage},
    mesh::BlockModel,
};

mod session;
pub use session::MAX_SESSION_PACKS;

/// The game's tick, which the `tick` event follows.
const TICK: f64 = 0.05;
/// How long one callback, a load and a `shutdown` may run. These are for scripts that are
/// stuck, not slow ones: BuildCraft with hundreds of engines takes a few milliseconds a tick,
/// and a mod that is stopped for being slow is worse for the player than a slow frame. The
/// game stands still until the limit, so a mod that meets it is stopped the first time.
/// `BATCH_LIMIT` is the time all the mods' callbacks share in one update; once it is spent the
/// rest wait for the next, and nobody is stopped for it. A frame has no such limit: what is
/// not drawn in it is not there, so one slow mod would have the others' HUDs flash and their
/// screens never show.
/// The tests run many at once on every core, and a test's thread can be kept waiting longer
/// than a mod may run: there the limits are wide, so that only a runaway script meets them.
/// What the limits do is tested with limits of the tests' own (`mod_api/tests.rs`).
const CALL_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 500 } else { 3000 });
const BATCH_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 5000 } else { 8 });
#[cfg(not(test))]
const fn batch_limit() -> Duration {
    BATCH_LIMIT
}
#[cfg(test)]
thread_local! {
    /// The batch limit of this thread's test, for one that has the mods run out of it.
    static BATCH: std::cell::Cell<Duration> = const { std::cell::Cell::new(BATCH_LIMIT) };
}
#[cfg(test)]
fn batch_limit() -> Duration {
    BATCH.get()
}
const LOAD_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 2000 } else { 10_000 });
const SHUTDOWN_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 1000 } else { 3000 });
/// This many failed callbacks in this long stop a mod.
const STRIKES: usize = 5;
const STRIKE_WINDOW: Duration = Duration::from_secs(10);
/// Lines waiting for the player's chat; older ones give way.
const CHAT_LINES: usize = 50;
/// The game goes on filling in the entities this long after a mod last read them.
const ENTITIES_KEPT: f64 = 2.;
/// And the blocks near the player this long after one last read a block or the weather.
const WORLD_KEPT: f64 = 2.;
/// Particles and sounds waiting for the game; more than this and the rest are left out.
const PARTICLES_WAITING: usize = 1024;
const SOUNDS_WAITING: usize = 64;
/// Events waiting for the mods to have time for them; past this the newest are left out.
const EVENTS_WAITING: usize = 8192;
/// What the mods ask of the singleplayer world between two of the game's turns; past this
/// the rest are left out.
const WORLD_ORDERS: usize = 16384;
/// Blocks told of as changed in one chunk at a time: more than this is another chunk in its
/// place, and is told of as that.
const CHUNK_CHANGES: usize = 512;
/// How long what a HUD layer drew is drawn again without asking the mod: 250 times a second is
/// as often as any screen shows.
const HUD_KEPT: f64 = 0.004;
/// Escape pressed again within this long closes a screen whatever the screen says.
const ESCAPE_AGAIN: Duration = Duration::from_secs(1);
const NOTICE: &str = "§e[Mods]§f ";

/// What the HUD layers are given to draw by, but for what moves with the player.
#[derive(Clone, Copy, PartialEq)]
pub struct HudLook {
    pub camera: Option<CameraView>,
    pub gui: (f32, f32),
    pub gui_scale: f32,
    pub window: (u32, u32),
    pub screen: Option<&'static str>,
    pub debug_shown: bool,
    pub dimension: i8,
    pub in_world: bool,
}

impl HudLook {
    fn of(view: &HostView) -> Self {
        Self {
            camera: view.camera,
            gui: view.gui,
            gui_scale: view.gui_scale,
            window: view.window,
            screen: view.screen,
            debug_shown: view.debug_shown,
            dimension: view.player.dimension,
            in_world: view.in_world,
        }
    }

    /// Whether it is as `last` but for the camera, and whether that moved.
    fn beside(&self, last: Option<Self>) -> (bool, bool) {
        let Some(last) = last else {
            return (false, true);
        };
        let still = Self {
            camera: self.camera,
            ..last
        };
        (still == *self, last.camera != self.camera)
    }
}

/// What the mods drew, as the renderer takes it. The versions are others when what they are of
/// is.
#[derive(Default)]
pub struct Drawn {
    pub hud: Composite,
    pub screen: Composite,
    pub hud_version: u64,
    pub screen_version: u64,
    /// Whose screen it is.
    screen_of: Option<String>,
    pub scene: super::mod_world::WorldComposite,
    /// The host's `hud_drawn` that `hud` was put together from.
    hud_drawn: Option<u64>,
    /// For the next one, which is compared with the last.
    spare: Composite,
}

impl Drawn {
    /// Puts `next` in the place of `held` if it is not the same drawing.
    fn replace(held: &mut Composite, next: &mut Composite, version: &mut u64) {
        if held != next {
            static VERSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            std::mem::swap(held, next);
            // No two drawings have the same, whoever holds them.
            *version = VERSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Enabled,
    /// Switched off by the player.
    Disabled,
    /// Stopped by the host, and why.
    Faulted(String),
    /// Never started: the pack or its place among the others is wrong, and how.
    Rejected(String),
}

impl Status {
    fn label(&self) -> String {
        match self {
            Self::Enabled => "§aon".into(),
            Self::Disabled => "§7off".into(),
            Self::Faulted(reason) => format!("§cstopped§f: {reason}"),
            Self::Rejected(reason) => format!("§cnot loaded§f: {reason}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// From `mods/local` in the data folder.
    Local,
    /// The folder given with `--mod-dev`, loaded again whenever a file in it changes.
    Dev,
    /// Sent by the player whose world this one is visiting, for as long as the visit lasts.
    Session,
}

struct Slot {
    id: String,
    name: String,
    version: String,
    source: Source,
    path: PathBuf,
    pack: Option<Pack>,
    reach: session::Reach,
    status: Status,
    state: Rc<RefCell<ModState>>,
    vm: Option<Vm>,
    strikes: VecDeque<Instant>,
    /// The first error has been shown in chat; the rest go to the log alone.
    told: bool,
    warned_draw: bool,
}

/// One mod, as a screen or a command lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    /// Where its pack is: a folder or an `.oxmod`.
    pub path: PathBuf,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source: Source,
    pub status: Status,
    /// Why it cannot be switched on or off now, if it cannot.
    pub held: Option<&'static str>,
    /// The bytes its VM holds; 0 when it is not running.
    pub memory: usize,
    /// Each binding's id, its name and its key.
    pub bindings: Vec<(String, String, Option<KeyCode>)>,
}

/// How the mods have blocks look (`ModHost::take_looks`).
pub struct Looked {
    /// For the mesher; `None` when there is nothing it draws in another way.
    pub looks: Option<crate::mesh::Looks>,
    /// The colours lights spread in, by block and, for one kind of it alone, metadata.
    pub glows: Vec<((u8, Option<u8>), [f32; 3])>,
}

/// The game's own pictures by their paths among `assets::SKIN_FILES`.
pub type GamePictures = std::collections::HashMap<String, image::RgbaImage>;

pub struct ModHost {
    /// `mods` in the data folder.
    root: PathBuf,
    /// The visit to another player's world, while there is one.
    session: Option<session::Visit>,
    /// While this player's world is open to others, the ids of the mods these run as well.
    frozen: Option<BTreeSet<String>>,
    active: bool,
    slots: Vec<Slot>,
    view: Rc<RefCell<HostView>>,
    console: Console,
    choices: Choices,
    /// Seconds of updates so far: the mods' clock.
    clock: f64,
    last_update: Option<Instant>,
    /// The time since the mods last had a turn.
    since_turn: f64,
    in_world: bool,
    tick_debt: f64,
    last_scan: Instant,
    dev_print: u64,
    last_flush: f64,
    rotation: usize,
    /// Keys the game's own controls have, which a mod's default may not take.
    taken: Vec<KeyCode>,
    chat: VecDeque<String>,
    sends: Vec<String>,
    /// The mod whose screen is open, by its id.
    screen: Option<String>,
    last_escape: Option<Instant>,
    /// Pixels on their way to the renderer, and textures it can forget.
    uploads: Vec<TextureUpload>,
    dropped: Vec<u32>,
    /// The game's own pictures as the texture pack in use has them, and which pack that is,
    /// for the mods' textures that name one (`game:mob/cow.png`).
    game_pictures: Option<(String, std::sync::Arc<GamePictures>)>,
    /// Those textures given the pictures of the pack now in use.
    game_filled: std::collections::HashSet<u32>,
    map_requests: Vec<MapRequest>,
    /// The mods' clock when the entities need no longer be filled in.
    /// For each of `ENTITY_KINDS`.
    entities_until: [f64; ENTITY_KINDS.len()],
    /// What the HUD layers' drawing depends on besides the time, when they last ran.
    hud_look: Option<HudLook>,
    /// Goes up when any mod's HUD layers are drawn anew or taken away.
    hud_drawn: u64,
    /// Frames went by that the mods had nothing to do in: `view` is not of the last one.
    view_old: bool,
    heads_until: f64,
    /// And when the blocks near the player need not be.
    world_until: f64,
    /// The mods' atlas tiles or block models changed since the game last took them.
    tiles_dirty: bool,
    item_tiles_dirty: bool,
    content_dirty: bool,
    models_dirty: bool,
    lights_dirty: bool,
    weather_dirty: bool,
    sky_dirty: bool,
    loop_commands: Vec<LoopCommand>,
    /// The mods' looping sounds that are rain.
    rain_loops: std::collections::BTreeSet<u32>,
    particles: Vec<ModParticle>,
    sounds: Vec<SoundRequest>,
    /// Creative flight a mod started or ended, for the game to see to.
    flight: Option<bool>,
    world_orders: Vec<crate::content::WorldOrder>,
    /// What the singleplayer world told since the last turn, for the turn to tell the mods
    /// after it has told them of a join.
    world_told: Vec<Event>,
    emotes: Vec<EmoteRequest>,
    clips: Vec<ClipRequest>,
    pictures: Vec<crate::ambient_particles::PictureParticle>,
    looks_dirty: bool,
    /// The running mods, as each reaches the others.
    peers: Peers,
    /// What happened and the mods have not all been told of yet, oldest first.
    events: VecDeque<Event>,
    seen: Seen,
}

/// The game as the mods were last told of it: what is different now is an event.
#[derive(Default)]
struct Seen {
    dimension: i8,
    alive: bool,
    gui: (f32, f32),
    emote: Option<String>,
    /// Held only while a mod listens for what is told from them.
    world: Option<std::sync::Arc<WorldView>>,
    entities: Option<std::collections::BTreeSet<i32>>,
}

/// The blocks that are not what they were, in a chunk that was written to.
fn changed_blocks(
    (cx, cz): (i32, i32),
    before: &crate::chunk::Chunk,
    now: &crate::chunk::Chunk,
) -> Vec<Event> {
    use crate::chunk::CHUNK_HEIGHT;
    let mut changes = Vec::new();
    if before.block == now.block && before.metadata.inner == now.metadata.inner {
        return changes;
    }
    for column in 0..256 {
        let ids = column * CHUNK_HEIGHT..(column + 1) * CHUNK_HEIGHT;
        let kinds = ids.start / 2..ids.end / 2;
        if before.block[ids.clone()] == now.block[ids.clone()]
            && before.metadata.inner[kinds.clone()] == now.metadata.inner[kinds]
        {
            continue;
        }
        for at in ids {
            let was = (before.block[at], before.metadata.get(at));
            let is = (now.block[at], now.metadata.get(at));
            if was != is {
                changes.push(Event::BlockChanged {
                    at: [
                        cx * 16 + (column / 16) as i32,
                        (at % CHUNK_HEIGHT) as i32,
                        cz * 16 + (column % 16) as i32,
                    ],
                    now: is,
                    before: was,
                });
            }
        }
    }
    changes
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

impl ModHost {
    /// A host with no mods, for runs that have none: the benchmark and the previews.
    pub fn inactive() -> Self {
        Self {
            root: PathBuf::new(),
            session: None,
            frozen: None,
            active: false,
            slots: Vec::new(),
            view: Rc::default(),
            console: Console::default(),
            choices: Choices::default(),
            clock: 0.,
            last_update: None,
            since_turn: 0.,
            in_world: false,
            tick_debt: 0.,
            last_scan: Instant::now(),
            dev_print: 0,
            last_flush: 0.,
            rotation: 0,
            taken: Vec::new(),
            chat: VecDeque::new(),
            sends: Vec::new(),
            screen: None,
            last_escape: None,
            uploads: Vec::new(),
            dropped: Vec::new(),
            game_pictures: None,
            game_filled: Default::default(),
            map_requests: Vec::new(),
            heads_until: 0.,
            entities_until: [0.; ENTITY_KINDS.len()],
            hud_look: None,
            hud_drawn: 0,
            view_old: false,
            world_until: 0.,
            tiles_dirty: false,
            item_tiles_dirty: false,
            content_dirty: false,
            models_dirty: false,
            lights_dirty: false,
            weather_dirty: false,
            sky_dirty: false,
            loop_commands: Vec::new(),
            rain_loops: Default::default(),
            particles: Vec::new(),
            sounds: Vec::new(),
            flight: None,
            world_orders: Vec::new(),
            world_told: Vec::new(),
            emotes: Vec::new(),
            clips: Vec::new(),
            pictures: Vec::new(),
            looks_dirty: false,
            peers: Peers::default(),
            events: VecDeque::new(),
            seen: Seen::default(),
        }
    }

    /// Finds the mods under `root` and the one being developed, and starts them. `taken`
    /// are the keys the game's controls already have.
    pub fn new(root: PathBuf, dev: Option<PathBuf>, taken: Vec<KeyCode>) -> Self {
        let mut host = Self::inactive();
        host.choices = Choices::load(root.join("state.json"));
        host.root = root;
        host.active = true;
        host.taken = taken;
        host.guard((), |host| {
            let mut paths = Vec::new();
            if let Some(dev) = dev {
                host.dev_print = mod_pack::fingerprint(&dev);
                paths.push((dev, Source::Dev));
            }
            paths.extend(
                host.local_packs()
                    .into_iter()
                    .map(|path| (path, Source::Local)),
            );
            host.slots = paths
                .into_iter()
                .map(|(path, source)| Self::open(&path, source))
                .collect();
            host.arrange();
            for index in 0..host.slots.len() {
                host.start(index);
            }
        });
        host
    }

    /// The folder players put their mods in.
    pub fn folder(&self) -> PathBuf {
        self.root.join("local")
    }

    /// Whether this run has mods at all; the benchmark, the previews and `--no-mods` do not.
    pub fn active(&self) -> bool {
        self.active
    }

    /// The packs in the mods folder: each folder with a `mod.json`, and each `.oxmod` file.
    fn local_packs(&self) -> Vec<PathBuf> {
        let Ok(listing) = std::fs::read_dir(self.folder()) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = listing
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_dir() && path.join("mod.json").is_file()
                    || path.extension().is_some_and(|e| e == "oxmod")
            })
            .collect();
        found.sort();
        found
    }

    /// Looks at the mods folder again. Packs added since are loaded, packs taken away are
    /// stopped and forgotten, and a pack that could not be read is read again; the mods
    /// already running are left as they are. True if the list changed.
    pub fn rescan(&mut self) -> bool {
        if self.fixed().is_some() {
            return false;
        }
        self.guard(false, |host| {
            let found = host.local_packs();
            let gone: Vec<usize> = (0..host.slots.len())
                .filter(|&index| {
                    let slot = &host.slots[index];
                    slot.source == Source::Local && !found.contains(&slot.path)
                })
                .collect();
            let added: Vec<PathBuf> = found
                .into_iter()
                .filter(|path| !host.slots.iter().any(|slot| slot.path == *path))
                .collect();
            let mut changed = !gone.is_empty() || !added.is_empty();
            for index in gone.into_iter().rev() {
                let status = host.slots[index].status.clone();
                host.stop(index, Some("disable"), status);
                host.slots.remove(index);
            }
            for slot in &mut host.slots {
                if slot.pack.is_none() && slot.source == Source::Local {
                    let again = Self::open(&slot.path, Source::Local);
                    if again.pack.is_some() || again.status != slot.status {
                        *slot = again;
                        changed = true;
                    }
                }
            }
            if !changed {
                return false;
            }
            host.slots
                .extend(added.iter().map(|path| Self::open(path, Source::Local)));
            // A pack turned away for the company it kept is looked at again.
            for slot in &mut host.slots {
                if slot.pack.is_some()
                    && slot.vm.is_none()
                    && matches!(slot.status, Status::Rejected(_))
                {
                    slot.status = Status::Enabled;
                }
            }
            host.arrange();
            for index in 0..host.slots.len() {
                let running = host.slots[index].vm.is_some();
                match &host.slots[index].status {
                    Status::Rejected(_) if running => {
                        let status = host.slots[index].status.clone();
                        host.stop(index, Some("disable"), status);
                    }
                    Status::Enabled if !running => host.start(index),
                    _ => {}
                }
            }
            true
        })
    }

    /// Whether there is nothing for the game to do for mods: none are installed, or this run
    /// has none.
    pub fn idle(&self) -> bool {
        !self.active || self.slots.is_empty()
    }

    /// Runs `run`, switching every mod off if the host itself panics in it.
    fn guard<R>(&mut self, fallback: R, run: impl FnOnce(&mut Self) -> R) -> R {
        if !self.active {
            return fallback;
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(self))) {
            Ok(value) => value,
            Err(_) => {
                eprintln!("The mod host failed; mods are off until the client restarts.");
                self.active = false;
                // The game takes back the atlas tiles and the block models.
                self.tiles_dirty = true;
                self.item_tiles_dirty = true;
                self.content_dirty = true;
                self.models_dirty = true;
                self.lights_dirty = true;
                self.looks_dirty = true;
                self.weather_dirty = true;
                self.sky_dirty = true;
                // What the VMs hold may be half changed: they are left as they are, not
                // dropped.
                std::mem::forget(std::mem::take(&mut self.slots));
                self.say("§cMods were switched off after an internal error.");
                fallback
            }
        }
    }

    fn say(&mut self, line: &str) {
        self.chat.push_back(format!("{NOTICE}{line}"));
        while self.chat.len() > CHAT_LINES {
            self.chat.pop_front();
        }
    }

    fn open(path: &Path, source: Source) -> Slot {
        Self::slot(path, source, Pack::open(path))
    }

    fn slot(path: &Path, source: Source, pack: anyhow::Result<Pack>) -> Slot {
        let fallback = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (pack, status) = match pack {
            Ok(pack) => (Some(pack), Status::Enabled),
            Err(error) => (None, Status::Rejected(format!("{error:#}"))),
        };
        let manifest = pack.as_ref().map(|pack| &pack.manifest);
        Slot {
            id: manifest.map_or_else(|| fallback.clone(), |m| m.id.clone()),
            name: manifest.map_or(fallback, |m| m.name.clone()),
            version: manifest.map_or_else(String::new, |m| m.version.to_string()),
            source,
            path: path.to_owned(),
            reach: pack.as_ref().map(session::Reach::of).unwrap_or_default(),
            pack,
            status,
            state: Rc::default(),
            vm: None,
            strikes: VecDeque::new(),
            told: false,
            warned_draw: false,
        }
    }

    /// Settles which packs can run together and in what order: one mod per id, every
    /// dependency present in a version asked for and started first, no declared conflict.
    fn arrange(&mut self) {
        let usable =
            |slot: &Slot| slot.pack.is_some() && !matches!(slot.status, Status::Rejected(_));
        for index in 0..self.slots.len() {
            if usable(&self.slots[index])
                && self.slots[..index]
                    .iter()
                    .any(|other| usable(other) && other.id == self.slots[index].id)
            {
                self.slots[index].status =
                    Status::Rejected("another mod with this id is already loaded".into());
            }
        }
        // A rejected mod may be another's dependency, so this goes round until it settles.
        loop {
            let mut rejected = None;
            'slots: for (index, slot) in self.slots.iter().enumerate() {
                let Some(pack) = slot.pack.as_ref().filter(|_| usable(slot)) else {
                    continue;
                };
                for (other, range) in &pack.manifest.depends {
                    let found = self
                        .slots
                        .iter()
                        .find(|slot| usable(slot) && slot.id == *other)
                        .and_then(|slot| slot.pack.as_ref());
                    let problem = match found {
                        None => format!("it needs the mod {other}, which is not here"),
                        Some(found) if !range.contains(found.manifest.version) => format!(
                            "it needs another version of {other} than {}",
                            found.manifest.version
                        ),
                        Some(_) => continue,
                    };
                    rejected = Some((index, problem));
                    break 'slots;
                }
                if let Some(other) = pack.manifest.conflicts.iter().find(|other| {
                    self.slots
                        .iter()
                        .any(|slot| usable(slot) && slot.id == **other)
                }) {
                    rejected = Some((index, format!("it cannot run beside {other}")));
                    break;
                }
            }
            match rejected {
                Some((index, problem)) => self.slots[index].status = Status::Rejected(problem),
                None => break,
            }
        }
        let mut waiting: Vec<Slot> = std::mem::take(&mut self.slots);
        waiting.sort_by(|a, b| a.id.cmp(&b.id));
        let (mut ready, rejected): (Vec<Slot>, Vec<Slot>) =
            waiting.into_iter().partition(|slot| usable(slot));
        while !ready.is_empty() {
            let next = ready.iter().position(|slot| {
                slot.pack.as_ref().is_some_and(|pack| {
                    pack.manifest
                        .depends
                        .iter()
                        .all(|(other, _)| self.slots.iter().any(|placed| placed.id == *other))
                })
            });
            match next {
                Some(next) => self.slots.push(ready.remove(next)),
                None => {
                    // What is left depends on itself, round a ring.
                    for mut slot in ready.drain(..) {
                        slot.status =
                            Status::Rejected("its dependencies depend on each other".into());
                        self.slots.push(slot);
                    }
                }
            }
        }
        self.slots.extend(rejected);
    }

    /// A mod another player sent keeps what it stores apart: it neither reads nor writes over
    /// what the player's own mod of that id has.
    fn storage_path(&self, id: &str, source: Source) -> PathBuf {
        let scope = match (&self.session, source) {
            (Some(visit), Source::Session) => visit.scope(),
            _ => "local",
        };
        self.root
            .join("data")
            .join(scope)
            .join(id)
            .join("storage.json")
    }

    /// Loads the mod's VM and runs its `init`, unless the player has it switched off.
    fn start(&mut self, index: usize) {
        let Some(pack) = self.slots[index].pack.clone() else {
            let slot = &self.slots[index];
            if let Status::Rejected(reason) = &slot.status {
                let line = format!("{} was not loaded: {reason}", slot.path.display());
                self.console.push(Level::Error, &slot.id.clone(), &line);
            }
            return;
        };
        if let Status::Rejected(reason) = &self.slots[index].status {
            let line = format!("not loaded: {reason}");
            self.console.push(Level::Error, &pack.manifest.id, &line);
            return;
        }
        let source = self.slots[index].source;
        if source != Source::Session && self.choices.disabled(&pack.manifest.id) {
            self.slots[index].status = Status::Disabled;
            return;
        }
        let state = Rc::new(RefCell::new(ModState {
            id: pack.manifest.id.clone(),
            name: pack.manifest.name.clone(),
            version: pack.manifest.version.to_string(),
            storage: Storage::open(self.storage_path(&pack.manifest.id, source)),
            peers: self.peers.clone(),
            ..ModState::default()
        }));
        let slot = &mut self.slots[index];
        slot.state = state.clone();
        slot.strikes.clear();
        slot.told = false;
        slot.warned_draw = false;
        slot.status = Status::Enabled;
        match Vm::load(&pack, state, self.view.clone(), LOAD_LIMIT) {
            Ok(vm) => {
                let mut errors = Vec::new();
                vm.init(&mut Budget::single(LOAD_LIMIT), &mut errors);
                self.slots[index].vm = Some(vm);
                if let Some(error) = errors.into_iter().next() {
                    self.settle(index, Vec::new());
                    self.fault(index, &error, "its init failed");
                    return;
                }
                // What the script printed as it loaded comes before the line that says it did.
                self.settle(index, Vec::new());
                // A mod that starts in an open world hears of its tiles there.
                if self.in_world {
                    let owner = pack.manifest.id.clone();
                    self.world_orders
                        .push(crate::content::WorldOrder::ReplayTiles { owner });
                }
                let line = format!("loaded {} {}", pack.manifest.name, pack.manifest.version);
                self.console.push(Level::Info, &pack.manifest.id, &line);
            }
            Err(error) => {
                self.settle(index, Vec::new());
                self.fault(index, &error, "it failed to load");
            }
        }
    }

    /// Stops the mod: its `shutdown` if it is to have one, its storage written, and its VM
    /// dropped with everything it registered.
    fn stop(&mut self, index: usize, reason: Option<&str>, status: Status) {
        let slot = &mut self.slots[index];
        if let (Some(vm), Some(reason)) = (&slot.vm, reason) {
            let mut errors = Vec::new();
            vm.shutdown(reason, &mut Budget::single(SHUTDOWN_LIMIT), &mut errors);
            for error in errors {
                let id = slot.id.clone();
                self.console.push(
                    Level::Error,
                    &id,
                    &format!("in shutdown: {}", error.message),
                );
            }
        }
        self.hud_drawn += 1;
        let slot = &mut self.slots[index];
        slot.vm = None;
        let state = std::mem::take(&mut slot.state);
        slot.status = status;
        let id = slot.id.clone();
        if self.screen.as_deref() == Some(id.as_str()) {
            self.screen = None;
        }
        let mut state = state.borrow_mut();
        // Its atlas tiles and its block models go with it.
        self.tiles_dirty |= !state.tiles.is_empty();
        self.item_tiles_dirty |= !state.item_tiles.is_empty();
        self.content_dirty |= !state.content.is_empty();
        self.models_dirty |= !state.models.is_empty();
        self.lights_dirty |= !state.light_colors.is_empty();
        self.looks_dirty |= !state.shapes.is_empty() || !state.glows.is_empty();
        self.weather_dirty |= state.weather.is_some();
        self.sky_dirty |= state.sky.is_some();
        // Its looping sounds end with it; what it had still to ask of them is not needed.
        self.loop_commands.retain(|command| {
            let (LoopCommand::Start { id, .. }
            | LoopCommand::Set { id, .. }
            | LoopCommand::Stop { id }) = command;
            !state.loops.contains(id)
        });
        self.loop_commands
            .extend(state.loops.iter().map(|id| LoopCommand::Stop { id: *id }));
        // Its textures go with it; pixels it had still to hand over are not needed.
        self.dropped
            .extend(state.textures.iter().map(|texture| texture.id));
        let gone: Vec<u32> = state.textures.iter().map(|texture| texture.id).collect();
        self.uploads.retain(|upload| !gone.contains(&upload.id));
        self.map_requests
            .retain(|request| !gone.contains(&request.texture));
        for (level, line) in state.log.drain(..) {
            self.console.push(level, &id, &line);
        }
        if let Err(error) = state.storage.flush() {
            self.console
                .push(Level::Error, &id, &format!("saving its storage: {error:#}"));
        }
    }

    fn fault(&mut self, index: usize, error: &CallError, what: &str) {
        let (id, name) = (self.slots[index].id.clone(), self.slots[index].name.clone());
        self.console.push(Level::Error, &id, &error.message);
        let reason = match error.failure {
            Failure::Time => format!("{what}: it ran past its time limit"),
            Failure::Memory => format!("{what}: it ran out of memory"),
            Failure::Script => format!("{what}: {}", first_line(&error.message)),
        };
        self.say(&format!("§c{name} was stopped§f ({what}). /mods log {id}"));
        self.stop(index, None, Status::Faulted(reason));
    }

    /// After a batch of the mod's callbacks: its log lines, what it asked for, its new
    /// bindings, and its errors, which may stop it.
    fn settle(&mut self, index: usize, errors: Vec<CallError>) {
        self.stop_stuck();
        let state = self.slots[index].state.clone();
        let (log, commands, overflowed, rebinds) = {
            let mut state = state.borrow_mut();
            self.uploads.append(&mut state.uploads);
            let read = std::mem::take(&mut state.reads_entities);
            for (kind, until) in self.entities_until.iter_mut().enumerate() {
                if read & 1 << kind != 0 {
                    *until = self.clock + ENTITIES_KEPT;
                }
            }
            if std::mem::take(&mut state.reads_heads) {
                self.heads_until = self.clock + ENTITIES_KEPT;
            }
            if std::mem::take(&mut state.reads_world) {
                self.world_until = self.clock + WORLD_KEPT;
            }
            self.tiles_dirty |= std::mem::take(&mut state.tiles_changed);
            self.item_tiles_dirty |= std::mem::take(&mut state.item_tiles_changed);
            self.content_dirty |= std::mem::take(&mut state.content_changed);
            self.models_dirty |= std::mem::take(&mut state.models_changed);
            self.lights_dirty |= std::mem::take(&mut state.lights_changed);
            self.looks_dirty |= std::mem::take(&mut state.looks_changed);
            let room = PARTICLES_WAITING.saturating_sub(self.pictures.len());
            self.pictures.extend(state.pictures.drain(..).take(room));
            state.pictures.clear();
            self.weather_dirty |= std::mem::take(&mut state.weather_changed);
            self.sky_dirty |= std::mem::take(&mut state.sky_changed);
            self.loop_commands.append(&mut state.loop_commands);
            self.rain_loops.extend(state.rain_loops.drain(..));
            let room = PARTICLES_WAITING.saturating_sub(self.particles.len());
            self.particles.extend(state.particles.drain(..).take(room));
            state.particles.clear();
            let room = SOUNDS_WAITING.saturating_sub(self.sounds.len());
            self.sounds.extend(state.sounds.drain(..).take(room));
            state.sounds.clear();
            let room = SOUNDS_WAITING.saturating_sub(self.clips.len());
            self.clips.extend(state.clips.drain(..).take(room));
            state.clips.clear();
            (
                std::mem::take(&mut state.log),
                std::mem::take(&mut state.commands),
                state.draw.overflowed
                    || state.screen_draw.overflowed
                    || state.world_draw.overflowed,
                std::mem::take(&mut state.rebinds),
            )
        };
        // Nearly every frame ends here, with nothing asked: what follows names the mod.
        if rebinds.is_empty()
            && log.is_empty()
            && commands.is_empty()
            && errors.is_empty()
            && !(overflowed && !self.slots[index].warned_draw)
        {
            self.resolve_bindings(index);
            return;
        }
        let id = self.slots[index].id.clone();
        let name = self.slots[index].name.clone();
        for (binding, key) in rebinds {
            self.choices.set_key(&id, &binding, key);
        }
        for (level, line) in log {
            self.console.push(level, &id, &line);
        }
        for command in commands {
            match command {
                ModCommand::ChatPrint(line) => {
                    self.chat.push_back(line);
                    while self.chat.len() > CHAT_LINES {
                        self.chat.pop_front();
                    }
                }
                ModCommand::ChatSend(line) => {
                    // The player sees what was said in their name, and by what.
                    self.say(&format!("§7{name} sent: {line}"));
                    self.sends.push(line);
                }
                ModCommand::OpenScreen => self.open_screen(index),
                ModCommand::CloseScreen => {
                    if self.screen.as_deref() == Some(id.as_str()) {
                        self.screen = None;
                    }
                }
                ModCommand::RenderMap(request) => self.map_requests.push(request),
                ModCommand::Fly(flying) => self.flight = Some(flying),
                ModCommand::World(mut order) => {
                    if let Some(owner) = order.owner_mut() {
                        owner.clone_from(&id);
                    }
                    if self.world_orders.len() < WORLD_ORDERS {
                        self.world_orders.push(order);
                    }
                }
                ModCommand::Emote(request) => self.emotes.push(request),
                ModCommand::Emit(name, data) => {
                    let event = Event::Message { name, data };
                    if self.listened(event.name()) {
                        self.tell(event);
                    }
                }
            }
        }
        if overflowed && !self.slots[index].warned_draw {
            self.slots[index].warned_draw = true;
            self.console.push(
                Level::Warn,
                &id,
                "it drew more than a mod may in one frame; the rest was left out",
            );
        }
        self.resolve_bindings(index);
        for error in errors {
            // It held the game for the whole of its limit, and would again at the next call.
            if error.failure == Failure::Time {
                self.fault(index, &error, "it was stuck");
                return;
            }
            self.console.push(Level::Error, &id, &error.message);
            let slot = &mut self.slots[index];
            if !slot.told {
                slot.told = true;
                let line = format!(
                    "§c{name} had an error§f: {}. /mods log {id}",
                    first_line(&error.message)
                );
                self.say(&line);
            }
            let slot = &mut self.slots[index];
            let now = Instant::now();
            slot.strikes.push_back(now);
            while slot
                .strikes
                .front()
                .is_some_and(|first| now.duration_since(*first) > STRIKE_WINDOW)
            {
                slot.strikes.pop_front();
            }
            if slot.strikes.len() >= STRIKES {
                self.fault(index, &error, "too many errors");
                return;
            }
        }
    }

    /// Stops the mods that did not come back from a call another mod made to them.
    fn stop_stuck(&mut self) {
        for id in self.peers.stuck() {
            let running = |slot: &Slot| slot.id == id && slot.vm.is_some();
            if let Some(index) = self.slots.iter().position(running) {
                let error = CallError {
                    failure: Failure::Time,
                    message: "it ran past its time limit in another mod's call".into(),
                };
                self.fault(index, &error, "it was stuck");
            }
        }
    }

    /// The mod at `index` opened a screen: it takes the place of another mod's.
    fn open_screen(&mut self, index: usize) {
        let id = self.slots[index].id.clone();
        if let Some(other) = self.screen.clone().filter(|other| *other != id)
            && let Some(other) = self.slots.iter().position(|slot| slot.id == other)
        {
            self.tell_closed(other, "replaced");
        }
        self.screen = Some(id);
        self.last_escape = None;
    }

    /// Tells the mod at `index` that its screen was closed, and settles what it did about it.
    fn tell_closed(&mut self, index: usize, reason: &str) {
        let mut errors = Vec::new();
        if let Some(vm) = &self.slots[index].vm {
            vm.screen_closed(
                reason,
                &mut Budget::new(CALL_LIMIT, batch_limit()),
                &mut errors,
            );
        }
        self.settle(index, errors);
    }

    /// The slot of the mod whose screen is open, if it is running.
    fn screen_slot(&self) -> Option<usize> {
        let id = self.screen.as_deref()?;
        self.slots
            .iter()
            .position(|slot| slot.id == id && slot.vm.is_some())
    }

    /// Whether a mod has a screen open.
    pub fn screen_open(&self) -> bool {
        self.screen_slot().is_some()
    }

    /// The game closed the mod's screen: `reason` is `escape` or `game`. The mod is told, and
    /// may open another.
    pub fn close_screen(&mut self, reason: &str) {
        self.guard((), |host| {
            let Some(index) = host.screen_slot() else {
                host.screen = None;
                return;
            };
            host.screen = None;
            host.tell_closed(index, reason);
        });
    }

    /// The pointer did something over the open screen, at `at` in GUI units.
    pub fn screen_pointer(&mut self, pointer: Pointer, at: (f32, f32)) {
        self.guard((), |host| {
            let Some(index) = host.screen_slot() else {
                return;
            };
            host.view.borrow_mut().cursor = at;
            let mut errors = Vec::new();
            if let Some(vm) = &host.slots[index].vm {
                vm.screen_pointer(
                    pointer,
                    at,
                    &mut Budget::new(CALL_LIMIT, batch_limit()),
                    &mut errors,
                );
            }
            host.settle(index, errors);
        });
    }

    /// A key went down while a mod's screen was open. The screen hears of it first; Escape
    /// closes the screen unless the screen says it took the key, and always when it is
    /// pressed twice in a row.
    pub fn screen_key(&mut self, key: KeyCode, text: Option<&str>, shift: bool) {
        self.guard((), |host| {
            let Some(index) = host.screen_slot() else {
                return;
            };
            let escape = key == KeyCode::Escape;
            let again = escape
                && host
                    .last_escape
                    .is_some_and(|last| last.elapsed() <= ESCAPE_AGAIN);
            host.last_escape = escape.then(Instant::now);
            if again {
                host.screen = None;
                host.tell_closed(index, "escape");
                return;
            }
            let text: Option<String> = text.map(|text| {
                text.chars()
                    .filter(|letter| !letter.is_control())
                    .take(16)
                    .collect()
            });
            let mut errors = Vec::new();
            let taken = host.slots[index].vm.as_ref().is_some_and(|vm| {
                vm.screen_key(
                    crate::key_names::name(Some(key)),
                    text.as_deref().filter(|text| !text.is_empty()),
                    shift,
                    &mut Budget::new(CALL_LIMIT, batch_limit()),
                    &mut errors,
                )
            });
            let failed = !errors.is_empty();
            host.settle(index, errors);
            // A screen that fails at its keys cannot keep the player in it.
            if escape && (!taken || failed) && host.screen_slot() == Some(index) {
                host.screen = None;
                host.tell_closed(index, "escape");
            }
        });
    }

    /// The keys the game's own controls have now.
    fn game_keys(&self) -> Vec<KeyCode> {
        let mut keys = Vec::new();
        self.game_keys_into(&mut keys);
        keys
    }

    fn game_keys_into(&self, keys: &mut Vec<KeyCode>) {
        keys.clone_from(&self.taken);
    }

    /// The kinds of entity a mod read lately, as a mask: the game's view should hold them.
    pub fn wanted_entities(&self) -> u16 {
        if self.listened("entity_added") || self.listened("entity_removed") {
            return ALL_ENTITIES;
        }
        (self.entities_until.iter().enumerate())
            .filter(|(_, until)| self.clock < **until)
            .fold(0, |kinds, (kind, _)| kinds | 1 << kind)
    }

    /// Whether a mod drew a player's head lately: the game's view should say where the skins
    /// are.
    pub fn wants_heads(&self) -> bool {
        self.clock < self.heads_until
    }

    /// Whether a mod read the blocks or the weather lately: the game's view should hold
    /// them.
    pub fn wants_world(&self) -> bool {
        self.clock < self.world_until
            || ["block_changed", "chunk_loaded", "chunk_unloaded"]
                .iter()
                .any(|event| self.listened(event))
    }

    /// Whether a running mod listens for this event.
    fn listened(&self, event: &str) -> bool {
        self.active
            && self
                .slots
                .iter()
                .any(|slot| slot.vm.as_ref().is_some_and(|vm| vm.listens(event)))
    }

    /// An event for the mods, when there is time for it: in the order they happened.
    fn tell(&mut self, event: Event) {
        // A mod's own data is never left out: it is told once, and only so many are kept.
        if self.events.len() < EVENTS_WAITING || event.owner().is_some() {
            self.events.push_back(event);
        }
    }

    /// Whether a mod hears of the singleplayer world's ticks.
    pub fn wants_world_ticks(&self) -> bool {
        self.listened("world_tick")
    }

    /// Works out from the view what happened since it was last looked at.
    fn notice(&mut self, joined: bool) {
        let _counting = stage(Stage::Notice);
        let view = self.view.clone();
        let view = view.borrow();
        let seen = std::mem::take(&mut self.seen);
        let alive = view.player.health > 0;
        let mut now = Seen {
            dimension: view.player.dimension,
            alive,
            gui: view.gui,
            emote: view.emote.clone(),
            world: None,
            entities: None,
        };
        if view.gui != seen.gui && seen.gui != (0., 0.) {
            self.tell(Event::Resize(view.gui.0, view.gui.1));
        }
        // What was true of one world is not compared with the next.
        let same = view.in_world && !joined;
        let moved = same && view.player.dimension != seen.dimension;
        if moved {
            self.tell(Event::Dimension(view.player.dimension));
        }
        if same && alive && !seen.alive {
            self.tell(Event::Respawn);
        }
        if view.emote != seen.emote {
            if let Some(id) = seen.emote {
                self.tell(Event::EmoteEnded(id));
            }
            if let Some(id) = &view.emote {
                self.tell(Event::EmoteStarted(id.clone()));
            }
        }
        let blocks = self.listened("block_changed");
        let chunks = self.listened("chunk_loaded") || self.listened("chunk_unloaded");
        if view.in_world && (blocks || chunks) {
            let before = seen.world.filter(|_| same);
            match &view.blocks {
                // Not filled in yet, or not just now: what was seen still stands.
                None => now.world = before,
                Some(world) => {
                    if !before
                        .as_ref()
                        .is_some_and(|before| std::sync::Arc::ptr_eq(before, world))
                    {
                        self.compare(before.as_deref(), world, moved, blocks);
                    }
                    now.world = Some(world.clone());
                }
            }
        }
        if view.in_world && (self.listened("entity_added") || self.listened("entity_removed")) {
            let before = seen.entities.filter(|_| same && !moved).unwrap_or_default();
            if view.entities_known {
                let ids: std::collections::BTreeSet<i32> =
                    view.entities.iter().map(|entity| entity.id).collect();
                for gone in before.difference(&ids) {
                    self.tell(Event::EntityRemoved(*gone));
                }
                for entity in view.entities.iter() {
                    if !before.contains(&entity.id) {
                        self.tell(Event::EntityAdded(entity.clone()));
                    }
                }
                now.entities = Some(ids);
            } else {
                now.entities = Some(before);
            }
        }
        self.seen = now;
    }

    /// Tells of the chunks that came and went between two looks at the world, and of the
    /// blocks that changed in those that stayed. `other` is set where the world is another
    /// dimension: its chunks are all new, whatever was at their places.
    fn compare(&mut self, before: Option<&WorldView>, now: &WorldView, other: bool, blocks: bool) {
        if let Some(before) = before {
            for (x, z) in before.chunks.keys() {
                if other || !now.chunks.contains_key(&(*x, *z)) {
                    self.tell(Event::ChunkUnloaded(*x, *z));
                }
            }
        }
        for (at, chunk) in &now.chunks {
            let was = before
                .filter(|_| !other)
                .and_then(|before| before.chunks.get(at));
            match was {
                None => self.tell(Event::ChunkLoaded(at.0, at.1)),
                Some(was) if blocks && !std::sync::Arc::ptr_eq(was, chunk) => {
                    let changes = changed_blocks(*at, was, chunk);
                    if changes.len() > CHUNK_CHANGES {
                        self.tell(Event::ChunkUnloaded(at.0, at.1));
                        self.tell(Event::ChunkLoaded(at.0, at.1));
                    } else {
                        for change in changes {
                            self.tell(change);
                        }
                    }
                }
                Some(_) => {}
            }
        }
    }

    /// Every atlas tile the running mods have filled, if they changed since this was last
    /// asked: the game paints the atlas again from them.
    pub fn take_tiles(&mut self) -> Option<Vec<TileSlot>> {
        std::mem::take(&mut self.tiles_dirty).then(|| {
            self.slots
                .iter()
                .filter(|slot| slot.vm.is_some())
                .flat_map(|slot| slot.state.borrow().tiles.clone())
                .collect()
        })
    }

    /// The tiles of the sheet of items the running mods have filled, if they changed.
    pub fn take_item_tiles(&mut self) -> Option<Vec<TileSlot>> {
        std::mem::take(&mut self.item_tiles_dirty).then(|| {
            self.slots
                .iter()
                .filter(|slot| slot.vm.is_some())
                .flat_map(|slot| slot.state.borrow().item_tiles.clone())
                .collect()
        })
    }

    /// The blocks, items, recipes and dimensions the running mods add, if they changed
    /// since this was last asked. Where two mods add a thing by one number, the one loaded
    /// later wins.
    pub fn take_content(&mut self) -> Option<crate::content::Content> {
        std::mem::take(&mut self.content_dirty).then(|| {
            let mut all = crate::content::Content::default();
            for state in self.running() {
                let own = &state.content;
                all.claims.extend(own.claims.iter().copied());
                all.blocks.extend(own.blocks.clone());
                all.items.extend(own.items.clone());
                all.recipes.extend(own.recipes.iter().cloned());
                all.smelting.extend(own.smelting.clone());
                all.dimensions.extend(own.dimensions.clone());
                all.liquids.extend(own.liquids.clone());
                all.mobs.extend(own.mobs.clone());
                let ids =
                    (own.blocks.keys().map(|&id| u16::from(id))).chain(own.items.keys().copied());
                all.owners.extend(ids.map(|id| (id, state.id.clone())));
            }
            all
        })
    }

    /// The blocks the running mods draw their own way, if they changed since this was last
    /// asked. Where two mods give a block a model, the one loaded later wins.
    pub fn take_models(&mut self) -> Option<BTreeMap<u8, BlockModel>> {
        std::mem::take(&mut self.models_dirty).then(|| {
            self.slots
                .iter()
                .filter(|slot| slot.vm.is_some())
                .flat_map(|slot| slot.state.borrow().models.clone())
                .collect()
        })
    }

    /// The colours the running mods give the light of blocks, as `0xRRGGBB`, if they
    /// changed since this was last asked. Where two mods colour a light, the one loaded
    /// later wins.
    pub fn take_light_colors(&mut self) -> Option<BTreeMap<(u8, Option<u8>), u32>> {
        std::mem::take(&mut self.lights_dirty).then(|| {
            self.slots
                .iter()
                .filter(|slot| slot.vm.is_some())
                .flat_map(|slot| slot.state.borrow().light_colors.clone())
                .collect()
        })
    }

    /// The shapes the running mods give blocks and the colours they have light spread, if
    /// they changed since this was last asked.
    /// Where two mods speak of one block, the one loaded later wins.
    pub fn take_looks(&mut self) -> Option<Looked> {
        std::mem::take(&mut self.looks_dirty).then(|| {
            let (mut shapes, mut glows) = (BTreeMap::new(), BTreeMap::new());
            for state in self.running() {
                shapes.extend(state.shapes.clone());
                glows.extend(state.glows.clone());
            }
            let glows: Vec<_> = glows
                .into_iter()
                .map(|(block, color)| (block, crate::biome::rgb(color)))
                .collect();
            Looked {
                looks: crate::mesh::Looks::new(shapes, glows.iter().copied()),
                glows,
            }
        })
    }

    /// How the mods have the faces of blocks shaded: as the one that spoke last says.
    pub fn shading(&self) -> Option<crate::lighting::Shading> {
        self.running()
            .filter_map(|state| state.shading)
            .max_by_key(|(sequence, _)| *sequence)
            .map(|(_, shading)| shading)
    }

    /// The halo about what glows: as the one that spoke last says.
    pub fn halo(&self) -> Option<crate::glow::Halo> {
        self.running()
            .filter_map(|state| state.halo)
            .max_by_key(|(sequence, _)| *sequence)
            .map(|(_, halo)| halo)
    }

    /// The particles with pictures of their own the mods asked for.
    pub fn take_pictures(&mut self) -> Vec<crate::ambient_particles::PictureParticle> {
        std::mem::take(&mut self.pictures)
    }

    /// The weather a running mod puts in the game's place, if that changed since this was
    /// last asked: `Some(None)` when none does any more. Where two mods set one, the one
    /// loaded later wins.
    pub fn take_weather(
        &mut self,
    ) -> Option<Option<std::sync::Arc<super::mod_weather::WeatherSpec>>> {
        std::mem::take(&mut self.weather_dirty).then(|| {
            self.slots
                .iter()
                .filter(|slot| slot.vm.is_some())
                .filter_map(|slot| slot.state.borrow().weather.clone())
                .last()
        })
    }

    /// The stars and lines a running mod fixes in the sky, if that changed since this was
    /// last asked: `Some(None)` when none does any more. The mod loaded last wins.
    pub fn take_sky(&mut self) -> Option<Option<std::sync::Arc<super::mod_sky::SkySpec>>> {
        std::mem::take(&mut self.sky_dirty).then(|| {
            self.slots
                .iter()
                .filter(|slot| slot.vm.is_some())
                .filter_map(|slot| slot.state.borrow().sky.clone())
                .last()
        })
    }

    /// What a running mod draws in the sky for the time being: the last loaded that does.
    pub fn sky_frame(&self) -> Option<std::sync::Arc<super::mod_sky::SkyFrame>> {
        if !self.active {
            return None;
        }
        self.slots
            .iter()
            .filter(|slot| slot.vm.is_some())
            .filter_map(|slot| slot.state.borrow().sky_frame.clone())
            .last()
    }

    /// Where a running mod has the fog over the land begin and be whole, as shares of the
    /// render distance: the last loaded that says.
    pub fn fog(&self) -> Option<(f32, f32)> {
        if !self.active {
            return None;
        }
        self.slots
            .iter()
            .filter(|slot| slot.vm.is_some())
            .filter_map(|slot| slot.state.borrow().fog)
            .last()
    }

    /// What the mods asked of their looping sounds, in the order they asked.
    pub fn take_loop_commands(&mut self) -> Vec<LoopCommand> {
        std::mem::take(&mut self.loop_commands)
    }

    /// Whether a looping sound is rain: its file's name begins with that.
    pub fn loop_is_rain(&self, id: u32) -> bool {
        self.rain_loops.contains(&id)
    }

    /// The particles and the sounds the mods asked for.
    pub fn take_particles(&mut self) -> Vec<ModParticle> {
        std::mem::take(&mut self.particles)
    }

    pub fn take_sounds(&mut self) -> Vec<SoundRequest> {
        std::mem::take(&mut self.sounds)
    }

    /// The blocks whose display ticks a running mod listens for, by id; `None` if none does.
    pub fn watched_blocks(&self) -> Option<Box<[bool; 256]>> {
        let mut watched = Box::new([false; 256]);
        let mut any = false;
        for slot in self.slots.iter().filter(|slot| slot.vm.is_some()) {
            for id in &slot.state.borrow().display_blocks {
                watched[usize::from(*id)] = true;
                any = true;
            }
        }
        any.then_some(watched)
    }

    /// Beta's display ticks came to these watched blocks: the mods listening are told.
    pub fn display_ticks(&mut self, hits: &[(glam::IVec3, u8, u8)]) {
        if hits.is_empty() {
            return;
        }
        self.guard((), |host| {
            let hits = &hits[..hits.len().min(MAX_DISPLAY_TICKS)];
            let mut budget = Budget::new(CALL_LIMIT, batch_limit());
            host.each(&mut budget, |vm, budget, errors| {
                vm.display_ticks(hits, budget, errors);
            });
        });
    }

    /// The game's own pictures as the texture pack `pack` has them, by their paths among
    /// `assets::SKIN_FILES`. The mods' textures that name one are filled again from them.
    pub fn set_game_pictures(&mut self, pack: &str, pictures: std::sync::Arc<GamePictures>) {
        self.game_pictures = Some((pack.to_owned(), pictures));
        self.game_filled.clear();
    }

    /// The texture pack the game's pictures were last given for.
    pub fn game_pictures_pack(&self) -> Option<&str> {
        self.game_pictures.as_ref().map(|(pack, _)| pack.as_str())
    }

    /// Each running mod's texture that is one of the game's pictures and has not been
    /// given that picture from the pack in use: its pixels, fitted to the size models have.
    fn fill_game_textures(&mut self) {
        let Some((_, pictures)) = &self.game_pictures else {
            return;
        };
        for slot in &self.slots {
            if slot.vm.is_none() {
                continue;
            }
            let state = slot.state.borrow();
            for (id, path, shape) in &state.game_textures {
                let held = state.textures.iter().any(|texture| texture.id == *id);
                if !held || self.game_filled.contains(id) {
                    continue;
                }
                let Some(picture) = pictures.get(path) else {
                    continue;
                };
                // The game keeps each picture square, a 64 by 32 one in the top half of
                // it: the part the model was made for is cut out before it is fitted.
                let side = crate::emote::model::TEXTURE_SIDE;
                let width = picture.width();
                let height = ((width as f32 * shape).round() as u32).clamp(1, picture.height());
                let part = image::imageops::crop_imm(picture, 0, 0, width, height).to_image();
                let fitted = image::imageops::resize(
                    &part,
                    side,
                    side,
                    image::imageops::FilterType::Nearest,
                );
                self.uploads.retain(|upload| upload.id != *id);
                self.uploads.push(TextureUpload {
                    id: *id,
                    width: side,
                    height: side,
                    rgba: fitted.into_raw(),
                });
                self.game_filled.insert(*id);
            }
        }
    }

    /// The pixels the renderer has still to be given, and the textures it can forget.
    pub fn take_textures(&mut self) -> (Vec<TextureUpload>, Vec<u32>) {
        self.fill_game_textures();
        (
            std::mem::take(&mut self.uploads),
            std::mem::take(&mut self.dropped),
        )
    }

    /// The maps the mods asked to have drawn.
    pub fn take_map_requests(&mut self) -> Vec<MapRequest> {
        std::mem::take(&mut self.map_requests)
    }

    /// A map was drawn into `texture`, its centre at `center`; or, with `None`, it could not
    /// be. Either way the mod may ask again.
    /// False if no running mod holds the texture any more.
    pub fn map_drawn(&mut self, texture: u32, center: Option<[i32; 2]>) -> bool {
        for slot in &self.slots {
            let mut state = slot.state.borrow_mut();
            let state = &mut *state;
            if let Some(map) = state.maps.iter_mut().find(|map| map.texture == texture) {
                map.busy = false;
                // Its HUD is of the picture before.
                state.hud_at = None;
                if let Some(center) = center {
                    let count = map.drawn.map_or(0, |(_, count)| count);
                    map.drawn = Some((center, count.wrapping_add(1)));
                } else {
                    map.stale = true;
                }
                return true;
            }
        }
        false
    }

    /// Chunks the maps may have been drawn from have changed: a map that shows one is stale.
    pub fn chunks_changed<'a>(&self, chunks: impl Iterator<Item = &'a (i32, i32)> + Clone) {
        let _counting = stage(Stage::Maps);
        for slot in &self.slots {
            for map in &mut slot.state.borrow_mut().maps {
                if !map.stale
                    && let Some(area) = map.asked
                {
                    map.stale = chunks.clone().any(|&chunk| area.holds(chunk));
                }
            }
        }
    }

    /// Every map is drawn in colours the game no longer has.
    pub fn colours_changed(&self) {
        for slot in &self.slots {
            for map in &mut slot.state.borrow_mut().maps {
                map.stale = true;
            }
        }
    }

    /// Gives each binding the mod just made its key: the player's choice if they made one,
    /// else its default, unless the game or another mod already has that key.
    fn resolve_bindings(&mut self, index: usize) {
        let state = self.slots[index].state.clone();
        if !state
            .borrow()
            .bindings
            .iter()
            .any(|binding| binding.pending)
        {
            return;
        }
        let id = self.slots[index].id.clone();
        let mut used: Vec<KeyCode> = self.game_keys();
        for (other, slot) in self.slots.iter().enumerate() {
            if other != index {
                used.extend(slot.state.borrow().bindings.iter().filter_map(|b| b.key));
            }
        }
        let mut notices = Vec::new();
        {
            let mut state = state.borrow_mut();
            for at in 0..state.bindings.len() {
                if !state.bindings[at].pending {
                    continue;
                }
                let mine: Vec<KeyCode> = state
                    .bindings
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != at)
                    .filter_map(|(_, binding)| binding.key)
                    .collect();
                let binding = &mut state.bindings[at];
                binding.pending = false;
                binding.key = match self.choices.key(&id, &binding.id) {
                    Some(chosen) => chosen,
                    None => match binding.default {
                        Some(key) if used.contains(&key) || mine.contains(&key) => {
                            notices.push(format!(
                                "\"{}\" has no key: {} is in use. Set one with /mods bind {id} {} <key>",
                                binding.name,
                                crate::key_names::name(Some(key)),
                                binding.id
                            ));
                            None
                        }
                        other => other,
                    },
                };
            }
        }
        for notice in notices {
            self.console.push(Level::Warn, &id, &notice);
            self.say(&notice);
        }
    }

    /// Calls `run` for every running mod, starting a different one first each time so that
    /// none is always last when the time runs out, and settles each afterwards.
    fn each(
        &mut self,
        budget: &mut Budget,
        mut run: impl FnMut(&Vm, &mut Budget, &mut Vec<CallError>),
    ) {
        let count = self.slots.len();
        for offset in 0..count {
            let index = (self.rotation + offset) % count;
            let mut errors = Vec::new();
            match &self.slots[index].vm {
                Some(vm) => run(vm, budget, &mut errors),
                None => continue,
            }
            self.settle(index, errors);
        }
    }

    /// Lets the time since the last call pass, and says whether the mods have to be given a
    /// turn (`update`): a tick, a timer or something to be told of is due. A turn finishes the
    /// singleplayer world's tick and costs time whether or not a script runs in it, and at a
    /// thousand frames a second hardly any has one to run.
    pub fn due(&mut self, in_world: bool, paused: bool, chat: bool) -> bool {
        let now = Instant::now();
        let seconds = self
            .last_update
            .map_or(TICK, |last| now.duration_since(last).as_secs_f64());
        self.last_update = Some(now);
        self.pass(in_world, paused, chat, seconds)
    }

    fn pass(&mut self, in_world: bool, paused: bool, chat: bool, seconds: f64) -> bool {
        self.clock += seconds.clamp(0., 1.);
        self.since_turn += seconds;
        if in_world && !paused {
            self.tick_debt = (self.tick_debt + seconds).min(TICK * 5.);
        }
        // What the mods may ask of the world between two turns starts anew all the same.
        for slot in &self.slots {
            slot.state.borrow_mut().world_asked = 0;
        }
        chat || in_world != self.in_world
            || self.tick_debt >= TICK
            || self.since_turn >= TICK
            || !self.events.is_empty()
            || !self.world_told.is_empty()
            || (self.slots.iter())
                .filter_map(|slot| slot.vm.as_ref())
                .any(|vm| vm.timer_due(self.clock))
    }

    /// The game's turn, when it is `due`: `view` is the game now, `chat` the lines that
    /// arrived, `taken` the keys its own controls have. Runs timers, the session's events and
    /// the ticks owed.
    pub fn update(&mut self, view: HostView, paused: bool, chat: Vec<String>, taken: &[KeyCode]) {
        self.advance(view, paused, chat, taken, 0.);
    }

    /// `update` with the time passed given, as the tests give it.
    pub fn advance(
        &mut self,
        mut view: HostView,
        paused: bool,
        chat: Vec<String>,
        taken: &[KeyCode],
        seconds: f64,
    ) {
        self.guard((), |host| {
            host.clock += seconds.clamp(0., 1.);
            host.since_turn = 0.;
            host.view_old = false;
            view.now = host.clock;
            let (in_world, singleplayer, server) =
                (view.in_world, view.singleplayer, view.server.clone());
            if host.taken != taken {
                host.taken = taken.to_vec();
            }
            host.fill_keys(&mut view);
            // Between frames the camera is the last frame's.
            if view.camera.is_none() {
                view.camera = host.view.borrow().camera;
            }
            *host.view.borrow_mut() = view;
            host.rotation = host.rotation.wrapping_add(1);
            for slot in &host.slots {
                slot.state.borrow_mut().world_asked = 0;
            }
            host.reload_changed();
            let joined = in_world != host.in_world;
            if joined {
                host.in_world = in_world;
                host.tick_debt = 0.;
                // What was left to tell was of the world before.
                host.events.clear();
                let event = if in_world {
                    Event::Join {
                        server,
                        singleplayer,
                    }
                } else {
                    Event::Leave
                };
                host.each(
                    &mut Budget::new(CALL_LIMIT, LOAD_LIMIT),
                    |vm, budget, errors| vm.emit(&event, budget, errors),
                );
            }
            for event in std::mem::take(&mut host.world_told) {
                host.tell(event);
            }
            let mut budget = Budget::new(CALL_LIMIT, batch_limit());
            let clock = host.clock;
            host.each(&mut budget, |vm, budget, errors| {
                if vm.has_timers() {
                    vm.run_timers(clock, budget, errors);
                }
            });
            host.notice(joined);
            while !budget.left.is_zero()
                && let Some(event) = host.events.pop_front()
            {
                let owner = event.owner();
                host.each(&mut budget, |vm, budget, errors| {
                    if vm.listens(event.name()) && owner.is_none_or(|owner| vm.mod_id() == owner) {
                        vm.emit(&event, budget, errors);
                    }
                });
            }
            for line in chat {
                let event = Event::Chat(line);
                host.each(&mut budget, |vm, budget, errors| {
                    if vm.listens(event.name()) {
                        vm.emit(&event, budget, errors);
                    }
                });
            }
            if in_world && !paused {
                // A stall is not made up tick for tick: at most five are owed.
                host.tick_debt = (host.tick_debt + seconds).min(TICK * 5.);
                while host.tick_debt >= TICK {
                    host.tick_debt -= TICK;
                    host.each(&mut budget, |vm, budget, errors| {
                        if vm.listens("tick") {
                            vm.emit(&Event::Tick, budget, errors);
                        }
                    });
                }
            }
            if host.clock - host.last_flush >= 5. {
                host.last_flush = host.clock;
                host.flush();
            }
        });
    }

    /// The keys that are spoken for, as a mod choosing one for a binding may read them.
    fn fill_keys(&self, view: &mut HostView) {
        self.game_keys_into(&mut view.taken);
        let states = || {
            self.slots
                .iter()
                .map(|slot| (&slot.id, slot.state.borrow()))
        };
        let mut held = view.mod_keys.iter();
        let same = states().all(|(id, state)| {
            (state.bindings.iter())
                .filter_map(|binding| binding.key)
                .all(|key| {
                    held.next()
                        .is_some_and(|(of, held)| of == id && *held == key)
                })
        }) && held.next().is_none();
        if same {
            return;
        }
        view.mod_keys.clear();
        for (id, state) in states() {
            let keys = state.bindings.iter().filter_map(|binding| binding.key);
            view.mod_keys.extend(keys.map(|key| (id.clone(), key)));
        }
    }

    fn flush(&mut self) {
        for slot in &self.slots {
            if let Err(error) = slot.state.borrow_mut().storage.flush() {
                eprintln!("Saving the storage of the mod {}: {error:#}", slot.id);
            }
        }
    }

    /// Loads the mod being developed again when a file of it has changed.
    fn reload_changed(&mut self) {
        if self.last_scan.elapsed() < Duration::from_secs(1) || self.fixed().is_some() {
            return;
        }
        self.last_scan = Instant::now();
        let Some(index) = self.slots.iter().position(|s| s.source == Source::Dev) else {
            return;
        };
        let print = mod_pack::fingerprint(&self.slots[index].path);
        if print != self.dev_print {
            self.dev_print = print;
            self.reload(index);
            let line = match &self.slots[index].status {
                Status::Enabled => format!("{} reloaded.", self.slots[index].name),
                status => format!("{}: {}", self.slots[index].name, status.label()),
            };
            self.say(&line);
        }
    }

    /// Stops the mod, reads its pack again and starts it. Its storage is all that carries
    /// over.
    fn reload(&mut self, index: usize) {
        let status = self.slots[index].status.clone();
        self.stop(index, Some("reload"), status);
        let (path, source) = (self.slots[index].path.clone(), self.slots[index].source);
        let mut slot = Self::open(&path, source);
        if self
            .slots
            .iter()
            .enumerate()
            .any(|(other, placed)| other != index && placed.id == slot.id && placed.pack.is_some())
        {
            slot.status = Status::Rejected("another mod with this id is already loaded".into());
        }
        self.slots[index] = slot;
        self.start(index);
    }

    /// A frame: the `frame` event, the HUD layers if the HUD is shown, then the open screen.
    /// `view` is the game as it is drawn, which may be later than the last update's.
    pub fn frame(&mut self, view: Option<HostView>, seconds: f64, hud: bool) {
        self.guard((), |host| {
            if let Some(mut view) = view {
                view.now = host.clock;
                host.view_old = false;
                {
                    // The last frame's lists of keys, seldom other than this one's.
                    let mut last = host.view.borrow_mut();
                    view.taken = std::mem::take(&mut last.taken);
                    view.mod_keys = std::mem::take(&mut last.mod_keys);
                }
                host.fill_keys(&mut view);
                *host.view.borrow_mut() = view;
            }
            let camera = {
                let view = host.view.borrow();
                view.camera.filter(|_| view.in_world)
            };
            for slot in &host.slots {
                let mut state = slot.state.borrow_mut();
                state.screen_draw.clear();
                state.world_draw.begin(camera);
            }
            let mut budget = Budget::single(CALL_LIMIT);
            let event = Event::Frame(seconds);
            host.each(&mut budget, |vm, budget, errors| {
                if vm.listens("frame") {
                    vm.emit(&event, budget, errors);
                }
                if camera.is_some() {
                    if vm.draws_world() {
                        vm.draw_world(budget, errors);
                    }
                    vm.show_things();
                }
            });
            host.draw_huds(hud, &mut budget);
            if let Some(index) = host.screen_slot() {
                let mut errors = Vec::new();
                if let Some(vm) = &host.slots[index].vm {
                    vm.draw_screen(&mut budget, &mut errors);
                }
                host.settle(index, errors);
            }
        });
    }

    /// Has the HUD layers draw. What each drew stands for `HUD_KEPT`, far shorter than a
    /// screen shows a frame for, so that a HUD costs what it is worth and not what the frame
    /// rate makes of it. It is drawn again at once when the screen or the window is another,
    /// a map it may show has a new picture, or, for one that follows the camera, when that
    /// moved.
    fn draw_huds(&mut self, shown: bool, budget: &mut Budget) {
        let look = HudLook::of(&self.view.borrow());
        let beside = look.beside(self.hud_look.replace(look));
        let clock = self.clock;
        for index in 0..self.slots.len() {
            let slot = &self.slots[index];
            let Some(vm) = slot.vm.as_ref().filter(|vm| shown && vm.draws()) else {
                let mut state = slot.state.borrow_mut();
                if state.hud_at.take().is_some() || !state.draw.is_empty() {
                    state.draw.clear();
                    self.hud_drawn += 1;
                }
                continue;
            };
            {
                let mut state = slot.state.borrow_mut();
                if Self::hud_kept(&state, clock, beside) {
                    continue;
                }
                self.hud_drawn += 1;
                state.draw.clear();
                state.hud_at = Some(clock);
                state.reads_camera = false;
            }
            let mut errors = Vec::new();
            vm.draw_hud(budget, &mut errors);
            {
                let mut state = slot.state.borrow_mut();
                state.hud_follows_camera = state.reads_camera;
            }
            self.settle(index, errors);
        }
    }

    /// Whether what a mod's HUD layers drew stands for a frame whose look is `beside` the last
    /// one's.
    fn hud_kept(state: &ModState, clock: f64, (same, moved): (bool, bool)) -> bool {
        same && !(moved && state.hud_follows_camera)
            && (state.hud_at).is_some_and(|at| at < clock && clock < at + HUD_KEPT)
    }

    /// Whether the mods have anything to do in a frame of this look: a script to run, or
    /// drawing of theirs to change. For one they have not, `pass_by` is all there is to it.
    pub fn draws_frame(&self, look: &HudLook, hud: bool) -> bool {
        if !self.active {
            return false;
        }
        let beside = look.beside(self.hud_look);
        let camera = look.camera.is_some() && look.in_world;
        self.screen_slot().is_some()
            || self.slots.iter().any(|slot| {
                let Some(vm) = &slot.vm else {
                    return false;
                };
                let state = slot.state.borrow();
                let hud = if hud && vm.draws() {
                    !Self::hud_kept(&state, self.clock, beside)
                } else {
                    state.hud_at.is_some() || !state.draw.is_empty()
                };
                hud || vm.listens("frame")
                    || camera && (vm.draws_world() || !state.things.is_empty())
                    || !state.world_draw.is_empty()
                    || !state.screen_draw.is_empty()
            })
    }

    /// A frame in which the mods have nothing to do.
    pub fn pass_by(&mut self, look: HudLook) {
        self.hud_look = Some(look);
        self.view_old = true;
        let mut view = self.view.borrow_mut();
        (view.camera, view.now) = (look.camera, self.clock);
    }

    /// Whether the view is of an earlier frame than the last: it is to be given anew (`show`)
    /// before a script is run that is not part of a turn or a frame.
    pub fn view_old(&self) -> bool {
        self.view_old
    }

    /// Gives the scripts the game as it is now, between a turn or a frame and the next.
    pub fn show(&mut self, mut view: HostView) {
        self.view_old = false;
        view.now = self.clock;
        self.fill_keys(&mut view);
        let mut held = self.view.borrow_mut();
        if view.camera.is_none() {
            view.camera = held.camera;
        }
        *held = view;
    }

    /// What the mods drew this frame, into `drawn`: what is the same drawing as before stays.
    pub fn put_together(&self, drawn: &mut Drawn) {
        if drawn.hud_drawn != Some(self.hud_drawn) {
            drawn.hud_drawn = Some(self.hud_drawn);
            drawn.spare.clear();
            for slot in self.slots.iter().filter(|slot| slot.vm.is_some()) {
                drawn.spare.append(&slot.state.borrow().draw);
            }
            Drawn::replace(&mut drawn.hud, &mut drawn.spare, &mut drawn.hud_version);
        }
        drawn.spare.clear();
        if let Some(index) = self.screen_slot() {
            drawn
                .spare
                .append(&self.slots[index].state.borrow().screen_draw);
        }
        Drawn::replace(
            &mut drawn.screen,
            &mut drawn.spare,
            &mut drawn.screen_version,
        );
        drawn.screen_of.clone_from(&self.screen);
        self.compose_world(&mut drawn.scene);
    }

    /// Whether another screen is open than when `drawn` was put together.
    pub fn screen_changed(&self, drawn: &Drawn) -> bool {
        drawn.screen_of != self.screen
    }

    /// What the mods drew this frame: their HUD layers into `hud`, and the open screen into
    /// `screen`.
    #[cfg(test)]
    pub fn compose(&self, hud: &mut Composite, screen: &mut Composite) {
        hud.clear();
        screen.clear();
        for slot in &self.slots {
            if slot.vm.is_some() {
                hud.append(&slot.state.borrow().draw);
            }
        }
        if let Some(index) = self.screen_slot() {
            screen.append(&self.slots[index].state.borrow().screen_draw);
        }
    }

    /// What the mods drew in the world this frame, into `world`.
    pub fn compose_world(&self, world: &mut super::mod_world::WorldComposite) {
        world.clear();
        let view = self.view.borrow();
        let seen = view.in_world && view.camera.is_some();
        for state in self.running() {
            world.append(&state.world_draw);
            if seen {
                let eye = state.world_draw.eye();
                world.standing.extend(state.things.seen(eye, view.now));
            }
        }
    }

    /// Whether any mod drew anything this frame.
    #[cfg(test)]
    pub fn drew(&self) -> bool {
        self.slots.iter().any(|slot| {
            slot.vm.is_some() && {
                let state = slot.state.borrow();
                !state.draw.is_empty() || !state.screen_draw.is_empty()
            }
        })
    }

    /// A chat command a mod added (`oxide.commands.add`): run by the first running mod that
    /// has it, and then sent nowhere. `None` when no mod has it, for the game to deal with.
    fn mod_command(
        &mut self,
        name: &str,
        arguments: Vec<String>,
        line: &str,
    ) -> Option<Vec<String>> {
        if !self.active {
            return None;
        }
        let index = self.slots.iter().position(|slot| {
            slot.vm
                .as_ref()
                .is_some_and(|vm| vm.commands().iter().any(|(command, _)| command == name))
        })?;
        self.guard(Some(Vec::new()), |host| {
            let mut errors = Vec::new();
            let mut budget = Budget::new(CALL_LIMIT, batch_limit());
            if let Some(vm) = &host.slots[index].vm {
                vm.command_typed(name, arguments, line, &mut budget, &mut errors);
            }
            host.settle(index, errors);
            Some(Vec::new())
        })
    }

    /// A key went down while the player had control: the mods bound to it are told. True if
    /// any was.
    pub fn key_pressed(&mut self, key: KeyCode) -> bool {
        self.guard(false, |host| {
            let mut pressed = false;
            for index in 0..host.slots.len() {
                let ids: Vec<String> = host.slots[index]
                    .state
                    .borrow()
                    .bindings
                    .iter()
                    .filter(|binding| binding.key == Some(key))
                    .map(|binding| binding.id.clone())
                    .collect();
                if ids.is_empty() || host.slots[index].vm.is_none() {
                    continue;
                }
                pressed = true;
                let mut errors = Vec::new();
                let mut budget = Budget::new(CALL_LIMIT, batch_limit());
                if let Some(vm) = &host.slots[index].vm {
                    for id in &ids {
                        vm.binding_pressed(id, &mut budget, &mut errors);
                    }
                }
                host.settle(index, errors);
            }
            pressed
        })
    }

    /// What the mods hold the sneak control at, if any does: the latest to say so wins.
    pub fn sneak_override(&self) -> Option<bool> {
        self.slots
            .iter()
            .filter(|slot| slot.vm.is_some())
            .filter_map(|slot| slot.state.borrow().sneak)
            .max_by_key(|(sequence, _)| *sequence)
            .map(|(_, sneaking)| sneaking)
    }

    /// Whether a mod has the player sprint: the latest to say wins.
    pub fn sprint_held(&self) -> bool {
        self.running()
            .filter_map(|state| state.sprint)
            .max_by_key(|(sequence, _)| *sequence)
            .is_some_and(|(_, sprinting)| sprinting)
    }

    /// What the mods make of the player's movement. Each part of it is as the mod that
    /// spoke of it last has it, so one mod may change the speed and another the jump.
    pub fn movement(&self) -> crate::player::Movement {
        let mut changes: Vec<_> = self.running().filter_map(|state| state.movement).collect();
        changes.sort_by_key(|(sequence, _)| *sequence);
        let mut movement = crate::player::Movement::default();
        for (_, change) in changes {
            change.over(&mut movement);
        }
        movement
    }

    /// Creative flight a mod started or ended since this was last asked.
    /// Tells the mods what happened to their blocks and items in the singleplayer world.
    pub fn world_events(&mut self, events: Vec<crate::content::WorldEvent>) {
        for event in events {
            let event = Event::World(event);
            if self.listened(event.name())
                && (self.world_told.len() < EVENTS_WAITING || event.owner().is_some())
            {
                self.world_told.push(event);
            }
        }
    }

    /// What the mods asked of the singleplayer world since this was last asked.
    pub fn take_world_orders(&mut self) -> Vec<crate::content::WorldOrder> {
        std::mem::take(&mut self.world_orders)
    }

    pub fn take_flight(&mut self) -> Option<bool> {
        self.flight.take()
    }

    /// What the mods make of the view, put together: widths multiply, turns and steps add
    /// up, and so do the shakes. Also whether its width is to glide, and the perspective
    /// the mod that spoke last sets, if one does.
    pub fn view_change(
        &self,
    ) -> (
        crate::camera::ViewChange,
        bool,
        Option<crate::camera::Perspective>,
    ) {
        let mut whole = crate::camera::ViewChange::default();
        let (mut smooth, mut perspective) = (false, None);
        for state in self.running() {
            for shake in &state.shakes {
                let age = self.clock - shake.started;
                if age < 0. || age >= shake.seconds {
                    continue;
                }
                // Two beats that do not fall together, dying away.
                let left = (1. - age / shake.seconds) as f32 * shake.strength;
                whole.yaw += left * ((age * 47.).sin() as f32) * 0.5;
                whole.pitch += left * ((age * 61. + 1.).sin() as f32) * 0.5;
                whole.roll += left * ((age * 53. + 2.).sin() as f32);
            }
            let Some((sequence, view)) = state.view else {
                continue;
            };
            whole.fov *= view.change.fov;
            whole.yaw += view.change.yaw;
            whole.pitch += view.change.pitch;
            whole.roll += view.change.roll;
            for (sum, part) in whole.offset.iter_mut().zip(view.change.offset) {
                *sum += part;
            }
            smooth |= view.smooth;
            if let Some(set) = view.perspective
                && perspective.is_none_or(|(latest, _)| sequence > latest)
            {
                perspective = Some((sequence, set));
            }
        }
        (whole, smooth, perspective.map(|(_, set)| set))
    }

    /// What the mods asked of the player's animation, in the order they asked.
    pub fn take_emotes(&mut self) -> Vec<EmoteRequest> {
        std::mem::take(&mut self.emotes)
    }

    /// The sounds from their packs the mods asked to be played once.
    pub fn take_clips(&mut self) -> Vec<ClipRequest> {
        std::mem::take(&mut self.clips)
    }

    /// The state of each running mod; none when the host is off.
    fn running(&self) -> impl Iterator<Item = std::cell::Ref<'_, ModState>> {
        self.slots
            .iter()
            .filter(|slot| self.active && slot.vm.is_some())
            .map(|slot| slot.state.borrow())
    }

    /// The lines waiting for the player's chat.
    pub fn take_chat(&mut self) -> Vec<String> {
        self.chat.drain(..).collect()
    }

    /// The lines the mods asked to send as the player.
    pub fn take_sends(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sends)
    }

    pub fn rows(&self) -> Vec<Row> {
        self.slots
            .iter()
            .map(|slot| Row {
                id: slot.id.clone(),
                path: slot.path.clone(),
                name: slot.name.clone(),
                version: slot.version.clone(),
                description: slot
                    .pack
                    .as_ref()
                    .map_or_else(String::new, |pack| pack.manifest.description.clone()),
                source: slot.source,
                status: slot.status.clone(),
                held: self.held(slot),
                memory: slot.vm.as_ref().map_or(0, Vm::memory),
                bindings: slot
                    .state
                    .borrow()
                    .bindings
                    .iter()
                    .map(|b| (b.id.clone(), b.name.clone(), b.key))
                    .collect(),
            })
            .collect()
    }

    fn find(&self, id: &str) -> Result<usize, String> {
        self.slots
            .iter()
            .position(|slot| slot.id == id)
            .ok_or_else(|| format!("There is no mod \"{id}\". /mods lists them."))
    }

    /// Switches a mod on or off, and remembers it. While others play in the same world, only
    /// one that is this player's own affair.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<String, String> {
        let index = self.find(id)?;
        let fixed = self.fixed();
        if let (Some(until), Some(why)) = (fixed, self.held(&self.slots[index])) {
            let name = &self.slots[index].name;
            return Err(format!("{name} is locked: {why}. {until}"));
        }
        self.guard(Err("Mods are off.".into()), |host| {
            let name = host.slots[index].name.clone();
            if let Status::Rejected(reason) = &host.slots[index].status {
                return Err(format!("{name} cannot run: {reason}"));
            }
            host.choices.set_disabled(id, !enabled);
            if enabled {
                if host.slots[index].vm.is_none() {
                    let before = host.slots[index].status.clone();
                    match fixed {
                        None => host.reload(index),
                        // As it was read and looked over, whatever its files are now.
                        Some(_) => host.start(index),
                    }
                    // Its scripts did not show that it adds to the world until they ran.
                    if let (Some(until), Some(why)) = (fixed, host.held(&host.slots[index])) {
                        host.choices.set_disabled(id, before == Status::Disabled);
                        host.stop(index, Some("disable"), before);
                        return Err(format!("{name} is locked: {why}. {until}"));
                    }
                }
                Ok(match &host.slots[index].status {
                    Status::Enabled => format!("{name} is on."),
                    status => format!("{name}: {}", status.label()),
                })
            } else {
                host.stop(index, Some("disable"), Status::Disabled);
                Ok(format!("{name} is off."))
            }
        })
    }

    /// Gives a mod's binding a key, or none. A key the game or another binding has is
    /// refused: nothing loses its key without the player saying so.
    pub fn rebind(
        &mut self,
        id: &str,
        binding: &str,
        key: Option<KeyCode>,
    ) -> Result<String, String> {
        let index = self.find(id)?;
        let state = self.slots[index].state.clone();
        let name = {
            let state = state.borrow();
            let Some(found) = state.bindings.iter().find(|b| b.id == binding) else {
                let known: Vec<&str> = state.bindings.iter().map(|b| b.id.as_str()).collect();
                return Err(if known.is_empty() {
                    format!("{} has no bindings (is it on?).", self.slots[index].name)
                } else {
                    format!("Its bindings are: {}.", known.join(", "))
                });
            };
            found.name.clone()
        };
        if let Some(key) = key {
            let key_name = crate::key_names::name(Some(key));
            if self.game_keys().contains(&key) {
                return Err(format!("{key_name} is one of the game's own keys."));
            }
            for slot in &self.slots {
                if let Some(other) = slot
                    .state
                    .borrow()
                    .bindings
                    .iter()
                    .find(|b| b.key == Some(key) && !(slot.id == id && b.id == binding))
                {
                    return Err(format!(
                        "{key_name} is \"{}\" of {}.",
                        other.name, slot.name
                    ));
                }
            }
        }
        if let Some(found) = state
            .borrow_mut()
            .bindings
            .iter_mut()
            .find(|b| b.id == binding)
        {
            found.key = key;
        }
        self.choices.set_key(id, binding, key);
        Ok(format!("{name}: {}", crate::key_names::name(key)))
    }

    /// `/mods ...` typed in chat. `None` if the line is not the host's to answer.
    pub fn command(&mut self, line: &str) -> Option<Vec<String>> {
        let mut words = line.split_whitespace();
        let first = words.next()?;
        if first != "/mods" {
            let name = first.strip_prefix('/')?.to_ascii_lowercase();
            return self.mod_command(&name, words.map(str::to_owned).collect(), line);
        }
        if !self.active {
            return Some(vec![format!("{NOTICE}Mods are off in this run.")]);
        }
        let reply = |result: Result<String, String>| match result {
            Ok(line) => vec![format!("{NOTICE}{line}")],
            Err(line) => vec![format!("{NOTICE}§c{line}")],
        };
        Some(
            match (words.next(), words.next(), words.next(), words.next()) {
                (None | Some("list"), ..) => {
                    let mut lines = vec![format!(
                        "{NOTICE}{} mod(s). Folder: {}",
                        self.slots.len(),
                        self.root.join("local").display()
                    )];
                    for row in self.rows() {
                        let memory = match row.memory {
                            0 => String::new(),
                            bytes => format!(", {} KiB", bytes.div_ceil(1024)),
                        };
                        lines.push(format!(
                            "  §b{}§f {} ({}{}): {}{memory}",
                            row.id,
                            row.version,
                            row.name,
                            if row.source == Source::Dev {
                                ", dev"
                            } else {
                                ""
                            },
                            row.status.label()
                        ));
                    }
                    lines.push(
                        "  /mods enable|disable|reload <id>, /mods keys, /mods commands, /mods log [id]"
                            .into(),
                    );
                    lines
                }
                (Some("keys"), ..) => {
                    let mut lines = vec![format!("{NOTICE}/mods bind <id> <binding> <key|none>")];
                    for row in self.rows() {
                        for (binding, name, key) in row.bindings {
                            lines.push(format!(
                                "  §b{} {binding}§f ({name}): {}",
                                row.id,
                                crate::key_names::name(key)
                            ));
                        }
                    }
                    lines
                }
                (Some("commands"), ..) => {
                    let mut lines = vec![format!("{NOTICE}The mods' commands:")];
                    for slot in &self.slots {
                        let Some(vm) = &slot.vm else { continue };
                        for (name, help) in vm.commands() {
                            lines.push(format!("  §b/{name}§f ({}): {help}", slot.name));
                        }
                    }
                    if lines.len() == 1 {
                        lines[0] = format!("{NOTICE}No mod has a command.");
                    }
                    lines
                }
                (Some("bind"), Some(id), Some(binding), Some(key)) => {
                    let key = if key.eq_ignore_ascii_case("none") {
                        Ok(None)
                    } else {
                        crate::key_names::from_name(key).map(Some).ok_or_else(|| {
                        format!("There is no key \"{key}\". Keys go by Beta's names: R, LCONTROL, F6.")
                    })
                    };
                    reply(key.and_then(|key| self.rebind(id, binding, key)))
                }
                (Some("enable"), Some(id), ..) => reply(self.set_enabled(id, true)),
                (Some("disable"), Some(id), ..) => reply(self.set_enabled(id, false)),
                (Some("reload"), ..) if self.fixed().is_some() => {
                    reply(Err(self.fixed().unwrap_or_default().into()))
                }
                (Some("reload"), id, ..) => {
                    let found = match id {
                        Some(id) => self.find(id).map(|index| vec![index]),
                        None => Ok((0..self.slots.len()).collect()),
                    };
                    match found {
                        Err(line) => reply(Err(line)),
                        Ok(indices) => self.guard(Vec::new(), |host| {
                            let mut lines = Vec::new();
                            for index in indices {
                                if host.slots[index].status == Status::Disabled {
                                    continue;
                                }
                                host.reload(index);
                                lines.push(format!(
                                    "{NOTICE}{}: {}",
                                    host.slots[index].name,
                                    host.slots[index].status.label()
                                ));
                            }
                            lines
                        }),
                    }
                }
                (Some("log"), id, ..) => {
                    let lines: Vec<String> = self
                        .console
                        .tail(12, id)
                        .into_iter()
                        .map(|line| {
                            let color = match line.level {
                                Level::Info => "§7",
                                Level::Warn => "§e",
                                Level::Error => "§c",
                            };
                            format!("{color}[{}] {}", line.source, first_line(&line.text))
                        })
                        .collect();
                    if lines.is_empty() {
                        vec![format!("{NOTICE}The log is empty.")]
                    } else {
                        lines
                    }
                }
                _ => vec![format!(
                    "{NOTICE}/mods list | keys | commands | bind <id> <binding> <key> | enable <id> | disable <id> | reload [id] | log [id]"
                )],
            },
        )
    }

    /// The last lines of the log.
    #[cfg(test)]
    pub fn log(&self, count: usize) -> Vec<String> {
        self.console
            .tail(count, None)
            .into_iter()
            .map(|line| format!("[{}] {}", line.source, line.text))
            .collect()
    }

    /// The client is closing: every mod's `shutdown`, and its storage written.
    pub fn shutdown(&mut self) {
        self.guard((), |host| {
            for index in (0..host.slots.len()).rev() {
                if host.slots[index].vm.is_some() {
                    let status = host.slots[index].status.clone();
                    host.stop(index, Some("exit"), status);
                }
            }
        });
    }
}

impl Drop for ModHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests;
