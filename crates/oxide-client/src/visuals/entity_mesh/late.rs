//! The mobs of Beta 1.8 and Release 1.0 that `world_mobs::late` runs, as Release 1.0 draws
//! them: ModelEnderman, ModelSilverfish, ModelSnowMan and ModelVillager, the cave spider's small
//! ModelSpider, and the cow with mushrooms on.

use super::*;
use crate::inventory::ItemStack;

/// The skin of one of these, by its kind and the byte that says which villager it is.
pub(super) fn skin(kind: u8, profession: u8) -> Skin {
    match kind {
        58 => Skin::Enderman,
        59 => Skin::CaveSpider,
        60 => Skin::Silverfish,
        96 => Skin::Mooshroom,
        97 => Skin::SnowGolem,
        // EntityVillager.func_40140_ac.
        _ => match profession {
            0 => Skin::Farmer,
            1 => Skin::Librarian,
            2 => Skin::Priest,
            3 => Skin::Smith,
            4 => Skin::Butcher,
            _ => Skin::Villager,
        },
    }
}

/// Draws one of these in the builder's frame.
pub(super) fn mob(
    b: &mut Builder<'_>,
    entity: &Entity,
    kind: u8,
    swing: [f32; 2],
    now: Instant,
) {
    match kind {
        58 => enderman(b, entity, swing, now),
        59 => {
            // EntityCaveSpider.spiderScaleAmount.
            b.scale *= 0.7;
            spider(b, entity, now);
        }
        60 => silverfish(b, entity, now),
        96 => mooshroom(b, entity, swing),
        97 => snow_golem(b),
        _ => villager(b, swing),
    }
}

/// GLStateManager's calls as Java makes them, in blocks.
fn shift(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}
fn spin(degrees: f32) -> Mat4 {
    Mat4::from_rotation_y(degrees.to_radians())
}
fn size(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_scale(Vec3::new(x, y, z))
}

/// ModelRenderer.postRender: to a part's pivot, in model pixels, and turned as it is.
fn hung(pivot: [f32; 3], [x, y]: [f32; 2]) -> Mat4 {
    Mat4::from_translation(Vec3::from(pivot) / 16.)
        * Mat4::from_quat(Quat::from_euler(glam::EulerRot::ZYX, 0., y, x))
}

/// ModelEnderman: ModelBiped fourteen pixels taller, whose long limbs swing half as far and no
/// further than 0.4. Attacking, its head comes up off the jaw and it trembles; carrying, its
/// arms are held out with the block between them. Its eyes are drawn again, unlit.
fn enderman(b: &mut Builder<'_>, entity: &Entity, swing: [f32; 2], now: Instant) {
    let (carried, attacking) = (entity.byte(16), entity.byte(19) != 0);
    if attacking {
        // RenderEnderman.renderEnderman: off by a gaussian of 0.02 each way, new each frame.
        let since = now.saturating_duration_since(entity.created).as_nanos();
        let mut random = crate::biome::JavaRandom::new(since as i64);
        b.base.x += (random.gaussian() * 0.02) as f32;
        b.base.z += (random.gaussian() * 0.02) as f32;
    }
    let pose = biped_pose(b.angles, entity, swing, false, now, false);
    let limb = |angle: f32| (angle * 0.5).clamp(-0.4, 0.4);
    let [pitch, turn] = pose.head;
    let head = |y: f32, inflation: f32, uv: [u8; 2]| {
        Part::java([0., y, 0.], [-4., -8., -4.], [8.; 3], uv)
            .java_rotate(pitch, turn, 0.)
            .inflate(inflation)
    };
    let top = if attacking { -18. } else { -13. };
    b.add(head(top, 0., [0, 0]));
    b.add(head(-13., -0.5, [0, 16]));
    b.add(Part::java(
        [0., -14., 0.],
        [-4., 0., -2.],
        [8., 12., 4.],
        [32, 16],
    ));
    for side in 0..2 {
        let [x, y, z] = pose.arms[side];
        let (x, z) = if carried > 0 {
            (-0.5, if side == 0 { 0.05 } else { -0.05 })
        } else {
            (limb(x), z)
        };
        let arm = Part::java(
            [pose.arm_pivots[side][0], -12., 0.],
            [-1., -2., -1.],
            [2., 30., 2.],
            [56, 0],
        )
        .java_rotate(x, y, z);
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
    let lit = b.tint;
    b.tint = [1.; 3];
    b.material = Material::Glow(Skin::EndermanEyes);
    b.add(head(top, 0.002, [0, 0]));
    b.tint = lit;
    // RenderEnderman.renderCarrying.
    if carried > 0 {
        let frame = b.java_frame()
            * Mat4::from_scale(Vec3::splat(16.))
            * shift(0., 0.6875, -0.75)
            * Mat4::from_rotation_x(20_f32.to_radians())
            * spin(45.)
            * size(0.5, -0.5, 0.5);
        block(b, carried, entity.byte(17), frame);
    }
}

/// RenderBlocks.renderBlockOnInventory: a block in the middle of `frame`, or a plant's two
/// crossed squares.
fn block(b: &mut Builder<'_>, id: u8, metadata: u8, frame: Mat4) {
    let crossed = matches!(
        id,
        crate::block::DANDELION
            | crate::block::POPPY
            | crate::block::BROWN_MUSHROOM
            | crate::block::RED_MUSHROOM
    );
    if !crossed {
        let stack = ItemStack {
            id: id.into(),
            count: 1,
            damage: metadata.into(),
            enchants: Default::default(),
        };
        if crate::equipment::in_3d(stack) {
            crate::equipment::append(b.mesh, stack, frame, b.tint[0]);
        }
        return;
    }
    // RenderBlocks.renderCrossedSquares, each square seen from both sides.
    let (tile, tint, mode) = crate::mesh::material(id, metadata, &crate::mesh::FACES[0]);
    let reach = 0.45;
    for [from, to] in [
        [[-reach, -reach], [reach, reach]],
        [[reach, reach], [-reach, -reach]],
        [[-reach, reach], [reach, -reach]],
        [[reach, -reach], [-reach, reach]],
    ] {
        let corners = [
            Vec3::new(from[0], 0.5, from[1]),
            Vec3::new(from[0], -0.5, from[1]),
            Vec3::new(to[0], -0.5, to[1]),
            Vec3::new(to[0], 0.5, to[1]),
        ];
        crate::object_mesh::quad(
            b.mesh,
            corners.map(|p| frame.transform_point3(p)),
            [[0., 0.], [0., 1.], [1., 1.], [1., 0.]],
            mode,
            u32::from(tile),
            tint,
            b.tint[0],
        );
    }
}

/// ModelSilverfish: seven lengths of body that wriggle one after another, and three tufts that
/// go with the lengths they stand on.
fn silverfish(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    use std::f32::consts::PI;
    const LENGTHS: [([f32; 3], [u8; 2]); 7] = [
        ([3., 2., 2.], [0, 0]),
        ([4., 3., 2.], [0, 4]),
        ([6., 4., 3.], [0, 9]),
        ([3., 3., 3.], [0, 16]),
        ([2., 2., 3.], [0, 22]),
        ([2., 1., 2.], [11, 0]),
        ([1., 1., 2.], [13, 4]),
    ];
    let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
    let mut z = -3.5;
    let mut placed = [[0.; 3]; 7];
    for (i, ([width, height, depth], uv)) in LENGTHS.into_iter().enumerate() {
        let from_middle = i.abs_diff(2) as f32;
        let phase = age * 0.9 + i as f32 * 0.15 * PI;
        let turn = animation_cos(phase) * PI * 0.05 * (1. + from_middle);
        let x = animation_sin(phase) * PI * 0.2 * from_middle;
        b.add(
            Part::java(
                [x, 24. - height, z],
                [width * -0.5, 0., depth * -0.5],
                [width, height, depth],
                uv,
            )
            .java_rotate(0., turn, 0.),
        );
        placed[i] = [x, turn, z];
        if let Some(([_, _, next], _)) = LENGTHS.get(i + 1) {
            z += (depth + next) * 0.5;
        }
    }
    // The first tuft turns with its length but does not go from side to side.
    for (on, x, top, min, size, uv) in [
        (2, 0., 16., [-5., 0., -1.5], [10., 8., 3.], [20, 0]),
        (4, placed[4][0], 20., [-3., 0., -1.5], [6., 4., 3.], [20, 11]),
        (1, placed[1][0], 19., [-3., 0., -1.5], [6., 5., 2.], [20, 18]),
    ] {
        let [_, turn, z] = placed[on];
        b.add(Part::java([x, top, z], min, size, uv).java_rotate(0., turn, 0.));
    }
}

/// ModelCow with RenderMooshroom.func_40272_a's three red mushrooms: two on its back and one on
/// its head, which goes with the head.
fn mooshroom(b: &mut Builder<'_>, entity: &Entity, swing: [f32; 2]) {
    let skin = b.material;
    quadruped(b, entity, swing, 92, skin, false);
    if entity.dying() && entity.byte(12) != 0 {
        return;
    }
    let model = b.java_frame() * Mat4::from_scale(Vec3::splat(16.));
    let back = model * size(1., -1., 1.) * shift(0.2, 0.4, 0.5) * spin(42.);
    let mushroom = crate::block::RED_MUSHROOM;
    block(b, mushroom, 0, back);
    block(b, mushroom, 0, back * shift(0.1, 0., -0.6) * spin(42.));
    let head = hung([0., 4., -8.], [b.angles.pitch, b.angles.head_turn]);
    let crown = model * head * size(1., -1., 1.) * shift(0., 0.75, -0.2) * spin(12.);
    block(b, mushroom, 0, crown);
}

/// ModelSnowMan, and RenderSnowMan.func_40288_a's pumpkin over its head.
fn snow_golem(b: &mut Builder<'_>) {
    use std::f32::consts::PI;
    let ([pitch, turn], lean) = (
        [b.angles.pitch, b.angles.head_turn],
        b.angles.head_turn * 0.25,
    );
    let (sin, cos) = (animation_sin(lean), animation_cos(lean));
    b.add(
        Part::java([0., 13., 0.], [-5., -10., -5.], [10.; 3], [0, 16])
            .java_rotate(0., lean, 0.)
            .inflate(-0.5),
    );
    b.add(Part::java([0., 24., 0.], [-6., -12., -6.], [12.; 3], [0, 36]).inflate(-0.5));
    b.add(
        Part::java([0., 4., 0.], [-4., -8., -4.], [8.; 3], [0, 0])
            .java_rotate(pitch, turn, 0.)
            .inflate(-0.5),
    );
    for (side, over) in [(1., 0.), (-1., PI)] {
        b.add(
            Part::java(
                [side * cos * 5., 6., -side * sin * 5.],
                [-1., 0., -1.],
                [12., 2., 2.],
                [32, 0],
            )
            .java_rotate(0., over + lean, side)
            .inflate(-0.5),
        );
    }
    let frame = b.java_frame()
        * Mat4::from_scale(Vec3::splat(16.))
        * hung([0., 4., 0.], [pitch, turn])
        * shift(0., -0.34375, 0.)
        * spin(180.)
        * size(0.625, -0.625, 0.625);
    block(b, crate::block::PUMPKIN, 0, frame);
}

/// ModelVillager: a head with its nose, a robe over the body, and arms folded in front.
fn villager(b: &mut Builder<'_>, swing: [f32; 2]) {
    // RenderVillager.func_40292_b.
    b.scale *= 0.9375;
    let (pitch, turn) = (b.angles.pitch, b.angles.head_turn);
    for (min, size, uv) in [
        ([-4., -10., -4.], [8., 10., 8.], [0, 0]),
        ([-1., -3., -6.], [2., 4., 2.], [24, 0]),
    ] {
        b.add(Part::java([0.; 3], min, size, uv).java_rotate(pitch, turn, 0.));
    }
    b.add(Part::java([0.; 3], [-4., 0., -3.], [8., 12., 6.], [16, 20]));
    b.add(Part::java([0.; 3], [-4., 0., -3.], [8., 18., 6.], [0, 38]).inflate(0.5));
    // Half as far as a biped's.
    let leg = |x: f32, angle: f32| {
        Part::java([x, 12., 0.], [-2., 0., -2.], [4., 12., 4.], [0, 22])
            .java_rotate(angle * 0.5, 0., 0.)
    };
    b.add(leg(-2., swing[0]));
    b.add(leg(2., swing[1]).mirror());
    for (min, size, uv) in [
        ([-8., -2., -2.], [4., 8., 4.], [44, 22]),
        ([4., -2., -2.], [4., 8., 4.], [44, 22]),
        ([-4., 2., -2.], [8., 4., 4.], [40, 38]),
    ] {
        b.add(Part::java([0., 3., -1.], min, size, uv).java_rotate(-0.75, 0., 0.));
    }
}
