//! The models of a mod's pack: Bedrock geometry (`.geo.json`, which Blockbench writes) with
//! its texture beside it, for `w:model` to stand in the world.

use std::rc::Rc;

use mlua::{AnyUserData, Table, UserData, UserDataFields, Value};

use super::{Context, assets::reserve};
use crate::{
    emote::model::{Cube, CubeUv, Model, ModelBone, TEXTURE_SIDE, Texture},
    entity_mesh::ReadyModel,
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
    /// The model's bones, for `w:model` to hold it another way than it rests (`pose`).
    pub bones: Rc<Model>,
    /// The same, to be drawn in a pose.
    pub ready: Rc<ReadyModel>,
}

/// The bones one model of parts may have, and the boxes of one bone.
const MAX_PARTS: usize = 64;
const MAX_BOXES: usize = 32;

/// A model made of parts as Beta's ModelRenderer has them (`oxide.assets.parts`): each a
/// pivot (setRotationPoint), a turn, and boxes (addBox) on a texture counted `width` by
/// `height`. A creature's model, ported box for box.
pub(super) fn parts(spec: &Table) -> mlua::Result<(StillModel, Model)> {
    let fail = |message: String| mlua::Error::runtime(message);
    let image = spec
        .get::<AnyUserData>("texture")
        .ok()
        .and_then(|data| {
            data.borrow::<super::assets::Handle>()
                .ok()
                .map(|handle| handle.image())
        })
        .ok_or_else(|| fail("texture is what oxide.assets.image returned".into()))?;
    let side = |key: &str, usual: f32| -> mlua::Result<f32> {
        match spec.get::<Option<f32>>(key)? {
            None => Ok(usual),
            Some(value) if (1. ..=1024.).contains(&value) => Ok(value),
            Some(_) => Err(fail(format!("{key} is a number of texels from 1 to 1024"))),
        }
    };
    let uv_size = [side("width", 64.)?, side("height", 32.)?];
    let three = |table: &Table, key: &str| -> mlua::Result<[f32; 3]> {
        match table.get::<Option<Table>>(key)? {
            None => Ok([0.; 3]),
            Some(list) => {
                let mut all = [0.; 3];
                for (at, part) in all.iter_mut().enumerate() {
                    *part = list.raw_get::<Option<f32>>(at + 1)?.unwrap_or(0.);
                    if !part.is_finite() || part.abs() > 4096. {
                        return Err(fail(format!("{key} is three numbers")));
                    }
                }
                Ok(all)
            }
        }
    };
    let listed: Table = spec
        .get::<Option<Table>>("parts")?
        .ok_or_else(|| fail("parts is a list of the model's parts".into()))?;
    let mut bones: Vec<ModelBone> = Vec::new();
    for part in listed.sequence_values::<Table>() {
        let part = part?;
        if bones.len() >= MAX_PARTS {
            return Err(fail(format!("a model has at most {MAX_PARTS} parts")));
        }
        let name: String = part
            .get::<Option<String>>("name")?
            .ok_or_else(|| fail("a part has a name".into()))?;
        if bones.iter().any(|bone| bone.name == name) {
            return Err(fail(format!("two parts are named {name}")));
        }
        let parent = match part.get::<Option<String>>("parent")? {
            None => None,
            Some(parent) => Some(
                bones
                    .iter()
                    .position(|bone| bone.name == parent)
                    .ok_or_else(|| {
                        fail(format!("{name}'s parent {parent} is not listed before it"))
                    })?,
            ),
        };
        let pivot = three(&part, "pivot")?;
        let mut cubes = Vec::new();
        if let Some(boxes) = part.get::<Option<Table>>("boxes")? {
            for each in boxes.sequence_values::<Table>() {
                let each = each?;
                if cubes.len() >= MAX_BOXES {
                    return Err(fail(format!("a part has at most {MAX_BOXES} boxes")));
                }
                let mut six = [0_f32; 6];
                for (at, value) in six.iter_mut().enumerate() {
                    *value = match each.raw_get::<Value>(at + 1)? {
                        Value::Number(number) => number as f32,
                        Value::Integer(number) => number as f32,
                        _ => {
                            return Err(fail(
                                "a box is six numbers: its corner from the pivot, then its width, height and depth".into(),
                            ));
                        }
                    };
                    if !value.is_finite() || value.abs() > 4096. {
                        return Err(fail("a box is six numbers within 4096".into()));
                    }
                }
                let [x, y, z, w, h, d] = six;
                let u = each.get::<Option<f32>>("u")?.unwrap_or(0.);
                let v = each.get::<Option<f32>>("v")?.unwrap_or(0.);
                // ModelRenderer.addBox's faces, the underside as Beta has it: beside the top.
                let (fw, fh, fd) = (w.floor(), h.floor(), d.floor());
                let uv = CubeUv::Faces([
                    Some([u + fd + fw, v + fd, fd, fh]),
                    Some([u, v + fd, fd, fh]),
                    Some([u + fd, v, fw, fd]),
                    Some([u + fd + fw, v, fw, fd]),
                    Some([u + fd, v + fd, fw, fh]),
                    Some([u + fd + fw + fd, v + fd, fw, fh]),
                ]);
                cubes.push(Cube {
                    min: [pivot[0] + x, pivot[1] + y, pivot[2] + z],
                    size: [w, h, d],
                    inflate: each.get::<Option<f32>>("inflate")?.unwrap_or(0.),
                    mirror: each.get::<Option<bool>>("mirror")?.unwrap_or(false),
                    uv,
                    rotation: [0.; 3],
                    pivot,
                });
            }
        }
        bones.push(ModelBone {
            name,
            parent,
            bound: None,
            rides: None,
            pivot,
            rotation: three(&part, "rotation")?,
            cubes,
        });
    }
    // The model keeps no picture of its own: it wears the mod's image.
    let mut png = Vec::new();
    image::RgbaImage::new(1, 1)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| fail(error.to_string()))?;
    let texture = Texture::from_png(&png).map_err(|error| fail(format!("{error:#}")))?;
    let model = Model {
        bones,
        texture,
        uv_size,
        center: [0., 12., 0.],
    };
    let mut faces = Vec::new();
    crate::entity_mesh::rest_faces(&model, |corners, shade| {
        if faces.len() <= MAX_FACES {
            faces.push((corners, shade));
        }
    });
    if faces.len() > MAX_FACES {
        return Err(fail(format!("a model has at most {MAX_FACES} faces")));
    }
    Ok((StillModel { image, faces }, model))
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
) -> anyhow::Result<(StillModel, Model)> {
    use anyhow::Context as _;
    let geometry = context
        .text(name)
        .with_context(|| format!("the pack has no assets/{name}"))?;
    let geometry = serde_json::from_str(geometry).context("it is not JSON")?;
    let beside = name
        .strip_suffix(".geo.json")
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name);
    // One of the game's own pictures, as the texture pack in use has it: the host fills it
    // in, and again when the pack changes. Until then it is clear.
    let game = texture.and_then(|texture| texture.strip_prefix("game:"));
    if let Some(path) = game {
        anyhow::ensure!(
            crate::assets::SKIN_FILES.contains(&path),
            "the game has no picture \"{path}\" for a model; it has {}",
            crate::assets::SKIN_FILES.join(", ")
        );
    }
    let texture = if game.is_some() {
        let mut png = Vec::new();
        image::RgbaImage::new(TEXTURE_SIDE, TEXTURE_SIDE)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
        Texture::from_png(&png)?
    } else {
        let picture = texture.map_or_else(|| format!("{beside}.png"), str::to_owned);
        let bytes = context
            .images
            .get(&picture)
            .with_context(|| format!("the pack has no assets/{picture}, its texture"))?;
        Texture::from_png(bytes)?
    };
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
    if let Some(path) = game {
        let [width, height] = model.uv_size;
        state
            .game_textures
            .push((slot.id, path.to_owned(), height / width.max(1.)));
    }
    state.uploads.push(TextureUpload {
        id: slot.id,
        width,
        height,
        rgba: texture.pixels.as_raw().clone(),
    });
    Ok((
        StillModel {
            image: Image {
                texture: slot.id,
                filter: crate::modding::mod_ui::Filter::Nearest,
            },
            faces,
        },
        model,
    ))
}
