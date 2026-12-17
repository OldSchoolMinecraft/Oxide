//! Fitting a motion made for another skeleton to the player: the importer behind FBX and GLB
//! files.
//!
//! A [`Motion`] is any skeleton with a rest pose and its joints' places in the world over
//! time, however it was read. The player has far fewer bones than a game character (no
//! clavicles, wrists or ankles, one bend in the torso), limbs of other proportions, and
//! rests with its arms down where most rigs rest in a T. So nothing is copied bone for bone:
//!
//! - The joints that matter are found by name (`upperarm_l`, `LeftForeArm`, `mixamorig:Hips`,
//!   `Bip01 R UpperArm`, ...): the hips and chest as the joints the legs and the arms branch
//!   from.
//! - Each of those joints' turn *since its rest pose* is what carries over. For the hips,
//!   chest and head that turn is the bone's own. A limb's is applied to the player's limb as
//!   it would lie along the source limb's rest direction, so a T-posed rig and the player's
//!   hanging arms end up pointing the same way.
//! - Elbows and knees are solved from where the next joint actually is (the hand, the foot),
//!   as the fold that points the player's forearm or shin at it.
//! - The hips' travel is scaled by leg length, so a crouch is as deep on the player.
//!
//! A motion of the player itself needs none of that: the bending player that Blockbench
//! animates for Player Animation Library (`right_arm` with `right_arm_bend` under it, and no
//! hands or feet) has this client's own bones, and is read bone for bone (`player_tracks`).
//!
//! Everything is worked out in the player's model axes (X to its left, Y down, Z to its back),
//! found from the rest pose: up from the file, left from one shoulder to the other.

use super::{Bone, Channel, Clip, Ease, Key, Target, Track, pal::player_part};
use anyhow::{Context, Result, bail, ensure};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use std::sync::Arc;

#[derive(Debug)]
pub struct Joint {
    pub name: String,
    /// An earlier joint.
    pub parent: Option<usize>,
}

/// A skeleton's animation, whatever file it came from.
#[derive(Debug)]
pub struct Motion {
    /// Parents before their children.
    pub joints: Vec<Joint>,
    /// Each joint in the world at rest.
    pub rest: Vec<Mat4>,
    /// Each joint in the world at each tick, 20 a second.
    pub frames: Vec<Vec<Mat4>>,
    /// Which way is up in that world.
    pub up: Vec3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Upper,
    Lower,
    End,
}

/// What a joint's name says it is: an arm's or a leg's part on one side, or the head.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Arm(Side, Part),
    Leg(Side, Part),
    Head,
}

/// Reads a role out of a joint's name, in the spellings rigs use: `upperarm_l`,
/// `LeftForeArm`, `mixamorig:RightUpLeg`, `thigh.L`, `calf_r`, `Bip01 R UpperArm`. Helper
/// joints (twist, roll and IK bones, end markers) have none.
fn role(name: &str) -> Option<Role> {
    // A namespace before a colon is the rig's, not the joint's.
    let name = name.rsplit(':').next().unwrap_or(name);
    // Words are split at separators and where a capital follows a small letter.
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut previous = ' ';
    for c in name.chars() {
        let boundary =
            !c.is_ascii_alphabetic() || (c.is_ascii_uppercase() && previous.is_ascii_lowercase());
        if boundary && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if c.is_ascii_alphabetic() {
            word.push(c.to_ascii_lowercase());
        }
        previous = c;
    }
    if !word.is_empty() {
        words.push(word);
    }
    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "twist" | "roll" | "ik" | "end" | "pole" | "target" | "ctrl" | "top"
        )
    }) {
        return None;
    }
    let mut side = None;
    let mut core = String::new();
    for word in &words {
        match word.as_str() {
            "l" | "left" => side = Some(Side::Left),
            "r" | "right" => side = Some(Side::Right),
            // The rig's own mark on every joint (`Bip01 R UpperArm`, `DEF-thigh.L`,
            // `mixamorig_Head`) says nothing of which joint it is.
            "bip" | "biped" | "mixamorig" | "def" | "rig" | "bone" | "jnt" | "joint" | "bn" => {}
            word => {
                // "leftarm" written as one word.
                if let Some(rest) = word.strip_prefix("left") {
                    side = Some(Side::Left);
                    core.push_str(rest);
                } else if let Some(rest) = word.strip_prefix("right") {
                    side = Some(Side::Right);
                    core.push_str(rest);
                } else {
                    core.push_str(word);
                }
            }
        }
    }
    if core == "head" {
        return Some(Role::Head);
    }
    let side = side?;
    Some(match core.as_str() {
        "upperarm" | "uparm" | "arm" | "armupper" => Role::Arm(side, Part::Upper),
        "lowerarm" | "forearm" | "armlower" | "elbow" => Role::Arm(side, Part::Lower),
        "hand" | "wrist" => Role::Arm(side, Part::End),
        "thigh" | "upleg" | "upperleg" | "legupper" => Role::Leg(side, Part::Upper),
        "calf" | "leg" | "shin" | "lowerleg" | "leglower" | "knee" => Role::Leg(side, Part::Lower),
        "foot" | "ankle" => Role::Leg(side, Part::End),
        _ => return None,
    })
}

/// A limb's three joints: where it starts, its elbow or knee, and its end.
#[derive(Clone, Copy)]
struct Limb {
    upper: usize,
    lower: usize,
    end: usize,
}

struct Rig {
    hips: usize,
    chest: usize,
    head: Option<usize>,
    /// Right, then left, as the player's bones are listed.
    arms: [Limb; 2],
    legs: [Limb; 2],
}

fn depth(joints: &[Joint], mut joint: usize) -> usize {
    let mut depth = 0;
    while let Some(parent) = joints[joint].parent {
        joint = parent;
        depth += 1;
    }
    depth
}

/// The joint two others both descend from.
fn common_ancestor(joints: &[Joint], a: usize, b: usize) -> Option<usize> {
    let ancestors = |mut joint: usize| {
        let mut list = Vec::new();
        while let Some(parent) = joints[joint].parent {
            list.push(parent);
            joint = parent;
        }
        list
    };
    let of_b = ancestors(b);
    ancestors(a).into_iter().find(|joint| of_b.contains(joint))
}

fn find_rig(joints: &[Joint]) -> Result<Rig> {
    // Of several joints with one role (a rig's control copies), the one nearest the root.
    let find = |wanted: Role| {
        joints
            .iter()
            .enumerate()
            .filter(|(_, joint)| role(&joint.name) == Some(wanted))
            .min_by_key(|(index, _)| depth(joints, *index))
            .map(|(index, _)| index)
    };
    let limb = |make: fn(Side, Part) -> Role, side: Side, what: &str| -> Result<Limb> {
        let part = |part: Part, name: &str| {
            find(make(side, part)).with_context(|| {
                format!(
                    "the skeleton has no {} {what} {name} this client knows by name",
                    if side == Side::Left { "left" } else { "right" }
                )
            })
        };
        Ok(Limb {
            upper: part(Part::Upper, "upper bone")?,
            lower: part(Part::Lower, "lower bone")?,
            end: part(Part::End, "end")?,
        })
    };
    let arms = [
        limb(Role::Arm, Side::Right, "arm")?,
        limb(Role::Arm, Side::Left, "arm")?,
    ];
    let legs = [
        limb(Role::Leg, Side::Right, "leg")?,
        limb(Role::Leg, Side::Left, "leg")?,
    ];
    Ok(Rig {
        hips: common_ancestor(joints, legs[0].upper, legs[1].upper)
            .context("the skeleton's legs share no hips")?,
        chest: common_ancestor(joints, arms[0].upper, arms[1].upper)
            .context("the skeleton's arms share no chest")?,
        head: find(Role::Head),
        arms,
        legs,
    })
}

fn position(matrix: &Mat4) -> Vec3 {
    matrix.w_axis.truncate()
}

/// A joint's turn, without its scale.
fn turn(matrix: &Mat4) -> Mat3 {
    let (_, rotation, _) = matrix.to_scale_rotation_translation();
    Mat3::from_quat(rotation.normalize())
}

/// The player's turn of a bone as `[pitch, yaw, roll]` in degrees: ModelRenderer's order,
/// about X, then Y, then Z.
fn angles(turn: Mat3) -> [f32; 3] {
    let (z, y, x) = Quat::from_mat3(&turn).normalize().to_euler(EulerRot::ZYX);
    [x, y, z].map(f32::to_degrees)
}

/// Brings each value of a run of angles within half a turn of the one before, so that the
/// blend between two keys never goes the long way round.
fn unwrap(values: &mut [[f32; 3]], axes: std::ops::Range<usize>) {
    for index in 1..values.len() {
        for axis in axes.clone() {
            let previous = values[index - 1][axis];
            let value = &mut values[index][axis];
            *value -= ((*value - previous) / 360.).round() * 360.;
        }
    }
}

/// Steadies a run of folds (`[angle, hinge turn, twist]` in degrees). A fold's direction is
/// only as sure as the fold is deep: as a limb straightens, the hinge that says which way it
/// folds swings wildly, and a fold passing through straight comes out the other side with
/// its hinge half a turn round. So the hinge follows what it measured only as far as the
/// fold is deep, and a fold through zero keeps its hinge and changes sign instead.
fn steady_folds(values: &mut [[f32; 3]]) {
    /// A fold this deep, in degrees, says its own direction.
    const SURE: f32 = 12.;
    let near = |from: f32, to: f32| to - ((to - from) / 360.).round() * 360.;
    // The first moments take the direction of the first fold deep enough to have one.
    let first = values
        .iter()
        .position(|value| value[0].abs() >= SURE)
        .unwrap_or(0);
    let mut hinge = values.get(first).map_or(0., |value| value[1]);
    for index in (0..first).rev() {
        values[index][1] = hinge;
    }
    hinge = values.first().map_or(0., |value| value[1]);
    for value in values.iter_mut() {
        let mut measured = near(hinge, value[1]);
        // Nearer the opposite direction: the same fold, through straight.
        if (measured - hinge).abs() > 90. {
            measured = near(hinge, measured + 180.);
            value[0] = -value[0];
        }
        let trust = (value[0].abs() / SURE).min(1.);
        hinge += (measured - hinge) * trust;
        value[1] = hinge;
    }
}

/// Takes the shake out of a run of values: each becomes a quarter of the one before, half
/// of itself and a quarter of the one after. The ends stay where they are.
fn smooth(values: &mut [[f32; 3]]) {
    let before = values.to_vec();
    for index in 1..values.len().saturating_sub(1) {
        for axis in 0..3 {
            values[index][axis] = before[index - 1][axis] * 0.25
                + before[index][axis] * 0.5
                + before[index + 1][axis] * 0.25;
        }
    }
}

/// Keeps the keys a straight blend between the others cannot stand in for, to within
/// `tolerance`: the first and last, and between them the one furthest off, and so on.
fn simplify(values: &[[f32; 3]], tolerance: f32) -> Vec<usize> {
    let mut keep = vec![false; values.len()];
    if values.is_empty() {
        return Vec::new();
    }
    keep[0] = true;
    keep[values.len() - 1] = true;
    let mut spans = vec![(0, values.len() - 1)];
    while let Some((from, to)) = spans.pop() {
        let mut worst = (tolerance, None);
        for index in from + 1..to {
            let share = (index - from) as f32 / (to - from) as f32;
            let off = (0..3)
                .map(|axis| {
                    let blend =
                        values[from][axis] + (values[to][axis] - values[from][axis]) * share;
                    (values[index][axis] - blend).abs()
                })
                .fold(0., f32::max);
            if off > worst.0 {
                worst = (off, Some(index));
            }
        }
        if let Some(index) = worst.1 {
            keep[index] = true;
            spans.push((from, index));
            spans.push((index, to));
        }
    }
    (0..values.len()).filter(|index| keep[*index]).collect()
}

/// A turn as a lean about a level hinge over a twist about the bone's length: `[lean, the
/// hinge's turn, twist]` in degrees, the hinge at turn t being (cos t, 0, -sin t).
fn lean_and_twist(turn: Quat) -> [f32; 3] {
    let twist = Quat::from_xyzw(0., turn.y, 0., turn.w);
    let twist = if twist.length_squared() > 1e-12 {
        twist.normalize()
    } else {
        Quat::IDENTITY
    };
    let (axis, lean) = (turn * twist.inverse()).to_axis_angle();
    let (twist_axis, twist_angle) = twist.to_axis_angle();
    [
        lean.to_degrees(),
        (-axis.z).atan2(axis.x).to_degrees(),
        (twist_angle * twist_axis.y.signum()).to_degrees(),
    ]
}

/// The turn of a bone's folded half against the rest of it, as that bone's bend. The hinge
/// is kept within a quarter turn of straight across, so a fold the unnatural way is a
/// negative one.
pub(super) fn fold(bone: Bone, turn: Quat) -> [f32; 3] {
    let [lean, mut hinge, mut twist] = lean_and_twist(turn.normalize());
    if twist.abs() > 180. {
        twist -= 360. * twist.signum();
    }
    // Hardly a fold: its hinge is anyone's guess.
    if lean < 0.01 {
        return [0., 0., twist];
    }
    // A forearm folds toward the front, a shin and the chest the other way about.
    let mut angle = match bone {
        Bone::RightArm | Bone::LeftArm => -lean,
        _ => lean,
    };
    if hinge.abs() > 90.01 {
        hinge -= 180. * hinge.signum();
        angle = -angle;
    }
    [angle, hinge, twist]
}

/// The turn from a motion's world to the player's model (X to its left, Y down, Z to its
/// back), from which way is up and where the right and the left shoulder rest.
fn model_axes(up: Vec3, right: Vec3, left: Vec3) -> Result<Mat3> {
    let up = up.normalize_or_zero();
    ensure!(up != Vec3::ZERO, "the motion does not say which way is up");
    let across = left - right;
    let left = (across - up * across.dot(up)).normalize_or_zero();
    ensure!(
        left != Vec3::ZERO,
        "the skeleton's shoulders are on top of one another"
    );
    let forward = left.cross(up);
    Ok(Mat3::from_cols(left, -up, -forward).transpose())
}

/// Adds the track of these values, one a tick, unless they never leave rest.
fn add_track(
    tracks: &mut Vec<Track>,
    bone: Bone,
    channel: Channel,
    values: &[[f32; 3]],
    tolerance: f32,
) {
    let rest = channel.rest();
    if values
        .iter()
        .all(|value| (0..3).all(|axis| (value[axis] - rest[axis]).abs() <= tolerance))
    {
        return;
    }
    let keys = simplify(values, tolerance)
        .into_iter()
        .map(|index| Key {
            tick: index as f32,
            value: values[index].map(|v| (v * 100.).round() / 100.),
            ease: Ease::Linear,
        })
        .collect();
    tracks.push(Track {
        target: Target::Bone(bone),
        channel,
        keys,
    });
}

/// The joints of the player's own skeleton: each bone's, and that of its folded half.
type Player = [(Bone, Option<usize>, Option<usize>); super::BONES];

/// The player's own bones, if that is what the skeleton is: it has every limb, each with its
/// folded half.
fn find_player(joints: &[Joint]) -> Option<Player> {
    let find = |part: (Bone, bool)| {
        joints
            .iter()
            .enumerate()
            .filter(|(_, joint)| player_part(&joint.name) == Some(part))
            .min_by_key(|(index, _)| depth(joints, *index))
            .map(|(index, _)| index)
    };
    let player = Bone::ALL.map(|bone| {
        let joint = find((bone, false));
        // A half counts only where it hangs from its own bone.
        let half =
            find((bone, true)).filter(|half| joint.is_some() && joints[*half].parent == joint);
        (bone, joint, half)
    });
    player
        .iter()
        .all(|(bone, _, half)| {
            matches!(bone, Bone::Root | Bone::Head | Bone::Torso) || half.is_some()
        })
        .then_some(player)
}

/// The tracks of a motion of the player itself: each bone's turn and offset since rest,
/// against the joint it hangs from, and its folded half's turn against it.
fn player_tracks(motion: &Motion, player: &Player) -> Result<Vec<Track>> {
    let rest = |joint: usize| position(&motion.rest[joint]);
    let joint_of = |bone: Bone| player[bone as usize].1.context("a limb is missing");
    let to_model = model_axes(
        motion.up,
        rest(joint_of(Bone::RightArm)?),
        rest(joint_of(Bone::LeftArm)?),
    )?;
    // A leg's halves are 6 pixels each.
    let (_, Some(hip), Some(knee)) = player[Bone::RightLeg as usize] else {
        bail!("a leg is missing");
    };
    let thigh = (rest(knee) - rest(hip)).length();
    ensure!(thigh > 1e-6, "the skeleton's legs have no length");
    let pixels = 6. / thigh;

    let since_rest = |frame: &[Mat4], joint: Option<usize>| {
        joint.map_or(Mat3::IDENTITY, |joint| {
            to_model
                * turn(&frame[joint])
                * turn(&motion.rest[joint]).transpose()
                * to_model.transpose()
        })
    };
    // Where a joint is from the one it hangs from, in the player's axes.
    let from_parent = |pose: &[Mat4], joint: usize| {
        let parent = motion.joints[joint]
            .parent
            .map_or(Vec3::ZERO, |parent| position(&pose[parent]));
        to_model * (position(&pose[joint]) - parent)
    };
    let mut tracks = Vec::new();
    for &(bone, joint, half) in player {
        let Some(joint) = joint else {
            continue;
        };
        let mut rot = Vec::with_capacity(motion.frames.len());
        let mut pos = Vec::with_capacity(motion.frames.len());
        let mut bend = Vec::with_capacity(motion.frames.len());
        for frame in &motion.frames {
            let own = since_rest(frame, Some(joint));
            let parent = since_rest(frame, motion.joints[joint].parent).transpose();
            rot.push(angles(parent * own));
            let moved = parent * from_parent(frame, joint) - from_parent(&motion.rest, joint);
            pos.push((moved * pixels).to_array());
            if half.is_some() {
                let turned = own.transpose() * since_rest(frame, half);
                bend.push(fold(bone, Quat::from_mat3(&turned)));
            }
        }
        unwrap(&mut rot, 0..3);
        unwrap(&mut bend, 2..3);
        steady_folds(&mut bend);
        // Keyed by hand for this very body: nothing to smooth, and little to leave out.
        add_track(&mut tracks, bone, Channel::Rot, &rot, 0.1);
        add_track(&mut tracks, bone, Channel::Pos, &pos, 0.02);
        add_track(&mut tracks, bone, Channel::Bend, &bend, 0.1);
    }
    Ok(tracks)
}

/// Fits `motion` to the player, as a clip named `name` filed under `id`.
pub fn retarget(motion: &Motion, id: &str, name: &str) -> Result<Clip> {
    let joints = &motion.joints;
    ensure!(
        motion.rest.len() == joints.len()
            && motion
                .frames
                .iter()
                .all(|frame| frame.len() == joints.len()),
        "the motion's poses do not match its skeleton"
    );
    ensure!(
        motion.frames.len() >= 2,
        "the motion has less than two moments"
    );
    let (tracks, waist_carries) = match find_player(joints) {
        Some(player) => {
            // Its arms may hang from the chest, or stand apart and be keyed to follow it.
            let arm = player[Bone::RightArm as usize].1;
            let chest = player[Bone::Torso as usize].2;
            let rides = std::iter::successors(arm, |joint| joints[*joint].parent)
                .any(|joint| Some(joint) == chest);
            (player_tracks(motion, &player)?, rides)
        }
        None => (fitted_tracks(motion)?, true),
    };
    ensure!(!tracks.is_empty(), "the motion does not move the skeleton");

    // A motion that ends as it began comes round again.
    let length = (motion.frames.len() - 1) as f32;
    let mut clip = Clip {
        id: id.to_owned(),
        name: super::display_name(name),
        length,
        looping: false,
        loop_start: 0.,
        hold: false,
        replay: false,
        particles: Vec::new(),
        first_person: super::FirstPerson::No,
        fade_in: 3.,
        fade_out: 4.,
        cancel_on_move: true,
        // The motion has the head where it wants it.
        head_follows_look: false,
        waist_carries,
        tracks,
        models: Vec::new(),
        source: Arc::from(""),
    };
    let (first, last) = (clip.sample(0.), clip.sample(length));
    clip.looping = first.iter().zip(&last).all(|(a, b)| {
        let near = |a: Option<[f32; 3]>, b: Option<[f32; 3]>, within: f32| {
            let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
            a.iter().zip(b).all(|(a, b)| (a - b).abs() <= within)
        };
        near(a.rot, b.rot, 0.2) && near(a.pos, b.pos, 1.) && near(a.bend, b.bend, 0.3)
    });
    clip.source = Arc::from(clip.to_json(true));
    Ok(clip)
}

/// The tracks of another skeleton's motion, fitted to the player as the top of this file
/// tells.
fn fitted_tracks(motion: &Motion) -> Result<Vec<Track>> {
    let rig = find_rig(&motion.joints)?;
    let rest = |joint: usize| position(&motion.rest[joint]);

    // The player's axes in the motion's world, from the rest pose.
    let up = motion.up.normalize_or_zero();
    let to_model = model_axes(up, rest(rig.arms[0].upper), rest(rig.arms[1].upper))?;
    // A joint's turn since rest, seen in the player's axes.
    let rest_turns: Vec<Mat3> = motion.rest.iter().map(turn).collect();
    let since_rest = |frame: &[Mat4], joint: usize| {
        to_model * turn(&frame[joint]) * rest_turns[joint].transpose() * to_model.transpose()
    };

    // The player's limb at rest hangs straight down facing forward; a source limb rests along
    // its own bone. This is the turn from the one to the other, in the player's axes.
    let limb_rest = |limb: Limb| -> Result<Mat3> {
        let along = (to_model * (rest(limb.lower) - rest(limb.upper))).normalize_or_zero();
        ensure!(along != Vec3::ZERO, "a limb of the skeleton has no length");
        // Keep the limb's back (+Z) as near the body's back as its direction allows.
        let back = [Vec3::Z, Vec3::X]
            .into_iter()
            .map(|axis| (axis - along * axis.dot(along)).normalize_or_zero())
            .find(|axis| *axis != Vec3::ZERO)
            .unwrap_or(Vec3::Z);
        Ok(Mat3::from_cols(along.cross(back), along, back))
    };
    let arm_rest = [limb_rest(rig.arms[0])?, limb_rest(rig.arms[1])?];
    let leg_rest = [limb_rest(rig.legs[0])?, limb_rest(rig.legs[1])?];

    // The player's hips are 12 pixels up; the source's are its legs' length up.
    let leg_length = |limb: Limb| {
        (rest(limb.lower) - rest(limb.upper)).length()
            + (rest(limb.end) - rest(limb.lower)).length()
    };
    let source_legs = (leg_length(rig.legs[0]) + leg_length(rig.legs[1])) / 2.;
    ensure!(source_legs > 1e-6, "the skeleton's legs have no length");
    let pixels = 12. / source_legs;

    let count = motion.frames.len();
    let mut root_pos = vec![[0.; 3]; count];
    let mut root_rot = vec![[0.; 3]; count];
    let mut waist = vec![[0.; 3]; count];
    let mut head = vec![[0.; 3]; count];
    let mut limb_rot = [(); 4].map(|()| vec![[0.; 3]; count]);
    let mut limb_bend = [(); 4].map(|()| vec![[0_f32; 3]; count]);
    // The dance starts where the player stands: travel is counted from the first moment,
    // height from the rest pose.
    let start = position(&motion.frames[0][rig.hips]);
    for (index, frame) in motion.frames.iter().enumerate() {
        let hips = since_rest(frame, rig.hips);
        let chest = since_rest(frame, rig.chest);
        let at = position(&frame[rig.hips]);
        let travel = at - start;
        let rise = (at - rest(rig.hips)).dot(up);
        let moved = to_model * (travel - up * travel.dot(up) + up * rise) * pixels;
        root_pos[index] = moved.to_array();
        root_rot[index] = angles(hips);

        // The chest over the hips: a twist about the spine, then a lean about a level hinge.
        let over = Quat::from_mat3(&(hips.transpose() * chest)).normalize();
        waist[index] = lean_and_twist(over);
        if let Some(joint) = rig.head {
            head[index] = angles(chest.transpose() * since_rest(frame, joint));
        }
        // Arms ride the chest, legs the hips; a limb is right then left.
        for (slot, (limb, at_rest, parent, forward)) in [
            (rig.arms[0], arm_rest[0], chest, -1.),
            (rig.arms[1], arm_rest[1], chest, -1.),
            (rig.legs[0], leg_rest[0], hips, 1.),
            (rig.legs[1], leg_rest[1], hips, 1.),
        ]
        .into_iter()
        .enumerate()
        {
            let upper = since_rest(frame, limb.upper) * at_rest;
            limb_rot[slot][index] = angles(parent.transpose() * upper);
            // Where the hand or foot is from the elbow or knee, as the limb's box sees it:
            // straight on is down its length (+Y).
            let reach = to_model * (position(&frame[limb.end]) - position(&frame[limb.lower]));
            let reach = (upper.transpose() * reach).normalize_or_zero();
            let fold = reach.y.clamp(-1., 1.).acos();
            // A fold of `angle` about the hinge at turn t points the lower half along
            // (sin a sin t, cos a, sin a cos t), with a the angle for a leg and its negative
            // for an arm.
            let hinge = (forward * reach.x).atan2(forward * reach.z);
            limb_bend[slot][index] = [fold.to_degrees(), hinge.to_degrees(), 0.];
        }
    }

    let mut tracks: Vec<Track> = Vec::new();
    let mut track = |bone: Bone, channel: Channel, mut values: Vec<[f32; 3]>, tolerance: f32| {
        match channel {
            Channel::Rot => unwrap(&mut values, 0..3),
            Channel::Bend => {
                unwrap(&mut values, 2..3);
                steady_folds(&mut values);
            }
            _ => {}
        }
        smooth(&mut values);
        add_track(&mut tracks, bone, channel, &values, tolerance);
    };
    let [right_arm, left_arm, right_leg, left_leg] = limb_rot;
    let [right_elbow, left_elbow, right_knee, left_knee] = limb_bend;
    track(Bone::Root, Channel::Pos, root_pos, 0.04);
    track(Bone::Root, Channel::Rot, root_rot, 0.6);
    track(Bone::Torso, Channel::Bend, waist, 0.6);
    if rig.head.is_some() {
        track(Bone::Head, Channel::Rot, head, 0.6);
    }
    for (bone, rot, bend) in [
        (Bone::RightArm, right_arm, right_elbow),
        (Bone::LeftArm, left_arm, left_elbow),
        (Bone::RightLeg, right_leg, right_knee),
        (Bone::LeftLeg, left_leg, left_knee),
    ] {
        track(bone, Channel::Rot, rot, 0.6);
        track(bone, Channel::Bend, bend, 0.6);
    }
    Ok(tracks)
}

#[cfg(test)]
pub(crate) mod tests;
