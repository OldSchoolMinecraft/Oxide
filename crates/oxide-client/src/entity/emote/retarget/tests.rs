use super::*;

/// Converts the file named by OXIDE_EMOTE_IMPORT and writes the clip to OXIDE_EMOTE_OUT.
#[test]
#[ignore = "a developer tool: converts an animation file named in the environment"]
fn convert_from_environment() {
    let from = std::env::var("OXIDE_EMOTE_IMPORT").expect("OXIDE_EMOTE_IMPORT");
    let to = std::env::var("OXIDE_EMOTE_OUT").expect("OXIDE_EMOTE_OUT");
    let name = std::env::var("OXIDE_EMOTE_NAME").unwrap_or_else(|_| "Imported".into());
    let bytes = std::fs::read(&from).unwrap();
    let mut clip = crate::emote::import("imported", &name, &bytes).unwrap();
    // OXIDE_EMOTE_LOOP is how many ticks at the end are blended back to the start.
    if let Ok(blend) = std::env::var("OXIDE_EMOTE_LOOP") {
        clip.close_loop(
            blend
                .parse()
                .expect("OXIDE_EMOTE_LOOP is a number of ticks"),
        );
    }
    println!(
        "{} ticks, loops: {}, {} tracks, {} keys",
        clip.length,
        clip.looping,
        clip.tracks().len(),
        clip.tracks()
            .iter()
            .map(|track| track.keys().len())
            .sum::<usize>()
    );
    std::fs::write(to, clip.to_json(false)).unwrap();
}

#[test]
fn joints_are_known_by_the_names_rigs_give_them() {
    use Part::*;
    use Side::*;
    for (name, expected) in [
        ("upperarm_l", Some(Role::Arm(Left, Upper))),
        ("lowerarm_r", Some(Role::Arm(Right, Lower))),
        ("hand_l", Some(Role::Arm(Left, End))),
        ("thigh_r", Some(Role::Leg(Right, Upper))),
        ("calf_l", Some(Role::Leg(Left, Lower))),
        ("foot_r", Some(Role::Leg(Right, End))),
        ("mixamorig:LeftArm", Some(Role::Arm(Left, Upper))),
        ("mixamorig:RightForeArm", Some(Role::Arm(Right, Lower))),
        ("mixamorig:LeftUpLeg", Some(Role::Leg(Left, Upper))),
        ("mixamorig:RightLeg", Some(Role::Leg(Right, Lower))),
        ("LeftFoot", Some(Role::Leg(Left, End))),
        ("upper_arm.L", Some(Role::Arm(Left, Upper))),
        ("forearm.R", Some(Role::Arm(Right, Lower))),
        ("shin.L", Some(Role::Leg(Left, Lower))),
        ("Head", Some(Role::Head)),
        ("mixamorig:Head", Some(Role::Head)),
        // 3ds Max's Biped, as it is and as Sketchfab numbers it, and other rigs' marks.
        ("Bip01 R UpperArm", Some(Role::Arm(Right, Upper))),
        ("bip L Forearm_09", Some(Role::Arm(Left, Lower))),
        ("bip R Hand_018", Some(Role::Arm(Right, End))),
        ("bip L Thigh_023", Some(Role::Leg(Left, Upper))),
        ("Bip001 R Calf", Some(Role::Leg(Right, Lower))),
        ("bip L Foot_025", Some(Role::Leg(Left, End))),
        ("bip Head_06", Some(Role::Head)),
        ("DEF-thigh.L", Some(Role::Leg(Left, Upper))),
        ("mixamorig_RightForeArm", Some(Role::Arm(Right, Lower))),
        ("bip R Clavicle_015", None),
        ("bip L Finger0_011", None),
        ("bip R Toe0_00", None),
        ("bip Pelvis_02", None),
        // Helpers and the bones the player has none of.
        ("upperarm_twist_01_l", None),
        ("ik_hand_l", None),
        ("HeadTop_End", None),
        ("clavicle_l", None),
        ("mixamorig:LeftShoulder", None),
        ("index_01_l", None),
        ("spine_03", None),
        ("pelvis", None),
        // An arm with no side is nobody's.
        ("arm", None),
    ] {
        assert_eq!(role(name), expected, "{name}");
    }
}

/// A stick figure at rest in a T: Y up, facing +Z, so its left is +X. Legs are 10 long (5
/// and 5), arms 6 (3 and 3). Returns the joints and each one's place.
pub(crate) fn figure() -> (Vec<Joint>, Vec<Vec3>) {
    let listed: [(&str, Option<usize>, [f32; 3]); 15] = [
        ("mixamorig:Hips", None, [0., 10., 0.]),
        ("mixamorig:Spine", Some(0), [0., 15., 0.]),
        ("mixamorig:Head", Some(1), [0., 17., 0.]),
        ("mixamorig:LeftArm", Some(1), [2., 15., 0.]),
        ("mixamorig:LeftForeArm", Some(3), [5., 15., 0.]),
        ("mixamorig:LeftHand", Some(4), [8., 15., 0.]),
        ("mixamorig:RightArm", Some(1), [-2., 15., 0.]),
        ("mixamorig:RightForeArm", Some(6), [-5., 15., 0.]),
        ("mixamorig:RightHand", Some(7), [-8., 15., 0.]),
        ("mixamorig:LeftUpLeg", Some(0), [1., 10., 0.]),
        ("mixamorig:LeftLeg", Some(9), [1., 5., 0.]),
        ("mixamorig:LeftFoot", Some(10), [1., 0., 0.]),
        ("mixamorig:RightUpLeg", Some(0), [-1., 10., 0.]),
        ("mixamorig:RightLeg", Some(12), [-1., 5., 0.]),
        ("mixamorig:RightFoot", Some(13), [-1., 0., 0.]),
    ];
    (
        listed
            .iter()
            .map(|(name, parent, _)| Joint {
                name: (*name).to_owned(),
                parent: *parent,
            })
            .collect(),
        listed.iter().map(|(_, _, at)| Vec3::from(*at)).collect(),
    )
}

const LEFT_ARM: usize = 3;
const LEFT_ELBOW: usize = 4;
const LEFT_HAND: usize = 5;

fn pose(places: &[Vec3]) -> Vec<Mat4> {
    places
        .iter()
        .map(|at| Mat4::from_translation(*at))
        .collect()
}

/// The figure's motion over these poses, then the clip made of it.
fn clip_of(frames: Vec<Vec<Mat4>>) -> Clip {
    let (joints, rest) = figure();
    let motion = Motion {
        joints,
        rest: pose(&rest),
        frames,
        up: Vec3::Y,
    };
    retarget(&motion, "test", "Test").unwrap()
}

/// Each pose held for five ticks, so that the middle of each stands clear of the smoothing
/// between one pose and the next: pose n is at tick `at(n)`.
fn held(poses: Vec<Vec<Mat4>>) -> Vec<Vec<Mat4>> {
    poses
        .into_iter()
        .flat_map(|pose| std::iter::repeat_n(pose, 5))
        .collect()
}

fn at(pose: usize) -> f32 {
    (pose * 5 + 2) as f32
}

fn value(clip: &Clip, bone: Bone, channel: Channel, tick: f32) -> [f32; 3] {
    clip.value_at(Target::Bone(bone), channel, tick)
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
}

#[test]
fn a_t_pose_becomes_the_players_arms_held_out() {
    let (_, rest) = figure();
    // Three moments: the T it rests in, then the left arm hanging straight down, then that
    // arm with its elbow folded a quarter turn so the hand points forward.
    let mut down = rest.clone();
    down[LEFT_ELBOW] = rest[LEFT_ARM] + Vec3::new(0., -3., 0.);
    down[LEFT_HAND] = rest[LEFT_ARM] + Vec3::new(0., -6., 0.);
    let mut folded = down.clone();
    folded[LEFT_HAND] = down[LEFT_ELBOW] + Vec3::new(0., 0., 3.);
    // The upper arm turned from pointing along +X to pointing down: a quarter about Z.
    let turned = Mat4::from_rotation_z(-std::f32::consts::FRAC_PI_2);
    let hanging = |places: &[Vec3]| {
        let mut frame = pose(places);
        frame[LEFT_ARM] = Mat4::from_translation(places[LEFT_ARM]) * turned;
        frame
    };
    let clip = clip_of(held(vec![pose(&rest), hanging(&down), hanging(&folded)]));
    assert_eq!(clip.length, 14.);
    assert!(!clip.head_follows_look);
    // The player's arms hang at rest; held out sideways they are rolled a quarter turn,
    // each away from the body (the left arm is the model's +X).
    assert!(near(
        value(&clip, Bone::LeftArm, Channel::Rot, at(0)),
        [0., 0., -90.]
    ));
    assert!(near(
        value(&clip, Bone::RightArm, Channel::Rot, at(0)),
        [0., 0., 90.]
    ));
    // Hanging down is the player's own rest: no turn at all, and no bend.
    assert!(near(
        value(&clip, Bone::LeftArm, Channel::Rot, at(1)),
        [0.; 3]
    ));
    assert!(value(&clip, Bone::LeftArm, Channel::Bend, at(1))[0].abs() < 0.05);
    // The folded elbow is the natural bend, a quarter turn, with its hinge unturned.
    let bend = value(&clip, Bone::LeftArm, Channel::Bend, at(2));
    assert!(
        (bend[0] - 90.).abs() < 0.05 && bend[1].abs() < 0.05,
        "{bend:?}"
    );
    // Nothing else moved: the legs and the body have no tracks.
    for bone in [Bone::LeftLeg, Bone::RightLeg, Bone::Root, Bone::Torso] {
        for channel in [Channel::Rot, Channel::Bend, Channel::Pos] {
            assert!(
                clip.track(Target::Bone(bone), channel).is_none(),
                "{bone:?}"
            );
        }
    }
}

#[test]
fn the_body_travels_turns_and_bows_with_the_source() {
    let (_, rest) = figure();
    // The whole figure sunk two and a half units (a quarter of its legs: three of the
    // player's twelve pixels) and turned a quarter to its left.
    let turn = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let moved: Vec<Mat4> = rest
        .iter()
        .map(|at| {
            let about_hips = turn.transform_vector3(*at - rest[0]);
            Mat4::from_translation(rest[0] + about_hips - Vec3::Y * 2.5) * turn
        })
        .collect();
    // The chest and all above it bowed a quarter turn forward (about the figure's own X at
    // the hips, toward +Z), the hips and legs staying.
    let bow = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let bowed: Vec<Mat4> = rest
        .iter()
        .enumerate()
        .map(|(joint, at)| {
            if (1..9).contains(&joint) {
                Mat4::from_translation(rest[0] + bow.transform_vector3(*at - rest[0])) * bow
            } else {
                Mat4::from_translation(*at)
            }
        })
        .collect();
    let clip = clip_of(held(vec![pose(&rest), moved, bowed]));
    // Height is from the rest pose, in the player's pixels, with down positive.
    assert!(near(
        value(&clip, Bone::Root, Channel::Pos, at(1)),
        [0., 3., 0.]
    ));
    assert!(near(value(&clip, Bone::Root, Channel::Pos, at(0)), [0.; 3]));
    // A turn to the figure's left is a yaw of the whole body, and nothing else.
    let rot = value(&clip, Bone::Root, Channel::Rot, at(1));
    assert!(rot[0].abs() < 0.05 && rot[2].abs() < 0.05 && (rot[1].abs() - 90.).abs() < 0.05);
    assert!(value(&clip, Bone::Torso, Channel::Bend, at(1))[0].abs() < 0.05);
    // The arms rode the turn: against the chest they are still held out.
    assert!(near(
        value(&clip, Bone::LeftArm, Channel::Rot, at(1)),
        [0., 0., -90.]
    ));
    // A bow is the torso's bend, forward, with the hips still.
    let bend = value(&clip, Bone::Torso, Channel::Bend, at(2));
    assert!(
        (bend[0] - 90.).abs() < 0.05 && bend[1].abs() < 0.05,
        "{bend:?}"
    );
    assert!(near(value(&clip, Bone::Root, Channel::Rot, at(2)), [0.; 3]));
    assert!(near(value(&clip, Bone::Head, Channel::Rot, at(2)), [0.; 3]));
}

#[test]
fn a_motion_that_ends_as_it_began_loops() {
    let (_, rest) = figure();
    let mut lifted = rest.clone();
    lifted[LEFT_ELBOW] = rest[LEFT_ARM] + Vec3::new(0., 3., 0.);
    lifted[LEFT_HAND] = rest[LEFT_ARM] + Vec3::new(0., 6., 0.);
    let up = |places: &[Vec3]| {
        let mut frame = pose(places);
        frame[LEFT_ARM] = Mat4::from_translation(places[LEFT_ARM])
            * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
        frame
    };
    assert!(clip_of(vec![pose(&rest), up(&lifted), pose(&rest)]).looping);
    assert!(!clip_of(vec![pose(&rest), pose(&rest), up(&lifted)]).looping);
    // A held pose needs only its two ends: the keys between them are dropped.
    let held = clip_of(vec![up(&lifted); 40]);
    let track = held
        .track(Target::Bone(Bone::LeftArm), Channel::Rot)
        .unwrap();
    assert_eq!(track.keys().len(), 2);
}

#[test]
fn skeletons_the_player_cannot_follow_are_refused() {
    let (mut joints, rest) = figure();
    joints[LEFT_ELBOW].name = "mixamorig:Whatever".into();
    let motion = Motion {
        joints,
        rest: pose(&rest),
        frames: vec![pose(&rest); 2],
        up: Vec3::Y,
    };
    let error = format!("{:#}", retarget(&motion, "x", "X").unwrap_err());
    assert!(error.contains("no left arm lower bone"), "{error}");
    let (joints, rest) = figure();
    let still = Motion {
        joints,
        rest: pose(&rest),
        frames: vec![pose(&rest)],
        up: Vec3::Y,
    };
    assert!(retarget(&still, "x", "X").is_err());
}

#[test]
fn a_fold_keeps_its_direction_through_straight() {
    // A knee folding back 30 degrees, straightening, and folding on the other way: measured
    // as a fold that is never negative, its hinge half a turn round on the far side, with
    // the hinge swinging about where the limb is nearly straight.
    let mut folds: Vec<[f32; 3]> = [30., 20., 10., 1., 0.5, 1., 10., 20., 30.]
        .into_iter()
        .zip([4., 5., 3., 80., -120., 170., 184., 186., 185.])
        .map(|(angle, hinge)| [angle, hinge, 0.])
        .collect();
    steady_folds(&mut folds);
    // The hinge stays near where it was all the way through, drifting least where the fold
    // is deep enough to show.
    for fold in &folds {
        assert!((fold[1] - 4.5).abs() < 10., "{folds:?}");
    }
    // The far side is the same fold with its sign changed.
    assert!(folds[..3].iter().all(|fold| fold[0] > 0.));
    assert!(folds[6..].iter().all(|fold| fold[0] < 0.));
    assert_eq!(folds[8][0], -30.);
    // A limb that starts straight takes the direction of its first real fold.
    let mut late: Vec<[f32; 3]> = vec![[0.5, -170., 0.], [1., 95., 0.], [25., 40., 0.]];
    steady_folds(&mut late);
    assert!(
        late.iter().all(|fold| (fold[1] - 40.).abs() < 1.),
        "{late:?}"
    );
}

#[test]
fn smoothing_takes_out_a_shake_and_keeps_the_ends() {
    let mut values: Vec<[f32; 3]> = [0., 10., 0., 10., 0.].map(|v| [v, 0., 5.]).into();
    smooth(&mut values);
    let first: Vec<f32> = values.iter().map(|value| value[0]).collect();
    assert_eq!(first, [0., 5., 5., 5., 0.]);
    assert!(values.iter().all(|value| value[2] == 5.));
    // A steady climb is left as it is.
    let mut climb: Vec<[f32; 3]> = (0..6).map(|i| [i as f32 * 2., 0., 0.]).collect();
    let before = climb.clone();
    smooth(&mut climb);
    assert_eq!(climb, before);
}

/// Blockbench's bending player at rest, as it exports it: 6.25 units to the pixel, facing
/// -Z with its left at -X, every part loose but for the halves under their own.
fn player() -> (Vec<Joint>, Vec<Vec3>) {
    let listed: [(&str, Option<usize>, [f32; 3]); 12] = [
        ("torso", None, [0., 150., 0.]),
        ("torso_bend", Some(0), [0., 112.5, 0.]),
        ("head", None, [0., 150., 0.]),
        ("right_arm", None, [31.25, 137.5, 0.]),
        ("right_arm_bend", Some(3), [31.25, 112.5, 0.]),
        ("right_item", Some(4), [37.5, 75., -12.5]),
        ("left_arm", None, [-31.25, 137.5, 0.]),
        ("left_arm_bend", Some(6), [-31.25, 112.5, 0.]),
        ("right_leg", None, [12.5, 75., 0.]),
        ("right_leg_bend", Some(8), [12.5, 37.5, 0.]),
        ("left_leg", None, [-12.5, 75., 0.]),
        ("left_leg_bend", Some(10), [-12.5, 37.5, 0.]),
    ];
    (
        listed
            .iter()
            .map(|(name, parent, _)| Joint {
                name: (*name).to_owned(),
                parent: *parent,
            })
            .collect(),
        listed.iter().map(|(_, _, at)| Vec3::from(*at)).collect(),
    )
}

#[test]
fn the_players_own_skeleton_is_read_bone_for_bone() {
    let (joints, rest) = player();
    // Each joint's own turn and offset, in the file's world, carried down to its children.
    let posed = |moves: &[(&str, Quat, Vec3)]| -> Vec<Mat4> {
        let mut frame: Vec<Mat4> = Vec::new();
        for (index, joint) in joints.iter().enumerate() {
            let (parent, from) = joint
                .parent
                .map_or((Mat4::IDENTITY, Vec3::ZERO), |p| (frame[p], rest[p]));
            let (turn, offset) = moves
                .iter()
                .find(|(name, _, _)| *name == joint.name)
                .map_or((Quat::IDENTITY, Vec3::ZERO), |(_, turn, offset)| {
                    (*turn, *offset)
                });
            frame.push(parent * Mat4::from_rotation_translation(turn, rest[index] - from + offset));
        }
        frame
    };
    // About +X here a part turns the other way from the model's, whose X and Y are reversed.
    let pitch = |degrees: f32| Quat::from_rotation_x(-degrees.to_radians());
    let still = posed(&[]);
    let raised = posed(&[
        ("right_arm", pitch(-90.), Vec3::Y * 6.25),
        ("right_arm_bend", pitch(-30.), Vec3::ZERO),
        ("right_leg_bend", pitch(25.), Vec3::ZERO),
        ("torso_bend", pitch(20.), Vec3::ZERO),
        (
            "left_arm_bend",
            Quat::from_rotation_z(40_f32.to_radians()),
            Vec3::ZERO,
        ),
    ]);
    let motion = Motion {
        joints: player().0,
        rest: pose(&rest),
        frames: vec![still.clone(), raised.clone(), raised],
        up: Vec3::Y,
    };
    let clip = retarget(&motion, "test", "Test").unwrap();
    // The arm is lifted forward and a pixel up, and its elbow, the knee and the waist fold
    // the natural way; there is no smoothing between one tick and the next.
    let at = |bone, channel| value(&clip, bone, channel, 1.);
    assert!(near(at(Bone::RightArm, Channel::Rot), [-90., 0., 0.]));
    assert!(near(at(Bone::RightArm, Channel::Pos), [0., -1., 0.]));
    assert!(near(at(Bone::RightArm, Channel::Bend), [30., 0., 0.]));
    assert!(near(at(Bone::RightLeg, Channel::Bend), [25., 0., 0.]));
    assert!(near(at(Bone::Torso, Channel::Bend), [20., 0., 0.]));
    // An elbow folded to the side is the same fold with its hinge turned a quarter.
    let [angle, hinge, twist] = at(Bone::LeftArm, Channel::Bend);
    assert!((angle.abs() - 40.).abs() < 0.05 && (hinge.abs() - 90.).abs() < 0.05);
    assert!(twist.abs() < 0.05);
    assert_eq!(value(&clip, Bone::RightArm, Channel::Rot, 0.), [0.; 3]);
    assert_eq!(clip.tracks().len(), 6);
    // Its arms and head stand apart from the torso.
    assert!(!clip.waist_carries);

    // Without the halves it is no such skeleton, and the missing bone is named.
    let (mut joints, _) = player();
    joints[4].name = "whatever".into();
    let motion = Motion { joints, ..motion };
    let error = format!("{:#}", retarget(&motion, "x", "X").unwrap_err());
    assert!(error.contains("no right arm lower bone"), "{error}");
}
