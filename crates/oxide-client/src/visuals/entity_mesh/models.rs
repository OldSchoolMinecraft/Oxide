//! The mob models (ModelBiped, ModelQuadruped and the rest) posed and built from boxes.

use super::*;

/// ModelBiped's isSneak: how far the torso leans and the arms go back with it, how far the head
/// goes down, and where the legs go under it all.
const CROUCH_LEAN: f32 = 0.5;
const CROUCH_ARMS: f32 = 0.4;
const CROUCH_HEAD: f32 = 1.;
const CROUCH_LEGS: [f32; 2] = [-3., 4.];

/// Keeps the crouch of a player who plays an emote, which has set the torso and the arms to its
/// own angles as if they stood: the torso leans by as much as it did, or comes away from the
/// legs. An arm goes back with it where the emote has it hanging, and not where it is raised to
/// something: the mouth stays where it is. An emote that has the whole body in a pose of its own
/// (lying down) is not crouched in: as far as it has, all of the crouch goes together.
fn keep_crouch(pose: &mut BipedPose, emote: &crate::emote::Pose) {
    use crate::emote::Bone;
    let w = emote.weight;
    let size = |value: Option<[f32; 3]>| Vec3::from(value.unwrap_or_default()).length();
    let (torso, root) = (emote.bone(Bone::Torso), emote.bone(Bone::Root));
    // Turning round where it stands is still standing.
    let toppled = root.rot.map(|[pitch, _, roll]| [pitch, 0., roll]);
    let sunk = root.pos.map(|[_, y, _]| [0., y, 0.]);
    let own = [
        size(torso.rot),
        size(torso.pos) / 8.,
        size(toppled),
        size(sunk) / 6.,
        size(emote.bone(Bone::RightLeg).rot) / 1.6,
        size(emote.bone(Bone::LeftLeg).rot) / 1.6,
    ]
    .into_iter()
    .fold(0., f32::max);
    let kept = 1. - w * ((own - 0.4) / 0.6).clamp(0., 1.);
    // What the emote's weight left of it, and what there is to be.
    let left = |keyed: bool| if keyed { 1. - w } else { 1. };
    pose.body[0] += CROUCH_LEAN * (kept - left(torso.rot.is_some()));
    pose.head_y += CROUCH_HEAD * (kept - 1.);
    for leg in &mut pose.leg_pivots {
        leg[1] += CROUCH_LEGS[0] * (kept - 1.);
        leg[2] += CROUCH_LEGS[1] * (kept - 1.);
    }
    for (i, bone) in [Bone::RightArm, Bone::LeftArm].into_iter().enumerate() {
        let keyed = emote.bone(bone);
        let hanging = keyed.rot.map_or(1., |[pitch, _, roll]| {
            let [fold, ..] = keyed.bend.unwrap_or_default();
            let raised = pitch.abs().max(roll.abs()).max(fold.abs()) / 0.35;
            1. - w * raised.min(1.)
        });
        pose.arms[i][0] += CROUCH_ARMS * (kept * hanging - left(keyed.rot.is_some()));
    }
}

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
        let raised = entity.item_use.raised();
        if raised != 1. {
            pose.arms[0][0] = pose.arms[0][0] * 0.5 - std::f32::consts::PI * 0.1 * raised;
        }
        entity.item_use.aim(pose.head, &mut pose.arms);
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
        pose.arms[0][0] =
            pose.arms[0][0] * 0.5 - std::f32::consts::PI * 0.1 * entity.item_use.raised();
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
        pose.body[0] = CROUCH_LEAN;
        pose.head_y = CROUCH_HEAD;
        for arm in &mut pose.arms {
            arm[0] += CROUCH_ARMS;
        }
        for leg in &mut pose.leg_pivots {
            leg[1] = 12. + CROUCH_LEGS[0];
            leg[2] = CROUCH_LEGS[1];
        }
    }
    entity.item_use.aim(pose.head, &mut pose.arms);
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
        let emote = playing.pose(now);
        if entity.byte(0) & 2 != 0 {
            apply_emote(&mut pose, emote.clone());
            keep_crouch(&mut pose, &emote);
        } else {
            apply_emote(&mut pose, emote);
        }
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
        Part::java(pose.body_pivot(), [-4., 0., -2.], [8., 12., 4.], [16, 16])
            .java_rotate(x, y, z)
            .waist(pose.emote.waist),
    );
    if modern {
        b.add(
            Part::java(pose.body_pivot(), [-4., 0., -2.], [8., 12., 4.], [16, 32])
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

/// ModelQuadruped as a pig (`kind` 90), a sheep (91) or a cow (92), in the builder's material.
/// A sheep's wool is drawn in `wool`; `puffed` swells it as the Aether's sheepuff swells
/// (ModelSheepuff3).
pub(super) fn quadruped(
    b: &mut Builder<'_>,
    entity: &Entity,
    swing: [f32; 2],
    kind: u8,
    wool: Material,
    puffed: bool,
) {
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
    // ModelQuadruped.render of release 1.6.4, for a young pet (`pet`): the head keeps its size,
    // set lower and forward (ModelPig's less low, ModelCow's further forward), over a body and
    // legs half the size.
    let (head_root, body_root) = if entity.byte(12) != 0 {
        let (down, forward) = match kind {
            90 => (4., 4.),
            92 => (8., 6.),
            _ => (8., 4.),
        };
        (
            Some(Mat4::from_translation(Vec3::new(0., -down, forward))),
            Some(Mat4::from_scale(Vec3::splat(0.5))),
        )
    } else {
        (None, None)
    };
    b.root = head_root;
    b.add(Part::java(head_p, head_min, head_size, [0, 0]).java_rotate(
        b.angles.pitch,
        b.angles.head_turn,
        0.,
    ));
    b.root = body_root;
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
        b.root = head_root;
        for x in [-4., 3.] {
            b.add(
                Part::java([0., 3., -7.], [x, -5., -4.], [1., 3., 1.], [22, 0]).java_rotate(
                    b.angles.pitch,
                    b.angles.head_turn,
                    0.,
                ),
            );
        }
        b.root = body_root;
        b.add(
            Part::java([0., 14., 6.], [-2., -3., 0.], [4., 6., 2.], [52, 0])
                .java_rotate(FRAC_PI_2, 0., 0.),
        );
    }
    if kind == 91 && entity.byte(16) & 16 == 0 {
        b.material = wool;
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
        b.root = head_root;
        b.add(
            Part::java([0., 6., -8.], [-3., -4., -4.], [6., 6., 6.], [0, 0])
                .java_rotate(b.angles.pitch, b.angles.head_turn, 0.)
                .inflate(0.6),
        );
        b.root = body_root;
        let (wool_min, swell) = if puffed {
            ([body_min[0], body_min[1] + 2., body_min[2]], 3.75)
        } else {
            (body_min, 1.75)
        };
        b.add(
            Part::java(body_p, wool_min, body_size, body_uv)
                .java_rotate(FRAC_PI_2, 0., 0.)
                .inflate(swell),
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
    b.root = None;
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
    // ModelChicken.render of release 1.6.4, for a young pet (`pet`): the head, bill and chin
    // keep their size, set lower and forward, over a body, legs and wings half the size.
    let young = entity.byte(12) != 0;
    let body_root = young.then(|| Mat4::from_scale(Vec3::splat(0.5)));
    b.root = body_root;
    b.add(
        Part::java([0., 16., 0.], [-3., -4., -3.], [6., 8., 6.], [0, 9]).java_rotate(
            std::f32::consts::FRAC_PI_2,
            0.,
            0.,
        ),
    );
    b.root = young.then(|| Mat4::from_translation(Vec3::new(0., -5., 2.)));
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
    b.root = body_root;
    for (i, x) in [-2., 1.].into_iter().enumerate() {
        b.add(
            Part::java([x, 19., 1.], [-1., 0., -3.], [3., 5., 3.], [26, 0]).java_rotate(
                if i == 0 { swing[0] } else { swing[1] },
                0.,
                0.,
            ),
        );
    }
    // A pet chicken beats its wings while it is patted too (`pet::PATTED_DATA`).
    let flap = if entity.airborne || entity.byte(crate::pet::PATTED_DATA) != 0 {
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
    b.root = None;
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

/// ModelOcelot of release 1.6.4, a pet cat (`pet`): standing, sneaking, sprinting or sitting as
/// setLivingAnimations poses it, a tamed cat four fifths the size (RenderOcelot) and a kitten
/// with ModelOcelot.render's young proportions.
pub(super) fn cat(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let (phase, amount) = entity.limb_pose(now);
    let sitting = entity.byte(16) & 1 != 0;
    let sneaking = entity.byte(0) & 2 != 0;
    let sprinting = entity.byte(0) & 8 != 0;
    if entity.byte(16) & 4 != 0 {
        b.scale *= 0.8;
    }
    // Each part's pivot as [y, z], and the turns about X, as the model has them at rest.
    let (mut body, mut body_turn) = ([12., -10.], FRAC_PI_2);
    let mut head = [15., -9.];
    let (mut tail, mut tail_turn) = ([15., 8.], 0.9);
    let mut tip = [20., 14.];
    let (mut front, mut back) = ([13.8, -5.], [18., 5.]);
    let stride = |offset: f32| animation_cos(phase * 0.6662 + offset) * amount;
    // The tail's second half swings with the stride, least at a run.
    let swing = |reach: f32| 1.7278761 + reach * animation_cos(phase) * amount;
    // The legs: back left, back right, front left, front right.
    let walk = [stride(0.), stride(PI), stride(PI), stride(0.)];
    let (legs, tip_turn) = if sitting {
        body_turn = FRAC_PI_4;
        body = [body[0] - 4., body[1] + 5.];
        head = [head[0] - 3.3, head[1] + 1.];
        tail = [tail[0] + 8., tail[1] - 2.];
        tip = [tip[0] + 2., tip[1] - 0.8];
        tail_turn = 1.7278761;
        front = [15.8, -7.];
        back = [21., 1.];
        ([-FRAC_PI_2, -FRAC_PI_2, -0.15707964, -0.15707964], 2.670354)
    } else if sneaking {
        body[0] += 1.;
        head[0] += 2.;
        tail[0] += 1.;
        tip = [tip[0] - 4., tip[1] + 2.];
        tail_turn = FRAC_PI_2;
        (walk, swing(0.47123894))
    } else if sprinting {
        tip = [tail[0], tip[1] + 2.];
        tail_turn = FRAC_PI_2;
        (
            [stride(0.), stride(0.3), stride(PI + 0.3), stride(PI)],
            swing(0.31415927),
        )
    } else {
        (walk, swing(FRAC_PI_4))
    };
    // Mr Chonks (`pet::Coat::Chonks`) is ModelOcelot grown broad: his body half as wide
    // again, six pixels across and six deep; a thicker tail; and a head a little larger to
    // go with them. His legs are as far out from his sides as a cat's are from its own: a
    // pixel further apart on each side, as his body is a pixel wider there, so that they
    // stand a tenth of a pixel proud of his flanks behind and a fifth before, and his front
    // legs a fifth over his back. Each box keeps its place on the sheet, so any cat's coat
    // fits him.
    let chonk = crate::pet::Coat::from_index(entity.byte(18)) == crate::pet::Coat::Chonks;
    let (head_size, body_size, tail_size, apart) = if chonk {
        ([1.08; 3], [1.5, 1., 1.], [1.3, 1., 1.3], 1.)
    } else {
        ([1.; 3], [1.; 3], [1.; 3], 0.)
    };
    // ModelOcelot.render: a kitten's head is three quarters the size, set lower and forward,
    // and the rest of it half the size.
    let kitten = entity.byte(12) != 0;
    if kitten {
        b.root = Some(
            Mat4::from_translation(Vec3::new(0., -1.5, 3.)) * Mat4::from_scale(Vec3::splat(0.75)),
        );
    }
    // A patted cat holds its head on one side, as a wolf does at the sight of a bone
    // (ModelWolf.setLivingAnimations): into the hand.
    let tilt = entity
        .mob_animation
        .interest_angle(entity.partial_tick(now));
    for (min, size, uv) in [
        ([-2.5, -2., -3.], [5., 4., 5.], [0, 0]),
        ([-1.5, 0., -4.], [3., 2., 2.], [0, 24]),
        ([-2., -3., 0.], [1., 1., 2.], [0, 10]),
        ([1., -3., 0.], [1., 1., 2.], [6, 10]),
    ] {
        b.add(
            Part::java([0., head[0], head[1]], min, size, uv)
                .java_rotate(b.angles.pitch, b.angles.head_turn, tilt)
                .scaled(head_size),
        );
    }
    if kitten {
        b.root = Some(Mat4::from_scale(Vec3::splat(0.5)));
    }
    b.add(
        Part::java(
            [0., body[0], body[1]],
            [-2., 3., -8.],
            [4., 16., 6.],
            [20, 0],
        )
        .java_rotate(body_turn, 0., 0.)
        .scaled(body_size),
    );
    for (pivot, turn, uv) in [(tail, tail_turn, [0, 15]), (tip, tip_turn, [4, 15])] {
        b.add(
            Part::java([0., pivot[0], pivot[1]], [-0.5, 0., 0.], [1., 8., 1.], uv)
                .java_rotate(turn, 0., 0.)
                .scaled(tail_size),
        );
    }
    for (i, turn) in legs.into_iter().enumerate() {
        let side = if i % 2 == 0 { 1. } else { -1. };
        let part = if i < 2 {
            Part::java(
                [side * (1.1 + apart), back[0], back[1]],
                [-1., 0., 1.],
                [2., 6., 2.],
                [8, 13],
            )
        } else {
            Part::java(
                [side * (1.2 + apart), front[0], front[1]],
                [-1., 0., 0.],
                [2., 10., 2.],
                [40, 0],
            )
        };
        b.add(part.java_rotate(turn, 0., 0.));
    }
    b.root = None;
}

/// The Aether mod's animals as pets (`pet`), each in its own textures: the phyg and the flying
/// cow are RenderPhyg's and RenderFlyingCow's pig and cow with wings, drawn mini; the sheepuff
/// is RenderSheepuff's sheep, its wool puffed up while it is in the air; the aerbunny is
/// ModelAerbunny. `None` when a texture has no layer to be drawn from this frame.
pub(super) fn aether(
    b: &mut Builder<'_>,
    entity: &Entity,
    swing: [f32; 2],
    id: u8,
    now: Instant,
) -> Option<()> {
    use crate::pet::{self, Sheet};
    let layer = |sheet| crate::emote::model::layers::layer(&pet::sheet(sheet)).map(Material::Wide);
    match id {
        pet::PHYG | pet::FLYING_COW => {
            let cow = id == pet::FLYING_COW;
            let body = layer(if cow { Sheet::FlyingCow } else { Sheet::Phyg })?;
            let wing = layer(Sheet::Wings)?;
            b.scale *= pet::MINI;
            b.material = body;
            quadruped(b, entity, swing, if cow { 92 } else { 90 }, body, false);
            b.material = wing;
            // A young one's wings are on its body, half the size.
            if entity.byte(12) != 0 {
                b.root = Some(Mat4::from_scale(Vec3::splat(0.5)));
            }
            // EntityPhyg.onUpdate beats its open wings once in ten seconds; a mini one beats
            // them quicker and less far, as something small does.
            let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
            wings(b, (age * 0.35).sin() * 0.6, 1., if cow { 6. } else { 12. });
            b.root = None;
        }
        pet::SHEEPUFF => {
            let wool = layer(Sheet::SheepuffWool)?;
            b.material = layer(Sheet::Sheepuff)?;
            // It puffs up while it is patted as it does in the air.
            let patted = entity.byte(pet::PATTED_DATA) != 0;
            quadruped(b, entity, swing, 91, wool, entity.airborne || patted);
        }
        _ => {
            b.material = layer(Sheet::Aerbunny)?;
            aerbunny(b, entity, now);
        }
    }
    Some(())
}

/// ModelFlyingPig2 and ModelFlyingCow2: two halves to a wing, turning by `angle` about the
/// shoulder at `height`, folded shut at a `fold` of 0 and spread at 1.
fn wings(b: &mut Builder<'_>, angle: f32, fold: f32, height: f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let bend = -fold.acos();
    let (out, down) = (8. * fold, -8. * (1. - fold * fold).sqrt());
    let (sin, cos) = angle.sin_cos();
    for (reach, bend, outer) in [(out, bend, false), (out * 3., -bend, true)] {
        let x = 4. + reach * cos - down * sin;
        let y = reach * sin + down * cos + height;
        for side in [1., -1.] {
            let left = side > 0.;
            // The right wing's outer half is the left's turned about, in a texture of its own.
            let (uv, turn) = match (outer, left) {
                (false, _) => ([0, 0], 0.),
                (true, true) => ([20, 0], 0.),
                (true, false) => ([40, 0], PI),
            };
            let roll = match (outer, left) {
                (_, true) => angle + bend + FRAC_PI_2,
                (false, false) => -(angle + bend - FRAC_PI_2),
                (true, false) => -(angle + bend + FRAC_PI_2),
            };
            b.add(
                Part::java([side * x, y, 0.], [-1., -8., -4.], [2., 16., 8.], uv)
                    .java_rotate(0., turn, roll),
            );
        }
    }
}

/// ModelAerbunny: its fluff swells while it is in the air, as EntityAerbunny's puffiness has
/// it. The model stands three pixels over its feet; a pet's is set down on them.
fn aerbunny(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (phase, amount) = entity.limb_pose(now);
    if entity.byte(12) != 0 {
        b.scale *= 0.6;
    }
    b.root = Some(Mat4::from_translation(Vec3::new(0., -3., 0.)));
    // The head, its ears and its whiskers.
    for (min, size, uv) in [
        ([-2., -1., -4.], [4., 4., 6.], [0, 0]),
        ([-2., -5., -3.], [1., 4., 2.], [14, 0]),
        ([1., -5., -3.], [1., 4., 2.], [14, 0]),
        ([-4., 0., -3.], [2., 3., 2.], [20, 0]),
        ([2., 0., -3.], [2., 3., 2.], [20, 0]),
    ] {
        b.add(Part::java([0., 15., -4.], min, size, uv).java_rotate(
            -b.angles.pitch,
            b.angles.head_turn,
            0.,
        ));
    }
    // The body, the tail and the fluff about them.
    // Patted, it puffs up as it does in the air.
    let patted = entity.byte(crate::pet::PATTED_DATA) != 0;
    let puff = if entity.airborne || patted { 1.5 } else { 1. };
    for (min, size, uv, scale) in [
        ([-3., -4., -3.], [6., 8., 6.], [0, 10], 1.),
        ([-2., 4., -2.], [4., 3., 4.], [0, 24], 1.),
        ([-3.5, -3.5, -3.5], [7., 7., 7.], [29, 0], puff),
    ] {
        b.add(
            Part::java([0., 16., 0.], min, size, uv)
                .java_rotate(FRAC_PI_2, 0., 0.)
                .scaled([scale; 3]),
        );
    }
    let front = animation_cos(phase * 0.6662) * amount;
    let back = animation_cos(phase * 0.6662 + PI) * 1.2 * amount;
    for (pivot, min, size, uv, turn) in [
        (
            [3., 19., -3.],
            [-2., 0., -1.],
            [2., 2., 2.],
            [24, 16],
            front,
        ),
        (
            [-3., 19., -3.],
            [0., 0., -1.],
            [2., 2., 2.],
            [24, 16],
            front,
        ),
        ([3., 19., 4.], [-2., 0., -4.], [2., 2., 4.], [16, 24], back),
        ([-3., 19., 4.], [0., 0., -4.], [2., 2., 4.], [16, 24], back),
    ] {
        b.add(Part::java(pivot, min, size, uv).java_rotate(turn, 0., 0.));
    }
    b.root = None;
}

/// Release 1.8.9's ModelRabbit, for a pet (`pet::rabbit`): twelve boxes, each about a point of
/// its own. Its head follows its look, with an ear turned out to either side; its thighs, feet
/// and arms stretch through a jump and fold again, by the sine of how far through it is. A
/// young one keeps its head, set five pixels lower and two back, on a body half the size.
pub(super) fn rabbit(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    let jump =
        animation_sin(entity.mob_animation.hop(entity.partial_tick(now)) * std::f32::consts::PI);
    let (pitch, turn) = (b.angles.pitch, b.angles.head_turn);
    let young = entity.byte(12) != 0;
    let java = java_mirror();
    if young {
        b.root = Some(java * Mat4::from_translation(Vec3::new(0., 5., 2.)) * java);
    }
    // The head, the right ear, the left ear and the nose.
    for (min, size, uv, out) in [
        ([-2.5, -4., -5.], [5., 4., 5.], [32, 0], 0.),
        ([-2.5, -9., -1.], [2., 5., 1.], [52, 0], -0.2617994),
        ([0.5, -9., -1.], [2., 5., 1.], [58, 0], 0.2617994),
        ([-0.5, -2.5, -5.5], [1., 1., 1.], [32, 9], 0.),
    ] {
        b.add(Part::java([0., 16., -1.], min, size, uv).java_rotate(pitch, turn + out, 0.));
    }
    if young {
        b.root = Some(
            java * Mat4::from_scale(Vec3::splat(0.5))
                * Mat4::from_translation(Vec3::new(0., 24., 0.))
                * java,
        );
    }
    let thigh = (jump * 50. - 21.).to_radians();
    let foot = (jump * 50.).to_radians();
    let arm = (jump * -40. - 11.).to_radians();
    // Left then right: the foot, the thigh over it, and the arm.
    for (side, foot_uv, thigh_uv, arm_uv) in [
        (1., [26, 24], [30, 15], [8, 15]),
        (-1., [8, 24], [16, 15], [0, 15]),
    ] {
        b.add(
            Part::java(
                [side * 3., 17.5, 3.7],
                [-1., 5.5, -3.7],
                [2., 1., 7.],
                foot_uv,
            )
            .java_rotate(foot, 0., 0.),
        );
        b.add(
            Part::java(
                [side * 3., 17.5, 3.7],
                [-1., 0., 0.],
                [2., 4., 5.],
                thigh_uv,
            )
            .java_rotate(thigh, 0., 0.),
        );
        b.add(
            Part::java([side * 3., 17., -1.], [-1., 0., -1.], [2., 7., 2.], arm_uv)
                .java_rotate(arm, 0., 0.),
        );
    }
    // The body and the tail, tipped up a little behind.
    b.add(
        Part::java([0., 19., 8.], [-3., -2., -10.], [6., 5., 10.], [0, 0]).java_rotate(
            -0.34906584,
            0.,
            0.,
        ),
    );
    b.add(
        Part::java([0., 20., 7.], [-1.5, -1.5, 0.], [3., 3., 2.], [52, 6])
            .java_rotate(-0.3490659, 0., 0.),
    );
    b.root = None;
}
