//! Release 1.0's own ItemRenderer, RenderPlayer, ModelBiped and EntityPlayerSP, run without
//! OpenGL, against ours: `data/late-item-use.json`.
use super::*;
use serde_json::Value;

fn oracle() -> Value {
    serde_json::from_str(include_str!("../../../../../data/late-item-use.json")).expect("JSON")
}

fn number(value: &Value) -> f32 {
    value.as_f64().expect("a number") as f32
}

fn action(case: &Value) -> Option<UseAction> {
    match case["use"].as_str().expect("an action") {
        "eat" => Some(UseAction::Eat),
        "block" => Some(UseAction::Block),
        "bow" => Some(UseAction::Bow),
        _ => None,
    }
}

fn shown(action: UseAction, id: u16, ticks: i32, partial: f32) -> Shown {
    Shown {
        item: ItemUse {
            action,
            id,
            slot: 0,
            ticks,
        },
        partial,
    }
}

fn stack(id: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    }
}

fn close(ours: Mat4, java: &Value, case: &Value) {
    for (ours, java) in ours
        .to_cols_array()
        .into_iter()
        .zip(java.as_array().expect("16"))
    {
        assert!(
            (ours - number(java)).abs() < 2e-4,
            "{case}: {ours} for {java}"
        );
    }
}

#[test]
fn late_first_person_use_matches_java() {
    let oracle = oracle();
    let cases = oracle["first"].as_array().expect("cases");
    assert!(cases.len() > 200);
    for case in cases {
        let id = case["item"].as_u64().expect("an id") as u16;
        let ticks = case["ticks"].as_i64().expect("ticks") as i32;
        let using = shown(
            action(case).expect("in use"),
            id,
            ticks,
            number(&case["partial"]),
        );
        let ours = crate::first_person::held_using(Some(using), id, number(&case["swing"]), 1.);
        close(ours, &case["matrix"], case);
    }
    // Nothing in use: the hand as it always was.
    assert_ne!(
        crate::first_person::held_using(None, 267, 0., 1.),
        crate::first_person::held_using(Some(shown(UseAction::Block, 267, 5, 0.)), 267, 0., 1.)
    );
}

#[test]
fn late_bow_pictures_match_java() {
    for (ticks, java) in oracle()["icons"]
        .as_array()
        .expect("tiles")
        .iter()
        .enumerate()
    {
        let picture = shown(UseAction::Bow, 261, ticks as i32, 0.).picture(stack(261));
        let java = java.as_u64().expect("a tile") as u32;
        // 21 is the bow itself.
        let expected = (java != 21).then_some(u32::from(ITEM_PAGE) + java);
        assert_eq!(picture, expected, "{ticks} ticks");
    }
    assert_eq!(
        shown(UseAction::Block, 267, 20, 0.).picture(stack(267)),
        None
    );
}

#[test]
fn late_view_width_matches_java() {
    for case in oracle()["fov"].as_array().expect("cases") {
        let ticks = case[1].as_i64().expect("ticks") as i32;
        let sprinting = case[0].as_bool().expect("a sprint");
        let ours = view_width(sprinting, (ticks >= 0).then_some(ticks));
        assert!((ours - number(&case[2])).abs() < 1e-5, "{case}: {ours}");
    }
    // Half of the way there each tick, and in between on a frame between two.
    let mut width = ViewWidth::default();
    width.advance(0.05, 1.15);
    assert!((width.now() - 1.).abs() < 1e-6);
    width.advance(0.025, 1.15);
    assert!((width.now() - 1.0375).abs() < 1e-5);
    for _ in 0..40 {
        width.advance(0.05, 1.);
    }
    // At rest it is the player's own field of view to the bit.
    assert_eq!(width.now(), 1.);
}

#[test]
fn late_camera_widens_and_the_hands_view_does_not() {
    let mut camera = crate::camera::Camera::new(&crate::terrain::Terrain::empty());
    let mut player = crate::player::Player::new(glam::DVec3::ZERO);
    camera.set_player_effects(&player, true);
    assert_eq!(camera.fov_degrees(), 70.);
    for _ in 0..40 {
        player.view_width.advance(0.05, view_width(true, None));
    }
    camera.set_player_effects(&player, true);
    assert!((camera.fov_degrees() - 80.5).abs() < 1e-3);
    assert_eq!(camera.hand_fov_degrees(), 70.);
}
