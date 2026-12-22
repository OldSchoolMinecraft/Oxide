//! Mods and playing together. What a world is made of (its blocks, items, dimensions) must be
//! the same on both sides, so whoever hosts a world hands their mods of that kind to those who
//! join, and those run them for as long as the visit lasts. The player's own mods that would
//! change what the world is made of stand aside until then; the rest stay as they are.

use super::*;

/// A visit takes this many mods, and lets their VMs ask for this much memory together.
pub const MAX_SESSION_PACKS: usize = 64;
const MAX_SESSION_MEMORY_MIB: u32 = 1024;

const VISITING: &str = "Mods can be changed again after leaving this world.";

/// The mods of the world being visited, and what they put aside.
pub(super) struct Visit {
    /// The folder under `mods/data` where the visited world's mods keep what they store.
    scope: String,
    aside: Vec<Slot>,
}

impl Visit {
    pub(super) fn scope(&self) -> &str {
        &self.scope
    }
}

impl ModHost {
    /// Why the mods running must stay as they are, if they must.
    pub(super) fn fixed(&self) -> Option<&'static str> {
        self.session.as_ref().map(|_| VISITING).or(self.frozen)
    }

    /// Holds the mods as they are while others play in this world with the same ones, or
    /// (`None`) lets them change again.
    pub fn freeze(&mut self, why: Option<&'static str>) {
        self.frozen = why;
    }

    /// The running mods that everybody in this player's world must run as well: those that
    /// add to what it is made of, those that say they go with their world (`"scope":
    /// "server"`), and what these depend on. In the order they start.
    pub fn shared(&self) -> Vec<Pack> {
        let running: Vec<&Slot> = self.slots.iter().filter(|slot| slot.vm.is_some()).collect();
        let mut wanted: std::collections::BTreeSet<&str> = running
            .iter()
            .filter(|slot| {
                !slot.state.borrow().content.is_empty()
                    || (slot.pack.as_ref()).is_some_and(|pack| pack.manifest.server_scope)
            })
            .map(|slot| slot.id.as_str())
            .collect();
        // A mod starts after what it depends on, so one pass back finds them all.
        for slot in running.iter().rev() {
            if wanted.contains(slot.id.as_str())
                && let Some(pack) = &slot.pack
            {
                wanted.extend(pack.manifest.depends.iter().map(|(id, _)| id.as_str()));
            }
        }
        running
            .iter()
            .filter(|slot| wanted.contains(slot.id.as_str()))
            .filter_map(|slot| slot.pack.clone())
            .collect()
    }

    /// Runs `packs`, the mods of a world about to be joined, in place of the player's own
    /// that cannot run beside them. `scope` names that world's host: a word for a folder.
    /// All of them run or none do; the error says which would not and why.
    pub fn begin_session(&mut self, scope: &str, packs: Vec<Pack>) -> Result<(), String> {
        if !scope.bytes().all(|b| b.is_ascii_alphanumeric()) || scope.is_empty() {
            return Err("The world's host has no usable name.".into());
        }
        self.end_session();
        if !self.active {
            return if packs.is_empty() {
                Ok(())
            } else {
                Err("This world needs mods, and mods are off in this run of the game.".into())
            };
        }
        if packs.len() > MAX_SESSION_PACKS {
            return Err(format!(
                "This world has more than {MAX_SESSION_PACKS} mods to share."
            ));
        }
        let memory: u32 = packs.iter().map(|pack| pack.manifest.memory_mib).sum();
        if memory > MAX_SESSION_MEMORY_MIB {
            return Err(format!(
                "This world's mods ask for {memory} MiB of memory; {MAX_SESSION_MEMORY_MIB} is the most."
            ));
        }
        let started = self.guard(Err("The mods could not be started.".to_owned()), |host| {
            host.set_aside(scope, &packs);
            host.slots.extend(packs.into_iter().map(|pack| {
                let path = PathBuf::from(&pack.manifest.id);
                Self::slot(&path, Source::Session, Ok(pack))
            }));
            host.arrange();
            for index in 0..host.slots.len() {
                if host.slots[index].source == Source::Session {
                    host.start(index);
                }
            }
            let failed: Vec<String> = host
                .slots
                .iter()
                .filter(|slot| slot.source == Source::Session && slot.vm.is_none())
                .map(|slot| match &slot.status {
                    Status::Faulted(why) | Status::Rejected(why) => format!("{}: {why}", slot.name),
                    _ => slot.name.clone(),
                })
                .collect();
            if failed.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "A mod this world needs does not run here. {}",
                    failed.join("; ")
                ))
            }
        });
        if started.is_err() {
            self.end_session();
        }
        started
    }

    /// Moves out of the way what cannot run beside `packs`: the player's own mods with the
    /// same ids, those that conflict, those that add to what a world is made of, and those
    /// that depend on any of these and will not find it among `packs`.
    fn set_aside(&mut self, scope: &str, packs: &[Pack]) {
        let sent = |id: &str| packs.iter().any(|pack| pack.manifest.id == id);
        let mut out = vec![false; self.slots.len()];
        for (index, slot) in self.slots.iter().enumerate() {
            let conflicts = slot.pack.as_ref().is_some_and(|own| {
                own.manifest.conflicts.iter().any(|id| sent(id))
                    || packs
                        .iter()
                        .any(|pack| pack.manifest.conflicts.contains(&slot.id))
            });
            out[index] = sent(&slot.id) || conflicts || !slot.state.borrow().content.is_empty();
        }
        // The slots are in the order they start, dependencies first.
        for index in 0..self.slots.len() {
            let Some(pack) = self.slots[index].pack.as_ref().filter(|_| !out[index]) else {
                continue;
            };
            out[index] = pack.manifest.depends.iter().any(|(id, range)| {
                match packs.iter().find(|pack| pack.manifest.id == *id) {
                    Some(sent) => !range.contains(sent.manifest.version),
                    None => (self.slots.iter().zip(&out)).any(|(slot, out)| *out && slot.id == *id),
                }
            });
        }
        let mut aside = Vec::new();
        for index in (0..self.slots.len()).rev() {
            if out[index] {
                if self.slots[index].vm.is_some() {
                    let status = self.slots[index].status.clone();
                    self.stop(index, Some("disable"), status);
                }
                aside.push(self.slots.remove(index));
            }
        }
        self.session = Some(Visit {
            scope: scope.to_owned(),
            aside,
        });
    }

    /// The visit is over: its mods stop and are forgotten, and the player's own come back.
    /// Nothing happens if there was none.
    pub fn end_session(&mut self) {
        if self.session.is_none() {
            return;
        }
        self.guard((), |host| {
            for index in (0..host.slots.len()).rev() {
                if host.slots[index].source == Source::Session {
                    if host.slots[index].vm.is_some() {
                        // While the visit is still there, so what it stores goes to its place.
                        let status = host.slots[index].status.clone();
                        host.stop(index, Some("disable"), status);
                    }
                    host.slots.remove(index);
                }
            }
            let Some(visit) = host.session.take() else {
                return;
            };
            host.slots.extend(visit.aside);
            host.arrange();
            for index in 0..host.slots.len() {
                if host.slots[index].status == Status::Enabled && host.slots[index].vm.is_none() {
                    host.start(index);
                }
            }
        });
        self.session = None;
    }
}

#[cfg(test)]
mod tests;
