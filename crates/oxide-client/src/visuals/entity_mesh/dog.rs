//! The pet dogs (`pet::dog`): a resource pack's custom entity model for the wolf, drawn as
//! OptiFine draws it over release 1.20's WolfModel.
//!
//! The pack's model hangs on the wolf's own parts and is posed by them, so those are made as
//! WolfModel makes them (`wolf_parts`): where each is, standing and sitting, how the legs and
//! the tail swing, and where the head looks. The pack's animations then move its own nodes,
//! reading the wolf's where they wish (`body.rx` under 1 is how the pack tells a sitting dog),
//! and every node is drawn where its parents put it.

use super::*;
use crate::{
    emote::model::{Cube, CubeUv, TEXTURE_SIDE, layers},
    pet::cem::{State, Transform},
};

fn at(point: [f32; 3]) -> Mat4 {
    Mat4::from_translation(point.into())
}

/// A ModelPart's own move: to its place, its turn about Z, then Y, then X, and its size.
fn local(transform: &Transform) -> Mat4 {
    let [x, y, z] = transform.r;
    at(transform.t)
        * Mat4::from_quat(Quat::from_euler(glam::EulerRot::ZYX, z, y, x))
        * Mat4::from_scale(transform.s.into())
}

/// How a wolf is, for its parts to be posed by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Stance {
    pub sitting: bool,
    /// How far through its walk it is, and how fast it walks.
    pub limb_swing: f32,
    pub limb_speed: f32,
    /// Its head's pitch and its turn from its body, in radians, and how far it holds it on
    /// one side.
    pub head_pitch: f32,
    pub head_turn: f32,
    pub head_roll: f32,
}

/// WolfModel's parts, in `pet::dog::PARTS`' order (head, body, mane, the hind legs right and
/// left, the front legs right and left, tail), as prepareMobModel and setupAnim pose a tamed
/// wolf in full health.
pub(super) fn wolf_parts(stance: Stance) -> [Transform; 8] {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let part = |t: [f32; 3], r: [f32; 3]| Transform { t, r, s: [1.; 3] };
    let swing = |offset: f32| {
        crate::entities::animation_cos(stance.limb_swing * 0.6662 + offset)
            * 1.4
            * stance.limb_speed
    };
    let head = part(
        [-1., 13.5, -7.],
        [stance.head_pitch, stance.head_turn, stance.head_roll],
    );
    // EntityWolf.getTailAngle: a tamed wolf with nothing wrong with it holds its tail up.
    let tail = [0.55 * PI, swing(0.), 0.];
    if stance.sitting {
        [
            head,
            part([0., 18., 0.], [FRAC_PI_4, 0., 0.]),
            part([-1., 16., -3.], [1.2566371, 0., 0.]),
            part([-2.5, 22.7, 2.], [4.712389, 0., 0.]),
            part([0.5, 22.7, 2.], [4.712389, 0., 0.]),
            part([-2.49, 17., -4.], [5.811947, 0., 0.]),
            part([0.51, 17., -4.], [5.811947, 0., 0.]),
            part([-1., 21., 6.], tail),
        ]
    } else {
        [
            head,
            part([0., 14., 2.], [FRAC_PI_2, 0., 0.]),
            part([-1., 14., -3.], [FRAC_PI_2, 0., 0.]),
            part([-2.5, 16., 7.], [swing(0.), 0., 0.]),
            part([0.5, 16., 7.], [swing(PI), 0., 0.]),
            part([-2.5, 16., -4.], [swing(PI), 0., 0.]),
            part([0.5, 16., -4.], [swing(0.), 0., 0.]),
            part([-1., 12., 8.], tail),
        ]
    }
}

/// Draws a dog in the skin its entity's 18 names. `None` when the pack has no such skin, and
/// when a page of its texture has no layer to be drawn from this frame.
pub(super) fn dog(b: &mut Builder<'_>, entity: &Entity, now: Instant) -> Option<()> {
    let model = crate::pet::dog::model(entity.byte(18))?;
    let pages: Vec<u32> = model
        .pages
        .iter()
        .map(|page| layers::layer(page))
        .collect::<Option<_>>()?;
    let young = entity.byte(12) != 0;
    let sitting = entity.byte(16) & 1 != 0;
    let (limb_swing, limb_speed) = entity.limb_pose(now);
    let partial = entity.partial_tick(now);
    let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
    let mut parts = wolf_parts(Stance {
        sitting,
        limb_swing,
        limb_speed,
        head_pitch: b.angles.pitch,
        head_turn: b.angles.head_turn,
        // A patted dog holds its head on one side, as a wolf does at the sight of a bone.
        head_roll: entity.mob_animation.interest_angle(partial),
    });
    let state = State {
        limb_swing,
        limb_speed,
        age,
        time: age,
        head_yaw: b.angles.head_turn.to_degrees(),
        head_pitch: b.angles.pitch.to_degrees(),
        is_child: young,
        is_sitting: sitting,
        is_tamed: true,
        is_on_ground: !entity.airborne,
        id: 0.,
    };
    let mut nodes: Vec<Transform> = model.jem.nodes.iter().map(|node| node.rest).collect();
    model
        .jem
        .animate(&model.animations, &state, &mut parts, &mut nodes);
    // AgeableListModel.renderToBuffer: a young one's head is as large as ever, set five
    // pixels lower and two back, over the rest of it at half the size.
    let frame = b.java_frame();
    let (head, body) = if young {
        (
            frame * at([0., 5., 2.]),
            frame * Mat4::from_scale(Vec3::splat(0.5)) * at([0., 24., 0.]),
        )
    } else {
        (frame, frame)
    };
    let parts: Vec<Mat4> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| if index == 0 { head } else { body } * local(part))
        .collect();
    let mut placed: Vec<Mat4> = Vec::with_capacity(model.links.len());
    for link in &model.links {
        let parent = link
            .parent
            .map_or(parts[link.part], |parent| placed[parent]);
        let matrix = parent * local(&nodes[link.node]);
        placed.push(matrix);
        for piece in &link.pieces {
            for (page, faces) in &piece.faces {
                let cube = Cube {
                    min: piece.cube.min,
                    size: piece.cube.size,
                    inflate: piece.cube.inflate,
                    mirror: piece.cube.mirror,
                    uv: CubeUv::Faces(*faces),
                    rotation: [0.; 3],
                    pivot: [0.; 3],
                };
                props::cube_faces(b, matrix, &cube, [TEXTURE_SIDE as f32; 2], pages[*page]);
            }
        }
    }
    Some(())
}
