//! The blaze and the magma cube of Release 1.0.

use super::*;

/// ModelBlaze: a head, and twelve rods in three rings that turn about it, the middle one the
/// slowest, each rod bobbing in its own time.
pub(super) fn blaze(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    use std::f32::consts::PI;
    // RenderLiving.handleRotationFloat: its age in ticks.
    let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
    b.add(Part::java([0.; 3], [-4.; 3], [8.; 3], [0, 0]).java_rotate(
        b.angles.pitch,
        b.angles.head_turn,
        0.,
    ));
    for i in 0..12_u8 {
        let n = f32::from(i);
        let around = f32::from(i % 4);
        let (angle, out, height) = match i / 4 {
            0 => (
                age * PI * -0.1,
                9.,
                -2. + animation_cos((n * 2. + age) * 0.25),
            ),
            1 => (
                PI / 4. + age * PI * 0.03,
                7.,
                2. + animation_cos((n * 2. + age) * 0.25),
            ),
            _ => (
                0.471_238_94 + age * PI * -0.05,
                5.,
                11. + animation_cos((n * 1.5 + age) * 0.5),
            ),
        };
        let angle = angle + around;
        let pivot = [
            animation_cos(angle) * out,
            height,
            animation_sin(angle) * out,
        ];
        b.add(Part::java(pivot, [0.; 3], [2., 8., 2.], [0, 16]));
    }
}

/// ModelMagmaCube and RenderMagmaCube: a core within eight slices, which part as it leaps
/// and are pressed flat, with the whole of it, as it lands.
pub(super) fn magma_cube(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    let size = f32::from(entity.byte(16).max(1));
    let squish = entity.mob_animation.squish(entity.partial_tick(now));
    let inverse = 1. / (squish / (size * 0.5 + 1.) + 1.);
    b.scale *= size;
    b.stretch = Vec3::new(inverse, 1. / inverse, inverse);
    b.add(Part::java([0.; 3], [-2., 18., -2.], [4.; 3], [0, 16]));
    for i in 0..8_u8 {
        let uv = match i {
            2 => [24, 10],
            3 => [24, 19],
            _ => [0, i],
        };
        let n = f32::from(i);
        let apart = -(4. - n) * squish.max(0.) * 1.7;
        b.add(Part::java(
            [0., apart, 0.],
            [-4., 16. + n, -4.],
            [8., 1., 8.],
            uv,
        ));
    }
}
