use super::*;

fn value(text: &str, state: &State) -> f32 {
    let nothing = |_: &str| None;
    let expression = Expr::parse(text, &nothing).unwrap_or_else(|error| panic!("{text}: {error}"));
    expression.eval(
        state,
        &Pose {
            parts: &[],
            nodes: &[],
        },
    )
}

/// The arithmetic, the comparisons and the functions a pack's animations are written in.
#[test]
fn expressions_are_worked_out_as_optifine_works_them_out() {
    let state = State {
        limb_swing: 2.,
        limb_speed: 0.5,
        age: 10.,
        time: 40.,
        head_yaw: 30.,
        head_pitch: -20.,
        is_child: true,
        ..State::default()
    };
    for (text, expected) in [
        ("1 + 2 * 3", 7.),
        ("(1 + 2) * 3", 9.),
        ("-2 * -3", 6.),
        ("10 / 4 - 1", 1.5),
        ("7 % 4", 3.),
        ("2 < 3", 1.),
        ("2 >= 3", 0.),
        ("1 == 1 && 2 != 2", 0.),
        ("0 || !0", 1.),
        ("torad(180)", std::f32::consts::PI),
        ("todeg(pi)", 180.),
        ("if(is_child, torad(100), torad(55))", 100_f32.to_radians()),
        ("if(0, 1, 0, 2, 3)", 3.),
        ("if(0, 1, 1, 2, 3)", 2.),
        ("clamp(5, 0, 2) + min(4, 1, 3) + max(1, 6)", 9.),
        ("-head_yaw* 0.015", -0.45),
        (
            "head_pitch* 0.02+if(limb_speed<1, torad(18), 0)",
            -0.4 + 18_f32.to_radians(),
        ),
        ("sin(limb_swing)*limb_speed", 2_f32.sin() * 0.5),
        (
            "-sin(age) * 0.15 + sin(time*0.5)/10",
            -(10_f32.sin()) * 0.15 + 20_f32.sin() / 10.,
        ),
        (
            "abs(-2) + floor(1.7) + ceil(1.2) + round(2.5) + frac(1.25)",
            8.25,
        ),
        ("a_part_there_is_not.rx + 1", 1.),
        ("0", 0.),
    ] {
        let got = value(text, &state);
        assert!(
            (got - expected).abs() < 1e-5,
            "{text}: {got}, not {expected}"
        );
    }
    // The same seed gives the same number, between 0 and 1, and another seed another.
    let (a, b) = (value("random(3)", &state), value("random(4)", &state));
    assert_eq!(a, value("random(3)", &state));
    assert!((0. ..1.).contains(&a) && (0. ..1.).contains(&b) && a != b);
    // What is no expression is refused, not guessed at.
    let nothing = |_: &str| None;
    for text in ["1 +", "(1", "sin(1", "nonsense(1)", "1 2", "1..2", "#"] {
        assert!(Expr::parse(text, &nothing).is_err(), "{text}");
    }
    let deep = format!("{}1{}", "(".repeat(200), ")".repeat(200));
    assert!(Expr::parse(&deep, &nothing).is_err());
}

/// A model made for this test, laid out as Blockbench writes one: a body whose own node
/// carries a turned submodel with a box, and under that a tail with a mirrored box; and a
/// head with a box of its own.
const MODEL: &str = r#"{
    "textureSize": [128, 32],
    "models": [
        {
            "part": "body", "id": "body", "invertAxis": "xy", "translate": [0, -10, -2],
            "submodels": [{
                "id": "body_rotation", "invertAxis": "xy", "translate": [0, 10, 2],
                "rotate": [-90, 0, 0],
                "boxes": [{"coordinates": [-3, -7, -3, 6, 9, 6], "textureOffset": [18, 14]}],
                "submodels": [{
                    "id": "wag", "invertAxis": "xy", "translate": [1, 2, 3],
                    "rotate": [10, 20, 30], "mirrorTexture": "u",
                    "boxes": [{"coordinates": [0, 0, 0, 2, 8, 2], "textureOffset": [9, 18],
                               "sizeAdd": 0.25}]
                }]
            }],
            "animations": [{
                "body_rotation.rx": 0,
                "wag.rz": "sin(limb_swing)*limb_speed + if(body.rx<1, torad(60), 0)",
                "wag.tz": "torad(-200)",
                "wag.sx": "if(is_child, 2, 1)",
                "nothing_of_that_name.rx": "1",
                "wag.ry": "this is ( not an expression"
            }]
        },
        {
            "part": "head", "id": "head", "invertAxis": "xy", "translate": [-1, -10.5, 7],
            "boxes": [{"coordinates": [-2, 7.5, -9, 6, 6, 4], "textureOffset": [0, 0]}]
        },
        {"part": "a_part_wolves_have_not", "id": "x", "boxes": []}
    ]
}"#;

#[test]
fn a_model_is_read_into_minecrafts_coordinates() {
    let jem = Jem::parse(MODEL, &["head", "body"]).unwrap();
    assert_eq!(jem.texture_size, [128., 32.]);
    let ids: Vec<&str> = jem.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids, ["body", "body_rotation", "wag", "head"]);
    let [body, turned, wag, head] = &jem.nodes[..] else {
        panic!("four nodes");
    };
    // A part's own node is on the entity's part, by its name; the rest hang from it.
    assert_eq!((body.part, body.parent), (Some(1), None));
    assert_eq!((turned.part, turned.parent), (None, Some(0)));
    assert_eq!((wag.part, wag.parent), (None, Some(1)));
    assert_eq!((head.part, head.parent), (Some(0), None));
    // X and Y are the other way round: a place has both negated, and a turn its X and Y
    // angles, which is a body turned as ModelWolf turns one, by a quarter turn about X.
    assert_eq!(body.rest.t, [0., 10., -2.]);
    assert_eq!(turned.rest.t, [0., -10., 2.]);
    assert!((turned.rest.r[0] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert_eq!(wag.rest.t, [-1., -2., 3.]);
    for (got, degrees) in wag.rest.r.into_iter().zip([-10_f32, -20., 30.]) {
        assert!((got - degrees.to_radians()).abs() < 1e-6);
    }
    // A box's corner is its far one turned about; its size and its place on the texture are
    // its own.
    let cube = turned.cubes[0];
    assert_eq!((cube.min, cube.size), ([-3., -2., -3.], [6., 9., 6.]));
    assert_eq!(
        (cube.uv, cube.inflate, cube.mirror),
        ([18., 14.], 0., false)
    );
    let cube = wag.cubes[0];
    assert_eq!((cube.min, cube.size), ([-2., -8., 0.], [2., 8., 2.]));
    assert_eq!((cube.inflate, cube.mirror), (0.25, true));
    assert_eq!(head.cubes[0].min, [-4., -13.5, -9.]);
    // ModelBox's layout: the sides to either side of the front, the top and the underside
    // over it, and the back last; the underside is read from its far row up.
    assert_eq!(
        head.cubes[0].faces(),
        [
            [10., 4., 4., 6.],
            [0., 4., 4., 6.],
            [4., 0., 6., 4.],
            [10., 4., 6., -4.],
            [4., 4., 6., 6.],
            [14., 4., 6., 6.],
        ]
    );
}

/// The animations are worked out against the entity's parts as its own model posed them: a
/// name is one of those before it is a node's, and what cannot be read or names nothing is
/// left out.
#[test]
fn animations_move_the_nodes_they_name() {
    let jem = Jem::parse(MODEL, &["head", "body"]).unwrap();
    assert_eq!(jem.animations.len(), 4);
    let animate = |state: State, body_turn: f32| {
        let mut parts = [Transform::default(); 2];
        parts[1].r[0] = body_turn;
        let mut nodes: Vec<Transform> = jem.nodes.iter().map(|node| node.rest).collect();
        jem.animate(&jem.animations, &state, &mut parts, &mut nodes);
        (parts, nodes)
    };
    let walking = State {
        limb_swing: 1.,
        limb_speed: 0.5,
        ..State::default()
    };
    // Standing: the body is turned a quarter turn, as a wolf's is.
    let (parts, nodes) = animate(walking, std::f32::consts::FRAC_PI_2);
    assert_eq!(nodes[1].r[0], 0., "the submodel's own turn is taken off");
    assert!((nodes[2].r[2] - 1_f32.sin() * 0.5).abs() < 1e-6);
    assert!((nodes[2].t[2] - (-200_f32).to_radians()).abs() < 1e-6);
    assert_eq!(nodes[2].s, [1.; 3]);
    // What no animation names is as it was.
    assert_eq!(nodes[2].t[..2], [-1., -2.]);
    assert_eq!((nodes[0], nodes[3]), (jem.nodes[0].rest, jem.nodes[3].rest));
    assert_eq!(parts[1].r[0], std::f32::consts::FRAC_PI_2);
    // Sitting, the body is turned less than a radian: the pack's own test for it. Young.
    let young = State {
        is_child: true,
        ..State::default()
    };
    let (_, nodes) = animate(young, std::f32::consts::FRAC_PI_4);
    assert!((nodes[2].r[2] - 60_f32.to_radians()).abs() < 1e-6);
    assert_eq!(nodes[2].s, [2., 1., 1.]);
}

#[test]
fn what_is_no_model_is_refused() {
    for text in [
        "",
        "[]",
        "{}",
        r#"{"textureSize": [64, 32]}"#,
        r#"{"textureSize": [0, 32], "models": []}"#,
        r#"{"textureSize": "wide", "models": []}"#,
    ] {
        assert!(Jem::parse(text, &["head"]).is_err(), "{text}");
    }
    // A model with none of the entity's parts is read, and has nothing in it.
    let empty = Jem::parse(r#"{"textureSize": [64, 32], "models": []}"#, &["head"]).unwrap();
    assert!(empty.nodes.is_empty() && empty.animations.is_empty());
    // Submodels without end are not followed.
    let mut nested = String::from(r#"{"id": "leaf"}"#);
    for _ in 0..100 {
        nested = format!(r#"{{"id": "n", "submodels": [{nested}]}}"#);
    }
    let deep = format!(
        r#"{{"textureSize": [64, 32], "models": [{{"part": "head", "submodels": [{nested}]}}]}}"#
    );
    assert!(Jem::parse(&deep, &["head"]).is_err());
}
