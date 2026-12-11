//! Custom models an emote brings with it: a prop in the hand, a hat, a chair to sit on.
//!
//! A model is made in Blockbench and exported as Bedrock geometry (`.geo.json`) with its texture
//! (`.png`). This is an independent reader of that published format: bones in a tree, each with
//! a pivot, a rotation and textured cubes. It reads the `minecraft:geometry` form (1.12 and
//! later) and the older `geometry.name` one.
//!
//! The file counts pixels from the feet with Y up; everything here is in Java's model
//! coordinates, as the player's own boxes are: the same X and Z, Y down from 24 at the feet.
//! Rotations carry over unchanged (the Bedrock cow's body is turned 90 about X, as ModelCow's
//! is by half a turn of pi).
//!
//! A model is drawn on the player in the pose it was made in, over a player the size of the
//! vanilla one standing at the origin. A bone named after one of the player's (`head`,
//! `rightArm`, `right_forearm`, ...) is that bone: its cubes ride on it, and the cubes that are
//! the player's own, left in from the template the model was made over, are dropped. A bone
//! whose parent is named so, without that parent being in the file, rides on it too. Every
//! other root bone rides on the socket its emote attaches the model to.
//!
//! A model arriving from another player is untrusted: its size and numbers are bounded here.

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    hash::{Hash, Hasher},
    io::Cursor,
    sync::Arc,
};

/// A model's texture as the renderer keeps it: one square layer beside the players' skins.
pub const TEXTURE_SIDE: u32 = 64;
const MAX_BONES: usize = 128;
const MAX_CUBES: usize = 1024;
const MAX_COORDINATE: f32 = 2048.;
/// The largest texture file read; it is fitted to `TEXTURE_SIDE` either way.
const MAX_TEXTURE_FILE_SIDE: u32 = 1024;

/// Where on the player something rides: each of its boxes, and each half of the ones an emote
/// can bend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Socket {
    /// The whole model, moving with nothing but the root bone.
    Root,
    /// The torso below the waist.
    Hips,
    /// The torso above the waist, which a bow carries.
    Chest,
    Head,
    RightArm,
    /// The right arm below the elbow: the hand.
    RightForearm,
    LeftArm,
    LeftForearm,
    RightLeg,
    RightShin,
    LeftLeg,
    LeftShin,
}
pub const SOCKETS: usize = 12;
impl Socket {
    pub const ALL: [Self; SOCKETS] = [
        Self::Root,
        Self::Hips,
        Self::Chest,
        Self::Head,
        Self::RightArm,
        Self::RightForearm,
        Self::LeftArm,
        Self::LeftForearm,
        Self::RightLeg,
        Self::RightShin,
        Self::LeftLeg,
        Self::LeftShin,
    ];

    /// The name a clip's `attach` uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Hips => "hips",
            Self::Chest => "chest",
            Self::Head => "head",
            Self::RightArm => "right_arm",
            Self::RightForearm => "right_forearm",
            Self::LeftArm => "left_arm",
            Self::LeftForearm => "left_forearm",
            Self::RightLeg => "right_leg",
            Self::RightShin => "right_shin",
            Self::LeftLeg => "left_leg",
            Self::LeftShin => "left_shin",
        }
    }

    /// The socket a name means: this client's own, Bedrock's humanoid bones (`rightArm`,
    /// `rightItem`, `body`, `waist`) and the layers over them, and the halves of Player
    /// Animation Library's bending player (`right_arm_bend` is the forearm, `torso_bend` the
    /// chest), in any case, with or without underscores.
    pub fn named(name: &str) -> Option<Self> {
        let name: String = name
            .chars()
            .filter(|c| *c != '_' && *c != ' ')
            .map(|c| c.to_ascii_lowercase())
            .collect();
        Some(match name.as_str() {
            "root" => Self::Root,
            "hips" | "waist" => Self::Hips,
            "chest" | "body" | "torso" | "jacket" | "torsobend" => Self::Chest,
            "head" | "hat" | "helmet" => Self::Head,
            "rightarm" | "rightsleeve" => Self::RightArm,
            "rightforearm" | "righthand" | "rightitem" | "rightarmbend" => Self::RightForearm,
            "leftarm" | "leftsleeve" => Self::LeftArm,
            "leftforearm" | "lefthand" | "leftitem" | "leftarmbend" => Self::LeftForearm,
            "rightleg" | "rightpants" => Self::RightLeg,
            "rightshin" | "rightlegbend" => Self::RightShin,
            "leftleg" | "leftpants" => Self::LeftLeg,
            "leftshin" | "leftlegbend" => Self::LeftShin,
            _ => return None,
        })
    }

    /// The player's own box on this socket, as Bedrock's humanoid has it: the corner with the
    /// smallest coordinates (Y up from the feet) and the size. A slim arm is a pixel narrower.
    fn player_box(self) -> Option<([f32; 3], [f32; 3])> {
        Some(match self {
            Self::Head => ([-4., 24., -4.], [8., 8., 8.]),
            Self::Chest | Self::Hips => ([-4., 12., -2.], [8., 12., 4.]),
            Self::RightArm | Self::RightForearm => ([-8., 12., -2.], [4., 12., 4.]),
            Self::LeftArm | Self::LeftForearm => ([4., 12., -2.], [4., 12., 4.]),
            Self::RightLeg | Self::RightShin => ([-4., 0., -2.], [4., 12., 4.]),
            Self::LeftLeg | Self::LeftShin => ([0., 0., -2.], [4., 12., 4.]),
            Self::Root => return None,
        })
    }
}

/// Where a cube's faces lie on the texture, in the model's texels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CubeUv {
    /// ModelBox's layout, unfolded from this corner.
    Box([f32; 2]),
    /// Each face's own rectangle `[u, v, width, height]`, in the order +X, -X, up, down, -Z,
    /// +Z; a face without one is not drawn. A negative width or height flips it.
    Faces([Option<[f32; 4]>; 6]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// The corner with the smallest coordinates.
    pub min: [f32; 3],
    pub size: [f32; 3],
    pub inflate: f32,
    pub mirror: bool,
    pub uv: CubeUv,
    /// The cube's own turn about `pivot`, in radians.
    pub rotation: [f32; 3],
    pub pivot: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelBone {
    pub name: String,
    /// An earlier bone of the model.
    pub parent: Option<usize>,
    /// The player's bone this one is: it moves as that does, and takes no keys of its own.
    pub bound: Option<Socket>,
    /// For a bone with no parent in the model: the player's bone its parent's name meant.
    pub rides: Option<Socket>,
    pub pivot: [f32; 3],
    /// The bone's turn at rest, in radians, which a clip's keys add to.
    pub rotation: [f32; 3],
    pub cubes: Vec<Cube>,
}

/// A texture fitted to the renderer's square layer.
#[derive(Debug)]
pub struct Texture {
    pub pixels: Arc<image::RgbaImage>,
    /// Tells textures apart: two models with the same picture share a layer.
    pub key: u64,
    /// The picture as a PNG, to send with a clip: the file's own pixels when they fit a layer.
    png: Vec<u8>,
}
impl Texture {
    pub fn from_png(bytes: &[u8]) -> Result<Arc<Self>> {
        let mut reader =
            image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_TEXTURE_FILE_SIDE);
        limits.max_image_height = Some(MAX_TEXTURE_FILE_SIDE);
        limits.max_alloc = Some(u64::from(MAX_TEXTURE_FILE_SIDE * MAX_TEXTURE_FILE_SIDE) * 8);
        reader.limits(limits);
        let source = reader
            .decode()
            .context("Model texture is not a PNG this client can read")?
            .to_rgba8();
        ensure!(
            source.width() > 0 && source.height() > 0,
            "Model texture is empty"
        );
        let fits = source.width() <= TEXTURE_SIDE && source.height() <= TEXTURE_SIDE;
        let pixels = if source.dimensions() == (TEXTURE_SIDE, TEXTURE_SIDE) {
            source.clone()
        } else {
            // Each axis is stretched to the layer on its own, so a face's place on the texture,
            // counted as a share of its width and height, stays where it was.
            image::imageops::resize(
                &source,
                TEXTURE_SIDE,
                TEXTURE_SIDE,
                image::imageops::FilterType::Nearest,
            )
        };
        let mut png = Vec::new();
        (if fits { &source } else { &pixels })
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .context("Model texture could not be written")?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        pixels.as_raw().hash(&mut hasher);
        Ok(Arc::new(Self {
            pixels: Arc::new(pixels),
            key: hasher.finish(),
            png,
        }))
    }

    /// The texture as a clip carries it inline.
    pub fn base64(&self) -> String {
        STANDARD.encode(&self.png)
    }

    pub fn from_base64(text: &str) -> Result<Arc<Self>> {
        // A layer's worth of pixels is far under this even uncompressed.
        ensure!(text.len() <= 512 * 1024, "Model texture is too large");
        let bytes = STANDARD
            .decode(text.trim())
            .context("Model texture is not base64")?;
        Self::from_png(&bytes)
    }
}
impl PartialEq for Texture {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.pixels == other.pixels
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// Parents before their children.
    pub bones: Vec<ModelBone>,
    pub texture: Arc<Texture>,
    /// The texture's width and height as the cubes' UVs count them.
    pub uv_size: [f32; 2],
    /// The middle of the model at rest, which the model as a whole turns and grows about.
    pub center: [f32; 3],
}

fn numbers<const N: usize>(value: &Value, what: &str) -> Result<Option<[f32; N]>> {
    if value.is_null() {
        return Ok(None);
    }
    let list = value
        .as_array()
        .filter(|list| list.len() == N)
        .with_context(|| format!("{what} must be {N} numbers"))?;
    let mut out = [0.; N];
    for (slot, number) in out.iter_mut().zip(list) {
        *slot = number
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
            .with_context(|| format!("{what} must be {N} numbers within {MAX_COORDINATE}"))?;
    }
    Ok(Some(out))
}

fn number(value: &Value, what: &str) -> Result<Option<f32>> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_f64()
        .map(|v| v as f32)
        .filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
        .map(Some)
        .with_context(|| format!("{what} must be a number within {MAX_COORDINATE}"))
}

/// A point of the file (Y up from the feet) in Java's model coordinates.
fn java_point([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, 24. - y, z]
}

impl Model {
    /// A model from its geometry (the parsed `.geo.json`) and its texture.
    pub fn parse(geometry: &Value, texture: Arc<Texture>) -> Result<Self> {
        // The 1.12 form keeps its sizes under "description"; the older one beside the bones,
        // spelled without the underscore, under a key that names the geometry.
        let (description, body) = if let Some(first) = geometry["minecraft:geometry"]
            .as_array()
            .and_then(|list| list.first())
        {
            (&first["description"], first)
        } else if let Some((_, legacy)) = geometry
            .as_object()
            .into_iter()
            .flatten()
            .find(|(key, value)| key.starts_with("geometry.") && value.is_object())
        {
            (legacy, legacy)
        } else {
            bail!("Model has no minecraft:geometry");
        };
        let side = |new: &str, old: &str| -> Result<Option<f32>> {
            let value = if description[new].is_null() {
                &description[old]
            } else {
                &description[new]
            };
            Ok(number(value, new)?.filter(|side| *side >= 1.))
        };
        let uv_size = [
            side("texture_width", "texturewidth")?.unwrap_or(TEXTURE_SIDE as f32),
            side("texture_height", "textureheight")?.unwrap_or(TEXTURE_SIDE as f32),
        ];
        let listed = body["bones"].as_array().context("Model has no bones")?;
        ensure!(
            listed.len() <= MAX_BONES,
            "Model has more than {MAX_BONES} bones"
        );
        let names: Vec<&str> = listed
            .iter()
            .map(|bone| bone["name"].as_str().context("A model bone has no name"))
            .collect::<Result<_>>()?;
        let find = |name: &str| {
            names.iter().position(|known| *known == name).or_else(|| {
                names
                    .iter()
                    .position(|known| known.eq_ignore_ascii_case(name))
            })
        };
        // Parents before children, whatever order the file lists them in.
        let parents: Vec<Option<usize>> = listed
            .iter()
            .map(|bone| bone["parent"].as_str().and_then(find))
            .collect();
        let mut order: Vec<usize> = Vec::with_capacity(listed.len());
        let mut placed = vec![false; listed.len()];
        while order.len() < listed.len() {
            let before = order.len();
            for index in 0..listed.len() {
                if !placed[index] && parents[index].is_none_or(|parent| placed[parent]) {
                    placed[index] = true;
                    order.push(index);
                }
            }
            ensure!(order.len() > before, "Model bones are their own ancestors");
        }
        let mut bones: Vec<ModelBone> = Vec::with_capacity(listed.len());
        let mut cubes = 0;
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for &index in &order {
            let bone = &listed[index];
            let name = names[index];
            let what = |field: &str| format!("Model bone {name}'s {field}");
            let bound = Socket::named(name);
            let parent = parents[index].map(|parent| {
                order
                    .iter()
                    .position(|placed| *placed == parent)
                    .expect("parents are placed first")
            });
            // A parent that is not in the file may still name one of the player's bones.
            let rides = match (parent, bone["parent"].as_str()) {
                (None, Some(missing)) => Socket::named(missing),
                _ => None,
            };
            let rotation = match numbers::<3>(&bone["rotation"], &what("rotation"))? {
                Some(rotation) => Some(rotation),
                None => numbers(&bone["bind_pose_rotation"], &what("rotation"))?,
            }
            .unwrap_or_default()
            .map(f32::to_radians);
            let bone_mirror = bone["mirror"].as_bool().unwrap_or(false);
            let bone_inflate = number(&bone["inflate"], &what("inflate"))?.unwrap_or(0.);
            let hidden = bone["neverRender"].as_bool().unwrap_or(false)
                || bone["never_render"].as_bool().unwrap_or(false);
            let mut parsed = Vec::new();
            for cube in bone["cubes"].as_array().into_iter().flatten() {
                if hidden {
                    break;
                }
                let origin =
                    numbers::<3>(&cube["origin"], &what("cube origin"))?.unwrap_or_default();
                let size = numbers::<3>(&cube["size"], &what("cube size"))?
                    .with_context(|| format!("{} is missing", what("cube size")))?;
                ensure!(
                    size.iter().all(|side| *side >= 0.),
                    "{} is negative",
                    what("cube size")
                );
                // The boxes of the player the model was made over are the player's to draw:
                // each whole, or as the half of it a bending player has on each bone.
                if let Some((player_origin, player_size)) = bound.and_then(Socket::player_box) {
                    let half = player_size[1] / 2.;
                    let near = |a: f32, b: f32| (a - b).abs() <= 1.;
                    let wide = size[0] == player_size[0] || size[0] == player_size[0] - 1.;
                    let whole = size[1] == player_size[1] && near(origin[1], player_origin[1]);
                    let halved = size[1] == half
                        && (near(origin[1], player_origin[1])
                            || near(origin[1], player_origin[1] + half));
                    if near(origin[0], player_origin[0])
                        && near(origin[2], player_origin[2])
                        && wide
                        && size[2] == player_size[2]
                        && (whole || halved)
                    {
                        continue;
                    }
                }
                // A cube with no texture on any face is a guide left in from the template
                // (where a held item goes): nothing to draw.
                if let Value::Object(faces) = &cube["uv"]
                    && faces.values().all(|face| {
                        face["uv_size"]
                            .as_array()
                            .is_some_and(|size| size.iter().all(|side| side.as_f64() == Some(0.)))
                    })
                {
                    continue;
                }
                cubes += 1;
                ensure!(cubes <= MAX_CUBES, "Model has more than {MAX_CUBES} cubes");
                let min = [origin[0], 24. - (origin[1] + size[1]), origin[2]];
                for axis in 0..3 {
                    low[axis] = low[axis].min(min[axis]);
                    high[axis] = high[axis].max(min[axis] + size[axis]);
                }
                let uv = match &cube["uv"] {
                    Value::Object(faces) => {
                        let mut rects = [None; 6];
                        // East is the +X face, up is away from the feet.
                        for (slot, face) in ["east", "west", "up", "down", "north", "south"]
                            .into_iter()
                            .enumerate()
                        {
                            let Some(face_uv) = faces.get(face).filter(|face| face.is_object())
                            else {
                                continue;
                            };
                            let [u, v] =
                                numbers::<2>(&face_uv["uv"], &what("face uv"))?.unwrap_or_default();
                            // Without a size a face takes the box's own.
                            let [w, h, d] = size;
                            let natural = match slot {
                                0 | 1 => [d, h],
                                2 | 3 => [w, d],
                                _ => [w, h],
                            };
                            let [width, height] =
                                numbers::<2>(&face_uv["uv_size"], &what("face uv_size"))?
                                    .unwrap_or(natural);
                            rects[slot] = Some([u, v, width, height]);
                        }
                        CubeUv::Faces(rects)
                    }
                    uv => CubeUv::Box(numbers::<2>(uv, &what("cube uv"))?.unwrap_or_default()),
                };
                let center = [
                    origin[0] + size[0] / 2.,
                    origin[1] + size[1] / 2.,
                    origin[2] + size[2] / 2.,
                ];
                parsed.push(Cube {
                    min,
                    size,
                    inflate: number(&cube["inflate"], &what("cube inflate"))?
                        .unwrap_or(bone_inflate),
                    mirror: cube["mirror"].as_bool().unwrap_or(bone_mirror),
                    uv,
                    rotation: numbers::<3>(&cube["rotation"], &what("cube rotation"))?
                        .unwrap_or_default()
                        .map(f32::to_radians),
                    pivot: java_point(
                        numbers::<3>(&cube["pivot"], &what("cube pivot"))?.unwrap_or(center),
                    ),
                });
            }
            bones.push(ModelBone {
                name: name.to_owned(),
                parent,
                bound,
                rides,
                pivot: java_point(
                    numbers::<3>(&bone["pivot"], &what("pivot"))?.unwrap_or_default(),
                ),
                rotation,
                cubes: parsed,
            });
        }
        ensure!(cubes > 0, "Model has no cubes of its own");
        Ok(Self {
            bones,
            texture,
            uv_size,
            center: std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.),
        })
    }

    /// The model as a clip carries it inline: its geometry in the form Blockbench exports,
    /// which `parse` reads back to the same model.
    pub fn geometry_json(&self) -> Value {
        let file_point = |[x, y, z]: [f32; 3]| json!([x, 24. - y, z]);
        let degrees = |rotation: [f32; 3]| json!(rotation.map(|v| round(v.to_degrees())));
        let bones: Vec<Value> = self
            .bones
            .iter()
            .map(|bone| {
                let mut out = serde_json::Map::new();
                out.insert("name".into(), json!(bone.name));
                match (bone.parent, bone.rides) {
                    (Some(parent), _) => {
                        out.insert("parent".into(), json!(self.bones[parent].name));
                    }
                    (None, Some(socket)) => {
                        out.insert("parent".into(), json!(socket.name()));
                    }
                    (None, None) => {}
                }
                out.insert("pivot".into(), file_point(bone.pivot));
                if bone.rotation != [0.; 3] {
                    out.insert("rotation".into(), degrees(bone.rotation));
                }
                let cubes: Vec<Value> = bone
                    .cubes
                    .iter()
                    .map(|cube| {
                        let [x, y, z] = cube.min;
                        let mut out = serde_json::Map::new();
                        out.insert("origin".into(), json!([x, 24. - (y + cube.size[1]), z]));
                        out.insert("size".into(), json!(cube.size));
                        out.insert(
                            "uv".into(),
                            match cube.uv {
                                CubeUv::Box(uv) => json!(uv),
                                CubeUv::Faces(faces) => {
                                    let mut out = serde_json::Map::new();
                                    for (name, face) in
                                        ["east", "west", "up", "down", "north", "south"]
                                            .into_iter()
                                            .zip(faces)
                                    {
                                        if let Some([u, v, w, h]) = face {
                                            out.insert(
                                                name.into(),
                                                json!({"uv": [u, v], "uv_size": [w, h]}),
                                            );
                                        }
                                    }
                                    Value::Object(out)
                                }
                            },
                        );
                        if cube.inflate != 0. {
                            out.insert("inflate".into(), json!(cube.inflate));
                        }
                        if cube.mirror {
                            out.insert("mirror".into(), json!(true));
                        }
                        if cube.rotation != [0.; 3] {
                            out.insert("rotation".into(), degrees(cube.rotation));
                            out.insert("pivot".into(), file_point(cube.pivot));
                        }
                        Value::Object(out)
                    })
                    .collect();
                if !cubes.is_empty() {
                    out.insert("cubes".into(), Value::Array(cubes));
                }
                Value::Object(out)
            })
            .collect();
        json!({
            "format_version": "1.12.0",
            "minecraft:geometry": [{
                "description": {
                    "identifier": "geometry.oxide",
                    "texture_width": self.uv_size[0],
                    "texture_height": self.uv_size[1],
                },
                "bones": bones,
            }],
        })
    }

    pub fn bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.name == name)
    }
}

/// An angle in degrees without the dust a trip through radians leaves on it.
fn round(degrees: f32) -> f32 {
    (degrees * 1000.).round() / 1000.
}

/// The renderer's layers for model textures. A texture takes a layer the first time it is
/// drawn and keeps it while it is in use; when all are taken, the one unused the longest goes.
/// Mesh builders ask here, the renderer uploads what `take_uploads` hands it once a frame.
pub mod layers {
    use super::Texture;
    use std::sync::{Arc, Mutex};

    /// Textures drawn at once: the local player's, the other players' and the wheel's.
    pub const SLOTS: usize = 32;
    /// The first model layer, after the players' skins and capes and the server icons.
    pub const FIRST: u32 =
        (crate::player_appearance::MAX_PLAYERS * 2 + crate::servers::SERVER_ICON_SLOTS) as u32;
    // A texture array is only sure to have 256 layers (wgpu's downlevel limit).
    const _: () = assert!(FIRST as usize + SLOTS <= 256);

    struct Slot {
        key: u64,
        pixels: Arc<image::RgbaImage>,
        used: u64,
        uploaded: bool,
    }

    struct Registry {
        slots: Vec<Option<Slot>>,
        frame: u64,
    }

    static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
        slots: Vec::new(),
        frame: 0,
    });

    fn registry() -> std::sync::MutexGuard<'static, Registry> {
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if registry.slots.is_empty() {
            registry.slots.resize_with(SLOTS, || None);
        }
        registry
    }

    /// The layer `texture` is drawn from, or `None` when every layer is in use this frame.
    pub fn layer(texture: &Texture) -> Option<u32> {
        let mut registry = registry();
        let frame = registry.frame;
        let slots = &mut registry.slots;
        let index = match slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|slot| slot.key == texture.key))
        {
            Some(index) => index,
            None => {
                let index = slots.iter().position(Option::is_none).or_else(|| {
                    slots
                        .iter()
                        .enumerate()
                        .filter_map(|(index, slot)| Some((index, slot.as_ref()?.used)))
                        .filter(|(_, used)| *used < frame)
                        .min_by_key(|(_, used)| *used)
                        .map(|(index, _)| index)
                })?;
                slots[index] = Some(Slot {
                    key: texture.key,
                    pixels: texture.pixels.clone(),
                    used: frame,
                    uploaded: false,
                });
                index
            }
        };
        if let Some(slot) = &mut slots[index] {
            slot.used = frame;
        }
        Some(FIRST + index as u32)
    }

    /// The textures that took a layer since the last call, for the renderer to upload before
    /// it draws; a new frame begins.
    pub fn take_uploads() -> Vec<(u32, Arc<image::RgbaImage>)> {
        let mut registry = registry();
        registry.frame += 1;
        registry
            .slots
            .iter_mut()
            .enumerate()
            .filter_map(|(index, slot)| {
                let slot = slot.as_mut().filter(|slot| !slot.uploaded)?;
                slot.uploaded = true;
                Some((FIRST + index as u32, slot.pixels.clone()))
            })
            .collect()
    }

    /// A new renderer has none of the textures: every layer in use is uploaded again.
    pub fn renderer_replaced() {
        for slot in registry().slots.iter_mut().flatten() {
            slot.uploaded = false;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
