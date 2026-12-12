//! A mod's Luau VM and the `oxide` API installed in it. Every `mlua` type in the client is
//! in this module and its children: the host sees a `Vm` that takes and gives plain data.
//!
//! The sandbox: the VM is made with no `io`, `package` or `debug` library; `loadstring`,
//! `getfenv` and `setfenv` are removed; `require` sees only the pack's own scripts; only
//! source text is ever compiled; and Luau's sandbox mode makes every library read-only. The
//! API holds no file, network or process access at all, so there is nothing to reach.

mod chat;
mod client;
mod convert;
mod core;
mod input;
mod player;
pub mod registry;
mod storage;
mod ui;

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{
    Function, IntoLuaMulti, Lua, LuaOptions, StdLib, Table, Value, VmState, chunk::ChunkMode,
};

use super::{
    mod_events::{Event, HostView, ModState},
    mod_pack::Pack,
};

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
    handlers: Vec<(u32, &'static str, Function)>,
    timers: Vec<Timer>,
    bindings: Vec<(String, Function)>,
    hud: Vec<(String, Function)>,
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
}

pub struct Vm {
    context: Context,
    /// The table the entry script returned: `init` and `shutdown`.
    module: Option<Table>,
    /// The `d` a draw callback is given.
    canvas: Table,
    deadline: Rc<Cell<Option<Instant>>>,
    late: Rc<Cell<bool>>,
    // Last: the handles above are dropped while the VM still stands.
    lua: Lua,
}

impl Drop for Vm {
    fn drop(&mut self) {
        // The registered functions go before the VM they belong to.
        *self.context.callbacks.borrow_mut() = Callbacks::default();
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
        {
            let (deadline, late) = (deadline.clone(), late.clone());
            let calls = Cell::new(0_u32);
            lua.set_interrupt(move |_| {
                // The clock is read on one interrupt in sixteen: they come at every call and
                // every turn of a loop. Once late, every one of them raises again, so a
                // script that catches the error cannot go on.
                calls.set(calls.get().wrapping_add(1));
                if !late.get()
                    && calls.get().is_multiple_of(16)
                    && deadline.get().is_some_and(|d| Instant::now() >= d)
                {
                    late.set(true);
                }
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
        let scripts: Rc<BTreeMap<String, String>> = Rc::new(pack.scripts.clone());
        globals.raw_set(
            "require",
            require(&lua, &pack.manifest.id, scripts.clone())?,
        )?;
        let oxide = lua.create_table()?;
        core::install(&lua, &oxide, &context)?;
        storage::install(&lua, &oxide, &context)?;
        client::install(&lua, &oxide, &context)?;
        input::install(&lua, &oxide, &context)?;
        player::install(&lua, &oxide, &context)?;
        chat::install(&lua, &oxide, &context)?;
        ui::install(&lua, &oxide, &context)?;
        let canvas = ui::canvas(&lua, &context)?;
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
            deadline,
            late,
            lua,
        };
        let entry: Function = vm.lua.globals().get("require")?;
        vm.deadline.set(Some(Instant::now() + limit));
        vm.late.set(false);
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
        if budget.left.is_zero() {
            budget.skipped += 1;
            return;
        }
        let started = Instant::now();
        self.late.set(false);
        self.deadline.set(Some(started + budget.per_call));
        let result = function.call::<()>(arguments);
        self.deadline.set(None);
        budget.left = budget.left.saturating_sub(started.elapsed());
        if let Err(error) = result {
            errors.push(self.describe(&error));
        }
        self.late.set(false);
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

    /// Whether anything of the mod's listens for this event.
    pub fn listens(&self, event: &str) -> bool {
        self.context
            .callbacks
            .borrow()
            .handlers
            .iter()
            .any(|(_, name, _)| *name == event)
    }

    pub fn emit(&self, event: &Event, budget: &mut Budget, errors: &mut Vec<CallError>) {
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

    pub fn has_timers(&self) -> bool {
        !self.context.callbacks.borrow().timers.is_empty()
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

    pub fn draws(&self) -> bool {
        !self.context.callbacks.borrow().hud.is_empty()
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
        let (width, height) = self.context.view.borrow().gui;
        let _ = self.canvas.raw_set("width", width);
        let _ = self.canvas.raw_set("height", height);
        for layer in layers {
            self.call(&layer, &self.canvas, budget, errors);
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
