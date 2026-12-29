//! Entities, players, held items and nameplates.

use super::*;

#[test]
#[ignore = "GPU: captures mounted players, sleeping models/camera, special deaths and FOV settings"]
fn riding_sleeping_death_and_fov_review() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    let bed = IVec3::new(8, 1, 8);
    terrain.set_remote_block(bed, 26, 8);
    terrain.set_remote_block(bed - IVec3::Z, 26, 0);
    let now = Instant::now();
    let mut entities = Entities::default();
    for (id, kind, pos) in [
        (1, Kind::Player("Rider".into()), DVec3::new(5., 1., 8.)),
        (2, Kind::Mob(52), DVec3::new(11., 1., 8.)),
        (3, Kind::Mob(94), DVec3::new(13., 2., 8.)),
        (4, Kind::Player("Sleeper".into()), bed.as_dvec3()),
    ] {
        entities.apply(
            Update::Spawn {
                id,
                kind,
                position: pos,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    entities.tracked.get_mut(&1).unwrap().riding = Some(99);
    entities.tracked.get_mut(&4).unwrap().sleeping = Some(bed);
    for id in [2, 3] {
        entities.apply(Update::Status { id, status: 3 }, now)?;
    }
    let frame_time = now + Duration::from_millis(500);
    entities.advance(frame_time, &terrain);
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (960, 720),
    ))?;
    let mesh =
        crate::entity_mesh::build_world(&entities, frame_time, 0., Some(&terrain), DVec3::ZERO);
    assert!(!mesh.indices.is_empty());
    renderer.replace_entities(&mesh);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 6., 14.), Vec3::new(8., 1.5, 8.));
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pose-environment");
    std::fs::create_dir_all(&dir)?;
    renderer.snapshot(&camera, &dir.join("riding-sleeping-special-deaths.png"))?;
    let sleeping = camera.sleeping_view(&terrain, bed);
    let mut gui = crate::gui::Gui::new(false);
    gui.screen = crate::gui::Screen::Sleep;
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&sleeping, &dir.join("sleep-camera-leave-bed.png"))?;
    gui.screen = crate::gui::Screen::OxideSettings;
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("fov-slider.png"))?;
    renderer.replace_ui(&Mesh::default(), false);
    camera.set_fov(30.);
    renderer.update_camera(&camera);
    let narrow = renderer.capture_image()?;
    camera.set_fov(110.);
    renderer.update_camera(&camera);
    let wide = renderer.capture_image()?;
    assert_ne!(narrow, wide, "FOV slider did not change world projection");
    wide.save(dir.join("fov-110.png"))?;
    narrow.save(dir.join("fov-30.png"))?;
    for _ in 0..9 {
        camera.advance_zoom(true);
    }
    renderer.update_camera(&camera);
    let zoomed = renderer.capture_image()?;
    assert_ne!(zoomed, wide, "Zoom did not magnify the world");
    zoomed.save(dir.join("zoom-10x.png"))?;
    camera.scroll_zoom(-6);
    renderer.update_camera(&camera);
    let adjusted = renderer.capture_image()?;
    assert_ne!(adjusted, wide, "Wheel zoom returned to the normal view");
    assert_ne!(adjusted, zoomed, "Wheel zoom did not change magnification");
    Ok(())
}

#[test]
#[ignore = "GPU: exact full/culled entity comparison, animated poses, large origins and resized targets"]
fn entity_culling_matches_pixels() -> Result<()> {
    use glam::{DVec3, Vec3};
    let (terrain, entities) = crate::entity_mesh::preview();
    let atlas = Atlas::load(None, false)?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (640, 480),
    ))?;
    let mut camera = Camera::new(&terrain);
    let now = std::time::Instant::now();
    for size in [(640, 480), (1280, 720), (320, 640), (1, 1)] {
        renderer.resize(size.0, size.1);
        renderer.resize(0, 0); // minimized windows must keep the last valid target
        assert_eq!(renderer.size, size);
        // Keep every preview model inside Beta's render range (the chicken's is
        // 21.3 blocks), so only frustum culling is compared against the full mesh.
        for (feet, yaw, pitch) in [
            (DVec3::new(8., 2., 20.), 180., 10.),
            (DVec3::new(8., 2., -12.), 0., 0.),
            (DVec3::new(8., 2., 8.), 90., 0.),
        ] {
            camera.set_remote(crate::protocol::Pose { feet, yaw, pitch });
            let origin = camera.precise_position();
            for frame in [0., 0.25, 0.75] {
                let full = crate::entity_mesh::build_world_view(
                    &entities,
                    now,
                    frame,
                    Some(&terrain),
                    origin,
                    camera.forward(),
                );
                renderer.replace_relative_entities(&full, origin);
                renderer.update_camera(&camera);
                let expected = renderer.capture_image()?;
                let (culled, _) = crate::entity_mesh::build_visible_world(
                    &entities,
                    now,
                    frame,
                    Some(&terrain),
                    &camera,
                    size,
                    1.,
                    None,
                );
                renderer.replace_relative_entities(&culled, origin);
                let actual = renderer.capture_image()?;
                assert_eq!(
                    actual.as_raw(),
                    expected.as_raw(),
                    "Entity culling changed pixels: {size:?}, {feet:?}, yaw {yaw}, time {frame}"
                );
            }
        }
    }
    // The relative frustum must retain small models at large world origins.
    let mut distant = crate::entities::Entities::default();
    let offset = DVec3::splat(30_000_000.);
    distant.apply(
        crate::entities::Update::Spawn {
            id: 1,
            kind: crate::entities::Kind::Mob(91),
            position: offset,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    camera.set_remote(crate::protocol::Pose {
        feet: offset + DVec3::new(0., 0., 12.),
        yaw: 180.,
        pitch: 0.,
    });
    renderer.resize(640, 480);
    let (mesh, count) = crate::entity_mesh::build_visible_world(
        &distant,
        now,
        0.,
        None,
        &camera,
        (640, 480),
        1.,
        None,
    );
    assert_eq!(count, 1);
    assert!(
        mesh.vertices
            .iter()
            .all(|v| Vec3::from_array(v.position).length() < 32.)
    );
    Ok(())
}

#[test]
#[ignore = "requires GPU and local Beta assets; validates remote/local combat poses and armor"]
fn player_swings_render() -> Result<()> {
    use crate::{
        camera::Perspective,
        entities::{Entities, Kind, Update},
        inventory::{Inventory, ItemStack},
        protocol::Pose,
    };
    use glam::DVec3;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.sky_color = [0.; 4];
    renderer.fog_color = [0.; 4];
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    let pose = Pose {
        feet: DVec3::ZERO,
        yaw: 0.,
        pitch: 0.,
    };
    camera.set_remote(pose);
    let now = std::time::Instant::now();
    let dir = root.join(".local/screenshots/combat-camera");
    std::fs::create_dir_all(&dir)?;
    let mut inventory = Inventory::default();
    for (i, id) in [306, 307, 308, 309].into_iter().enumerate() {
        inventory.slots[5 + i] = Some(ItemStack {
            id,
            count: 1,
            damage: 0,
        });
    }
    for (name, perspective, is_local) in [
        ("remote", Perspective::Front, false),
        ("local-rear", Perspective::Rear, true),
        ("local-front", Perspective::Front, true),
    ] {
        let mut entities = Entities::default();
        if is_local {
            entities.update_local("Local", pose, false, now);
        } else {
            entities.apply(
                Update::Spawn {
                    id: 0,
                    kind: Kind::Player("Remote".into()),
                    position: DVec3::ZERO,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Default::default(),
                },
                now,
            )?;
        }
        entities.apply(Update::Swing(0), now)?;
        let view = camera.view(perspective, None);
        let origin = view.precise_position();
        let mut strip = image::RgbaImage::new(640 * 5, 480);
        for (i, ms) in [0, 125, 225, 325, 525].into_iter().enumerate() {
            let at = now + std::time::Duration::from_millis(ms);
            if is_local {
                entities.update_local("Local", pose, false, at);
            } else {
                entities.advance(at, &terrain);
            }
            let mut mesh = crate::entity_mesh::build_world(&entities, at, 0., None, origin);
            if is_local {
                mesh.append(crate::entity_mesh::local_armor(
                    &entities, &inventory, at, None, origin,
                ));
            }
            renderer.replace_relative_entities(&mesh, origin);
            renderer.update_camera(&view);
            let actual = renderer.capture_image()?;
            if ms == 225 {
                let mut idle = Entities::default();
                if is_local {
                    idle.update_local("Local", pose, false, now);
                    idle.update_local("Local", pose, false, at);
                } else {
                    idle.apply(
                        Update::Spawn {
                            id: 0,
                            kind: Kind::Player("Remote".into()),
                            position: DVec3::ZERO,
                            yaw: 0.,
                            pitch: 0.,
                            metadata: Default::default(),
                        },
                        now,
                    )?;
                    idle.advance(at, &terrain);
                }
                let mut mesh = crate::entity_mesh::build_world(&idle, at, 0., None, origin);
                if is_local {
                    mesh.append(crate::entity_mesh::local_armor(
                        &idle, &inventory, at, None, origin,
                    ));
                }
                renderer.replace_relative_entities(&mesh, origin);
                let baseline = renderer.capture_image()?;
                let changed = actual
                    .pixels()
                    .zip(baseline.pixels())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    changed > 200,
                    "{name} swing/armor did not change rendered model: {changed}"
                );
            }
            image::imageops::overlay(&mut strip, &actual, i as i64 * 640, 0);
        }
        assert_eq!(
            entities.tracked[&0].attack_progress(now + std::time::Duration::from_millis(525)),
            0.
        );
        strip.save(dir.join(format!("{name}-swing.png")))?;
    }
    // Pitch poles must render without the look-at singularity at +/-90 degrees.
    for pitch in [-90., 90.] {
        camera.set_remote(Pose { pitch, ..pose });
        renderer.update_camera(&camera.view(Perspective::Front, None));
        assert!(renderer.capture_image()?.dimensions() == (640, 480));
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU; validates local skin, cursor tracking and both third-person views"]
fn third_person_and_cursor_skin_render() -> Result<()> {
    use crate::{camera::Perspective, hud::Hud, inventory::Inventory, player_appearance::Look};
    use glam::DVec3;
    let atlas = Atlas::load(None, true)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 720)))?;
    renderer.sky_color = [0.; 4];
    renderer.fog_color = [0.; 4];
    let mut skin = image::RgbaImage::new(64, 64);
    for [x, y, w, h] in [
        [0, 0, 32, 16],
        [16, 16, 24, 16],
        [40, 16, 16, 16],
        [0, 16, 16, 16],
        [32, 48, 16, 16],
        [16, 48, 16, 16],
    ] {
        for py in y..y + h {
            for px in x..x + w {
                skin.put_pixel(px, py, image::Rgba([220, 120, 40, 255]));
            }
        }
    }
    for y in 8..16 {
        for x in 8..16 {
            skin.put_pixel(x, y, image::Rgba([20, 240, 30, 255]));
        }
    }
    for y in 8..16 {
        for x in 24..32 {
            skin.put_pixel(x, y, image::Rgba([30, 40, 240, 255]));
        }
    }
    renderer.upload_player_texture(4, &skin);
    let look = Look {
        layer: 4,
        cape: false,
        modern: true,
        slim: true,
    };
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.set_remote(crate::protocol::Pose {
        feet: DVec3::ZERO,
        yaw: 0.,
        pitch: 0.,
    });
    let inventory = Inventory::default();
    let now = std::time::Instant::now();
    let mut local = crate::entities::Entities::default();
    local.update_local("Local", camera.network_pose(), false, now);
    let appearances = crate::player_appearance::Appearances::fixture(&[("Local", look)]);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/third-person");
    std::fs::create_dir_all(&dir)?;
    let count = |img: &image::RgbaImage, channel: usize| {
        img.pixels()
            .filter(|p| {
                p[channel] > 70
                    && p[channel] > p[(channel + 1) % 3].saturating_mul(2)
                    && p[channel] > p[(channel + 2) % 3].saturating_mul(2)
            })
            .count()
    };
    for (perspective, channel, name) in [
        (Perspective::Rear, 2, "rear"),
        (Perspective::Front, 1, "front"),
    ] {
        let view = camera.view(perspective, None);
        let origin = view.precise_position();
        let mesh = crate::entity_mesh::build_world_appearance(
            &local,
            now,
            0.,
            None,
            origin,
            view.forward(),
            Some(&appearances),
        );
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&view);
        let image = renderer.capture_image()?;
        assert!(count(&image, channel) > 100, "Missing {name} of skin");
        image.save(dir.join(format!("{name}.png")))?;
    }
    // The 360 camera: half a turn round sees the face as the front view does, and half a turn
    // over the top sees it too, upside down.
    for (dx, dy, channel, upright, name) in [
        (600., 0., 2, None, "orbit-side"),
        (1200., 0., 1, Some(true), "orbit-round"),
        (0., 400., 2, None, "orbit-above"),
        (0., 1200., 1, Some(false), "orbit-over"),
        (0., -400., 2, None, "orbit-below"),
    ] {
        let mut orbit = camera.orbit(Perspective::Rear);
        orbit.look(dx, dy);
        let view = camera.orbit_view(orbit, None);
        let origin = view.precise_position();
        let mesh = crate::entity_mesh::build_world_appearance(
            &local,
            now,
            0.,
            None,
            origin,
            view.forward(),
            Some(&appearances),
        );
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&view);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        let Some(upright) = upright else {
            assert!(image.pixels().filter(|p| p[0] > 70).count() > 1000);
            continue;
        };
        assert!(count(&image, channel) > 100, "Missing face in {name}");
        // The face is over the body, or under it with the view upside down.
        let middle = |of: &dyn Fn(&image::Rgba<u8>) -> bool| {
            let rows: Vec<u32> = (image.enumerate_pixels())
                .filter(|(_, _, p)| of(p))
                .map(|(_, y, _)| y)
                .collect();
            rows.iter().sum::<u32>() / rows.len().max(1) as u32
        };
        let face = middle(&|p| p[1] > 70 && p[1] > p[0].saturating_mul(2));
        let body = middle(&|p| p[0] > 70 && p[0] > p[1]);
        assert_eq!(face < body, upright, "{name}: face {face}, body {body}");
    }
    renderer.replace_entities(&Mesh::default());
    let mut inventory = inventory;
    inventory.open_player();
    let mut hud = Hud::new(20);
    hud.look = Some(look);
    hud.third_person = true;
    // Exercise replace_ui, the live window's final HUD upload path.
    let mut captures = Vec::new();
    for (cursor, name) in [
        ([369., 186.], "inventory-center"),
        ([69., 186.], "inventory-left"),
        ([669., 186.], "inventory-right"),
        ([369., 30.], "inventory-up"),
        ([369., 630.], "inventory-down"),
    ] {
        hud.cursor = cursor;
        let (mesh, _) = hud.build(&inventory, (960, 720), &atlas.ui.glyph_widths, None);
        assert!(mesh.vertices.iter().any(|v| v.mode == 15. && v.tile == 4));
        renderer.replace_ui(&mesh, true);
        let image = renderer.capture_image()?;
        assert!(count(&image, 1) > 20, "Inventory lost the local skin");
        image.save(dir.join(format!("{name}.png")))?;
        captures.push(image);
    }
    for image in &captures[1..] {
        assert_ne!(image, &captures[0], "Cursor did not change portrait");
    }
    // Hurt, the inventory's player reddens like the one in the world; the skin stays.
    let mut feedback = crate::damage_feedback::DamageFeedback::default();
    feedback.hurt(now);
    local.set_local_damage(&feedback, now);
    hud.cursor = [369., 186.];
    let player = local.tracked.get(&0);
    let (mesh, _) = hud.build(&inventory, (960, 720), &atlas.ui.glyph_widths, player);
    assert!(mesh.vertices.iter().any(|v| v.mode == 79. && v.tile == 4));
    renderer.replace_ui(&mesh, true);
    let image = renderer.capture_image()?;
    image.save(dir.join("inventory-hurt.png"))?;
    let reddened = image
        .pixels()
        .zip(captures[0].pixels())
        .filter(|(hurt, plain)| plain[1] > 100 && hurt[1] > 40 && hurt[0] > plain[0] + 30)
        .count();
    assert!(reddened > 20, "The hurt player lost its skin: {reddened}");
    let reference_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/reference-path.txt");
    if reference_path.exists() {
        let reference = std::fs::read_to_string(reference_path)?;
        let beta_atlas = Atlas::load(Some(Path::new(reference.trim())), false)?;
        let mut beta = pollster::block_on(Renderer::new(
            None,
            &Mesh::default(),
            &beta_atlas,
            (960, 720),
        ))?;
        beta.update_camera(&camera);
        let mut hud = Hud::new(20);
        for (cursor, name) in [
            ([369., 186.], "beta-inventory-center"),
            ([69., 186.], "beta-inventory-left"),
            ([669., 186.], "beta-inventory-right"),
            ([369., 30.], "beta-inventory-up"),
            ([369., 630.], "beta-inventory-down"),
        ] {
            hud.cursor = cursor;
            let (mesh, _) = hud.build(&inventory, (960, 720), &beta_atlas.ui.glyph_widths, None);
            beta.replace_ui(&mesh, true);
            beta.capture_image()?
                .save(dir.join(format!("{name}.png")))?;
        }
    }
    renderer.update_overlay(
        &hud,
        &Inventory::default(),
        &crate::first_person::FirstPerson::default(),
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    assert_eq!(
        renderer.hand.count, 0,
        "First-person hand visible in third person"
    );
    assert!(renderer.crosshair.count > 0);
    Ok(())
}

#[test]
#[ignore = "GPU: verifies local selected items in both third-person views"]
fn local_third_person_selected_items_render() -> Result<()> {
    use crate::{camera::Perspective, entities::Entities, inventory::ItemStack, terrain::Terrain};
    use glam::DVec3;
    let now = std::time::Instant::now();
    let terrain = Terrain::empty();
    let mut local = Entities::default();
    let pose = crate::protocol::Pose {
        feet: DVec3::new(8., 2., 8.),
        yaw: 0.,
        pitch: 0.,
    };
    local.update_local("Local", pose, false, now);
    let mut camera = Camera::new(&terrain);
    camera.set_remote(pose);
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/local-held-items");
    std::fs::create_dir_all(&dir)?;
    for (side, name) in [(Perspective::Rear, "rear"), (Perspective::Front, "front")] {
        let view = camera.view(side, None);
        let origin = view.precise_position();
        local.set_local_held(None);
        renderer.replace_relative_entities(
            &crate::entity_mesh::build_world(&local, now, 0., None, origin),
            origin,
        );
        renderer.update_camera(&view);
        let empty = renderer.capture_image()?;
        for id in [1, 267, 261, 322] {
            local.set_local_held(Some(ItemStack {
                id,
                count: 1,
                damage: 0,
            }));
            let mesh = crate::entity_mesh::build_world(&local, now, 0., None, origin);
            assert!(mesh.vertices.iter().any(|v| v.mode == 17. || v.mode == 0.));
            renderer.replace_relative_entities(&mesh, origin);
            renderer.update_camera(&view);
            let held = renderer.capture_image()?;
            assert!(held != empty, "local item {id} absent in {name}");
            held.save(dir.join(format!("{name}-{id}.png")))?;
        }
        local.set_local_held(None);
        renderer.replace_relative_entities(
            &crate::entity_mesh::build_world(&local, now, 0., None, origin),
            origin,
        );
        renderer.update_camera(&view);
        assert!(renderer.capture_image()? == empty);
    }
    Ok(())
}

#[test]
#[ignore = "GPU: verifies Beta additive red flash, corpse rotation and death particles"]
fn mob_death_and_damage_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, Vec3};
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let center = DVec3::new(8., 2., 8.);
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(90),
            position: center,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let mut atlas = vanilla_test_atlas()?;
    let original_pig = atlas.skins[crate::assets::Skin::Pig as usize].clone();
    let (width, height) = original_pig.dimensions();
    atlas.skins[crate::assets::Skin::Pig as usize] =
        image::RgbaImage::from_pixel(width, height, image::Rgba([64, 192, 128, 255]));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(11., 4., 13.), Vec3::new(8., 2.5, 8.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., None, origin),
        origin,
    );
    renderer.update_camera(&camera);
    let base = renderer.capture_image()?;
    entities.apply(Update::Status { id: 1, status: 2 }, now)?;
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., None, origin),
        origin,
    );
    renderer.update_camera(&camera);
    let hurt = renderer.capture_image()?;
    let mut checked = 0;
    for (a, b) in base.pixels().zip(hurt.pixels()) {
        if a != b {
            let lit = (f32::from(a[1]) / 192. * 255.).min(255.);
            let expected = [
                f32::from(a[0]) * 0.6 + lit * 0.4,
                f32::from(a[1]) * 0.6,
                f32::from(a[2]) * 0.6,
            ];
            for channel in 0..3 {
                assert!(
                    (f32::from(b[channel]) - expected[channel]).abs() <= 3.,
                    "damage colour: {:?} -> {:?}, expected {:?}",
                    a,
                    b,
                    expected
                );
            }
            checked += 1;
        }
    }
    assert!(checked > 500, "damage flash did not reach the GPU");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mob-death");
    std::fs::create_dir_all(&dir)?;
    base.save(dir.join("base-colour-fixture.png"))?;
    hurt.save(dir.join("hurt-colour-fixture.png"))?;
    atlas.skins[crate::assets::Skin::Pig as usize] = original_pig;
    renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., None, origin),
        origin,
    );
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(dir.join("hurt-vanilla.png"))?;
    entities.apply(Update::Status { id: 1, status: 3 }, now)?;
    for ms in [150, 400, 650, 1000] {
        let at = now + Duration::from_millis(ms);
        entities.advance(at, &terrain);
        renderer.replace_relative_entities(
            &crate::entity_mesh::build_world(&entities, at, 0., None, origin),
            origin,
        );
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        assert!(image != hurt);
        image.save(dir.join(format!("death-{ms}.png")))?;
    }
    entities.advance(now + Duration::from_millis(1050), &terrain);
    assert!(entities.tracked.is_empty());
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);
    let empty = renderer.capture_image()?;
    let mut particles = crate::ambient_particles::Ambient::default();
    for burst in std::mem::take(&mut entities.death_bursts) {
        particles.death_burst(burst, 0);
    }
    particles.advance(0.05, &terrain, origin);
    renderer
        .replace_relative_particles(&particles.build(&terrain, origin, camera.forward()), origin);
    renderer.update_camera(&camera);
    let puffs = renderer.capture_image()?;
    assert!(puffs != empty);
    puffs.save(dir.join("death-particles.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: checks remote armour, held items, skeleton bows and equipment removal"]
fn remote_equipment_renders_and_clears() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        inventory::ItemStack,
        terrain::Terrain,
    };
    use glam::{DVec3, Vec3};
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    for (id, kind) in [
        (0, Kind::Player("Armoured".into())),
        (1, Kind::Mob(51)),
        (2, Kind::Mob(57)),
    ] {
        entities.apply(
            Update::Spawn {
                id,
                kind,
                position: DVec3::X * f64::from(id) * 2.,
                yaw: std::f32::consts::PI,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    for (slot, id) in [(0, 267), (1, 313), (2, 312), (3, 311), (4, 310)] {
        entities.apply(
            Update::Equipment {
                id: 0,
                slot,
                stack: Some(ItemStack {
                    id,
                    count: 1,
                    damage: 0,
                }),
            },
            now,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (800, 600)))?;
    let mut camera = Camera::new(&Terrain::empty());
    camera.look_at(Vec3::new(7., 3., 8.), Vec3::new(2., 1., 0.));
    let origin = camera.precise_position();
    let mesh = crate::entity_mesh::build_world(&entities, now, 0., None, origin);
    assert!(mesh.vertices.iter().any(|v| v.mode == 17.));
    renderer.replace_relative_entities(&mesh, origin);
    renderer.update_camera(&camera);
    let equipped = renderer.capture_image()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/equipment");
    std::fs::create_dir_all(&dir)?;
    equipped.save(dir.join("equipped.png"))?;
    entities.apply(Update::Swing(0), now)?;
    let at = now + Duration::from_millis(225);
    entities.advance(at, &Terrain::empty());
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, at, 0., None, origin),
        origin,
    );
    renderer.update_camera(&camera);
    let swinging = renderer.capture_image()?;
    assert!(swinging != equipped);
    swinging.save(dir.join("swinging.png"))?;
    for id in 0..3 {
        for slot in 0..5 {
            entities.apply(
                Update::Equipment {
                    id,
                    slot,
                    stack: None,
                },
                now,
            )?;
        }
    }
    let mesh = crate::entity_mesh::build_world(&entities, now, 0., None, origin);
    assert!(!mesh.vertices.iter().any(|v| v.mode == 17.));
    renderer.replace_relative_entities(&mesh, origin);
    renderer.update_camera(&camera);
    let empty = renderer.capture_image()?;
    assert!(
        equipped
            .pixels()
            .zip(empty.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 100
    );
    empty.save(dir.join("unequipped.png"))?;
    Ok(())
}

#[test]
#[ignore = "requires a working GPU; validates texture sheet selection under perspective"]
fn held_item_material_selector_is_flat() -> Result<()> {
    let mut atlas = Atlas::load(None, true)?;
    atlas.ui.layers[1] = image::RgbaImage::from_pixel(256, 256, image::Rgba([0, 255, 255, 255]));
    atlas.ui.layers[2] = image::RgbaImage::from_pixel(256, 256, image::Rgba([255, 0, 255, 255]));
    let terrain = crate::terrain::Terrain::empty();
    let camera = Camera::new(&terrain);
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 720)))?;
    let mut hand = crate::first_person::FirstPerson::default();
    for _ in 0..12 {
        hand.advance(
            0.05,
            glam::Vec3::ZERO,
            false,
            Some(crate::inventory::ItemStack {
                id: 287,
                count: 1,
                damage: 0,
            }),
        );
    }
    upload_mesh(&r.device, &r.queue, &mut r.hand, &hand.build());
    r.update_camera(&camera);
    let image = r.capture_image()?;
    let mut right = 0;
    let mut wrong = 0;
    for p in image.pixels() {
        if p[0] > 180 && p[1] < 20 && p[2] > 180 {
            right += 1;
        }
        if p[0] < 20 && p[1] > 180 && p[2] > 180 {
            wrong += 1;
        }
    }
    anyhow::ensure!(
        right > 1000 && wrong == 0,
        "Held item sampled wrong sheet: items={right},icons={wrong}"
    );
    Ok(())
}

#[test]
#[ignore = "requires a working GPU"]
fn skin_layers_and_mesh_clearing() -> Result<()> {
    let mut skin = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 255, 255]));
    for y in 0..16 {
        for x in 0..16 {
            skin.put_pixel(
                4 + x,
                8 + y,
                image::Rgba([(x * 16) as u8, (y * 16) as u8, 64, 255]),
            );
        }
    }
    let atlas = Atlas {
        animations: Vec::new(),
        missing_textures: false,
        #[cfg(debug_assertions)]
        material_maps: Default::default(),
        pack_icons: Default::default(),
        colors: Default::default(),
        ui: Default::default(),
        pixels: image::RgbaImage::new(256, 256),
        source: "skin GPU fixture".into(),
        skins: vec![
            image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 255, 0, 255])),
            skin,
        ],
    };
    let vertices = [
        ([-1., -1., 0.], [0., 1.]),
        ([1., -1., 0.], [1., 1.]),
        ([1., 1., 0.], [1., 0.]),
        ([-1., 1., 0.], [0., 0.]),
    ]
    .map(|(position, uv)| Vertex {
        #[cfg(debug_assertions)]
        prism: Default::default(),
        position_low: [0.; 3],
        position,
        uv,
        tint: [1.; 3],
        shade: 1.,
        mode: 3.,
        tile: crate::entity_mesh::skin_rectangle(crate::assets::Skin::Pig, [4, 8, 16, 16]),
    })
    .to_vec();
    let mesh = Mesh {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
    renderer.replace_entities(&mesh);
    let uniform = CameraUniform {
        matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        inverse_matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        relative_matrix: glam::Mat4::from_translation(glam::Vec3::new(0., 0., 0.5))
            .to_cols_array_2d(),
        entity_offset: [0.; 4],
        position: [0.; 4],
        position_low: [0.; 4],
        viewport: [256., 256., 64., 256.],
        sky: [0.; 4],
        fog: [0.; 4],
    };
    renderer
        .queue
        .write_buffer(&renderer.uniform, 0, bytemuck::bytes_of(&uniform));
    let image = renderer.capture_image()?;
    for (x, y, pixel) in image.enumerate_pixels() {
        for (got, want) in
            pixel
                .0
                .into_iter()
                .zip([(x / 16 * 16) as u8, (y / 16 * 16) as u8, 64, 255])
        {
            assert!(got.abs_diff(want) <= 1, "Skin texel mismatch at {x}/{y}");
        }
    }
    renderer.replace_entities(&Mesh::default());
    let cleared = renderer.capture_image()?;
    assert_ne!(cleared.get_pixel(128, 128), image.get_pixel(128, 128));
    renderer.replace_entities(&mesh);
    assert_eq!(renderer.capture_image()?, image);
    Ok(())
}

#[test]
#[ignore = "requires a working GPU; compares cuboid pixels with original Java vertex/UV data"]
fn model_uvs_match_java() -> Result<()> {
    use glam::Vec3;
    let mut atlas = Atlas::load(None, true)?;
    atlas.skins[0] = image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba([
            (x * 3 + 7) as u8,
            (y * 5) as u8,
            ((x * 17 + y * 11) % 256) as u8,
            255,
        ])
    });
    let reference: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../data/vanilla-model-boxes.json"
    ))?;
    for index in [0, 27, 72, 143] {
        let case = &reference["cases"][index];
        let mut actual = crate::entity_mesh::cuboid_reference_mesh(case);
        for vertex in &mut actual.vertices {
            vertex.position = (Vec3::from_array(vertex.position) / 16.).to_array();
            vertex.shade = 1.;
        }
        let mut expected = Mesh::default();
        for face in case["faces"].as_array().unwrap() {
            let base = expected.vertices.len() as u32;
            for vertex in face.as_array().unwrap() {
                expected.vertices.push(Vertex {
                    #[cfg(debug_assertions)]
                    prism: Default::default(),
                    position_low: [0.; 3],
                    position: [
                        (-vertex[5].as_f64().unwrap() / 16.) as f32,
                        ((24. - vertex[6].as_f64().unwrap()) / 16.) as f32,
                        (vertex[7].as_f64().unwrap() / 16.) as f32,
                    ],
                    uv: [
                        (vertex[3].as_f64().unwrap() * 64. / 63.) as f32,
                        vertex[4].as_f64().unwrap() as f32,
                    ],
                    tile: crate::entity_mesh::skin_rectangle(
                        crate::assets::Skin::Player,
                        [0, 0, 63, 32],
                    ),
                    mode: 3.,
                    tint: [1.; 3],
                    shade: 1.,
                });
            }
            expected
                .indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let center = actual
            .vertices
            .iter()
            .map(|v| Vec3::from_array(v.position))
            .sum::<Vec3>()
            / 24.;
        let mut camera = Camera::new(&crate::terrain::Terrain::empty());
        let mut renderer =
            pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
        for direction in [
            Vec3::new(3., 0.6, 0.9),
            Vec3::new(-3., 0.6, 0.9),
            Vec3::new(0.9, 3., 0.6),
            Vec3::new(0.9, -3., 0.6),
            Vec3::new(0.9, 0.6, 3.),
            Vec3::new(0.9, 0.6, -3.),
        ] {
            camera.look_at(center + direction, center);
            renderer.replace_entities(&Mesh::default());
            renderer.update_camera(&camera);
            let background = renderer.capture_image()?;
            renderer.replace_entities(&actual);
            let rendered = renderer.capture_image()?;
            assert!(
                rendered
                    .pixels()
                    .zip(background.pixels())
                    .filter(|(a, b)| a != b)
                    .count()
                    > 100,
                "Original Java UV check did not put the model in view: case {index}, {direction:?}"
            );
            renderer.replace_entities(&expected);
            let original = renderer.capture_image()?;
            let different = rendered
                .pixels()
                .zip(original.pixels())
                .filter(|(a, b)| a.0.iter().zip(b.0).any(|(&a, b)| a.abs_diff(b) > 1))
                .count();
            assert!(
                different <= 16,
                "Original Java UV mismatch: case {index}, view {direction:?}, {different} pixels"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU and local Vanilla 173 assets; saves model orientation review captures"]
fn model_orientation_review_captures() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        first_person::FirstPerson,
        hud::Hud,
        inventory::{Inventory, ItemStack},
    };
    use glam::{DVec3, Vec3};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let atlas = vanilla_test_atlas()?;
    let dir = root.join(".local/screenshots/model-mapping");
    std::fs::create_dir_all(&dir)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (800, 600)))?;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    for (kind, name) in [
        (Kind::Mob(92), "cow"),
        (Kind::Player("Local".into()), "player"),
    ] {
        let now = std::time::Instant::now();
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind,
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        renderer.replace_entities(&crate::entity_mesh::build(&entities, now, 0.));
        for (position, side) in [
            (Vec3::new(0., 1.4, 3.2), "front"),
            (Vec3::new(0., 1.4, -3.2), "back"),
            (Vec3::new(3.2, 1.4, 0.), "left"),
            (Vec3::new(-3.2, 1.4, 0.), "right"),
        ] {
            camera.look_at(position, Vec3::new(0., 1., 0.));
            renderer.snapshot(&camera, &dir.join(format!("{name}-{side}.png")))?;
        }
    }
    renderer.replace_entities(&Mesh::default());
    let mut inventory = Inventory::default();
    inventory.open_player();
    let hud = Hud::new(20);
    for (slot, id) in [(36, 35), (37, 5), (38, 4)] {
        inventory.set_slot(
            0,
            slot,
            Some(ItemStack {
                id,
                count: 1,
                damage: 0,
            }),
        );
    }
    let (ui, _) = hud.build(&inventory, (800, 600), &atlas.ui.glyph_widths, None);
    renderer.replace_ui(&ui, true);
    renderer.snapshot(&camera, &dir.join("inventory-player.png"))?;
    for (slot, id) in [(5, 310), (6, 311), (7, 312), (8, 313)] {
        inventory.slots[slot] = Some(ItemStack {
            id,
            count: 1,
            damage: 0,
        });
    }
    let (ui, _) = hud.build(&inventory, (800, 600), &atlas.ui.glyph_widths, None);
    renderer.replace_ui(&ui, true);
    renderer.snapshot(&camera, &dir.join("inventory-armour.png"))?;
    let mut inventory = Inventory::default();
    let mut hand = FirstPerson::default();
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.snapshot(&camera, &dir.join("bare-hand.png"))?;
    inventory.slots[36] = Some(ItemStack {
        id: 58,
        count: 1,
        damage: 0,
    });
    for _ in 0..12 {
        hand.advance(0.05, Vec3::ZERO, false, inventory.held());
    }
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.snapshot(&camera, &dir.join("held-workbench.png"))?;
    Ok(())
}

#[test]
#[ignore = "requires GPU; checks layered sheep draw-order independence near/far and at large coordinates"]
fn layered_entities_keep_depth() -> Result<()> {
    use crate::{
        assets::Skin,
        entities::{Entities, Kind, Update},
    };
    use glam::{DVec3, Vec3};
    let mut atlas = Atlas::load(None, true)?;
    atlas.skins[Skin::Sheep as usize] =
        image::RgbaImage::from_pixel(64, 64, image::Rgba([120, 60, 30, 255]));
    atlas.skins[Skin::SheepFur as usize] =
        image::RgbaImage::from_pixel(64, 64, image::Rgba([240, 240, 240, 255]));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.sky_color = [0.; 4];
    renderer.fog_color = [0.; 4];
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    let now = std::time::Instant::now();
    for kind in [Kind::Mob(91), Kind::Player("Depth_Test".into())] {
        let mut reference_images = Vec::new();
        for offset in [0., 16384., 1048576., 30000000.] {
            let origin = DVec3::new(offset, 64., -offset);
            let mut entities = Entities::default();
            entities.apply(
                Update::Spawn {
                    id: 1,
                    kind: kind.clone(),
                    position: origin,
                    yaw: 0.4,
                    pitch: 0.23,
                    metadata: Default::default(),
                },
                now,
            )?;
            for (i, distance) in [4., 16., 64., 128.].into_iter().enumerate() {
                let target = origin.as_vec3() + Vec3::Y;
                camera.look_at(
                    target + Vec3::new(distance * 0.5, distance * 0.125, distance),
                    target,
                );
                let view_origin = camera.precise_position();
                let mesh = crate::entity_mesh::build_world(&entities, now, 0., None, view_origin);
                let mut reversed = mesh.clone();
                reversed.indices = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .rev()
                    .flatten()
                    .copied()
                    .collect();
                renderer.replace_relative_entities(&mesh, view_origin);
                renderer.update_camera(&camera);
                let forward = renderer.capture_image()?;
                renderer.replace_relative_entities(&reversed, view_origin);
                let backward = renderer.capture_image()?;
                let different = forward
                    .pixels()
                    .zip(backward.pixels())
                    .filter(|(a, b)| a != b)
                    .count();
                println!("draw-order difference pixels: {different}");
                assert!(
                    different == 0,
                    "Layer depth depends on draw order: {kind:?}, offset={offset}, distance={distance}, different={different}"
                );
                if offset == 0. {
                    reference_images.push(forward);
                } else {
                    assert!(
                        forward == reference_images[i],
                        "World coordinates changed the model: {kind:?}, offset={offset}, distance={distance}"
                    );
                }
                println!(
                    "entity depth: {kind:?} offset={offset} distance={distance}: draw order and origin pixels match"
                );
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: renders generic Mob and Monster/Steve disguise models"]
fn disguise_renders_default_skin() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::{DVec3, Vec3};
    let mut atlas = Atlas::load(None, true)?;
    atlas.skins[crate::assets::Skin::Player as usize] =
        image::RgbaImage::from_fn(64, 64, |x, y| {
            image::Rgba(if y >= 32 || (x >= 32 && y < 16) {
                [0; 4]
            } else {
                [40, 220, 80, 255]
            })
        });
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(2., 1.6, -4.), Vec3::Y);
    let origin = camera.precise_position();
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/monster-disguise");
    std::fs::create_dir_all(&dir)?;
    for (kind, name) in [(48, "mob"), (49, "monster")] {
        entities.apply(
            Update::Spawn {
                id: 7,
                kind: Kind::Mob(kind),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        let mesh = crate::entity_mesh::build_world_appearance(
            &entities,
            now,
            0.,
            None,
            origin,
            camera.forward(),
            None,
        );
        renderer.replace_relative_entities(&mesh, origin);
        renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
        let pixels = renderer.capture_image()?;
        assert!(
            pixels
                .pixels()
                .filter(|p| u16::from(p[1]) > u16::from(p[0]) * 2
                    && u16::from(p[1]) > u16::from(p[2]) * 2)
                .count()
                > 100,
            "{name} must display the default skin instead of the purple placeholder"
        );
    }
    Ok(())
}

#[test]
#[ignore = "GPU: Hydra classic walking and standard fallback with skin, cloak and armor"]
fn hydra_classic_appearance_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, LivingPose, Update},
        player_appearance::{Appearances, Look},
    };
    use glam::{DVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 720)))?;
    renderer.upload_player_texture(
        0,
        &image::RgbaImage::from_pixel(64, 64, image::Rgba([220, 120, 60, 255])),
    );
    renderer.upload_player_texture(
        1,
        &image::RgbaImage::from_pixel(64, 64, image::Rgba([30, 80, 220, 255])),
    );
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("Hydra".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    entities.pose(
        1,
        LivingPose {
            yaw: (0., 0.),
            pitch: (0., 0.),
            body_yaw: (0., 0.),
            limb_phase: (3., 3.),
            limb_amount: (0.7, 0.7),
            hurt: 0,
            death: None,
            flags: 0,
            health: 20,
            squish: (0., 0.),
            squid: [(0., 0.); 3],
            fuse: 0,
            wolf: (false, (0., 0.), false),
            powered: false,
            shown: Default::default(),
        },
    );
    entities.tracked.get_mut(&1).unwrap().equipment[3] = Some(crate::inventory::ItemStack {
        id: 307,
        count: 1,
        damage: 0,
    });
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(2.6, 1.9, -4.), Vec3::new(0., 1., 0.));
    let origin = camera.precise_position();
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/hydra-appearance");
    std::fs::create_dir_all(&dir)?;
    let mut normal = None;
    let looks = Appearances::fixture(&[(
        "Hydra",
        Look {
            layer: 0,
            cape: true,
            modern: true,
            slim: false,
        },
    )]);
    for (classic, name) in [(false, "standard"), (true, "classic")] {
        entities.tracked.get_mut(&1).unwrap().classic_walk = classic;
        let mesh = crate::entity_mesh::build_world_appearance(
            &entities,
            now,
            0.,
            None,
            origin,
            camera.forward(),
            Some(&looks),
        );
        renderer.replace_relative_entities(&mesh, origin);
        renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
        let pixels = renderer.capture_image()?;
        if let Some(normal) = &normal {
            assert!(
                normal != &pixels,
                "classic walk must change the rendered pose"
            );
        } else {
            normal = Some(pixels);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU; checks nametag glyph and background depth against Fast/Fancy clouds"]
fn nameplates_keep_depth_against_clouds() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::{DVec3, Vec3};

    let mut atlas = Atlas::load(None, true)?;
    atlas.ui.layers[11] = image::RgbaImage::from_pixel(256, 256, image::Rgba([255; 4]));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.sky_color = [0.; 4];
    renderer.fog_color = [0.; 4];
    renderer.atmosphere.color = [0., 1., 0.];
    renderer.atmosphere.sun_and_moon.count = 0;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(0., 2.3, 4.), Vec3::new(0., 2.3, 0.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);

    let mut entities = Entities::default();
    let now = std::time::Instant::now();
    entities.apply(
        Update::Spawn {
            id: 1,
            // The preview atlas provides numeric glyphs without installed assets.
            kind: Kind::Player("1234567".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/nameplate-clouds");
    std::fs::create_dir_all(&dir)?;
    for sneak in [false, true] {
        entities
            .tracked
            .get_mut(&1)
            .unwrap()
            .metadata
            .insert(0, if sneak { 2 } else { 0 });
        let (ghost, visible) = crate::nameplates::build(
            &entities,
            now,
            origin,
            -Vec3::Z,
            &atlas.ui.glyph_widths,
            false,
        );
        renderer.replace_labels(&ghost, &visible);
        renderer.atmosphere.enabled = false;
        let clear = renderer.capture_image()?;
        clear.save(dir.join(format!("sneak-{sneak}-clear.png")))?;
        let glyphs: Vec<_> = clear
            .enumerate_pixels()
            .filter(|(_, _, p)| p[0] > 10 && p[0] == p[1] && p[1] == p[2])
            .map(|(x, y, _)| (x, y))
            .collect();
        assert!(
            glyphs.len() > 100,
            "missing label pixels: {} (sneak={sneak})",
            glyphs.len()
        );
        for fancy in [false, true] {
            renderer.atmosphere.fancy = fancy;
            for (z, behind) in [(-2., true), (2., false)] {
                let mut cloud = Mesh::default();
                crate::object_mesh::quad(
                    &mut cloud,
                    [
                        Vec3::new(-4., -4., z),
                        Vec3::new(4., -4., z),
                        Vec3::new(4., 4., z),
                        Vec3::new(-4., 4., z),
                    ],
                    [[0.; 2]; 4],
                    0.,
                    0,
                    [1.; 3],
                    1.,
                );
                for v in &mut cloud.vertices {
                    v.position = (Vec3::from_array(v.position) - camera.position).to_array();
                }
                renderer.atmosphere.enabled = true;
                renderer.atmosphere.update(
                    &renderer.device,
                    &renderer.queue,
                    &camera,
                    renderer.size,
                    0.,
                    256.,
                );
                upload_baked_clouds(&mut renderer, &cloud);
                let image = renderer.capture_image()?;
                for &(x, y) in &glyphs {
                    if behind {
                        assert_eq!(
                            image.get_pixel(x, y),
                            clear.get_pixel(x, y),
                            "distant cloud painted over label (sneak={sneak}, fancy={fancy})"
                        );
                    } else {
                        assert_ne!(
                            image.get_pixel(x, y),
                            clear.get_pixel(x, y),
                            "label occluded nearer cloud (sneak={sneak}, fancy={fancy})"
                        );
                    }
                }
                if behind {
                    // Background margins and transparent font texels must leave no depth rectangle.
                    let min_x = glyphs.iter().map(|p| p.0).min().unwrap();
                    let max_x = glyphs.iter().map(|p| p.0).max().unwrap();
                    let min_y = glyphs.iter().map(|p| p.1).min().unwrap();
                    let max_y = glyphs.iter().map(|p| p.1).max().unwrap();
                    let mut holes = 0;
                    for y in min_y..=max_y {
                        for x in min_x..=max_x {
                            if clear.get_pixel(x, y)[0] == 0 {
                                assert!(image.get_pixel(x, y)[1] > 100, "background wrote depth");
                                holes += 1;
                            }
                        }
                    }
                    assert!(holes > 100);
                }
                image.save(dir.join(format!("sneak-{sneak}-fancy-{fancy}-behind-{behind}.png")))?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU; validates separate player texture layers, capes and label occlusion"]
fn downloaded_players_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        player_appearance::{Appearances, Look},
    };
    use glam::{DVec3, Vec3};
    let atlas = Atlas::load(None, true)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.sky_color = [0.; 4];
    renderer.fog_color = [0.; 4];
    let looks = Appearances::fixture(&[(
        "1234567",
        Look {
            layer: 0,
            cape: true,
            modern: true,
            slim: true,
        },
    )]);
    renderer.upload_player_texture(
        0,
        &image::RgbaImage::from_pixel(64, 64, image::Rgba([240, 30, 20, 255])),
    );
    renderer.upload_player_texture(
        1,
        &image::RgbaImage::from_pixel(64, 64, image::Rgba([20, 30, 240, 255])),
    );
    let mut entities = Entities::default();
    let now = std::time::Instant::now();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("1234567".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/players");
    std::fs::create_dir_all(&dir)?;
    let mut blue = 0;
    for (z, name) in [(4., "front"), (-4., "back")] {
        camera.look_at(Vec3::new(2., 1.8, z), Vec3::Y * 1.2);
        let origin = camera.precise_position();
        let mesh = crate::entity_mesh::build_world_appearance(
            &entities,
            now,
            0.,
            None,
            origin,
            -Vec3::Z,
            Some(&looks),
        );
        assert!(mesh.vertices.iter().any(|v| v.mode == 15. && v.tile == 1));
        renderer.replace_relative_entities(&mesh, origin);
        let (ghost, visible) = crate::nameplates::build(
            &entities,
            now,
            origin,
            (Vec3::Y * 1.2 - camera.position).normalize(),
            &atlas.ui.glyph_widths,
            false,
        );
        renderer.replace_labels(&ghost, &visible);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        assert!(
            image
                .pixels()
                .filter(|p| u16::from(p[0]) > u16::from(p[2]) * 2)
                .count()
                > 100,
            "skin not visible"
        );
        assert!(
            image
                .pixels()
                .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
                .count()
                > 20,
            "nameplate glyphs missing"
        );
        blue += image
            .pixels()
            .filter(|p| u16::from(p[2]) > u16::from(p[0]) * 2)
            .count();
        image.save(dir.join(format!("{name}.png")))?;
    }
    assert!(blue > 100, "cape texture did not render");
    // An opaque wall hides sneaking labels; ordinary labels remain faintly visible.
    let mut wall = Mesh::default();
    crate::object_mesh::quad(
        &mut wall,
        [
            Vec3::new(-10., 0., 2.),
            Vec3::new(10., 0., 2.),
            Vec3::new(10., 8., 2.),
            Vec3::new(-10., 8., 2.),
        ],
        [[0.; 2]; 4],
        2.,
        0,
        [0.4; 3],
        1.,
    );
    renderer.replace_entities(&Mesh::default());
    renderer.replace_chunk((0, 0), &wall);
    camera.look_at(Vec3::new(0., 2.3, 4.), Vec3::new(0., 2.3, 0.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.replace_labels(&Mesh::default(), &Mesh::default());
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;
    for sneak in [false, true] {
        entities
            .tracked
            .get_mut(&1)
            .unwrap()
            .metadata
            .insert(0, if sneak { 2 } else { 0 });
        let (ghost, visible) = crate::nameplates::build(
            &entities,
            now,
            origin,
            -Vec3::Z,
            &atlas.ui.glyph_widths,
            false,
        );
        renderer.replace_labels(&ghost, &visible);
        let image = renderer.capture_image()?;
        let differences = image
            .pixels()
            .zip(baseline.pixels())
            .filter(|(a, b)| a != b)
            .count();
        if sneak {
            assert_eq!(differences, 0, "sneaking label leaked through wall");
        } else {
            assert!(differences > 20, "normal label's faint pass missing");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU and local vanilla assets; checks entity/world occlusion and saves lit models"]
fn entity_lighting_captures() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::{Duration, Instant};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let atlas = vanilla_test_atlas()?;
    let dir = root.join(".local/screenshots/entity-rendering");
    std::fs::create_dir_all(&dir)?;
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 63, z), crate::block::GRASS, 0);
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (640, 480),
    ))?;
    let now = Instant::now();
    let mut camera = Camera::new(&terrain);
    let mut entities = Entities::default();
    for (kind, name) in [
        (Kind::Mob(91), "sheep"),
        (Kind::Player("Lighting_Test".into()), "player"),
    ] {
        entities.apply(
            Update::Spawn {
                id: 1,
                kind,
                position: DVec3::new(8., 64., 8.),
                yaw: 0.45,
                pitch: 0.15,
                metadata: Default::default(),
            },
            now,
        )?;
        for (distance, label) in [(4., "near"), (32., "far")] {
            camera.look_at(
                Vec3::new(8. + distance * 0.4, 65. + distance * 0.1, 8. + distance),
                Vec3::new(8., 65., 8.),
            );
            let origin = camera.precise_position();
            renderer.replace_relative_entities(
                &crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin),
                origin,
            );
            renderer.set_environment(&terrain, 6000, 0., camera.position);
            renderer.snapshot(&camera, &dir.join(format!("{name}-{label}.png")))?;
        }
    }
    // Camera updates rebuild scrolling clouds from wall-clock time. Freeze
    // the background so these pixel comparisons measure entity geometry.
    renderer.atmosphere.enabled = false;
    // Retaining an uploaded mesh while the camera moves must agree exactly
    // with rebuilding that mesh relative to the new view origin.
    camera.look_at(Vec3::new(10., 66., 12.), Vec3::new(8., 65., 8.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin),
        origin,
    );
    camera.position.x += 0.25;
    renderer.update_camera(&camera);
    let retained = renderer.capture_image()?;
    let origin = camera.precise_position();
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin),
        origin,
    );
    renderer.update_camera(&camera);
    let rebuilt = renderer.capture_image()?;
    assert!(
        retained == rebuilt,
        "Camera movement shifted an uploaded entity mesh"
    );
    renderer.replace_entities(&crate::entity_mesh::build_world(
        &entities,
        now,
        0.,
        Some(&terrain),
        DVec3::ZERO,
    ));
    renderer.update_camera(&camera);
    let absolute = renderer.capture_image()?;
    assert!(
        absolute == rebuilt,
        "World-space and camera-relative entity paths disagree"
    );

    // A stone wall must occlude entities behind it, while entities on the
    // camera side must occlude the wall. Both pipelines share reversed Z.
    for x in 5..=11 {
        for y in 64..=68 {
            terrain.set_remote_block(IVec3::new(x, y, 10), 1, 0);
        }
    }
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    camera.look_at(Vec3::new(8., 65., 14.), Vec3::new(8., 65., 8.));
    renderer.replace_entities(&Mesh::default());
    renderer.update_camera(&camera);
    let wall = renderer.capture_image()?;
    let origin = camera.precise_position();
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin),
        origin,
    );
    renderer.update_camera(&camera);
    assert!(
        wall == renderer.capture_image()?,
        "Entity behind the wall ignored world depth"
    );
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(91),
            position: DVec3::new(8., 64., 12.),
            yaw: 0.4,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin),
        origin,
    );
    assert!(
        wall != renderer.capture_image()?,
        "Foreground entity failed to occlude wall"
    );
    renderer.snapshot(&camera, &dir.join("sheep-before-wall.png"))?;

    // Frame-by-frame review strip, using the same simulation/render path as
    // multiplayer. Capture both intermediate frames within each game tick.
    renderer.replace_chunk((0, 0), &Mesh::default());
    camera.look_at(Vec3::new(10., 65.5, 12.), Vec3::new(8., 65., 8.));
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(91),
            position: DVec3::new(8., 64., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    entities.apply(
        Update::Relative {
            id: 1,
            delta: DVec3::new(0.75, 0., 0.),
            look: Some((0.8, -0.2)),
        },
        now,
    )?;
    let mut strip = image::RgbaImage::new(640 * 6, 480);
    for (i, ms) in [50, 75, 100, 125, 150, 175].into_iter().enumerate() {
        let at = now + Duration::from_millis(ms);
        entities.advance(at, &terrain);
        let origin = camera.precise_position();
        renderer.replace_relative_entities(
            &crate::entity_mesh::build_world(&entities, at, 0., Some(&terrain), origin),
            origin,
        );
        renderer.update_camera(&camera);
        image::imageops::overlay(&mut strip, &renderer.capture_image()?, i as i64 * 640, 0);
    }
    strip.save(dir.join("sheep-walking-frames.png"))?;
    Ok(())
}

#[test]
#[ignore = "requires GPU; saves a sheet of each built-in emote's poses for review"]
fn emote_review_sheets() -> Result<()> {
    use crate::{
        emote::{Library, Playing, TICKS_PER_SECOND},
        entities::{Entities, Kind, Update},
        inventory::ItemStack,
    };
    use glam::{DVec3, Vec3};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let atlas = vanilla_test_atlas().or_else(|_| Atlas::load(None, true))?;
    let dir = root.join(".local/screenshots/emotes");
    std::fs::create_dir_all(&dir)?;
    let (width, height) = (320, 400);
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::default(),
        &atlas,
        (width, height),
    ))?;
    renderer.sky_color = [0.35, 0.45, 0.6, 1.];
    renderer.fog_color = [0.35, 0.45, 0.6, 1.];
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    let now = std::time::Instant::now();
    for clip in Library::built_in().clips {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Emoter".into()),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        // A sword shows whether the hand's item follows the forearm.
        entities.apply(
            Update::Equipment {
                id: 1,
                slot: 0,
                stack: Some(ItemStack {
                    id: 267,
                    count: 1,
                    damage: 0,
                }),
            },
            now,
        )?;
        entities.tracked.get_mut(&1).unwrap().emote = Some(Playing::new(clip.clone(), now));
        // Four moments of the clip: across one loop once it has faded in, or across a one-shot.
        let (from, span) = if clip.looping {
            (clip.length, clip.length - clip.loop_start)
        } else {
            (0., clip.length)
        };
        // A long clip is shown at twice as many moments.
        let columns: u32 = if clip.length > 100. { 8 } else { 4 };
        let mut sheet = image::RgbaImage::new(width * columns, height * 2);
        for column in 0..columns {
            let share = column as f32 / columns as f32;
            let ticks = from
                + span
                    * (share
                        + if clip.looping {
                            0.
                        } else {
                            0.8 / columns as f32
                        });
            let at = now + Duration::from_secs_f32(ticks / TICKS_PER_SECOND);
            let mesh = crate::entity_mesh::build(&entities, at, 0.);
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.position.iter().all(|p| p.is_finite())),
                "{} has a broken vertex at tick {ticks}",
                clip.id
            );
            renderer.replace_entities(&mesh);
            // The textures of the models the emote brought, as the game hands them over.
            for (layer, pixels) in crate::emote::model::layers::take_uploads() {
                renderer.upload_player_texture(layer, &pixels);
            }
            for (row, position) in [Vec3::new(0., 1.2, 3.), Vec3::new(2.6, 1.5, 1.5)]
                .into_iter()
                .enumerate()
            {
                camera.look_at(position, Vec3::new(0., 0.9, 0.));
                renderer.update_camera(&camera);
                image::imageops::overlay(
                    &mut sheet,
                    &renderer.capture_image()?,
                    i64::from(column * width),
                    row as i64 * i64::from(height),
                );
            }
        }
        sheet.save(dir.join(format!("{}.png", clip.id)))?;
    }
    // The wheel as the game draws it, a moment after it opened, with the pointer on a slot.
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.sky_color = [0.35, 0.45, 0.6, 1.];
    renderer.fog_color = [0.35, 0.45, 0.6, 1.];
    let library = Library::built_in();
    let mut layout = crate::emote_wheel::Layout::default();
    layout.sync(&library);
    let mut wheel = crate::emote_wheel::Wheel::default();
    wheel.open(now);
    wheel.moved(120., -120., 2.);
    let (scale, gui) = crate::hud::gui_size(size);
    let mut b = crate::hud::Builder {
        mesh: Mesh::default(),
        scale,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    wheel.build(
        &mut b,
        gui,
        &layout,
        &library,
        None,
        now + Duration::from_millis(600),
    );
    crate::emote::model::layers::renderer_replaced();
    for (layer, pixels) in crate::emote::model::layers::take_uploads() {
        renderer.upload_player_texture(layer, &pixels);
    }
    renderer.replace_ui(&b.mesh, true);
    renderer.update_camera(&camera);
    renderer.capture_image()?.save(dir.join("wheel.png"))?;

    // The editor as the game shows it: the player under its camera, holding the clip's pose
    // at the playhead, with the panels over it. Once on the hat's own bone, once on the clip.
    use crate::emote_editor::{Editor, Selection};
    let tip_hat = library
        .clips
        .iter()
        .find(|clip| clip.id == "tip_hat")
        .unwrap();
    for (name, size, selection, tick) in [
        (
            "editor-bone.png",
            (854, 480),
            Selection::Target(crate::emote::Target::Model(0)),
            18.,
        ),
        ("editor-clip.png", (1280, 720), Selection::Clip, 30.),
        (
            "editor-small.png",
            (640, 480),
            Selection::Target(crate::emote::Target::Bone(crate::emote::Bone::RightArm)),
            8.,
        ),
    ] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        renderer.sky_color = [0.35, 0.45, 0.6, 1.];
        renderer.fog_color = [0.35, 0.45, 0.6, 1.];
        let mut editor = Editor::new((**tip_hat).clone(), Some("tip_hat".into()), 0.);
        match selection {
            Selection::Target(target) => editor.select(target),
            Selection::Clip => {
                let (_, gui) = crate::hud::gui_size(size);
                // The "Clip" row is the first of the list.
                editor.press([10., 20.], false, gui, &library);
                editor.release([10., 20.]);
            }
        }
        for _ in 0..tick as usize {
            editor.key(
                winit::keyboard::KeyCode::ArrowRight,
                None,
                Default::default(),
            );
        }
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Emoter".into()),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        entities.tracked.get_mut(&1).unwrap().emote =
            Some(Playing::held(editor.shown(), editor.tick(), now));
        renderer.replace_entities(&crate::entity_mesh::build(&entities, now, 0.));
        crate::emote::model::layers::renderer_replaced();
        for (layer, pixels) in crate::emote::model::layers::take_uploads() {
            renderer.upload_player_texture(layer, &pixels);
        }
        let (yaw, pitch, distance) = editor.orbit();
        let target = Vec3::new(0., 1., 0.);
        let offset = Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        ) * distance;
        camera.look_at(target + offset, target);
        let (scale, gui) = crate::hud::gui_size(size);
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: &atlas.ui.glyph_widths,
        };
        editor.build(&mut b, gui, &library, Some([gui.0 / 2., gui.1 / 2. - 30.]));
        renderer.replace_ui(&b.mesh, true);
        renderer.update_camera(&camera);
        renderer.capture_image()?.save(dir.join(name))?;
    }
    Ok(())
}

/// The pet dragons, grown and young, straight and turning. They are the plain ones unless
/// `OXIDE_TEST_PETS` names a pets folder with Minecraft's textures in its `dragon`. It is run
/// by itself: the models' texture layers are handed to one renderer, the first that asks.
#[test]
#[ignore = "GPU: captures the pet dragons; OXIDE_TEST_PETS shows them in their textures"]
fn pet_dragons_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::{ENDER_DRAGON, RED_DRAGON},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    let spots = [
        (1, ENDER_DRAGON, 0, DVec3::new(5.5, 1.5, 8.)),
        (2, RED_DRAGON, 0, DVec3::new(10.5, 1.5, 8.)),
        (3, ENDER_DRAGON, 1, DVec3::new(6.5, 1.5, 5.)),
        (4, RED_DRAGON, 1, DVec3::new(9.5, 1.5, 5.)),
    ];
    for (id, kind, young, position) in spots {
        entities.apply(
            Update::Spawn {
                id,
                kind: Kind::Mob(kind),
                position,
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::from([(12, young)]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let empty = {
        camera.look_at(Vec3::new(8., 3.4, 12.5), Vec3::new(8., 1.9, 7.));
        renderer.update_camera(&camera);
        renderer.capture_image()?
    };
    // A second and a bit of hovering, then two seconds of climbing and turning about.
    let mut now = start;
    let mut shots = Vec::new();
    for tick in 0..66_u32 {
        now += Duration::from_millis(50);
        if tick >= 26 {
            let turned = (tick - 25) as f32 * 4_f32.to_radians();
            for (id, _, _, position) in spots {
                let moved = position + DVec3::new(0., f64::from(tick - 25) * 0.01, 0.);
                entities.apply(
                    Update::Teleport {
                        id,
                        position: moved,
                        yaw: turned,
                        pitch: 0.,
                    },
                    now,
                )?;
            }
        }
        entities.advance(now, &terrain);
        if !matches!(tick, 25 | 31 | 45 | 65) {
            continue;
        }
        let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
        assert!(!mesh.indices.is_empty());
        renderer.replace_entities(&mesh);
        for (layer, pixels) in crate::emote::model::layers::take_uploads() {
            renderer.upload_player_texture(layer, &pixels);
        }
        for (name, eye, target) in [
            ("all", Vec3::new(8., 3.4, 12.5), Vec3::new(8., 1.9, 7.)),
            ("ender", Vec3::new(6.9, 2.9, 10.4), Vec3::new(5.5, 1.95, 8.)),
            ("red", Vec3::new(11.9, 2.9, 10.4), Vec3::new(10.5, 1.95, 8.)),
            (
                "ender-below",
                Vec3::new(4.2, 1.15, 6.2),
                Vec3::new(5.5, 1.95, 8.),
            ),
            (
                "red-side",
                Vec3::new(13.3, 2.1, 8.),
                Vec3::new(10.5, 1.95, 8.),
            ),
        ] {
            camera.look_at(eye, target);
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("dragons-{name}-{tick}.png")))?;
            if name == "all" {
                shots.push(image);
            }
        }
    }
    // They are there, the red one is red, and they move.
    assert_ne!(shots[0], empty);
    assert_ne!(shots[0], shots[1]);
    let red = shots[0]
        .pixels()
        .filter(|p| p[0] > 90 && p[0] > p[1].saturating_mul(2) && p[0] > p[2].saturating_mul(2))
        .count();
    assert!(red > 200, "{red} red pixels");
    Ok(())
}

/// The pet rabbits: one of each fur and a young one, standing and part-way through a hop. They
/// are the plain ones unless `OXIDE_TEST_PETS` names a pets folder with Minecraft's textures in
/// its `rabbit`. It is run by itself, as `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures the pet rabbits; OXIDE_TEST_PETS shows them in their textures"]
fn pet_rabbits_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::RABBIT,
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // Eight furs in two rows, facing the camera, and a young one before them.
    let spot = |index: u8| {
        if index == 8 {
            DVec3::new(8., 1., 10.2)
        } else {
            DVec3::new(
                5.6 + f64::from(index % 4) * 1.6,
                1.,
                8.6 - f64::from(index / 4) * 1.8,
            )
        }
    };
    for index in 0..9_u8 {
        entities.apply(
            Update::Spawn {
                id: i32::from(index) + 1,
                kind: Kind::Mob(RABBIT),
                position: spot(index),
                yaw: 0.5,
                pitch: 0.,
                metadata: Metadata::from([(12, u8::from(index == 8)), (18, index % 8)]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let mut now = start;
    let mut shots = Vec::new();
    for tick in 0..14_u32 {
        now += Duration::from_millis(50);
        // From the tenth tick they are off the ground, four ticks into a jump by the last.
        if tick >= 10 {
            for index in 0..9_u8 {
                let lift = [0.2, 0.32, 0.36, 0.31][tick as usize - 10];
                entities.apply(
                    Update::Teleport {
                        id: i32::from(index) + 1,
                        position: spot(index) + DVec3::Y * lift,
                        yaw: 0.5,
                        pitch: 0.,
                    },
                    now,
                )?;
            }
        }
        entities.advance(now, &terrain);
        if !matches!(tick, 9 | 13) {
            continue;
        }
        let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
        // Nine rabbits of twelve boxes each, and their shadows.
        assert!(mesh.vertices.len() >= 9 * 12 * 24);
        renderer.replace_entities(&mesh);
        for (layer, pixels) in crate::emote::model::layers::take_uploads() {
            renderer.upload_player_texture(layer, &pixels);
        }
        for (name, eye, target) in [
            ("all", Vec3::new(8., 3.2, 13.2), Vec3::new(8., 1.3, 8.)),
            ("front", Vec3::new(6.9, 1.9, 10.9), Vec3::new(6.4, 1.3, 8.6)),
            ("side", Vec3::new(11.6, 1.6, 8.9), Vec3::new(8., 1.4, 8.6)),
            ("young", Vec3::new(9.2, 1.7, 11.6), Vec3::new(8., 1.3, 10.2)),
        ] {
            camera.look_at(eye, target);
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("rabbits-{name}-{tick}.png")))?;
            if name == "all" {
                shots.push(image);
            }
        }
    }
    // Part-way through a hop they are drawn otherwise than standing.
    assert_ne!(shots[0], shots[1]);
    Ok(())
}

/// The pet dogs: a row of breeds standing, a row sitting and a row of young ones, beside a
/// wolf for their size. There are dogs only where `OXIDE_TEST_PETS` names a pets folder with
/// the Better Dogs pack in its `dog` (`pet::dog`'s `the_better_dogs_pack_is_read_whole`
/// leaves it there); `OXIDE_TEST_DOGS` names the skins to show, by their numbers. It is run
/// by itself, as `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures the pet dogs; needs OXIDE_TEST_PETS with the Better Dogs pack"]
fn pet_dogs_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::DOG,
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    anyhow::ensure!(
        crate::pet::dog::pack().is_some(),
        "OXIDE_TEST_PETS names no pets folder with a dog pack in it"
    );
    let skins: Vec<u8> = std::env::var("OXIDE_TEST_DOGS")
        .unwrap_or_else(|_| "1 38 6 13 19 24 26 135".to_owned())
        .split_whitespace()
        .filter_map(|skin| skin.parse().ok())
        .collect();
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.chunks.insert((1, 0), crate::chunk::Chunk::new());
    for x in 0..32 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // Three rows, facing the camera a little to one side: standing, sitting and young.
    let across = skins.len() as f64;
    let spot = |row: usize, index: usize| {
        DVec3::new(
            8. + (index as f64 - (across - 1.) / 2.) * 3.,
            1.,
            12. - row as f64 * 4.,
        )
    };
    let mut id = 0;
    for (row, (young, sitting)) in [(false, false), (false, true), (true, false)]
        .into_iter()
        .enumerate()
    {
        for (index, skin) in skins.iter().enumerate() {
            id += 1;
            entities.apply(
                Update::Spawn {
                    id,
                    kind: Kind::Mob(DOG),
                    position: spot(row, index),
                    yaw: 0.5,
                    pitch: 0.,
                    metadata: Metadata::from([
                        (12, u8::from(young)),
                        (16, u8::from(sitting)),
                        (18, *skin),
                    ]),
                },
                start,
            )?;
        }
    }
    // Beta's own wolf, tamed, at the row's end.
    entities.apply(
        Update::Spawn {
            id: 1000,
            kind: Kind::Mob(95),
            position: spot(0, skins.len()),
            yaw: 0.5,
            pitch: 0.,
            metadata: Metadata::from([(16, 4)]),
        },
        start,
    )?;
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1600, 900),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let mut now = start;
    for _ in 0..10 {
        now += Duration::from_millis(50);
        entities.advance(now, &terrain);
    }
    let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
    assert!(!mesh.vertices.is_empty());
    renderer.replace_entities(&mesh);
    for (layer, pixels) in crate::emote::model::layers::take_uploads() {
        renderer.upload_player_texture(layer, &pixels);
    }
    // All of them from above, and then each by itself from before it and from its side.
    let mut shots = vec![(
        "all".to_owned(),
        Vec3::new(8., 9., 20.),
        Vec3::new(8., 1., 7.),
    )];
    for (row, pose) in ["standing", "sitting", "young"].into_iter().enumerate() {
        for (index, skin) in skins.iter().enumerate() {
            let at = spot(row, index).as_vec3();
            let middle = at + Vec3::Y * 0.45;
            shots.push((
                format!("{skin}-{pose}-front"),
                at + Vec3::new(-0.9, 0.9, 1.7),
                middle,
            ));
            shots.push((
                format!("{skin}-{pose}-side"),
                at + Vec3::new(1.9, 0.6, -0.4),
                middle,
            ));
        }
    }
    for (name, eye, target) in shots {
        camera.look_at(eye, target);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("dogs-{name}.png")))?;
    }
    Ok(())
}

/// The mini ghast as it is and as the happy ghast a pat makes it, grown and young. The happy
/// ones wear the face painted over the ghast's own texture, which is read with the atlas.
/// It is run by itself, as `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures the mini ghast and the happy ghast"]
fn pet_happy_ghast_renders() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::MINI_GHAST,
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // A grown one and a young one as they are, and each as a pat has it.
    let spots = [
        (5., false, false),
        (7., false, true),
        (9., true, false),
        (11., true, true),
    ];
    for (index, (x, young, happy)) in spots.into_iter().enumerate() {
        entities.apply(
            Update::Spawn {
                id: index as i32 + 1,
                kind: Kind::Mob(MINI_GHAST),
                position: DVec3::new(x, 2., 8.),
                yaw: 0.4,
                pitch: 0.,
                metadata: Metadata::from([(12, u8::from(young)), (16, u8::from(happy))]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let mut now = start;
    for _ in 0..10 {
        now += Duration::from_millis(50);
        entities.advance(now, &terrain);
    }
    let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
    let happy = crate::pet::ghast::texture().is_some();
    // A happy ghast has nine tentacles under its body as a ghast has.
    assert!(
        happy,
        "the atlas read no ghast texture to paint the happy face on"
    );
    assert!(mesh.vertices.len() >= 4 * 10 * 24);
    renderer.replace_entities(&mesh);
    for (layer, pixels) in crate::emote::model::layers::take_uploads() {
        renderer.upload_player_texture(layer, &pixels);
    }
    for (name, eye, target) in [
        ("front", Vec3::new(8., 3.2, 12.5), Vec3::new(8., 2.4, 8.)),
        ("below", Vec3::new(8.6, 1.3, 11.5), Vec3::new(8., 2.6, 8.)),
        ("grown", Vec3::new(6.4, 3., 10.4), Vec3::new(6., 2.5, 8.)),
        ("young", Vec3::new(10.4, 2.8, 9.8), Vec3::new(10., 2.4, 8.)),
    ] {
        camera.look_at(eye, target);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        let kind = if happy { "happy" } else { "plain" };
        image.save(dir.join(format!("ghast-{kind}-{name}.png")))?;
    }
    Ok(())
}

/// The pets that walk upright: the mini Herobrine and its baby, and the mini enderman grown
/// and young, beside a zombie for their size. Herobrine wears the default skin and the
/// enderman is plain unless `OXIDE_TEST_PETS` names a pets folder with their textures. It is
/// run by itself, as `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures the mini Herobrine and enderman; OXIDE_TEST_PETS shows their textures"]
fn pet_herobrine_and_enderman_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::{ENDERMAN, HEROBRINE},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // A zombie, then Herobrine and its baby, then the enderman and a young one.
    let spots = [
        (1, 54, 0, DVec3::new(4.6, 1., 8.)),
        (2, HEROBRINE, 0, DVec3::new(6., 1., 8.)),
        (3, HEROBRINE, 1, DVec3::new(7.1, 1., 8.)),
        (4, ENDERMAN, 0, DVec3::new(8.4, 1., 8.)),
        (5, ENDERMAN, 1, DVec3::new(9.6, 1., 8.)),
    ];
    for (id, kind, young, position) in spots {
        entities.apply(
            Update::Spawn {
                id,
                kind: Kind::Mob(kind),
                position,
                yaw: 0.35,
                pitch: 0.,
                metadata: Metadata::from([(12, young)]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let mut now = start;
    let mut shots = Vec::new();
    for tick in 0..30_u32 {
        now += Duration::from_millis(50);
        // From the tenth tick they walk, so that their limbs swing.
        if tick >= 10 {
            for (id, _, _, position) in spots {
                entities.apply(
                    Update::Teleport {
                        id,
                        position: position + DVec3::new(0., 0., f64::from(tick - 9) * 0.06),
                        yaw: 0.,
                        pitch: 0.,
                    },
                    now,
                )?;
            }
        }
        entities.advance(now, &terrain);
        if !matches!(tick, 9 | 29) {
            continue;
        }
        let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
        renderer.replace_entities(&mesh);
        for (layer, pixels) in crate::emote::model::layers::take_uploads() {
            renderer.upload_player_texture(layer, &pixels);
        }
        let z = if tick == 9 { 8. } else { 9.2 };
        for (name, eye, target) in [
            ("all", Vec3::new(7.2, 2.2, z + 4.6), Vec3::new(7.2, 1.5, z)),
            (
                "herobrine",
                Vec3::new(7.2, 1.7, z + 2.2),
                Vec3::new(6.5, 1.4, z),
            ),
            (
                "enderman",
                Vec3::new(10.8, 2., z + 2.6),
                Vec3::new(8.9, 1.6, z),
            ),
            (
                "behind",
                Vec3::new(7.6, 2., z - 3.4),
                Vec3::new(7.2, 1.4, z),
            ),
        ] {
            camera.look_at(eye, target);
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("upright-{name}-{tick}.png")))?;
            if name == "all" {
                shots.push(image);
            }
        }
    }
    // Walking, they are drawn otherwise than standing.
    assert!(shots[0] != shots[1], "walking looks like standing");
    Ok(())
}

/// The pet parrots: one of each plumage in the air, and one of each on the ground at a party,
/// a tick apart so that its dance shows. They are the plain ones unless `OXIDE_TEST_PETS`
/// names a pets folder with Minecraft's textures in its `parrot`. It is run by itself, as
/// `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures the pet parrots; OXIDE_TEST_PETS shows them in their textures"]
fn pet_parrots_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::PARROT,
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // Five in the air in a row, and five dancing on the ground before them.
    for index in 0..10_u8 {
        let dancing = index >= 5;
        entities.apply(
            Update::Spawn {
                id: i32::from(index) + 1,
                kind: Kind::Mob(PARROT),
                position: DVec3::new(
                    5.6 + f64::from(index % 5) * 1.2,
                    if dancing { 1. } else { 2.1 },
                    if dancing { 9.4 } else { 8. },
                ),
                yaw: 0.4,
                pitch: 0.,
                metadata: Metadata::from([(16, u8::from(dancing)), (18, index % 5)]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let mut now = start;
    let mut shots = Vec::new();
    for tick in 0..14_u32 {
        now += Duration::from_millis(50);
        entities.advance(now, &terrain);
        if tick < 10 {
            continue;
        }
        let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
        // Ten parrots of ten boxes and a crest each.
        assert!(mesh.vertices.len() >= 10 * (10 * 24 + 8));
        renderer.replace_entities(&mesh);
        for (layer, pixels) in crate::emote::model::layers::take_uploads() {
            renderer.upload_player_texture(layer, &pixels);
        }
        for (name, eye, target) in [
            ("all", Vec3::new(8., 2.6, 12.6), Vec3::new(8., 1.6, 8.6)),
            ("flying", Vec3::new(6.9, 2.6, 9.3), Vec3::new(6.2, 2.4, 8.)),
            (
                "dancing",
                Vec3::new(6.9, 1.6, 10.8),
                Vec3::new(6.2, 1.3, 9.4),
            ),
            ("side", Vec3::new(4.6, 2., 8.7), Vec3::new(8., 1.8, 8.7)),
        ] {
            camera.look_at(eye, target);
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("parrots-{name}-{tick}.png")))?;
            if name == "all" {
                shots.push(image);
            }
        }
    }
    // From tick to tick they move: the ones in the air beat their wings and the others dance.
    assert!(shots[0] != shots[1], "a tick on, nothing has moved");
    Ok(())
}

/// A player and their mini player playing the same emote, begun at the same moment: wave,
/// dance and sit, each caught part way through. Both are in the default skin. It is run by
/// itself, as `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures a mini player playing its owner's emote beside them"]
fn pet_mini_player_emotes_with_its_owner() -> Result<()> {
    use crate::{
        emote::{Library, Playing},
        entities::{Entities, Kind, Metadata, Update},
        pet::MINI_PLAYER,
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // The player, their mini player, and a baby one.
    for (id, kind, young, x) in [
        (1, Kind::Player("Owner".into()), 0, 6.6),
        (2, Kind::Mob(MINI_PLAYER), 0, 8.),
        (3, Kind::Mob(MINI_PLAYER), 1, 9.),
    ] {
        entities.apply(
            Update::Spawn {
                id,
                kind,
                position: DVec3::new(x, 1., 8.),
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::from([(12, young)]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(7.8, 2., 4.2), Vec3::new(7.8, 1.6, 8.));
    renderer.update_camera(&camera);
    let library = Library::built_in();
    let mut shots = Vec::new();
    let mut shoot = |entities: &mut Entities, name: &str, at: Instant| -> Result<()> {
        entities.advance(at, &terrain);
        let mesh = crate::entity_mesh::build_world(entities, at, 0., Some(&terrain), DVec3::ZERO);
        renderer.replace_entities(&mesh);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("mini-me-{name}.png")))?;
        shots.push(image);
        Ok(())
    };
    shoot(
        &mut entities,
        "standing",
        start + Duration::from_millis(100),
    )?;
    for id in ["wave", "dance", "sit"] {
        let clip = library
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .expect("a built-in emote")
            .clone();
        // The one emote, handed to all three as `Companion::mirror_emote` hands it over.
        let playing = Playing::new(clip.clone(), start);
        for entity in entities.tracked.values_mut() {
            entity.emote = Some(playing.clone());
        }
        let at = start + Duration::from_secs_f32(clip.length.min(24.) / 20. * 0.6);
        shoot(&mut entities, id, at)?;
    }
    // Each emote is drawn otherwise than standing, and than the one before.
    for pair in shots.windows(2) {
        assert!(pair[0] != pair[1], "an emote changed nothing");
    }
    Ok(())
}

/// Mr Chonks beside a tabby, standing, walking and sitting, from the front, the side, behind
/// and above. The tabby is the plain one unless `OXIDE_TEST_PETS` names a pets folder with
/// Minecraft's textures in its `cat`; Mr Chonks's coat is Oxide's own. It is run by itself, as
/// `pet_dragons_render` is.
#[test]
#[ignore = "GPU: captures Mr Chonks beside a tabby cat"]
fn pet_mr_chonks_renders() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Metadata, Update},
        pet::{CAT, Coat},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 2, 0);
        }
    }
    let start = Instant::now();
    let mut entities = Entities::default();
    // A tabby, Mr Chonks, Mr Chonks sitting, and a young Mr Chonks. All are tame.
    let spots = [
        (1, Coat::Tabby, 0, 0, DVec3::new(6.2, 1., 8.)),
        (2, Coat::Chonks, 0, 0, DVec3::new(7.4, 1., 8.)),
        (3, Coat::Chonks, 1, 0, DVec3::new(8.7, 1., 8.)),
        (4, Coat::Chonks, 0, 1, DVec3::new(9.8, 1., 8.)),
    ];
    for (id, coat, sitting, young, position) in spots {
        entities.apply(
            Update::Spawn {
                id,
                kind: Kind::Mob(CAT),
                position,
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::from([(12, young), (16, 4 | sitting), (18, coat as u8)]),
            },
            start,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    crate::emote::model::layers::renderer_replaced();
    let mut camera = Camera::new(&terrain);
    let mut now = start;
    let mut shots = Vec::new();
    for tick in 0..30_u32 {
        now += Duration::from_millis(50);
        // From the tenth tick the ones on their feet walk, so that their legs swing.
        if tick >= 10 {
            for (id, _, sitting, _, position) in spots {
                if sitting == 0 {
                    entities.apply(
                        Update::Teleport {
                            id,
                            position: position + DVec3::new(0., 0., f64::from(tick - 9) * 0.05),
                            yaw: 0.,
                            pitch: 0.,
                        },
                        now,
                    )?;
                }
            }
        }
        entities.advance(now, &terrain);
        if !matches!(tick, 9 | 29) {
            continue;
        }
        // Twice: the first asks for the coats' texture layers, which are then uploaded.
        for _ in 0..2 {
            let mesh =
                crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
            renderer.replace_entities(&mesh);
            for (layer, pixels) in crate::emote::model::layers::take_uploads() {
                renderer.upload_player_texture(layer, &pixels);
            }
        }
        let z = if tick == 9 { 8. } else { 9. };
        for (name, eye, target) in [
            ("front", Vec3::new(8., 1.9, z + 3.4), Vec3::new(8., 1.35, z)),
            ("side", Vec3::new(4.2, 1.7, z + 0.6), Vec3::new(7.4, 1.3, z)),
            ("behind", Vec3::new(8.3, 2., z - 3.2), Vec3::new(8., 1.3, z)),
            (
                "above",
                Vec3::new(7.6, 4.2, z + 1.2),
                Vec3::new(7.6, 1.2, z),
            ),
            (
                "close",
                Vec3::new(7.9, 1.6, z + 1.5),
                Vec3::new(7.4, 1.3, z),
            ),
        ] {
            camera.look_at(eye, target);
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("chonks-{name}-{tick}.png")))?;
            if name == "front" {
                shots.push(image);
            }
        }
    }
    // Walking, they are drawn otherwise than standing.
    assert!(shots[0] != shots[1], "walking looks like standing");
    // Ginger and white are both in the picture, and a good deal of each.
    let count = |image: &image::RgbaImage, wanted: fn(&image::Rgba<u8>) -> bool| {
        image.pixels().filter(|p| wanted(p)).count()
    };
    let white = count(&shots[0], |p| p[0] > 200 && p[1] > 200 && p[2] > 190);
    let ginger = count(&shots[0], |p| {
        p[0] > 150 && p[1] > 70 && p[1] < 150 && p[2] < 80
    });
    assert!(
        white > 800 && ginger > 400,
        "{white} white, {ginger} ginger"
    );
    Ok(())
}

#[test]
#[ignore = "GPU: the omega before an Oxide player's name, and the speaker as they talk"]
fn oxide_mark_renders() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::{DVec3, Vec3};

    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.sky_color = [0.1, 0.2, 0.4, 1.];
    renderer.fog_color = [0.1, 0.2, 0.4, 1.];
    renderer.atmosphere.enabled = false;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(0., 2.3, 2.), Vec3::new(0., 2.3, 0.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);

    let mut entities = Entities::default();
    let now = std::time::Instant::now();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("LeowFlow".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/v1.1.4");
    std::fs::create_dir_all(&dir)?;
    let mut white = Vec::new();
    let mut green = Vec::new();
    for (name, oxide, sneak, talking) in [
        ("name-plain", false, false, false),
        ("name-oxide", true, false, false),
        ("name-oxide-sneaking", true, true, false),
        ("name-talking", true, false, true),
        ("name-talking-sneaking", true, true, true),
    ] {
        let entity = entities.tracked.get_mut(&1).unwrap();
        entity.oxide_client = oxide;
        entity.talking = talking;
        entity.metadata.insert(0, if sneak { 2 } else { 0 });
        let (ghost, visible) = crate::nameplates::build(
            &entities,
            now,
            origin,
            camera.forward(),
            &atlas.ui.glyph_widths,
            false,
        );
        renderer.replace_labels(&ghost, &visible);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        // The leftmost and rightmost columns with a white pixel, and how many there are.
        let columns: Vec<u32> = image
            .enumerate_pixels()
            .filter(|(_, _, p)| p[0] > 240 && p[1] > 240 && p[2] > 240)
            .map(|(x, _, _)| x)
            .collect();
        white.push((
            columns.iter().copied().min(),
            columns.iter().copied().max(),
            columns.len(),
        ));
        // The same of the speaker's green, which the name then has too.
        let columns: Vec<u32> = image
            .enumerate_pixels()
            .filter(|(_, _, p)| p[1] > 240 && p[0] < 180 && p[2] < 180)
            .map(|(x, _, _)| x)
            .collect();
        green.push((columns.iter().copied().min(), columns.len()));
    }
    let (plain, oxide) = (white[0], white[1]);
    assert!(plain.2 > 100, "the name is drawn: {plain:?}");
    // The speaker stands where the omega stood, and the omega is gone.
    let (talking, left) = (green[3], oxide.0.unwrap());
    assert_eq!(green[1].1, 0, "nobody talks yet");
    assert_eq!(white[3].2, 0, "the omega is still there");
    assert!(talking.1 > plain.2, "{talking:?} against {plain:?}");
    assert!(
        talking.0.unwrap().abs_diff(left) <= 1,
        "{talking:?} against {oxide:?}"
    );
    // The omega is white as the name is, and the label has grown by it on both sides of
    // the middle it stays centred on.
    assert!(oxide.2 > plain.2 + 100, "{oxide:?} against {plain:?}");
    assert!(
        oxide.0 < plain.0 && oxide.1 > plain.1,
        "{oxide:?} against {plain:?}"
    );
    Ok(())
}

#[test]
#[ignore = "GPU: captures emote paging and organizer at the minimum GUI size"]
fn emote_organizer_review() -> Result<()> {
    let atlas = Atlas::load(None, true)?;
    let size = (640, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    let camera = Camera::new(&crate::terrain::Terrain::empty());
    renderer.update_camera(&camera);
    let library = crate::emote::Library::built_in();
    let mut layout = crate::emote_wheel::Layout::default();
    layout.sync(&library);
    let mut wheel = crate::emote_wheel::Wheel::default();
    wheel.open(std::time::Instant::now());
    let mut settings = crate::settings::Settings::default();
    settings.emote_keys.insert("wave".into(), "KeyK".into());
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/emotes");
    std::fs::create_dir_all(&dir)?;
    let (scale, gui) = crate::hud::gui_size(size);
    for name in ["wheel-navigation", "organizer"] {
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: &atlas.ui.glyph_widths,
        };
        if name == "organizer" {
            wheel.organize();
            wheel.build_organizer(&mut b, gui, &layout, &library, &settings);
        } else {
            wheel.build(
                &mut b,
                gui,
                &layout,
                &library,
                None,
                std::time::Instant::now(),
            );
        }
        assert!(b.mesh.vertices.iter().all(|v| v.position[0] >= 0.
            && v.position[0] <= size.0 as f32
            && v.position[1] >= 0.
            && v.position[1] <= size.1 as f32));
        renderer.replace_ui(&b.mesh, true);
        let image = renderer.capture_image()?;
        assert!(
            image
                .pixels()
                .filter(|pixel| pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 200)
                .count()
                > 100,
            "the UI must contain visible text and controls"
        );
        image.save(dir.join(format!("{name}.png")))?;
    }
    Ok(())
}
