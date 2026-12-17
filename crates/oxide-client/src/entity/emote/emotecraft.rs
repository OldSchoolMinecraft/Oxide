//! Emotecraft's emote JSON (the playerAnimator library's format), read into a clip.
//!
//! This is an independent reader of the published format, not a port of the mod. Its files key
//! each value of each part on its own (a pitch here, a bend there), with easing curves this
//! client's clips do not have, so every part is sampled once a tick into plain keys.
//!
//! What differs between the two, and how it is read:
//! - Positions there are the part's pivot itself (the right arm rests at -5, 2, 0); here they
//!   are offsets from it.
//! - `body` (and `torso` before version 3) moves the whole player, in blocks with Y up: the
//!   root here. `torso` from version 3 is the torso's box.
//! - A bend's angle and `axis` are this client's angle and hinge turn. Legs fold the other way
//!   round here, so a leg's angle changes sign.
//! - The head's rotation there replaces where the player looks.
//! - An easing there shapes the way out of its keyframe, unless `easeBeforeKeyframe` is set.
//!
//! Items (`rightItem`, `leftItem`) and parts this client has no bone for are left out.

use super::*;

/// One value of one part, as the file keys it.
#[derive(Clone, Copy)]
struct AxisKey {
    tick: f32,
    value: f32,
    ease: Curve,
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    In,
    Out,
    InOut,
}

#[derive(Clone, Copy)]
enum Curve {
    Linear,
    Constant,
    Shaped(Shape, Family),
}

#[derive(Clone, Copy)]
enum Family {
    Sine,
    Quad,
    Cubic,
    Quart,
    Quint,
    Expo,
    Circ,
    Back,
    Elastic,
    Bounce,
}

impl Curve {
    /// Easing.easeFromString: an optional "ease" prefix, then the curve's name in any case;
    /// a name it does not know is linear.
    fn named(name: &str) -> Self {
        let name = name.to_ascii_uppercase();
        let name = name.strip_prefix("EASE").unwrap_or(&name);
        let (shape, family) = if let Some(family) = name.strip_prefix("INOUT") {
            (Shape::InOut, family)
        } else if let Some(family) = name.strip_prefix("IN") {
            (Shape::In, family)
        } else if let Some(family) = name.strip_prefix("OUT") {
            (Shape::Out, family)
        } else {
            return match name {
                "CONSTANT" | "STEP" => Self::Constant,
                _ => Self::Linear,
            };
        };
        let family = match family {
            "SINE" => Family::Sine,
            "QUAD" => Family::Quad,
            "CUBIC" => Family::Cubic,
            "QUART" => Family::Quart,
            "QUINT" => Family::Quint,
            "EXPO" => Family::Expo,
            "CIRC" => Family::Circ,
            "BACK" => Family::Back,
            "ELASTIC" => Family::Elastic,
            "BOUNCE" => Family::Bounce,
            _ => return Self::Linear,
        };
        Self::Shaped(shape, family)
    }

    fn apply(self, t: f32) -> f32 {
        let (shape, family) = match self {
            Self::Linear => return t,
            Self::Constant => return 0.,
            Self::Shaped(shape, family) => (shape, family),
        };
        let ease_in = |t: f32| family.ease_in(t);
        match shape {
            Shape::In => ease_in(t),
            Shape::Out => 1. - ease_in(1. - t),
            Shape::InOut if t < 0.5 => ease_in(2. * t) / 2.,
            Shape::InOut => 1. - ease_in(2. - 2. * t) / 2.,
        }
    }
}

impl Family {
    /// The standard easing-in curve of each family, from 0 at 0 to 1 at 1.
    fn ease_in(self, t: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, TAU};
        match self {
            Self::Sine => 1. - (t * FRAC_PI_2).cos(),
            Self::Quad => t * t,
            Self::Cubic => t * t * t,
            Self::Quart => t.powi(4),
            Self::Quint => t.powi(5),
            Self::Expo if t <= 0. => 0.,
            Self::Expo => 2_f32.powf(10. * t - 10.),
            Self::Circ => 1. - (1. - t * t).max(0.).sqrt(),
            Self::Back => 2.70158 * t * t * t - 1.70158 * t * t,
            Self::Elastic if t <= 0. || t >= 1. => t.clamp(0., 1.),
            Self::Elastic => -(2_f32.powf(10. * t - 10.)) * ((10. * t - 10.75) * TAU / 3.).sin(),
            Self::Bounce => {
                let mut t = 1. - t;
                let out = if t < 1. / 2.75 {
                    7.5625 * t * t
                } else if t < 2. / 2.75 {
                    t -= 1.5 / 2.75;
                    7.5625 * t * t + 0.75
                } else if t < 2.5 / 2.75 {
                    t -= 2.25 / 2.75;
                    7.5625 * t * t + 0.9375
                } else {
                    t -= 2.625 / 2.75;
                    7.5625 * t * t + 0.984375
                };
                1. - out
            }
        }
    }
}

/// One part's value at `tick`: held before its first key and after its last.
fn value_at(keys: &[AxisKey], tick: f32, ease_before: bool) -> f32 {
    let next = keys.partition_point(|key| key.tick <= tick);
    let Some(to) = keys.get(next) else {
        return keys[next - 1].value;
    };
    let Some(from) = next.checked_sub(1).map(|i| keys[i]) else {
        return to.value;
    };
    let curve = if ease_before { to.ease } else { from.ease };
    let t = curve.apply((tick - from.tick) / (to.tick - from.tick).max(f32::EPSILON));
    from.value + (to.value - from.value) * t
}

/// Where a part's values go here: the bone, the channel and the place in its three numbers.
fn target(part: &str, value: &str, version: u64) -> Option<(Bone, Channel, usize)> {
    let bone = match part {
        "head" => Bone::Head,
        "body" => Bone::Root,
        "torso" if version < 3 => Bone::Root,
        "torso" => Bone::Torso,
        "rightArm" => Bone::RightArm,
        "leftArm" => Bone::LeftArm,
        "rightLeg" => Bone::RightLeg,
        "leftLeg" => Bone::LeftLeg,
        _ => return None,
    };
    let (channel, index) = match value {
        "pitch" => (Channel::Rot, 0),
        "yaw" => (Channel::Rot, 1),
        "roll" => (Channel::Rot, 2),
        "x" => (Channel::Pos, 0),
        "y" => (Channel::Pos, 1),
        "z" => (Channel::Pos, 2),
        "bend" => (Channel::Bend, 0),
        "axis" => (Channel::Bend, 1),
        "scaleX" => (Channel::Scale, 0),
        "scaleY" => (Channel::Scale, 1),
        "scaleZ" => (Channel::Scale, 2),
        _ => return None,
    };
    // The whole player bends at its torso; the head does not bend at all.
    let (bone, channel) = match (bone, channel) {
        (Bone::Root, Channel::Bend) => (Bone::Torso, Channel::Bend),
        (Bone::Head, Channel::Bend) | (Bone::Torso, Channel::Scale) => return None,
        other => other,
    };
    Some((bone, channel, index))
}

/// The pivot Emotecraft's positions are measured from, where this client's are offsets.
fn rest(bone: Bone) -> [f32; 3] {
    match bone {
        Bone::RightArm => [-5., 2., 0.],
        Bone::LeftArm => [5., 2., 0.],
        Bone::RightLeg => [-1.9, 12., 0.1],
        Bone::LeftLeg => [1.9, 12., 0.1],
        Bone::Root | Bone::Head | Bone::Torso => [0.; 3],
    }
}

/// A sampled value in this client's terms.
fn converted(bone: Bone, channel: Channel, index: usize, value: f32) -> f32 {
    match (bone, channel) {
        // The player's own frame has Y up and X the other way round from the model's, and
        // counts in blocks.
        (Bone::Root, Channel::Pos) => value * if index == 2 { 16. } else { -16. },
        (Bone::Root, Channel::Rot) if index != 2 => -value,
        (_, Channel::Pos) => value - rest(bone)[index],
        (Bone::RightLeg | Bone::LeftLeg, Channel::Bend) if index == 0 => -value,
        _ => value,
    }
}

const LONGEST: f64 = 20. * 60. * 10.;

pub(super) fn import(id: &str, json: &Value) -> Result<Clip> {
    let emote = &json["emote"];
    let version = json["version"].as_u64().unwrap_or(1);
    ensure!(
        version <= 3,
        "version {version} is newer than this client reads"
    );
    let end = emote["endTick"].as_f64().context("has no endTick")?;
    ensure!(end > 0. && end <= LONGEST, "endTick is out of range");
    let begin = emote["beginTick"].as_f64().unwrap_or(0.).clamp(0., end);
    let end = end.max(begin + 1.) as f32;
    let stop = match emote["stopTick"].as_f64().map(|stop| stop as f32) {
        Some(stop) if stop > end => stop.min(end + LONGEST as f32),
        _ => end + 3.,
    };
    // isLoop only counts with a returnTick beside it.
    let return_tick = emote["returnTick"].as_f64().map(|tick| tick as f32);
    let looping = emote["isLoop"].as_bool() == Some(true) && return_tick.is_some();
    let return_tick = return_tick.unwrap_or(0.).clamp(0., end);
    let degrees = emote["degrees"].as_bool().unwrap_or(true);
    let ease_before = emote["easeBeforeKeyframe"].as_bool().unwrap_or(false);

    // Every keyed value of every part, by where it goes here.
    let mut axes: Vec<((Bone, Channel, usize), Vec<AxisKey>)> = Vec::new();
    for step in emote["moves"].as_array().context("has no moves")? {
        let tick = step["tick"].as_f64().context("a move has no tick")? as f32;
        ensure!(
            tick.is_finite() && tick >= 0.,
            "a move's tick is out of range"
        );
        let ease = Curve::named(step["easing"].as_str().unwrap_or("linear"));
        let turns = step["turn"].as_f64().unwrap_or(0.) as f32;
        let Some(parts) = step.as_object() else {
            continue;
        };
        for (part, values) in parts {
            let Some(values) = values.as_object() else {
                continue;
            };
            for (name, value) in values {
                let (Some(place), Some(value)) = (target(part, name, version), value.as_f64())
                else {
                    continue;
                };
                let angle = matches!(place.1, Channel::Rot | Channel::Bend);
                let mut value = value as f32;
                if angle && !degrees {
                    value = value.to_degrees();
                }
                ensure!(value.is_finite(), "a move's value is out of range");
                let keys = match axes.iter_mut().find(|(known, _)| *known == place) {
                    Some((_, keys)) => keys,
                    None => {
                        axes.push((place, Vec::new()));
                        &mut axes.last_mut().unwrap().1
                    }
                };
                keys.push(AxisKey { tick, value, ease });
                // A turn leaves the keyframe that many whole turns on, to spin on the way to
                // the next.
                if angle && turns != 0. {
                    keys.push(AxisKey {
                        tick,
                        value: value + 360. * turns,
                        ease,
                    });
                }
            }
        }
    }
    for (_, keys) in &mut axes {
        keys.sort_by(|a, b| a.tick.total_cmp(&b.tick));
    }

    // One track for each bone's channel that has any value keyed, sampled each tick. A loop
    // spends its last tick going back to where it returns to.
    let last = end as usize;
    let mut tracks: Vec<Track> = Vec::new();
    for &(_, bone) in &BONE_NAMES {
        for channel in [Channel::Rot, Channel::Pos, Channel::Bend, Channel::Scale] {
            let axis = |index: usize| {
                axes.iter()
                    .find(|(place, _)| *place == (bone, channel, index))
                    .map(|(_, keys)| keys.as_slice())
            };
            let axes = [axis(0), axis(1), axis(2)];
            if axes.iter().all(Option::is_none) {
                continue;
            }
            let sample = |tick: f32| -> [f32; 3] {
                std::array::from_fn(|index| match axes[index] {
                    Some(keys) => {
                        converted(bone, channel, index, value_at(keys, tick, ease_before))
                    }
                    None if channel == Channel::Scale => 1.,
                    None => 0.,
                })
            };
            let mut keys: Vec<Key> = (0..=last)
                .map(|tick| Key {
                    tick: tick as f32,
                    value: sample(tick as f32),
                    ease: Ease::Linear,
                })
                .collect();
            if looping {
                keys.push(Key {
                    tick: end + 1.,
                    value: sample(return_tick),
                    ease: Ease::Linear,
                });
            }
            // Runs of the same value need only their two ends.
            let mut kept: Vec<Key> = Vec::with_capacity(keys.len());
            for (i, key) in keys.iter().enumerate() {
                let same = |other: Option<&Key>| {
                    other.is_some_and(|other| {
                        other
                            .value
                            .iter()
                            .zip(key.value)
                            .all(|(a, b)| (a - b).abs() < 1e-4)
                    })
                };
                if i == 0 || !same(kept.last()) || !same(keys.get(i + 1)) {
                    kept.push(*key);
                }
            }
            tracks.push(Track {
                target: Target::Bone(bone),
                channel,
                keys: kept,
            });
        }
    }
    ensure!(!tracks.is_empty(), "moves no part this client knows");
    let head_follows_look = !tracks
        .iter()
        .any(|track| track.target == Target::Bone(Bone::Head) && track.channel == Channel::Rot);
    let name = match &json["name"] {
        Value::String(name) => display_name(name),
        // A text component, as Minecraft writes names.
        Value::Object(name) => name
            .get("text")
            .and_then(Value::as_str)
            .map_or_else(|| id.to_owned(), display_name),
        _ => id.to_owned(),
    };
    let fade_in = (begin as f32).max(2.);
    Ok(if looping {
        Clip {
            id: id.to_owned(),
            name,
            length: end + 1.,
            looping: true,
            loop_start: return_tick,
            hold: false,
            replay: false,
            particles: Vec::new(),
            first_person: FirstPerson::No,
            fade_in,
            fade_out: 4.,
            cancel_on_move: true,
            head_follows_look,
            waist_carries: true,
            tracks,
            models: Vec::new(),
            source: Arc::from(""),
        }
    } else {
        Clip {
            id: id.to_owned(),
            name,
            length: stop,
            looping: false,
            loop_start: 0.,
            hold: false,
            replay: false,
            particles: Vec::new(),
            first_person: FirstPerson::No,
            fade_in,
            fade_out: stop - end,
            cancel_on_move: true,
            head_follows_look,
            waist_carries: true,
            tracks,
            models: Vec::new(),
            source: Arc::from(""),
        }
    })
}
