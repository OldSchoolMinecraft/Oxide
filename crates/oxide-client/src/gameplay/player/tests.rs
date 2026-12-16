#[test]
fn piston_shafts_support_player() {
    use super::*;
    for facing in 2..=5 {
        let mut t = floor();
        let p = IVec3::new(8, 2, 8);
        t.set_remote_block(p, block::PISTON_EXT, facing);
        let offset = crate::targeting::delta(facing).as_dvec3() * -0.25;
        let feet = p.as_dvec3() + DVec3::new(0.5, 0.625, 0.5) + offset;
        let mut player = Player::new(feet);
        for _ in 0..100 {
            player.advance(TICK, &t, Input::default(), 0.);
            assert!(
                (player.feet.y - feet.y).abs() < 1e-8,
                "facing {facing}: {:?}",
                player.feet
            );
        }
        assert!(player.on_ground);
    }
}
use super::*;
use crate::chunk::Chunk;
use std::sync::Arc;

fn pool(id: u8) -> Terrain {
    let mut terrain = floor();
    for x in 3..14 {
        for y in 1..9 {
            for z in 3..14 {
                terrain.set_remote_block(IVec3::new(x, y, z), id, 0);
            }
        }
    }
    terrain
}

#[test]
fn water_entry_emits_one_burst() {
    let terrain = pool(block::WATER_STILL);
    let mut player = Player::new(DVec3::new(8.5, 9.5, 8.5));
    player.velocity.y = -0.3;
    for _ in 0..20 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert_eq!(player.water_entries.len(), 1);
    assert_eq!(player.water_entries[0].width, 0.6);
    player.teleport(DVec3::new(8.5, 3., 8.5));
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!(player.water_entries.is_empty());
}

#[test]
fn footstep_distance_and_silent_sneak() {
    let terrain = floor();
    let mut player = Player::new(DVec3::new(8.5, 1., 4.5));
    player.on_ground = true;
    let mut heard = Vec::new();
    for tick in 1..=20 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
        for sound in std::mem::take(&mut player.sounds) {
            assert_eq!(sound.name, "step.stone");
            assert_eq!(sound.volume, 0.15);
            assert_eq!(sound.pitch, 1.);
            heard.push(tick);
        }
    }
    // Vanilla movement oracle: 0.6 * horizontal distance crosses 1 and 2.
    assert_eq!(heard, vec![10, 18]);
    player.teleport(DVec3::new(8.5, 1., 4.5));
    player.on_ground = true;
    player.velocity.y = -0.08;
    for _ in 0..30 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                sneak: true,
                ..Default::default()
            },
            0.,
        );
    }
    assert!(player.sounds.is_empty());
    assert_eq!(player.walked, 0.);
}

#[test]
fn landing_does_not_replay_footsteps() {
    let terrain = floor();
    let mut player = Player::new(DVec3::new(8.5, 10., 8.5));
    player.flight_speed = Some(100);
    for tick in 0..100 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            if tick % 2 == 0 { 0. } else { 180. },
        );
    }
    assert!(player.walked > 10.);
    assert!(player.sounds.is_empty());
    // Land without resetting the accumulated walking distance as teleport would.
    player.feet = DVec3::new(8.5, 1., 8.5);
    player.velocity = DVec3::ZERO;
    player.flight_speed = None;
    player.on_ground = true;
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert_eq!(player.sounds.len(), 1);
    player.sounds.clear();
    for _ in 0..40 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!(player.sounds.is_empty());
}

#[test]
fn footsteps_use_snow_and_fence() {
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 1, 8), block::SNOW, 0);
    let feet = DVec3::new(8.5, 1., 8.5);
    assert_eq!(
        crate::sound_rules::walking_block(&terrain, feet),
        block::SNOW
    );
    terrain.set_remote_block(IVec3::new(8, 1, 8), block::FENCE, 0);
    assert_eq!(
        crate::sound_rules::walking_block(&terrain, feet + DVec3::Y * 1.5),
        block::FENCE
    );
    assert_eq!(
        crate::sound_rules::walking_block(&terrain, feet + DVec3::Y * 4.),
        0
    );
}

#[test]
fn bobbing_matches_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-camera.json")).unwrap();
    let mut player = Player::new(DVec3::ZERO);
    player.walked = 1.2;
    player.previous_walked = 1.1;
    player.camera_yaw = 0.08;
    player.previous_camera_yaw = 0.06;
    player.camera_pitch = 1.5;
    player.previous_camera_pitch = 0.5;
    for sample in reference["bobs"].as_array().unwrap() {
        player.accumulator = sample["alpha"].as_f64().unwrap() * TICK;
        let matrix = player.view_bobbing().to_cols_array();
        for (i, value) in matrix.into_iter().enumerate() {
            assert!(
                (value - sample["matrix"][i].as_f64().unwrap() as f32).abs() < 1e-6,
                "Camera bob {sample}: {i} {value}"
            );
        }
    }
    player.teleport(DVec3::new(20., 64., 20.));
    assert!(
        player
            .view_bobbing()
            .abs_diff_eq(glam::Mat4::IDENTITY, 1e-6)
    );
}

#[test]
fn movement_trace_matches_java() {
    let mut scenario = "";
    let mut terrain = floor();
    let mut player = Player::new(DVec3::ZERO);
    let mut samples = 0;
    for line in include_str!("../../../../../data/vanilla-movement.csv")
        .lines()
        .skip(1)
    {
        let columns: Vec<_> = line.split(',').collect();
        let name = columns[0];
        let grounded = matches!(name, "walk" | "ice" | "sneak" | "jump");
        if name != scenario {
            scenario = name;
            terrain = if name.starts_with("water") {
                pool(block::WATER_STILL)
            } else if name.starts_with("lava") {
                pool(block::LAVA_STILL)
            } else {
                floor()
            };
            if matches!(name, "air" | "coast" | "ice") {
                for x in 0..16 {
                    for z in 0..16 {
                        terrain.set_remote_block(
                            IVec3::new(x, 0, z),
                            if name == "ice" {
                                block::ICE
                            } else {
                                block::AIR
                            },
                            0,
                        );
                    }
                }
            }
            if name.starts_with("ladder") {
                for y in 1..11 {
                    terrain.set_remote_block(IVec3::new(8, y, 4), block::LADDER, 2);
                }
            }
            player = Player::new(DVec3::new(8.5, if grounded { 1. } else { 6. }, 4.5));
            player.on_ground = grounded;
            if name == "coast" {
                player.velocity = DVec3::new(0.004, 0., 0.003);
            }
            if name.starts_with("ladder") {
                player.velocity.y = -1.;
            }
        }
        let tick: usize = columns[1].parse().unwrap();
        let input = Input {
            forward: if grounded || name.ends_with("swim") {
                1.
            } else {
                0.
            },
            sneak: matches!(name, "sneak" | "ladder_sneak"),
            jump: name.ends_with("swim") || (name == "jump" && tick == 1),
            ..Default::default()
        };
        player.advance(TICK, &terrain, input, 0.);
        let expected: Vec<f64> = columns[2..].iter().map(|v| v.parse().unwrap()).collect();
        for (axis, actual) in player
            .feet
            .to_array()
            .into_iter()
            .chain(player.velocity.to_array())
            .enumerate()
        {
            assert!(
                (actual - expected[axis]).abs() < 1e-9,
                "{name} tick {tick} component {axis}: Rust {actual}, Java {}",
                expected[axis]
            );
        }
        samples += 1;
    }
    assert_eq!(samples, 240);
}

#[test]
fn fluid_buoyancy_and_drag() {
    for (id, drag) in [
        (block::WATER_STILL, f64::from(0.8_f32)),
        (block::LAVA_STILL, 0.5),
    ] {
        let terrain = pool(id);
        let mut player = Player::new(DVec3::new(8.5, 3., 8.5));
        player.on_ground = true;
        player.advance(
            TICK,
            &terrain,
            Input {
                jump: true,
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
        assert!((player.feet.y - (3. + f64::from(0.04_f32))).abs() < 1e-12);
        assert!((player.velocity.y - (f64::from(0.04_f32) * drag - 0.02)).abs() < 1e-12);
        assert!((player.velocity.z - f64::from(0.98_f32 * 0.02_f32) * drag).abs() < 1e-12);
        assert!(!player.on_ground);
    }
}

#[test]
fn ladders_limit_falls_and_climb() {
    let mut terrain = floor();
    for y in 1..9 {
        terrain.set_remote_block(IVec3::new(8, y, 8), block::LADDER, 2);
    }
    let start = DVec3::new(8.5, 4., 8.5);
    let mut player = Player::new(start);
    player.velocity = DVec3::new(0.4, -1., 0.);
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!((player.feet.y - 3.85).abs() < 1e-12);
    assert!((player.feet.x - start.x - f64::from(0.15_f32)).abs() < 1e-12);
    player.teleport(start);
    player.velocity.y = -1.;
    for _ in 0..10 {
        player.advance(
            TICK,
            &terrain,
            Input {
                sneak: true,
                ..Default::default()
            },
            0.,
        );
    }
    assert_eq!(player.feet.y, start.y);
    player.teleport(DVec3::new(8.5, 4., 8.574999988079071));
    player.velocity.z = 0.2;
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!((player.velocity.y - (0.2 - 0.08) * f64::from(0.98_f32)).abs() < 1e-12);
}

#[test]
fn cobweb_cancels_momentum() {
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 3, 8), block::COBWEB, 0);
    let mut player = Player::new(DVec3::new(8.5, 3., 8.5));
    player.advance(TICK, &terrain, Input::default(), 0.);
    let start = player.feet;
    player.velocity = DVec3::new(0.4, -0.5, 0.4);
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!(
        (player.feet - start - DVec3::new(0.1, -0.5 * f64::from(0.05_f32), 0.1)).length() < 1e-12
    );
    assert_eq!(player.velocity.x, 0.);
    assert_eq!(player.velocity.z, 0.);
    assert!((player.velocity.y + 0.08 * f64::from(0.98_f32)).abs() < 1e-12);
}

#[test]
fn swimming_climbs_dry_banks() {
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 1, 8), block::WATER_STILL, 0);
    terrain.set_remote_block(IVec3::new(8, 1, 9), block::STONE, 0);
    let mut player = Player::new(DVec3::new(8.5, 1.4, 8.5));
    player.velocity = DVec3::new(0., 0.1, 0.2);
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert_eq!(player.velocity.y, f64::from(0.3_f32));
    terrain.set_remote_block(IVec3::new(8, 2, 8), block::WATER_STILL, 0);
    player.teleport(DVec3::new(8.5, 1.4, 8.5));
    player.velocity = DVec3::new(0., 0.1, 0.2);
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!(player.velocity.y < 0.1);
}

#[test]
fn soul_sand_slows_and_ice_slides() {
    for (id, scale, slipperiness, height) in [
        (block::SOULSAND, 0.4, 0.6_f32, 0.875),
        (block::ICE, 1., 0.98_f32, 1.),
    ] {
        let mut terrain = floor();
        terrain.set_remote_block(IVec3::new(8, 0, 8), id, 0);
        let mut player = Player::new(DVec3::new(8.5, height, 8.5));
        player.on_ground = true;
        player.velocity = DVec3::new(0.1, -0.08, 0.);
        player.advance(TICK, &terrain, Input::default(), 0.);
        assert!(
            (player.velocity.x - 0.1 * scale * f64::from(slipperiness * 0.91_f32)).abs() < 1e-12
        );
    }
}

#[test]
fn air_counts_ticks_and_resets() {
    let terrain = pool(block::WATER_STILL);
    let mut player = Player::new(DVec3::new(8.5, 3., 8.5));
    for _ in 0..300 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!(player.submerged);
    assert_eq!(player.air, 0);
    for _ in 0..19 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert_eq!(player.air, -19);
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert_eq!(player.air, 0);
    player.teleport(DVec3::new(8.5, 10., 8.5));
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!(!player.submerged);
    assert_eq!(player.air, 300);
}

#[test]
fn material_probe_is_above_camera() {
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 3, 8), block::WATER_STILL, 0);
    let mut player = Player::new(DVec3::new(8.5, 2.3, 8.5));
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!(crate::interactions::eyes_in_water(
        &terrain,
        player.feet + DVec3::Y * EYE_HEIGHT
    ));
    assert!(!player.submerged);
    assert_eq!(player.air, 300);
    player.teleport(DVec3::new(8.5, 2.2, 8.5));
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!(player.submerged);
    assert_eq!(player.air, 299);
}

#[test]
fn portal_time_grows_and_fades() {
    let mut terrain = floor();
    let p = IVec3::new(8, 1, 8);
    for y in 1..4 {
        Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap()).set_block(
            p.with_y(y),
            block::PORTAL,
            0,
        );
    }
    let mut player = Player::new(p.as_dvec3() + DVec3::new(0.5, 0., 0.5));
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert_eq!(player.portal_time.1, 0.);
    for _ in 0..10 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!((player.portal_time.1 - 0.125).abs() < 1e-6);
    assert!(
        player
            .portal_trigger
            .take()
            .is_some_and(|s| s.name == "portal.trigger")
    );
    assert!(
        std::mem::take(&mut player.portal_closes),
        "a portal closes the open screen"
    );
    assert!(player.in_portal());
    Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap()).set_block(p, block::AIR, 0);
    Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap()).set_block(p.with_y(2), block::AIR, 0);
    for _ in 0..4 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!(!player.in_portal());
    assert_eq!(player.portal_time.1, 0.);
}

fn floor() -> Terrain {
    let mut terrain = Terrain::empty();
    let mut chunk = Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    terrain
}

#[test]
fn flight_uses_tick_motion() {
    let mut terrain = floor();
    for speed in [1, 2, 3, 4, 5, 10, 100] {
        let mut player = Player::new(DVec3::new(8., 16., 8.));
        player.flight_speed = Some(speed);
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                jump: true,
                ..Default::default()
            },
            0.,
        );
        assert!(
            (player.feet.z - 8. - f64::from(0.98_f32 * 0.02_f32) * f64::from(speed)).abs() < 1e-9
        );
        assert!((player.feet.y - 16. - 0.15 * f64::from((speed / 2).max(1))).abs() < 1e-9);
        assert!((player.velocity.y - 0.15 * f64::from(0.98_f32)).abs() < 1e-12);
        let height = player.feet.y;
        player.advance(TICK, &terrain, Input::default(), 0.);
        assert_eq!(player.feet.y, height);
        player.advance(
            TICK,
            &terrain,
            Input {
                jump: true,
                sneak: true,
                ..Default::default()
            },
            0.,
        );
        assert!(player.feet.y < height, "sneak wins over jump");
        player.flight_speed = None;
        player.advance(TICK, &terrain, Input::default(), 0.);
        assert!(player.velocity.y < 0.);
    }
    for x in 0..16 {
        for y in 1..8 {
            terrain.set_remote_block(IVec3::new(x, y, 10), block::STONE, 0);
        }
    }
    let mut player = Player::new(DVec3::new(8., 3., 8.));
    player.flight_speed = Some(100);
    for _ in 0..10 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
    }
    assert!(
        player.feet.z <= 10. - HALF_WIDTH + 1e-9,
        "flight must not pass through walls"
    );
}

#[test]
fn gravity_and_jump_do_not_tunnel() {
    let terrain = floor();
    let mut player = Player::new(DVec3::new(8., 8., 8.));
    for _ in 0..100 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!((player.feet.y - 1.).abs() < 1e-10);
    assert!(player.on_ground);
    player.advance(
        TICK,
        &terrain,
        Input {
            jump: true,
            ..Default::default()
        },
        0.,
    );
    assert!((player.feet.y - 1.4199999868869781).abs() < 1e-10);
    for _ in 0..60 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!((player.feet.y - 1.).abs() < 1e-10);
    assert!(player.on_ground);
}

#[test]
fn collision_uses_slabs_and_walls() {
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 1, 9), block::SLAB, 0);
    for y in 1..4 {
        terrain.set_remote_block(IVec3::new(8, y, 11), block::STONE, 0);
    }
    let mut player = Player::new(DVec3::new(8.5, 3., 9.5));
    for _ in 0..40 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!((player.feet.y - 1.5).abs() < 1e-10);
    for _ in 0..60 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
    }
    assert!(player.feet.z <= 10.70000001);
    assert!(player.on_ground);
}

#[test]
fn unloaded_terrain_holds_player() {
    let mut player = Player::new(DVec3::new(-0.5, 80., -0.5));
    let terrain = Terrain::empty();
    for _ in 0..20 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert_eq!(player.feet.y, 80.);
    assert!(player.waiting_for_chunks);
}

#[test]
fn movement_ignores_frame_rate() {
    let terrain = floor();
    let mut a = Player::new(DVec3::new(8., 1., 3.));
    let mut b = Player::new(a.feet);
    for _ in 0..60 {
        a.advance(
            1. / 60.,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
    }
    for _ in 0..144 {
        b.advance(
            1. / 144.,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
    }
    assert!((a.feet - b.feet).length() < 1e-10);
    assert!((a.velocity - b.velocity).length() < 1e-10);
}

#[test]
fn half_steps_need_no_jump() {
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 1, 9), block::SLAB, 0);
    let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
    for _ in 0..3 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    let mut highest = player.feet.y;
    let mut dip = None;
    for _ in 0..8 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                ..Default::default()
            },
            0.,
        );
        highest = highest.max(player.feet.y);
        // Entity.moveEntity: the step lands half into its block, so the eyes dip 0.51
        // and come back up by 0.4 of that each tick.
        if player.y_size > 0. && dip.is_none() {
            dip = Some(player.y_size);
        }
    }
    assert!((highest - 1.5).abs() < 1e-6);
    assert!(player.feet.z > 9.2);
    assert!((dip.expect("dipped") - 0.51).abs() < 1e-6);
    assert!(player.y_size < 0.01);
    // Sneaking holds it at 0.08.
    let sneak = Input {
        sneak: true,
        ..Default::default()
    };
    player.advance(TICK, &terrain, sneak, 0.);
    assert!((player.y_size - 0.08).abs() < 1e-6);
}

#[test]
fn sneak_stops_at_ledges() {
    let mut terrain = floor();
    for x in 0..16 {
        for z in 0..16 {
            if (x, z) != (8, 8) {
                terrain.set_remote_block(IVec3::new(x, 0, z), block::AIR, 0);
            }
        }
    }
    let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
    for _ in 0..3 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    for _ in 0..100 {
        player.advance(
            TICK,
            &terrain,
            Input {
                forward: 1.,
                sneak: true,
                ..Default::default()
            },
            0.,
        );
    }
    assert!(player.feet.z < 9.300001);
    assert!((player.feet.y - 1.).abs() < 1e-6);
    // Beta checks each axis alone: across the corner of an L of blocks, into the hole.
    terrain.set_remote_block(IVec3::new(9, 0, 8), block::STONE, 0);
    terrain.set_remote_block(IVec3::new(8, 0, 9), block::STONE, 0);
    let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
    let diagonal = Input {
        forward: 1.,
        sneak: true,
        ..Default::default()
    };
    for _ in 0..200 {
        player.advance(TICK, &terrain, diagonal, -45.);
    }
    assert!(player.feet.x > 9.3 && player.feet.z > 9.3 && player.feet.y < 1.);
    let mut terrain = floor();
    terrain.set_remote_block(IVec3::new(8, 3, 8), block::STONE, 0);
    let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
    for _ in 0..3 {
        player.advance(TICK, &terrain, Input::default(), 0.);
    }
    for _ in 0..30 {
        player.advance(
            TICK,
            &terrain,
            Input {
                jump: true,
                ..Default::default()
            },
            0.,
        );
        assert!(player.feet.y <= 1.200001);
    }
}

/// SinglePlayerCommands' setjump, setspeed, longerlegs, fly and watermovement.
#[test]
fn spc_changes_movement() {
    let terrain = floor();
    let run = |cheats: Cheats, input: Input, ticks: usize, feet: DVec3| {
        let mut player = Player::new(feet);
        player.on_ground = true;
        player.cheats = cheats;
        let mut highest = feet.y;
        for _ in 0..ticks {
            player.advance(TICK, &terrain, input, 0.);
            highest = highest.max(player.feet.y);
        }
        (player, highest)
    };
    let start = DVec3::new(8.5, 1., 4.5);
    let jump = Input {
        jump: true,
        ..Default::default()
    };
    // setjump: 0.42 times the setting, above 1.
    let (_, normal) = run(Cheats::default(), jump, 12, start);
    let (_, high) = run(
        Cheats {
            jump: 3.,
            ..Default::default()
        },
        jump,
        30,
        start,
    );
    let (_, low) = run(
        Cheats {
            jump: 0.5,
            ..Default::default()
        },
        jump,
        12,
        start,
    );
    assert!((1.2..1.3).contains(&(normal - 1.)), "{normal}");
    assert!(high - 1. > 6., "{high}");
    assert_eq!(low, normal, "below 1 jumps as usual");
    // setspeed: the walking push is that many times harder.
    let walk = Input {
        forward: 1.,
        ..Default::default()
    };
    let (slow, _) = run(Cheats::default(), walk, 6, DVec3::new(8.5, 1., 1.5));
    let (fast, _) = run(
        Cheats {
            speed: 2.,
            ..Default::default()
        },
        walk,
        6,
        DVec3::new(8.5, 1., 1.5),
    );
    let ratio = (fast.feet.z - 1.5) / (slow.feet.z - 1.5);
    assert!((1.9..2.1).contains(&ratio), "{ratio}");
    // longerlegs: a whole block is a step, onto a raised floor.
    let mut wall = floor();
    for x in 0..16 {
        for z in 7..16 {
            wall.set_remote_block(IVec3::new(x, 1, z), block::STONE, 0);
        }
    }
    let climb = |step: f32| {
        let mut player = Player::new(start);
        player.on_ground = true;
        player.cheats.step = step;
        for _ in 0..30 {
            player.advance(TICK, &wall, walk, 0.);
        }
        player.feet
    };
    let short = climb(0.5);
    let long = climb(1.);
    assert!(short.y < 1.01 && short.z < 7., "{short}");
    assert!((long.y - 2.).abs() < 1e-6 && long.z > 7., "{long}");
    // fly: hovers, jump and sneak rise and drop, and forward climbs looking up.
    let fly = Cheats {
        fly: true,
        ..Default::default()
    };
    let air = DVec3::new(8.5, 6., 8.5);
    let (hover, _) = run(fly, Input::default(), 20, air);
    assert!((hover.feet.y - air.y).abs() < 1e-9, "{}", hover.feet);
    assert_eq!(hover.velocity.y, 0.);
    let (up, _) = run(fly, jump, 5, air);
    assert!(up.feet.y > air.y + 2., "{}", up.feet);
    let down = Input {
        sneak: true,
        ..Default::default()
    };
    let (fall, _) = run(fly, down, 5, air);
    assert!(fall.feet.y < air.y - 1.5, "{}", fall.feet);
    let looking_up = Cheats { pitch: -60., ..fly };
    let (climbing, _) = run(looking_up, walk, 20, air);
    assert!(climbing.feet.y > air.y + 0.5, "{}", climbing.feet);
    let (level, _) = run(
        Cheats {
            standard_fly: true,
            ..looking_up
        },
        walk,
        20,
        air,
    );
    assert!((level.feet.y - air.y).abs() < 1e-9, "{}", level.feet);
    // watermovement off: water doesn't hold the player up.
    let terrain = pool(block::WATER_STILL);
    let sink = |fluids: bool| {
        let mut player = Player::new(DVec3::new(8.5, 10., 8.5));
        player.cheats.fluids = fluids;
        for _ in 0..15 {
            player.advance(TICK, &terrain, Input::default(), 0.);
        }
        player
    };
    let (wet, dry) = (sink(true), sink(false));
    assert!(dry.feet.y < wet.feet.y - 1., "{} {}", dry.feet, wet.feet);
    assert!(dry.water_entries.is_empty() && !wet.water_entries.is_empty());
}

#[test]
fn alpha_movement() {
    // Ladders: no sideways limit, no sneaking hold, and one at head height counts.
    let mut terrain = floor();
    for y in 2..9 {
        terrain.set_remote_block(IVec3::new(8, y, 8), block::LADDER, 2);
    }
    let start = DVec3::new(8.5, 4., 8.5);
    let mut player = Player::new(start);
    player.alpha = true;
    player.velocity = DVec3::new(0.4, -1., 0.);
    player.advance(TICK, &terrain, Input::default(), 0.);
    assert!((player.feet - start - DVec3::new(0.4, -0.15, 0.)).length() < 1e-12);
    player.teleport(start);
    let sneak = Input {
        sneak: true,
        ..Default::default()
    };
    for _ in 0..10 {
        player.advance(TICK, &terrain, sneak, 0.);
    }
    assert!(player.feet.y < start.y - 1.2, "{}", player.feet);
    let climb = |alpha| {
        let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
        player.alpha = alpha;
        player.velocity.z = 0.2;
        player.advance(TICK, &terrain, Input::default(), 0.);
        player.velocity.y
    };
    assert!(climb(true) > 0. && climb(false) < 0.);
    // Sneaking dips the eyes by the whole 0.2.
    let mut player = Player::new(DVec3::new(4.5, 1., 4.5));
    player.alpha = true;
    player.advance(TICK, &terrain, sneak, 0.);
    assert_eq!(player.y_size, 0.2);
    // A step rises the whole half block and falls back onto the lower one.
    let mut sand = floor();
    for x in 0..16 {
        for z in 0..8 {
            sand.set_remote_block(IVec3::new(x, 0, z), block::SOULSAND, 0);
        }
    }
    let step = |alpha| {
        let mut player = Player::new(DVec3::new(4.5, 0.875, 6.5));
        player.alpha = alpha;
        player.on_ground = true;
        let walk = Input {
            forward: 1.,
            ..Default::default()
        };
        let (mut top, mut dip) = (0_f64, 0_f32);
        for _ in 0..30 {
            player.advance(TICK, &sand, walk, 0.);
            (top, dip) = (top.max(player.feet.y), dip.max(player.y_size));
        }
        (top, dip, player.feet)
    };
    let (top, dip, end) = step(false);
    assert!(top <= 1. && dip < 0.01 && end.z > 8.5, "{top} {dip} {end}");
    let (top, dip, end) = step(true);
    assert!((top - 1.375).abs() < 1e-9 && dip >= 0.5, "{top} {dip}");
    assert!(end.y == 1. && end.z > 8.5, "{end}");
}

#[test]
fn creative_flight_toggles_on_double_jump() {
    let terrain = floor();
    let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
    player.on_ground = true;
    let idle = Input::default();
    let jump = Input { jump: true, ..idle };
    let sneak = Input {
        sneak: true,
        ..idle
    };
    let forward = Input {
        forward: 1.,
        ..idle
    };
    let step = |player: &mut Player, input: Input| player.advance(TICK, &terrain, input, 0.);
    let land = |player: &mut Player| {
        for _ in 0..60 {
            step(player, idle);
        }
        assert!(player.on_ground, "{:?}", player.feet);
    };
    // Outside Creative mode a second press of jump is only a jump.
    step(&mut player, jump);
    step(&mut player, idle);
    step(&mut player, jump);
    assert!(!player.flying);
    land(&mut player);
    player.can_fly = true;
    // A second press more than seven ticks after the first does nothing either.
    step(&mut player, jump);
    for _ in 0..8 {
        step(&mut player, idle);
    }
    step(&mut player, jump);
    assert!(!player.flying);
    land(&mut player);
    // Within seven ticks it starts the flight.
    step(&mut player, jump);
    step(&mut player, idle);
    step(&mut player, jump);
    assert!(player.flying);
    // Jump held climbs, settling at 0.375 of a block a tick.
    let mut last = player.feet.y;
    let mut rise = 0.;
    for _ in 0..30 {
        step(&mut player, jump);
        rise = player.feet.y - last;
        last = player.feet.y;
    }
    assert!((rise - 0.375).abs() < 1e-3, "{rise}");
    assert!(player.feet.y > 8.);
    // Let go, the player comes to rest in the air and stays there.
    for _ in 0..60 {
        step(&mut player, idle);
    }
    let hover = player.feet.y;
    step(&mut player, idle);
    assert!((player.feet.y - hover).abs() < 1e-9 && player.flying);
    assert!(!player.on_ground);
    // Forward, it gathers speed by the fly speed's 0.049 a tick against the air's 0.91,
    // toward 0.544 of a block a tick, and stays level. (Twelve ticks keep it over the floor.)
    let mut pace = 0.;
    for _ in 0..12 {
        let before = player.feet;
        step(&mut player, forward);
        pace = (player.feet - before).length();
    }
    let expected = 0.049 * (1. - 0.91_f64.powi(12)) / 0.09;
    assert!((pace - expected).abs() < 1e-3, "{pace} for {expected}");
    assert!((player.feet.y - hover).abs() < 1e-6);
    // Sneak sinks, and landing ends the flight.
    for _ in 0..200 {
        if !player.flying {
            break;
        }
        step(&mut player, sneak);
    }
    assert!(player.on_ground && !player.flying, "{:?}", player.feet);
    assert!((player.feet.y - 1.).abs() < 1e-9);
    // Leaving Creative mode ends a flight where it is.
    step(&mut player, jump);
    step(&mut player, idle);
    step(&mut player, jump);
    assert!(player.flying);
    player.can_fly = false;
    step(&mut player, idle);
    assert!(!player.flying);
}

/// Walks (or flies) for `ticks` and gives how far the last tick went.
fn pace(player: &mut Player, terrain: &Terrain, input: Input, ticks: usize) -> f64 {
    let mut last = 0.;
    for _ in 0..ticks {
        let before = player.feet;
        player.advance(TICK, terrain, input, 0.);
        last = (player.feet - before).with_y(0.).length();
    }
    last
}

#[test]
fn a_mod_lets_a_survival_player_fly_and_takes_it_back() {
    let terrain = floor();
    let idle = Input::default();
    let jump = Input { jump: true, ..idle };
    let sneak = Input {
        sneak: true,
        ..idle
    };
    let mut player = Player::new(DVec3::new(8.5, 1., 8.5));
    player.on_ground = true;
    // What the app does of a mod's word: the flight is allowed, the mode is not asked.
    player.movement.fly = Some(true);
    player.can_fly = true;
    for input in [jump, idle, jump] {
        player.advance(TICK, &terrain, input, 0.);
    }
    assert!(player.flying);
    for _ in 0..40 {
        player.advance(TICK, &terrain, jump, 0.);
    }
    assert!(player.feet.y > 10., "{}", player.feet);
    // Flown down to the ground, nothing hurts, however high it was.
    while player.flying {
        player.advance(TICK, &terrain, sneak, 0.);
    }
    assert!(player.on_ground && player.harm.is_empty());
    // Taken back in the air, it is a fall like any other.
    for input in [jump, idle, jump] {
        player.advance(TICK, &terrain, input, 0.);
    }
    for _ in 0..40 {
        player.advance(TICK, &terrain, jump, 0.);
    }
    player.movement = Movement::default();
    player.can_fly = false;
    for _ in 0..80 {
        player.advance(TICK, &terrain, idle, 0.);
    }
    assert!(player.on_ground && !player.flying);
    assert!(matches!(player.harm[..], [(hurt, true)] if hurt > 5));
}

#[test]
fn sprinting_is_three_tenths_faster_and_needs_room_to_run() {
    let terrain = floor();
    let forward = Input {
        forward: 1.,
        ..Input::default()
    };
    let walk = |sprint: bool, input: Input| {
        let mut player = Player::new(DVec3::new(8.5, 1., 1.5));
        player.on_ground = true;
        player.sprint = sprint;
        let pace = pace(&mut player, &terrain, input, 20);
        (pace, player.sprinting)
    };
    let (walked, sprinting) = walk(false, forward);
    assert!(!sprinting);
    let (ran, sprinting) = walk(true, forward);
    assert!(sprinting);
    assert!((ran / walked - 1.3).abs() < 1e-3, "{ran} against {walked}");
    // Not backwards, sideways, or sneaking.
    for input in [
        Input {
            forward: -1.,
            ..forward
        },
        Input {
            forward: 0.,
            strafe: 1.,
            ..forward
        },
        Input {
            sneak: true,
            ..forward
        },
    ] {
        assert_eq!(walk(true, input), walk(false, input));
    }
}

#[test]
fn movement_changes_do_what_they_say() {
    let terrain = floor();
    let forward = Input {
        forward: 1.,
        ..Input::default()
    };
    let jump = Input {
        jump: true,
        ..Input::default()
    };
    let with = |movement: Movement| {
        let mut player = Player::new(DVec3::new(8.5, 1., 1.5));
        player.on_ground = true;
        player.movement = movement;
        player
    };
    let normal = Movement::default();
    let usual = pace(&mut with(normal), &terrain, forward, 10);
    let double = pace(
        &mut with(Movement {
            speed: 2.,
            ..normal
        }),
        &terrain,
        forward,
        10,
    );
    assert!((double / usual - 2.).abs() < 1e-3, "{double} for {usual}");
    let top = |movement| {
        let mut player = with(movement);
        player.advance(TICK, &terrain, jump, 0.);
        let mut top = player.feet.y;
        for _ in 0..60 {
            player.advance(TICK, &terrain, Input::default(), 0.);
            top = top.max(player.feet.y);
        }
        top - 1.
    };
    let usual = top(normal);
    assert!((1.2..1.3).contains(&usual), "{usual}");
    assert!(top(Movement { jump: 2., ..normal }) > usual * 2.5);
    assert!(
        top(Movement {
            gravity: 0.25,
            ..normal
        }) > usual * 2.
    );
    let mut faller = with(Movement {
        fall_damage: false,
        ..normal
    });
    faller.feet.y = 30.;
    faller.on_ground = false;
    for _ in 0..80 {
        faller.advance(TICK, &terrain, Input::default(), 0.);
    }
    assert!(faller.on_ground && faller.harm.is_empty());
}
