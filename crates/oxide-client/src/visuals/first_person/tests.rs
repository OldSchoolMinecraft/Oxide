use super::*;

#[test]
fn slim_arm_is_three_pixels() {
    let hand = FirstPerson::default();
    let slim = hand.build_with_model(true, false, [[16; 2]; 2]);
    let classic = hand.build();
    assert!(slim.vertices.iter().any(|v| (v.tile >> 17) & 63 == 3));
    assert!(classic.vertices.iter().all(|v| (v.tile >> 17) & 63 == 4));
    assert!(
        slim.vertices
            .iter()
            .zip(&classic.vertices)
            .any(|(slim, classic)| slim.position != classic.position)
    );
}
#[test]
fn a_modern_skins_arm_wears_its_sleeve() {
    let hand = FirstPerson::default();
    let bare = hand.build();
    for slim in [false, true] {
        let arm = hand.build_with_model(slim, false, [[16; 2]; 2]);
        let worn = hand.build_with_model(slim, true, [[16; 2]; 2]);
        // The arm as it was, then the sleeve's six faces after it.
        assert_eq!(worn.vertices.len(), 48);
        assert_eq!(worn.indices.len(), 72);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&worn.vertices[..24]),
            bytemuck::cast_slice::<_, u8>(&arm.vertices)
        );
        // Every face of the sleeve is the arm's own, sixteen rows down the skin: the second
        // layer's right sleeve, where the local player's skin is drawn from.
        let rows = |tile: u32| (tile >> 11) & 63;
        for (under, over) in arm.vertices.iter().zip(&worn.vertices[24..]) {
            assert_eq!(over.mode, 3.);
            assert_eq!(rows(over.tile), rows(under.tile) + 16);
            assert_eq!(over.tile & !(63 << 11), under.tile & !(63 << 11));
            assert_eq!(over.uv, under.uv);
            assert!((over.shade - under.shade).abs() < 1e-5);
        }
        // It stands a quarter of a pixel off the arm all round.
        let middle = |mesh: &[Vertex]| {
            mesh.iter()
                .map(|v| Vec3::from_array(v.position))
                .sum::<Vec3>()
                / mesh.len() as f32
        };
        let (centre, over) = (middle(&arm.vertices), &worn.vertices[24..]);
        assert!((middle(over) - centre).length() < 1e-5);
        let reach = |mesh: &[Vertex]| {
            mesh.iter()
                .map(|v| (Vec3::from_array(v.position) - centre).length())
                .fold(0., f32::max)
        };
        assert!(reach(over) > reach(&arm.vertices) + 0.2 / 16.);
    }
    // A skin of one layer, and whatever is held, have none.
    assert_eq!(bare.vertices.len(), 24);
    let mut holding = FirstPerson::default();
    let stack = Some(ItemStack {
        id: 257,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    });
    for _ in 0..10 {
        holding.advance(0.05, Vec3::ZERO, false, stack);
    }
    assert!(
        holding
            .build_with_model(false, true, [[16; 2]; 2])
            .vertices
            .iter()
            .all(|v| v.mode == 6.)
    );
}
#[test]
fn hand_transforms_match_java() {
    let oracle: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-hand.json")).unwrap();
    for case in oracle["matrices"].as_array().unwrap() {
        let progress = case["progress"].as_f64().unwrap() as f32;
        let equip = case["equip"].as_f64().unwrap() as f32;
        let id = case["item"].as_u64().unwrap() as u16;
        let actual = if id == 0 {
            arm_transform(progress, equip)
        } else {
            held_transform(progress, equip)
                * if crate::equipment::rotates_in_first_person(id) {
                    Mat4::from_rotation_y(std::f32::consts::PI)
                } else {
                    Mat4::IDENTITY
                }
        };
        for (actual, expected) in actual
            .to_cols_array()
            .into_iter()
            .zip(case["matrix"].as_array().unwrap())
        {
            assert!(
                (actual - expected.as_f64().unwrap() as f32).abs() < 0.00001,
                "{case}: {actual} != {expected}"
            );
        }
    }
}
#[test]
fn equip_ticks_match_java() {
    let oracle: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-hand.json")).unwrap();
    let mut hand = FirstPerson::default();
    let mut scenario = "";
    for case in oracle["equip_ticks"].as_array().unwrap() {
        let next = case["scenario"].as_str().unwrap();
        if next != scenario {
            hand = FirstPerson::default();
            if next != "initial" {
                hand.equipped = Some(ItemStack {
                    id: if next == "tool_wear" { 278 } else { 1 },
                    count: 16,
                    damage: 0,
                    enchants: Default::default(),
                });
                hand.equip = 1.;
                hand.previous_equip = 1.;
                hand.render_slot = Some(0);
            }
            if next == "placement" {
                hand.placement_consumed();
            }
            scenario = next;
        }
        let held = Some(ItemStack {
            id: case["held"].as_i64().unwrap() as _,
            count: 16,
            damage: case["damage"].as_i64().unwrap() as _,
            enchants: Default::default(),
        });
        hand.advance(0.05, Vec3::ZERO, false, held);
        assert_eq!(
            hand.equipped.map_or(0, |s| s.id),
            case["visible"].as_i64().unwrap() as u16,
            "{case}"
        );
        assert!(
            (hand.equip - case["current"].as_f64().unwrap() as f32).abs() < 1e-6,
            "{case}"
        );
        assert!(
            (hand.previous_equip - case["previous"].as_f64().unwrap() as f32).abs() < 1e-6,
            "{case}"
        );
    }
}
#[test]
fn identical_stacks_lower_late() {
    let dirt = Some(ItemStack {
        id: 3,
        count: 64,
        damage: 0,
        enchants: Default::default(),
    });
    let mut hand = FirstPerson::default();
    for _ in 0..5 {
        hand.advance(0.05, Vec3::ZERO, false, dirt);
    }
    hand.select_slot(1);
    let equip: Vec<_> = (0..7)
        .map(|_| {
            hand.advance(0.05, Vec3::ZERO, false, dirt);
            (hand.equip * 10.).round() as i32
        })
        .collect();
    assert_eq!(equip, [10, 6, 2, 0, 4, 8, 10]);
}
#[test]
fn click_cadence_ignores_frame_rate() {
    for fps in [30, 60, 144] {
        let mut hand = FirstPerson::default();
        assert!(hand.left_click(false));
        hand.attack();
        hand.set_attack_input(true, false);
        let mut repeats = 0;
        for _ in 0..fps {
            repeats += u32::from(hand.advance(1. / fps as f32, Vec3::ZERO, false, None));
        }
        assert_eq!(repeats, 4, "{fps} FPS");
    }
}
#[test]
fn swing_restarts_match_java() {
    let mut hand = FirstPerson::default();
    let mut scenario = "";
    let mut tick = 0;
    for line in include_str!("../../../../../data/vanilla-swing.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        if scenario != c[0] {
            hand = FirstPerson::default();
            assert!(hand.attack());
            scenario = c[0];
            tick = 0;
        }
        let next: u32 = c[1].parse().unwrap();
        if next != tick {
            hand.tick_accumulator = 0.;
            if (scenario == "restart" && next == 4)
                || (scenario == "held" && (next == 6 || next == 11))
            {
                assert!(hand.attack());
            }
            hand.advance(0.05, Vec3::ZERO, false, None);
            tick = next;
        }
        hand.tick_accumulator = c[6].parse::<f64>().unwrap() * 0.05;
        let expected: f32 = c[7].parse().unwrap();
        assert!((hand.swing_progress() - expected).abs() < 1e-7, "{line}");
    }
}
#[test]
fn rapid_clicks_restart_during_first_half() {
    let mut samples = Vec::new();
    for fps in [30, 60, 144] {
        let mut hand = FirstPerson::default();
        assert!(hand.attack());
        let mut elapsed = 0.;
        let mut event = 0;
        for frame in 1..=fps / 2 {
            let end = f64::from(frame) / f64::from(fps);
            for time in [0.075, 0.125, 0.175].into_iter().skip(event) {
                if time > end {
                    break;
                }
                hand.advance((time - elapsed) as f32, Vec3::ZERO, false, None);
                assert!(hand.attack());
                elapsed = time;
                event += 1;
            }
            hand.advance((end - elapsed) as f32, Vec3::ZERO, false, None);
            elapsed = end;
        }
        samples.push(hand.swing_progress());
    }
    assert!(
        (samples[0] - samples[1]).abs() < 1e-6 && (samples[0] - samples[2]).abs() < 1e-6,
        "{samples:?}"
    );
}
#[test]
fn idle_hand_is_still() {
    let mut hand = FirstPerson::default();
    hand.advance(0.25, Vec3::ZERO, false, None);
    let idle = hand.build();
    for i in 0..60 {
        hand.advance(1. / 60., Vec3::X * i as f32, true, None);
    }
    let later = hand.build();
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&idle.vertices),
        bytemuck::cast_slice::<_, u8>(&later.vertices)
    );
}
#[test]
fn swing_takes_eight_ticks() {
    let mut hand = FirstPerson::default();
    let idle = hand.build();
    assert!(hand.attack());
    for _ in 0..3 {
        hand.advance(0.05, Vec3::ZERO, false, None);
    }
    let swing = hand.build();
    assert!(
        idle.vertices
            .iter()
            .zip(&swing.vertices)
            .any(|(a, b)| a.position != b.position)
    );
    for _ in 0..7 {
        hand.advance(0.05, Vec3::ZERO, false, None);
    }
    assert_eq!(hand.swing.sample(0.), 0.);
    assert!(
        hand.build()
            .vertices
            .iter()
            .all(|v| v.position.iter().all(|n| n.is_finite()))
    );
    assert_eq!(idle.indices.len(), 36);
}

#[test]
fn hand_ignores_frame_rate() {
    fn simulate(rate: usize) -> FirstPerson {
        let mut hand = FirstPerson::default();
        hand.advance(0., Vec3::ZERO, true, None);
        hand.attack();
        for frame in 1..=rate / 5 {
            hand.advance(
                1. / rate as f32,
                Vec3::new(frame as f32 / rate as f32 * 4., 0., 0.),
                true,
                None,
            );
        }
        hand
    }
    let a = simulate(20).build();
    let b = simulate(60).build();
    for (a, b) in a.vertices.iter().zip(&b.vertices) {
        assert!(Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) < 0.0001);
    }
    let mut hand = FirstPerson::default();
    let stack = Some(ItemStack {
        id: 257,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    });
    for _ in 0..10 {
        hand.advance(0.05, Vec3::ZERO, false, stack);
    }
    assert_eq!(hand.equipped, stack);
    assert_eq!(hand.equip, 1.);
    assert!(hand.build().vertices.iter().all(|v| v.mode == 6.));
    for _ in 0..10 {
        hand.advance(0.05, Vec3::ZERO, false, None);
    }
    assert!(hand.equipped.is_none());
    assert!(hand.build().vertices.iter().all(|v| v.mode == 3.));
}
