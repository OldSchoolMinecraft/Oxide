//! Release 1.12's ModelParrot, for the pet parrots (`pet::parrot`).

use super::*;
use glam::Mat4;

/// How large a young parrot is against a grown one. Minecraft has no young parrots.
const YOUNG: f32 = 0.6;

/// ModelParrot in the state EntityParrot is in: flying while it is in the air, with its legs
/// tucked back; standing on the ground, its legs walking; and at a party, where its head, body,
/// wings and tail circle by the cosine and sine of its age in whole ticks while its head
/// rocks. A pet's 16 is 1 while it dances. The wings beat by RenderParrot's bob, which also
/// lifts the whole bird.
pub(super) fn parrot(b: &mut Builder<'_>, entity: &Entity, swing: [f32; 2], now: Instant) {
    use std::f32::consts::PI;
    if entity.byte(12) != 0 {
        b.scale *= YOUNG;
    }
    let party = entity.byte(16) & 1 != 0;
    let flying = entity.airborne && !party;
    // RenderParrot.handleRotationFloat: the sine of the flap, by how fast it flaps.
    let beat = entity.mob_animation.parrot_beat(entity.partial_tick(now));
    // ticksExisted: the party's steps are a whole radian apart, which is its jerk.
    let ticks = (now.saturating_duration_since(entity.created).as_secs_f32() * 20.).floor();
    let (across, down) = if party {
        (animation_cos(ticks), animation_sin(ticks))
    } else {
        (0., beat * 0.3)
    };
    let head_turn = if party {
        [0., 0., animation_sin(ticks) * 0.4]
    } else {
        [b.angles.pitch, b.angles.head_turn, 0.]
    };
    let head_pivot = [across, 15.69 + down, -2.76];

    // The head, and what rides on it: its top, the two halves of its beak, and its crest.
    let [x, y, z] = head_turn;
    b.add(Part::java(head_pivot, [-1., -1.5, -1.], [2., 3., 2.], [2, 2]).java_rotate(x, y, z));
    let java = java_mirror();
    b.root = Some(
        java * Mat4::from_translation(head_pivot.into())
            * Mat4::from_rotation_z(z)
            * Mat4::from_rotation_y(y)
            * Mat4::from_rotation_x(x)
            * java,
    );
    for (pivot, min, size, uv) in [
        ([0., -2., -1.], [-1., -0.5, -2.], [2., 1., 4.], [10, 0]),
        ([0., -0.5, -1.5], [-0.5, -1., -0.5], [1., 2., 1.], [11, 7]),
        ([0., -1.75, -2.45], [-0.5, 0., -0.5], [1., 2., 1.], [16, 7]),
    ] {
        b.add(Part::java(pivot, min, size, uv));
    }
    // The crest is a box with no width: only its two sides are anything to draw, a hair apart
    // so that each is seen from its own side.
    let crest =
        Part::java([0., -2.15, 0.15], [0.; 3], [0.; 3], [0, 0]).java_rotate(-0.2214, 0., 0.);
    let (y1, y2, z1, z2, gap) = (-4., 1., -2., 2., 0.01);
    b.sheet(
        &crest,
        [[gap, y1, z2], [gap, y1, z1], [gap, y2, z1], [gap, y2, z2]],
        [[1., 0.], [0., 0.], [0., 1.], [1., 1.]],
        [6, 22, 4, 5],
    );
    b.sheet(
        &crest,
        [
            [-gap, y1, z1],
            [-gap, y1, z2],
            [-gap, y2, z2],
            [-gap, y2, z1],
        ],
        [[1., 0.], [0., 0.], [0., 1.], [1., 1.]],
        [2, 22, 4, 5],
    );
    b.root = None;

    b.add(
        Part::java(
            [across, 16.5 + down, -3.],
            [-1.5, 0., -1.5],
            [3., 6., 3.],
            [2, 8],
        )
        .java_rotate(0.4937, 0., 0.),
    );
    // The tail swings with the legs, except at a party.
    let tail = 1.015 + if party { 0. } else { swing[0] / 1.4 * 0.3 };
    b.add(
        Part::java(
            [across, 21.07 + down, 1.16],
            [-1.5, -1., -1.],
            [3., 4., 1.],
            [22, 1],
        )
        .java_rotate(tail, 0., 0.),
    );
    // The left wing and the right: folded back, and opened by the beat.
    for side in [1., -1.] {
        b.add(
            Part::java(
                [side * 1.5 + across, 16.94 + down, -2.76],
                [-0.5, 0., -1.5],
                [1., 5., 3.],
                [19, 8],
            )
            .java_rotate(-0.6981, -PI, side * (-0.0873 - beat)),
        );
    }
    // The left leg and the right: walking on the ground, tucked back in the air, and splayed
    // at a party, where they keep to the ground while the rest of the bird circles.
    for (side, walk) in [(1., swing[0]), (-1., swing[1])] {
        let turn = -0.0299
            + if party {
                0.
            } else if flying {
                0.6981317
            } else {
                walk
            };
        let splay = if party { side * -0.34906584 } else { 0. };
        let height = 22. + if party { 0. } else { down };
        b.add(
            Part::java(
                [side, height, -1.05],
                [-0.5, 0., -0.5],
                [1., 2., 1.],
                [14, 18],
            )
            .java_rotate(turn, 0., splay),
        );
    }
}
