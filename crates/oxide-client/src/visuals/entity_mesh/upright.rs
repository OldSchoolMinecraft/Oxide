//! The pets that walk upright (`pet::upright`): the mini Herobrine, which is the player's own
//! model in its own skin, and release 1.6.4's enderman.

use super::models::{biped, biped_pose};
use super::*;
use crate::pet::upright::{BABY, ENDERMAN_SCALE, HEROBRINE_SCALE};

/// A mini Herobrine: ModelBiped half the size, in the skin `pet::upright` has for it or, with
/// none, the default one. A young one is the baby. `None` when its skin has no layer to be
/// drawn from this frame.
pub(super) fn herobrine(
    b: &mut Builder<'_>,
    entity: &Entity,
    swing: [f32; 2],
    now: Instant,
) -> Option<()> {
    b.material = match crate::pet::upright::herobrine() {
        Some(skin) => Material::Player {
            layer: crate::emote::model::layers::layer(&skin.texture)?,
            modern: skin.modern,
            slim: false,
        },
        None => Material::Skin(Skin::Player),
    };
    // RenderPlayer draws a player fifteen sixteenths the size of the model.
    b.scale *= 0.9375 * HEROBRINE_SCALE;
    let (start, feet, unit) = (b.mesh.vertices.len(), b.base, b.scale);
    biped(b, entity, swing, false, false, now);
    if entity.byte(12) != 0 {
        baby(&mut b.mesh.vertices[start..], feet, unit);
    }
    Some(())
}

/// Makes a biped just drawn a baby, as ModelBiped.render does a child, only more so: the body
/// is `BABY.0` the size about its feet, and the head `BABY.1` the size, set down on it. The
/// head and what it wears are the model's first two boxes.
fn baby(vertices: &mut [crate::mesh::Vertex], feet: Vec3, unit: f32) {
    const HEAD: usize = 2 * 24;
    let (body, head) = BABY;
    // The neck is 24 model pixels over the feet.
    let neck = 24. * unit;
    for (index, vertex) in vertices.iter_mut().enumerate() {
        let from_feet = Vec3::from_array(vertex.position) - feet;
        let placed = if index < HEAD {
            from_feet * head - Vec3::Y * (head - body) * neck
        } else {
            from_feet * body
        };
        vertex.position = (feet + placed).to_array();
    }
}

/// Release 1.6.4's ModelEnderman at `ENDERMAN_SCALE`: ModelBiped fourteen pixels taller, with
/// limbs thirty long and two thick that swing half as far as a player's and no further than
/// 0.4, and a jaw under its head. RenderEnderman draws its eyes over it unlit; here they are
/// the head again, from the lower half of `layer`.
pub(super) fn enderman(
    b: &mut Builder<'_>,
    entity: &Entity,
    swing: [f32; 2],
    layer: u32,
    now: Instant,
) {
    let (grown, young) = ENDERMAN_SCALE;
    b.scale *= if entity.byte(12) != 0 { young } else { grown };
    let pose = biped_pose(b.angles, entity, swing, false, now, false);
    let limb = |angle: f32| (angle * 0.5).clamp(-0.4, 0.4);
    let skin = Material::Region {
        layer,
        origin: [0, 0],
        glow: false,
    };
    b.material = skin;
    let [pitch, turn] = pose.head;
    let head = |inflation: f32, uv: [u8; 2]| {
        Part::java([0., -13., 0.], [-4., -8., -4.], [8.; 3], uv)
            .java_rotate(pitch, turn, 0.)
            .inflate(inflation)
    };
    b.add(head(0., [0, 0]));
    // Its jaw: ModelBiped's headwear, half a pixel smaller than the head.
    b.add(head(-0.5, [0, 16]));
    b.add(
        Part::java([0., -14., 0.], [-4., 0., -2.], [8., 12., 4.], [32, 16]).java_rotate(
            0.,
            pose.body[1],
            0.,
        ),
    );
    for side in 0..2 {
        // The right arm and leg, then the left, which are the right's mirrored.
        let [x, y, z] = pose.arms[side];
        let arm = Part::java(
            [pose.arm_pivots[side][0], -12., 0.],
            [-1., -2., -1.],
            [2., 30., 2.],
            [56, 0],
        )
        .java_rotate(limb(x), y, z);
        let leg = Part::java(
            [pose.leg_pivots[side][0], -5., 0.],
            [-1., 0., -1.],
            [2., 30., 2.],
            [56, 0],
        )
        .java_rotate(limb(pose.legs[side][0]), 0., 0.);
        if side == 1 {
            b.add(arm.mirror());
            b.add(leg.mirror());
        } else {
            b.add(arm);
            b.add(leg);
        }
    }
    // The eyes glow: the head once more, a hair larger, unlit.
    let lit = b.tint;
    b.tint = [1.; 3];
    b.material = Material::Region {
        layer,
        origin: [0, 32],
        glow: true,
    };
    b.add(head(0.02, [0, 0]));
    b.tint = lit;
    b.material = skin;
}
