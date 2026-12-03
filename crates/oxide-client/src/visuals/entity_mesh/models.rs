//! The mob models (ModelBiped, ModelQuadruped and the rest) posed and built from boxes.

use super::*;

pub(super) fn biped_pose(
    angles: ModelAngles,
    entity: &Entity,
    gait: [f32; 2],
    zombie: bool,
    now: Instant,
    classic: bool,
) -> BipedPose {
    let progress = entity.attack_progress(now);
    if classic && !zombie && entity.riding.is_none() && entity.byte(0) & 2 == 0 {
        let (phase, amount) = entity.limb_pose(now);
        let mut pose = classic_pose(angles, phase, amount, progress);
        classic_idle(
            &mut pose,
            amount,
            now.saturating_duration_since(entity.created).as_secs_f32() * 20.,
        );
        return with_emote(pose, entity, now);
    }
    let twist = animation_sin(progress.sqrt() * std::f32::consts::PI * 2.) * 0.2;
    let mut pose = BipedPose {
        body: [0., twist, 0.],
        arms: [
            [
                gait[1] / 1.4,
                twist * 3.,
                animation_sin(progress * std::f32::consts::PI) * -0.4,
            ],
            [gait[0] / 1.4 + twist, twist, 0.],
        ],
        arm_pivots: [
            [-animation_cos(twist) * 5., 2., animation_sin(twist) * 5.],
            [animation_cos(twist) * 5., 2., -animation_sin(twist) * 5.],
        ],
        legs: [[gait[0], 0., 0.], [gait[1], 0., 0.]],
        leg_pivots: [[-2., 12., 0.], [2., 12., 0.]],
        head_y: 0.,
        head: [angles.pitch, angles.head_turn],
        body_y: 0.,
        emote: EmotePose::default(),
    };
    if entity.riding.is_some() {
        for arm in &mut pose.arms {
            arm[0] -= std::f32::consts::PI * 0.2;
        }
        pose.legs = [
            [-std::f32::consts::PI * 0.4, std::f32::consts::PI * 0.1, 0.],
            [-std::f32::consts::PI * 0.4, -std::f32::consts::PI * 0.1, 0.],
        ];
    }
    if matches!(entity.kind, Kind::Player(_)) && entity.equipment[0].is_some() {
        pose.arms[0][0] = pose.arms[0][0] * 0.5 - std::f32::consts::PI * 0.1;
    }
    let mut ease = 1. - progress;
    ease *= ease;
    ease *= ease;
    let attack = animation_sin((1. - ease) * std::f32::consts::PI);
    let head = animation_sin(progress * std::f32::consts::PI) * -(angles.pitch - 0.7) * 0.75;
    // The original subtracts the eased term in double precision.
    pose.arms[0][0] =
        (f64::from(pose.arms[0][0]) - (f64::from(attack) * 1.2 + f64::from(head))) as f32;
    if zombie {
        // ModelZombie.setRotationAngles: the arms are turned 0.1 inward.
        pose.arms = [-0.1, 0.1].map(|yaw| [-std::f32::consts::FRAC_PI_2, yaw, 0.]);
    }
    if entity.byte(0) & 2 != 0 {
        pose.body[0] = 0.5;
        pose.head_y = 1.;
        for arm in &mut pose.arms {
            arm[0] += 0.4;
        }
        for leg in &mut pose.leg_pivots {
            leg[1] = 9.;
            leg[2] = 4.;
        }
    }
    let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
    for (i, side) in [1., -1.].into_iter().enumerate() {
        pose.arms[i][0] += animation_sin(age * 0.067) * 0.05 * side;
        pose.arms[i][2] += (animation_cos(age * 0.09) * 0.05 + 0.05) * side;
    }
    if classic {
        classic_idle(&mut pose, entity.limb_pose(now).1, age);
    }
    with_emote(pose, entity, now)
}

/// The pose with the entity's emote, if it plays one, blended over it.
fn with_emote(mut pose: BipedPose, entity: &Entity, now: Instant) -> BipedPose {
    if let Some(playing) = &entity.emote {
        apply_emote(&mut pose, playing.pose(now));
    }
    pose
}

// ModelBiped.applyClassicAnimation: the profile-gated loose-arm walk, head sway and body bounce.
pub(super) fn classic_pose(
    angles: ModelAngles,
    phase: f32,
    amount: f32,
    progress: f32,
) -> BipedPose {
    let q = phase / 3. * 2.;
    let head = [
        angles.pitch + (f64::from(q) * 0.1).sin() as f32 * 0.8 / 1.5 * amount,
        angles.head_turn + (f64::from(q) * 0.23).sin() as f32 * amount,
    ];
    let bounce = -((f64::from(q * 0.6662).sin() as f32) * 3. * amount).abs();
    let twist = animation_sin(progress.sqrt() * std::f32::consts::PI * 2.) * 0.2;
    let mut pose = BipedPose {
        body: [0., twist, 0.],
        body_y: bounce,
        head_y: 0.5 + bounce,
        head,
        arms: [
            [
                animation_cos(q * 0.6662 + std::f32::consts::PI) * 2. * amount,
                twist * 3.,
                ((f64::from(q) * 0.2312).sin() as f32 + 1.) * amount,
            ],
            [
                animation_cos(q * 0.6662) * 2. * amount + twist,
                twist,
                ((f64::from(q) * 0.2812).sin() as f32 - 1.) * amount,
            ],
        ],
        arm_pivots: [
            [-animation_cos(twist) * 5., 2. + bounce, 0.],
            [animation_cos(twist) * 5., 2. + bounce, 0.],
        ],
        legs: [
            [animation_sin(q * 0.6662) * 1.4 * amount, 0., 0.],
            [
                animation_sin(q * 0.6662 + std::f32::consts::PI) * 1.4 * amount,
                0.,
                0.,
            ],
        ],
        leg_pivots: [[-2., 12. + bounce, 0.], [2., 12. + bounce, 0.]],
        emote: EmotePose::default(),
    };
    let mut ease = 1. - progress;
    ease *= ease;
    ease *= ease;
    pose.arms[0][0] -= animation_sin((1. - ease) * std::f32::consts::PI) * 1.2
        + animation_sin(progress * std::f32::consts::PI) * -(head[0] - 0.7) * 0.75;
    pose
}

pub(super) fn classic_idle(pose: &mut BipedPose, amount: f32, age: f32) {
    // ModelBiped.applyCapeBounce: idle arm motion is added only below the walking threshold.
    if (amount * 10. + 0.5).floor() <= 1. {
        for (i, side) in [1., -1.].into_iter().enumerate() {
            pose.arms[i][0] += animation_sin(age * 0.067) * 0.05 * 1.25 * side;
            pose.arms[i][2] += (animation_cos(age * 0.09) * 0.05 + 0.05) * 1.25 * side;
        }
    }
}

pub(super) fn biped(
    b: &mut Builder<'_>,
    entity: &Entity,
    swing: [f32; 2],
    zombie: bool,
    thin: bool,
    now: Instant,
) {
    if matches!(entity.kind, Kind::Player(_)) {
        b.scale *= 0.9375;
    }
    let modern = matches!(b.material, Material::Player { modern: true, .. });
    let slim = matches!(b.material, Material::Player { slim: true, .. });
    use crate::emote::{Bone, Target};
    let pose = biped_pose(b.angles, entity, swing, zombie, now, b.classic);
    b.rig(&pose);
    let start = b.mesh.vertices.len();
    b.add(pose.head(Part::java(
        pose.head_pivot(),
        [-4., -8., -4.],
        [8.; 3],
        [0, 0],
    )));
    b.add(
        pose.head(Part::java(
            pose.head_pivot(),
            [-4., -8., -4.],
            [8.; 3],
            [32, 0],
        ))
        .inflate(0.5),
    );
    b.pick(Target::Bone(Bone::Head), start);
    let start = b.mesh.vertices.len();
    let [x, y, z] = pose.body;
    b.add(
        Part::java(
            [0., pose.body_y, 0.],
            [-4., 0., -2.],
            [8., 12., 4.],
            [16, 16],
        )
        .java_rotate(x, y, z)
        .waist(pose.emote.waist),
    );
    if modern {
        b.add(
            Part::java(
                [0., pose.body_y, 0.],
                [-4., 0., -2.],
                [8., 12., 4.],
                [16, 32],
            )
            .java_rotate(x, y, z)
            .waist(pose.emote.waist)
            .inflate(0.25),
        );
    }
    b.pick(Target::Bone(Bone::Torso), start);
    for i in 0..2 {
        let start = b.mesh.vertices.len();
        let width = if thin {
            2.
        } else if slim {
            3.
        } else {
            4.
        };
        let depth = if thin { 2. } else { 4. };
        let [x, y, z] = pose.arms[i];
        let mut part = Part::java(
            pose.arm_pivots[i],
            [
                if thin {
                    -1.
                } else if i == 0 {
                    if slim { -2. } else { -3. }
                } else {
                    -1.
                },
                -2.,
                if thin { -1. } else { -2. },
            ],
            [width, 12., depth],
            if modern && i == 1 { [32, 48] } else { [40, 16] },
        )
        .java_rotate(x, y, z)
        .bend(pose.emote.arm_bends[i], -1.)
        .scaled(pose.emote.arm_scales[i])
        .upper();
        if i == 1 && !modern {
            part = part.mirror();
        }
        if modern {
            let mut overlay = part.clone();
            overlay.uv = if i == 0 { [40, 32] } else { [48, 48] };
            b.add(overlay.inflate(0.25));
        }
        b.add(part);
        b.pick(Target::Bone([Bone::RightArm, Bone::LeftArm][i]), start);
        let start = b.mesh.vertices.len();
        let width = if thin { 2. } else { 4. };
        let [x, y, z] = pose.legs[i];
        let mut part = Part::java(
            pose.leg_pivots[i],
            [-width / 2., 0., -width / 2.],
            [width, 12., width],
            if modern && i == 1 { [16, 48] } else { [0, 16] },
        )
        .java_rotate(x, y, z)
        .bend(pose.emote.leg_bends[i], 1.)
        .scaled(pose.emote.leg_scales[i]);
        if i == 1 && !modern {
            part = part.mirror();
        }
        if modern {
            let mut overlay = part.clone();
            overlay.uv = if i == 0 { [0, 32] } else { [0, 48] };
            b.add(overlay.inflate(0.25));
        }
        b.add(part);
        b.pick(Target::Bone([Bone::RightLeg, Bone::LeftLeg][i]), start);
    }
    // What the emote brings with it rides on the pose just drawn.
    super::props::models(b, &pose, slim);
}

pub(super) fn quadruped(b: &mut Builder<'_>, entity: &Entity, swing: [f32; 2], kind: u8) {
    use std::f32::consts::FRAC_PI_2;
    let leg = if kind == 90 { 6. } else { 12. };
    let (head_p, head_min, head_size, body_p, body_min, body_size, body_uv) = match kind {
        92 => (
            [0., 4., -8.],
            [-4., -4., -6.],
            [8., 8., 6.],
            [0., 5., 2.],
            [-6., -10., -7.],
            [12., 18., 10.],
            [18, 4],
        ),
        91 => (
            [0., 6., -8.],
            [-3., -4., -6.],
            [6., 6., 8.],
            [0., 5., 2.],
            [-4., -10., -7.],
            [8., 16., 6.],
            [28, 8],
        ),
        _ => (
            [0., 18. - leg, -6.],
            [-4., -4., -8.],
            [8., 8., 8.],
            [0., 17. - leg, 2.],
            [-5., -10., -7.],
            [10., 16., 8.],
            [28, 8],
        ),
    };
    b.add(Part::java(head_p, head_min, head_size, [0, 0]).java_rotate(
        b.angles.pitch,
        b.angles.head_turn,
        0.,
    ));
    b.add(Part::java(body_p, body_min, body_size, body_uv).java_rotate(FRAC_PI_2, 0., 0.));
    let x = if kind == 92 { 4. } else { 3. };
    let front = if kind == 92 { -6. } else { -5. };
    for (i, (x, z)) in [(-x, 7.), (x, 7.), (-x, front), (x, front)]
        .into_iter()
        .enumerate()
    {
        b.add(
            Part::java([x, 24. - leg, z], [-2., 0., -2.], [4., leg, 4.], [0, 16]).java_rotate(
                if i == 0 || i == 3 { swing[0] } else { swing[1] },
                0.,
                0.,
            ),
        );
    }
    if kind == 92 {
        for x in [-4., 3.] {
            b.add(
                Part::java([0., 3., -7.], [x, -5., -4.], [1., 3., 1.], [22, 0]).java_rotate(
                    b.angles.pitch,
                    b.angles.head_turn,
                    0.,
                ),
            );
        }
        b.add(
            Part::java([0., 14., 6.], [-2., -3., 0.], [4., 6., 2.], [52, 0])
                .java_rotate(FRAC_PI_2, 0., 0.),
        );
    }
    if kind == 91 && entity.byte(16) & 16 == 0 {
        b.material = Material::Skin(Skin::SheepFur);
        let colors = [
            [1., 1., 1.],
            [0.95, 0.7, 0.2],
            [0.9, 0.5, 0.85],
            [0.6, 0.7, 0.95],
            [0.9, 0.9, 0.2],
            [0.5, 0.8, 0.1],
            [0.95, 0.7, 0.8],
            [0.3, 0.3, 0.3],
            [0.6, 0.6, 0.6],
            [0.3, 0.6, 0.7],
            [0.7, 0.4, 0.9],
            [0.2, 0.4, 0.8],
            [0.5, 0.4, 0.3],
            [0.4, 0.5, 0.2],
            [0.8, 0.3, 0.3],
            [0.1, 0.1, 0.1],
        ];
        let color = colors[usize::from(entity.byte(16) & 15)];
        b.tint = std::array::from_fn(|i| b.tint[i] * color[i]);
        b.add(
            Part::java([0., 6., -8.], [-3., -4., -4.], [6., 6., 6.], [0, 0])
                .java_rotate(b.angles.pitch, b.angles.head_turn, 0.)
                .inflate(0.6),
        );
        b.add(
            Part::java(body_p, body_min, body_size, body_uv)
                .java_rotate(FRAC_PI_2, 0., 0.)
                .inflate(1.75),
        );
        for (i, (x, z)) in [(-3., 7.), (3., 7.), (-3., -5.), (3., -5.)]
            .into_iter()
            .enumerate()
        {
            b.add(
                Part::java([x, 12., z], [-2., 0., -2.], [4., 6., 4.], [0, 16])
                    .java_rotate(if i == 0 || i == 3 { swing[0] } else { swing[1] }, 0., 0.)
                    .inflate(0.5),
            );
        }
    }
}

/// ModelCreeper, every box grown by `inflation` (2 for the powered creeper's glow).
pub(super) fn creeper(b: &mut Builder<'_>, swing: [f32; 2], inflation: f32) {
    b.add(
        Part::java([0., 4., 0.], [-4., -8., -4.], [8., 8., 8.], [0, 0])
            .java_rotate(b.angles.pitch, b.angles.head_turn, 0.)
            .inflate(inflation),
    );
    b.add(Part::java([0., 4., 0.], [-4., 0., -2.], [8., 12., 4.], [16, 16]).inflate(inflation));
    for (i, (x, z)) in [(-2., 4.), (2., 4.), (-2., -4.), (2., -4.)]
        .into_iter()
        .enumerate()
    {
        b.add(
            Part::java([x, 16., z], [-2., 0., -2.], [4., 6., 4.], [0, 16])
                .java_rotate(if i == 0 || i == 3 { swing[0] } else { swing[1] }, 0., 0.)
                .inflate(inflation),
        );
    }
}

pub(super) fn chicken(b: &mut Builder<'_>, entity: &Entity, swing: [f32; 2], time: f32) {
    b.add(
        Part::java([0., 16., 0.], [-3., -4., -3.], [6., 8., 6.], [0, 9]).java_rotate(
            std::f32::consts::FRAC_PI_2,
            0.,
            0.,
        ),
    );
    for (min, size, uv) in [
        ([-2., -6., -2.], [4., 6., 3.], [0, 0]),
        ([-2., -4., -4.], [4., 2., 2.], [14, 0]),
        ([-1., -2., -3.], [2., 2., 2.], [14, 4]),
    ] {
        b.add(Part::java([0., 15., -4.], min, size, uv).java_rotate(
            -b.angles.pitch,
            b.angles.head_turn,
            0.,
        ));
    }
    for (i, x) in [-2., 1.].into_iter().enumerate() {
        b.add(
            Part::java([x, 19., 1.], [-1., 0., -3.], [3., 5., 3.], [26, 0]).java_rotate(
                if i == 0 { swing[0] } else { swing[1] },
                0.,
                0.,
            ),
        );
    }
    let flap = if entity.airborne {
        (time * 40.).sin() + 1.
    } else {
        0.
    };
    for side in [-1., 1.] {
        b.add(
            Part::java(
                [side * 4., 13., 0.],
                [if side < 0. { 0. } else { -1. }, 0., -3.],
                [1., 4., 6.],
                [24, 13],
            )
            .java_rotate(0., 0., -side * flap),
        );
    }
}

pub(super) fn spider(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let angles = b.angles;
    let head = || {
        Part::java([0., 15., -3.], [-4., -4., -8.], [8., 8., 8.], [32, 4]).java_rotate(
            angles.pitch,
            angles.head_turn,
            0.,
        )
    };
    b.add(head());
    b.add(Part::java(
        [0., 15., 0.],
        [-3., -3., -3.],
        [6., 6., 6.],
        [0, 0],
    ));
    b.add(Part::java(
        [0., 15., 9.],
        [-5., -4., -6.],
        [10., 8., 12.],
        [0, 12],
    ));
    let (phase, amount) = entity.limb_pose(now);
    for i in 0..4 {
        let offset = [0., PI, FRAC_PI_2, PI * 1.5][i];
        let yaw = -animation_cos(phase * 0.6662 * 2. + offset) * 0.4 * amount;
        let roll = (animation_sin(phase * 0.6662 + offset) * 0.4).abs() * amount;
        let base_y = [FRAC_PI_4, FRAC_PI_4 * 0.5, -FRAC_PI_4 * 0.5, -FRAC_PI_4][i];
        let base_z = -FRAC_PI_4 * if i == 0 || i == 3 { 1. } else { 0.74 };
        for side in [-1., 1.] {
            b.add(
                Part::java(
                    [side * 4., 15., 2. - i as f32],
                    [if side < 0. { -15. } else { -1. }, -1., -1.],
                    [16., 2., 2.],
                    [18, 0],
                )
                .java_rotate(0., -side * (base_y + yaw), -side * (base_z + roll)),
            );
        }
    }
    // RenderSpider.setSpiderEyeBrightness: the eyes show the more the darker it is.
    let lit = b.tint;
    b.tint = [(1. - lit[0]) * 0.5; 3];
    b.material = Material::Glow(Skin::SpiderEyes);
    b.add(head().inflate(0.002));
    b.tint = lit;
}

pub(super) fn wolf(b: &mut Builder<'_>, entity: &Entity, swing: [f32; 2], now: Instant) {
    use std::f32::consts::PI;
    let sitting = entity.byte(16) & 1 != 0;
    // ModelWolf.setLivingAnimations: the head tilts with interest, and in a shake each part
    // sways a little after the one in front, all darker while wet.
    let partial = entity.partial_tick(now);
    let animation = &entity.mob_animation;
    let shake = |offset: f32| animation.shake_angle(partial, offset);
    let head_roll = animation.interest_angle(partial) + shake(0.);
    if let Some(shade) = animation.wolf_shade(partial) {
        b.tint = b.tint.map(|c| c * shade);
    }
    let body = if sitting {
        [0., 18., 0.]
    } else {
        [0., 14., 2.]
    };
    let mane = if sitting {
        [-1., 16., -3.]
    } else {
        [-1., 14., -3.]
    };
    b.add(
        Part::java(body, [-4., -2., -3.], [6., 9., 6.], [18, 14]).java_rotate(
            PI * if sitting { 0.25 } else { 0.5 },
            0.,
            shake(-0.16),
        ),
    );
    b.add(
        Part::java(mane, [-4., -3., -3.], [8., 6., 7.], [21, 0]).java_rotate(
            PI * if sitting { 0.4 } else { 0.5 },
            0.,
            shake(-0.08),
        ),
    );
    for (pivot, min, size, uv) in [
        ([-1., 13.5, -7.], [-3., -3., -2.], [6., 6., 4.], [0, 0]),
        ([-1., 13.5, -7.], [-3., -5., 0.], [2., 2., 1.], [16, 14]),
        ([-1., 13.5, -7.], [1., -5., 0.], [2., 2., 1.], [16, 14]),
        ([-0.5, 13.5, -7.], [-2., 0., -5.], [3., 3., 4.], [0, 10]),
    ] {
        b.add(Part::java(pivot, min, size, uv).java_rotate(
            b.angles.pitch,
            b.angles.head_turn,
            head_roll,
        ));
    }
    for (i, x) in [-2.5, 0.5, -2.5, 0.5].into_iter().enumerate() {
        let (y, z, angle) = if sitting {
            if i < 2 {
                (22., 2., PI * 1.5)
            } else {
                (17., -4., PI * 1.85)
            }
        } else {
            (
                16.,
                if i < 2 { 7. } else { -4. },
                if i == 0 || i == 3 { swing[0] } else { swing[1] },
            )
        };
        b.add(
            Part::java([x, y, z], [-1., 0., -1.], [2., 8., 2.], [0, 18]).java_rotate(angle, 0., 0.),
        );
    }
    // EntityWolf.setTailRotation: an angry wolf's tail sticks straight out behind.
    let tail = if entity.byte(16) & 2 != 0 {
        PI * 0.49
    } else if entity.byte(16) & 4 != 0 {
        (0.55 - (20. - f32::from(entity.byte(18).min(20))) * 0.02) * PI
    } else {
        PI / 5.
    };
    b.add(
        Part::java(
            if sitting {
                [-1., 21., 6.]
            } else {
                [-1., 12., 8.]
            },
            [-1., 0., -1.],
            [2., 8., 2.],
            [9, 18],
        )
        .java_rotate(
            tail,
            if entity.byte(16) & 2 != 0 {
                0.
            } else {
                swing[0]
            },
            shake(-0.2),
        ),
    );
}
