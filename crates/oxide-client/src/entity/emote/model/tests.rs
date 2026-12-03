use super::*;

/// A PNG of one colour, `width` by `height`, with a white texel at its top left.
pub(crate) fn png(width: u32, height: u32, colour: [u8; 4]) -> Vec<u8> {
    let mut image = image::RgbaImage::from_pixel(width, height, image::Rgba(colour));
    image.put_pixel(0, 0, image::Rgba([255; 4]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

fn texture() -> Arc<Texture> {
    Texture::from_png(&png(32, 16, [10, 20, 30, 255])).unwrap()
}

/// A guitar made over a player template: the template's own right arm is still in the file,
/// with the neck in the same group, and a strap whose parent is a bone the file leaves out.
const GUITAR: &str = r#"{
    "format_version": "1.12.0",
    "minecraft:geometry": [{
        "description": {"identifier": "geometry.guitar", "texture_width": 32, "texture_height": 16},
        "bones": [
            {"name": "string", "parent": "body", "pivot": [1, 9, -3],
             "cubes": [{"origin": [1, 9, -3], "size": [0, 6, 1], "uv": {
                 "east": {"uv": [20, 0], "uv_size": [1, 6]},
                 "west": {"uv": [22, 6], "uv_size": [-1, -6]}
             }}]},
            {"name": "body", "pivot": [0, 10, -3], "rotation": [0, 0, 30], "mirror": true, "inflate": 0.5,
             "cubes": [
                 {"origin": [-3, 8, -4], "size": [6, 4, 2], "uv": [0, 0]},
                 {"origin": [-1, 12, -4], "size": [2, 8, 1], "uv": [0, 6], "mirror": false,
                  "inflate": 0, "pivot": [0, 12, -3.5], "rotation": [10, 0, 0]}
             ]},
            {"name": "rightArm", "pivot": [-5, 22, 0],
             "cubes": [
                 {"origin": [-8, 12, -2], "size": [4, 12, 4], "uv": [40, 16]},
                 {"origin": [-7, 11, -3], "size": [2, 2, 6], "uv": [16, 8]}
             ]},
            {"name": "strap", "parent": "Body", "pivot": [0, 24, 0],
             "cubes": [{"origin": [-4, 12, 2], "size": [8, 12, 1], "uv": [0, 0]}]},
            {"name": "pick", "parent": "rightItem", "pivot": [-6, 12, 0], "neverRender": true,
             "cubes": [{"origin": [-6, 11, 0], "size": [1, 1, 1], "uv": [0, 0]}]}
        ]
    }]
}"#;

fn guitar() -> Model {
    Model::parse(&serde_json::from_str(GUITAR).unwrap(), texture()).unwrap()
}

#[test]
fn geometry_is_read_into_java_model_coordinates() {
    let model = guitar();
    assert_eq!(model.uv_size, [32., 16.]);
    // Parents come before their children, whatever order the file has them in.
    let names: Vec<&str> = model.bones.iter().map(|bone| bone.name.as_str()).collect();
    assert_eq!(names, ["body", "rightArm", "strap", "pick", "string"]);
    let body = &model.bones[0];
    // "body" is the player's own bone here: it rides the chest.
    assert_eq!((body.parent, body.bound), (None, Some(Socket::Chest)));
    // The file counts up from the feet; a Java model counts down from 24 above them.
    assert_eq!(body.pivot, [0., 14., -3.]);
    assert_eq!(body.rotation, [0., 0., 30_f32.to_radians()]);
    let [sound_box, neck] = &body.cubes[..] else {
        panic!("{:?}", body.cubes);
    };
    // A cube's origin is its lowest corner in the file, which is its far corner in Y here.
    assert_eq!(sound_box.min, [-3., 12., -4.]);
    assert_eq!(sound_box.size, [6., 4., 2.]);
    assert_eq!(sound_box.uv, CubeUv::Box([0., 0.]));
    // A cube takes its bone's mirror and inflate unless it says otherwise, and turns about
    // its own middle unless it has a pivot.
    assert!(sound_box.mirror && sound_box.inflate == 0.5);
    assert_eq!(sound_box.pivot, [0., 14., -3.]);
    assert!(!neck.mirror && neck.inflate == 0.);
    assert_eq!(neck.pivot, [0., 12., -3.5]);
    assert_eq!(neck.rotation, [10_f32.to_radians(), 0., 0.]);
    let string = &model.bones[4];
    assert_eq!(string.parent, Some(0));
    // Faces are kept in the box's own order, +X first: east, then west with its flip.
    let CubeUv::Faces(faces) = string.cubes[0].uv else {
        panic!("{:?}", string.cubes[0].uv);
    };
    assert_eq!(faces[0], Some([20., 0., 1., 6.]));
    assert_eq!(faces[1], Some([22., 6., -1., -6.]));
    assert!(faces[2..].iter().all(Option::is_none));
}

#[test]
fn player_bones_bind_and_the_template_is_dropped() {
    let model = guitar();
    let arm = &model.bones[1];
    assert_eq!(arm.bound, Some(Socket::RightArm));
    // The arm box of the template the model was made over is the player's to draw: only the
    // cuff added to it is the model's.
    assert_eq!(arm.cubes.len(), 1);
    assert_eq!(arm.cubes[0].size, [2., 2., 6.]);
    // A parent the file leaves out still says where the bone rides, in any spelling.
    let strap = &model.bones[2];
    assert_eq!((strap.parent, strap.bound), (Some(0), None));
    let pick = &model.bones[3];
    assert_eq!(
        (pick.parent, pick.rides),
        (None, Some(Socket::RightForearm))
    );
    // A bone marked never to render keeps its place in the tree without its cubes.
    assert!(pick.cubes.is_empty());
    for (name, socket) in [
        ("leftItem", Socket::LeftForearm),
        ("left_forearm", Socket::LeftForearm),
        ("Head", Socket::Head),
        ("waist", Socket::Hips),
        ("RIGHT_LEG", Socket::RightLeg),
    ] {
        assert_eq!(Socket::named(name), Some(socket), "{name}");
    }
    assert_eq!(Socket::named("guitar"), None);
    for socket in Socket::ALL {
        assert_eq!(Socket::named(socket.name()), Some(socket));
    }
}

#[test]
fn legacy_geometry_loads_with_its_own_spellings() {
    let legacy = r#"{
        "format_version": "1.8.0",
        "geometry.cow.v1.8": {
            "texturewidth": 64, "textureheight": 32,
            "bones": [
                {"name": "trunk", "pivot": [0, 19, 2], "bind_pose_rotation": [90, 0, 0],
                 "cubes": [{"origin": [-6, 11, -5], "size": [12, 18, 10], "uv": [18, 4]}]}
            ]
        }
    }"#;
    let model = Model::parse(&serde_json::from_str(legacy).unwrap(), texture()).unwrap();
    assert_eq!(model.uv_size, [64., 32.]);
    let trunk = &model.bones[0];
    // ModelCow's body: pivot (0, 5, 2), turned half of pi about X.
    assert_eq!(trunk.pivot, [0., 5., 2.]);
    assert_eq!(trunk.rotation, [std::f32::consts::FRAC_PI_2, 0., 0.]);
    assert_eq!(trunk.cubes[0].min, [-6., -5., -5.]);
    // The model turns and grows about the middle of its cubes.
    assert_eq!(model.center, [0., 4., 0.]);
}

#[test]
fn inline_geometry_reads_back_to_the_same_model() {
    let model = guitar();
    let written = model.geometry_json();
    let read = Model::parse(&written, model.texture.clone()).unwrap();
    assert_eq!(read.geometry_json(), written);
    assert_eq!(read.bones.len(), model.bones.len());
    for (a, b) in read.bones.iter().zip(&model.bones) {
        assert_eq!(
            (&a.name, a.parent, a.bound, a.rides, a.pivot),
            (&b.name, b.parent, b.bound, b.rides, b.pivot)
        );
        assert_eq!(a.cubes.len(), b.cubes.len());
        for (a, b) in a.cubes.iter().zip(&b.cubes) {
            assert_eq!(
                (a.min, a.size, a.inflate, a.mirror, a.uv),
                (b.min, b.size, b.inflate, b.mirror, b.uv)
            );
            assert!(
                a.rotation
                    .iter()
                    .zip(b.rotation)
                    .all(|(a, b)| (a - b).abs() < 1e-4)
            );
        }
    }
}

#[test]
fn bad_models_are_refused() {
    let with_bones = |bones: &str| -> String {
        format!(r#"{{"minecraft:geometry": [{{"description": {{}}, "bones": {bones}}}]}}"#)
    };
    let many_bones = format!(
        "[{}]",
        (0..=MAX_BONES)
            .map(|i| format!(r#"{{"name": "b{i}"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let cube = r#"{"origin": [0, 0, 0], "size": [1, 1, 1]}"#;
    let many_cubes = format!(
        r#"[{{"name": "a", "cubes": [{}]}}]"#,
        vec![cube; MAX_CUBES + 1].join(",")
    );
    for (text, reason) in [
        ("{}".to_owned(), "no minecraft:geometry"),
        (with_bones("[{}]"), "has no name"),
        (with_bones(&many_bones), "more than 128 bones"),
        (with_bones(&many_cubes), "more than 1024 cubes"),
        (with_bones(r#"[{"name": "a"}]"#), "no cubes of its own"),
        (
            with_bones(r#"[{"name": "a", "parent": "b"}, {"name": "b", "parent": "a"}]"#),
            "their own ancestors",
        ),
        (
            with_bones(r#"[{"name": "a", "cubes": [{"origin": [0, 0, 0]}]}]"#),
            "cube size is missing",
        ),
        (
            with_bones(r#"[{"name": "a", "cubes": [{"origin": [0, 0, 0], "size": [1, -1, 1]}]}]"#),
            "cube size is negative",
        ),
        (
            with_bones(r#"[{"name": "a", "pivot": [0, 1e9, 0], "cubes": []}]"#),
            "within 2048",
        ),
        (
            with_bones(r#"[{"name": "a", "cubes": [{"origin": [0, 0], "size": [1, 1, 1]}]}]"#),
            "must be 3 numbers",
        ),
        // Only the player's own boxes, left in from the template: nothing to draw.
        (
            with_bones(
                r#"[{"name": "head", "cubes": [{"origin": [-4, 24, -4], "size": [8, 8, 8]}]}]"#,
            ),
            "no cubes of its own",
        ),
    ] {
        let error = Model::parse(&serde_json::from_str(&text).unwrap(), texture()).unwrap_err();
        assert!(
            format!("{error:#}").contains(reason),
            "{error:#} lacks {reason}"
        );
    }
}

#[test]
fn textures_are_fitted_to_a_layer() {
    // A small texture is stretched, each axis on its own, so UVs keep their share of it.
    let small = Texture::from_png(&png(32, 16, [200, 0, 0, 255])).unwrap();
    assert_eq!(small.pixels.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
    assert_eq!(small.pixels.get_pixel(1, 3).0, [255; 4]);
    assert_eq!(small.pixels.get_pixel(2, 3).0, [200, 0, 0, 255]);
    assert_eq!(small.pixels.get_pixel(1, 4).0, [200, 0, 0, 255]);
    // It travels at its own size.
    let sent = Texture::from_base64(&small.base64()).unwrap();
    assert_eq!(*sent, *small);
    let carried = image::load_from_memory(&STANDARD.decode(small.base64()).unwrap()).unwrap();
    assert_eq!((carried.width(), carried.height()), (32, 16));
    // A large one is brought down to the layer, and travels at that size.
    let large = Texture::from_png(&png(256, 128, [0, 200, 0, 255])).unwrap();
    assert_eq!(large.pixels.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
    let carried = image::load_from_memory(&STANDARD.decode(large.base64()).unwrap()).unwrap();
    assert_eq!(
        (carried.width(), carried.height()),
        (TEXTURE_SIDE, TEXTURE_SIDE)
    );
    // The same picture is the same texture; another is not.
    assert_eq!(
        small.key,
        Texture::from_png(&png(32, 16, [200, 0, 0, 255]))
            .unwrap()
            .key
    );
    assert_ne!(small.key, large.key);
    for (bytes, reason) in [
        (b"not a png".to_vec(), "not a PNG"),
        (png(2048, 8, [0; 4]), "not a PNG"),
    ] {
        let error = Texture::from_png(&bytes).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    }
    assert!(Texture::from_base64("@@@").is_err());
}

#[test]
fn a_texture_keeps_its_layer_while_it_is_drawn() {
    // Other tests draw models too, so only this texture's own layer is checked.
    let colour = [91, 92, 93, 255];
    let mine = Texture::from_png(&png(8, 8, colour)).unwrap();
    let first = layers::layer(&mine).expect("a free layer");
    assert!(first >= layers::FIRST && first < layers::FIRST + layers::SLOTS as u32);
    // The renderer is handed it once.
    let uploads = layers::take_uploads();
    let sent: Vec<_> = uploads
        .iter()
        .filter(|(layer, _)| *layer == first)
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.get_pixel(10, 10).0, colour);
    assert_eq!(layers::layer(&mine), Some(first));
    assert!(
        !layers::take_uploads()
            .iter()
            .any(|(layer, _)| *layer == first)
    );
    // The same picture loaded again shares the layer.
    let again = Texture::from_png(&png(8, 8, colour)).unwrap();
    assert_eq!(layers::layer(&again), Some(first));
    // A new renderer is handed everything again.
    layers::renderer_replaced();
    assert!(
        layers::take_uploads()
            .iter()
            .any(|(layer, _)| *layer == first)
    );
}
