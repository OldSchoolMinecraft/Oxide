use super::*;

/// A node as the file has it: `wide` is whether sizes are 64 bits (version 7500 on).
fn node(
    wide: bool,
    name: &str,
    properties: &[Vec<u8>],
    children: &[Vec<u8>],
    at: usize,
) -> Vec<u8> {
    let header = if wide { 24 } else { 12 } + 1 + name.len();
    let property_bytes: usize = properties.iter().map(Vec::len).sum();
    // Children sit after the properties; their own offsets count from the file's start.
    let mut body: Vec<u8> = Vec::new();
    for property in properties {
        body.extend(property);
    }
    let mut offset = at + header + property_bytes;
    let mut kids = Vec::new();
    for child in children {
        // A child was built for offset 0: its end is patched to where it lands.
        let mut child = child.clone();
        patch(&mut child, wide, offset);
        offset += child.len();
        kids.extend(child);
    }
    if !children.is_empty() {
        kids.extend(vec![0; if wide { 25 } else { 13 }]);
    }
    let end = at + header + property_bytes + kids.len();
    let mut out = Vec::new();
    for value in [end, properties.len(), property_bytes] {
        if wide {
            out.extend((value as u64).to_le_bytes());
        } else {
            out.extend((value as u32).to_le_bytes());
        }
    }
    out.push(name.len() as u8);
    out.extend(name.as_bytes());
    out.extend(body);
    out.extend(kids);
    out
}

/// Moves a node built at offset 0, and every node inside it, to `at`.
fn patch(bytes: &mut [u8], wide: bool, at: usize) {
    let size = if wide { 8 } else { 4 };
    let read = |bytes: &[u8], from: usize| -> usize {
        if wide {
            u64::from_le_bytes(bytes[from..from + 8].try_into().unwrap()) as usize
        } else {
            u32::from_le_bytes(bytes[from..from + 4].try_into().unwrap()) as usize
        }
    };
    let mut cursor = 0;
    // Each record: its end, then its properties, then its children up to that end.
    fn walk(
        bytes: &mut [u8],
        cursor: &mut usize,
        wide: bool,
        size: usize,
        shift: usize,
        read: &dyn Fn(&[u8], usize) -> usize,
    ) {
        while *cursor < bytes.len() {
            let end = read(bytes, *cursor);
            if end == 0 {
                *cursor += size * 3 + 1;
                return;
            }
            let moved = end + shift;
            if wide {
                bytes[*cursor..*cursor + 8].copy_from_slice(&(moved as u64).to_le_bytes());
            } else {
                bytes[*cursor..*cursor + 4].copy_from_slice(&(moved as u32).to_le_bytes());
            }
            let property_bytes = read(bytes, *cursor + size * 2);
            let name = bytes[*cursor + size * 3] as usize;
            *cursor += size * 3 + 1 + name + property_bytes;
            if *cursor < end {
                walk(bytes, cursor, wide, size, shift, read);
            }
            *cursor = end;
        }
    }
    walk(bytes, &mut cursor, wide, size, at, &read);
}

fn long(value: i64) -> Vec<u8> {
    let mut out = vec![b'L'];
    out.extend(value.to_le_bytes());
    out
}

fn int(value: i32) -> Vec<u8> {
    let mut out = vec![b'I'];
    out.extend(value.to_le_bytes());
    out
}

fn double(value: f64) -> Vec<u8> {
    let mut out = vec![b'D'];
    out.extend(value.to_le_bytes());
    out
}

fn text(value: &str) -> Vec<u8> {
    let mut out = vec![b'S'];
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(value.as_bytes());
    out
}

/// An array of `kind` (`l` for 64 bit integers, `f` for floats), deflated or not.
fn array(kind: u8, values: &[f64], deflate: bool) -> Vec<u8> {
    let mut raw = Vec::new();
    for value in values {
        match kind {
            b'l' => raw.extend((*value as i64).to_le_bytes()),
            b'f' => raw.extend((*value as f32).to_le_bytes()),
            _ => raw.extend(value.to_le_bytes()),
        }
    }
    let stored = if deflate {
        use std::io::Write;
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&raw).unwrap();
        encoder.finish().unwrap()
    } else {
        raw
    };
    let mut out = vec![kind];
    out.extend((values.len() as u32).to_le_bytes());
    out.extend(u32::from(deflate).to_le_bytes());
    out.extend((stored.len() as u32).to_le_bytes());
    out.extend(stored);
    out
}

/// A `Properties70` entry of three numbers.
fn vector(wide: bool, name: &str, [x, y, z]: [f64; 3]) -> Vec<u8> {
    node(
        wide,
        "P",
        &[
            text(name),
            text(name),
            text(""),
            text("A"),
            double(x),
            double(y),
            double(z),
        ],
        &[],
        0,
    )
}

fn model(wide: bool, id: i64, name: &str, translation: [f64; 3]) -> Vec<u8> {
    let properties = node(
        wide,
        "Properties70",
        &[],
        &[vector(wide, "Lcl Translation", translation)],
        0,
    );
    node(
        wide,
        "Model",
        &[
            long(id),
            text(&format!("{name}\0\x01Model")),
            text("LimbNode"),
        ],
        &[properties],
        0,
    )
}

fn connection(wide: bool, kind: &str, child: i64, parent: i64, property: Option<&str>) -> Vec<u8> {
    let mut properties = vec![text(kind), long(child), long(parent)];
    if let Some(property) = property {
        properties.push(text(property));
    }
    node(wide, "C", &properties, &[], 0)
}

/// Two bones, the second two units up the first, which stands one unit up and turns a
/// quarter about Z over one second. The skin says the second rests somewhere of its own.
pub(crate) fn two_bones(version: u32, deflate: bool) -> Vec<u8> {
    two_bones_turning(version, deflate, [0., 90.])
}

/// `two_bones` with the two values the turn's curve has.
fn two_bones_turning(version: u32, deflate: bool, turn: [f64; 2]) -> Vec<u8> {
    let wide = version >= 7500;
    let settings = node(
        wide,
        "GlobalSettings",
        &[],
        &[node(
            wide,
            "Properties70",
            &[],
            &[node(
                wide,
                "P",
                &[
                    text("UpAxis"),
                    text("int"),
                    text("Integer"),
                    text(""),
                    int(1),
                ],
                &[],
                0,
            )],
            0,
        )],
        0,
    );
    let curve = node(
        wide,
        "AnimationCurve",
        &[long(11), text("\0\x01AnimCurve"), text("")],
        &[
            node(
                wide,
                "KeyTime",
                &[array(b'l', &[0., TIME], deflate)],
                &[],
                0,
            ),
            node(
                wide,
                "KeyValueFloat",
                &[array(b'f', &turn, deflate)],
                &[],
                0,
            ),
        ],
        0,
    );
    let mut link = [0.; 16];
    link[0] = 1.;
    link[5] = 1.;
    link[10] = 1.;
    link[15] = 1.;
    link[12..15].copy_from_slice(&[7., 8., 9.]);
    let cluster = node(
        wide,
        "Deformer",
        &[long(20), text("\0\x01SubDeformer"), text("Cluster")],
        &[node(
            wide,
            "TransformLink",
            &[array(b'd', &link, deflate)],
            &[],
            0,
        )],
        0,
    );
    let objects = node(
        wide,
        "Objects",
        &[],
        &[
            // The child is listed first: the reader puts parents before children.
            model(wide, 2, "tip", [0., 2., 0.]),
            model(wide, 1, "base", [0., 1., 0.]),
            node(
                wide,
                "Model",
                &[long(3), text("skin\0\x01Model"), text("Mesh")],
                &[],
                0,
            ),
            node(
                wide,
                "AnimationCurveNode",
                &[long(10), text("R\0\x01AnimCurveNode"), text("")],
                &[],
                0,
            ),
            curve,
            cluster,
        ],
        0,
    );
    let connections = node(
        wide,
        "Connections",
        &[],
        &[
            connection(wide, "OO", 2, 1, None),
            connection(wide, "OO", 3, 1, None),
            connection(wide, "OO", 2, 20, None),
            connection(wide, "OP", 11, 10, Some("d|Z")),
            connection(wide, "OP", 10, 1, Some("Lcl Rotation")),
        ],
        0,
    );
    let mut file = MAGIC.to_vec();
    file.extend([0x1a, 0]);
    file.extend(version.to_le_bytes());
    for top in [settings, objects, connections] {
        let mut top = top;
        patch(&mut top, wide, file.len());
        file.extend(top);
    }
    file.extend(vec![0; if wide { 25 } else { 13 }]);
    file
}

#[test]
fn a_skeleton_and_its_curves_are_read() {
    for (version, deflate) in [(7400, false), (7700, true)] {
        let motion = read(&two_bones(version, deflate), 20.).unwrap();
        assert_eq!(motion.up, Vec3::Y);
        // The mesh is no joint, and the parent comes first whatever the file's order.
        let names: Vec<&str> = motion
            .joints
            .iter()
            .map(|joint| joint.name.as_str())
            .collect();
        assert_eq!(names, ["base", "tip"], "version {version}");
        assert_eq!(motion.joints[1].parent, Some(0));
        // One second at twenty a second, both ends counted.
        assert_eq!(motion.frames.len(), 21);
        let place = |matrix: &Mat4| matrix.w_axis.truncate();
        // The base rests where its own values put it; the tip where the skin was bound.
        assert_eq!(place(&motion.rest[0]), Vec3::new(0., 1., 0.));
        assert_eq!(place(&motion.rest[1]), Vec3::new(7., 8., 9.));
        // At the start the tip is two above the base; after the quarter turn about Z, two
        // to its -X; halfway, halfway round.
        let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-4;
        assert!(near(place(&motion.frames[0][1]), Vec3::new(0., 3., 0.)));
        assert!(near(place(&motion.frames[20][1]), Vec3::new(-2., 1., 0.)));
        let half = 2. * std::f32::consts::FRAC_1_SQRT_2;
        assert!(near(
            place(&motion.frames[10][1]),
            Vec3::new(-half, 1. + half, 0.)
        ));
        assert!(near(place(&motion.frames[20][0]), Vec3::new(0., 1., 0.)));
    }
}

#[test]
fn files_that_are_not_fbx_animations_are_refused() {
    let file = two_bones(7700, true);
    assert!(is_fbx(&file) && !is_text_fbx(&file));
    for (bytes, reason) in [
        (b"hello".to_vec(), "not a binary FBX"),
        (file[..40].to_vec(), "ends early"),
        (file[..file.len() / 2].to_vec(), "ends early"),
    ] {
        let error = format!("{:#}", read(&bytes, 20.).unwrap_err());
        assert!(
            error.contains(reason) || error.contains("runs past") || error.contains("no objects"),
            "{error}"
        );
    }
    // A file cut anywhere is an error, never a panic.
    for cut in (27..file.len()).step_by(7) {
        let _ = read(&file[..cut], 20.);
    }
    // The text form is told apart, and named for what it is.
    let text = b"; FBX 7.4.0 project file\nFBXHeaderExtension:  {\n}\n";
    assert!(is_text_fbx(text) && !is_fbx(text));
    let error = format!("{:#}", crate::emote::import("x", "X", text).unwrap_err());
    assert!(error.contains("text form"), "{error}");
    let error = format!(
        "{:#}",
        crate::emote::import("x", "X", &[0xff, 0xfe, 0]).unwrap_err()
    );
    assert!(error.contains("neither a binary FBX"), "{error}");
    // Two bones are a skeleton the player has no use for: the reason says what is missing.
    let error = format!("{:#}", crate::emote::import("x", "X", &file).unwrap_err());
    assert!(
        error.contains("FBX file") && error.contains("arm"),
        "{error}"
    );
}

#[test]
fn an_export_that_lost_its_motion_says_so() {
    // Blockbench has written files whose keys are all NaN: the motion is not in the file,
    // whatever the skeleton.
    let file = two_bones_turning(7300, true, [f64::NAN, f64::NAN]);
    let error = format!("{:#}", read(&file, 20.).unwrap_err());
    assert!(
        error.contains("lost when the file was exported") && error.contains("1 of its 1 curves"),
        "{error}"
    );
}
