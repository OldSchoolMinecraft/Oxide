//! `oxide.input`: keys of the mod's own that the player can rebind, and whether a control is
//! held. A mod is told of its own keys and nothing else: it has no stream of every key.

use mlua::{Function, Lua, Table};

use super::Context;
use crate::modding::mod_events::{Binding, CONTROLS, MAX_BINDINGS};

fn valid_binding_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let input = lua.create_table()?;
    let bound = context.clone();
    input.raw_set(
        "bind",
        lua.create_function(move |_, (spec, function): (Table, Function)| {
            let id: String = spec.get("id")?;
            if !valid_binding_id(&id) {
                return Err(mlua::Error::runtime(format!(
                    "a binding's id is 1 to 32 of a-z, 0-9, _ and -; \"{id}\" is not"
                )));
            }
            let name: String = spec
                .get::<Option<String>>("name")?
                .unwrap_or_else(|| id.clone());
            let name: String = name.chars().filter(|c| !c.is_control()).take(48).collect();
            let default = match spec.get::<Option<String>>("default")? {
                None => None,
                Some(key) => Some(crate::key_names::from_name(&key).ok_or_else(|| {
                    mlua::Error::runtime(format!(
                        "there is no key \"{key}\"; keys go by Beta's names, such as R, LCONTROL or F6"
                    ))
                })?),
            };
            let mut state = bound.state.borrow_mut();
            let mut callbacks = bound.callbacks.borrow_mut();
            if let Some(binding) = state.bindings.iter_mut().find(|b| b.id == id) {
                // Bound again, as a reloaded script does: the key it has stays.
                binding.name = name;
                binding.default = default;
                callbacks.bindings.retain(|(other, _)| *other != id);
            } else {
                if state.bindings.len() >= MAX_BINDINGS {
                    return Err(mlua::Error::runtime(format!(
                        "a mod has at most {MAX_BINDINGS} bindings"
                    )));
                }
                state.bindings.push(Binding {
                    id: id.clone(),
                    name,
                    default,
                    key: None,
                    pending: true,
                });
            }
            callbacks.bindings.push((id, function));
            Ok(())
        })?,
    )?;
    let held = context.clone();
    input.raw_set(
        "is_down",
        lua.create_function(move |_, name: String| {
            let view = held.view.borrow();
            if let Some(control) = CONTROLS.iter().position(|control| *control == name) {
                return Ok(view.controls[control]);
            }
            let state = held.state.borrow();
            let Some(binding) = state.bindings.iter().find(|binding| binding.id == name) else {
                return Err(mlua::Error::runtime(format!(
                    "\"{name}\" is neither one of the mod's bindings nor one of {}",
                    CONTROLS.join(", ")
                )));
            };
            Ok(binding.key.is_some_and(|key| view.keys.contains(&key)))
        })?,
    )?;
    let state = context.state.clone();
    input.raw_set(
        "key",
        lua.create_function(move |_, id: String| {
            Ok(state
                .borrow()
                .bindings
                .iter()
                .find(|binding| binding.id == id)
                .and_then(|binding| binding.key)
                .map(|key| crate::key_names::name(Some(key))))
        })?,
    )?;
    oxide.raw_set("input", input)
}
