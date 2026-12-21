#[test]
fn hit_vehicle_rocks() {
    use super::*;
    let now = Instant::now();
    let mut entities = Entities::default();
    let at = (DVec3::ZERO, DVec3::ZERO);
    entities.mirror(1, Kind::Object { kind: 1 }, at, 0., now);
    let e = entities.tracked.get_mut(&1).unwrap();
    assert_eq!(e.rock_angle(now), 0.);
    e.rock = (10, 20, -1);
    let expected = -crate::lighting::java_sin(10.) * 10. * 20. / 10.;
    assert_eq!(e.rock_angle(now), expected);
    e.rock = (0, 10, 1);
    assert_eq!(e.rock_angle(now), 0.);
}
#[test]
fn late_local_mob_keeps_world_pose() {
    use super::*;
    let ticked = Instant::now();
    let mut entities = Entities::default();
    let at = (DVec3::ZERO, DVec3::new(0.2, 0., 0.));
    entities.mirror(1, Kind::Mob(54), at, 0., ticked);
    let pose = |death| LivingPose {
        yaw: (0., 0.),
        pitch: (0., 0.),
        body_yaw: (0., 0.),
        limb_phase: (1., 1.8),
        limb_amount: (0.6, 0.8),
        hurt: 5,
        death,
        flags: 0,
        health: 20,
        squish: (0., 0.),
        squid: [(0., 0.); 3],
        fuse: 0,
        wolf: (false, (0., 0.), false),
        powered: false,
        shown: Default::default(),
    };
    entities.pose(1, pose(None));
    // Drawn after the next tick was due but before the world ran it.
    let late = ticked + Duration::from_millis(70);
    entities.advance(late, &crate::terrain::Terrain::empty());
    let e = &entities.tracked[&1];
    assert_eq!(e.limb_pose(late), (1.8, 0.8));
    assert_eq!((e.position, e.hurt_ticks), (at.1, 5));
    // Its world drops the corpse after the last death tick; it bursts and goes.
    entities.pose(1, pose(Some(20)));
    entities.apply(Update::Remove(1), late).unwrap();
    entities.advance(late, &crate::terrain::Terrain::empty());
    assert!(!entities.tracked.contains_key(&1));
    assert_eq!(entities.death_bursts.len(), 1);
}
#[test]
fn riding_bones_match_java() -> anyhow::Result<()> {
    use super::*;
    use glam::{Quat, Vec3};
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-poses.json"))?;
    let now = Instant::now();
    for sample in data["riding_bones"].as_array().unwrap() {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Rider".into()),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 35_f32.to_radians(),
                metadata: [(
                    0,
                    if sample["sneak"].as_bool().unwrap() {
                        2
                    } else {
                        0
                    },
                )]
                .into(),
            },
            now,
        )?;
        let e = entities.tracked.get_mut(&1).unwrap();
        e.riding = Some(2);
        e.created = now - Duration::from_secs_f32(8. / 20.);
        e.phase = 3.;
        e.previous_phase = 3.;
        e.limb_amount = 0.7;
        e.previous_limb_amount = 0.7;
        e.head_turn = 20_f32.to_radians();
        e.previous_head_turn = e.head_turn;
        e.attack_swing = crate::swing::Swing::fixed(sample["progress"].as_f64().unwrap() as f32);
        let mesh = crate::entity_mesh::build(&entities, now, 0.);
        let part = sample["part"].as_u64().unwrap() as usize;
        let r = |i| sample["rotation"][i].as_f64().unwrap() as f32;
        let rotation = Quat::from_euler(glam::EulerRot::ZYX, r(2), r(1), r(0));
        for (face, axis) in [(3, Vec3::Y), (5, Vec3::Z)] {
            let v = &mesh.vertices[part * 24 + face * 4..];
            let [a, b, c] = [v[0].position, v[1].position, v[2].position].map(Vec3::from_array);
            let actual = (b - a).cross(c - a).normalize();
            let expected = rotation * axis;
            assert!(
                actual.abs_diff_eq(Vec3::new(expected.x, -expected.y, -expected.z), 4e-6),
                "{sample}: {actual:?}"
            );
        }
    }
    Ok(())
}
use super::*;
fn death_entity(kind: u8, now: Instant) -> Entities {
    let mut entities = Entities::default();
    entities
        .apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(kind),
                position: DVec3::new(8., 4., 8.),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )
        .unwrap();
    entities
}
#[test]
fn death_rotation_matches_java() {
    let now = Instant::now();
    for line in include_str!("../../../../../data/vanilla-death-rotation.csv")
        .lines()
        .skip(1)
    {
        let f: Vec<_> = line.split(',').collect();
        let mut entities = death_entity(if f[0] == "true" { 52 } else { 90 }, now);
        let entity = entities.tracked.get_mut(&1).unwrap();
        entity.death_ticks = Some(f[1].parse().unwrap());
        let partial: f64 = f[2].parse().unwrap();
        let degrees: f32 = f[3].parse().unwrap();
        let actual = entity
            .death_rotation(now + Duration::from_secs_f64(partial * 0.05))
            .to_degrees();
        assert!((actual - degrees).abs() < 0.00003, "{line}: {actual}");
    }
}
#[test]
fn death_ticks_match_java() -> Result<()> {
    let now = Instant::now();
    let terrain = crate::terrain::Terrain::empty();
    let mut entities = death_entity(90, now);
    entities.apply(Update::Status { id: 1, status: 2 }, now)?;
    entities.apply(Update::Status { id: 1, status: 3 }, now)?;
    for line in include_str!("../../../../../data/vanilla-death-ticks.csv")
        .lines()
        .skip(1)
    {
        let f: Vec<_> = line.split(',').collect();
        let tick: u64 = f[0].parse().unwrap();
        let at = now + Duration::from_millis(tick * 50);
        entities.advance(at, &terrain);
        if let Some(e) = entities.tracked.get(&1) {
            assert_eq!(e.hurt_ticks, f[1].parse::<u8>().unwrap());
            assert_eq!(e.death_ticks, Some(f[2].parse().unwrap()));
        }
        assert_eq!(!entities.tracked.contains_key(&1), f[3] == "true");
        assert_eq!(
            entities.death_bursts.len() * 20,
            f[4].parse::<usize>().unwrap()
        );
        if tick == 5 {
            entities.apply(Update::Remove(1), at)?;
            assert!(entities.tracked.contains_key(&1));
        }
        if tick == 7 {
            entities.apply(Update::Status { id: 1, status: 3 }, at)?;
        }
    }
    entities.advance(now + Duration::from_secs(2), &terrain);
    assert_eq!(entities.death_bursts.len(), 1);
    entities.clear();
    assert!(entities.death_bursts.is_empty());
    Ok(())
}
#[test]
fn player_death_survives_respawn_not_logout() -> Result<()> {
    let now = Instant::now();
    let terrain = crate::terrain::Terrain::empty();
    let mut entities = Entities::default();
    let spawn = || Update::Spawn {
        id: 7,
        kind: Kind::Player("Test".into()),
        position: DVec3::ZERO,
        yaw: 0.,
        pitch: 0.,
        metadata: Default::default(),
    };
    entities.apply(spawn(), now)?;
    entities.apply(Update::Remove(7), now)?;
    entities.apply(
        Update::Status { id: 7, status: 3 },
        now + Duration::from_millis(50),
    )?;
    entities.advance(now + Duration::from_millis(150), &terrain);
    assert!(entities.tracked[&7].dying());
    entities.apply(spawn(), now + Duration::from_millis(160))?;
    assert!(entities.tracked.values().any(|e| e.dying()));
    assert!(!entities.tracked[&7].dying());
    entities.apply(Update::Remove(7), now + Duration::from_millis(170))?;
    for tick in 4..=40 {
        entities.advance(now + Duration::from_millis(tick * 50), &terrain);
    }
    assert!(!entities.tracked.contains_key(&7));
    assert!(entities.tracked.values().all(|e| !e.dying()));
    Ok(())
}
#[test]
fn hurt_and_death_ignore_frame_rate() -> Result<()> {
    let now = Instant::now();
    let terrain = crate::terrain::Terrain::empty();
    for fps in [30, 60, 144] {
        let mut entities = death_entity(90, now);
        entities.apply(Update::Status { id: 1, status: 2 }, now)?;
        for frame in 1..=fps / 2 {
            entities.advance(
                now + Duration::from_secs_f64(f64::from(frame) / f64::from(fps)),
                &terrain,
            );
        }
        assert!(!entities.tracked[&1].hurt(now));
        let start = now + Duration::from_millis(500);
        entities.apply(Update::Status { id: 1, status: 3 }, start)?;
        for frame in 1..=fps {
            entities.advance(
                start + Duration::from_secs_f64(f64::from(frame) / f64::from(fps)),
                &terrain,
            );
        }
        assert_eq!(entities.tracked[&1].death_ticks, Some(20));
        entities.advance(start + Duration::from_millis(1050), &terrain);
        assert!(entities.tracked.is_empty());
        assert_eq!(entities.death_bursts.len(), 1);
    }
    Ok(())
}
#[test]
fn local_swing_has_no_delay() -> Result<()> {
    let start = Instant::now();
    let mut expected: Option<f32> = None;
    for fps in [30, 60, 144] {
        let mut local = Entities::default();
        let mut pose = crate::protocol::Pose {
            feet: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        };
        local.update_local("Local", pose, false, start);
        local.apply(Update::Swing(0), start)?;
        for frame in 1..=fps / 5 {
            pose.feet.z = f64::from(frame) / f64::from(fps);
            let at = start + Duration::from_secs_f64(f64::from(frame) / f64::from(fps));
            local.update_local("Local", pose, false, at);
            assert!(
                local.tracked[&0]
                    .transform(at)
                    .0
                    .abs_diff_eq(pose.feet, 1e-10)
            );
        }
        let at = start + Duration::from_millis(225);
        local.update_local("Local", pose, false, at);
        let progress = local.tracked[&0].attack_progress(at);
        if let Some(expected) = expected {
            assert!((progress - expected).abs() < 1e-6);
        }
        expected = Some(progress);
        local.update_local("Local", pose, false, start + Duration::from_millis(800));
        assert_eq!(
            local.tracked[&0].attack_progress(start + Duration::from_millis(850)),
            0.
        );
    }
    Ok(())
}

#[test]
fn local_player_tracks_and_resets() {
    let now = Instant::now();
    let mut entities = Entities::default();
    let mut pose = crate::protocol::Pose {
        feet: DVec3::ZERO,
        yaw: 0.,
        pitch: 0.,
    };
    entities.update_local("Local", pose, false, now);
    pose.feet.z = 0.2;
    pose.yaw = 30.;
    pose.pitch = 20.;
    entities.update_local("Local", pose, true, now + Duration::from_millis(50));
    let entity = &entities.tracked[&0];
    assert!(entity.limb_pose(now + Duration::from_millis(100)).1 > 0.);
    assert_eq!(entity.byte(0) & 2, 2);
    assert!(
        entity
            .transform(now + Duration::from_millis(100))
            .0
            .abs_diff_eq(pose.feet, 1e-8)
    );
    pose.feet = DVec3::new(100., 70., 200.);
    entities.update_local("Local", pose, false, now + Duration::from_millis(100));
    assert!(
        entities.tracked[&0]
            .transform(now + Duration::from_millis(100))
            .0
            .abs_diff_eq(pose.feet, 1e-8)
    );
    entities.update_local("Renamed", pose, false, now + Duration::from_millis(110));
    assert!(matches!(&entities.tracked[&0].kind, Kind::Player(name) if name == "Renamed"));
}

#[test]
fn relative_moves_metadata_and_removal() -> Result<()> {
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 12,
            kind: Kind::Mob(90),
            position: DVec3::ZERO,
            yaw: 359_f32.to_radians(),
            pitch: 0.,
            metadata: Metadata::new(),
        },
        now,
    )?;
    entities.apply(
        Update::Relative {
            id: 12,
            delta: DVec3::X,
            look: Some((1_f32.to_radians(), 0.)),
        },
        now,
    )?;
    let entity = entities.tracked.get_mut(&12).unwrap();
    entity.animate(now + Duration::from_millis(125));
    let (position, yaw) = entity.transform(now + Duration::from_millis(125));
    assert!((position.x - 0.5).abs() < 1e-6);
    assert!(shortest_turn(yaw, 0.).abs() < 1e-5);
    entities.apply(
        Update::Metadata {
            id: 12,
            values: [(16, 0x12)].into(),
        },
        now,
    )?;
    assert_eq!(entities.tracked[&12].byte(16), 0x12);
    entities.apply(Update::Remove(12), now)?;
    assert!(entities.tracked.is_empty());
    Ok(())
}

#[test]
fn look_packets_use_three_tick_targets() -> Result<()> {
    let now = Instant::now();
    let mut entities = Entities {
        own_id: Some(7),
        ..Default::default()
    };
    for id in [7, 8] {
        entities.apply(
            Update::Spawn {
                id,
                kind: Kind::Player("Test".into()),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
    }
    assert!(!entities.tracked.contains_key(&7));
    entities.apply(
        Update::Relative {
            id: 8,
            delta: DVec3::X,
            look: None,
        },
        now,
    )?;
    entities.apply(
        Update::Relative {
            id: 8,
            delta: DVec3::ZERO,
            look: Some((1., 0.)),
        },
        now + Duration::from_millis(50),
    )?;
    let entity = entities.tracked.get_mut(&8).unwrap();
    entity.animate(now + Duration::from_millis(150));
    assert!((entity.position.x - 7. / 9.).abs() < 1e-10);
    entity.animate(now + Duration::from_millis(250));
    assert_eq!(entity.transform(now + Duration::from_millis(250)).0.x, 1.);
    // A teleport is shown 1/64 up; the next relative move counts from the exact place.
    let to = DVec3::new(4., 70., 4.);
    let teleport = Update::Teleport {
        id: 8,
        position: to,
        yaw: 0.,
        pitch: 0.,
    };
    entities.apply(teleport, now)?;
    assert_eq!(entities.tracked[&8].target, to + DVec3::Y / 64.);
    let step = Update::Relative {
        id: 8,
        delta: DVec3::X / 32.,
        look: None,
    };
    entities.apply(step, now)?;
    assert_eq!(entities.tracked[&8].target, to + DVec3::X / 32.);
    Ok(())
}

#[test]
fn interpolation_and_gait_match_java() -> Result<()> {
    let now = Instant::now();
    for scenario in 0..6 {
        let yaw = [179_f32, -179., 0., 90., 0., 170.][scenario];
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(91),
                position: DVec3::ZERO,
                yaw: yaw.to_radians(),
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
        let rows = include_str!("../../../../../data/vanilla-entity-animation.csv")
            .lines()
            .skip(1)
            .map(|line| {
                line.split(',')
                    .map(|s| s.parse::<f64>().unwrap())
                    .collect::<Vec<_>>()
            })
            .filter(|c| c[0] as usize == scenario);
        for c in rows {
            let tick = c[1] as u64;
            let before = now + Duration::from_millis((tick - 1) * 50);
            let at = before + Duration::from_millis(50);
            let entity = entities.tracked.get_mut(&1).unwrap();
            if [1, 4, 7].contains(&tick) || (scenario == 5 && tick == 2) {
                let mut pos = entity.position;
                let (angle, pitch): (f32, f32) = match scenario {
                    0 => (-179., -1.40625_f32),
                    1 => (179., 1.40625),
                    2 => {
                        pos.x += 0.375;
                        (0., -22.5)
                    }
                    3 => {
                        pos.z += 0.75;
                        (90., 22.5)
                    }
                    4 => (if tick == 1 { 120. } else { -120. }, 0.),
                    _ => {
                        pos.x += 0.1875;
                        pos.z -= 0.375;
                        (
                            if tick == 1 { -170. } else { 170. },
                            if tick == 1 { -45. } else { 45. },
                        )
                    }
                };
                entity.move_to(pos, Some((angle.to_radians(), pitch.to_radians())), before);
            }
            entity.animate(at);
            assert!(
                entity
                    .position
                    .abs_diff_eq(DVec3::new(c[2], c[3], c[4]), 1e-10)
            );
            for (actual, expected) in [
                (entity.yaw, c[5]),
                (entity.pitch, c[6]),
                (entity.body_yaw, c[7]),
            ] {
                assert!(
                    shortest_turn(actual, (expected as f32).to_radians()).abs() < 2e-6,
                    "scenario {scenario}, tick {tick}: {actual} vs {expected} degrees"
                );
            }
            for (actual, expected) in [
                (entity.previous_limb_amount, c[11]),
                (entity.limb_amount, c[12]),
                (entity.phase, c[13]),
            ] {
                assert!((f64::from(actual) - expected).abs() < 2e-6);
            }
            // RenderLiving blends previous/current angles every frame. Its
            // previous angles were normalized by the original onUpdate.
            for partial in [0_f32, 0.25, 0.5, 0.75, 1.] {
                let pose = entity.model_angles(at + Duration::from_secs_f32(partial * 0.05));
                let head = c[8] + (c[5] - c[8]) * f64::from(partial);
                let body = c[10] + (c[7] - c[10]) * f64::from(partial);
                let pitch = c[9] + (c[6] - c[9]) * f64::from(partial);
                for (actual, expected) in [
                    (pose.body_yaw, body),
                    (pose.head_turn, head - body),
                    (pose.pitch, pitch),
                ] {
                    assert!(
                        shortest_turn(actual, (expected as f32).to_radians()).abs() < 3e-6,
                        "render scenario {scenario}, tick {tick}, partial {partial}: {actual} vs {expected}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn animation_ignores_frame_rate() -> Result<()> {
    let now = Instant::now();
    let mut results = Vec::new();
    for fps in [30, 60, 144] {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Test".into()),
                position: DVec3::ZERO,
                yaw: 179_f32.to_radians(),
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
        entities.apply(
            Update::Relative {
                id: 1,
                delta: DVec3::new(1., 0., 0.5),
                look: Some((-179_f32.to_radians(), -1.40625_f32.to_radians())),
            },
            now,
        )?;
        let entity = entities.tracked.get_mut(&1).unwrap();
        for frame in 1..=fps {
            entity.animate(now + Duration::from_secs_f64(f64::from(frame) / f64::from(fps)));
        }
        let at = now + Duration::from_secs(1);
        results.push((
            entity.transform(at),
            entity.limb_pose(at),
            entity.model_angles(at),
        ));
    }
    for pair in results.windows(2) {
        assert_eq!(pair[0].0, pair[1].0);
        assert_eq!(pair[0].1, pair[1].1);
        assert_eq!(pair[0].2.body_yaw, pair[1].2.body_yaw);
        assert_eq!(pair[0].2.head_turn, pair[1].2.head_turn);
        assert_eq!(pair[0].2.pitch, pair[1].2.pitch);
    }
    Ok(())
}

#[test]
fn combat_bones_match_java() -> Result<()> {
    use glam::{Quat, Vec3};
    let now = Instant::now();
    let mut entities = Entities::default();
    let mut count = 0;
    for line in include_str!("../../../../../data/vanilla-combat-models.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        let f = |i: usize| c[i].parse::<f32>().unwrap();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Combat_Test".into()),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: f(5).to_radians(),
                metadata: [(0, if c[6] == "true" { 2 } else { 0 })].into(),
            },
            now,
        )?;
        let e = entities.tracked.get_mut(&1).unwrap();
        e.created = now - Duration::from_secs_f32(f(3) / 20.);
        e.phase = f(1);
        e.previous_phase = f(1);
        e.limb_amount = f(2);
        e.previous_limb_amount = f(2);
        e.head_turn = f(4).to_radians();
        e.previous_head_turn = e.head_turn;
        e.attack_swing = crate::swing::Swing::fixed(f(0));
        let mesh = crate::entity_mesh::build(&entities, now, 0.);
        let part: usize = c[7].parse().unwrap();
        let rotation = Quat::from_euler(glam::EulerRot::ZYX, f(10), f(9), f(8));
        for (face, axis) in [(3, Vec3::Y), (5, Vec3::Z)] {
            let v = &mesh.vertices[part * 24 + face * 4..];
            let [a, b, c] = [v[0].position, v[1].position, v[2].position].map(Vec3::from_array);
            let actual = (b - a).cross(c - a).normalize();
            let r = rotation * axis;
            let expected = Vec3::new(r.x, -r.y, -r.z);
            assert!(
                actual.abs_diff_eq(expected, 3e-6),
                "Bone orientation {line}: {actual:?} vs {expected:?}"
            );
        }
        let center = [
            [0., -4., 0.],
            [0., -4., 0.],
            [0., 6., 0.],
            [-1., 4., 0.],
            [0., 6., 0.],
            [1., 4., 0.],
            [0., 6., 0.],
        ][part];
        // Requested correction to Beta's detached hat pivot while sneaking:
        // the outer skin follows the head, including its one-pixel offset.
        let headwear_offset = if part == 1 && c[6] == "true" { 1. } else { 0. };
        let java =
            Vec3::new(f(11), f(12) + headwear_offset, f(13)) + rotation * Vec3::from_array(center);
        // RenderPlayer.renderPlayer draws another player's sneak an eighth lower.
        let lowered = if c[6] == "true" { 0.125 } else { 0. };
        let expected =
            Vec3::new(java.x, 24. - java.y, -java.z) * (0.9375 / 16.) - Vec3::Y * lowered;
        let actual = mesh.vertices[part * 24..(part + 1) * 24]
            .iter()
            .map(|v| Vec3::from_array(v.position))
            .sum::<Vec3>()
            / 24.;
        assert!(
            actual.abs_diff_eq(expected, 3e-6),
            "Bone pivot {line}: {actual:?} vs {expected:?}"
        );
        count += 1;
    }
    assert_eq!(count, 294);
    Ok(())
}

#[test]
fn walking_bones_match_java() -> Result<()> {
    use glam::{Quat, Vec3};
    let now = Instant::now();
    let mut entities = Entities::default();
    for line in include_str!("../../../../../data/vanilla-model-animation.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<f32> = line.split(',').map(|s| s.parse().unwrap()).collect();
        let kind = if c[0] == 0. {
            Kind::Player("Pose_Test".into())
        } else {
            Kind::Mob(c[0] as u8)
        };
        entities.apply(
            Update::Spawn {
                id: 1,
                kind,
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: c[6].to_radians(),
                metadata: Default::default(),
            },
            now,
        )?;
        let entity = entities.tracked.get_mut(&1).unwrap();
        entity.created = now - Duration::from_secs_f32(c[4] / 20.);
        entity.phase = c[2];
        entity.previous_phase = c[2];
        entity.limb_amount = c[3];
        entity.previous_limb_amount = c[3];
        entity.head_turn = c[5].to_radians();
        entity.previous_head_turn = entity.head_turn;
        let mesh = crate::entity_mesh::build(&entities, now, 0.);
        let rotation = Quat::from_euler(glam::EulerRot::ZYX, c[9], c[8], c[7]);
        // Two independent face normals prove each bone's final orientation,
        // including the Java Y-down basis and all parent rotations.
        for (face, axis) in [(3, Vec3::Y), (5, Vec3::Z)] {
            let v = &mesh.vertices[c[1] as usize * 24 + face * 4..];
            let [a, b, d] = [v[0].position, v[1].position, v[2].position].map(Vec3::from_array);
            let normal = (b - a).cross(d - a).normalize();
            let expected = rotation * axis;
            let expected = Vec3::new(expected.x, -expected.y, -expected.z);
            assert!(
                normal.abs_diff_eq(expected, 2e-6),
                "Original bone mismatch {line}: {normal:?} vs {expected:?}"
            );
        }
    }
    Ok(())
}
#[test]
fn nearby_drops_draw_as_one_stack() {
    use super::*;
    let now = Instant::now();
    let mut entities = Entities::default();
    let item = |id, count| Kind::Item {
        id,
        damage: 0,
        count,
    };
    for (n, kind, x) in [
        (1, item(4, 10), 0.),
        (2, item(4, 20), 0.5),
        (3, item(4, 40), 0.6),
        (4, item(3, 1), 0.2),
        (5, item(269, 1), 0.),
        (6, item(269, 1), 0.1),
        (7, item(4, 1), 3.),
    ] {
        let at = DVec3::new(8.5 + x, 64., 8.5);
        entities.mirror(n, kind, (at, at), 0., now);
    }
    let draw = |entities: &Entities| {
        crate::entity_mesh::build_world_view(entities, now, 0., None, DVec3::ZERO, glam::Vec3::Z)
            .vertices
            .len()
    };
    let apart = draw(&entities);
    entities.group_items();
    assert!(draw(&entities) < apart);
    let group = |n| entities.tracked[&n].item_group;
    // 10 + 20 fit; 40 more would not. Dirt, shovels and the far cobblestone stay apart.
    assert_eq!(group(1), ItemGroup::Leads(30));
    assert_eq!(group(2), ItemGroup::Joined);
    for n in 3..=7 {
        assert_eq!(group(n), ItemGroup::Alone, "item {n}");
    }
    // Picked up, the leader flies alone and the next item leads what is left.
    entities.collect(1, 99, now);
    assert_eq!(entities.pickups[0].entity.item_group, ItemGroup::Alone);
    entities.group_items();
    assert_eq!(entities.tracked[&2].item_group, ItemGroup::Leads(60));
}

#[test]
fn lying_items_are_grouped_once() {
    use super::*;
    let now = Instant::now();
    let mut entities = Entities::default();
    let cobble = |count| Kind::Item {
        id: 4,
        damage: 0,
        count,
    };
    let at = |x: f64| DVec3::new(8.5 + x, 64., 8.5);
    for (n, x) in [(1, 0.), (2, 0.3), (3, 5.)] {
        entities.mirror(n, cobble(10), (at(x), at(x)), 0., now);
    }
    entities.group_items();
    let groups = |entities: &Entities| [1, 2, 3].map(|n| entities.tracked[&n].item_group);
    let together = [ItemGroup::Leads(20), ItemGroup::Joined, ItemGroup::Alone];
    assert_eq!(groups(&entities), together);
    // While the items lie as they were, the groups stand and nothing is sorted again: a
    // group written over stays so.
    entities.tracked.get_mut(&2).unwrap().item_group = ItemGroup::Alone;
    entities.group_items();
    assert_eq!(groups(&entities)[1], ItemGroup::Alone);
    // An item that moved has them grouped again.
    entities.mirror(3, cobble(10), (at(5.), at(0.5)), 0., now);
    entities.group_items();
    assert_eq!(
        groups(&entities),
        [ItemGroup::Leads(30), ItemGroup::Joined, ItemGroup::Joined]
    );
    // So does one whose stack changed, one that left and one that came.
    entities.mirror(2, cobble(64), (at(0.3), at(0.3)), 0., now);
    entities.group_items();
    assert_eq!(
        groups(&entities),
        [ItemGroup::Leads(20), ItemGroup::Alone, ItemGroup::Joined]
    );
    entities.tracked.remove(&1);
    entities.group_items();
    assert_eq!(entities.tracked[&3].item_group, ItemGroup::Alone);
    entities.mirror(4, cobble(1), (at(0.6), at(0.6)), 0., now);
    entities.group_items();
    assert_eq!(entities.tracked[&3].item_group, ItemGroup::Leads(11));
    assert_eq!(entities.tracked[&4].item_group, ItemGroup::Joined);
    // An item in the place and with the number of one that left is still a new item.
    entities.tracked.remove(&4);
    let later = now + Duration::from_millis(50);
    entities.mirror(4, cobble(1), (at(0.6), at(0.6)), 0., later);
    assert_eq!(entities.tracked[&4].item_group, ItemGroup::Alone);
    entities.group_items();
    assert_eq!(entities.tracked[&4].item_group, ItemGroup::Joined);
    // With everything gone there is nothing grouped, and what comes after starts over.
    entities.clear();
    entities.group_items();
    entities.mirror(1, cobble(10), (at(0.), at(0.)), 0., later);
    entities.mirror(2, cobble(10), (at(0.3), at(0.3)), 0., later);
    entities.group_items();
    assert_eq!(entities.tracked[&1].item_group, ItemGroup::Leads(20));
}

#[test]
fn still_entities_are_looked_at_once_a_tick() {
    use super::*;
    let tick = Instant::now();
    let frame = Duration::from_millis(10);
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let (still, moving) = (DVec3::new(4.5, 64.2, 4.5), DVec3::new(10.5, 64.2, 10.5));
    let item = || Kind::Item {
        id: 4,
        damage: 0,
        count: 1,
    };
    let mut entities = Entities::default();
    // An item lying where the world last ticked it, and one thrown, between two ticks.
    entities.mirror(1, item(), (still, still), 0., tick);
    entities.mirror(2, item(), (moving - DVec3::X * 0.4, moving), 0., tick);
    entities.advance(tick, &terrain);
    assert!(entities.water_entries.is_empty());
    assert_eq!(entities.tracked[&1].in_water, Some(false));
    assert_eq!(entities.tracked[&1].settled, Some(tick));
    assert_eq!(entities.tracked[&2].settled, None);
    // Water comes over both between ticks.
    for at in [still, moving] {
        terrain.set_remote_block(at.floor().as_ivec3(), 9, 0);
    }
    // The thrown one is looked at every frame and splashes at once; the one lying still
    // was looked at this tick already.
    entities.advance(tick + frame, &terrain);
    assert_eq!(entities.water_entries.len(), 1);
    assert_eq!(entities.water_entries[0].position, moving);
    assert_eq!(entities.tracked[&1].in_water, Some(false));
    entities.advance(tick + frame * 2, &terrain);
    assert_eq!(entities.water_entries.len(), 1);
    // On its next tick it is looked at again, and splashes.
    let next = tick + Duration::from_millis(50);
    entities.mirror(1, item(), (still, still), 0., next);
    entities.advance(next, &terrain);
    assert_eq!(entities.water_entries.len(), 2);
    assert_eq!(entities.water_entries[1].position, still);
    assert_eq!(entities.tracked[&1].in_water, Some(true));
    // One that starts to move is looked at every frame again.
    entities.mirror(1, item(), (still, still + DVec3::Y), 0., next);
    entities.advance(next + frame, &terrain);
    assert_eq!(entities.tracked[&1].settled, None);
    assert_eq!(entities.tracked[&1].in_water, Some(false));
    // A server's entity, which the store ticks itself, is looked at on each of its ticks.
    let mut entities = Entities::default();
    let spawn = Update::Spawn {
        id: 7,
        kind: Kind::Mob(90),
        position: DVec3::new(4.5, 70., 4.5),
        yaw: 0.,
        pitch: 0.,
        metadata: Metadata::new(),
    };
    entities.apply(spawn, tick).unwrap();
    entities.advance(tick, &terrain);
    assert_eq!(entities.tracked[&7].settled, Some(tick));
    assert_eq!(entities.tracked[&7].in_water, Some(false));
    terrain.set_remote_block(IVec3::new(4, 70, 4), 9, 0);
    entities.advance(tick + frame, &terrain);
    assert_eq!(entities.tracked[&7].in_water, Some(false));
    entities.advance(next, &terrain);
    assert_eq!(entities.tracked[&7].in_water, Some(true));
    assert_eq!(entities.water_entries.len(), 1);
}
