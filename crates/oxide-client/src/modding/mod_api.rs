//! A mod's Luau VM and the `oxide` API installed in it. Every `mlua` type in the client is
//! in this module and its children: the host sees a `Vm` that takes and gives plain data.
//!
//! The sandbox: the VM is made with no `io`, `package` or `debug` library; `loadstring`,
//! `getfenv` and `setfenv` are removed; `require` sees only the pack's own scripts; only
//! source text is ever compiled; and Luau's sandbox mode makes every library read-only. The
//! API holds no file, network or process access at all, so there is nothing to reach.

mod anim;
mod assets;
mod audio;
mod blocks;
mod camera;
mod chat;
mod client;
mod commands;
mod content;
mod convert;
mod core;
mod creatures;
mod entity_rows;
mod fog;
mod input;
mod inventory;
mod live;
mod lod;
mod models;
mod mods;
mod placed;
mod player;
mod raw;
pub mod registry;
mod render;
mod sky;
mod storage;
mod tiles;
mod ui;
mod weather;
mod world;

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use mlua::{
    FromLuaMulti, Function, IntoLuaMulti, Lua, LuaOptions, StdLib, Table, Value, VmState,
    chunk::ChunkMode,
};

use super::{
    mod_events::{self, Event, HostView, ModCommand, ModState, WorldView},
    mod_pack::Pack,
};
use crate::{frame_metrics::mod_time, terrain::Terrain};
pub use mods::Peers;

/// Why a call into a mod failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The script raised an error.
    Script,
    /// It ran past the time it was given.
    Time,
    /// It asked for more memory than its limit.
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallError {
    pub failure: Failure,
    /// The error with its traceback, as the log shows it.
    pub message: String,
}

/// The time callbacks may take: each one its own limit, and all of a batch a total. When the
/// total is spent the rest are skipped, which is no fault of the mods skipped.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub per_call: Duration,
    pub left: Duration,
    pub skipped: u32,
}

impl Budget {
    pub fn new(per_call: Duration, total: Duration) -> Self {
        Self {
            per_call,
            left: total,
            skipped: 0,
        }
    }

    /// One call with its own limit and no total.
    pub fn single(limit: Duration) -> Self {
        Self::new(limit, Duration::MAX)
    }
}

/// A script that is past its time and has gone round its loops and calls this many times
/// has been running all the while, and is stopped at once. One that has not was kept
/// waiting, by the system giving its thread's turn to another or by a slow call into the
/// game, and is given `STALL_ALLOWANCE` longer: the limit is on what a mod does, not on
/// what the machine was doing meanwhile.
const BUSY_TURNS: u32 = 20_000;
const STALL_ALLOWANCE: Duration = Duration::from_millis(100);

#[cfg(test)]
thread_local! {
    /// How many times this thread has called into a mod, for the tests of what must not.
    pub static CALLS: Cell<u64> = const { Cell::new(0) };
}

struct Timer {
    handle: u32,
    due: f64,
    every: Option<f64>,
    function: Function,
}

/// The functions a mod registered. They live here, beside the VM, and go with it.
#[derive(Default)]
struct Callbacks {
    next_handle: u32,
    handlers: Vec<(u32, String, Function)>,
    timers: Vec<Timer>,
    bindings: Vec<(String, Function)>,
    /// The mod's chat commands: each its name, what it does, and what runs it.
    chat_commands: Vec<(String, String, Function)>,
    hud: Vec<(String, Function)>,
    /// The layers drawn in the world.
    world: Vec<(String, Function)>,
    screen: Option<Screen>,
    /// The blocks whose display ticks the mod listens for, and what hears of them.
    display: Vec<(Vec<u8>, Function)>,
}

/// The functions of the screen a mod has open. Each is optional.
struct Screen {
    draw: Option<Function>,
    mouse_pressed: Option<Function>,
    mouse_released: Option<Function>,
    mouse_scrolled: Option<Function>,
    key_pressed: Option<Function>,
    closed: Option<Function>,
}

/// Which of the mod's lists a draw call fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Hud,
    Screen,
}

/// What a screen is told of the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    /// A button went down: 0 the left, 1 the right, 2 the middle.
    Pressed(u8),
    Released(u8),
    /// The wheel turned by this many notches, away from the player being positive.
    Scrolled(f32),
}

impl Callbacks {
    fn handle(&mut self) -> u32 {
        self.next_handle += 1;
        self.next_handle
    }
}

/// What the API's functions capture: the mod's own state, the game as it may read it, and
/// its registered functions.
#[derive(Clone)]
struct Context {
    state: Rc<RefCell<ModState>>,
    view: Rc<RefCell<HostView>>,
    callbacks: Rc<RefCell<Callbacks>>,
    /// The pack's images, still encoded.
    images: Rc<BTreeMap<String, Arc<Vec<u8>>>>,
    /// And its sounds.
    sounds: Rc<BTreeMap<String, Arc<Vec<u8>>>>,
    /// Its scripts, and after an `@` its texts.
    scripts: Rc<BTreeMap<String, String>>,
    target: Rc<Cell<Target>>,
    /// The blocks near the player as a terrain, for the game's own rays and shapes: made
    /// when one is first asked for, and kept while the view holds the same blocks.
    terrain: Rc<RefCell<Option<KeptTerrain>>>,
}

/// The blocks of a view, and the terrain made of them.
type KeptTerrain = (Arc<WorldView>, Rc<Terrain>);

impl Context {
    /// A `.json`, `.csv` or `.lang` file of the pack, by its path under `assets/`.
    fn text(&self, name: &str) -> Option<&str> {
        self.scripts.get(&format!("@{name}")).map(String::as_str)
    }

    /// The blocks near the player as the game's rays and collisions read them. `None`
    /// outside a world and until the game has filled them in.
    fn terrain(&self) -> Option<Rc<Terrain>> {
        self.state.borrow_mut().reads_world = true;
        let view = self.view.borrow();
        let world = view.blocks.as_ref().filter(|_| view.in_world)?;
        let mut kept = self.terrain.borrow_mut();
        if let Some((of, terrain)) = &*kept
            && Arc::ptr_eq(of, world)
        {
            return Some(terrain.clone());
        }
        let mut terrain = Terrain::empty();
        terrain.chunks = world.chunks.clone();
        let terrain = Rc::new(terrain);
        *kept = Some((world.clone(), terrain.clone()));
        Some(terrain)
    }
}

pub struct Vm {
    context: Context,
    /// The table the entry script returned: `init` and `shutdown`.
    module: Option<Table>,
    /// The `d` a draw callback is given, and the `w` of one that draws in the world.
    canvas: Table,
    world_canvas: Table,
    deadline: Rc<Cell<Option<Instant>>>,
    late: Rc<Cell<bool>>,
    /// The turns of loops and calls the script has made in the call it is in.
    turns: Rc<Cell<u32>>,
    // Last: the handles above are dropped while the VM still stands.
    lua: Lua,
}

impl Drop for Vm {
    fn drop(&mut self) {
        // The registered functions go before the VM they belong to, and so do those the
        // other mods could call.
        *self.context.callbacks.borrow_mut() = Callbacks::default();
        let (id, peers) = {
            let state = self.context.state.borrow();
            (state.id.clone(), state.peers.clone())
        };
        peers.leave(&id, &self.deadline);
    }
}

fn root_cause(error: &mlua::Error) -> &mlua::Error {
    match error {
        mlua::Error::CallbackError { cause, .. } | mlua::Error::WithContext { cause, .. } => {
            root_cause(cause)
        }
        other => other,
    }
}

impl Vm {
    /// Makes the VM, installs the API, closes the sandbox and runs the pack's entry script.
    pub fn load(
        pack: &Pack,
        state: Rc<RefCell<ModState>>,
        view: Rc<RefCell<HostView>>,
        limit: Duration,
    ) -> Result<Self, CallError> {
        Self::build(pack, state, view, limit).map_err(|error| CallError {
            failure: Failure::Script,
            message: format!("{error}"),
        })?
    }

    #[allow(clippy::type_complexity)]
    fn build(
        pack: &Pack,
        state: Rc<RefCell<ModState>>,
        view: Rc<RefCell<HostView>>,
        limit: Duration,
    ) -> mlua::Result<Result<Self, CallError>> {
        let libraries = StdLib::COROUTINE
            | StdLib::TABLE
            | StdLib::OS
            | StdLib::STRING
            | StdLib::UTF8
            | StdLib::BIT
            | StdLib::MATH
            | StdLib::BUFFER
            | StdLib::VECTOR;
        let lua = Lua::new_with(libraries, LuaOptions::new())?;
        lua.set_memory_limit(pack.manifest.memory_mib as usize * 1024 * 1024)?;
        let deadline = Rc::new(Cell::new(None::<Instant>));
        let late = Rc::new(Cell::new(false));
        let turns = Rc::new(Cell::new(0_u32));
        {
            let (deadline, late, turns) = (deadline.clone(), late.clone(), turns.clone());
            lua.set_interrupt(move |_| {
                // The clock is read on one interrupt in sixteen: they come at every call and
                // every turn of a loop. Once late, every one of them raises again, so a
                // script that catches the error cannot go on.
                let turn = turns.get().saturating_add(1);
                turns.set(turn);
                if !late.get()
                    && turn.is_multiple_of(16)
                    && let Some(deadline) = deadline.get()
                {
                    let now = Instant::now();
                    if now >= deadline && (turn >= BUSY_TURNS || now >= deadline + STALL_ALLOWANCE)
                    {
                        late.set(true);
                    }
                }
                // The host's limits are seconds long: a slow mod never meets them, and one
                // that is stuck would hold the game for good.
                if late.get() {
                    return Err(mlua::Error::runtime("the mod ran past its time limit"));
                }
                Ok(VmState::Continue)
            });
        }
        let context = Context {
            state,
            view,
            callbacks: Rc::default(),
            images: Rc::new(pack.images.clone()),
            sounds: Rc::new(pack.sounds.clone()),
            scripts: Rc::new(pack.scripts.clone()),
            target: Rc::new(Cell::new(Target::Hud)),
            terrain: Rc::default(),
        };
        let globals = lua.globals();
        for name in ["loadstring", "getfenv", "setfenv", "newproxy", "gcinfo"] {
            globals.raw_set(name, Value::Nil)?;
        }
        // `os` keeps the clock and the calendar; `collectgarbage` only counts.
        let os = lua.create_table()?;
        if let Some(original) = globals.raw_get::<Option<Table>>("os")? {
            for name in ["clock", "time", "date", "difftime"] {
                os.raw_set(name, original.raw_get::<Value>(name)?)?;
            }
        }
        os.set_readonly(true);
        globals.raw_set("os", os)?;
        globals.raw_set(
            "collectgarbage",
            lua.create_function(|lua, what: Option<String>| match what.as_deref() {
                None | Some("count") => Ok(lua.used_memory() as f64 / 1024.),
                Some(other) => Err(mlua::Error::runtime(format!(
                    "collectgarbage(\"{other}\") is not available to mods"
                ))),
            })?,
        )?;
        globals.raw_set(
            "require",
            require(&lua, &pack.manifest.id, context.scripts.clone())?,
        )?;
        let oxide = lua.create_table()?;
        core::install(&lua, &oxide, &context)?;
        storage::install(&lua, &oxide, &context)?;
        client::install(&lua, &oxide, &context)?;
        input::install(&lua, &oxide, &context)?;
        commands::install(&lua, &oxide, &context)?;
        player::install(&lua, &oxide, &context)?;
        chat::install(&lua, &oxide, &context)?;
        ui::install(&lua, &oxide, &context)?;
        assets::install(&lua, &oxide, &context)?;
        world::install(&lua, &oxide, &context)?;
        blocks::install(&lua, &oxide, &context)?;
        audio::install(&lua, &oxide, &context)?;
        weather::install(&lua, &oxide, &context)?;
        sky::install(&lua, &oxide, &context)?;
        fog::install(&lua, &oxide, &context)?;
        lod::install(&lua, &oxide)?;
        camera::install(&lua, &oxide, &context)?;
        inventory::install(&lua, &oxide, &context)?;
        anim::install(&lua, &oxide, &context)?;
        content::install(&lua, &oxide, &context)?;
        tiles::install(&lua, &oxide, &context)?;
        live::install(&lua, &oxide, &context)?;
        creatures::install(&lua, &oxide, &context)?;
        {
            let state = context.state.borrow();
            let clock = mods::Clock {
                lua: lua.weak(),
                deadline: deadline.clone(),
                late: late.clone(),
                turns: turns.clone(),
            };
            (state.peers).join(&state.id, &state.name, &state.version, clock);
        }
        mods::install(&lua, &oxide, &context)?;
        render::install(&lua, &oxide, &context)?;
        placed::install(&lua, &oxide, &context)?;
        ui::install_forms(&lua, &oxide)?;
        let canvas = ui::canvas(&lua, &context)?;
        let world_canvas = render::canvas(&lua, &context)?;
        oxide.for_each(|_: Value, value: Value| {
            if let Value::Table(namespace) = value {
                namespace.set_readonly(true);
            }
            Ok(())
        })?;
        oxide.set_readonly(true);
        globals.raw_set("oxide", oxide)?;
        globals.raw_set("print", core::print(&lua, &context)?)?;
        lua.sandbox(true)?;
        let mut vm = Self {
            context,
            module: None,
            canvas,
            world_canvas,
            deadline,
            late,
            turns,
            lua,
        };
        let entry: Function = vm.lua.globals().get("require")?;
        vm.deadline.set(Some(Instant::now() + limit));
        vm.late.set(false);
        vm.turns.set(0);
        let loaded = entry.call::<Value>(pack.manifest.entry.as_str());
        vm.deadline.set(None);
        Ok(match loaded {
            Ok(Value::Table(module)) => {
                vm.module = Some(module);
                Ok(vm)
            }
            // A script that only registers things as it runs returns nothing.
            Ok(_) => Ok(vm),
            Err(error) => Err(vm.describe(&error)),
        })
    }

    fn describe(&self, error: &mlua::Error) -> CallError {
        let failure = if self.late.get() {
            Failure::Time
        } else if matches!(root_cause(error), mlua::Error::MemoryError(_)) {
            Failure::Memory
        } else {
            Failure::Script
        };
        let mut message = error.to_string();
        if message.len() > 4000 {
            let mut end = 4000;
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
        }
        CallError { failure, message }
    }

    /// Calls `function` within the budget; the error, if it fails, is added to `errors`.
    fn call(
        &self,
        function: &Function,
        arguments: impl IntoLuaMulti,
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) {
        self.call_for::<()>(function, arguments, budget, errors);
    }

    /// `call`, for what the function returns: `None` if it failed or was skipped.
    fn call_for<R: FromLuaMulti>(
        &self,
        function: &Function,
        arguments: impl IntoLuaMulti,
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) -> Option<R> {
        if budget.left.is_zero() {
            budget.skipped += 1;
            return None;
        }
        let started = Instant::now();
        self.late.set(false);
        self.turns.set(0);
        self.deadline.set(Some(started + budget.per_call));
        #[cfg(test)]
        CALLS.with(|calls| calls.set(calls.get() + 1));
        let counting = mod_time::script(&self.context.state.borrow().id);
        let result = function.call::<R>(arguments);
        drop(counting);
        self.deadline.set(None);
        // A call that was kept waiting past its own limit is charged its limit, no more:
        // the wait was not the mods' doing, and the others' turns are not taken for it.
        budget.left = budget
            .left
            .saturating_sub(started.elapsed().min(budget.per_call));
        let value = match result {
            // A script may catch the error of its last call and return all the same; it was
            // stuck no less for that.
            Ok(_) if self.late.get() => {
                let error = mlua::Error::runtime("the mod ran past its time limit");
                errors.push(self.describe(&error));
                None
            }
            Ok(value) => Some(value),
            Err(error) => {
                errors.push(self.describe(&error));
                None
            }
        };
        self.late.set(false);
        value
    }

    fn module_function(&self, name: &str) -> Option<Function> {
        self.module
            .as_ref()?
            .get::<Option<Function>>(name)
            .ok()
            .flatten()
    }

    /// The entry script's `init`, if it has one.
    pub fn init(&self, budget: &mut Budget, errors: &mut Vec<CallError>) {
        if let Some(init) = self.module_function("init") {
            self.call(&init, (), budget, errors);
        }
    }

    /// The entry script's `shutdown`, told why: `disable`, `reload`, `fault` or `exit`.
    pub fn shutdown(&self, reason: &str, budget: &mut Budget, errors: &mut Vec<CallError>) {
        if let Some(shutdown) = self.module_function("shutdown") {
            self.call(&shutdown, reason, budget, errors);
        }
    }

    /// The id of the mod the VM runs.
    pub fn mod_id(&self) -> String {
        self.context.state.borrow().id.clone()
    }

    /// Whether anything of the mod's listens for this event.
    pub fn listens(&self, event: &str) -> bool {
        self.context
            .callbacks
            .borrow()
            .handlers
            .iter()
            .any(|(_, name, _)| *name == event)
    }

    /// Tells the mod what a guest in the player's world did. The guest stands in for the
    /// player meanwhile: the mod reads them and gives to them, and what it would do to this
    /// game alone (a screen, flight, an emote) is left undone.
    fn emit_for(
        &self,
        guest: i32,
        event: &crate::content::WorldEvent,
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) {
        use crate::modding::mod_live;
        let Some(actor) = mod_live::with(|world| world.act_as(Some(guest))).flatten() else {
            return;
        };
        let guests = mod_events::PlayerView {
            position: actor.position,
            yaw: actor.yaw,
            pitch: actor.pitch,
            on_ground: actor.on_ground,
            health: actor.health,
            dimension: actor.dimension,
            sneaking: actor.sneaking,
            ..Default::default()
        };
        let carried = mod_events::InventoryView {
            slots: actor.slots,
            selected: actor.selected,
            ..Default::default()
        };
        let own = {
            let mut view = self.context.view.borrow_mut();
            (
                std::mem::replace(&mut view.player, guests),
                std::mem::replace(&mut view.inventory, carried),
            )
        };
        let before = {
            let mut state = self.context.state.borrow_mut();
            state.for_guest = true;
            state.commands.len()
        };
        self.emit(&Event::World(event.clone()), budget, errors);
        {
            let mut state = self.context.state.borrow_mut();
            state.for_guest = false;
            let asked = state.commands.split_off(before);
            for command in asked {
                match command {
                    ModCommand::ChatPrint(line) => {
                        mod_live::with(|world| world.tell(line));
                    }
                    ModCommand::RenderMap(_) | ModCommand::Emit(..) | ModCommand::World(_) => {
                        state.commands.push(command);
                    }
                    _ => {}
                }
            }
        }
        let mut view = self.context.view.borrow_mut();
        (view.player, view.inventory) = own;
        drop(view);
        mod_live::with(|world| world.act_as(None));
    }

    pub fn emit(&self, event: &Event, budget: &mut Budget, errors: &mut Vec<CallError>) {
        if let Event::World(crate::content::WorldEvent::ByGuest { guest, event }) = event {
            return self.emit_for(*guest, event, budget, errors);
        }
        // Copied out first: a handler may add or remove handlers.
        let handlers: Vec<Function> = self
            .context
            .callbacks
            .borrow()
            .handlers
            .iter()
            .filter(|(_, name, _)| *name == event.name())
            .map(|(_, _, function)| function.clone())
            .collect();
        for handler in handlers {
            match event {
                Event::Tick | Event::Leave => self.call(&handler, (), budget, errors),
                Event::Frame(seconds) => self.call(&handler, *seconds, budget, errors),
                Event::Chat(text) => self.call(&handler, text.as_str(), budget, errors),
                Event::Join {
                    server,
                    singleplayer,
                } => {
                    let Ok(details) = self.lua.create_table() else {
                        continue;
                    };
                    let _ = details.raw_set("singleplayer", *singleplayer);
                    if !singleplayer {
                        let _ = details.raw_set("server", server.as_str());
                    }
                    self.call(&handler, details, budget, errors);
                }
                Event::Respawn => self.call(&handler, (), budget, errors),
                Event::Dimension(dimension) => self.call(&handler, *dimension, budget, errors),
                Event::Resize(width, height) => {
                    self.call(&handler, (*width, *height), budget, errors);
                }
                Event::ChunkLoaded(x, z) | Event::ChunkUnloaded(x, z) => {
                    self.call(&handler, (*x, *z), budget, errors);
                }
                Event::BlockChanged { at, now, before } => {
                    let [x, y, z] = *at;
                    self.call(
                        &handler,
                        (x, y, z, now.0, now.1, before.0, before.1),
                        budget,
                        errors,
                    );
                }
                Event::EntityAdded(entity) => {
                    if let Ok(row) = world::entity_row(&self.lua, entity) {
                        self.call(&handler, row, budget, errors);
                    }
                }
                Event::EntityRemoved(id) => self.call(&handler, *id, budget, errors),
                Event::EmoteStarted(id) | Event::EmoteEnded(id) => {
                    self.call(&handler, id.as_str(), budget, errors);
                }
                Event::World(event) => {
                    use crate::content::WorldEvent;
                    let held = |item: Option<crate::inventory::ItemStack>| {
                        item.and_then(|item| inventory::stack(&self.lua, item).ok())
                    };
                    match event.clone() {
                        WorldEvent::Ticked { at, block } => {
                            let [x, y, z] = at;
                            self.call(&handler, (x, y, z, block.0, block.1), budget, errors);
                        }
                        WorldEvent::Broken { at, block, tool } => {
                            let [x, y, z] = at;
                            self.call(&handler, (x, y, z, block.0, block.1, tool), budget, errors);
                        }
                        WorldEvent::Used {
                            at,
                            face,
                            block,
                            item,
                        } => {
                            let [x, y, z] = at;
                            self.call(
                                &handler,
                                (x, y, z, block.0, block.1, face, held(item)),
                                budget,
                                errors,
                            );
                        }
                        WorldEvent::Placed {
                            at,
                            block,
                            face,
                            item,
                            yaw,
                            pitch,
                        } => {
                            let [x, y, z] = at;
                            self.call(
                                &handler,
                                (
                                    x,
                                    y,
                                    z,
                                    block.0,
                                    block.1,
                                    face,
                                    held(Some(item)),
                                    yaw,
                                    pitch,
                                ),
                                budget,
                                errors,
                            );
                        }
                        WorldEvent::ItemUsed { item, on } => {
                            let place = on.map(|(at, face)| (at[0], at[1], at[2], face));
                            let (x, y, z, face) = match place {
                                Some((x, y, z, face)) => (Some(x), Some(y), Some(z), Some(face)),
                                None => (None, None, None, None),
                            };
                            self.call(&handler, (held(Some(item)), x, y, z, face), budget, errors);
                        }
                        WorldEvent::Arrived { dimension, at } => {
                            self.call(&handler, (dimension, at[0], at[1], at[2]), budget, errors);
                        }
                        WorldEvent::WorldTick { time } => {
                            self.call(&handler, time, budget, errors);
                        }
                        WorldEvent::ChunkGenerated {
                            chunk,
                            dimension,
                            seed,
                        } => {
                            self.call(
                                &handler,
                                (chunk.0, chunk.1, dimension, seed),
                                budget,
                                errors,
                            );
                        }
                        WorldEvent::TileLoaded {
                            at, block, data, ..
                        }
                        | WorldEvent::TileRemoved {
                            at, block, data, ..
                        } => {
                            let [x, y, z] = at;
                            if let Ok(data) = convert::from_json(&self.lua, &data) {
                                self.call(
                                    &handler,
                                    (x, y, z, data, block.0, block.1),
                                    budget,
                                    errors,
                                );
                            }
                        }
                        // `emit_for` has taken it apart.
                        WorldEvent::ByGuest { .. } => {}
                        WorldEvent::TileUnloaded { at, .. } => {
                            let [x, y, z] = at;
                            self.call(&handler, (x, y, z), budget, errors);
                        }
                        WorldEvent::EntityHurt {
                            id,
                            name,
                            amount,
                            by,
                            health,
                            ..
                        } => {
                            let by = creatures::attacker(&self.lua, by);
                            self.call(&handler, (id, name, amount, by, health), budget, errors);
                        }
                        WorldEvent::EntityAttacked {
                            id,
                            name,
                            amount,
                            by,
                            from,
                            ..
                        } => {
                            let by = creatures::attacker(&self.lua, by);
                            let [x, y, z] = match from {
                                Some([x, y, z]) => [Some(x), Some(y), Some(z)],
                                None => [None; 3],
                            };
                            self.call(&handler, (id, name, amount, by, x, y, z), budget, errors);
                        }
                        WorldEvent::EntityDied {
                            id,
                            name,
                            at,
                            by,
                            data,
                            shown,
                            ..
                        } => {
                            let by = creatures::attacker(&self.lua, by);
                            let data = data
                                .and_then(|data| convert::from_json(&self.lua, &data).ok())
                                .unwrap_or(mlua::Value::Nil);
                            let [x, y, z] = at;
                            self.call(
                                &handler,
                                (id, name, x, y, z, by, data, shown.to_vec()),
                                budget,
                                errors,
                            );
                        }
                        WorldEvent::EntityUsed { id, name, item, .. } => {
                            self.call(&handler, (id, name, held(item)), budget, errors);
                        }
                        WorldEvent::PlayerHurt { amount, by, health } => {
                            self.call(&handler, (amount, by, health), budget, errors);
                        }
                        WorldEvent::PlayerAttack {
                            id,
                            name,
                            item,
                            health,
                        } => {
                            self.call(&handler, (id, name, held(item), health), budget, errors);
                        }
                    }
                }
                // Each handler has a copy of its own.
                Event::Message { data, .. } => {
                    if let Ok(data) = convert::from_json(&self.lua, data) {
                        self.call(&handler, data, budget, errors);
                    }
                }
            }
        }
    }

    /// Runs the timers that have come due.
    pub fn run_timers(&self, now: f64, budget: &mut Budget, errors: &mut Vec<CallError>) {
        let due: Vec<Function> = {
            let mut callbacks = self.context.callbacks.borrow_mut();
            let mut due = Vec::new();
            callbacks.timers.retain_mut(|timer| {
                if timer.due > now {
                    return true;
                }
                due.push(timer.function.clone());
                match timer.every {
                    // A repeating timer runs once however late it is, then keeps its beat.
                    Some(every) => {
                        timer.due = (timer.due + every).max(now);
                        true
                    }
                    None => false,
                }
            });
            due
        };
        for function in due {
            self.call(&function, (), budget, errors);
        }
    }

    /// Tells the mod of the display ticks Beta gave the blocks it listens for: each is a
    /// place, the block there and its metadata.
    pub fn display_ticks(
        &self,
        hits: &[(glam::IVec3, u8, u8)],
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) {
        // Copied out first: a handler may add handlers.
        let listeners: Vec<(Vec<u8>, Function)> = self.context.callbacks.borrow().display.clone();
        if listeners.is_empty() {
            return;
        }
        for (at, id, metadata) in hits {
            for (ids, handler) in &listeners {
                if ids.contains(id) {
                    self.call(handler, (at.x, at.y, at.z, *id, *metadata), budget, errors);
                }
            }
        }
    }

    pub fn has_timers(&self) -> bool {
        !self.context.callbacks.borrow().timers.is_empty()
    }

    /// Whether one of the mod's timers is due at `now`.
    pub fn timer_due(&self, now: f64) -> bool {
        (self.context.callbacks.borrow().timers.iter()).any(|timer| timer.due <= now)
    }

    /// The function bound to the mod's key `id`.
    pub fn binding_pressed(&self, id: &str, budget: &mut Budget, errors: &mut Vec<CallError>) {
        let function = self
            .context
            .callbacks
            .borrow()
            .bindings
            .iter()
            .find(|(binding, _)| binding == id)
            .map(|(_, function)| function.clone());
        if let Some(function) = function {
            self.call(&function, (), budget, errors);
        }
    }

    /// The mod's chat commands, each its name and what it does.
    pub fn commands(&self) -> Vec<(String, String)> {
        self.context
            .callbacks
            .borrow()
            .chat_commands
            .iter()
            .map(|(name, help, _)| (name.clone(), help.clone()))
            .collect()
    }

    /// Runs the mod's command `name` with the words typed after it and the whole line.
    pub fn command_typed(
        &self,
        name: &str,
        arguments: Vec<String>,
        line: &str,
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) {
        let function = self
            .context
            .callbacks
            .borrow()
            .chat_commands
            .iter()
            .find(|(command, _, _)| command == name)
            .map(|(_, _, function)| function.clone());
        if let Some(function) = function {
            self.call(&function, (arguments, line.to_owned()), budget, errors);
        }
    }

    pub fn draws(&self) -> bool {
        !self.context.callbacks.borrow().hud.is_empty()
    }

    pub fn draws_world(&self) -> bool {
        !self.context.callbacks.borrow().world.is_empty()
    }

    /// Runs the mod's layers in the world, which fill its world list.
    pub fn draw_world(&self, budget: &mut Budget, errors: &mut Vec<CallError>) {
        let layers: Vec<Function> = self
            .context
            .callbacks
            .borrow()
            .world
            .iter()
            .map(|(_, function)| function.clone())
            .collect();
        for layer in layers {
            self.call(&layer, &self.world_canvas, budget, errors);
        }
    }

    /// What the mod has standing in the world, for this frame. The script is not called.
    pub fn show_things(&self) {
        let _counting = mod_time::stage(mod_time::Stage::Things);
        let mut state = self.context.state.borrow_mut();
        let state = &mut *state;
        let view = self.context.view.borrow();
        state.things.look(&view, state.world_draw.eye());
        state.things.list(view.now, &mut state.world_draw);
        state.reads_world |= state.things.reads_world();
    }

    /// Runs the mod's HUD layers, which fill its draw list.
    pub fn draw_hud(&self, budget: &mut Budget, errors: &mut Vec<CallError>) {
        let layers: Vec<Function> = self
            .context
            .callbacks
            .borrow()
            .hud
            .iter()
            .map(|(_, function)| function.clone())
            .collect();
        if layers.is_empty() {
            return;
        }
        self.size_canvas();
        self.context.target.set(Target::Hud);
        for layer in layers {
            self.call(&layer, &self.canvas, budget, errors);
        }
    }

    fn size_canvas(&self) {
        let (width, height) = self.context.view.borrow().gui;
        let _ = self.canvas.raw_set("width", width);
        let _ = self.canvas.raw_set("height", height);
    }

    /// One of the open screen's functions.
    fn screen_function(&self, pick: impl Fn(&Screen) -> &Option<Function>) -> Option<Function> {
        self.context
            .callbacks
            .borrow()
            .screen
            .as_ref()
            .and_then(|screen| pick(screen).clone())
    }

    /// Runs the open screen's `draw`, which fills the mod's screen list. It is given the
    /// canvas and the pointer.
    pub fn draw_screen(&self, budget: &mut Budget, errors: &mut Vec<CallError>) {
        let Some(draw) = self.screen_function(|screen| &screen.draw) else {
            return;
        };
        self.size_canvas();
        let (x, y) = self.context.view.borrow().cursor;
        self.context.target.set(Target::Screen);
        self.call(&draw, (&self.canvas, x, y), budget, errors);
        self.context.target.set(Target::Hud);
    }

    /// Tells the open screen of the pointer, at `x`, `y` in GUI units.
    pub fn screen_pointer(
        &self,
        pointer: Pointer,
        (x, y): (f32, f32),
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) {
        match pointer {
            Pointer::Pressed(button) => {
                if let Some(function) = self.screen_function(|screen| &screen.mouse_pressed) {
                    self.call(&function, (x, y, button), budget, errors);
                }
            }
            Pointer::Released(button) => {
                if let Some(function) = self.screen_function(|screen| &screen.mouse_released) {
                    self.call(&function, (x, y, button), budget, errors);
                }
            }
            Pointer::Scrolled(notches) => {
                if let Some(function) = self.screen_function(|screen| &screen.mouse_scrolled) {
                    self.call(&function, (x, y, notches), budget, errors);
                }
            }
        }
    }

    /// Tells the open screen of a key, by Beta's name, the text it typed and whether Shift
    /// is held. True if the screen says it took the key.
    pub fn screen_key(
        &self,
        key: &str,
        text: Option<&str>,
        shift: bool,
        budget: &mut Budget,
        errors: &mut Vec<CallError>,
    ) -> bool {
        let Some(function) = self.screen_function(|screen| &screen.key_pressed) else {
            return false;
        };
        matches!(
            self.call_for::<Value>(&function, (key, text, shift), budget, errors),
            Some(Value::Boolean(true))
        )
    }

    /// The host closed the mod's screen, and why: `escape`, `game` or `replaced`. The
    /// screen's `closed` may open another.
    pub fn screen_closed(&self, reason: &str, budget: &mut Budget, errors: &mut Vec<CallError>) {
        let closed = self
            .context
            .callbacks
            .borrow_mut()
            .screen
            .take()
            .and_then(|screen| screen.closed);
        self.context.state.borrow_mut().screen = false;
        if let Some(closed) = closed {
            self.call(&closed, reason, budget, errors);
        }
    }

    /// The bytes the VM holds.
    pub fn memory(&self) -> usize {
        self.lua.used_memory()
    }
}

/// `require` for one pack: a module is a script under the pack's `scripts/` folder, named by
/// its path from there without the extension. Nothing outside the pack can be named.
fn require(lua: &Lua, id: &str, scripts: Rc<BTreeMap<String, String>>) -> mlua::Result<Function> {
    let loaded = lua.create_table()?;
    let loading = Rc::new(RefCell::new(Vec::<String>::new()));
    let id = id.to_owned();
    lua.create_function(move |lua, name: String| {
        let module = name.strip_prefix("./").unwrap_or(&name);
        let module = module
            .strip_suffix(".luau")
            .or_else(|| module.strip_suffix(".lua"))
            .unwrap_or(module);
        let inside = !module.is_empty()
            && !module.contains(['\\', ':', '@', '\0'])
            && module
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if !inside {
            return Err(mlua::Error::runtime(format!(
                "require(\"{name}\"): a mod can only require its own scripts, by their path under scripts/"
            )));
        }
        let cached: Value = loaded.raw_get(module)?;
        if !cached.is_nil() {
            return Ok(cached);
        }
        let Some(source) = scripts.get(module) else {
            return Err(mlua::Error::runtime(format!(
                "require(\"{name}\"): the pack has no scripts/{module}.luau"
            )));
        };
        if loading.borrow().iter().any(|other| other == module) {
            return Err(mlua::Error::runtime(format!(
                "require(\"{name}\"): scripts/{module}.luau requires itself"
            )));
        }
        loading.borrow_mut().push(module.to_owned());
        // Text only: a compiled chunk is never loaded.
        let result = lua
            .load(source.as_str())
            .set_name(format!("@{id}/scripts/{module}.luau"))
            .set_mode(ChunkMode::Text)
            .eval::<Value>();
        loading.borrow_mut().pop();
        let value = match result? {
            Value::Nil => Value::Boolean(true),
            value => value,
        };
        loaded.raw_set(module, &value)?;
        Ok(value)
    })
}

#[cfg(test)]
mod tests;
