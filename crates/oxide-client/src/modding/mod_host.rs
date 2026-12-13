//! The mod host: finds the packs, runs each in its own VM, and stands between them and the
//! game. The game hands it a view of itself and the events; it hands back what the mods
//! asked for. Everything a mod registered is held under the mod and goes when it stops.
//!
//! A mod that raises errors or overruns its time is given strikes and then stopped; a panic
//! in the host itself switches every mod off rather than ending the game.

use std::{
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use winit::keyboard::KeyCode;

use super::{
    mod_api::{Budget, CallError, Failure, Vm},
    mod_console::Console,
    mod_events::{Event, HostView, Level, ModCommand, ModState},
    mod_pack::{self, Pack},
    mod_store::{Choices, Storage},
};

/// The game's tick, which the `tick` event follows.
const TICK: f64 = 0.05;
/// A callback's own time, and the time all the mods' callbacks share in one update or frame.
const CALL_LIMIT: Duration = Duration::from_millis(2);
const BATCH_LIMIT: Duration = Duration::from_millis(4);
const LOAD_LIMIT: Duration = Duration::from_millis(250);
const SHUTDOWN_LIMIT: Duration = Duration::from_millis(50);
/// This many failed callbacks in this long stop a mod.
const STRIKES: usize = 5;
const STRIKE_WINDOW: Duration = Duration::from_secs(10);
/// Lines waiting for the player's chat; older ones give way.
const CHAT_LINES: usize = 50;
const NOTICE: &str = "§e[Mods]§f ";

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
}

struct Slot {
    id: String,
    name: String,
    version: String,
    source: Source,
    path: PathBuf,
    pack: Option<Pack>,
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
    pub name: String,
    pub version: String,
    pub description: String,
    pub source: Source,
    pub status: Status,
    /// The bytes its VM holds; 0 when it is not running.
    pub memory: usize,
    /// Each binding's id, its name and its key.
    pub bindings: Vec<(String, String, Option<KeyCode>)>,
}

pub struct ModHost {
    /// `mods` in the data folder.
    root: PathBuf,
    active: bool,
    slots: Vec<Slot>,
    view: Rc<RefCell<HostView>>,
    console: Console,
    choices: Choices,
    /// Seconds of updates so far: the mods' clock.
    clock: f64,
    last_update: Option<Instant>,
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
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

impl ModHost {
    /// A host with no mods, for runs that have none: the benchmark and the previews.
    pub fn inactive() -> Self {
        Self {
            root: PathBuf::new(),
            active: false,
            slots: Vec::new(),
            view: Rc::default(),
            console: Console::default(),
            choices: Choices::default(),
            clock: 0.,
            last_update: None,
            in_world: false,
            tick_debt: 0.,
            last_scan: Instant::now(),
            dev_print: 0,
            last_flush: 0.,
            rotation: 0,
            taken: Vec::new(),
            chat: VecDeque::new(),
            sends: Vec::new(),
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
        let fallback = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (pack, status) = match Pack::open(path) {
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

    fn storage_path(&self, id: &str) -> PathBuf {
        self.root
            .join("data")
            .join("local")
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
        if self.choices.disabled(&pack.manifest.id) {
            self.slots[index].status = Status::Disabled;
            return;
        }
        let state = Rc::new(RefCell::new(ModState {
            id: pack.manifest.id.clone(),
            name: pack.manifest.name.clone(),
            version: pack.manifest.version.to_string(),
            storage: Storage::open(self.storage_path(&pack.manifest.id)),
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
        let slot = &mut self.slots[index];
        slot.vm = None;
        let state = std::mem::take(&mut slot.state);
        slot.status = status;
        let id = slot.id.clone();
        let mut state = state.borrow_mut();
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
        let id = self.slots[index].id.clone();
        let name = self.slots[index].name.clone();
        let state = self.slots[index].state.clone();
        let (log, commands, overflowed) = {
            let mut state = state.borrow_mut();
            (
                std::mem::take(&mut state.log),
                std::mem::take(&mut state.commands),
                state.draw.overflowed,
            )
        };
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
        let mut used: Vec<KeyCode> = self.taken.clone();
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

    /// The game's turn: `view` is the game now, `chat` the lines that arrived, `taken` the
    /// keys its own controls have. Runs timers, the session's events and the ticks owed.
    pub fn update(&mut self, view: HostView, paused: bool, chat: Vec<String>, taken: &[KeyCode]) {
        let now = Instant::now();
        let seconds = self
            .last_update
            .map_or(0., |last| now.duration_since(last).as_secs_f64());
        self.last_update = Some(now);
        self.advance(view, paused, chat, taken, seconds);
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
            view.now = host.clock;
            let (in_world, singleplayer, server) =
                (view.in_world, view.singleplayer, view.server.clone());
            *host.view.borrow_mut() = view;
            if host.taken != taken {
                host.taken = taken.to_vec();
            }
            host.rotation = host.rotation.wrapping_add(1);
            host.reload_changed();
            if in_world != host.in_world {
                host.in_world = in_world;
                host.tick_debt = 0.;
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
            let mut budget = Budget::new(CALL_LIMIT, BATCH_LIMIT);
            let clock = host.clock;
            host.each(&mut budget, |vm, budget, errors| {
                if vm.has_timers() {
                    vm.run_timers(clock, budget, errors);
                }
            });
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

    fn flush(&mut self) {
        for slot in &self.slots {
            if let Err(error) = slot.state.borrow_mut().storage.flush() {
                eprintln!("Saving the storage of the mod {}: {error:#}", slot.id);
            }
        }
    }

    /// Loads the mod being developed again when a file of it has changed.
    fn reload_changed(&mut self) {
        if self.last_scan.elapsed() < Duration::from_secs(1) {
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

    /// A frame: the `frame` event, then the HUD layers if the HUD is shown.
    pub fn frame(&mut self, seconds: f64, hud: bool) {
        self.guard((), |host| {
            for slot in &host.slots {
                slot.state.borrow_mut().draw.clear();
            }
            let mut budget = Budget::new(CALL_LIMIT, BATCH_LIMIT);
            let event = Event::Frame(seconds);
            host.each(&mut budget, |vm, budget, errors| {
                if vm.listens("frame") {
                    vm.emit(&event, budget, errors);
                }
                if hud && vm.draws() {
                    vm.draw_hud(budget, errors);
                }
            });
        });
    }

    /// Adds what the mods drew this frame to the HUD's mesh.
    pub fn append_hud(&self, builder: &mut crate::hud::Builder<'_>) {
        for slot in &self.slots {
            if slot.vm.is_some() {
                slot.state.borrow().draw.append_to(builder);
            }
        }
    }

    /// Whether any mod drew anything this frame.
    pub fn drew(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.vm.is_some() && !slot.state.borrow().draw.is_empty())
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
                let mut budget = Budget::new(CALL_LIMIT, BATCH_LIMIT);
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
                name: slot.name.clone(),
                version: slot.version.clone(),
                description: slot
                    .pack
                    .as_ref()
                    .map_or_else(String::new, |pack| pack.manifest.description.clone()),
                source: slot.source,
                status: slot.status.clone(),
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

    /// Switches a mod on or off, and remembers it.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<String, String> {
        let index = self.find(id)?;
        self.guard(Err("Mods are off.".into()), |host| {
            let name = host.slots[index].name.clone();
            if let Status::Rejected(reason) = &host.slots[index].status {
                return Err(format!("{name} cannot run: {reason}"));
            }
            host.choices.set_disabled(id, !enabled);
            if enabled {
                if host.slots[index].vm.is_none() {
                    host.reload(index);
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
            if self.taken.contains(&key) {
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
        if words.next() != Some("/mods") {
            return None;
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
                        "  /mods enable|disable|reload <id>, /mods keys, /mods log [id]".into(),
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
                    "{NOTICE}/mods list | keys | bind <id> <binding> <key> | enable <id> | disable <id> | reload [id] | log [id]"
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
