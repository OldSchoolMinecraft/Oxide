//! The models of a mod's pack: Bedrock geometry (`.geo.json`, which Blockbench writes) with
//! its texture beside it, for `w:model` to stand in the world.

use std::rc::Rc;

use mlua::{UserData, UserDataFields};

use super::{Context, assets::reserve};
use crate::{
    emote::model::{Model, Texture},
    modding::{
        mod_events::{TextureSlot, TextureUpload, next_texture},
        mod_ui::Image,
        mod_world::StillModel,
    },
};

/// The faces one model may have: more than that is a world, not a model.
const MAX_FACES: usize = 4096;

pub(super) struct ModelHandle {
    pub model: Rc<StillModel>,
}

impl UserData for ModelHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("faces", |_, this| Ok(this.model.faces.len()));
    }
}

/// Reads the model `name` (its path under `assets/`), with the texture `texture` or the PNG
/// of the same name.
pub(super) fn load(
    context: &Context,
    name: &str,
    texture: Option<&str>,
) -> anyhow::Result<StillModel> {
    use anyhow::Context as _;
    let geometry = context
        .text(name)
        .with_context(|| format!("the pack has no assets/{name}"))?;
    let geometry = serde_json::from_str(geometry).context("it is not JSON")?;
    let beside = name
        .strip_suffix(".geo.json")
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name);
    let picture = texture.map_or_else(|| format!("{beside}.png"), str::to_owned);
    let bytes = context
        .images
        .get(&picture)
        .with_context(|| format!("the pack has no assets/{picture}, its texture"))?;
    let texture = Texture::from_png(bytes)?;
    let model = Model::parse(&geometry, texture.clone())?;
    let mut faces = Vec::new();
    crate::entity_mesh::rest_faces(&model, |corners, shade| {
        if faces.len() <= MAX_FACES {
            faces.push((corners, shade));
        }
    });
    anyhow::ensure!(
        faces.len() <= MAX_FACES,
        "a model has at most {MAX_FACES} faces"
    );
    let (width, height) = texture.pixels.dimensions();
    let mut state = context.state.borrow_mut();
    reserve(&state, width, height).map_err(|error| anyhow::anyhow!("{error}"))?;
    let slot = TextureSlot {
        id: next_texture(),
        width,
        height,
        linear: false,
    };
    state.textures.push(slot);
    state.uploads.push(TextureUpload {
        id: slot.id,
        width,
        height,
        rgba: texture.pixels.as_raw().clone(),
    });
    Ok(StillModel {
        image: Image {
            texture: slot.id,
            linear: false,
        },
        faces,
    })
}
