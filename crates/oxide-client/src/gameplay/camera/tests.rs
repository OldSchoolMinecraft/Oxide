use super::*;
use glam::{DVec3, IVec3};

#[test]
fn sleeping_camera_matches_java() {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-poses.json")).unwrap();
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let bed = IVec3::new(8, 64, 8);
    let camera = Camera::new(&terrain);
    let pose = camera.network_pose();
    for sample in data["sleeping_cameras"].as_array().unwrap() {
        terrain.set_remote_block(bed, 26, sample["direction"].as_u64().unwrap() as u8);
        let view = camera.sleeping_view(&terrain, bed);
        let delta =
            (crate::entity_pose::bed_position(&terrain, bed) - view.precise_position()).as_vec3();
        let matrix = (view.rotation() * Mat4::from_translation(delta)).to_cols_array();
        for (i, value) in matrix.into_iter().enumerate() {
            assert!(
                (f64::from(value) - sample["matrix"][i].as_f64().unwrap()).abs() < 2e-6,
                "{sample}: {i}"
            );
        }
        let current = camera.network_pose();
        assert_eq!(
            (current.feet, current.yaw, current.pitch),
            (pose.feet, pose.yaw, pose.pitch),
            "render-only bed orientation must not alter aim"
        );
    }
}
#[test]
fn fov_keeps_water_and_death_modifiers() {
    let mut camera = Camera::new(&Terrain::empty());
    let mut player = crate::player::Player::new(DVec3::ZERO);
    camera.set_fov(110.);
    camera.set_player_effects(&player, true);
    assert_eq!(camera.fov_degrees(), 110.);
    assert_eq!(camera.hand_fov_degrees(), 70.);
    let wide = camera.relative_matrix(1.);
    camera.set_hand_fov(50.);
    assert!(
        camera.relative_matrix(1.).abs_diff_eq(wide, 0.),
        "arm FOV must not change world projection"
    );
    camera.set_fov(30.);
    assert!(!camera.relative_matrix(1.).abs_diff_eq(wide, 1e-5));
    camera.set_fov(90.);
    player.submerged = true;
    camera.set_player_effects(&player, true);
    assert_eq!(camera.fov_degrees(), 80.);
    assert_eq!(camera.hand_fov_degrees(), 40.);
    let now = std::time::Instant::now();
    let mut damage = crate::damage_feedback::DamageFeedback::default();
    damage.health(20, 0, now);
    camera.set_damage_feedback(Some(&damage), now + std::time::Duration::from_millis(500));
    let expected = 80. / ((1. - 500. / 510.) * 2. + 1.);
    assert!((camera.fov_degrees() - expected).abs() < 1e-4);
    assert!((camera.hand_fov_degrees() - expected * 0.5).abs() < 1e-4);
}

#[test]
fn zoom_magnifies_and_resets() {
    let mut camera = Camera::new(&Terrain::empty());
    camera.set_fov(95.);
    let (world, sky) = (camera.relative_matrix(1.5), camera.sky_matrix(1.5));
    let aim = camera.forward();
    let sample = (aim * 10. + Vec3::Y * 2.).extend(1.);
    for factor in (2..=10).chain([10, 10]) {
        camera.advance_zoom(true);
        assert!(camera.zoomed());
        let scale = glam::Vec4::new(factor as f32, factor as f32, 1., 1.);
        assert!((camera.relative_matrix(1.5) * sample).abs_diff_eq(world * sample * scale, 1e-5));
        assert!((camera.sky_matrix(1.5) * sample).abs_diff_eq(sky * sample * scale, 1e-5));
    }
    assert_eq!(camera.forward(), aim);
    assert_eq!(camera.hand_fov_degrees(), 70.);
    camera.advance_zoom(false);
    assert!(!camera.zoomed());
    assert_eq!(camera.relative_matrix(1.5), world);
    assert_eq!(camera.sky_matrix(1.5), sky);
}

#[test]
fn zoom_wheel_level_is_remembered() {
    let mut camera = Camera::new(&Terrain::empty());
    camera.scroll_zoom(-3);
    assert_eq!(camera.zoom, 7);
    camera.advance_zoom(false);
    assert_eq!(camera.zoom, 1);
    for _ in 0..10 {
        camera.advance_zoom(true);
    }
    assert_eq!(camera.zoom, 7);
    camera.scroll_zoom(i32::MIN);
    assert_eq!(camera.zoom, 2);
    camera.scroll_zoom(1);
    assert_eq!(camera.zoom, 3);
    camera.scroll_zoom(i32::MAX);
    assert_eq!(camera.zoom, 10);
}

#[test]
fn zoom_smoothing_preserves_total_turn() {
    let mouse_motion = DVec2::new(32., -16.);
    let mut smoothing = MouseSmoothing::default();
    smoothing.push(mouse_motion);
    let mut single_frame = smoothing;
    let first = smoothing.step(Duration::from_millis(10));
    assert!(first.x > 0. && first.x < mouse_motion.x);
    assert!(first.y < 0. && first.y > mouse_motion.y);
    let many_frames = first
        + (0..9)
            .map(|_| smoothing.step(Duration::from_millis(10)))
            .sum::<DVec2>();
    assert!(many_frames.abs_diff_eq(single_frame.step(Duration::from_millis(100)), 1e-12));
    let settled = many_frames + smoothing.step(Duration::from_secs(2));
    assert!(settled.abs_diff_eq(mouse_motion, 1e-12));
    assert_eq!(
        MouseSmoothing::default().step(Duration::from_millis(10)),
        DVec2::ZERO
    );
}

#[test]
fn large_coordinates_stay_smooth() {
    for sign in [-1., 1.] {
        let origin = DVec3::new(sign * 1_000_000., 64., sign * 1_000_000.);
        let mut camera = Camera::new(&Terrain::empty());
        for step in 0..128 {
            let eye = origin + DVec3::new(f64::from(step) / 1024., 0., 0.);
            camera.set_position(eye);
            assert!(camera.precise_position().abs_diff_eq(eye, 1e-9));
            // Match the shader's ordered subtraction, including across a
            // change in the rounded high component of the camera.
            let block = (origin + DVec3::new(2., 0., 2.)).as_vec3();
            let relative = (block - camera.position) - camera.position_low();
            assert!(
                relative
                    .as_dvec3()
                    .abs_diff_eq(block.as_dvec3() - eye, 1e-7)
            );
            assert!(
                camera
                    .network_pose()
                    .feet
                    .abs_diff_eq(eye - DVec3::Y * 1.62, 1e-9)
            );
            for perspective in [Perspective::Rear, Perspective::Front] {
                let view = camera.view(perspective, None);
                assert!(((view.precise_position() - eye).length() - 4.).abs() < 1e-6);
            }
            let stereo = camera.stereo_eye(0.032);
            assert!(((stereo.precise_position() - eye).length() - 0.032).abs() < 1e-8);
        }
    }
}

#[test]
fn sneak_lowers_eye_not_feet() {
    let mut camera = Camera::new(&Terrain::empty());
    let pose = camera.network_pose();
    let eye = camera.position;
    camera.set_eye_dip(0.08);
    let view = camera.view(Perspective::FirstPerson, None);
    assert!((view.position.y - eye.y + camera.forward().y * 0.1 + 0.08).abs() < 1e-5);
    // Picking starts from the same lowered eye the crosshair is drawn from.
    assert!((camera.eye().y - f64::from(eye.y) + 0.08).abs() < 1e-5);
    assert_eq!(camera.network_pose().feet, pose.feet);
    camera.set_eye_dip(0.);
    assert!(
        camera
            .view(Perspective::FirstPerson, None)
            .position
            .abs_diff_eq(eye - camera.forward() * 0.1, 1e-5)
    );
}
#[test]
fn walking_bob_does_not_shift_sky() {
    let mut camera = Camera::new(&Terrain::empty());
    let sky = camera.sky_matrix(1.);
    let world = camera.relative_matrix(1.);
    camera.view_effect = Mat4::from_translation(Vec3::new(0.03, -0.06, 0.));
    assert!(camera.sky_matrix(1.).abs_diff_eq(sky, 1e-6));
    assert!(!camera.relative_matrix(1.).abs_diff_eq(world, 1e-6));
    camera.view_effect *= Mat4::from_rotation_z(0.01);
    assert!(!camera.sky_matrix(1.).abs_diff_eq(sky, 1e-6));
}

#[test]
fn transforms_fov_and_mouse_match_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-camera.json")).unwrap();
    let mut camera = Camera::new(&Terrain::empty());
    assert_eq!(camera.fov, reference["fov"].as_f64().unwrap() as f32);
    let mut submerged = crate::player::Player::new(DVec3::ZERO);
    submerged.submerged = true;
    camera.set_player_effects(&submerged, true);
    assert_eq!(camera.fov, reference["water_fov"].as_f64().unwrap() as f32);
    for sample in reference["cameras"].as_array().unwrap() {
        camera.set_remote(Pose {
            feet: DVec3::new(8.5, 64., 8.5),
            yaw: sample["yaw"].as_f64().unwrap() as f32,
            pitch: sample["pitch"].as_f64().unwrap() as f32,
        });
        let view = camera.view(Perspective::Rear, None);
        let actual = (view.rotation() * Mat4::from_translation(camera.position - view.position))
            .to_cols_array();
        for (i, value) in actual.into_iter().enumerate() {
            assert!(
                (value - sample["matrix"][i].as_f64().unwrap() as f32).abs() < 3e-6,
                "Camera transform {sample}: {i} {value}"
            );
        }
        for corner in 0..8 {
            let (start, end) = camera.obstruction_ray(Perspective::Rear, corner);
            let actual = [start.x, start.y, start.z, end.x, end.y, end.z];
            for (i, value) in actual.into_iter().enumerate() {
                assert!(
                    (value - sample["rays"][corner as usize][i].as_f64().unwrap()).abs() < 0.0006,
                    "Camera probe {sample}: {corner} {i} {value}"
                );
            }
        }
    }
    for sample in reference["mouse"].as_array().unwrap() {
        camera.set_remote(Pose {
            feet: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        });
        camera.look(
            sample["dx"].as_f64().unwrap(),
            sample["dy"].as_f64().unwrap(),
        );
        let pose = camera.network_pose();
        let yaw = sample["yaw"].as_f64().unwrap() as f32;
        assert!(
            crate::entities::shortest_turn(pose.yaw.to_radians(), yaw.to_radians()).abs() < 1e-6
        );
        assert!((pose.pitch - sample["pitch"].as_f64().unwrap() as f32).abs() < 1e-5);
        assert!(camera.matrix(1.).is_finite());
    }
}

#[test]
fn views_cycle_without_moving_aim() {
    let mut camera = Camera::new(&Terrain::empty());
    let pose = Pose {
        feet: DVec3::new(8., 64., 8.),
        yaw: 35.,
        pitch: 25.,
    };
    camera.set_remote(pose);
    let first = camera.view(Perspective::FirstPerson, None);
    let rear = camera.view(Perspective::Rear, None);
    let front = camera.view(Perspective::Front, None);
    assert!(
        first
            .position
            .abs_diff_eq(camera.position - camera.forward() * 0.1, 1e-5)
    );
    assert!(rear.precise_position().abs_diff_eq(
        camera.precise_position() - camera.forward().as_dvec3() * 4.,
        1e-6
    ));
    assert!(front.precise_position().abs_diff_eq(
        camera.precise_position() + camera.forward().as_dvec3() * 4.,
        1e-6
    ));
    assert!(rear.forward().abs_diff_eq(camera.forward(), 1e-6));
    assert!(front.forward().abs_diff_eq(-camera.forward(), 1e-6));
    assert!(camera.network_pose().feet.abs_diff_eq(pose.feet, 1e-5));
    assert!((camera.network_pose().yaw - pose.yaw).abs() < 1e-5);
    assert!((camera.network_pose().pitch - pose.pitch).abs() < 1e-5);
    assert_eq!(Perspective::FirstPerson.next(), Perspective::Rear);
    assert_eq!(Perspective::Rear.next(), Perspective::Front);
    assert_eq!(Perspective::Front.next(), Perspective::FirstPerson);
}

#[test]
fn orbit_goes_all_the_way_round_without_turning_the_player() {
    let mut camera = Camera::new(&Terrain::empty());
    camera.set_remote(Pose {
        feet: DVec3::new(8., 64., 8.),
        yaw: 35.,
        pitch: 25.,
    });
    let (pose, aim, eye) = (camera.network_pose(), camera.forward(), camera.eye());
    // It is turned on where the player's view was.
    for (perspective, like) in [
        (Perspective::FirstPerson, Perspective::Rear),
        (Perspective::Rear, Perspective::Rear),
        (Perspective::Front, Perspective::Front),
    ] {
        let view = camera.orbit_view(camera.orbit(perspective), None);
        let like = camera.view(like, None);
        assert!(view.forward().abs_diff_eq(like.forward(), 1e-6));
        assert!(
            view.precise_position()
                .abs_diff_eq(like.precise_position(), 1e-5)
        );
    }
    // 2400 counts are a whole turn, either way: the camera passes over the player's head and
    // under their feet, always four blocks off, never jumping, and comes back.
    for (dx, dy) in [(8., 0.), (0., 8.), (0., -8.), (-8., 8.)] {
        let start = camera.orbit(Perspective::Rear);
        let mut orbit = start;
        let (mut highest, mut lowest) = (f64::MIN, f64::MAX);
        let mut last = camera.orbit_view(orbit, None);
        for _ in 0..300 {
            orbit.look(dx, dy);
            let view = camera.orbit_view(orbit, None);
            let offset = view.precise_position() - eye;
            assert!((offset.length() - 4.).abs() < 1e-5);
            // The player stays in the middle of the view.
            assert!(
                view.forward()
                    .as_dvec3()
                    .abs_diff_eq(-offset.normalize(), 1e-5)
            );
            assert!((view.precise_position() - last.precise_position()).length() < 0.13);
            assert!(
                view.rotation().abs_diff_eq(last.rotation(), 0.05),
                "the picture jumps"
            );
            (highest, lowest) = (highest.max(offset.y), lowest.min(offset.y));
            last = view;
        }
        if dy != 0. {
            assert!(highest > 3.99 && lowest < -3.99, "{lowest} to {highest}");
        }
        if dx == 0. || dy == 0. {
            assert!(
                last.forward()
                    .abs_diff_eq(camera.orbit_view(start, None).forward(), 1e-3)
            );
        }
    }
    assert_eq!(camera.network_pose().feet, pose.feet);
    assert_eq!(camera.network_pose().yaw, pose.yaw);
    assert_eq!(camera.network_pose().pitch, pose.pitch);
    assert_eq!(camera.forward(), aim);
}

#[test]
fn orbit_turns_with_the_mouse_upside_down_too() {
    let mut camera = Camera::new(&Terrain::empty());
    camera.set_remote(Pose {
        feet: DVec3::new(8., 64., 8.),
        yaw: 0.,
        pitch: 0.,
    });
    for (tip, up) in [(0., 1.), (1200., -1.)] {
        let mut orbit = camera.orbit(Perspective::Rear);
        orbit.look(0., tip);
        let before = camera.orbit_view(orbit, None);
        let seen = before.relative_matrix(1.) * Vec3::Y.extend(0.);
        assert!(seen.y * up > 0., "the sky is {up} up");
        // The mouse moved right looks to the right: what was ahead goes left in the view.
        let ahead = before.forward();
        orbit.look(20., 0.);
        let seen = camera.orbit_view(orbit, None).relative_matrix(1.) * ahead.extend(0.);
        assert!(seen.w > 0. && seen.x < 0.);
        // The right eye of two is the one on the right of the picture.
        let aside = before.stereo_eye(0.032).precise_position() - before.precise_position();
        let seen = before.relative_matrix(1.) * aside.as_vec3().extend(0.);
        assert!(seen.x > 0.);
    }
}

#[test]
fn orbit_pulls_in_at_walls_on_every_side() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    // A room: the eye is at its middle, two blocks and a half from each wall.
    for x in 5..=11 {
        for y in 62..=68 {
            for z in 5..=11 {
                if [x, z].iter().any(|n| [5, 11].contains(n)) || [62, 68].contains(&y) {
                    terrain.set_remote_block(IVec3::new(x, y, z), crate::block::STONE, 0);
                }
            }
        }
    }
    let mut camera = Camera::new(&terrain);
    camera.set_remote(Pose {
        feet: DVec3::new(8.5, 65.5 - 1.62, 8.5),
        yaw: 0.,
        pitch: 0.,
    });
    for turn in 0..16 {
        for tip in 0..16 {
            let mut orbit = camera.orbit(Perspective::Rear);
            // The turn first, the right way up.
            orbit.look(f64::from(turn) * 150., 0.);
            orbit.look(0., f64::from(tip) * 150.);
            let view = camera.orbit_view(orbit, Some(&terrain));
            let at = view.precise_position();
            // Beta's probes let its own rear view 4 mm into a wall, and so this one.
            let inside = (at - camera.eye()).abs().max_element() - 2.5;
            assert!(
                inside < 0.005,
                "turned {turn}, tipped {tip}: {inside} into a wall at {at}"
            );
            assert!((at - camera.eye()).length() > 2.);
        }
    }
}

#[test]
fn third_person_pulls_in_at_walls() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let mut camera = Camera::new(&terrain);
    camera.set_remote(Pose {
        feet: DVec3::new(8.95, 64., 8.5),
        yaw: 0.,
        pitch: 0.,
    });
    // The center ray misses x=9, while the outer corner probes hit it.
    for z in [6, 10] {
        terrain.set_remote_block(IVec3::new(9, 65, z), crate::block::STONE, 0);
    }
    for perspective in [Perspective::Rear, Perspective::Front] {
        let view = camera.view(perspective, Some(&terrain));
        let distance = view.position.distance(camera.position);
        assert!(
            distance > 1.4 && distance < 1.6,
            "{perspective:?}: {distance}"
        );
    }
    // Liquids do not obstruct Beta's camera rays.
    for z in [6, 10] {
        terrain.set_remote_block(IVec3::new(9, 65, z), crate::block::WATER_STILL, 0);
    }
    assert!(
        (camera
            .view(Perspective::Rear, Some(&terrain))
            .position
            .distance(camera.position)
            - 4.)
            .abs()
            < 1e-5
    );
}

/// The mouse is slowed the less the less the view is magnified, from Beta's quarter at the most.
#[test]
fn zoomed_mouse_keeps_up_with_the_magnification() {
    let mut camera = Camera::new(&Terrain::empty());
    assert!((camera.zoom_mouse_factor() - 0.25).abs() < 1e-9);
    let mut last = camera.zoom_mouse_factor();
    for _ in MIN_ZOOM..MAX_ZOOM {
        camera.scroll_zoom(-1);
        assert!(camera.zoom_mouse_factor() > last);
        last = camera.zoom_mouse_factor();
    }
    assert!((0.6..0.7).contains(&last), "{last}");
}
