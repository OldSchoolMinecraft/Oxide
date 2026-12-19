use super::*;
use std::f32::consts::TAU;
use web_time::Duration;

const CLIP: &str = r#"{
    "format": 1, "name": "Test", "length": 20, "fade_in": 4, "fade_out": 4,
    "bones": {
        "right_arm": {
            "rot": [{"t": 0, "v": [0, 0, 0]}, {"t": 10, "v": [-90, 0, 40]}, {"t": 20, "v": [0, 0, 0]}],
            "bend": [{"t": 0, "v": 0}, {"t": 10, "v": [60, 90], "ease": "step"}]
        },
        "tail": {"rot": [{"t": 0, "v": [1, 2, 3]}]},
        "head": {"bend": [{"t": 0, "v": 10}], "glow": [{"t": 0, "v": [1, 2, 3]}]}
    }
}"#;

#[test]
fn built_in_emotes_load() {
    let library = Library::built_in();
    assert_eq!(library.clips.len(), BUILT_IN.len());
    for clip in &library.clips {
        assert!(!clip.name.is_empty());
        // A looping clip must come round to the pose it loops back to.
        if clip.looping {
            let (start, end) = (
                clip.sample(clip.loop_start),
                clip.sample(clip.length - 1e-3),
            );
            for (from, to) in start.iter().zip(&end) {
                // An angle may come round a whole turn on, which is the same pose.
                for (a, b, turn) in [(from.rot, to.rot, TAU), (from.pos, to.pos, f32::MAX)] {
                    let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
                    let apart = |a: f32, b: f32| {
                        let apart = (a - b).abs() % turn;
                        apart.min(turn - apart)
                    };
                    assert!(
                        a.iter().zip(b).all(|(a, b)| apart(*a, b) < 0.02),
                        "{} jumps where it loops",
                        clip.id
                    );
                }
            }
        }
    }
    assert_eq!(library.clips[0].id, "wave");
}

#[test]
fn keys_interpolate_and_unknown_names_are_skipped() {
    let clip = Clip::parse("test", CLIP).unwrap();
    // The tail bone, the head's bend and its glow channel belong to no version this one knows.
    assert_eq!(clip.tracks.len(), 2);
    let arm = clip.sample(5.)[Bone::RightArm as usize];
    let rot = arm.rot.unwrap();
    assert!((rot[0] - (-45_f32).to_radians()).abs() < 1e-5);
    assert!((rot[2] - 20_f32.to_radians()).abs() < 1e-5);
    // A step key holds the one before it until its own time.
    assert_eq!(arm.bend, Some([0.; 3]));
    let bend = clip.sample(10.)[Bone::RightArm as usize].bend.unwrap();
    assert!((bend[0] - 60_f32.to_radians()).abs() < 1e-5);
    assert!((bend[1] - 90_f32.to_radians()).abs() < 1e-5);
    assert_eq!(clip.sample(5.)[Bone::LeftArm as usize], BonePose::default());
    // Past its end a one-shot clip holds its last pose.
    assert_eq!(clip.sample(99.), clip.sample(20.));
}

#[test]
fn looping_clip_returns_to_its_loop_start() {
    let text = CLIP.replace(
        "\"length\": 20",
        "\"length\": 20, \"loop\": true, \"loop_start\": 10",
    );
    let clip = Clip::parse("test", &text).unwrap();
    assert_eq!(clip.sample(27.), clip.sample(17.));
    assert_eq!(
        clip.sample(5.),
        Clip::parse("test", CLIP).unwrap().sample(5.)
    );
}

#[test]
fn playing_fades_in_and_out() {
    let clip = Arc::new(Clip::parse("test", CLIP).unwrap());
    let start = Instant::now();
    let at = |ticks: f32| start + Duration::from_secs_f32(ticks / TICKS_PER_SECOND);
    let mut playing = Playing::new(clip, start);
    assert_eq!(playing.pose(at(0.)).weight, 0.);
    assert!((playing.pose(at(2.)).weight - 0.5).abs() < 1e-3);
    assert!((playing.pose(at(10.)).weight - 1.).abs() < 1e-6);
    // A one-shot clip is back at the vanilla pose as it ends.
    assert!(playing.pose(at(19.)).weight < 0.2);
    assert!(!playing.finished(at(19.)));
    assert!(playing.finished(at(20.)));
    // Stopped early, it fades over fade_out and then is done.
    playing.stop(at(10.));
    assert!((playing.pose(at(12.)).weight - 0.5).abs() < 1e-3);
    assert!(!playing.finished(at(13.)));
    assert!(playing.finished(at(14.1)));
}

#[test]
fn a_clip_that_strays_walks_its_player_back() {
    // A dance that carries the player a block to the side and loops there and back.
    let text = r#"{
        "format": 1, "name": "Stray", "length": 40, "loop": true, "fade_in": 0, "fade_out": 4,
        "bones": {"root": {"pos": [
            {"t": 0, "v": [0, 0, 0]}, {"t": 20, "v": [16, 2, 0]}, {"t": 40, "v": [0, 0, 0]}
        ]}}
    }"#;
    let clip = Arc::new(Clip::parse("stray", text).unwrap());
    let start = Instant::now();
    let at = |ticks: f32| start + Duration::from_secs_f32(ticks / TICKS_PER_SECOND);
    let root = |pose: &Pose| pose.bone(Bone::Root).pos.unwrap();
    // Playing, the offset over the ground is the clip's own, and the legs are the clip's.
    let mut playing = Playing::new(clip.clone(), start);
    let pose = playing.pose(at(20.));
    assert_eq!((pose.weight, pose.ground, pose.stride), (1., 1., 0.));
    // Stopped a block away, the pose is let go over fade_out as ever, but the player comes
    // back at a walk: the clip rests where it stopped, and the legs step.
    playing.stop(at(20.));
    let walk = 16. / WALK_PACE;
    let mut ground = 1.;
    let mut stepped = false;
    for tick in 1..walk as usize {
        let now = at(20. + tick as f32);
        let pose = playing.pose(now);
        assert_eq!(root(&pose), [16., 2., 0.], "the clip rests");
        assert!(
            pose.ground < ground && pose.ground > 0.,
            "{tick}: {}",
            pose.ground
        );
        assert!(pose.stride.abs() <= STRIDE_SWING);
        stepped |= pose.stride.abs() > 0.3;
        assert_eq!(pose.weight == 0., tick >= 4, "{tick}");
        assert!(!playing.finished(now), "{tick}");
        ground = pose.ground;
    }
    assert!(stepped);
    assert!(playing.finished(at(20. + walk)));
    let home = playing.pose(at(20. + walk));
    assert!(
        home.ground.abs() < 1e-6 && home.stride.abs() < 1e-3,
        "{} {}",
        home.ground,
        home.stride
    );
    // Stopped near where it began, it fades straight back.
    let mut near = Playing::new(clip, start);
    near.stop(at(42.));
    assert_eq!(near.pose(at(44.)).stride, 0.);
    assert!((near.pose(at(44.)).ground - 0.5).abs() < 1e-3);
    assert!(near.finished(at(46.1)));
    // A one-shot clip that ends away plays to its end at full weight and walks back from it.
    let text = text.replace(r#""loop": true, "#, "").replace(
        r#"{"t": 40, "v": [0, 0, 0]}"#,
        r#"{"t": 40, "v": [0, 0, -12]}"#,
    );
    let playing = Playing::new(Arc::new(Clip::parse("away", &text).unwrap()), start);
    assert_eq!(playing.pose(at(39.)).weight, 1.);
    assert!(!playing.finished(at(40.)));
    let pose = playing.pose(at(44.));
    assert!(pose.weight == 0. && pose.ground > 0.5 && pose.stride != 0.);
    assert!(playing.finished(at(40. + 12. / WALK_PACE)));
}

#[test]
fn bad_clips_are_refused() {
    for (text, reason) in [
        ("{", "not valid JSON"),
        (r#"{"bones": {}}"#, "no format"),
        (
            r#"{"format_version": "1.12.0", "minecraft:geometry": [{"bones": []}]}"#,
            "a model, not an animation",
        ),
        (r#"{"format": 2, "bones": {}}"#, "not supported"),
        (r#"{"format": 1, "bones": {"tail": {}}}"#, "moves no bone"),
        (
            r#"{"format": 1, "bones": {"head": {"rot": [{"t": 3, "v": [0, 0, 0]}, {"t": 1, "v": [0, 0, 0]}]}}}"#,
            "time order",
        ),
        (
            r#"{"format": 1, "bones": {"head": {"rot": [{"t": 0, "v": [0, 0]}]}}}"#,
            "needs 3 numbers",
        ),
        (
            r#"{"format": 1, "loop": true, "loop_start": 9, "length": 5, "bones": {"head": {"rot": [{"t": 0, "v": [0, 0, 0]}]}}}"#,
            "loop_start",
        ),
    ] {
        let error = format!("{:#}", Clip::parse("bad", text).unwrap_err());
        assert!(error.contains(reason), "{error} lacks {reason}");
    }
}

const EMOTECRAFT: &str = r#"{
    "version": 3, "name": "Imported", "author": "someone",
    "emote": {
        "beginTick": 2, "endTick": 20, "stopTick": 26, "degrees": true,
        "moves": [
            {"tick": 0, "rightArm": {"pitch": 0, "x": -5, "y": 2}},
            {"tick": 10, "easing": "EASEINOUTQUAD", "turn": 0,
             "rightArm": {"pitch": -90, "bend": 45, "axis": 90, "y": 1},
             "rightLeg": {"bend": 30, "x": -1.9, "y": 12, "z": 0.1},
             "torso": {"bend": 20},
             "body": {"y": 0.5, "yaw": 10},
             "head": {"pitch": 10},
             "rightItem": {"pitch": 50}},
            {"tick": 20, "rightArm": {"pitch": 0}}
        ]
    }
}"#;

#[test]
fn emotecraft_files_load_as_clips() {
    let clip = Clip::parse("imported", EMOTECRAFT).unwrap();
    assert_eq!(clip.name, "Imported");
    // It plays to stopTick, easing back to the vanilla pose from endTick.
    assert!(!clip.looping);
    assert_eq!((clip.length, clip.fade_in, clip.fade_out), (26., 2., 6.));
    // Its head angles are where the head points, not an addition to the player's look.
    assert!(!clip.head_follows_look);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let degrees = |a: f32| a.to_degrees();
    let at = clip.sample(10.);
    let arm = at[Bone::RightArm as usize];
    assert!(near(degrees(arm.rot.unwrap()[0]), -90.));
    // Positions there are the pivot itself: only the arm's rise of a pixel is an offset.
    assert_eq!(arm.pos, Some([0., -1., 0.]));
    let bend = arm.bend.unwrap();
    assert!(near(degrees(bend[0]), 45.) && near(degrees(bend[1]), 90.));
    // A leg folds the other way round here, and its resting pivot is no offset.
    let leg = at[Bone::RightLeg as usize];
    assert!(near(degrees(leg.bend.unwrap()[0]), -30.));
    assert!(leg.pos.unwrap().iter().all(|v| near(*v, 0.)));
    assert!(near(
        degrees(at[Bone::Torso as usize].bend.unwrap()[0]),
        20.
    ));
    // The whole player's moves are in blocks with Y up; here in pixels with Y down.
    let root = at[Bone::Root as usize];
    assert_eq!(root.pos, Some([0., -8., 0.]));
    assert!(near(degrees(root.rot.unwrap()[1]), -10.));
    // A keyframe's easing shapes the way out of it: linear into tick 10, eased after.
    let pitch = |ticks: f32| degrees(clip.sample(ticks)[Bone::RightArm as usize].rot.unwrap()[0]);
    assert!(near(pitch(5.), -45.));
    assert!(near(pitch(12.), -82.8));
    assert!(near(pitch(15.), -45.));
}

#[test]
fn emotecraft_loops_radians_and_old_versions() {
    let looped = EMOTECRAFT
        .replace("\"stopTick\": 26", "\"isLoop\": true, \"returnTick\": 10")
        .replace("\"degrees\": true", "\"degrees\": false")
        .replace("\"pitch\": -90", "\"pitch\": -1.5707964");
    let clip = Clip::parse("looped", &looped).unwrap();
    assert!(clip.looping);
    // endTick is the last tick played; the tick after it goes back to returnTick.
    assert_eq!((clip.length, clip.loop_start), (21., 10.));
    let pitch = |ticks: f32| clip.sample(ticks)[Bone::RightArm as usize].rot.unwrap()[0];
    assert!((pitch(10.).to_degrees() + 90.).abs() < 1e-3);
    assert!(
        (pitch(20.999) - pitch(10.)).abs() < 1e-2,
        "the loop must close"
    );
    assert!((pitch(31.) - pitch(20.)).abs() < 1e-4);
    // Before version 3 the torso was the whole player.
    let old = EMOTECRAFT
        .replace("\"version\": 3", "\"version\": 1")
        .replace("\"torso\": {\"bend\": 20}", "\"torso\": {\"roll\": 30}")
        .replace("\"body\": {\"y\": 0.5, \"yaw\": 10},", "");
    let clip = Clip::parse("old", &old).unwrap();
    let at = clip.sample(10.);
    assert_eq!(at[Bone::Torso as usize], BonePose::default());
    assert!((at[Bone::Root as usize].rot.unwrap()[2].to_degrees() - 30.).abs() < 1e-3);
    // A file with nothing this client can show is refused, with the reason.
    let error = Clip::parse("empty", r#"{"emote": {"endTick": 5, "moves": []}}"#).unwrap_err();
    assert!(format!("{error:#}").contains("moves no part"));
}

#[test]
fn scale_and_torso_channels_load() {
    let clip = Clip::parse(
        "big",
        r#"{"format": 1, "length": 10, "bones": {
            "head": {"scale": [{"t": 0, "v": 1}, {"t": 10, "v": [2, 3, 4]}]},
            "torso": {"bend": [{"t": 0, "v": [40, 90, 20]}], "scale": [{"t": 0, "v": 2}]},
            "root": {"scale": [{"t": 0, "v": 900}], "bend": [{"t": 0, "v": 5}]}
        }}"#,
    )
    .unwrap();
    let at = clip.sample(5.);
    assert_eq!(at[Bone::Head as usize].scale, Some([1.5, 2., 2.5]));
    let torso = at[Bone::Torso as usize];
    assert_eq!(torso.bend, Some([40_f32, 90., 20.].map(f32::to_radians)));
    // The torso has no scale and the root no bend; a scale is held within reason.
    assert_eq!(torso.scale, None);
    assert_eq!(at[Bone::Root as usize].bend, None);
    assert_eq!(at[Bone::Root as usize].scale, Some([8.; 3]));
}

/// A sword as Blockbench exports it: a blade on a hilt, and a guard on the player's hand.
const SWORD: &str = r#"{
    "format_version": "1.12.0",
    "minecraft:geometry": [{
        "description": {"identifier": "geometry.sword", "texture_width": 16, "texture_height": 16},
        "bones": [
            {"name": "hilt", "pivot": [0, 2, 0],
             "cubes": [{"origin": [-1, 0, -1], "size": [2, 4, 2], "uv": [0, 0]}]},
            {"name": "blade", "parent": "hilt", "pivot": [0, 4, 0],
             "cubes": [{"origin": [-1, 4, 0], "size": [2, 10, 0], "uv": [8, 0]}]},
            {"name": "rightItem", "pivot": [-6, 15, 1],
             "cubes": [{"origin": [-7, 14, 0], "size": [2, 1, 2], "uv": [0, 8]}]}
        ]
    }]
}"#;

fn sword_texture() -> Vec<u8> {
    model::tests::png(16, 16, [120, 130, 140, 255])
}

/// A clip that swings the sword, with the model inside it as a clip sent to a player has it.
fn sword_clip() -> String {
    let texture = Texture::from_png(&sword_texture()).unwrap().base64();
    serde_json::json!({
        "format": 1, "name": "Swing", "length": 20,
        "models": {
            "sword": {
                "geometry": serde_json::from_str::<Value>(SWORD).unwrap(),
                "texture": texture,
                "attach": "right_forearm"
            }
        },
        "bones": {
            "right_arm": {"rot": [{"t": 0, "v": [0, 0, 0]}, {"t": 20, "v": [-90, 0, 0]}]},
            "sword": {
                "pos": [{"t": 0, "v": [-6, 9, 0]}],
                "rot": [{"t": 0, "v": [0, 0, 0]}, {"t": 20, "v": [90, 0, 0]}],
                "scale": [{"t": 0, "v": 0}, {"t": 10, "v": 1}],
                "bend": [{"t": 0, "v": 40}]
            },
            "sword.blade": {"rot": [{"t": 0, "v": [0, 0, 30]}]},
            "sword.rightItem": {"rot": [{"t": 0, "v": [9, 9, 9]}]},
            "sword.pommel": {"rot": [{"t": 0, "v": [9, 9, 9]}]},
            "shield": {"rot": [{"t": 0, "v": [9, 9, 9]}]}
        }
    })
    .to_string()
}

#[test]
fn clips_bring_models_and_key_their_bones() {
    let clip = Clip::parse("swing", &sword_clip()).unwrap();
    let [sword] = &clip.models[..] else {
        panic!("{:?}", clip.models);
    };
    assert_eq!(
        (sword.name.as_str(), sword.socket),
        ("sword", Socket::RightForearm)
    );
    assert_eq!(sword.file, None);
    let blade = sword.model.bone("blade").unwrap();
    // A model turns, moves and scales but does not bend. A bone that is the player's own
    // takes no keys, and bones and models the clip does not have are skipped.
    let targets: Vec<(Target, Channel)> = clip
        .tracks()
        .iter()
        .map(|track| (track.target, track.channel))
        .collect();
    assert_eq!(targets.len(), 5);
    for expected in [
        (Target::Bone(Bone::RightArm), Channel::Rot),
        (Target::Model(0), Channel::Pos),
        (Target::Model(0), Channel::Rot),
        (Target::Model(0), Channel::Scale),
        (Target::ModelBone(0, blade), Channel::Rot),
    ] {
        assert!(targets.contains(&expected), "{expected:?}");
    }
    let [posed] = &clip.sample_models(10.)[..] else {
        panic!("one model");
    };
    assert_eq!(posed.socket, Socket::RightForearm);
    assert!(Arc::ptr_eq(&posed.model, &sword.model));
    assert_eq!(posed.pose.root.pos, Some([-6., 9., 0.]));
    assert_eq!(posed.pose.root.rot, Some([45_f32.to_radians(), 0., 0.]));
    assert_eq!(posed.pose.root.scale, Some([1.; 3]));
    assert_eq!(posed.pose.bones.len(), sword.model.bones.len());
    assert_eq!(
        posed.pose.bones[blade].rot,
        Some([0., 0., 30_f32.to_radians()])
    );
    // A model may shrink away to nothing, where a player's bone keeps a little of itself.
    assert_eq!(clip.sample_models(0.)[0].pose.root.scale, Some([0.; 3]));
    // The player's own bones are sampled as they always were.
    assert_eq!(
        clip.sample(10.)[Bone::RightArm as usize].rot,
        Some([(-45_f32).to_radians(), 0., 0.])
    );
    // The playing clip hands both on.
    let now = Instant::now();
    let pose = Playing::held(Arc::new(clip), 10., now).pose(now);
    assert_eq!(pose.weight, 1.);
    assert_eq!(pose.models.len(), 1);
}

#[test]
fn clip_models_are_checked() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut json: Value = serde_json::from_str(&sword_clip()).unwrap();
        change(&mut json);
        format!("{:#}", Clip::parse("swing", &json.to_string()).unwrap_err())
    };
    assert!(
        with(&|json| json["models"]["sword"]["attach"] = "tail".into())
            .contains("attach is not a part of the player")
    );
    assert!(
        with(&|json| {
            json["models"]["sword"]
                .as_object_mut()
                .unwrap()
                .remove("texture");
        })
        .contains("geometry but no texture")
    );
    assert!(
        with(&|json| {
            let sword = json["models"]["sword"].take();
            json["models"] = serde_json::json!({"head": sword});
        })
        .contains("model name \"head\" is not allowed")
    );
    assert!(
        with(&|json| {
            let sword = json["models"]["sword"].take();
            json["models"] = serde_json::json!({"a.b": sword});
        })
        .contains("is not allowed")
    );
    // A clip from another player cannot name a file on this computer.
    assert!(
        with(&|json| {
            json["models"]["sword"] = serde_json::json!({"file": "sword"});
        })
        .contains("is not bundled with the emote")
    );
    assert!(
        with(&|json| {
            let sword = json["models"]["sword"].clone();
            for i in 0..MAX_MODELS {
                json["models"][format!("extra{i}")] = sword.clone();
            }
        })
        .contains("more than 8 models")
    );
}

/// A folder of this test's own under the system's temporary one, removed when dropped.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("oxide-emotes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("models")).unwrap();
        Self(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn model_files_are_read_from_the_folder_and_sent_inside_the_clip() {
    let folder = Folder::new("files");
    std::fs::write(folder.0.join("models/sword.geo.json"), SWORD).unwrap();
    std::fs::write(folder.0.join("models/sword.png"), sword_texture()).unwrap();
    std::fs::write(folder.0.join("models/broken.geo.json"), "{").unwrap();
    std::fs::write(folder.0.join("models/notes.txt"), "not a model").unwrap();
    let clip = |file: &str| {
        serde_json::json!({
            "format": 1, "length": 20,
            "models": {"blade": {"file": file, "attach": "right_forearm"}},
            "bones": {"blade.blade": {"rot": [{"t": 0, "v": [0, 0, 30]}]}}
        })
        .to_string()
    };
    std::fs::write(folder.0.join("swing.json"), clip("sword")).unwrap();
    std::fs::write(folder.0.join("swing_twice.json"), clip("sword")).unwrap();
    std::fs::write(folder.0.join("lost.json"), clip("shield")).unwrap();
    std::fs::write(folder.0.join("escape.json"), clip("../sword")).unwrap();

    let library = Library::load(&folder.0);
    assert_eq!(library.models, ["broken", "sword"]);
    let swing = library.find("swing").expect("the clip loads");
    let [attached] = &swing.models[..] else {
        panic!("{:?}", swing.models);
    };
    assert_eq!(attached.file.as_deref(), Some("sword"));
    assert_eq!(attached.model.bones.len(), 3);
    // Both clips share the one model read from the folder.
    let twice = library.find("swing_twice").unwrap();
    assert!(Arc::ptr_eq(&attached.model, &twice.models[0].model));
    // A file that is missing, or is no plain name, is the clip's problem to show.
    let problems = library.problems.join("\n");
    assert!(
        problems.contains("lost.json") && problems.contains("models/shield.geo.json is missing")
    );
    assert!(problems.contains("escape.json") && problems.contains("is not allowed"));
    assert_eq!(library.problems.len(), 2);

    // What another player is sent names no file: the model is in the clip, and reads back
    // there as the same model with the same keys.
    assert!(!swing.source.contains("\"file\""));
    let sent = Clip::parse("swing", &swing.source).unwrap();
    assert_eq!(sent.models[0].file, None);
    assert_eq!(sent.models[0].socket, Socket::RightForearm);
    assert_eq!(
        sent.models[0].model.geometry_json(),
        attached.model.geometry_json()
    );
    assert_eq!(*sent.models[0].model.texture, *attached.model.texture);
    assert_eq!(sent.tracks(), swing.tracks());
    // The file itself still names the model, so the folder stays the one place it is kept.
    assert!(
        swing
            .to_json(false)
            .contains("{\"attach\":\"right_forearm\",\"file\":\"sword\"}")
    );
}

#[test]
fn keys_are_edited_in_place() {
    let mut clip = Clip::blank("mine", "Mine");
    let arm = Target::Bone(Bone::LeftArm);
    assert!(clip.tracks().is_empty());
    // Where nothing is keyed a bone is at rest.
    assert_eq!(clip.value_at(arm, Channel::Rot, 5.), [0.; 3]);
    assert_eq!(clip.value_at(arm, Channel::Scale, 5.), [1.; 3]);
    // Keys land in time order whatever order they are set in.
    clip.set_key(arm, Channel::Rot, 20., [-90., 0., 0.], None);
    clip.set_key(arm, Channel::Rot, 0., [0.; 3], Some(Ease::Linear));
    clip.set_key(arm, Channel::Rot, 10., [-30., 0., 0.], Some(Ease::Step));
    let ticks = |clip: &Clip| -> Vec<f32> {
        clip.track(arm, Channel::Rot)
            .map(|track| track.keys().iter().map(|key| key.tick).collect())
            .unwrap_or_default()
    };
    assert_eq!(ticks(&clip), [0., 10., 20.]);
    // A new key eases in and out unless told otherwise.
    assert_eq!(
        clip.key_at(arm, Channel::Rot, 20.).unwrap().ease,
        Ease::InOut
    );
    // Set again at the same tick, a key changes its value and keeps its ease.
    clip.set_key(arm, Channel::Rot, 10., [-45., 0., 0.], None);
    let key = clip.key_at(arm, Channel::Rot, 10.).unwrap();
    assert_eq!((key.value, key.ease), ([-45., 0., 0.], Ease::Step));
    assert_eq!(ticks(&clip), [0., 10., 20.]);
    // The step key holds the value before it until its own tick.
    assert_eq!(clip.value_at(arm, Channel::Rot, 9.), [0.; 3]);
    assert_eq!(clip.value_at(arm, Channel::Rot, 10.), [-45., 0., 0.]);
    // Moving a key carries its value and ease, and lands on top of a key already there.
    assert!(clip.move_key(arm, Channel::Rot, 10., 15.));
    assert_eq!(ticks(&clip), [0., 15., 20.]);
    assert!(clip.move_key(arm, Channel::Rot, 15., 20.));
    assert_eq!(ticks(&clip), [0., 20.]);
    let key = clip.key_at(arm, Channel::Rot, 20.).unwrap();
    assert_eq!((key.value, key.ease), ([-45., 0., 0.], Ease::Step));
    assert!(!clip.move_key(arm, Channel::Rot, 7., 8.));
    // A channel the bone does not have takes no key.
    clip.set_key(
        Target::Bone(Bone::Head),
        Channel::Bend,
        0.,
        [10., 0., 0.],
        None,
    );
    clip.set_key(Target::Bone(Bone::Torso), Channel::Scale, 0., [2.; 3], None);
    clip.set_key(arm, Channel::Rot, f32::NAN, [0.; 3], None);
    assert_eq!(clip.tracks().len(), 1);
    // The last key takes its track with it.
    assert!(clip.remove_key(arm, Channel::Rot, 0.));
    assert!(!clip.remove_key(arm, Channel::Rot, 0.));
    assert!(clip.remove_key(arm, Channel::Rot, 20.));
    assert!(clip.tracks().is_empty());
}

#[test]
fn written_clips_read_back_the_same() {
    // Every built-in clip, its model with it, survives being written and read.
    for clip in Library::built_in().clips {
        for bundled in [false, true] {
            let text = clip.to_json(bundled);
            let read = Clip::parse(&clip.id, &text)
                .unwrap_or_else(|error| panic!("{}: {error:#}\n{text}", clip.id));
            // Tracks are written by what they move, whatever order a clip made elsewhere has
            // them in, and numbers to four decimals.
            assert_eq!(read.tracks().len(), clip.tracks().len(), "{}", clip.id);
            for track in clip.tracks() {
                let back = read.track(track.target, track.channel).unwrap();
                assert_eq!(back.keys().len(), track.keys().len(), "{}", clip.id);
                for (a, b) in back.keys().iter().zip(track.keys()) {
                    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
                    assert!(
                        near(a.tick, b.tick)
                            && a.value.iter().zip(b.value).all(|(a, b)| near(*a, b))
                            && a.ease == b.ease,
                        "{}: {a:?} {b:?}",
                        clip.id
                    );
                }
            }
            assert_eq!(
                (
                    read.name.as_str(),
                    read.length,
                    read.looping,
                    read.loop_start
                ),
                (
                    clip.name.as_str(),
                    clip.length,
                    clip.looping,
                    clip.loop_start
                )
            );
            assert_eq!(
                (
                    read.fade_in,
                    read.fade_out,
                    read.cancel_on_move,
                    read.head_follows_look
                ),
                (
                    clip.fade_in,
                    clip.fade_out,
                    clip.cancel_on_move,
                    clip.head_follows_look
                )
            );
            assert_eq!(read.models.len(), clip.models.len());
            for (a, b) in read.models.iter().zip(&clip.models) {
                assert_eq!((&a.name, a.socket), (&b.name, b.socket));
                assert_eq!(a.model.geometry_json(), b.model.geometry_json());
            }
        }
    }
    // An edited clip writes what was edited, with a name that needs escaping and a number
    // that is not whole.
    let mut clip = Clip::blank("mine", "My \"best\" emote");
    clip.length = 12.5;
    clip.looping = true;
    clip.loop_start = 2.;
    clip.cancel_on_move = false;
    clip.head_follows_look = false;
    clip.set_key(
        Target::Bone(Bone::Head),
        Channel::Rot,
        0.,
        [10.25, 0., -3.],
        None,
    );
    clip.set_key(
        Target::Bone(Bone::Head),
        Channel::Scale,
        4.,
        [2.; 3],
        Some(Ease::Out),
    );
    clip.set_key(
        Target::Bone(Bone::Head),
        Channel::Scale,
        8.,
        [1., 2., 3.],
        None,
    );
    clip.set_key(
        Target::Bone(Bone::Torso),
        Channel::Bend,
        3.,
        [40., 90., 0.],
        None,
    );
    let text = clip.to_json(false);
    assert!(
        text.contains("{\"t\": 4, \"v\": 2, \"ease\": \"out\"}"),
        "{text}"
    );
    assert!(
        text.contains("{\"t\": 0, \"v\": [10.25, 0, -3], \"ease\": \"in_out\"}"),
        "{text}"
    );
    let read = Clip::parse("mine", &text).unwrap();
    assert_eq!(read.tracks(), clip.tracks());
    assert_eq!(read.name, "My \"best\" emote");
    assert_eq!(
        (read.length, read.looping, read.loop_start),
        (12.5, true, 2.)
    );
    assert!(!read.cancel_on_move && !read.head_follows_look);
    // A clip with nothing keyed is still a file the editor can come back to... once it has
    // a key: an empty one moves nothing and is refused.
    assert!(Clip::parse("empty", &Clip::blank("empty", "Empty").to_json(false)).is_err());
}

#[test]
fn models_are_attached_and_taken_away() {
    let sword = Arc::new(
        Model::parse(
            &serde_json::from_str(SWORD).unwrap(),
            Texture::from_png(&sword_texture()).unwrap(),
        )
        .unwrap(),
    );
    let blade = sword.bone("blade").unwrap();
    let mut clip = Clip::blank("mine", "Mine");
    let first = clip
        .attach_model(
            "left",
            sword.clone(),
            Socket::LeftForearm,
            Some("sword".into()),
        )
        .unwrap();
    let second = clip
        .attach_model("right", sword.clone(), Socket::RightForearm, None)
        .unwrap();
    assert_eq!((first, second), (0, 1));
    // A name is used once, and is no bone of the player's.
    for name in ["left", "head", "a b", ""] {
        assert!(
            clip.attach_model(name, sword.clone(), Socket::Root, None)
                .is_err(),
            "{name}"
        );
    }
    clip.set_key(Target::Model(0), Channel::Pos, 0., [1., 2., 3.], None);
    clip.set_key(
        Target::ModelBone(0, blade),
        Channel::Rot,
        0.,
        [0., 0., 10.],
        None,
    );
    clip.set_key(Target::Model(1), Channel::Scale, 0., [2.; 3], None);
    clip.set_key(
        Target::ModelBone(1, blade),
        Channel::Rot,
        5.,
        [0., 0., 20.],
        None,
    );
    clip.set_key(
        Target::ModelBone(1, blade),
        Channel::Bend,
        5.,
        [20., 0., 0.],
        None,
    );
    assert_eq!(clip.tracks().len(), 4);
    assert_eq!(
        clip.target_name(Target::ModelBone(1, blade)).as_deref(),
        Some("right.blade")
    );
    assert_eq!(clip.target_name(Target::Model(0)).as_deref(), Some("left"));
    assert_eq!(clip.target_name(Target::Model(5)), None);
    // Written out, the folder's model goes by its file and the other in full; both read back.
    let files = ModelFolder::new(PathBuf::from("nowhere"));
    assert!(Clip::parse_with("mine", &clip.to_json(false), &files).is_err());
    let read = Clip::parse("mine", &clip.to_json(true)).unwrap();
    assert_eq!(read.tracks(), clip.tracks());
    // Taking the first model away takes its keys, and the second moves up to its place.
    clip.detach_model(0);
    assert_eq!(clip.models.len(), 1);
    assert_eq!(clip.models[0].name, "right");
    let targets: Vec<Target> = clip.tracks().iter().map(|track| track.target).collect();
    assert_eq!(targets, [Target::Model(0), Target::ModelBone(0, blade)]);
    clip.detach_model(7);
    assert_eq!(clip.models.len(), 1);
}

#[test]
fn held_clip_stands_still_at_full_weight() {
    let clip = Arc::new(Clip::parse("test", CLIP).unwrap());
    let now = Instant::now();
    let held = Playing::held(clip.clone(), 5., now);
    let later = now + Duration::from_secs(30);
    for at in [now, later] {
        let pose = held.pose(at);
        assert_eq!(pose.weight, 1.);
        assert_eq!(pose.bones, clip.sample(5.));
        assert!(!held.finished(at));
    }
}

#[test]
fn a_clip_is_closed_into_a_loop() {
    let mut clip = Clip::blank("walk", "Walk");
    clip.length = 20.;
    let leg = Target::Bone(Bone::LeftLeg);
    let root = Target::Bone(Bone::Root);
    for (tick, pitch) in [(0., 10.), (10., -40.), (20., 30.)] {
        clip.set_key(leg, Channel::Rot, tick, [pitch, 0., 0.], Some(Ease::Linear));
    }
    clip.set_key(root, Channel::Pos, 0., [0., 0., 0.], Some(Ease::Linear));
    clip.set_key(root, Channel::Pos, 20., [4., 0., 0.], Some(Ease::Linear));
    let before = clip.clone();
    clip.close_loop(4.);
    assert!(clip.looping && clip.loop_start == 0.);
    // The end is the start again, for an angle and for a place.
    assert_eq!(
        clip.value_at(leg, Channel::Rot, 20.),
        clip.value_at(leg, Channel::Rot, 0.)
    );
    assert_eq!(clip.value_at(root, Channel::Pos, 20.), [0.; 3]);
    // Up to the blend the clip is untouched; within it the values ease across.
    for tick in [0., 5., 10., 16.] {
        assert_eq!(
            clip.value_at(leg, Channel::Rot, tick),
            before.value_at(leg, Channel::Rot, tick)
        );
    }
    let midway = clip.value_at(leg, Channel::Rot, 18.)[0];
    let was = before.value_at(leg, Channel::Rot, 18.)[0];
    assert!(
        (midway - (was + 10.) / 2.).abs() < 0.01,
        "{midway} from {was}"
    );
    // It reads back from its file as the same loop.
    let read = Clip::parse("walk", &clip.to_json(false)).unwrap();
    assert_eq!(read.tracks(), clip.tracks());
    assert!(read.looping);
}

#[test]
fn a_loop_is_closed_onto_the_start_as_the_end_writes_it() {
    // A motion whose hinge winds half a turn ends on its starting fold written the other
    // way: the angle negated, the hinge half a turn round. And an arm that turns once round
    // ends a whole turn from where it began. Both are the pose the clip started in.
    let mut clip = Clip::blank("spin", "Spin");
    clip.length = 40.;
    let torso = Target::Bone(Bone::Torso);
    let arm = Target::Bone(Bone::LeftArm);
    for (tick, fold) in [
        (0., [43.74, -14.99, 4.19]),
        (20., [-30., 90., 0.]),
        (39., [-41.5, 160.29, -4.75]),
        (40., [-43.74, 165.01, 4.19]),
    ] {
        clip.set_key(torso, Channel::Bend, tick, fold, Some(Ease::Linear));
    }
    for (tick, pitch) in [(0., -132.95), (20., 40.), (40., 227.05)] {
        clip.set_key(arm, Channel::Rot, tick, [pitch, 0., 0.], Some(Ease::Linear));
    }
    let before = clip.clone();
    clip.close_loop(8.);
    // The end is already the start's pose, so it stays as it was written, and each moment
    // before it is eased only toward that: never through straight to the fold's other form,
    // nor the arm back a whole turn.
    for (target, channel) in [(torso, Channel::Bend), (arm, Channel::Rot)] {
        let end = before.value_at(target, channel, 40.);
        for tick in 32..=40 {
            let tick = tick as f32;
            let (now, was) = (
                clip.value_at(target, channel, tick),
                before.value_at(target, channel, tick),
            );
            assert!(
                (0..3).all(|axis| {
                    let (low, high) = (was[axis].min(end[axis]), was[axis].max(end[axis]));
                    (low - 0.02..=high + 0.02).contains(&now[axis])
                }),
                "{channel:?} at {tick}: {now:?} was {was:?}, ends {end:?}"
            );
        }
        assert_eq!(clip.value_at(target, channel, 40.), end);
    }
    // No two neighbouring keys of the blend are a turn apart, which a moment between them
    // would show.
    for track in clip.tracks() {
        for pair in track.keys().windows(2).filter(|pair| pair[0].tick >= 32.) {
            let apart = (0..3)
                .map(|axis| (pair[1].value[axis] - pair[0].value[axis]).abs())
                .fold(0., f32::max);
            assert!(apart < 90., "{:?} at {}", track.channel, pair[1].tick);
        }
    }

    // An end that is another pose is still brought to the start, the short way: here to the
    // fold's other form, which is the nearer.
    let mut clip = before.clone();
    clip.set_key(torso, Channel::Bend, 40., [-20., 170., 0.], None);
    clip.close_loop(8.);
    let end = clip.value_at(torso, Channel::Bend, 40.);
    assert!(
        end.iter()
            .zip([-43.74, 165.01, 4.19])
            .all(|(end, start)| (end - start).abs() < 0.02),
        "{end:?}"
    );
}

#[test]
fn the_scuba_dance_ships_as_a_short_loop() {
    let library = Library::built_in();
    let dance = library
        .find("scuba_dance")
        .expect("the built-in scuba dance");
    assert_eq!(dance.name, "Scuba");
    assert!(dance.looping && dance.length == 24.);
    // A hand is held over the face, so the head stays with the body, not the look.
    assert!(!dance.head_follows_look);
    // It comes round: every bone ends the loop where it began.
    for track in dance.tracks() {
        assert_eq!(
            dance.value_at(track.target, track.channel, 0.),
            dance.value_at(track.target, track.channel, dance.length),
            "{:?} {:?}",
            track.target,
            track.channel
        );
    }
    // One arm is held still over the face while the other waves.
    let keys = |bone| {
        dance
            .track(Target::Bone(bone), Channel::Rot)
            .unwrap()
            .keys()
            .len()
    };
    assert_eq!(keys(Bone::LeftArm), 1);
    assert!(keys(Bone::RightArm) > 1);
    assert!(dance.source.len() <= crate::hydra::channel::MAX_CLIP);
}

const PAL: &str = r#"{
    "format_version": "1.8.0",
    "animations": {"head_pop": {
        "animation_length": 1.5,
        "bones": {
            "head": {"position": {"0": {"vector": [0, 0, 0]}, "0.5": {"vector": [-3, 4, -9]}}},
            "rightArm": {
                "rotation": {"0.25": [-90, 30, 10], "0": {"vector": [0, 0, 0]}},
                "bend": {"0": {"post": 0}, "0.5": {"post": -80}}
            },
            "left_leg": {"bend": {"0": 0, "1.0": {"post": 40, "lerp_mode": "step"}}},
            "torso": {"bend": -20, "scale": 2},
            "body": {
                "position": {"0": [0, 0, 0], "1": {"pre": [0, 8, 0], "post": [2, 0, 0]}},
                "rotation": {
                    "0": [0, 0, 0],
                    "0.5": {"post": [0, 90, 0], "lerp_mode": "catmullrom"},
                    "1.0": {"vector": [0, 0, 0], "easing": "easeInOutSine"}
                }
            },
            "cape": {"rotation": {"0": [10, 0, 0]}},
            "left_arm": {"rotation": {"0": ["math.sin(query.anim_time * 360) * 20", 0, 0]}}
        }
    }}
}"#;

#[test]
fn player_animation_library_files_load_as_clips() {
    let clip = Clip::parse("pop", PAL).unwrap();
    assert_eq!((clip.name.as_str(), clip.length), ("Head pop", 30.));
    assert!(!clip.looping && clip.head_follows_look);
    let value =
        |bone: Bone, channel: Channel, tick: f32| clip.value_at(Target::Bone(bone), channel, tick);
    // Seconds are ticks here, twenty to one, whatever order the file has them in; rotations
    // are the model's own, and a position's Y, up there, is down here.
    assert_eq!(value(Bone::RightArm, Channel::Rot, 5.), [-90., 30., 10.]);
    assert_eq!(value(Bone::RightArm, Channel::Rot, 2.5), [-45., 15., 5.]);
    assert_eq!(value(Bone::Head, Channel::Pos, 10.), [-3., -4., -9.]);
    // An elbow folds with a negative angle there and a knee with a positive one; here both
    // are positive, and so is the torso bowing forward. A step holds until its keyframe.
    assert_eq!(value(Bone::RightArm, Channel::Bend, 10.), [80., 0., 0.]);
    assert_eq!(value(Bone::LeftLeg, Channel::Bend, 19.), [0.; 3]);
    assert_eq!(value(Bone::LeftLeg, Channel::Bend, 20.), [40., 0., 0.]);
    assert_eq!(value(Bone::Torso, Channel::Bend, 7.), [20., 0., 0.]);
    // The torso has no scale here; the body is the root, and a `pre` value is what it comes
    // to just before its keyframe.
    assert!(
        clip.track(Target::Bone(Bone::Torso), Channel::Scale)
            .is_none()
    );
    let before = value(Bone::Root, Channel::Pos, 19.98);
    assert!((before[1] + 8.).abs() < 1e-3, "{before:?}");
    assert_eq!(value(Bone::Root, Channel::Pos, 20.), [2., 0., 0.]);
    // A smooth keyframe's way is laid as a curve: past the straight line's middle on the way
    // up, with keys about a tick apart, and through the keyframe itself.
    let turn = clip.track(Target::Bone(Bone::Root), Channel::Rot).unwrap();
    assert!(turn.keys().len() > 15, "{}", turn.keys().len());
    assert_eq!(value(Bone::Root, Channel::Rot, 10.), [0., 90., 0.]);
    let rising = value(Bone::Root, Channel::Rot, 5.)[1];
    assert!(rising > 45. && rising < 90., "{rising}");
    // The cape has no bone here. A value in Molang moves with the clip's time, in seconds,
    // so its channel is laid out a tick at a time: a sine of 20 degrees, round once a second.
    let swing = clip
        .track(Target::Bone(Bone::LeftArm), Channel::Rot)
        .unwrap();
    assert_eq!(swing.keys().len(), 31);
    assert!((value(Bone::LeftArm, Channel::Rot, 5.)[0] - 20.).abs() < 1e-3);
    assert!((value(Bone::LeftArm, Channel::Rot, 15.)[0] + 20.).abs() < 1e-3);
    assert_eq!(clip.tracks().len(), 8);
    // It goes to other players as a clip of this client's own, which reads back the same.
    let sent = Clip::parse("pop", &clip.source).unwrap();
    assert_eq!(sent.tracks().len(), 8);
    assert!(sent.source.contains("\"format\": 1"));

    // A loop comes back to its loopTick; a keyed head no longer follows the look; the file
    // may name the animation itself.
    let looped = PAL
        .replace(
            r#""animation_length": 1.5,"#,
            r#""loop": true, "loopTick": 0.5,"#,
        )
        .replace(r#""head": {"position""#, r#""head": {"rotation""#)
        .replace(
            r#""format_version": "1.8.0","#,
            r#""player_animation_library": {"name": "Pop!"},"#,
        );
    let clip = Clip::parse("pop", &looped).unwrap();
    assert_eq!((clip.name.as_str(), clip.length), ("Pop!", 20.));
    assert!(clip.looping && !clip.head_follows_look);
    assert_eq!(clip.loop_start, 10.);
    // One with nothing this client can move is refused, and says whose file it was.
    let error = Clip::parse("bad", r#"{"animations": {"a": {"bones": {"cape": {}}}}}"#);
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("Player Animation Library") && error.contains("moves no part"));
}

#[test]
fn player_animation_library_files_hold_bend_curve_and_bring_every_animation() {
    let text = r#"{"animations": {
        "carry": {
            "loop": "hold_on_last_frame", "animation_length": 1,
            "bones": {
                "right_arm": {
                    "rotation": {"0": [0, 0, 0], "0.5": [-90, 0, 0]},
                    "bend": {"0": [0, 0, 0], "0.5": [-30, 20, 40]}
                },
                "left_leg": {"bend": {"0": [30, 20, 0]}}
            }
        },
        "curve it": {
            "bones": {"head": {"position": {
                "0": {"post": [0, 0, 0], "lerp_mode": "bezier",
                      "bezier_right_time": [0.5, 0.5, 0.5], "bezier_right_value": [0, 0, 0]},
                "1": {"post": [0, 10, 0], "lerp_mode": "bezier",
                      "bezier_left_time": [-0.5, -0.5, -0.5], "bezier_left_value": [0, 0, 0]}
            }}}
        },
        "nothing": {"bones": {"cape": {"rotation": [1, 2, 3]}}}
    }}"#;
    // Each animation the file has that moves the player is a clip: the first by the file's
    // name, the rest with their own after it.
    let clips = Clip::parse_all("pack", text, &Bundled).unwrap();
    let ids: Vec<_> = clips
        .iter()
        .map(|clip| (clip.id.as_str(), clip.name.as_str()))
        .collect();
    assert_eq!(ids, [("pack", "Carry"), ("pack_curve_it", "Curve it")]);
    assert!(clips.iter().all(|clip| valid_name(&clip.id)));
    // One that holds its last frame holds here, and is walked about with.
    let carry = &clips[0];
    assert!(carry.hold && !carry.looping && !carry.cancel_on_move);
    // A bend's other numbers lean the fold to the side and twist the lower half.
    let [fold, turn, twist] = carry.value_at(Target::Bone(Bone::RightArm), Channel::Bend, 10.);
    assert!((fold - 50.).abs() < 1e-3 && (turn - 53.13).abs() < 0.01 && twist == -20.);
    assert_eq!(
        carry.value_at(Target::Bone(Bone::LeftLeg), Channel::Bend, 0.),
        [30., 0., 20.]
    );
    // A Bezier keyframe's handles shape the way: slow out of the first and into the last,
    // halfway at the middle, and laid out a tick at a time.
    let curve = &clips[1];
    let y = |tick: f32| -curve.value_at(Target::Bone(Bone::Head), Channel::Pos, tick)[1];
    assert!((y(10.) - 5.).abs() < 0.01, "{}", y(10.));
    assert!(y(4.) < 1.5 && y(16.) > 8.5, "{} {}", y(4.), y(16.));
    assert_eq!(curve.tracks()[0].keys().len(), 21);

    // Held, a clip plays through and rests on its last pose, at full weight, until stopped.
    let start = Instant::now();
    let at = |ticks: f32| start + Duration::from_secs_f32(ticks / TICKS_PER_SECOND);
    let mut playing = Playing::new(Arc::new(carry.clone()), start);
    assert!(!playing.resting(at(19.)) && playing.resting(at(20.)));
    let pose = playing.pose(at(500.));
    assert_eq!(pose.weight, 1.);
    assert!((pose.bone(Bone::RightArm).rot.unwrap()[0] + 90_f32.to_radians()).abs() < 1e-5);
    assert!(!playing.finished(at(500.)));
    // Let go, it plays back the way it came, from its last key (not from where it rested
    // past it) to its start, fading out as it faded in.
    playing.stop(at(500.));
    let arm = |ticks: f32| playing.pose(at(ticks)).bone(Bone::RightArm).rot.unwrap()[0];
    assert!((arm(500.) + 90_f32.to_radians()).abs() < 1e-5);
    assert!((arm(505.) + 45_f32.to_radians()).abs() < 1e-4);
    assert_eq!(playing.pose(at(505.)).weight, 1.);
    assert!(playing.pose(at(509.)).weight < 0.3);
    assert!(!playing.finished(at(509.)) && playing.finished(at(510.1)));
    // Let go on its way out, it turns round where it had got to.
    let mut early = Playing::new(Arc::new(carry.clone()), start);
    early.stop(at(6.));
    assert!(!early.finished(at(11.)) && early.finished(at(12.1)));
    // This client's own clips say so with `hold`, and write it back.
    let own = Clip::parse("held", &carry.to_json(false)).unwrap();
    assert!(own.hold && carry.to_json(false).contains("\"hold\": true"));
}

#[test]
fn molang_is_read_and_worked_out() {
    let value = |text: &str, seconds: f32| pal::molang::parse(text).map(|e| e.eval(seconds));
    for (text, seconds, expected) in [
        ("1.5", 0., 1.5),
        ("-2 + 3 * 4", 0., 10.),
        ("(1 + 2) * -3", 0., -9.),
        ("Math.sin(query.anim_time * 90) * 10", 1., 10.),
        ("math.cos(q.life_time*180)", 1., -1.),
        ("q.anim_time > 0.5 ? 4 : 2", 1., 4.),
        ("q.anim_time > 0.5 ? 4 : 2", 0.25, 2.),
        ("math.clamp(q.anim_time * 10, 2, 5)", 1., 5.),
        (
            "math.lerp(10, 20, 0.25) + math.pow(2, 3) + math.mod(7, 4)",
            0.,
            23.5,
        ),
        ("variable.speed * 3 + 1", 0., 1.),
        ("1 / 0", 0., 0.),
        ("2 >= 2 && !(1 == 2) || false", 0., 1.),
        ("math.pi", 0., std::f32::consts::PI),
    ] {
        let got = value(text, seconds).unwrap_or_else(|| panic!("{text} was not read"));
        assert!((got - expected).abs() < 1e-4, "{text}: {got}");
    }
    for text in [
        "",
        "1 +",
        "(2",
        "v.x = 3; return v.x;",
        "math.nothing(1)",
        "sin(3)",
    ] {
        assert_eq!(value(text, 0.), None, "{text}");
    }
}

/// One model, as a models folder would hold it.
struct OneModel(&'static str, Arc<Model>);
impl ModelFiles for OneModel {
    fn names(&self) -> Vec<String> {
        vec![self.0.to_owned()]
    }
    fn model(&self, file: &str) -> Result<Arc<Model>> {
        ensure!(file == self.0, "no such model");
        Ok(self.1.clone())
    }
}

#[test]
fn a_player_animation_library_animation_brings_the_model_it_moves() {
    // A cigarette made over the library's bending player: the player's own halves, the guide
    // where a held item goes, and the cigarette in the left hand.
    let face = |u: u32| serde_json::json!({"uv": [u, 0], "uv_size": [1, 1]});
    let faces = serde_json::json!({
        "north": face(0), "south": face(1), "east": face(2),
        "west": face(3), "up": face(4), "down": face(5)
    });
    let blank = serde_json::json!({"north": {"uv": [3, 4], "uv_size": [0, 0]}});
    let geometry = serde_json::json!({"minecraft:geometry": [{
        "description": {"texture_width": 16, "texture_height": 16},
        "bones": [
            {"name": "torso", "pivot": [0, 24, 0],
             "cubes": [{"origin": [-4, 12, -2], "size": [8, 6, 4], "uv": faces}]},
            {"name": "torso_bend", "parent": "torso", "pivot": [0, 18, 0],
             "cubes": [{"origin": [-4, 18, -2], "size": [8, 6, 4], "uv": faces}]},
            {"name": "left_arm", "pivot": [5, 22, 0],
             "cubes": [{"origin": [4, 18, -2], "size": [4, 6, 4], "uv": faces}]},
            {"name": "left_arm_bend", "parent": "left_arm", "pivot": [5, 18, 0],
             "cubes": [{"origin": [4, 12, -2], "size": [4, 6, 4], "uv": faces}]},
            {"name": "left_item", "parent": "left_arm_bend", "pivot": [6, 12, -2],
             "cubes": [{"origin": [6, 12.25, -11], "size": [0, 4, 11], "uv": blank}]},
            {"name": "cigarette", "parent": "left_arm_bend", "pivot": [6, 12, -2],
             "cubes": [{"origin": [5.5, 12, -5], "size": [1, 1, 3], "uv": faces}]}
        ]
    }]});
    let texture = Texture::from_png(&model::tests::png(16, 16, [1, 2, 3, 255])).unwrap();
    let model = Arc::new(Model::parse(&geometry, texture).unwrap());
    // The player's halves ride the player's own and are the player's to draw; the guide is
    // not drawn; only the cigarette is left.
    let bound = |name: &str| model.bones[model.bone(name).unwrap()].bound;
    assert_eq!(bound("torso_bend"), Some(Socket::Chest));
    assert_eq!(bound("left_arm_bend"), Some(Socket::LeftForearm));
    assert_eq!(bound("cigarette"), None);
    let drawn: Vec<_> = model
        .bones
        .iter()
        .filter(|bone| !bone.cubes.is_empty())
        .map(|bone| bone.name.as_str())
        .collect();
    assert_eq!(drawn, ["cigarette"]);

    let animation = r#"{"animations": {"Smoking": {"animation_length": 1, "bones": {
        "left_arm": {"rotation": {"0": [0, 0, 0], "0.5": [-45, 0, 0]}},
        "Cigarette": {
            "position": {"0": [0, 0, 0], "0.5": [-2, 10, -3]},
            "rotation": {"0.5": [10, -20, 5]},
            "scale": {"0": [0, 0, 1], "0.25": [1, 1, 1]}
        },
        "pipe": {"rotation": {"0": [1, 2, 3]}}
    }}}}"#;
    // The model that has the bone the animation moves comes with the clip, and the bone is
    // keyed; a bone no model has is left out.
    let files = OneModel("smoke", model);
    let clip = Clip::parse_with("smoke_anim", animation, &files).unwrap();
    assert_eq!(clip.models.len(), 1);
    assert_eq!(clip.models[0].file.as_deref(), Some("smoke"));
    let bone = clip.models[0].model.bone("cigarette").unwrap();
    let target = Target::ModelBone(0, bone);
    assert_eq!(clip.value_at(target, Channel::Pos, 10.), [-2., -10., -3.]);
    assert_eq!(clip.value_at(target, Channel::Rot, 10.), [10., -20., 5.]);
    assert_eq!(clip.value_at(target, Channel::Scale, 0.), [0., 0., 1.]);
    assert_eq!(clip.tracks().len(), 4);
    // It goes to other players with the model inside it, and reads back there with none of
    // the files.
    let sent = Clip::parse("smoke_anim", &clip.source).unwrap();
    assert_eq!(sent.models.len(), 1);
    assert_eq!(sent.tracks().len(), 4);
    assert!(
        clip.tracks()
            .iter()
            .all(|track| sent.tracks().contains(track))
    );
    // Without the model the player's own bones still play.
    let bare = Clip::parse("smoke_anim", animation).unwrap();
    assert!(bare.models.is_empty() && bare.tracks().len() == 1);
}

#[test]
fn the_smoking_emote_holds_smokes_and_is_puffed_again() {
    let clip = Library::built_in().find("smoking").unwrap().clone();
    assert!(clip.hold && clip.replay && !clip.cancel_on_move);
    assert_eq!(clip.models.len(), 1);
    // The cigarette's lit end, and the mouth the smoke is breathed out of.
    let [smoke, breath] = clip.particles[..] else {
        panic!("two emitters");
    };
    assert_eq!(breath.on, Target::Bone(Bone::Head));
    assert_eq!(smoke.particle, Particle::Smoke);
    let cigarette = clip.models[0].model.bone("cigarette").unwrap();
    assert_eq!(smoke.on, Target::ModelBone(0, cigarette));
    let start = Instant::now();
    let at = |ticks: f32| start + Duration::from_secs_f32(ticks / TICKS_PER_SECOND);
    let mut playing = Playing::new(clip.clone(), start);
    // No smoke before the cigarette is out; then a wisp each `every` ticks, held or not.
    assert!(playing.particles(at(0.), at(5.)).is_empty());
    let given = |playing: &Playing, emitter: usize, from: usize, to: usize| {
        (from..to)
            .flat_map(|tick| playing.particles(at(tick as f32), at(tick as f32 + 1.)))
            .filter(|index| *index == emitter)
            .count()
    };
    let wisps = |playing: &Playing, from: usize, to: usize| given(playing, 0, from, to);
    assert_eq!(wisps(&playing, 6, 48), 7);
    assert_eq!(wisps(&playing, 200, 260), 10);
    // The breath comes as the hand goes back down from the mouth, and not while it is
    // held; puffed again, it comes again.
    assert_eq!(given(&playing, 1, 0, 23), 0);
    assert_eq!(given(&playing, 1, 23, 41), 17);
    assert_eq!(given(&playing, 1, 41, 300), 0);
    // Held, the cigarette is out, lowered; chosen again it is puffed again: from the pose
    // it held, over a few ticks, to the mouth, and through the clip from there.
    let pos = |playing: &Playing, ticks: f32| {
        playing.pose(at(ticks)).models[0].pose.bones[cigarette]
            .pos
            .unwrap()
    };
    assert!(playing.resting(at(300.)));
    assert_eq!(pos(&playing, 300.), [-2., -9., -6.]);
    assert!(playing.replay(at(300.)));
    assert!(!playing.resting(at(301.)));
    assert_eq!(pos(&playing, 300.), [-2., -9., -6.]);
    let halfway = pos(&playing, 302.);
    assert!(halfway[1] < -9. && halfway[1] > -11., "{halfway:?}");
    assert_eq!(pos(&playing, 305.), [-3., -11., -3.]);
    assert!(given(&playing, 1, 300, 360) >= 16);
    assert!(playing.resting(at(300. + 50.)));
    // Let go, it goes back the way it came from where it is puffed from, not through the
    // puffs: the cigarette away to nothing in a moment, and no more smoke from it. It is not
    // puffed again from there.
    playing.stop(at(400.));
    assert!(wisps(&playing, 400, 430) == 0 && !playing.replay(at(401.)));
    assert_eq!(given(&playing, 1, 400, 460), 0);
    let scale = |ticks: f32| {
        playing.pose(at(ticks)).models[0].pose.bones[cigarette]
            .scale
            .unwrap()
    };
    assert_eq!(scale(400.), [1.; 3]);
    assert_eq!(scale(406.5)[0], 0.);
    assert!(!playing.finished(at(406.)) && playing.finished(at(406.8)));
    // A clip that only holds is not replayed.
    let head = Library::built_in().find("head_pop").unwrap().clone();
    assert!(!Playing::new(head, start).replay(at(100.)));
    // The emitter is written out and read back.
    let again = Clip::parse("smoking", &clip.to_json(true)).unwrap();
    assert_eq!(again.particles, clip.particles);
}

#[test]
fn the_folded_halves_of_blockbenchs_player_are_bends() {
    let text = r#"{"format_version": "1.8.0", "animations": {"Triumph": {
        "animation_length": 0.9583,
        "bones": {
            "torso_bend": {"rotation": {"0.0": [0, 0, 0], "0.5": [20, 0, 0]},
                           "scale": {"0.5": [1, 1.1, 1]}},
            "right_arm": {"rotation": {"0.0": [0, 0, 0], "0.5": [-135, 0, 0]}},
            "right_arm_bend": {"rotation": {"0.0": [0, 0, 0], "0.5": [-30, 0, 0]},
                               "position": {"0.0": [0, 0, 0]}},
            "left_arm_bend": {"rotation": {"0.5": [-30, 20, 40]}},
            "right_leg_bend": {"rotation": {"0.5": [25, 0, 0]}},
            "left_leg_bend": {"rotation": [0, 0, 0], "scale": 1},
            "head_bend": {"rotation": [50, 0, 0]},
            "right_item": {"rotation": {"0.5": [47.5, 0, 0]}}
        }
    }}}"#;
    let clip = Clip::parse("triumph", text).unwrap();
    let bend = |bone: Bone| clip.value_at(Target::Bone(bone), Channel::Bend, 10.);
    // The turn is the half's own: a forearm's is negative to the front, a shin's positive to
    // the back and the chest's positive for a bow. All three are natural folds here.
    assert_eq!(bend(Bone::RightArm), [30., 0., 0.]);
    assert_eq!(bend(Bone::RightLeg), [25., 0., 0.]);
    assert_eq!(bend(Bone::Torso), [20., 0., 0.]);
    assert_eq!(
        clip.value_at(Target::Bone(Bone::RightArm), Channel::Bend, 5.),
        [15., 0., 0.]
    );
    // A turn about more than one axis comes out the same turn, as the player model folds a
    // forearm: a twist about its length, then back about its hinge.
    let [angle, hinge, twist] = bend(Bone::LeftArm).map(f32::to_radians);
    let axis = glam::Vec3::new(hinge.cos(), 0., -hinge.sin());
    let drawn = glam::Quat::from_axis_angle(axis, -angle) * glam::Quat::from_rotation_y(twist);
    let [x, y, z] = [-30_f32, 20., 40.].map(f32::to_radians);
    let filed = glam::Quat::from_euler(glam::EulerRot::ZYX, z, y, x);
    assert!(drawn.dot(filed).abs() > 0.99999, "{drawn:?} {filed:?}");
    // The halves' other channels, the items and a head that folds have no like here.
    assert_eq!(clip.tracks().len(), 6);

    // The same halves written inside their bones, as the bend.
    let text = r#"{"animations": {"hips": {"bones": {
        "right_arm": {"bend": {
            "rotation": {"0": {"post": [0, 0, 0]}, "0.25": {"post": [-72.5, 0, 0]}},
            "position": {"0": {"vector": [0, 0, 0]}},
            "scale": {"0": {"vector": [1, 1, 1]}}
        }},
        "left_leg": {"bend": {"rotation": {"0.25": {"post": [17.5, 0, 0]}}}},
        "torso": {"bend": {"rotation": [20, 0, 0]}},
        "left_arm": {"bend": {"position": {"0": {"vector": [0, 3, 0]}}}}
    }}}}"#;
    let clip = Clip::parse("hips", text).unwrap();
    let bend = |bone: Bone| clip.value_at(Target::Bone(bone), Channel::Bend, 5.);
    assert_eq!(bend(Bone::RightArm), [72.5, 0., 0.]);
    assert_eq!(bend(Bone::LeftLeg), [17.5, 0., 0.]);
    assert_eq!(bend(Bone::Torso), [20., 0., 0.]);
    // That player's head and arms are keyed to follow the chest, so the bend leaves them, for
    // the players it is sent to as well; a plain bend takes them with it.
    assert!(!clip.waist_carries);
    assert!(!Clip::parse("hips", &clip.source).unwrap().waist_carries);
    assert!(Clip::parse("pop", PAL).unwrap().waist_carries);
    // A half that only moves does not fold.
    assert_eq!(clip.tracks().len(), 3);
}

/// The beer, the bong and the joint come out in the hand, are held once they have been to the
/// mouth, and go there again when they are chosen again.
#[test]
fn what_is_drunk_or_smoked_is_held_and_raised_again() {
    let start = Instant::now();
    let at = |ticks: f32| start + Duration::from_secs_f32(ticks / TICKS_PER_SECOND);
    for (id, prop, raised, boxes) in [
        ("beer_drinking", "beer", 35., 12),
        ("bong_smoking", "bong", 35., 6),
        ("joint_smoking", "joint", 35., 2),
    ] {
        let clip = Library::built_in().find(id).unwrap().clone();
        assert!(clip.hold && clip.replay && !clip.cancel_on_move, "{id}");
        // Its player leans far back with the joint, and sees it from there.
        let seen = if prop == "joint" {
            FirstPerson::Head
        } else {
            FirstPerson::Hands
        };
        assert_eq!(clip.first_person, seen);
        assert!(!clip.head_follows_look);
        assert_eq!(clip.models.len(), 1);
        let bone = clip.models[0].model.bone(prop).unwrap();
        // The models as they were made in Blockbench: the mug with its handle and foam, the
        // bong with its water and bowl, and the joint with its tip.
        assert_eq!(clip.models[0].model.bones[bone].cubes.len(), boxes);
        let mut playing = Playing::new(clip.clone(), start);
        let posed = |playing: &Playing, ticks: f32| {
            let pose = playing.pose(at(ticks)).models[0].pose.bones[bone];
            (pose.pos.unwrap(), pose.scale.unwrap())
        };
        // Nothing in the hand until it is reached for; then all of it.
        let (_, hidden) = posed(&playing, 5.);
        assert!(hidden.contains(&0.), "{id}: {hidden:?}");
        assert_eq!(posed(&playing, 20.).1, [1.; 3], "{id}");
        // Up is less: it is higher at the mouth than where it is held after.
        let (mouth, held) = (posed(&playing, raised).0, posed(&playing, 300.).0);
        assert!(mouth[1] < held[1] - 1.5, "{id}: {mouth:?} {held:?}");
        assert!(playing.resting(at(300.)));
        assert!(playing.replay(at(300.)));
        let again = posed(&playing, 300. + raised - clip.loop_start).0;
        assert!((again[1] - mouth[1]).abs() < 1e-3, "{id}: {again:?}");
        // It is sent whole to the others.
        let sent = Clip::parse(id, &clip.to_json(true)).unwrap();
        assert_eq!(sent.models, clip.models);
        assert_eq!(sent.particles, clip.particles);
    }
    // The head has gone all the way round by the end, and does not go back round as the joint is
    // raised again.
    let clip = Library::built_in().find("joint_smoking").unwrap().clone();
    let turned = |ticks: f32| clip.sample(ticks)[Bone::Head as usize].rot.unwrap()[1];
    assert!(turned(60.) > 5. && (turned(69.) - TAU).abs() < 1e-3);
    assert_eq!((turned(71.), turned(clip.length)), (0., 0.));
    // Smoke from the bowl while it is drawn on, then the breath, and none while it is held.
    let clip = Library::built_in().find("bong_smoking").unwrap().clone();
    let playing = Playing::new(clip, start);
    let given = |emitter: usize, from: usize, to: usize| {
        (from..to)
            .flat_map(|tick| playing.particles(at(tick as f32), at(tick as f32 + 1.)))
            .filter(|index| *index == emitter)
            .count()
    };
    assert!(given(0, 0, 21) == 0 && given(0, 21, 37) >= 4 && given(0, 37, 200) == 0);
    assert!(given(1, 0, 37) == 0 && given(1, 37, 50) >= 10 && given(1, 50, 200) == 0);
}

/// A tap of sneak lets go of what is held, and a longer crouch does not.
#[test]
fn sneak_is_tapped_or_held() {
    let start = Instant::now();
    let at = |millis: u64| start + Duration::from_millis(millis);
    let mut began = None;
    assert!(!sneak_tapped(&mut began, false, at(0)));
    assert!(!sneak_tapped(&mut began, true, at(10)));
    assert!(!sneak_tapped(&mut began, true, at(100)));
    assert!(sneak_tapped(&mut began, false, at(150)));
    assert!(!sneak_tapped(&mut began, false, at(160)), "once");
    assert!(!sneak_tapped(&mut began, true, at(200)));
    assert!(!sneak_tapped(&mut began, true, at(3000)));
    assert!(!sneak_tapped(&mut began, false, at(3010)));
}
