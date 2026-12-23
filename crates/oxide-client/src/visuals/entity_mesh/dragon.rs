//! Release 1.6.4's ModelDragon and RenderDragon, for the pet dragons (`pet::dragon`) and, with
//! the same model, for Release 1.0's own (`end`).
//!
//! The model is built in ModelDragon's own space, Java's model pixels with Y down, where each
//! ModelRenderer is a matrix: `joint` is its rotation point and its turns, and a child's
//! follows its parent's. The builder's root carries that matrix for the boxes added under it.

use super::*;
use crate::pet::dragon::{SCALE, Tiles};
use glam::Mat4;

/// A box of a ModelRenderer: its corner, its size and its place on the sheet.
type Cuboid = ([f32; 3], [f32; 3], [u8; 2]);

/// ModelRenderer.render: to its rotation point, then turned about Z, Y and X.
fn joint(point: [f32; 3], [x, y, z]: [f32; 3]) -> Mat4 {
    Mat4::from_translation(point.into())
        * Mat4::from_rotation_z(z)
        * Mat4::from_rotation_y(y)
        * Mat4::from_rotation_x(x)
}

/// MathHelper.wrapAngleTo180: an angle in degrees from -180 up to 180.
fn wrap(degrees: f32) -> f32 {
    (degrees + 180.).rem_euclid(360.) - 180.
}

/// Adds `boxes` as they stand under `frame`, a matrix in Java's model space.
fn boxes(b: &mut Builder<'_>, frame: Mat4, boxes: &[Cuboid]) {
    b.root = Some(java_mirror() * frame * java_mirror());
    for &(min, size, uv) in boxes {
        b.add(Part::java([0.; 3], min, size, uv));
    }
}

/// A wing's skin: ModelDragon's box 56 wide and deep and nothing high, at a negative place on
/// the sheet. Only its top and its bottom have anything to draw, from the two squares at
/// `row` of the sheet. They are drawn a hair apart, the one the eye is on in front.
fn skin(b: &mut Builder<'_>, frame: Mat4, row: u8) {
    const GAP: f32 = 0.02;
    b.root = Some(java_mirror() * frame * java_mirror());
    let part = Part::java([0.; 3], [0.; 3], [0.; 3], [0, 0]);
    let (x1, x2, z1, z2) = (-56., 0., 2., 58.);
    b.sheet(
        &part,
        [
            [x2, -GAP, z2],
            [x1, -GAP, z2],
            [x1, -GAP, z1],
            [x2, -GAP, z1],
        ],
        [[1., 0.], [0., 0.], [0., 1.], [1., 1.]],
        [0, row, 56, 56],
    );
    b.sheet(
        &part,
        [[x2, GAP, z1], [x1, GAP, z1], [x1, GAP, z2], [x2, GAP, z2]],
        [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
        [56, row, 56, 56],
    );
}

const NECK: [Cuboid; 2] = [
    ([-5., -5., -5.], [10., 10., 10.], [192, 104]),
    ([-1., -9., -3.], [2., 4., 6.], [48, 0]),
];
const BODY: [Cuboid; 4] = [
    ([-12., 0., -16.], [24., 24., 64.], [0, 0]),
    ([-1., -6., -10.], [2., 6., 12.], [220, 53]),
    ([-1., -6., 10.], [2., 6., 12.], [220, 53]),
    ([-1., -6., 30.], [2., 6., 12.], [220, 53]),
];
/// The upper lip and the head.
const HEAD: [Cuboid; 2] = [
    ([-6., -1., -24.], [12., 5., 16.], [176, 44]),
    ([-8., -8., -10.], [16., 16., 16.], [112, 30]),
];
/// The scale and the nostril on the head's one side, mirrored; the other side's are the same
/// boxes at an X of 3.
const HEAD_PAIRS: [Cuboid; 2] = [
    ([-5., -12., -4.], [2., 4., 6.], [0, 0]),
    ([-5., -3., -22.], [2., 2., 4.], [112, 0]),
];

/// The layers a sheet's tiles are drawn from this frame, or `None` when one has none to be
/// drawn from yet.
fn layers(
    tiles: &Tiles,
) -> Option<[Option<u32>; crate::pet::dragon::TILES * crate::pet::dragon::TILES]> {
    let mut layers = [None; crate::pet::dragon::TILES * crate::pet::dragon::TILES];
    for (layer, tile) in layers.iter_mut().zip(tiles) {
        if let Some(tile) = tile {
            *layer = Some(crate::emote::model::layers::layer(tile)?);
        }
    }
    Some(layers)
}

/// The head's boxes under `frame`, and the jaw that hangs from it. `inflation` lifts the eyes'
/// glow off the head it is drawn over.
pub(super) fn head(b: &mut Builder<'_>, frame: Mat4, jaw: f32, inflation: f32) {
    b.root = Some(java_mirror() * frame * java_mirror());
    for (min, size, uv) in HEAD {
        b.add(Part::java([0.; 3], min, size, uv).inflate(inflation));
    }
    for (min, size, uv) in HEAD_PAIRS {
        b.add(
            Part::java([0.; 3], min, size, uv)
                .mirror()
                .inflate(inflation),
        );
        b.add(Part::java([0.; 3], [3., min[1], min[2]], size, uv).inflate(inflation));
    }
    b.root = Some(java_mirror() * frame * joint([0., 4., -8.], [jaw, 0., 0.]) * java_mirror());
    b.add(Part::java([0.; 3], [-6., 0., -16.], [12., 4., 16.], [176, 65]).inflate(inflation));
}

/// A pet dragon, the red one or the ender dragon. `None` when a texture has no layer to be
/// drawn from this frame.
pub(super) fn dragon(b: &mut Builder<'_>, entity: &Entity, red: bool, now: Instant) -> Option<()> {
    use std::f32::consts::TAU;
    let sheets = crate::pet::dragon::sheets(red);
    let skin_layers = layers(&sheets.skin)?;
    let eye_layers = layers(&sheets.eyes)?;
    let scale = if entity.byte(12) != 0 {
        SCALE.1
    } else {
        SCALE.0
    };
    let partial = entity.partial_tick(now);
    let trail = entity.mob_animation.dragon();
    b.material = Material::Tiles {
        layers: skin_layers,
        unlit: false,
    };
    // EntityDragon.getMovementOffsets: its heading in degrees, and its height in blocks of its
    // own size. One that has not ticked yet has only where it is.
    let here = (b.angles.body_yaw.to_degrees(), entity.transform(now).0.y);
    let offsets = |ticks: usize| {
        let (yaw, height) = trail.map_or(here, |trail| trail.offsets(ticks, partial));
        (yaw, (height / f64::from(scale)) as f32)
    };
    // prevAnimTime and animTime.
    let beat = trail.map_or(0., |trail| trail.beat(partial)) * TAU;
    b.scale *= scale;
    let (_, head_frame, jaw) = model(b, &offsets, beat);

    // RenderDragon.renderGlow: the eyes' texture over the model again, unlit. Only the head
    // has anything of it.
    if eye_layers.iter().any(Option::is_some) {
        let lit = b.tint;
        b.tint = [1.; 3];
        b.material = Material::Tiles {
            layers: eye_layers,
            unlit: true,
        };
        head(b, head_frame, jaw, 0.02);
        b.tint = lit;
    }
    b.root = None;
    Some(())
}

/// RenderDragon.rotateCorpse and ModelDragon.render in the builder's material and at its scale:
/// the dragon that was, so many ticks ago, at the heading (degrees) and the height (in blocks
/// of its own size) `offsets` gives, and whose wings are `beat` (radians) into a beat. Gives
/// back the frame the dragon stands in, its head's, and how far its jaw is open.
pub(super) fn model(
    b: &mut Builder<'_>,
    offsets: &dyn Fn(usize) -> (f32, f32),
    beat: f32,
) -> (Mat4, Mat4, f32) {
    use std::f32::consts::PI;
    // RenderDragon.rotateCorpse: it faces where it did seven ticks ago, and tips up or down by
    // how far it has climbed.
    b.rotation = Quat::from_rotation_y(PI - offsets(7).0.to_radians());
    let climb = (offsets(5).1 - offsets(10).1) * 10_f32.to_radians();
    // ModelDragon.render. The jaw opens and shuts with the wings, and the whole of it bobs.
    let jaw = (beat.sin() + 1.) * 0.2;
    let bob = (beat - 1.).sin() + 1.;
    let bob = (bob * bob + bob * 2.) * 0.05;
    // In model pixels: the tip about its feet and RenderDragon's block backward, then the
    // model's own two blocks up and three forward, and its nod.
    let stand = Mat4::from_translation(Vec3::new(0., 24., 0.))
        * Mat4::from_rotation_x(-climb)
        * Mat4::from_translation(Vec3::new(0., -24., 16.));
    let frame = stand
        * Mat4::from_translation(Vec3::new(0., (bob - 2.) * 16., -48.))
        * Mat4::from_rotation_x((bob * 2.).to_radians());

    let reach = 1.5_f32;
    let middle = offsets(6);
    let turn = wrap(offsets(5).0 - offsets(10).0);
    let ahead = wrap(offsets(5).0 + turn / 2.);
    // The neck: five boxes, each where the last one's turn left off.
    let (mut x, mut y, mut z) = (0., 20., -12.);
    for i in 0..5 {
        let then = offsets(5 - i);
        let wave = (i as f32 * 0.45 + beat).cos() * 0.15;
        let angles = [
            wave + (then.1 - middle.1).to_radians() * reach * 5.,
            wrap(then.0 - middle.0).to_radians() * reach,
            -wrap(then.0 - ahead).to_radians() * reach,
        ];
        boxes(b, frame * joint([x, y, z], angles), &NECK);
        y += angles[0].sin() * 10.;
        z -= angles[1].cos() * angles[0].cos() * 10.;
        x -= angles[1].sin() * angles[0].cos() * 10.;
    }
    let front = offsets(0);
    let head_frame = frame
        * joint(
            [x, y, z],
            [
                0.,
                wrap(front.0 - middle.0).to_radians(),
                -wrap(front.0 - ahead).to_radians(),
            ],
        );
    head(b, head_frame, jaw, 0.);

    // The body rolls into a turn, about a point a block down, with its wings and its legs.
    let body = frame
        * Mat4::from_translation(Vec3::new(0., 16., 0.))
        * Mat4::from_rotation_z((-turn * reach).to_radians())
        * Mat4::from_translation(Vec3::new(0., -16., 0.));
    boxes(b, body * joint([0., 4., 8.], [0.; 3]), &BODY);
    for side in [1., -1.] {
        // The right side is the left's, turned inside out.
        let body = body * Mat4::from_scale(Vec3::new(side, 1., 1.));
        let wing = body
            * joint(
                [-12., 5., 2.],
                [0.125 - beat.cos() * 0.2, 0.25, (beat.sin() + 0.125) * 0.8],
            );
        boxes(b, wing, &[([-56., -4., -4.], [56., 8., 8.], [112, 88])]);
        skin(b, wing, 88);
        let tip = wing * joint([-56., 0., 0.], [0., 0., -((beat + 2.).sin() + 0.5) * 0.75]);
        boxes(b, tip, &[([-56., -2., -2.], [56., 4., 4.], [112, 136])]);
        skin(b, tip, 144);

        let leg = body * joint([-12., 20., 2.], [1.3 + bob * 0.1, 0., 0.]);
        boxes(b, leg, &[([-4., -4., -4.], [8., 24., 8.], [112, 104])]);
        let shin = leg * joint([0., 20., -1.], [-0.5 - bob * 0.1, 0., 0.]);
        boxes(b, shin, &[([-3., -1., -3.], [6., 24., 6.], [226, 138])]);
        let foot = shin * joint([0., 23., 0.], [0.75 + bob * 0.1, 0., 0.]);
        boxes(b, foot, &[([-4., 0., -12.], [8., 4., 16.], [144, 104])]);

        let leg = body * joint([-16., 16., 42.], [1. + bob * 0.1, 0., 0.]);
        boxes(b, leg, &[([-8., -4., -8.], [16., 32., 16.], [0, 0])]);
        let shin = leg * joint([0., 32., -4.], [0.5 + bob * 0.1, 0., 0.]);
        boxes(b, shin, &[([-6., -2., 0.], [12., 32., 12.], [196, 0])]);
        let foot = shin * joint([0., 31., 4.], [0.75 + bob * 0.1, 0., 0.]);
        boxes(b, foot, &[([-9., 0., -20.], [18., 6., 24.], [112, 0])]);
    }

    // The tail: twelve of the neck's boxes, trailing where it has been.
    let (mut x, mut y, mut z) = (0., 10., 60.);
    let mut wave = 0.;
    let middle = offsets(11);
    for i in 0..12 {
        let then = offsets(12 + i);
        wave += (i as f32 * 0.45 + beat).sin() * 0.05;
        let angles = [
            wave + (then.1 - middle.1).to_radians() * reach * 5.,
            (wrap(then.0 - middle.0) * reach + 180.).to_radians(),
            wrap(then.0 - ahead).to_radians() * reach,
        ];
        boxes(b, frame * joint([x, y, z], angles), &NECK);
        y += angles[0].sin() * 10.;
        z -= angles[1].cos() * angles[0].cos() * 10.;
        x -= angles[1].sin() * angles[0].cos() * 10.;
    }
    (stand, head_frame, jaw)
}
