use super::*;
use serde_json::json;

/// A file of `json` and, if there is any, its binary chunk.
fn file(json: &Value, binary: &[u8]) -> Vec<u8> {
    let chunk = |kind: u32, bytes: &[u8], pad: u8| {
        let mut data = bytes.to_vec();
        while !data.len().is_multiple_of(4) {
            data.push(pad);
        }
        let mut out = (data.len() as u32).to_le_bytes().to_vec();
        out.extend(kind.to_le_bytes());
        out.extend(data);
        out
    };
    let mut chunks = chunk(JSON_CHUNK, &serde_json::to_vec(json).unwrap(), b' ');
    if !binary.is_empty() {
        chunks.extend(chunk(BINARY_CHUNK, binary, 0));
    }
    let mut out = MAGIC.to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend((12 + chunks.len() as u32).to_le_bytes());
    out.extend(chunks);
    out
}

/// The binary data of a file being built, with the views and accessors onto it.
#[derive(Default)]
struct Data {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}
impl Data {
    fn add(&mut self, kind: &str, count: usize, bytes: &[u8], extra: Value) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        self.views.push(json!({
            "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": bytes.len(),
        }));
        self.bytes.extend(bytes);
        let mut accessor = json!({
            "bufferView": self.views.len() - 1, "componentType": 5126, "count": count,
            "type": kind,
        });
        for (key, value) in extra.as_object().into_iter().flatten() {
            accessor[key] = value.clone();
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    /// An accessor of floats, `width` to an element.
    fn floats(&mut self, kind: &str, width: usize, values: &[f32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.add(kind, values.len() / width, &bytes, json!({}))
    }

    /// Quaternions as normalized 16 bit integers, each followed by two bytes the stride skips.
    fn short_turns(&mut self, values: &[f32]) -> usize {
        let mut bytes = Vec::new();
        for turn in values.chunks(4) {
            for value in turn {
                bytes.extend(((value * 32767.).round() as i16).to_le_bytes());
            }
            bytes.extend([0xee, 0xee]);
        }
        let at = self.add(
            "VEC4",
            values.len() / 4,
            &bytes,
            json!({"componentType": 5122, "normalized": true}),
        );
        self.views.last_mut().unwrap()["byteStride"] = json!(10);
        at
    }
}

/// A matrix that only moves, as its sixteen numbers.
fn moved([x, y, z]: [f32; 3]) -> [f32; 16] {
    Mat4::from_translation(Vec3::new(x, y, z)).to_cols_array()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Keys {
    Linear,
    Step,
    Cubic,
    /// Straight lines between quaternions kept as 16 bit integers.
    Short,
}

/// Two bones, the second two units up the first, which stands one unit up and turns a
/// quarter about Z over one second. The skin says the second rests somewhere of its own,
/// beside the first. `model` is a node the two stand under, as an exporter turns a model
/// upright and to its units. `embedded` keeps the data in the JSON.
fn two_bones(keys: Keys, model: Option<Mat4>, embedded: bool) -> Vec<u8> {
    let mut data = Data::default();
    let times = data.floats("SCALAR", 1, &[0., 1.]);
    let quarter = [
        0.,
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let still = [0., 0., 0., 1.];
    let turns = match keys {
        Keys::Cubic => {
            // A tangent in, the value, a tangent out: level ones.
            let level = [0.; 4];
            let listed = [level, still, level, level, quarter, level].concat();
            data.floats("VEC4", 4, &listed)
        }
        Keys::Short => data.short_turns(&[still, quarter].concat()),
        _ => data.floats("VEC4", 4, &[still, quarter].concat()),
    };
    let binds = data.floats(
        "MAT4",
        16,
        &[moved([0., -1., 0.]), moved([-2., -1., 0.])].concat(),
    );
    let buffer = if embedded {
        let text = base64::engine::general_purpose::STANDARD.encode(&data.bytes);
        json!({
            "byteLength": data.bytes.len(),
            "uri": format!("data:application/octet-stream;base64,{text}"),
        })
    } else {
        json!({"byteLength": data.bytes.len()})
    };
    // The child is listed first: the reader puts parents before children.
    let mut nodes = vec![
        json!({"name": "tip", "translation": [0., 2., 0.]}),
        json!({"name": "base", "translation": [0., 1., 0.], "children": [0]}),
        json!({"name": "skin", "mesh": 0, "skin": 0}),
    ];
    if let Some(model) = model {
        nodes.push(json!({"name": "model", "matrix": model.to_cols_array(), "children": [1]}));
    }
    let json = json!({
        "asset": {"version": "2.0"},
        "buffers": [buffer],
        "bufferViews": data.views,
        "accessors": data.accessors,
        "nodes": nodes,
        "skins": [{"joints": [1, 0], "inverseBindMatrices": binds}],
        "animations": [{
            "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}],
            "samplers": [{
                "input": times,
                "output": turns,
                "interpolation": match keys {
                    Keys::Step => "STEP",
                    Keys::Cubic => "CUBICSPLINE",
                    _ => "LINEAR",
                },
            }],
        }],
    });
    file(&json, if embedded { &[] } else { &data.bytes })
}

fn at(matrix: &Mat4) -> Vec3 {
    matrix.w_axis.truncate()
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-3
}

#[test]
fn a_skeleton_and_its_animation_are_read() {
    for (keys, embedded) in [
        (Keys::Linear, false),
        (Keys::Linear, true),
        (Keys::Step, false),
        (Keys::Cubic, false),
        (Keys::Short, false),
    ] {
        let motion = read(&two_bones(keys, None, embedded), 20.).unwrap();
        assert_eq!(motion.up, Vec3::Y);
        // The mesh is no joint, and the parent comes first whatever the file's order.
        let names: Vec<&str> = motion
            .joints
            .iter()
            .map(|joint| joint.name.as_str())
            .collect();
        assert_eq!(names, ["base", "tip"], "{keys:?}");
        assert_eq!(motion.joints[0].parent, None);
        assert_eq!(motion.joints[1].parent, Some(0));
        // One second at twenty a second, both ends counted.
        assert_eq!(motion.frames.len(), 21);
        // Both rest where the skin was bound: the tip beside the base, not above it.
        assert!(near(at(&motion.rest[0]), Vec3::new(0., 1., 0.)));
        assert!(near(at(&motion.rest[1]), Vec3::new(2., 1., 0.)));
        // At the start the tip is two above the base; after the quarter turn about Z, two
        // to its -X.
        assert!(near(at(&motion.frames[0][1]), Vec3::new(0., 3., 0.)));
        assert!(
            near(at(&motion.frames[20][1]), Vec3::new(-2., 1., 0.)),
            "{keys:?}"
        );
        assert!(near(at(&motion.frames[20][0]), Vec3::new(0., 1., 0.)));
        // Halfway it is halfway round, or with stepped keys has yet to move.
        let half = 2. * std::f32::consts::FRAC_1_SQRT_2;
        let midway = match keys {
            Keys::Step => Vec3::new(0., 3., 0.),
            _ => Vec3::new(-half, 1. + half, 0.),
        };
        assert!(near(at(&motion.frames[10][1]), midway), "{keys:?}");
    }
}

#[test]
fn a_skins_rest_is_carried_into_the_world() {
    // The skeleton stands under a node that lays it on its back at half the size, as an
    // exporter's does a Z-up model in other units. The skin was bound before that: its rest
    // is in its own space, and comes out in the world the animation moves in.
    let model = Mat4::from_scale_rotation_translation(
        Vec3::splat(0.5),
        glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        Vec3::ZERO,
    );
    let motion = read(&two_bones(Keys::Linear, Some(model), false), 20.).unwrap();
    let names: Vec<&str> = motion
        .joints
        .iter()
        .map(|joint| joint.name.as_str())
        .collect();
    assert_eq!(names, ["model", "base", "tip"]);
    let world = |x: f32, y: f32, z: f32| model.transform_point3(Vec3::new(x, y, z));
    assert!(near(at(&motion.rest[1]), world(0., 1., 0.)));
    // The tip rests beside the base, where the skin bound it, not above it.
    assert!(near(at(&motion.rest[2]), world(2., 1., 0.)));
    assert!(near(at(&motion.rest[2]), Vec3::new(1., 0., -0.5)));
    // A joint at rest is turned as the node above turns it: the skin's own turn is none.
    let turned = motion.rest[2].transform_vector3(Vec3::Y);
    assert!(near(turned, Vec3::new(0., 0., -0.5)));
    assert!(near(at(&motion.frames[0][2]), world(0., 3., 0.)));
    assert!(near(at(&motion.frames[20][2]), world(-2., 1., 0.)));
}

#[test]
fn files_that_are_not_glb_animations_are_refused() {
    let whole = two_bones(Keys::Linear, None, false);
    assert!(is_glb(&whole));
    let refused = |bytes: &[u8]| format!("{:#}", read(bytes, 20.).unwrap_err());
    assert!(refused(b"hello").contains("not a binary glTF"));
    assert!(refused(&whole[..10]).contains("ends early"));
    assert!(refused(&whole[..whole.len() / 2]).contains("ends early"));
    let mut old = whole.clone();
    old[4] = 1;
    assert!(refused(&old).contains("version 1"));
    // A file cut anywhere, or with its length rewritten to match, is an error, never a panic.
    for cut in (12..whole.len()).step_by(5) {
        let _ = read(&whole[..cut], 20.);
        let mut short = whole[..cut].to_vec();
        short[8..12].copy_from_slice(&(cut as u32).to_le_bytes());
        assert!(read(&short, 20.).is_err(), "cut at {cut}");
    }

    let still = json!({"asset": {"version": "2.0"}, "nodes": [{"name": "base"}]});
    assert!(refused(&file(&still, &[])).contains("no animation"));
    assert!(refused(&file(&json!({"asset": {}}), &[])).contains("no skeleton"));
    // Data kept beside the file, or packed, is named for what it is.
    let moving = |extra: Value| {
        let mut json = json!({
            "buffers": [{"byteLength": 8, "uri": "motion.bin"}],
            "bufferViews": [{"buffer": 0, "byteLength": 8}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR"}],
            "nodes": [{"name": "base"}],
            "animations": [{
                "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}],
                "samplers": [{"input": 0, "output": 0}],
            }],
        });
        for (key, value) in extra.as_object().unwrap() {
            json[key] = value.clone();
        }
        file(&json, &[])
    };
    assert!(refused(&moving(json!({}))).contains("another file"));
    let packed = moving(json!({"extensionsRequired": ["EXT_meshopt_compression"]}));
    assert!(refused(&packed).contains("meshopt"));
    // A node may not hang from two others, nor from itself.
    let looped = json!({"nodes": [{"children": [1]}, {"children": [1]}]});
    assert!(refused(&file(&looped, &[])).contains("two parents"));

    // Two bones are a skeleton the player has no use for: the reason says what is missing.
    let error = format!("{:#}", crate::emote::import("x", "X", &whole).unwrap_err());
    assert!(
        error.contains("GLB file") && error.contains("arm"),
        "{error}"
    );
}

#[test]
fn a_figure_in_a_glb_file_becomes_a_clip() {
    use crate::emote::{Bone, Channel, Target};
    // The retargeter's stick figure, resting in a T, as a file's nodes: each under its
    // parent by where it stands from it. Its left arm is held out, then swung down to hang.
    let (joints, places) = crate::emote::retarget::tests::figure();
    let mut nodes: Vec<Value> = joints
        .iter()
        .zip(&places)
        .map(|(joint, place)| {
            let from = joint.parent.map_or(Vec3::ZERO, |parent| places[parent]);
            // Named as Sketchfab names bones: after the armature node they hang under.
            let name = format!("{}_Body_T_03.ao", joint.name);
            json!({"name": name, "translation": (*place - from).to_array()})
        })
        .collect();
    for (child, joint) in joints.iter().enumerate() {
        if let Some(parent) = joint.parent {
            let node = nodes[parent].as_object_mut().unwrap();
            let children = node.entry("children").or_insert_with(|| json!([]));
            children.as_array_mut().unwrap().push(json!(child));
        }
    }
    nodes.push(json!({"name": "Body_T_03.ao", "children": [0]}));
    // The character's mesh, named as a bone is: it is not one.
    nodes.push(json!({"name": "Head", "mesh": 0, "translation": [0., 40., 0.]}));
    let arm = joints
        .iter()
        .position(|joint| joint.name == "mixamorig:LeftArm")
        .unwrap();
    let mut data = Data::default();
    let times = data.floats("SCALAR", 1, &[0., 0.25, 0.75, 1.]);
    let out = [0., 0., 0., 1.];
    let down = glam::Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2).to_array();
    let turns = data.floats("VEC4", 4, &[out, out, down, down].concat());
    let json = json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": data.bytes.len()}],
        "bufferViews": data.views,
        "accessors": data.accessors,
        "nodes": nodes,
        "animations": [{
            "channels": [{"sampler": 0, "target": {"node": arm, "path": "rotation"}}],
            "samplers": [{"input": times, "output": turns}],
        }],
    });
    let clip = crate::emote::import("swing", "Swing", &file(&json, &data.bytes)).unwrap();
    assert_eq!((clip.name.as_str(), clip.length), ("Swing", 20.));
    let turn = |bone: Bone, tick: f32| clip.value_at(Target::Bone(bone), Channel::Rot, tick);
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.);
    // Held out sideways the player's arms are rolled a quarter turn, each away from the
    // body; hanging is the player's own rest. The right arm stays out throughout.
    assert!(near(turn(Bone::LeftArm, 2.), [0., 0., -90.]));
    assert!(near(turn(Bone::LeftArm, 18.), [0.; 3]));
    assert!(near(turn(Bone::RightArm, 2.), [0., 0., 90.]));
    assert!(near(turn(Bone::RightArm, 18.), [0., 0., 90.]));
}

#[test]
fn a_skins_space_is_that_of_a_node_above_it_whatever_pose_the_nodes_hold() {
    // A spine of five joints under a root joint, all under a node that lays the model on
    // its back at half the size. The nodes hold a moment of the motion, not the rest: the
    // last joint is turned. And the root joint, which no mesh hangs from, is bound a quarter
    // turn round from the rest, as exporters leave such joints.
    let model = Mat4::from_scale_rotation_translation(
        Vec3::splat(0.5),
        glam::Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        Vec3::ZERO,
    );
    let turned = glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_3);
    let mut nodes = vec![
        json!({"name": "model", "matrix": model.to_cols_array(), "children": [1]}),
        json!({"name": "top", "children": [2]}),
    ];
    for (at, name) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
        let mut node = json!({"name": name, "translation": [0., 1., 0.]});
        if name == "e" {
            node["rotation"] = json!(turned.to_array());
        } else {
            node["children"] = json!([at + 3]);
        }
        nodes.push(node);
    }
    let mut data = Data::default();
    let times = data.floats("SCALAR", 1, &[0., 1.]);
    let turns = data.floats("VEC4", 4, &[turned.to_array(), turned.to_array()].concat());
    let mut binds = vec![Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2).to_cols_array()];
    binds.extend((1..=5).map(|up| moved([0., -(up as f32), 0.])));
    let binds = data.floats("MAT4", 16, &binds.concat());
    let json = json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": data.bytes.len()}],
        "bufferViews": data.views,
        "accessors": data.accessors,
        "nodes": nodes,
        "skins": [{"joints": [1, 2, 3, 4, 5, 6], "inverseBindMatrices": binds}],
        "animations": [{
            "channels": [{"sampler": 0, "target": {"node": 6, "path": "rotation"}}],
            "samplers": [{"input": times, "output": turns}],
        }],
    });
    let motion = read(&file(&json, &data.bytes), 20.).unwrap();
    let names: Vec<&str> = motion
        .joints
        .iter()
        .map(|joint| joint.name.as_str())
        .collect();
    assert_eq!(names, ["model", "top", "a", "b", "c", "d", "e"]);
    // The spine rests where the skin bound it, in the world the node above stands it in:
    // not as the root joint's odd binding would carry it, a quarter turn off.
    for (joint, up) in (2..=6).zip(1..=5) {
        let bound = model.transform_point3(Vec3::new(0., up as f32, 0.));
        assert!(near(at(&motion.rest[joint]), bound), "{}", names[joint]);
    }
    // And the last joint rests unturned, though the nodes hold it turned, as the motion
    // has it throughout.
    let along = |matrix: &Mat4| matrix.transform_vector3(Vec3::X);
    assert!(near(
        along(&motion.rest[6]),
        model.transform_vector3(Vec3::X)
    ));
    let posed = model.transform_vector3(turned * Vec3::X);
    assert!(near(along(&motion.frames[0][6]), posed));
    assert!(!near(along(&motion.rest[6]), posed));
}
