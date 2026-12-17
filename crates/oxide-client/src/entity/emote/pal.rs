//! Player Animation Library's animation JSON (PAL: the Bedrock animation format Blockbench
//! writes, with a `bend` channel), read into clips.
//!
//! This is an independent reader of the published format, not a port of the mod.
//!
//! ```json
//! {"format_version": "1.8.0", "animations": {"head_pop": {
//!   "animation_length": 1.25, "loop": "hold_on_last_frame",
//!   "bones": {"right_arm": {
//!     "rotation": {"0": {"vector": [0, 0, 0]}, "0.25": [-90, "math.sin(q.anim_time * 360)", 0]},
//!     "position": {"0.5": {"pre": [0, 0, 0], "post": [0, 1, 0], "lerp_mode": "catmullrom"}},
//!     "bend": {"0": {"post": 0}, "0.4": -85}
//!   }}
//! }}}
//! ```
//!
//! What differs between the two, and how it is read:
//! - Times there are in seconds; here in ticks, 20 a second.
//! - Positions there have Y up; rotations are the model's own, as here.
//! - `body` moves the whole player about the hips: the root here. `torso` is the torso's box.
//! - A bend there is the turn of the bone's lower half, signed as a rotation is: an elbow
//!   folds with a negative angle and a knee with a positive one. Here every natural fold is
//!   positive, so an arm's and the torso's change sign. Its other two numbers, where a file
//!   has them, lean the fold to the side (the hinge's turn here) and twist the lower half.
//! - Blockbench's bending player has the folded halves as bones of their own, under the
//!   others (`right_arm_bend`, `torso_bend`): the rotation of one is its bone's bend here, the
//!   turn of the half itself. What else such a bone does has no like here. Some files write
//!   that bone inside its own, as the `bend` (`"bend": {"rotation": {...}}`): the same turn.
//!   Nothing hangs from that player's `torso_bend`: its head and arms are keyed to where the
//!   chest goes, so the bend does not take them with it (`waist_carries`).
//! - The head's rotation there replaces where the player looks.
//! - `"loop": "hold_on_last_frame"` is a clip that holds here, and is walked about with.
//! - An easing there shapes the way into its keyframe, as here; the named curves become the
//!   nearest of this client's. Smooth (`catmullrom`) and `bezier` keyframes and values written
//!   as Molang (`molang`) have no like here: a channel with any is sampled once a tick.
//!
//! A bone the player does not have is looked for among the models of the models folder: the
//! model that has it comes with the clip, and the bone is keyed as the file keys it. Made over
//! the library's bending player, the model rides the player's own bones by their names.
//!
//! Every animation of a file is a clip: the first under the file's name, the others with
//! their own after it. Items, the cape and other parts this client has no bone for are left
//! out, as are sounds and particles.

use super::*;
use glam::{EulerRot, Quat};

pub(super) mod molang;

use molang::Expr;

/// How the way into a keyframe runs.
#[derive(Clone, Copy, PartialEq)]
enum Curve {
    Ease(Ease),
    /// Through its neighbours, as a Catmull-Rom curve.
    Smooth,
    /// By the handles either side of it.
    Bezier,
}

/// A Bezier keyframe's handles, each axis its own: how far before and after it they reach,
/// in ticks, and how far from its value.
#[derive(Clone, Copy, Default)]
struct Handles {
    left_time: [f32; 3],
    left_value: [f32; 3],
    right_time: [f32; 3],
    right_value: [f32; 3],
}

/// One keyframe as the file has it, in ticks and still in the file's own terms.
#[derive(Clone)]
struct Frame {
    tick: f32,
    value: [Expr; 3],
    curve: Curve,
    handles: Handles,
}
impl Frame {
    fn at(&self, tick: f32) -> [f32; 3] {
        std::array::from_fn(|axis| self.value[axis].eval(tick / TICKS_PER_SECOND))
    }
}

const LONGEST: f32 = 20. * 60. * 10.;
/// How far before its keyframe a `pre` value sits, in ticks, as the library places it.
const PRE: f32 = 0.02;

fn bone_named(name: &str) -> Option<Bone> {
    // Older files spell the parts in camel case.
    let mut snake = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            snake.push('_');
        }
        snake.push(c.to_ascii_lowercase());
    }
    Some(match snake.as_str() {
        "body" => Bone::Root,
        "torso" => Bone::Torso,
        "head" => Bone::Head,
        "right_arm" => Bone::RightArm,
        "left_arm" => Bone::LeftArm,
        "right_leg" => Bone::RightLeg,
        "left_leg" => Bone::LeftLeg,
        _ => return None,
    })
}

/// The player's bone a name means, and whether it is that bone's folded half
/// (`right_arm_bend`).
pub(super) fn player_part(name: &str) -> Option<(Bone, bool)> {
    let half = name
        .strip_suffix("_bend")
        .or_else(|| name.strip_suffix("Bend"));
    match half {
        Some(whole) => bone_named(whole)
            .filter(|bone| Channel::Bend.fits(Target::Bone(*bone)))
            .map(|bone| (bone, true)),
        None => bone_named(name).map(|bone| (bone, false)),
    }
}

/// A number, or text that is one or a Molang expression.
fn expression(value: &Value) -> Option<Expr> {
    match value {
        Value::Number(number) => {
            let number = number.as_f64()? as f32;
            number.is_finite().then_some(Expr::Number(number))
        }
        Value::String(text) => molang::parse(text),
        _ => None,
    }
}

/// A keyframe's value: three numbers, or one for all three (a bend's is its first).
fn vector(value: &Value, channel: Channel) -> Option<[Expr; 3]> {
    let alone = |v: Expr| {
        if channel == Channel::Scale {
            [v.clone(), v.clone(), v]
        } else {
            [v, Expr::Number(0.), Expr::Number(0.)]
        }
    };
    match value {
        Value::Array(parts) if parts.len() == 1 => expression(&parts[0]).map(alone),
        Value::Array(parts) => {
            let part = |i: usize| parts.get(i).map_or(Some(Expr::Number(0.)), expression);
            Some([part(0)?, part(1)?, part(2)?])
        }
        other => expression(other).map(alone),
    }
}

/// Three plain numbers of a keyframe, for a handle: one for each axis, or one for all.
fn numbers(value: &Value, scale: f32) -> Option<[f32; 3]> {
    match value {
        Value::Array(parts) => {
            let part = |i: usize| parts.get(i).and_then(Value::as_f64).unwrap_or(0.) as f32 * scale;
            Some([part(0), part(1), part(2)])
        }
        Value::Number(number) => Some([number.as_f64()? as f32 * scale; 3]),
        _ => None,
    }
}

/// The curve named in a keyframe, as the nearest this client has.
fn curve(frame: &Value) -> Curve {
    let name = ["easing", "lerp_mode"]
        .into_iter()
        .find_map(|key| frame[key].as_str())
        .unwrap_or("linear")
        .to_ascii_lowercase();
    Curve::Ease(match name.as_str() {
        "step" | "constant" => Ease::Step,
        "catmullrom" => return Curve::Smooth,
        "bezier" => return Curve::Bezier,
        _ => match name.strip_prefix("ease") {
            Some(curve) if curve.starts_with("inout") => Ease::InOut,
            Some(curve) if curve.starts_with("in") => Ease::In,
            Some(curve) if curve.starts_with("out") => Ease::Out,
            _ => Ease::Linear,
        },
    })
}

/// A keyframe's handles as Blockbench writes them, reaching a tenth of a second either way
/// where it does not say.
fn handles(frame: &Value) -> Handles {
    let read = |key: &str, scale: f32, default: f32| {
        numbers(&frame[key], scale).unwrap_or([default * scale; 3])
    };
    Handles {
        left_time: read("bezier_left_time", TICKS_PER_SECOND, -0.1),
        left_value: read("bezier_left_value", 1., 0.),
        right_time: read("bezier_right_time", TICKS_PER_SECOND, 0.1),
        right_value: read("bezier_right_value", 1., 0.),
    }
}

/// A channel's keyframes in time order. The channel is a map of times in seconds to values,
/// or one value alone for the whole clip.
fn frames(keys: &Value, channel: Channel) -> Result<Vec<Frame>> {
    let mut frames = Vec::new();
    let value_of = |frame: &Value| {
        let value = ["vector", "post", "value"]
            .into_iter()
            .find_map(|key| frame.get(key))
            .unwrap_or(frame);
        vector(value, channel)
    };
    let Some(timed) = keys
        .as_object()
        .filter(|map| map.keys().all(|time| time.trim().parse::<f32>().is_ok()))
    else {
        // One value for the whole clip, bare or as a keyframe is written.
        frames.extend(value_of(keys).map(|value| Frame {
            tick: 0.,
            value,
            curve: Curve::Ease(Ease::Linear),
            handles: Handles::default(),
        }));
        return Ok(frames);
    };
    for (time, frame) in timed {
        let tick = time.trim().parse::<f32>().unwrap_or(0.) * TICKS_PER_SECOND;
        ensure!(
            tick.is_finite() && (0. ..=LONGEST).contains(&tick),
            "a keyframe's time is out of range"
        );
        let Some(value) = value_of(frame) else {
            continue;
        };
        let (curve, handles) = (curve(frame), handles(frame));
        // What the bone comes to just before the keyframe, which then jumps to its value.
        if let Some(pre) = frame.get("pre").and_then(|pre| vector(pre, channel))
            && tick >= PRE
        {
            frames.push(Frame {
                tick: tick - PRE,
                value: pre,
                curve,
                handles,
            });
            frames.push(Frame {
                tick,
                value,
                curve: Curve::Ease(Ease::Linear),
                handles,
            });
        } else {
            frames.push(Frame {
                tick,
                value,
                curve,
                handles,
            });
        }
    }
    frames.sort_by(|a, b| a.tick.total_cmp(&b.tick));
    // Two keyframes at one time would leave nothing between them to cross: the later stands.
    frames.dedup_by(|later, earlier| {
        later.tick <= earlier.tick && {
            *earlier = later.clone();
            true
        }
    });
    Ok(frames)
}

/// Where a channel's values come from, which says how they are read.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// The bone's own channel.
    Bone,
    /// The rotation of its folded half, a bone of its own in the file: a bend here.
    Half,
}

/// A value of the file in this client's terms.
fn converted(bone: Target, channel: Channel, from: Source, [x, y, z]: [f32; 3]) -> [f32; 3] {
    let value = match channel {
        Channel::Bend if from == Source::Half => {
            let Target::Bone(bone) = bone else {
                unreachable!("only the player's bones have halves");
            };
            if (y, z) == (0., 0.) {
                // A plain fold, which may be more than half a turn.
                let arm = matches!(bone, Bone::RightArm | Bone::LeftArm);
                [if arm { -x } else { x }, 0., 0.]
            } else {
                let [x, y, z] = [x, y, z].map(f32::to_radians);
                super::retarget::fold(bone, Quat::from_euler(EulerRot::ZYX, z, y, x))
            }
        }
        Channel::Pos => [x, -y, z],
        Channel::Bend => {
            // The fold's own angle, the natural way positive; its lean to the side turns the
            // hinge about the bone, and the rest twists the lower half.
            let leg = matches!(
                bone,
                Target::Bone(Bone::RightLeg) | Target::Bone(Bone::LeftLeg)
            );
            let (fold, twist) = if leg { (x, y) } else { (-x, -y) };
            if z == 0. {
                [fold, 0., twist]
            } else {
                [fold.hypot(z), z.atan2(fold).to_degrees(), twist]
            }
        }
        _ => [x, y, z],
    };
    // A nought turned about is written as nought.
    value.map(|v| v + 0.)
}

/// The channel's value at `tick`, in the file's terms: between two keyframes by the curve
/// into the later, before the first and after the last theirs.
fn value_at(frames: &[Frame], tick: f32) -> [f32; 3] {
    let next = frames.partition_point(|frame| frame.tick <= tick);
    let Some(to) = frames.get(next) else {
        return frames[next - 1].at(tick);
    };
    let Some(before) = next.checked_sub(1) else {
        return to.at(tick);
    };
    let from = &frames[before];
    let (a, b) = (from.at(tick), to.at(tick));
    let span = (to.tick - from.tick).max(f32::EPSILON);
    let t = (tick - from.tick) / span;
    if from.curve == Curve::Bezier || to.curve == Curve::Bezier {
        // A cubic through time and value both, from this keyframe's right handle to the
        // next's left; a keyframe that is not a Bezier one has none.
        let handle = |frame: &Frame, time: [f32; 3], value: [f32; 3], axis: usize| {
            if frame.curve == Curve::Bezier {
                (time[axis], value[axis])
            } else {
                (0., 0.)
            }
        };
        return std::array::from_fn(|axis| {
            let (out_time, out_value) = handle(
                from,
                from.handles.right_time,
                from.handles.right_value,
                axis,
            );
            let (in_time, in_value) = handle(to, to.handles.left_time, to.handles.left_value, axis);
            // Times as parts of the way across, kept within it so time only runs forward.
            let (x1, x2) = (
                (out_time / span).clamp(0., 1.),
                (1. + in_time / span).clamp(0., 1.),
            );
            let cubic = |s: f32, p1: f32, p2: f32, p3: f32| {
                let r = 1. - s;
                3. * r * r * s * p1 + 3. * r * s * s * p2 + s * s * s * p3
            };
            let (mut low, mut high) = (0_f32, 1_f32);
            for _ in 0..24 {
                let middle = (low + high) / 2.;
                if cubic(middle, x1, x2, 1.) < t {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            let s = (low + high) / 2.;
            let r = 1. - s;
            r * r * r * a[axis] + cubic(s, a[axis] + out_value, b[axis] + in_value, b[axis])
        });
    }
    if from.curve == Curve::Smooth || to.curve == Curve::Smooth {
        let near = |i: usize| frames[i.min(frames.len() - 1)].at(tick);
        let (p0, p3) = (near(before.saturating_sub(1)), near(next + 1));
        return std::array::from_fn(|axis| {
            let (p0, p1, p2, p3) = (p0[axis], a[axis], b[axis], p3[axis]);
            0.5 * (2. * p1
                + (p2 - p0) * t
                + (2. * p0 - 5. * p1 + 4. * p2 - p3) * t * t
                + (3. * p1 - p0 - 3. * p2 + p3) * t * t * t)
        });
    }
    let Curve::Ease(ease) = to.curve else {
        unreachable!("the other curves are told apart above");
    };
    let t = ease.apply(t);
    std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * t)
}

/// The keys of a track: the keyframes as they are where this client's own curves will do,
/// or else the channel sampled once a tick as far as `length`.
fn keys(frames: &[Frame], bone: Target, channel: Channel, from: Source, length: f32) -> Vec<Key> {
    let moving = frames
        .iter()
        .any(|frame| frame.value.iter().any(|value| !value.is_constant()));
    let plain = !moving
        && frames
            .iter()
            .all(|frame| matches!(frame.curve, Curve::Ease(_)));
    if plain {
        return frames
            .iter()
            .map(|frame| Key {
                tick: frame.tick,
                value: converted(bone, channel, from, frame.at(frame.tick)),
                ease: match frame.curve {
                    Curve::Ease(ease) => ease,
                    _ => Ease::Linear,
                },
            })
            .collect();
    }
    // Each whole tick, and each keyframe's own moment; a Molang value moves the whole clip
    // long, the rest only between the first keyframe and the last.
    let (first, last) = if moving {
        (0., length)
    } else {
        (frames[0].tick, frames[frames.len() - 1].tick)
    };
    let mut ticks: Vec<f32> = (first.ceil() as usize..=last.floor() as usize)
        .map(|tick| tick as f32)
        .chain(frames.iter().map(|frame| frame.tick))
        .filter(|tick| (first..=last).contains(tick))
        .collect();
    ticks.sort_by(f32::total_cmp);
    ticks.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let sampled: Vec<Key> = ticks
        .into_iter()
        .map(|tick| Key {
            tick,
            value: converted(bone, channel, from, value_at(frames, tick)),
            ease: Ease::Linear,
        })
        .collect();
    // Runs of the same value need only their two ends.
    let mut kept: Vec<Key> = Vec::with_capacity(sampled.len());
    for (i, key) in sampled.iter().enumerate() {
        let same = |other: Option<&Key>| {
            other.is_some_and(|other| {
                other
                    .value
                    .iter()
                    .zip(key.value)
                    .all(|(a, b)| (a - b).abs() < 1e-4)
            })
        };
        if i == 0 || !same(kept.last()) || !same(sampled.get(i + 1)) {
            kept.push(*key);
        }
    }
    kept
}

/// Every animation of the file as a clip, in the file's order of names: the first with `id`
/// for its own, the others with theirs after it.
pub(super) fn import(id: &str, json: &Value, files: &dyn ModelFiles) -> Result<Vec<Clip>> {
    let animations = json["animations"].as_object().context("has no animation")?;
    let mut clips: Vec<Clip> = Vec::new();
    let mut refused = None;
    for (key, animation) in animations {
        // An id of its own that is still a file's name, and no other clip's.
        let own: String = if clips.is_empty() {
            id.to_owned()
        } else {
            let tail: String = key
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let stem: String = format!("{id}_{tail}").chars().take(30).collect();
            (1..)
                .map(|n| {
                    if n == 1 {
                        stem.clone()
                    } else {
                        format!("{stem}{n}")
                    }
                })
                .find(|own| clips.iter().all(|clip| clip.id != *own))
                .expect("a free id")
        };
        match animation_clip(&own, key, animation, json, files) {
            Ok(clip) => clips.push(clip),
            Err(error) => refused = refused.or(Some(error.context(format!("\"{key}\"")))),
        }
    }
    match (clips.is_empty(), refused) {
        (true, Some(error)) => Err(error),
        (true, None) => bail!("has no animation"),
        _ => Ok(clips),
    }
}

/// The model of the models folder that has the bone `name`, which an animation moves and the
/// player does not have: the one named as the clip's file if it does, or else the first that
/// does. The bone is the model's own, not one of the player's it was made over.
fn model_with(
    name: &str,
    id: &str,
    models: &mut Vec<Attached>,
    files: &dyn ModelFiles,
) -> Option<Target> {
    let bone_in = |model: &Model| {
        model
            .bones
            .iter()
            .position(|bone| bone.name.eq_ignore_ascii_case(name) && bone.bound.is_none())
    };
    // One the clip has already brought, for another of its bones.
    if let Some(found) = models
        .iter()
        .enumerate()
        .find_map(|(index, attached)| Some(Target::ModelBone(index, bone_in(&attached.model)?)))
    {
        return Some(found);
    }
    if models.len() >= MAX_MODELS {
        return None;
    }
    let mut names = files.names();
    names.sort_by_key(|file| !file.eq_ignore_ascii_case(id));
    let (file, model, bone) = names.into_iter().find_map(|file| {
        let model = files.model(&file).ok()?;
        let bone = bone_in(&model)?;
        Some((file, model, bone))
    })?;
    models.push(Attached {
        name: file.clone(),
        model,
        socket: Socket::Root,
        file: Some(file),
    });
    Some(Target::ModelBone(models.len() - 1, bone))
}

fn animation_clip(
    id: &str,
    key: &str,
    animation: &Value,
    json: &Value,
    files: &dyn ModelFiles,
) -> Result<Clip> {
    // The channels there are, before any is laid out: the clip's length is theirs too.
    let mut channels: Vec<(Target, Channel, Source, Vec<Frame>)> = Vec::new();
    let mut models: Vec<Attached> = Vec::new();
    for (name, bone_channels) in animation["bones"].as_object().context("has no bones")? {
        // One of the player's bones, or one of a model's in the models folder.
        let (target, half) = match player_part(name) {
            Some((bone, half)) => (Target::Bone(bone), half),
            None => match model_with(name, id, &mut models, files) {
                Some(target) => (target, false),
                None => continue,
            },
        };
        let fields: &[(&str, Channel, Source)] = if half {
            &[("rotation", Channel::Bend, Source::Half)]
        } else {
            &[
                ("rotation", Channel::Rot, Source::Bone),
                ("position", Channel::Pos, Source::Bone),
                ("bend", Channel::Bend, Source::Bone),
                ("scale", Channel::Scale, Source::Bone),
            ]
        };
        for &(field, channel, from) in fields {
            let mut keyed = &bone_channels[field];
            let mut from = from;
            // A bend that is the folded half written out as a bone, with channels of its own.
            if channel == Channel::Bend && from == Source::Bone && keyed.is_object() {
                let own = ["rotation", "position", "scale"];
                if own.iter().any(|field| !keyed[*field].is_null()) {
                    keyed = &keyed["rotation"];
                    from = Source::Half;
                }
            }
            if keyed.is_null() || !channel.fits(target) {
                continue;
            }
            // A half's rotation is three numbers as any rotation is.
            let kind = if from == Source::Half {
                Channel::Rot
            } else {
                channel
            };
            let frames = frames(keyed, kind).with_context(|| format!("{name}'s {field}"))?;
            let known = channels
                .iter()
                .any(|(t, c, _, _)| (*t, *c) == (target, channel));
            if !frames.is_empty() && !known {
                channels.push((target, channel, from, frames));
            }
        }
    }
    ensure!(!channels.is_empty(), "moves no part this client knows");
    let last = channels
        .iter()
        .filter_map(|(_, _, _, frames)| frames.last())
        .fold(0_f32, |last, frame| last.max(frame.tick));
    let length = match animation["animation_length"].as_f64() {
        Some(seconds) => seconds as f32 * TICKS_PER_SECOND,
        // Nothing keyed past its start: a second, for what Molang there is to move in.
        None if last == 0. => TICKS_PER_SECOND,
        None => last,
    };
    ensure!(length.is_finite() && length <= LONGEST, "is too long");
    let length = length.max(last).max(1.);

    // In this client's order of bones, as its own clips are written.
    channels.sort_by_key(|(target, channel, _, _)| {
        let place = match target {
            Target::Bone(bone) => (0, *bone as usize, 0),
            Target::Model(model) => (1, *model, 0),
            Target::ModelBone(model, bone) => (1, *model, bone + 1),
        };
        (place, *channel as usize)
    });
    let tracks: Vec<Track> = channels
        .iter()
        .map(|(target, channel, from, frames)| Track {
            target: *target,
            channel: *channel,
            keys: keys(frames, *target, *channel, *from, length),
        })
        .collect();

    let (looping, hold) = match &animation["loop"] {
        Value::Bool(looping) => (*looping, false),
        Value::String(kind) => (kind == "loop", kind == "hold_on_last_frame"),
        _ => (false, false),
    };
    // A loop may come back to a moment after its start.
    let loop_start = animation["loopTick"]
        .as_f64()
        .map_or(0., |seconds| seconds as f32 * TICKS_PER_SECOND)
        .clamp(0., length - 1.);
    let head_follows_look = !tracks
        .iter()
        .any(|track| track.target == Target::Bone(Bone::Head) && track.channel == Channel::Rot);
    // The file's own name for it, or the animation's key made readable.
    let named = [animation, json]
        .into_iter()
        .find_map(|at| at["player_animation_library"]["name"].as_str());
    let name = match named {
        Some(name) => display_name(name),
        None => {
            let mut words = key.replace(['_', '.'], " ");
            if let Some(first) = words.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            display_name(words.trim())
        }
    };
    Ok(Clip {
        id: id.to_owned(),
        name: if name.is_empty() { id.to_owned() } else { name },
        length,
        looping,
        loop_start: if looping { loop_start } else { 0. },
        hold,
        replay: false,
        particles: Vec::new(),
        first_person: FirstPerson::No,
        fade_in: 3.,
        fade_out: 4.,
        // A pose that is held is one to walk about in.
        cancel_on_move: !hold,
        head_follows_look,
        waist_carries: !channels.iter().any(|(target, _, from, _)| {
            *target == Target::Bone(Bone::Torso) && *from == Source::Half
        }),
        tracks,
        models,
        source: Arc::from(""),
    })
}
