//! `oxide.mods`: the other mods that are running, and what they let each other call. Each mod
//! keeps its own VM: what passes between two is copied as plain data, and a call runs in the
//! other mod's VM within a limit of its own. Every mod may offer functions and call those
//! offered; none is told apart from another.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

use mlua::{Function, Lua, MultiValue, Table, Value, Variadic, WeakLua};

use super::{Context, convert};
use crate::modding::mod_events::MAX_EXPORTS;

/// A call's own time in the mod it goes to; it counts against the caller's as well. It is
/// less than a callback's (`mod_host::CALL_LIMIT`), so that a mod that is stuck in another's
/// call is stopped before the one that called it runs out of its own.
const PEER_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });
const MAX_ARGUMENTS: usize = 16;

/// The clock a VM's interrupt reads: when the call it is in must end, whether it has run
/// past that, and the turns it has made.
#[derive(Clone)]
pub(super) struct Clock {
    /// The VM itself, which nothing here keeps standing.
    pub lua: WeakLua,
    pub deadline: Rc<Cell<Option<Instant>>>,
    pub late: Rc<Cell<bool>>,
    pub turns: Rc<Cell<u32>>,
}

struct Peer {
    name: String,
    version: String,
    exports: BTreeMap<String, Function>,
    clock: Clock,
    /// It is waiting for another mod to answer a call of its own.
    waiting: Rc<Cell<bool>>,
    /// It ran past its limit in another mod's call: it is called no more, and the host is to
    /// stop it.
    stuck: Rc<Cell<bool>>,
}

/// The running mods by id, as each of them reaches the others.
#[derive(Clone, Default)]
pub struct Peers(Rc<RefCell<BTreeMap<String, Peer>>>);

impl std::fmt::Debug for Peers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_set()
            .entries(self.0.borrow().keys())
            .finish()
    }
}

impl Peers {
    pub(super) fn join(&self, id: &str, name: &str, version: &str, clock: Clock) {
        self.0.borrow_mut().insert(
            id.to_owned(),
            Peer {
                name: name.to_owned(),
                version: version.to_owned(),
                exports: BTreeMap::new(),
                clock,
                waiting: Rc::default(),
                stuck: Rc::default(),
            },
        );
    }

    /// The mods that ran past their limit in another's call, for the host to stop.
    pub fn stuck(&self) -> Vec<String> {
        let peers = self.0.borrow();
        let stuck = peers.iter().filter(|(_, peer)| peer.stuck.get());
        stuck.map(|(id, _)| id.clone()).collect()
    }

    /// The mod stopped: its functions go while its VM still stands. `deadline` is its VM's
    /// own, so that a mod loaded again under the same id is not taken for the old one.
    pub(super) fn leave(&self, id: &str, deadline: &Rc<Cell<Option<Instant>>>) {
        let mut peers = self.0.borrow_mut();
        if peers
            .get(id)
            .is_some_and(|peer| Rc::ptr_eq(&peer.clock.deadline, deadline))
        {
            let gone = peers.remove(id);
            drop(peers);
            drop(gone);
        }
    }
}

fn word(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let mods = lua.create_table()?;
    let (id, peers) = {
        let state = context.state.borrow();
        (state.id.clone(), state.peers.clone())
    };
    let running = peers.clone();
    mods.raw_set(
        "list",
        lua.create_function(move |lua, ()| {
            let list = lua.create_table()?;
            for (id, peer) in running.0.borrow().iter() {
                let row = lua.create_table()?;
                row.raw_set("id", id.as_str())?;
                row.raw_set("name", peer.name.as_str())?;
                row.raw_set("version", peer.version.as_str())?;
                list.raw_push(row)?;
            }
            Ok(list)
        })?,
    )?;
    let (own, offering) = (id.clone(), peers.clone());
    mods.raw_set(
        "export",
        lua.create_function(move |_, (name, function): (String, Option<Function>)| {
            if !word(&name) {
                return Err(mlua::Error::runtime(
                    "a function is offered under a name of 1 to 64 letters, digits, _, - and dots",
                ));
            }
            let mut peers = offering.0.borrow_mut();
            let Some(peer) = peers.get_mut(&own) else {
                return Ok(());
            };
            match function {
                Some(_)
                    if peer.exports.len() >= MAX_EXPORTS && !peer.exports.contains_key(&name) =>
                {
                    return Err(mlua::Error::runtime(format!(
                        "a mod offers at most {MAX_EXPORTS} functions"
                    )));
                }
                Some(function) => peer.exports.insert(name, function),
                None => peer.exports.remove(&name),
            };
            Ok(())
        })?,
    )?;
    mods.raw_set(
        "call",
        lua.create_function(
            move |lua, (other, name, arguments): (String, String, Variadic<Value>)| {
                if arguments.len() > MAX_ARGUMENTS {
                    return Err(mlua::Error::runtime(format!(
                        "a call takes at most {MAX_ARGUMENTS} values"
                    )));
                }
                let arguments = arguments
                    .iter()
                    .map(convert::to_json)
                    .collect::<mlua::Result<Vec<_>>>()?;
                // Nothing stays borrowed while the other mod runs: it may call a third.
                let (function, clock, caller, stuck) = {
                    let peers = peers.0.borrow();
                    let Some(peer) = peers.get(&other) else {
                        return Err(mlua::Error::runtime(format!(
                            "no mod \"{other}\" is running"
                        )));
                    };
                    if other == id || peer.waiting.get() {
                        return Err(mlua::Error::runtime(format!(
                            "{other} is in the middle of this call and cannot be called from it"
                        )));
                    }
                    if peer.stuck.get() {
                        return Err(mlua::Error::runtime(format!("{other} has stopped")));
                    }
                    let Some(function) = peer.exports.get(&name) else {
                        return Err(mlua::Error::runtime(format!(
                            "{other} offers no function \"{name}\""
                        )));
                    };
                    (
                        function.clone(),
                        peer.clock.clone(),
                        peers.get(&id).map(|own| own.waiting.clone()),
                        peer.stuck.clone(),
                    )
                };
                let answer = run(&function, &clock, caller.as_deref(), &stuck, &arguments);
                let answer = answer
                    .map_err(|error| mlua::Error::runtime(format!("{other}.{name}: {error}")))?;
                answer
                    .iter()
                    .map(|value| convert::from_json(lua, value))
                    .collect::<mlua::Result<MultiValue>>()
            },
        )?,
    )?;
    oxide.raw_set("mods", mods)
}

/// Runs another mod's function in its own VM, on its own clock, and brings back what it
/// returns as plain data.
fn run(
    function: &Function,
    clock: &Clock,
    caller: Option<&Cell<bool>>,
    stuck: &Cell<bool>,
    arguments: &[serde_json::Value],
) -> mlua::Result<Vec<serde_json::Value>> {
    let theirs = clock
        .lua
        .try_upgrade()
        .ok_or_else(|| mlua::Error::runtime("it has stopped"))?;
    let arguments = arguments
        .iter()
        .map(|value| convert::from_json(&theirs, value))
        .collect::<mlua::Result<MultiValue>>()?;
    if let Some(caller) = caller {
        caller.set(true);
    }
    clock.late.set(false);
    clock.turns.set(0);
    clock.deadline.set(Some(Instant::now() + PEER_LIMIT));
    let answer = function.call::<MultiValue>(arguments);
    clock.deadline.set(None);
    stuck.set(clock.late.replace(false));
    if let Some(caller) = caller {
        caller.set(false);
    }
    answer?
        .iter()
        .take(MAX_ARGUMENTS)
        .map(convert::to_json)
        .collect()
}
