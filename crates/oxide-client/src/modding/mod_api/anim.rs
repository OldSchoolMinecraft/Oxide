//! `oxide.anim`: the player's own animation. A mod plays an emote the client knows, or one
//! from its pack; the game poses the body, shows it to the player and, where the server
//! passes emotes on, to others.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

use anyhow::{Context as _, Result};
use mlua::{Lua, MultiValue, Table, Value};

use super::Context;
use crate::{
    emote::{
        Clip, ModelFiles,
        model::{Model, Texture},
        valid_name,
    },
    modding::mod_events::{EmoteRequest, MAX_COMMANDS, ModCommand},
};

/// The models a pack's clip names: files in a `models` folder beside it.
struct PackModels<'a> {
    pack: &'a Context,
    folder: String,
}

impl ModelFiles for PackModels<'_> {
    fn model(&self, file: &str) -> Result<Arc<Model>> {
        anyhow::ensure!(valid_name(file), "model file name {file:?} is not allowed");
        let path = format!("{}models/{file}", self.folder);
        let geometry = [format!("{path}.geo.json"), format!("{path}.json")]
            .iter()
            .find_map(|name| self.pack.text(name))
            .with_context(|| format!("the pack has no assets/{path}.geo.json"))?;
        let texture = self
            .pack
            .images
            .get(&format!("{path}.png"))
            .with_context(|| format!("the pack has no assets/{path}.png"))?;
        let geometry = serde_json::from_str(geometry)
            .with_context(|| format!("assets/{path}.geo.json is not JSON"))?;
        Ok(Arc::new(Model::parse(
            &geometry,
            Texture::from_png(texture)?,
        )?))
    }
}

fn own_clip(pack: &Context, path: &str) -> Result<Clip> {
    let text = pack.text(path).context("the pack has no such file")?;
    let (folder, file) = path.rsplit_once('/').map_or(("", path), |(folder, file)| {
        (&path[..folder.len() + 1], file)
    });
    let id = file.trim_end_matches(".json");
    anyhow::ensure!(
        valid_name(id),
        "an emote's file name is 1 to 32 letters, digits, _ and -"
    );
    Clip::parse_with(
        id,
        text,
        &PackModels {
            pack,
            folder: folder.to_owned(),
        },
    )
}

pub(super) fn install(lua: &Lua, oxide: &Table, context: &Context) -> mlua::Result<()> {
    let anim = lua.create_table()?;
    let playing = context.clone();
    let read: Rc<RefCell<BTreeMap<String, Arc<Clip>>>> = Rc::default();
    anim.raw_set(
        "play",
        lua.create_function(move |_, name: String| {
            let request = if name.ends_with(".json") {
                let path = name.trim_start_matches("assets/").replace('\\', "/");
                let known = read.borrow().get(&path).cloned();
                let clip = match known {
                    Some(clip) => clip,
                    None => {
                        let clip = own_clip(&playing, &path).map_err(|error| {
                            mlua::Error::runtime(format!("the emote assets/{path}: {error:#}"))
                        })?;
                        let clip = Arc::new(clip);
                        read.borrow_mut().insert(path, clip.clone());
                        clip
                    }
                };
                EmoteRequest::Own(clip)
            } else if playing
                .view
                .borrow()
                .emotes
                .iter()
                .any(|(id, _)| *id == name)
            {
                EmoteRequest::Known(name)
            } else {
                return Ok(false);
            };
            let mut state = playing.state.borrow_mut();
            if !playing.view.borrow().in_world || state.commands.len() >= MAX_COMMANDS {
                return Ok(false);
            }
            state.commands.push(ModCommand::Emote(request));
            Ok(true)
        })?,
    )?;
    let stopping = context.clone();
    anim.raw_set(
        "stop",
        lua.create_function(move |_, ()| {
            let mut state = stopping.state.borrow_mut();
            if stopping.view.borrow().emote.is_none() || state.commands.len() >= MAX_COMMANDS {
                return Ok(false);
            }
            state.commands.push(ModCommand::Emote(EmoteRequest::Stop));
            Ok(true)
        })?,
    )?;
    let view = context.view.clone();
    anim.raw_set(
        "playing",
        lua.create_function(move |lua, ()| {
            let view = view.borrow();
            Ok(match &view.emote {
                Some(id) => MultiValue::from_iter([Value::String(lua.create_string(id)?)]),
                None => MultiValue::new(),
            })
        })?,
    )?;
    let view = context.view.clone();
    anim.raw_set(
        "list",
        lua.create_function(move |lua, ()| {
            let list = lua.create_table()?;
            for (id, name) in view.borrow().emotes.iter() {
                let row = lua.create_table()?;
                row.raw_set("id", id.as_str())?;
                row.raw_set("name", name.as_str())?;
                list.raw_push(row)?;
            }
            Ok(list)
        })?,
    )?;
    oxide.raw_set("anim", anim)
}
