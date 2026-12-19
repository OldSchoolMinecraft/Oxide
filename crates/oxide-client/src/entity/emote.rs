//! Emotes: keyframed clips that pose the player model's bones over the vanilla animation, and
//! the models (props) a clip brings with it.
//!
//! A clip is a JSON file (`format` 1). Times are in ticks (20 a second), angles in degrees and
//! offsets in model pixels, all in Minecraft's model axes: +Y is down, the face looks along -Z,
//! a negative X rotation lifts a limb forward.
//!
//! ```json
//! {
//!   "format": 1, "name": "Wave", "length": 40,
//!   "loop": false, "loop_start": 0, "hold": false, "replay": false,
//!   "fade_in": 3, "fade_out": 4,
//!   "cancel_on_move": true, "head_follows_look": true, "first_person": false,
//!   "models": {
//!     "hat": {"file": "tophat", "attach": "head"}
//!   },
//!   "particles": [
//!     {"kind": "smoke", "on": "hat", "at": [0, 34, 0], "from": 0, "to": 40, "every": 4}
//!   ],
//!   "bones": {
//!     "right_arm": {
//!       "rot":   [{"t": 0, "v": [0, 0, 0]}, {"t": 6, "v": [0, 0, 115], "ease": "in_out"}],
//!       "pos":   [{"t": 0, "v": [0, 0, 0]}],
//!       "bend":  [{"t": 6, "v": [70, 90]}],
//!       "scale": [{"t": 0, "v": 1}]
//!     },
//!     "hat": {"pos": [{"t": 0, "v": [0, -1, 0]}]},
//!     "hat.brim": {"rot": [{"t": 0, "v": [0, 0, 10]}]}
//!   }
//! }
//! ```
//!
//! Bones: `root` (the whole model, turning about the hips and growing from the feet), `torso`,
//! `head`, `right_arm`, `left_arm`, `right_leg`, `left_leg`. The head and the arms ride on the
//! torso's upper half as it bends, unless `waist_carries` is false: then they are keyed to
//! wherever it takes the neck and the shoulders, as in an animation made over separate parts.
//!
//! Channels:
//! - `rot`: pitch, yaw, roll. The torso's turns its box alone, as vanilla's sneak does.
//! - `pos`: an offset from where the bone sits.
//! - `bend` (torso and limbs): the fold halfway down the bone, as `[angle, turn, twist]`, the
//!   last two optional (a bare number is the angle). A positive angle is the natural fold:
//!   forearms forward, shins back, the torso bowing forward at the waist. `turn` swings the
//!   fold's hinge about the bone's length, so a torso turned 90 leans sideways. `twist` turns
//!   the folded half about that length: the torso's twists the shoulders over the hips.
//! - `scale` (root, head and limbs): `[x, y, z]`, or one number for all three, about the
//!   bone's pivot.
//!
//! A clip that is not a `loop` ends at its `length`, unless it is a `hold`: that one rests on
//! its last pose until its player taps sneak or plays another, and may be walked and crouched
//! about with. When it is let go it plays back the way it came, to where it began. Chosen again
//! while it holds, it is let go too, unless it is a `replay`: then it plays again from its
//! `loop_start`, and let go it goes back from there alone, not through all of it.
//!
//! A bone keeps its vanilla motion on every channel a clip leaves out, so a clip that only
//! keys an arm can play over a walk. The head's rotation adds to where the player looks,
//! unless `head_follows_look` is false. `ease` shapes the way into its key: `linear`, `in`,
//! `out`, `in_out` or `step`.
//!
//! Models: each entry of `models` is a Blockbench model (`model`) under a name of the clip's
//! choosing. `file` names it in the `models` folder beside the clips (`tophat.geo.json` with
//! `tophat.png`); a clip sent to another player carries it instead as `geometry` (that file's
//! JSON) and `texture` (the PNG in base64). `attach` is the part of the player its loose bones
//! ride on (`model::Socket`; `root` if left out). Under `bones` the model's name keys the model
//! as a whole and `name.bone` one of its bones, each with `rot`, `pos` and `scale`; a scale of
//! 0 hides it.
//!
//! Particles: each entry of `particles` gives off one `kind` (`smoke`, `large_smoke` or
//! `flame`) from a point of the player or of one of the clip's models: `on` names the bone,
//! the model or its bone as `bones` does, and `at` is the point in a model file's own
//! coordinates (pixels from the feet, Y up, the face toward -Z), which moves with it. A
//! player does not see their own in first person. One is given off `every` so many ticks
//! while the clip is between `from` and `to`, setting off the way `velocity` says (pixels a
//! tick, in the same coordinates) if it has one: a breath blown forward.
//!
//! A clip turns a first-person view round to face its player while it plays, unless it is
//! `first_person`: that one is watched from the player's own eyes. `true` (or `"hands"`)
//! draws the left arm (the right, if it moves that one alone: the game draws its own right
//! hand) and its models there, held in view, and gives its particles off;
//! `"body"` draws the body below the head where it is, and takes the eyes down as far as
//! the `root` goes: a player who sits sees their lap. `"head"` is `"hands"` for a clip that
//! tilts the head far: they are seen from the head as it tilts, so that what is at the mouth
//! stays there, and what is held low is raised into view.
//!
//! Names this version does not know are skipped, so later clips still load here. Emotecraft's
//! own JSON files load too (`emotecraft`), and Player Animation Library's (`pal`).

mod emotecraft;
mod fbx;
mod glb;
pub mod model;
mod pal;
mod retarget;

pub use model::{Model, Socket, Texture};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use web_time::Instant;

pub const TICKS_PER_SECOND: f32 = 20.;
/// How long a one-shot clip's preview rests on its last pose before it replays, in ticks.
const PREVIEW_PAUSE: f32 = 12.;
const FORMAT: u64 = 1;
/// How far over the ground, in model pixels, a clip may leave its player from where it began
/// and still fade straight back; from farther the player walks back.
const STRAY: f32 = 3.;
/// The pace of that walk, in model pixels a tick: an easy one, well under a player's own.
const WALK_PACE: f32 = 1.25;
/// The ground covered by one stride of it, both legs, in model pixels.
const STRIDE: f32 = 10.;
/// How far the legs swing in it, in radians.
const STRIDE_SWING: f32 = 0.7;
/// Models one clip may bring.
pub const MAX_MODELS: usize = 8;
/// Places one clip may give particles off from.
pub const MAX_EMITTERS: usize = 8;
/// How long a replayed clip takes to come from the pose it held to the one it plays from.
const REPLAY_BLEND: f32 = 4.;

/// What a clip's own player sees of it in first person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FirstPerson {
    /// Nothing: the view turns round to face the player while it plays.
    #[default]
    No,
    /// The arm it moves, the left of two, and its models, held in view as the other hand is,
    /// with its particles: a cigarette brought to the mouth.
    Hands,
    /// The same, seen from the head as the clip tilts it, and with what is held low raised
    /// into view: a player who leans back to smoke.
    Head,
    /// The player's body below the head, where it is, the eyes going down with it: the lap
    /// of a player who sits.
    Body,
}

/// What a clip's emitter gives off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Particle {
    Smoke,
    LargeSmoke,
    Flame,
}
impl Particle {
    const ALL: [(&str, Self); 3] = [
        ("smoke", Self::Smoke),
        ("large_smoke", Self::LargeSmoke),
        ("flame", Self::Flame),
    ];
}

/// A point of the player, or of one of a clip's models, that gives particles off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    pub particle: Particle,
    /// The player's bone, the model, or the bone of it, the point moves with.
    pub on: Target,
    /// The point at rest, in Java model coordinates as the model's cubes are.
    pub at: [f32; 3],
    /// The way its particles set off, in the same coordinates, in pixels a tick: it turns
    /// with what the point is on.
    pub velocity: [f32; 3],
    /// The ticks of the clip it gives them off between.
    pub from: f32,
    pub to: f32,
    /// One particle each so many ticks.
    pub every: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bone {
    Root,
    Head,
    Torso,
    RightArm,
    LeftArm,
    RightLeg,
    LeftLeg,
}
pub const BONES: usize = 7;
const BONE_NAMES: [(&str, Bone); BONES] = [
    ("root", Bone::Root),
    ("head", Bone::Head),
    ("torso", Bone::Torso),
    ("right_arm", Bone::RightArm),
    ("left_arm", Bone::LeftArm),
    ("right_leg", Bone::RightLeg),
    ("left_leg", Bone::LeftLeg),
];
impl Bone {
    pub const ALL: [Self; BONES] = [
        Self::Root,
        Self::Head,
        Self::Torso,
        Self::RightArm,
        Self::LeftArm,
        Self::RightLeg,
        Self::LeftLeg,
    ];

    pub fn name(self) -> &'static str {
        BONE_NAMES[self as usize].0
    }
}

/// What a track moves: one of the player's bones, a model of the clip's as a whole, or one of
/// that model's bones. Models and their bones are counted as the clip and the model list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Bone(Bone),
    Model(usize),
    ModelBone(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Rot,
    Pos,
    Bend,
    Scale,
}
impl Channel {
    pub const ALL: [Self; 4] = [Self::Rot, Self::Pos, Self::Bend, Self::Scale];

    pub fn name(self) -> &'static str {
        match self {
            Self::Rot => "rot",
            Self::Pos => "pos",
            Self::Bend => "bend",
            Self::Scale => "scale",
        }
    }

    /// Whether `target` has this channel: the root and the head do not bend, the torso does
    /// not scale, and a model's bones turn, move and scale.
    pub fn fits(self, target: Target) -> bool {
        match (self, target) {
            (Self::Rot | Self::Pos, _) => true,
            (Self::Bend, Target::Bone(bone)) => !matches!(bone, Bone::Root | Bone::Head),
            (Self::Scale, Target::Bone(bone)) => bone != Bone::Torso,
            (Self::Bend, _) => false,
            (Self::Scale, _) => true,
        }
    }

    /// The value a bone has on this channel with nothing keyed.
    pub fn rest(self) -> [f32; 3] {
        match self {
            Self::Scale => [1.; 3],
            _ => [0.; 3],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Linear,
    In,
    Out,
    InOut,
    Step,
}
impl Ease {
    pub const ALL: [Self; 5] = [Self::Linear, Self::In, Self::Out, Self::InOut, Self::Step];

    pub fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::In => "in",
            Self::Out => "out",
            Self::InOut => "in_out",
            Self::Step => "step",
        }
    }

    fn apply(self, t: f32) -> f32 {
        match self {
            Self::Linear => t,
            Self::In => t * t,
            Self::Out => 1. - (1. - t) * (1. - t),
            Self::InOut => t * t * (3. - 2. * t),
            Self::Step => 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub tick: f32,
    /// Degrees for `rot` and `bend`, model pixels for `pos`, factors for `scale`.
    pub value: [f32; 3],
    /// The way into this key from the one before.
    pub ease: Ease,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub target: Target,
    pub channel: Channel,
    /// In tick order, at least one.
    keys: Vec<Key>,
}
impl Track {
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    fn sample(&self, tick: f32) -> [f32; 3] {
        let next = self.keys.partition_point(|key| key.tick <= tick);
        let Some(to) = self.keys.get(next) else {
            return self.keys[next - 1].value;
        };
        let Some(from) = next.checked_sub(1).map(|i| self.keys[i]) else {
            return to.value;
        };
        let t = to
            .ease
            .apply((tick - from.tick) / (to.tick - from.tick).max(f32::EPSILON));
        std::array::from_fn(|i| from.value[i] + (to.value[i] - from.value[i]) * t)
    }
}

/// What a clip asks of one bone at one moment; `None` leaves the vanilla motion alone.
/// Angles are in radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BonePose {
    pub rot: Option<[f32; 3]>,
    pub pos: Option<[f32; 3]>,
    /// The fold's angle, its hinge's turn about the bone, and the folded half's twist.
    pub bend: Option<[f32; 3]>,
    pub scale: Option<[f32; 3]>,
}
impl BonePose {
    /// The pose `t` of the way from this one to `to`, on the channels both have; `to`'s own
    /// on the rest.
    fn mix(&self, to: &Self, t: f32) -> Self {
        let mix = |from: Option<[f32; 3]>, to: Option<[f32; 3]>| match (from, to) {
            (Some(from), Some(to)) => {
                Some(std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t))
            }
            (_, to) => to,
        };
        Self {
            rot: mix(self.rot, to.rot),
            pos: mix(self.pos, to.pos),
            bend: mix(self.bend, to.bend),
            scale: mix(self.scale, to.scale),
        }
    }

    fn set(&mut self, channel: Channel, value: [f32; 3], model: bool) {
        match channel {
            Channel::Rot => self.rot = Some(value.map(f32::to_radians)),
            Channel::Pos => self.pos = Some(value),
            Channel::Bend => self.bend = Some(value.map(f32::to_radians)),
            // A model's bone may shrink to nothing, which hides it.
            Channel::Scale if model => self.scale = Some(value.map(|v| v.clamp(0., 16.))),
            Channel::Scale => self.scale = Some(value.map(|v| v.clamp(0.05, 8.))),
        }
    }
}

/// One of a clip's models at one moment: the model as a whole, then each of its bones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelPose {
    pub root: BonePose,
    pub bones: Vec<BonePose>,
}

/// A model with where it rides and how it is posed.
#[derive(Clone, Debug)]
pub struct PosedModel {
    pub model: Arc<Model>,
    pub socket: Socket,
    pub pose: ModelPose,
}

/// A sampled clip with how far it has faded in (0 to 1).
#[derive(Clone, Debug)]
pub struct Pose {
    pub weight: f32,
    /// How much of the root's offset over the ground there is (0 to 1): `weight`, but for a
    /// clip that ended away from where it began, whose player walks back.
    pub ground: f32,
    /// The swing of the legs walking back, in radians: the right leg's, the left's opposite.
    pub stride: f32,
    pub bones: [BonePose; BONES],
    /// Whether the head's rotation adds to where the player looks, or replaces it.
    pub head_follows_look: bool,
    /// Whether the torso's bend takes the head and the arms with it.
    pub waist_carries: bool,
    /// The clip's models as they stand at this moment.
    pub models: Vec<PosedModel>,
    /// The points that give particles off: what each moves with, where at rest, and the way
    /// its particles set off.
    pub emitters: Vec<(Target, [f32; 3], [f32; 3])>,
}
impl Pose {
    pub fn bone(&self, bone: Bone) -> &BonePose {
        &self.bones[bone as usize]
    }
}

/// A model as one clip uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Attached {
    /// The clip's name for it, which its tracks go by.
    pub name: String,
    pub model: Arc<Model>,
    /// The part of the player its loose root bones ride on.
    pub socket: Socket,
    /// Its name in the models folder, when it was read from there.
    pub file: Option<String>,
}

/// Where a clip's `file` models come from.
pub trait ModelFiles {
    fn model(&self, file: &str) -> Result<Arc<Model>>;

    /// The models there are to look through, for a file that names none: those of the models
    /// folder.
    fn names(&self) -> Vec<String> {
        Vec::new()
    }
}

/// No files: a clip from another player, or built in, carries its models itself.
pub struct Bundled;
impl ModelFiles for Bundled {
    fn model(&self, file: &str) -> Result<Arc<Model>> {
        bail!("model file {file:?} is not bundled with the emote")
    }
}

/// The models folder beside the clips. A file is read once however many clips use it.
pub struct ModelFolder {
    folder: PathBuf,
    read: RefCell<BTreeMap<String, Result<Arc<Model>, String>>>,
}
impl ModelFolder {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            read: RefCell::new(BTreeMap::new()),
        }
    }

    /// The models in the folder, by the name a clip's `file` gives them.
    pub fn names(&self) -> Vec<String> {
        let Ok(entries) = crate::fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| Some(entry.ok()?.file_name().to_str()?.to_owned()))
            .filter_map(|name| {
                let stem = name
                    .strip_suffix(".geo.json")
                    .or_else(|| name.strip_suffix(".json"))?;
                valid_name(stem).then(|| stem.to_owned())
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    fn read(&self, file: &str) -> Result<Model> {
        ensure!(valid_name(file), "model file name {file:?} is not allowed");
        let geometry = [format!("{file}.geo.json"), format!("{file}.json")]
            .iter()
            .find_map(|name| crate::fs::read_to_string(self.folder.join(name)).ok())
            .with_context(|| format!("models/{file}.geo.json is missing"))?;
        let geometry: Value = serde_json::from_str(&geometry)
            .with_context(|| format!("models/{file}.geo.json is not valid JSON"))?;
        let texture = crate::fs::read(self.folder.join(format!("{file}.png")))
            .with_context(|| format!("models/{file}.png is missing"))?;
        Model::parse(&geometry, Texture::from_png(&texture)?)
            .with_context(|| format!("models/{file}.geo.json"))
    }
}
impl ModelFiles for ModelFolder {
    fn names(&self) -> Vec<String> {
        ModelFolder::names(self)
    }

    fn model(&self, file: &str) -> Result<Arc<Model>> {
        self.read
            .borrow_mut()
            .entry(file.to_owned())
            .or_insert_with(|| {
                self.read(file)
                    .map(Arc::new)
                    .map_err(|error| format!("{error:#}"))
            })
            .clone()
            .map_err(anyhow::Error::msg)
    }
}

/// A clip's name for a model, or a model's file name: letters, digits, `_` and `-`, so it is
/// no path and no bone of the player's, and can be told from its bones after a dot.
pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !BONE_NAMES.iter().any(|(bone, _)| *bone == name)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The file's stem, or the built-in's name.
    pub id: String,
    pub name: String,
    pub length: f32,
    pub looping: bool,
    /// Where a looping clip returns to, so it can have a lead-in.
    pub loop_start: f32,
    /// Rests on its last pose once it is through, until it is stopped.
    pub hold: bool,
    /// For a clip that holds: chosen again, it plays again from `loop_start`.
    pub replay: bool,
    pub particles: Vec<Emitter>,
    /// How its own player sees it in first person.
    pub first_person: FirstPerson,
    pub fade_in: f32,
    pub fade_out: f32,
    /// Walking, jumping or being pushed ends the clip.
    pub cancel_on_move: bool,
    pub head_follows_look: bool,
    /// Whether the torso's bend takes the head and the arms with it.
    pub waist_carries: bool,
    tracks: Vec<Track>,
    pub models: Vec<Attached>,
    /// The clip's JSON as it is sent to other players' clients, with its models in it.
    pub source: Arc<str>,
}
impl Clip {
    /// A clip from any format this client reads: its own, Emotecraft's, or Player Animation
    /// Library's. Its models must
    /// be in the text, as they are in a clip another player sent.
    pub fn parse(id: &str, text: &str) -> Result<Self> {
        Self::parse_with(id, text, &Bundled)
    }

    /// `parse`, with the models folder to read a clip's `file` models from.
    pub fn parse_with(id: &str, text: &str, files: &dyn ModelFiles) -> Result<Self> {
        let mut clips = Self::parse_all(id, text, files)?;
        Ok(clips.swap_remove(0))
    }

    /// Every clip of a file, at least one: a Player Animation Library file may hold several
    /// animations, the first of which takes `id` and the others ids made from it.
    pub fn parse_all(id: &str, text: &str, files: &dyn ModelFiles) -> Result<Vec<Self>> {
        let json: Value = serde_json::from_str(text).context("Emote is not valid JSON")?;
        if json["animations"].is_object() {
            let mut clips =
                pal::import(id, &json, files).context("Player Animation Library animation")?;
            // What goes out is the clip as this client writes it: one animation of the file,
            // with its curves laid out, for a client that knows nothing of the file's format.
            for clip in &mut clips {
                clip.source = Arc::from(clip.to_json(true));
            }
            return Ok(clips);
        }
        let mut clip = Self::parse_json(id, &json, files)?;
        // Another client has no models folder: what goes out carries the models themselves.
        clip.source = if clip.models.iter().any(|model| model.file.is_some()) {
            Arc::from(clip.to_json(true))
        } else {
            Arc::from(text)
        };
        Ok(vec![clip])
    }

    /// An empty clip, for the editor to fill.
    pub fn blank(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: display_name(name),
            length: 40.,
            looping: false,
            loop_start: 0.,
            hold: false,
            replay: false,
            particles: Vec::new(),
            first_person: FirstPerson::No,
            fade_in: 3.,
            fade_out: 4.,
            cancel_on_move: true,
            head_follows_look: true,
            waist_carries: true,
            tracks: Vec::new(),
            models: Vec::new(),
            source: Arc::from(""),
        }
    }

    fn parse_json(id: &str, json: &Value, files: &dyn ModelFiles) -> Result<Self> {
        if json["emote"].is_object() {
            return emotecraft::import(id, json).context("Emotecraft emote");
        }
        // A Blockbench export of the wrong thing: the player it was animated on, without the
        // animation.
        ensure!(
            json["minecraft:geometry"].is_null(),
            "This is a model, not an animation: in Blockbench, export the animation              (Animation > Export Animations) and use that file"
        );
        let format = json["format"].as_u64().context("Emote has no format")?;
        ensure!(
            format == FORMAT,
            "Emote format {format} is not supported (this client reads {FORMAT})"
        );
        let number = |key: &str, default: f32| -> Result<f32> {
            match &json[key] {
                Value::Null => Ok(default),
                value => value
                    .as_f64()
                    .map(|v| v as f32)
                    .filter(|v| v.is_finite() && *v >= 0.)
                    .with_context(|| format!("Emote {key} must be a number, 0 or more")),
            }
        };
        let flag = |key: &str, default: bool| -> Result<bool> {
            match &json[key] {
                Value::Null => Ok(default),
                value => value
                    .as_bool()
                    .with_context(|| format!("Emote {key} must be true or false")),
            }
        };
        let mut models: Vec<Attached> = Vec::new();
        if let Some(listed) = json["models"].as_object() {
            ensure!(
                listed.len() <= MAX_MODELS,
                "Emote brings more than {MAX_MODELS} models"
            );
            for (name, entry) in listed {
                ensure!(valid_name(name), "Emote model name {name:?} is not allowed");
                models.push(
                    parse_model(name, entry, files)
                        .with_context(|| format!("Emote model {name}"))?,
                );
            }
        }
        let mut tracks = Vec::new();
        let mut last_key = 0_f32;
        if let Some(bones) = json["bones"].as_object() {
            for (bone_name, channels) in bones {
                let Some(target) = target_named(bone_name, &models) else {
                    continue;
                };
                let channels = channels
                    .as_object()
                    .with_context(|| format!("Emote bone {bone_name} must be an object"))?;
                for (channel_name, keys) in channels {
                    let Some(channel) = Channel::ALL
                        .into_iter()
                        .find(|channel| channel.name() == channel_name && channel.fits(target))
                    else {
                        continue;
                    };
                    let keys = parse_keys(keys, channel)
                        .with_context(|| format!("Emote track {bone_name}.{channel_name}"))?;
                    last_key = last_key.max(keys.last().map_or(0., |key| key.tick));
                    tracks.push(Track {
                        target,
                        channel,
                        keys,
                    });
                }
            }
        }
        ensure!(
            !tracks.is_empty() || !models.is_empty(),
            "Emote moves no bone this client knows"
        );
        let length = number("length", last_key)?;
        ensure!(length > 0., "Emote length must be more than 0");
        let looping = flag("loop", false)?;
        let hold = !looping && flag("hold", false)?;
        let replay = hold && flag("replay", false)?;
        let loop_start = number("loop_start", 0.)?;
        ensure!(
            !(looping || replay) || loop_start < length,
            "Emote loop_start must be before its length"
        );
        let mut particles = Vec::new();
        for entry in json["particles"].as_array().into_iter().flatten() {
            ensure!(
                particles.len() < MAX_EMITTERS,
                "Emote has more than {MAX_EMITTERS} particles"
            );
            // A kind or a model this version does not know is skipped, as a bone is.
            let particle = entry["kind"].as_str().and_then(|kind| {
                Particle::ALL
                    .iter()
                    .find(|(name, _)| *name == kind)
                    .map(|(_, particle)| *particle)
            });
            let on = entry["on"]
                .as_str()
                .and_then(|name| target_named(name, &models));
            let (Some(particle), Some(on)) = (particle, on) else {
                continue;
            };
            let part = |i: usize| entry["at"][i].as_f64().unwrap_or(0.) as f32;
            let time = |key: &str, default: f32| {
                let value = entry[key].as_f64().map_or(default, |v| v as f32);
                if value.is_finite() { value } else { default }
            };
            let at = [part(0), 24. - part(1), part(2)];
            ensure!(
                at.iter().all(|v| v.is_finite() && v.abs() <= 2048.),
                "Emote particle is out of range"
            );
            let speed = |i: usize| entry["velocity"][i].as_f64().unwrap_or(0.) as f32;
            let velocity = [speed(0), -speed(1), speed(2)].map(|v| v + 0.);
            ensure!(
                velocity.iter().all(|v| v.is_finite() && v.abs() <= 16.),
                "Emote particle is out of range"
            );
            particles.push(Emitter {
                particle,
                on,
                at,
                velocity,
                from: time("from", 0.),
                to: time("to", length),
                every: time("every", 4.).max(1.),
            });
        }
        Ok(Self {
            id: id.to_owned(),
            name: json["name"]
                .as_str()
                .map_or_else(|| id.to_owned(), display_name),
            length,
            looping,
            loop_start,
            hold,
            replay,
            particles,
            first_person: match &json["first_person"] {
                Value::Bool(true) => FirstPerson::Hands,
                Value::String(what) if what == "hands" => FirstPerson::Hands,
                Value::String(what) if what == "head" => FirstPerson::Head,
                Value::String(what) if what == "body" => FirstPerson::Body,
                // A way of seeing it this version does not know is none.
                _ => FirstPerson::No,
            },
            fade_in: number("fade_in", 3.)?,
            fade_out: number("fade_out", 4.)?,
            cancel_on_move: flag("cancel_on_move", true)?,
            head_follows_look: flag("head_follows_look", true)?,
            waist_carries: flag("waist_carries", true)?,
            tracks,
            models,
            source: Arc::from(""),
        })
    }

    /// Whether the clip is over at its length: it neither loops nor holds its last pose.
    pub fn ends(&self) -> bool {
        !self.looping && !self.hold
    }

    /// The moment of the clip `ticks` after it began: a looping clip wraps, another holds its
    /// end.
    fn tick_at(&self, ticks: f32) -> f32 {
        if self.looping && ticks >= self.length {
            self.loop_start + (ticks - self.loop_start) % (self.length - self.loop_start)
        } else {
            ticks.clamp(0., self.length)
        }
    }

    /// The player's bones `ticks` after the clip began.
    pub fn sample(&self, ticks: f32) -> [BonePose; BONES] {
        let tick = self.tick_at(ticks);
        let mut bones = [BonePose::default(); BONES];
        for track in &self.tracks {
            if let Target::Bone(bone) = track.target {
                bones[bone as usize].set(track.channel, track.sample(tick), false);
            }
        }
        bones
    }

    /// The clip's models `ticks` after it began, in the order of `models`.
    pub fn sample_models(&self, ticks: f32) -> Vec<PosedModel> {
        if self.models.is_empty() {
            return Vec::new();
        }
        let tick = self.tick_at(ticks);
        let mut poses: Vec<PosedModel> = self
            .models
            .iter()
            .map(|attached| PosedModel {
                model: attached.model.clone(),
                socket: attached.socket,
                pose: ModelPose {
                    root: BonePose::default(),
                    bones: vec![BonePose::default(); attached.model.bones.len()],
                },
            })
            .collect();
        for track in &self.tracks {
            let pose = match track.target {
                Target::Model(model) => poses.get_mut(model).map(|posed| &mut posed.pose.root),
                Target::ModelBone(model, bone) => poses
                    .get_mut(model)
                    .and_then(|posed| posed.pose.bones.get_mut(bone)),
                Target::Bone(_) => None,
            };
            if let Some(pose) = pose {
                pose.set(track.channel, track.sample(tick), true);
            }
        }
        poses
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn track(&self, target: Target, channel: Channel) -> Option<&Track> {
        self.tracks
            .iter()
            .find(|track| track.target == target && track.channel == channel)
    }

    /// The value `target` has on `channel` at `tick`, in the units keys are written in: the
    /// track's, or the channel's rest where nothing is keyed.
    pub fn value_at(&self, target: Target, channel: Channel, tick: f32) -> [f32; 3] {
        self.track(target, channel)
            .map_or(channel.rest(), |track| track.sample(tick))
    }

    /// The key of `target`'s `channel` at `tick`, if one is there.
    pub fn key_at(&self, target: Target, channel: Channel, tick: f32) -> Option<Key> {
        self.track(target, channel)?
            .keys
            .iter()
            .copied()
            .find(|key| (key.tick - tick).abs() < 1e-3)
    }

    /// Puts a key at `tick`, in place of the one there if there is one. With no `ease` the key
    /// there keeps its own and a new one eases in and out.
    pub fn set_key(
        &mut self,
        target: Target,
        channel: Channel,
        tick: f32,
        value: [f32; 3],
        ease: Option<Ease>,
    ) {
        if !channel.fits(target) || !tick.is_finite() || !value.iter().all(|v| v.is_finite()) {
            return;
        }
        let tick = tick.max(0.);
        let index = match self
            .tracks
            .iter()
            .position(|track| track.target == target && track.channel == channel)
        {
            Some(index) => index,
            None => {
                self.tracks.push(Track {
                    target,
                    channel,
                    keys: Vec::new(),
                });
                self.tracks.len() - 1
            }
        };
        let keys = &mut self.tracks[index].keys;
        match keys.iter_mut().find(|key| (key.tick - tick).abs() < 1e-3) {
            Some(key) => {
                key.value = value;
                key.ease = ease.unwrap_or(key.ease);
            }
            None => {
                let at = keys.partition_point(|key| key.tick < tick);
                keys.insert(
                    at,
                    Key {
                        tick,
                        value,
                        ease: ease.unwrap_or(Ease::InOut),
                    },
                );
            }
        }
    }

    /// Takes the key at `tick` away, and the track with its last key. False when none is there.
    pub fn remove_key(&mut self, target: Target, channel: Channel, tick: f32) -> bool {
        let Some(index) = self
            .tracks
            .iter()
            .position(|track| track.target == target && track.channel == channel)
        else {
            return false;
        };
        let keys = &mut self.tracks[index].keys;
        let Some(at) = keys.iter().position(|key| (key.tick - tick).abs() < 1e-3) else {
            return false;
        };
        keys.remove(at);
        if keys.is_empty() {
            self.tracks.remove(index);
        }
        true
    }

    /// Moves the key at `from` to `to`, over the key there if there is one.
    pub fn move_key(&mut self, target: Target, channel: Channel, from: f32, to: f32) -> bool {
        let Some(key) = self.key_at(target, channel, from) else {
            return false;
        };
        if (from - to).abs() < 1e-3 {
            return true;
        }
        self.remove_key(target, channel, from);
        self.remove_key(target, channel, to);
        self.set_key(target, channel, to, key.value, Some(key.ease));
        true
    }

    /// Brings `model` into the clip under `name`. Fails when the name is taken or the clip is
    /// full.
    pub fn attach_model(
        &mut self,
        name: &str,
        model: Arc<Model>,
        socket: Socket,
        file: Option<String>,
    ) -> Result<usize> {
        ensure!(valid_name(name), "Model name {name:?} is not allowed");
        ensure!(
            self.models.len() < MAX_MODELS,
            "An emote brings at most {MAX_MODELS} models"
        );
        ensure!(
            !self.models.iter().any(|attached| attached.name == name),
            "The emote already has a model named {name}"
        );
        self.models.push(Attached {
            name: name.to_owned(),
            model,
            socket,
            file,
        });
        Ok(self.models.len() - 1)
    }

    /// Takes a model and its tracks out of the clip.
    pub fn detach_model(&mut self, index: usize) {
        if index >= self.models.len() {
            return;
        }
        self.models.remove(index);
        self.tracks.retain_mut(|track| match &mut track.target {
            Target::Bone(_) => true,
            Target::Model(model) | Target::ModelBone(model, _) => {
                if *model == index {
                    return false;
                }
                if *model > index {
                    *model -= 1;
                }
                true
            }
        });
    }

    /// Makes the clip come round: over its last `blend` ticks every bone is brought to where
    /// it is at the start, and the clip is set to loop from there.
    pub fn close_loop(&mut self, blend: f32) {
        let length = self.length;
        let from = (length - blend.max(1.)).max(0.).ceil();
        for track in &mut self.tracks {
            let (first, last) = (track.sample(0.), track.sample(length));
            // Where the clip started, written as the end would write it, so that the blend
            // goes the short way there. It is chosen once for the track: chosen key by key,
            // a value halfway between two ways of writing it would take one and its
            // neighbour the other, a whole turn apart.
            let mut target = first;
            if track.channel == Channel::Bend {
                // A fold is the same fold with its angle the other way and its hinge half a
                // turn round, and a motion that winds its hinge ends on that form.
                let apart = |turn: f32| {
                    let apart = (last[1] - turn).rem_euclid(360.);
                    apart.min(360. - apart)
                };
                let far = |form: [f32; 3]| (last[0] - form[0]).abs() + apart(form[1]);
                let mirrored = [-first[0], first[1] + 180., first[2]];
                if far(mirrored) < far(first) {
                    target = mirrored;
                }
            }
            let angles = match track.channel {
                Channel::Rot => 0..3,
                Channel::Bend => 1..3,
                Channel::Pos | Channel::Scale => 0..0,
            };
            for axis in angles {
                target[axis] += ((last[axis] - target[axis]) / 360.).round() * 360.;
            }
            let mut blended = Vec::new();
            let mut tick = from;
            loop {
                let share = ((tick - from) / (length - from).max(f32::EPSILON)).clamp(0., 1.);
                let share = share * share * (3. - 2. * share);
                let value = track.sample(tick);
                blended.push(Key {
                    tick,
                    value: std::array::from_fn(|axis| {
                        // To the hundredth, as a file keeps it.
                        ((value[axis] + (target[axis] - value[axis]) * share) * 100.).round() / 100.
                    }),
                    ease: Ease::Linear,
                });
                if tick >= length {
                    break;
                }
                tick = (tick + 1.).min(length);
            }
            track.keys.retain(|key| key.tick < from);
            track.keys.extend(blended);
        }
        self.looping = true;
        self.loop_start = 0.;
    }

    /// The name a target's tracks are filed under: a bone's, a model's, or `model.bone`.
    pub fn target_name(&self, target: Target) -> Option<String> {
        Some(match target {
            Target::Bone(bone) => bone.name().to_owned(),
            Target::Model(model) => self.models.get(model)?.name.clone(),
            Target::ModelBone(model, bone) => {
                let attached = self.models.get(model)?;
                format!("{}.{}", attached.name, attached.model.bones.get(bone)?.name)
            }
        })
    }

    /// The clip as a file: its settings, its models (by `file` where they came from the models
    /// folder, unless `bundled`, which writes every model out in full), then each bone's keys
    /// a line apiece.
    pub fn to_json(&self, bundled: bool) -> String {
        let quote = |text: &str| serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
        let mut out = String::from("{\n");
        let mut field = |key: &str, value: String| {
            out.push_str(&format!("  \"{key}\": {value},\n"));
        };
        field("format", FORMAT.to_string());
        field("name", quote(&self.name));
        field("length", number_text(self.length));
        if self.looping {
            field("loop", "true".into());
            if self.loop_start != 0. {
                field("loop_start", number_text(self.loop_start));
            }
        } else if self.hold {
            field("hold", "true".into());
            if self.replay {
                field("replay", "true".into());
                if self.loop_start != 0. {
                    field("loop_start", number_text(self.loop_start));
                }
            }
        }
        field("fade_in", number_text(self.fade_in));
        field("fade_out", number_text(self.fade_out));
        if !self.cancel_on_move {
            field("cancel_on_move", "false".into());
        }
        if !self.head_follows_look {
            field("head_follows_look", "false".into());
        }
        if !self.waist_carries {
            field("waist_carries", "false".into());
        }
        match self.first_person {
            FirstPerson::No => {}
            FirstPerson::Hands => field("first_person", "true".into()),
            FirstPerson::Head => field("first_person", "\"head\"".into()),
            FirstPerson::Body => field("first_person", "\"body\"".into()),
        }
        if !self.models.is_empty() {
            let models: Vec<String> = self
                .models
                .iter()
                .map(|attached| {
                    let mut entry = serde_json::Map::new();
                    match &attached.file {
                        Some(file) if !bundled => {
                            entry.insert("file".into(), Value::String(file.clone()));
                        }
                        _ => {
                            entry.insert("geometry".into(), attached.model.geometry_json());
                            entry.insert(
                                "texture".into(),
                                Value::String(attached.model.texture.base64()),
                            );
                        }
                    }
                    if attached.socket != Socket::Root {
                        entry.insert(
                            "attach".into(),
                            Value::String(attached.socket.name().into()),
                        );
                    }
                    format!("    {}: {}", quote(&attached.name), Value::Object(entry))
                })
                .collect();
            field("models", format!("{{\n{}\n  }}", models.join(",\n")));
        }
        let particles: Vec<String> = self
            .particles
            .iter()
            .filter_map(|emitter| {
                let kind = Particle::ALL
                    .iter()
                    .find(|(_, particle)| *particle == emitter.particle)?
                    .0;
                let [x, y, z] = emitter.at;
                let velocity = if emitter.velocity == [0.; 3] {
                    String::new()
                } else {
                    let [x, y, z] = emitter.velocity;
                    format!(
                        ", \"velocity\": [{}, {}, {}]",
                        number_text(x),
                        number_text(-y + 0.),
                        number_text(z)
                    )
                };
                Some(format!(
                    "    {{\"kind\": {}, \"on\": {}, \"at\": [{}, {}, {}], \"from\": {}, \"to\": {}, \"every\": {}{velocity}}}",
                    quote(kind),
                    quote(&self.target_name(emitter.on)?),
                    number_text(x),
                    number_text(24. - y),
                    number_text(z),
                    number_text(emitter.from),
                    number_text(emitter.to),
                    number_text(emitter.every),
                ))
            })
            .collect();
        if !particles.is_empty() {
            field("particles", format!("[\n{}\n  ]", particles.join(",\n")));
        }
        // Tracks grouped by what they move, in the order the targets are met.
        let mut targets: Vec<Target> = Vec::new();
        for track in &self.tracks {
            if !targets.contains(&track.target) {
                targets.push(track.target);
            }
        }
        let bones: Vec<String> = targets
            .into_iter()
            .filter_map(|target| {
                let name = self.target_name(target)?;
                let channels: Vec<String> = self
                    .tracks
                    .iter()
                    .filter(|track| track.target == target)
                    .map(|track| {
                        let keys: Vec<String> = track
                            .keys
                            .iter()
                            .map(|key| {
                                let value = match track.channel {
                                    Channel::Scale
                                        if key.value[0] == key.value[1]
                                            && key.value[1] == key.value[2] =>
                                    {
                                        number_text(key.value[0])
                                    }
                                    _ => format!("[{}]", key.value.map(number_text).join(", ")),
                                };
                                let ease = match key.ease {
                                    Ease::Linear => String::new(),
                                    ease => format!(", \"ease\": \"{}\"", ease.name()),
                                };
                                format!(
                                    "        {{\"t\": {}, \"v\": {value}{ease}}}",
                                    number_text(key.tick)
                                )
                            })
                            .collect();
                        format!(
                            "      \"{}\": [\n{}\n      ]",
                            track.channel.name(),
                            keys.join(",\n")
                        )
                    })
                    .collect();
                Some(format!(
                    "    {}: {{\n{}\n    }}",
                    quote(&name),
                    channels.join(",\n")
                ))
            })
            .collect();
        out.push_str(&format!(
            "  \"bones\": {{\n{}\n  }}\n}}\n",
            bones.join(",\n")
        ));
        out
    }
}

/// A number as a clip file writes it: whole when it is whole, else to four places.
fn number_text(value: f32) -> String {
    let rounded = (f64::from(value) * 10_000.).round() / 10_000.;
    if rounded.fract() == 0. {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

/// What a `bones` key moves: a player's bone, a model, or `model.bone`.
fn target_named(name: &str, models: &[Attached]) -> Option<Target> {
    if let Some(&(_, bone)) = BONE_NAMES.iter().find(|(known, _)| *known == name) {
        return Some(Target::Bone(bone));
    }
    let (model_name, bone_name) = match name.split_once('.') {
        Some((model, bone)) => (model, Some(bone)),
        None => (name, None),
    };
    let model = models
        .iter()
        .position(|attached| attached.name == model_name)?;
    match bone_name {
        None => Some(Target::Model(model)),
        Some(bone_name) => {
            let bone = models[model].model.bone(bone_name)?;
            // A bone that is one of the player's moves as the player does.
            models[model].model.bones[bone]
                .bound
                .is_none()
                .then_some(Target::ModelBone(model, bone))
        }
    }
}

fn parse_model(name: &str, entry: &Value, files: &dyn ModelFiles) -> Result<Attached> {
    let socket = match &entry["attach"] {
        Value::Null => Socket::Root,
        attach => attach
            .as_str()
            .and_then(Socket::named)
            .context("attach is not a part of the player")?,
    };
    let (model, file) = match entry["file"].as_str() {
        Some(file) => (files.model(file)?, Some(file.to_owned())),
        None => {
            ensure!(
                entry["geometry"].is_object(),
                "has neither a file nor its geometry"
            );
            let texture = entry["texture"]
                .as_str()
                .context("has geometry but no texture")?;
            let model = Model::parse(&entry["geometry"], Texture::from_base64(texture)?)?;
            (Arc::new(model), None)
        }
    };
    Ok(Attached {
        name: name.to_owned(),
        model,
        socket,
        file,
    })
}

/// A name as the wheel can draw it.
pub fn display_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && *c != '§')
        .take(24)
        .collect()
}

fn parse_keys(keys: &Value, channel: Channel) -> Result<Vec<Key>> {
    let keys = keys.as_array().context("must be a list of keys")?;
    ensure!(!keys.is_empty(), "has no keys");
    let mut parsed: Vec<Key> = Vec::with_capacity(keys.len());
    for key in keys {
        let tick = key["t"].as_f64().context("key has no time t")? as f32;
        ensure!(tick.is_finite() && tick >= 0., "key time must be 0 or more");
        ensure!(
            parsed.last().is_none_or(|last| last.tick < tick),
            "keys must be in time order"
        );
        let mut value = [0.; 3];
        match (&key["v"], channel) {
            (Value::Number(number), Channel::Bend) => {
                value[0] = number.as_f64().unwrap_or(0.) as f32
            }
            (Value::Number(number), Channel::Scale) => {
                value = [number.as_f64().unwrap_or(1.) as f32; 3]
            }
            (Value::Array(list), _) => {
                let fits = match channel {
                    Channel::Bend => (1..=3).contains(&list.len()),
                    _ => list.len() == 3,
                };
                ensure!(
                    fits,
                    "key value needs {} numbers",
                    if channel == Channel::Bend {
                        "1 to 3"
                    } else {
                        "3"
                    }
                );
                for (slot, number) in value.iter_mut().zip(list) {
                    *slot = number.as_f64().context("key value must be numbers")? as f32;
                }
            }
            _ => bail!("key has no value v"),
        }
        ensure!(
            value.iter().all(|v| v.is_finite()),
            "key value is out of range"
        );
        let ease = match key["ease"].as_str() {
            None => Ease::Linear,
            // A later version's curve: the plain one is the closest this client has.
            Some(name) => Ease::ALL
                .into_iter()
                .find(|ease| ease.name() == name)
                .unwrap_or(Ease::Linear),
        };
        parsed.push(Key { tick, value, ease });
    }
    Ok(parsed)
}

/// How a clip's time runs for one player.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Run {
    /// Played once from its start, fading in and out.
    Live,
    /// The wheel's preview: at full weight, a one-shot clip replaying after a pause at its end.
    Preview,
    /// The editor's: held at this tick at full weight.
    Held(f32),
}

/// The walk back to where a clip began, from where it left its player.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WalkBack {
    /// When it sets off, in ticks since the clip began: the clip rests at this moment.
    from: f32,
    /// How long it takes, in ticks.
    ticks: f32,
    /// How far it is, in model pixels.
    distance: f32,
    /// How much of the clip's offset was showing as it set off (a clip stopped while fading
    /// in had not gone all the way).
    shown: f32,
}

/// A clip being played by one player.
#[derive(Clone, Debug)]
pub struct Playing {
    pub clip: Arc<Clip>,
    started: Instant,
    stopped: Option<Instant>,
    run: Run,
    /// A clip played again: the tick it held at, which it comes from, and when.
    blend: Option<(f32, Instant)>,
}
impl Playing {
    pub fn new(clip: Arc<Clip>, now: Instant) -> Self {
        Self {
            clip,
            started: now,
            stopped: None,
            run: Run::Live,
            blend: None,
        }
    }

    /// The clip as the wheel shows it, running since `started`.
    pub fn preview(clip: Arc<Clip>, started: Instant) -> Self {
        Self {
            clip,
            started,
            stopped: None,
            run: Run::Preview,
            blend: None,
        }
    }

    /// The clip as the editor shows it: still, at `tick`.
    pub fn held(clip: Arc<Clip>, tick: f32, now: Instant) -> Self {
        Self {
            clip,
            started: now,
            stopped: None,
            run: Run::Held(tick),
            blend: None,
        }
    }

    /// Starts fading out; the clip keeps moving until it is `finished`, or rests while its
    /// player walks back to where it began (`walk_back`). A held clip plays backwards to its
    /// start instead; one that replays, from no farther on than where it does, for what comes
    /// after is another puff.
    pub fn stop(&mut self, now: Instant) {
        if self.stopped.is_some() {
            return;
        }
        if self.run == Run::Live && self.clip.hold && self.ticks(now) > self.clip.loop_start {
            self.replay(now);
        }
        self.stopped = Some(now);
    }

    /// Plays a held clip that replays again from its `loop_start`, coming there from the
    /// pose it is in. Whether it did: another clip, or one being let go, is left alone.
    pub fn replay(&mut self, now: Instant) -> bool {
        if self.run != Run::Live || !self.clip.replay || self.stopped.is_some() {
            return false;
        }
        let held = self.clip.tick_at(self.ticks(now));
        let lead = web_time::Duration::from_secs_f32(self.clip.loop_start / TICKS_PER_SECOND);
        self.blend = Some((held, now));
        self.started = now.checked_sub(lead).unwrap_or(now);
        true
    }

    /// The emitters of the clip that give a particle off between `before` and `now`, as
    /// places in `Clip::particles`.
    pub fn particles(&self, before: Instant, now: Instant) -> Vec<usize> {
        if self.run != Run::Live || self.stopped.is_some() || self.clip.particles.is_empty() {
            return Vec::new();
        }
        let raw = |at: Instant| {
            at.saturating_duration_since(self.started).as_secs_f32() * TICKS_PER_SECOND
        };
        let (earlier, later) = (raw(before), raw(now));
        let tick = self.clip.tick_at(later);
        self.clip
            .particles
            .iter()
            .enumerate()
            .filter(|(_, emitter)| {
                (emitter.from..=emitter.to).contains(&tick)
                    && (later / emitter.every).floor() > (earlier / emitter.every).floor()
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// How far below where they stand the eyes of a player who sees the clip's body in first
    /// person are just now, in blocks: as far as the root has gone down.
    pub fn eye_drop(&self, now: Instant) -> f32 {
        if self.clip.first_person != FirstPerson::Body {
            return 0.;
        }
        let pose = self.pose(now);
        let down = pose.bone(Bone::Root).pos.map_or(0., |[_, y, _]| y);
        // A player's model is drawn at fifteen sixteenths of a pixel to the pixel.
        down * pose.weight * 0.9375 / 16.
    }

    /// Whether a clip that holds its last pose has come to it.
    pub fn resting(&self, now: Instant) -> bool {
        self.clip.hold && self.ticks(now) >= self.clip.length
    }

    /// Whether `stop` was called: the clip is fading out.
    pub fn stopping(&self) -> bool {
        self.stopped.is_some()
    }

    /// Where a held clip that was stopped turned round, in ticks: where it had got to, or its
    /// last key if it was resting past it.
    fn turned(&self) -> Option<f32> {
        if self.run != Run::Live || !self.clip.hold {
            return None;
        }
        let last = self
            .clip
            .tracks
            .iter()
            .filter_map(|track| track.keys.last())
            .fold(0_f32, |last, key| last.max(key.tick));
        Some(self.stopped_at()?.min(last))
    }

    fn ticks(&self, now: Instant) -> f32 {
        let ticks = now.saturating_duration_since(self.started).as_secs_f32() * TICKS_PER_SECOND;
        // A held clip let go runs backwards from where it turned round to its start.
        if let (Some(turned), Some(stopped)) = (self.turned(), self.stopped_at()) {
            return (turned - (ticks - stopped)).max(0.);
        }
        match self.run {
            Run::Held(tick) => tick,
            Run::Preview if !self.clip.looping => ticks % (self.clip.length + PREVIEW_PAUSE),
            _ => ticks,
        }
    }

    fn smooth(weight: f32) -> f32 {
        weight * weight * (3. - 2. * weight)
    }

    fn ramp(elapsed: f32, fade: f32) -> f32 {
        if fade <= 0. {
            1.
        } else {
            (elapsed / fade).clamp(0., 1.)
        }
    }

    /// When the clip was stopped, in ticks since it began.
    fn stopped_at(&self) -> Option<f32> {
        self.stopped.map(|stopped| {
            stopped
                .saturating_duration_since(self.started)
                .as_secs_f32()
                * TICKS_PER_SECOND
        })
    }

    /// The walk back the clip ends with, if where it ends (stopped, or a one-shot clip at its
    /// end) its root is farther than `STRAY` over the ground from where the player stands.
    fn walk_back(&self) -> Option<WalkBack> {
        // A held clip goes back the way it came instead.
        if self.run != Run::Live || self.clip.hold {
            return None;
        }
        let clip = &self.clip;
        let end = clip.ends().then_some(clip.length);
        let from = match (self.stopped_at(), end) {
            (Some(stopped), Some(end)) => stopped.min(end),
            (Some(at), None) | (None, Some(at)) => at,
            (None, None) => return None,
        };
        let [x, _, z] = clip
            .track(Target::Bone(Bone::Root), Channel::Pos)?
            .sample(clip.tick_at(from));
        let shown = Self::smooth(Self::ramp(from, clip.fade_in));
        let distance = x.hypot(z) * shown;
        (distance > STRAY).then(|| WalkBack {
            from,
            ticks: (distance / WALK_PACE).max(clip.fade_out),
            distance,
            shown,
        })
    }

    fn weight(&self, now: Instant) -> f32 {
        if self.run != Run::Live {
            return 1.;
        }
        let ticks = self.ticks(now);
        let clip = &self.clip;
        let mut weight = Self::ramp(ticks, clip.fade_in);
        // Running backwards, a held clip fades out as it faded in.
        if self.turned().is_some() {
            return Self::smooth(weight);
        }
        match self.walk_back() {
            // The pose is let go where the clip rests; the walk brings the player back.
            Some(walk) => weight = weight.min(1. - Self::ramp(ticks - walk.from, clip.fade_out)),
            None => {
                if clip.ends() {
                    weight = weight.min(Self::ramp(clip.length - ticks, clip.fade_out));
                }
                if let Some(stopped) = self.stopped_at() {
                    weight = weight.min(1. - Self::ramp(ticks - stopped, clip.fade_out));
                }
            }
        }
        // Smoothstep, so a pose eases in and out of the vanilla one.
        Self::smooth(weight)
    }

    pub fn finished(&self, now: Instant) -> bool {
        let ticks = self.ticks(now);
        if self.turned().is_some() {
            return ticks <= 0.;
        }
        if let Some(walk) = self.walk_back() {
            return ticks >= walk.from + walk.ticks;
        }
        (self.run == Run::Live && self.clip.ends() && ticks >= self.clip.length)
            || self
                .stopped_at()
                .is_some_and(|stopped| ticks - stopped >= self.clip.fade_out)
    }

    pub fn pose(&self, now: Instant) -> Pose {
        let mut ticks = self.ticks(now);
        let weight = self.weight(now);
        let (mut ground, mut stride) = (weight, 0.);
        if let Some(walk) = self.walk_back()
            && ticks > walk.from
        {
            let gone = Self::smooth(((ticks - walk.from) / walk.ticks).clamp(0., 1.));
            ground = walk.shown * (1. - gone);
            // The legs step with the ground covered, from standing to standing.
            let strides = (walk.distance / STRIDE).round().max(1.);
            stride = (gone * strides * std::f32::consts::TAU).sin()
                * STRIDE_SWING
                * (gone * std::f32::consts::PI).sin().max(0.).sqrt();
            ticks = walk.from;
        }
        let mut bones = self.clip.sample(ticks);
        let mut models = self.clip.sample_models(ticks);
        // Played again, it comes from the pose it held over a few ticks.
        if let Some((held, since)) = self.blend {
            let gone = now.saturating_duration_since(since).as_secs_f32() * TICKS_PER_SECOND;
            if gone < REPLAY_BLEND {
                let t = Self::smooth(gone / REPLAY_BLEND);
                for (bone, from) in bones.iter_mut().zip(self.clip.sample(held)) {
                    *bone = from.mix(bone, t);
                }
                for (posed, from) in models.iter_mut().zip(self.clip.sample_models(held)) {
                    posed.pose.root = from.pose.root.mix(&posed.pose.root, t);
                    for (bone, from) in posed.pose.bones.iter_mut().zip(from.pose.bones) {
                        *bone = from.mix(bone, t);
                    }
                }
            }
        }
        Pose {
            weight,
            ground,
            stride,
            bones,
            head_follows_look: self.clip.head_follows_look,
            waist_carries: self.clip.waist_carries,
            models,
            emitters: self
                .clip
                .particles
                .iter()
                .map(|emitter| (emitter.on, emitter.at, emitter.velocity))
                .collect(),
        }
    }
}

// `BUILT_IN`: every `.json` of `assets/emotes` by file name, listed by the build script.
include!(concat!(env!("OUT_DIR"), "/built_in_emotes.rs"));

/// The clips the wheel offers: the built-in ones, then the player's own.
#[derive(Default)]
pub struct Library {
    pub clips: Vec<Arc<Clip>>,
    /// Why each file that did not load was skipped, for the wheel to show.
    pub problems: Vec<String>,
    /// The models in the models folder, for the editor to offer.
    pub models: Vec<String>,
    /// Other programs' animation files in the folder (`IMPORTS`), for the editor to convert.
    pub imports: Vec<String>,
}
impl Library {
    pub fn built_in() -> Self {
        Self {
            clips: BUILT_IN
                .iter()
                .map(|(id, text)| Arc::new(Clip::parse(id, text).expect("built-in emote")))
                .collect(),
            problems: Vec::new(),
            models: Vec::new(),
            imports: Vec::new(),
        }
    }

    /// Whether `id` is a clip that ships with the client.
    pub fn is_built_in(id: &str) -> bool {
        BUILT_IN.iter().any(|(known, _)| *known == id)
    }

    /// The built-in clips with every `.json` in `folder`, in name order, and the models of its
    /// `models` folder. A file named as a built-in clip takes its place; one that does not load
    /// is noted and skipped.
    pub fn load(folder: &Path) -> Self {
        let mut library = Self::built_in();
        let models = ModelFolder::new(models_folder(folder));
        library.models = models.names();
        let Ok(entries) = crate::fs::read_dir(folder) else {
            return library;
        };
        let has = |path: &Path, extension: &str| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(extension))
        };
        let all: Vec<PathBuf> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .collect();
        library.imports = all
            .iter()
            .filter(|path| IMPORTS.iter().any(|extension| has(path, extension)))
            .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
            .collect();
        library.imports.sort();
        let mut files: Vec<_> = all.into_iter().filter(|path| has(path, "json")).collect();
        files.sort();
        for path in files {
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let clips = crate::fs::read_to_string(&path)
                .context("Reading the file")
                .and_then(|text| Clip::parse_all(id, &text, &models));
            match clips {
                Ok(clips) => {
                    for clip in clips {
                        let clip = Arc::new(clip);
                        match library.clips.iter_mut().find(|known| known.id == clip.id) {
                            Some(known) => *known = clip,
                            None => library.clips.push(clip),
                        }
                    }
                }
                Err(error) => library.problems.push(format!("{id}.json: {error:#}")),
            }
        }
        library
    }

    pub fn find(&self, id: &str) -> Option<&Arc<Clip>> {
        self.clips.iter().find(|clip| clip.id == id)
    }
}

/// Sneak let go of sooner than this was a tap, which lets go of a held emote. Held longer it is a
/// crouch, with the emote.
const SNEAK_TAP: web_time::Duration = web_time::Duration::from_millis(250);

/// Whether the player has just tapped sneak. `began` is when they began to sneak, kept from one
/// frame to the next.
pub fn sneak_tapped(began: &mut Option<Instant>, sneaking: bool, now: Instant) -> bool {
    if sneaking {
        began.get_or_insert(now);
        return false;
    }
    began
        .take()
        .is_some_and(|began| now.saturating_duration_since(began) < SNEAK_TAP)
}

/// The kinds of file `import` reads besides a clip's own JSON, by their extension.
pub const IMPORTS: [&str; 2] = ["fbx", "glb"];

/// A clip made from another program's animation file, fitted to the player: a binary FBX
/// or binary glTF file's skeleton animation (`fbx`, `glb`, `retarget`), or a clip's own JSON
/// or Emotecraft's.
/// What the file is goes by what is in it, not by its name.
pub fn import(id: &str, name: &str, bytes: &[u8]) -> Result<Clip> {
    if fbx::is_fbx(bytes) {
        let motion = fbx::read(bytes, TICKS_PER_SECOND).context("FBX file")?;
        return retarget::retarget(&motion, id, name).context("FBX file");
    }
    if glb::is_glb(bytes) {
        let motion = glb::read(bytes, TICKS_PER_SECOND).context("GLB file")?;
        return retarget::retarget(&motion, id, name).context("GLB file");
    }
    ensure!(
        !fbx::is_text_fbx(bytes),
        "FBX file is in the text form: export it as binary FBX"
    );
    let text = std::str::from_utf8(bytes)
        .context("The file is neither a binary FBX or GLB animation nor an emote's JSON")?;
    Clip::parse(id, text)
}

/// Where the models a clip names by `file` are kept, beside the clips in `folder`.
pub fn models_folder(folder: &Path) -> PathBuf {
    folder.join("models")
}

#[cfg(test)]
mod tests;
