//! Special blocks, particles and effects.

use super::*;

#[test]
#[ignore = "GPU: verifies fire alpha cutouts and particle depth against translucent surfaces"]
fn fire_cutouts_and_breaking_particle_depth() -> Result<()> {
    use glam::{DVec3, Vec3};
    let mut atlas = vanilla_test_atlas()?;
    let size = atlas.pixels.width() / 16;
    for y in 0..size {
        for x in 0..size {
            atlas.pixels.put_pixel(
                15 * size + x,
                size + y,
                image::Rgba([255, 180, 0, if y < size / 2 { 0 } else { 255 }]),
            );
        }
    }
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::ZERO, Vec3::NEG_Z);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
    let quad = |z: f32, radius: f32, mode: f32, tile: u32, tint: [f32; 3]| {
        let mut mesh = Mesh::default();
        crate::object_mesh::quad(
            &mut mesh,
            [
                [-radius, -radius, z],
                [radius, -radius, z],
                [radius, radius, z],
                [-radius, radius, z],
            ]
            .map(Vec3::from_array),
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            mode,
            tile,
            tint,
            1.,
        );
        mesh
    };
    renderer.replace_relative_particles(&quad(-3., 1.5, 8., 0, [1., 0., 0.]), DVec3::ZERO);
    renderer.update_camera(&camera);
    let red = renderer.capture_image()?;
    renderer.replace_relative_entities(&quad(-2., 1., 11., 31, [1.; 3]), DVec3::ZERO);
    renderer.update_camera(&camera);
    let fire = renderer.capture_image()?;
    assert_eq!(
        fire.get_pixel(128, 85),
        red.get_pixel(128, 85),
        "transparent fire hid particles behind it"
    );
    assert_ne!(
        fire.get_pixel(128, 170),
        red.get_pixel(128, 170),
        "opaque fire failed to occlude"
    );
    renderer.replace_relative_entities(&Mesh::default(), DVec3::ZERO);
    // A nearer particle must keep later translucent geometry behind it.
    renderer.replace_relative_particles(&quad(-2., 1., 8., 0, [1., 0., 0.]), DVec3::ZERO);
    renderer.update_camera(&camera);
    let front = renderer.capture_image()?;
    renderer.replace_chunk((0, 0), &quad(-3., 1.5, 40., 1, [0., 0., 1.]));
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let behind = renderer.capture_image()?;
    assert_eq!(
        behind.get_pixel(128, 128),
        front.get_pixel(128, 128),
        "translucent block behind a particle painted over it"
    );
    Ok(())
}

#[test]
#[ignore = "GPU: lightning additive rendering and spawner pig/cage"]
fn lightning_and_spawner_review() -> Result<()> {
    use glam::{DVec3, IVec3};
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    terrain.set_remote_block(IVec3::new(8, 1, 8), 52, 0);
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (640, 480),
    ))?;
    let mut camera = Camera::new(&terrain);
    camera.set_remote(crate::protocol::Pose {
        feet: DVec3::new(8.5, 1., 13.),
        yaw: 180.,
        pitch: 15.,
    });
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;
    let now = std::time::Instant::now();
    let origin = camera.precise_position();
    let mut mesh = Mesh::default();
    crate::spawners::append(&mut mesh, &terrain, now, origin);
    renderer.replace_relative_entities(&mesh, origin);
    renderer.update_camera(&camera);
    let pig = renderer.capture_image()?;
    assert!(pig != baseline, "spawner pig was not rendered");
    let strike = crate::lightning::Strike::new(DVec3::new(9., 1., 7.), 173, now);
    let mut bolts = Mesh::default();
    strike.append(&mut bolts, origin);
    renderer.replace_lightning(&bolts);
    renderer.update_camera(&camera);
    let bolt = renderer.capture_image()?;
    assert!(renderer.lightning_mesh.count > 0);
    assert!(bolt != pig, "lightning invisible");
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/weather-spawner");
    std::fs::create_dir_all(&dir)?;
    pig.save(dir.join("spawner.png"))?;
    bolt.save(dir.join("lightning.png"))?;
    terrain.set_remote_block(IVec3::new(9, 1, 8), 51, 0);
    for _ in 0..20 {
        renderer.special_animation.advance();
    }
    renderer.water_texture_initialized = false;
    renderer.update_water(&camera);
    renderer.replace_chunk((0, 0), &Mesh::build(&terrain));
    renderer.update_camera(&camera);
    let fire = renderer.capture_image()?;
    assert!(fire != bolt, "local lightning fire was not visible");
    fire.save(dir.join("lightning-fire.png"))?;
    let mut gui = crate::gui::Gui::new(false);
    gui.screen = crate::gui::Screen::Sign;
    gui.sign = Some(crate::gui::SignEdit {
        pos: IVec3::ZERO,
        lines: [
            "Sign text".into(),
            "Centered".into(),
            "Ééü£".into(),
            "Line four".into(),
        ],
        line: 1,
    });
    renderer.replace_ui(
        &gui.build((640, 480), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer
        .capture_image()?
        .save(dir.join("sign-editor.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: checks crack coverage from eight directions on blocks and models"]
fn breaking_models_render_from_all_angles() -> Result<()> {
    use glam::{IVec3, Vec3};
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let pos = IVec3::new(8, 1, 8);
    let effects = crate::effects::Effects::new(None, None, false);
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/breaking-parity");
    std::fs::create_dir_all(&dir)?;
    for (id, meta) in [(54, 0), (85, 0), (69, 1)] {
        terrain.set_remote_block(pos, id, meta);
        terrain.set_remote_block(pos + IVec3::X, if id == 85 { 85 } else { 0 }, 0);
        renderer.replace_chunk((0, 0), &Mesh::build(&terrain));
        let hit = crate::targeting::BlockHit {
            pos,
            face: 1,
            state: (id, meta),
            bounds: crate::shapes::selection(pos, id, meta).unwrap(),
            distance: 3.,
        };
        for angle in 0..8 {
            let radians = angle as f32 * std::f32::consts::FRAC_PI_4 + 0.13;
            let center = pos.as_vec3() + Vec3::splat(0.5);
            let mut camera = Camera::new(&terrain);
            camera.look_at(
                center + Vec3::new(radians.sin() * 3., 1.4, radians.cos() * 3.),
                center,
            );
            renderer.update_camera(&camera);
            renderer.replace_effects(&Mesh::default());
            let bare = renderer.capture_image()?;
            renderer.replace_effects(&effects.build(
                &terrain,
                None,
                Some((hit, 9)),
                camera.forward(),
            ));
            let cracked = renderer.capture_image()?;
            let changed = bare
                .pixels()
                .zip(cracked.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed > 10,
                "block {id}:{meta}, angle {angle}: only {changed} crack pixels"
            );
            if angle == 0 {
                cracked.save(dir.join(format!("block-{id}.png")))?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: requested vehicle/sign/instrument/TNT/block parity captures"]
fn requested_feature_parity_captures() -> Result<()> {
    use crate::{
        block,
        first_person::FirstPerson,
        hud::Hud,
        inventory::{Inventory, ItemStack},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let mut t = Terrain::empty();
    t.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            t.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    for (x, z, id, meta) in [
        (5, 6, 54, 0),
        (6, 6, 54, 0),
        (8, 6, 88, 0),
        (10, 6, 18, 0),
        (5, 8, 31, 1),
        (8, 8, 34, 5),
    ] {
        t.set_remote_block(IVec3::new(x, 1, z), id, meta);
    }
    let mut camera = Camera::new(&t);
    camera.look_at(Vec3::new(13., 7., 14.), Vec3::new(7., 1., 7.));
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::build(&t), &atlas, (960, 720)))?;
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/requested-parity");
    std::fs::create_dir_all(&dir)?;
    r.snapshot(&camera, &dir.join("blocks.png"))?;
    let mut inv = Inventory::default();
    for id in [69, 76, 85, 345, 347] {
        inv.slots[36] = Some(ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        });
        let mut hand = FirstPerson::default();
        for _ in 0..20 {
            hand.advance(0.05, camera.position, false, inv.held());
            r.update_instruments(0.05, camera.precise_position(), 0., IVec3::ZERO, 6000, 0);
        }
        r.update_overlay(
            &Hud::new(20),
            &inv,
            &hand,
            &atlas.ui.glyph_widths,
            None,
            true,
        );
        r.snapshot(&camera, &dir.join(format!("held-{id}.png")))?;
    }
    let mut gui = crate::gui::Gui::new(false);
    gui.screen = crate::gui::Screen::Sign;
    gui.sign = Some(crate::gui::SignEdit {
        pos: IVec3::ZERO,
        lines: [
            "Writable signs".into(),
            "Beta 1.7.3".into(),
            "123456789012345".into(),
            "Done".into(),
        ],
        line: 2,
    });
    r.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    r.snapshot(&camera, &dir.join("sign-editor.png"))?;
    r.replace_ui(&Mesh::default(), false);
    r.update_overlay(
        &Hud::new(20),
        &inv,
        &FirstPerson::default(),
        &atlas.ui.glyph_widths,
        None,
        false,
    );
    let mut effects = crate::ambient_particles::Ambient::default();
    effects.explosion(
        DVec3::new(7., 2., 7.),
        4.,
        &[
            IVec3::new(6, 1, 6),
            IVec3::new(7, 1, 6),
            IVec3::new(8, 1, 6),
        ],
        0,
    );
    effects.advance(0.05, &t, camera.precise_position());
    r.replace_relative_particles(
        &effects.build(&t, camera.precise_position(), camera.forward()),
        camera.precise_position(),
    );
    r.snapshot(&camera, &dir.join("explosion.png"))?;
    assert!(r.capture_image()?.pixels().any(|p| p.0[0] != p.0[1]));
    let now = std::time::Instant::now();
    let mut entities = crate::entities::Entities::default();
    entities.apply(
        crate::entities::Update::Spawn {
            id: 10,
            kind: crate::entities::Kind::Object { kind: 50 },
            position: DVec3::new(7., 2., 7.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    for millis in [0, 250, 3750] {
        let mut mesh = Mesh::default();
        crate::object_mesh::append_entity(
            &mut mesh,
            &entities.tracked[&10],
            now + Duration::from_millis(millis),
            Some(&t),
            DVec3::ZERO,
            camera.forward(),
        );
        r.replace_entities(&mesh);
        r.snapshot(&camera, &dir.join(format!("tnt-{millis}.png")))?;
    }
    let _ = block::TNT;
    Ok(())
}

#[test]
#[ignore = "requires GPU and local vanilla assets; saves special blocks, objects and particles"]
fn fire_portals_and_particles_review() -> Result<()> {
    use crate::{
        ambient_particles::Ambient,
        chunk::Chunk,
        entities::{Entities, Kind, Metadata, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    let mut terrain = Terrain::empty();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut c = Chunk::new();
            Arc::make_mut(&mut c).sky_light.inner.fill(255);
            terrain.chunks.insert((cx, cz), c);
        }
    }
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 63, z), 1, 0);
        }
    }
    for (i, meta) in [1, 2, 3, 4, 5].into_iter().enumerate() {
        terrain.set_remote_block(IVec3::new(3 + i as i32, 64, 10), 50, meta);
    }
    for (pos, id, meta) in [
        ((3, 64, 6), 85, 0),
        ((4, 64, 6), 85, 0),
        ((5, 64, 6), 85, 0),
        ((4, 64, 7), 85, 0),
        ((3, 64, 3), 51, 0),
        ((5, 64, 3), 53, 0),
        ((7, 64, 3), 94, 8),
        ((9, 64, 3), 76, 5),
        ((10, 64, 10), 63, 0),
        ((12, 64, 10), 68, 3),
        ((12, 64, 9), 5, 0),
        ((6, 64, 1), 66, 1),
        ((7, 64, 1), 66, 1),
        ((8, 64, 1), 66, 1),
    ] {
        terrain.set_remote_block(IVec3::new(pos.0, pos.1, pos.2), id, meta);
    }
    for z in 4..=6 {
        for y in 64..=66 {
            terrain.set_remote_block(IVec3::new(13, y, z), 90, 0);
        }
    }
    terrain.update_sign(
        IVec3::new(10, 64, 10),
        [
            "Rust173".into(),
            "Signs work".into(),
            "RetroMCP".into(),
            "Beta 1.7.3".into(),
        ],
    );
    terrain.update_sign(
        IVec3::new(12, 64, 10),
        [
            "Wall sign".into(),
            String::new(),
            String::new(),
            String::new(),
        ],
    );
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(20., 72., 25.), Vec3::new(8., 65., 7.));
    let origin = camera.precise_position();
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    for (i, (kind, pos)) in [
        (Kind::Object { kind: 1 }, DVec3::new(4., 64.35, 13.)),
        (Kind::Object { kind: 11 }, DVec3::new(7.5, 64.3, 1.5)),
        (
            Kind::Item {
                id: 344,
                damage: 0,
                count: 21,
            },
            DVec3::new(8., 64.3, 12.),
        ),
        (
            Kind::Painting {
                title: "Match".into(),
                direction: 2,
                width: 32,
                height: 32,
            },
            DVec3::new(10., 65.5, 1.),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        entities.apply(
            Update::Spawn {
                id: i as i32,
                kind,
                position: pos,
                yaw: std::f32::consts::PI,
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1100, 750),
    ))?;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let objects = crate::entity_mesh::build_world_view(
        &entities,
        now,
        0.,
        Some(&terrain),
        origin,
        camera.forward(),
    );
    renderer.update_sign_text(&terrain, &camera, &atlas.ui.glyph_widths);
    renderer.replace_relative_entities(&objects, origin);
    renderer.update_camera(&camera);
    let mut particles = Ambient::default();
    for _ in 0..80 {
        particles.advance(0.05, &terrain, DVec3::new(8., 65., 8.));
    }
    let particle_mesh = particles.build(&terrain, origin, camera.forward());
    assert!(!particle_mesh.indices.is_empty());
    renderer.update_water(&camera);
    renderer.water_last_tick = std::time::Instant::now() + Duration::from_secs(600);
    let before = renderer.capture_image()?;
    renderer.replace_relative_particles(&particle_mesh, origin);
    let after = renderer.capture_image()?;
    assert!(before != after, "particles did not reach the GPU");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/screenshots/special-rendering");
    std::fs::create_dir_all(&dir)?;
    after.save(dir.join("overview.png"))?;
    camera.look_at(Vec3::new(6., 66.5, 14.5), Vec3::new(6., 64.8, 9.));
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(dir.join("torches-signs.png"))?;
    camera.look_at(Vec3::new(17., 66.5, 9.), Vec3::new(12., 65., 5.));
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(dir.join("fire-portal-frame-0.png"))?;
    for _ in 0..6 {
        renderer.special_animation.advance();
    }
    renderer.water_texture_initialized = false;
    let animated = renderer.capture_image()?;
    animated.save(dir.join("fire-portal-frame-6.png"))?;
    renderer.replace_relative_particles(&Mesh::default(), origin);
    assert!(
        renderer.capture_image()? != animated,
        "particle mesh did not clear"
    );
    Ok(())
}

#[test]
#[ignore = "GPU: verifies textured Beta block-fragment particles"]
fn beta_block_fragments_render() -> Result<()> {
    use crate::{ambient_particles::Ambient, targeting::BlockHit, terrain::Terrain};
    use glam::{IVec3, Vec3};
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    let mut particles = Ambient::default();
    for (i, (id, meta)) in [(1, 0), (2, 0), (20, 0), (35, 14), (17, 0), (18, 1)]
        .into_iter()
        .enumerate()
    {
        let pos = IVec3::new(2 + i as i32 * 2, 4, 8);
        particles.block_debris(
            BlockHit {
                pos,
                state: (id, meta),
                face: 1,
                bounds: crate::shapes::selection(pos, id, meta).unwrap(),
                distance: 0.,
            },
            true,
            &terrain,
        );
    }
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(10., 8., 18.), Vec3::new(7.5, 4.5, 8.5));
    let origin = camera.precise_position();
    particles.advance(0.1, &terrain, origin);
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 600)))?;
    renderer.update_camera(&camera);
    let empty = renderer.capture_image()?;
    let mesh = particles.build(&terrain, origin, camera.forward());
    assert_eq!(mesh.vertices.len(), 384 * 4);
    assert!(mesh.vertices.iter().all(|v| v.mode == 19.));
    renderer.replace_relative_particles(&mesh, origin);
    renderer.update_camera(&camera);
    let frame = renderer.capture_image()?;
    assert!(
        frame
            .pixels()
            .zip(empty.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 500
    );
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/block-particles");
    std::fs::create_dir_all(&dir)?;
    frame.save(dir.join("stone-grass-glass-red-wool-log-pine.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: validates water-entry particles, burning entities and pickup animations"]
fn water_fire_and_pickup_effects_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        inventory::{Inventory, ItemStack},
        terrain::Terrain,
    };
    use glam::{DVec3, Vec3};
    use std::time::Instant;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/visual-effects");
    std::fs::create_dir_all(&dir)?;
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (800, 600)))?;
    // Initialize the animated fire atlas before any effect capture.
    for _ in 0..20 {
        renderer.special_animation.advance();
    }
    let mut camera = Camera::new(&Terrain::empty());
    camera.look_at(Vec3::new(12., 4., 15.), Vec3::new(8., 2., 8.));
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let origin = camera.precise_position();
    let now = Instant::now();
    let mut entities = Entities::default();
    for (id, kind, x) in [
        (1, Kind::Mob(92), 7.),
        (2, Kind::Player("Burning".into()), 9.),
    ] {
        entities.apply(
            Update::Spawn {
                id,
                kind,
                position: DVec3::new(x, 1., 8.),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    renderer.replace_relative_entities(
        &crate::entity_mesh::build_world_view(&entities, now, 0., None, origin, camera.forward()),
        origin,
    );
    renderer.update_camera(&camera);
    let base = renderer.capture_image()?;
    base.save(dir.join("entities-unlit.png"))?;
    for id in [1, 2] {
        entities.apply(
            Update::Metadata {
                id,
                values: [(0, 1)].into(),
            },
            now,
        )?;
    }
    let burning =
        crate::entity_mesh::build_world_view(&entities, now, 0., None, origin, camera.forward());
    assert!(
        burning
            .vertices
            .iter()
            .any(|v| v.mode == 11. && v.atlas_tile() == 31)
    );
    renderer.replace_relative_entities(&burning, origin);
    renderer.update_camera(&camera);
    let fire = renderer.capture_image()?;
    assert_ne!(base, fire);
    fire.save(dir.join("entities-burning.png"))?;

    renderer.replace_relative_entities(&Mesh::default(), origin);
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    for y in 0..4 {
        for x in 0..16 {
            for z in 0..16 {
                terrain.set_remote_block(glam::IVec3::new(x, y, z), 9, 0);
            }
        }
    }
    let mut ambient = crate::ambient_particles::Ambient::default();
    ambient.water_entry(
        crate::visual_effects::WaterEntry {
            position: DVec3::new(8.5, 1.5, 8.5),
            velocity: DVec3::new(0.1, -0.4, 0.),
            width: 0.6,
        },
        0,
    );
    let particles = ambient.build(&terrain, origin, camera.forward());
    assert_eq!(particles.vertices.len(), 26 * 4);
    renderer.update_camera(&camera);
    let empty = renderer.capture_image()?;
    renderer.replace_relative_particles(&particles, origin);
    renderer.update_camera(&camera);
    let burst = renderer.capture_image()?;
    assert_ne!(burst, empty);
    burst.save(dir.join("water-entry-bubbles-splashes.png"))?;
    renderer.replace_relative_particles(&Mesh::default(), origin);

    entities.clear();
    entities.own_id = Some(99);
    entities.own_feet = DVec3::new(9., 1., 8.);
    entities.apply(
        Update::Spawn {
            id: 12,
            kind: Kind::Item {
                id: 264,
                damage: 0,
                count: 3,
            },
            position: DVec3::new(6., 1.5, 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    entities.collect(12, 99, now);
    let mut previous = None;
    for ms in [0, 50, 100, 150] {
        let at = now + Duration::from_millis(ms);
        let mesh =
            crate::entity_mesh::build_world_view(&entities, at, 0., None, origin, camera.forward());
        assert_eq!(mesh.vertices.is_empty(), ms == 150);
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        if let Some(prev) = previous {
            assert_ne!(image, prev);
        }
        image.save(dir.join(format!("pickup-flight-{ms}.png")))?;
        previous = Some(image);
    }

    let mut inventory = Inventory::default();
    let mut slots = [None; 45];
    slots[36] = Some(ItemStack {
        id: 264,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    });
    inventory.set_items(0, &slots);
    let mut hud = crate::hud::Hud::new(20);
    let hand = crate::first_person::FirstPerson::default();
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.update_camera(&camera);
    let normal = renderer.capture_image()?;
    normal.save(dir.join("hud-before-pickup.png"))?;
    inventory.set_slot(
        0,
        36,
        Some(ItemStack {
            id: 264,
            count: 2,
            damage: 0,
            enchants: Default::default(),
        }),
    );
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.update_camera(&camera);
    let pop = renderer.capture_image()?;
    assert_ne!(normal, pop);
    pop.save(dir.join("hud-pickup-pop.png"))?;
    hud.on_fire = true;
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.update_camera(&camera);
    let overlay = renderer.capture_image()?;
    assert_ne!(pop, overlay);
    overlay.save(dir.join("first-person-fire.png"))?;
    inventory.open_player();
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(dir.join("inventory-burning-player.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: validates still/flowing lava animation and vanilla furnace progress sprites"]
fn lava_and_furnace_render() -> Result<()> {
    use crate::{
        inventory::{Inventory, ItemStack},
        terrain::Terrain,
    };
    use glam::{IVec3, Vec3};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/lava-furnace");
    std::fs::create_dir_all(&dir)?;
    let atlas = vanilla_test_atlas()?;
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    for x in 3..13 {
        for z in 3..12 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    for x in 4..7 {
        for z in 4..7 {
            terrain.set_remote_block(IVec3::new(x, 1, z), 11, 0);
        }
    }
    for x in 8..12 {
        for z in 7..10 {
            terrain.set_remote_block(IVec3::new(x, 1, z), 10, ((x - 8) * 2) as u8);
        }
    }
    let mesh = Mesh::build(&terrain);
    assert!(
        mesh.vertices
            .iter()
            .any(|v| v.mode == 37. && v.atlas_tile() == 238)
    );
    let mut renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, (800, 600)))?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(16., 10., 18.), Vec3::new(7.5, 0.8, 7.));
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let initial = renderer.capture_image()?;
    initial.save(dir.join("lava-frame-0.png"))?;
    for _ in 0..6 {
        renderer.lava_animation.advance();
    }
    renderer.water_texture_initialized = false;
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let animated = renderer.capture_image()?;
    assert_ne!(initial, animated);
    animated.save(dir.join("lava-frame-6.png"))?;

    renderer.replace_entities(&Mesh::default());
    // Separate empty-world renderer makes GUI regression images easy to inspect.
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (800, 600)))?;
    let mut inv = Inventory::default();
    inv.open(1, 2, "Server title ignored by vanilla".into(), 3);
    for (slot, id, count) in [(0, 15, 4), (1, 263, 16), (2, 265, 3)] {
        inv.set_slot(
            1,
            slot,
            Some(ItemStack {
                id,
                count,
                damage: 0,
                enchants: Default::default(),
            }),
        );
    }
    let mut hud = crate::hud::Hud::new(20);
    hud.third_person = true;
    let hand = crate::first_person::FirstPerson::default();
    let mut last = None;
    for (name, progress) in [
        ("idle", [0, 0, 0]),
        ("half", [100, 800, 1600]),
        ("nearly-done", [199, 1, 0]),
    ] {
        inv.window.as_mut().unwrap().progress = progress;
        renderer.update_overlay(&hud, &inv, &hand, &atlas.ui.glyph_widths, None, true);
        renderer.update_camera(&camera);
        let frame = renderer.capture_image()?;
        if let Some(previous) = last {
            assert_ne!(previous, frame);
        }
        frame.save(dir.join(format!("furnace-{name}.png")))?;
        last = Some(frame);
    }
    Ok(())
}

#[test]
#[ignore = "GPU: verifies item/sand motion and moving piston meshes reach the final frame"]
fn drops_and_piston_motion_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    let start = std::time::Instant::now();
    let mut dirty = crate::terrain::Dirty::default();
    terrain.set_remote_block(IVec3::new(5, 1, 8), 29, 5);
    terrain.set_remote_block(IVec3::new(6, 1, 8), 35, 14);
    crate::pistons::event(&mut terrain, IVec3::new(5, 1, 8), 0, 5, start, &mut dirty);
    let mut entities = Entities::default();
    for (id, kind, x) in [
        (
            1,
            Kind::Item {
                id: 1,
                damage: 0,
                count: 21,
            },
            6.,
        ),
        (
            2,
            Kind::Item {
                id: 264,
                damage: 0,
                count: 4,
            },
            8.,
        ),
        (3, Kind::Object { kind: 70 }, 10.),
    ] {
        entities.apply(
            Update::MovingSpawn {
                spawn: Box::new(Update::Spawn {
                    id,
                    kind,
                    position: DVec3::new(x, 3., 8.),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Default::default(),
                }),
                velocity: DVec3::new(0.1, 0.2, 0.),
            },
            start,
        )?;
    }
    let atlas = Atlas::load(None, false)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(13., 7., 17.), Vec3::new(8., 2., 8.));
    let origin = camera.precise_position();
    renderer.update_camera(&camera);
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/drop-simulation");
    std::fs::create_dir_all(&dir)?;
    let mut previous = None;
    for ms in [0, 75, 125, 175, 250] {
        let now = start + Duration::from_millis(ms);
        entities.advance(now, &terrain);
        crate::pistons::advance(&mut terrain, now, &mut dirty);
        renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
        let mut mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin);
        crate::pistons::append(&mut mesh, &terrain, now, origin);
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        let frame = renderer.capture_image()?;
        if let Some(previous) = previous {
            assert!(
                frame != previous,
                "animation did not change the GPU frame at {ms}ms"
            );
        }
        frame.save(dir.join(format!("frame-{ms:03}.png")))?;
        previous = Some(frame);
    }
    Ok(())
}

#[test]
#[ignore = "GPU and local vanilla assets: saves dropped items flat and with 1.12's thickness"]
fn dropped_items_render_flat_and_3d() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
        }
    }
    let start = std::time::Instant::now();
    let mut entities = Entities::default();
    // A diamond, a sword, piles of apples and arrows, a sapling, and stone as it always was.
    for (n, (id, count)) in [(264, 1), (267, 1), (260, 64), (262, 20), (6, 3), (1, 21)]
        .into_iter()
        .enumerate()
    {
        entities.apply(
            Update::Spawn {
                id: n as i32 + 1,
                kind: Kind::Item {
                    id,
                    damage: 0,
                    count,
                },
                position: DVec3::new(6.5 + n as f64 * 0.8, 1.125, 8.5),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            start,
        )?;
    }
    let atlas = Atlas::load(None, false)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 480)))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8.5, 2.6, 11.2), Vec3::new(8.5, 1.3, 8.5));
    let origin = camera.precise_position();
    renderer.update_camera(&camera);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/dropped-items");
    std::fs::create_dir_all(&dir)?;
    let mut frames = Vec::new();
    for (on, name) in [(false, "flat"), (true, "3d"), (true, "3d-later")] {
        crate::object_mesh::set_items_3d(on);
        let now = start + Duration::from_millis(if name == "3d-later" { 900 } else { 0 });
        let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin);
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        let frame = renderer.capture_image()?;
        frame.save(dir.join(format!("{name}.png")))?;
        frames.push(frame);
    }
    crate::object_mesh::set_items_3d(false);
    // The choice shows, and the thick items turn.
    assert!(frames[0] != frames[1] && frames[1] != frames[2]);
    Ok(())
}

/// The Better Leaves mod from `mods/`, run by the real mod host: a tree as the game draws
/// it and as the mod does, with the leaves it drops, for looking at. The pictures go to
/// `.local/screenshots/better-leaves/`. It sets the mesher's block models, which every
/// mesh in the process reads: run it by itself.
#[test]
#[ignore = "GPU: captures the Better Leaves mod's bushes and leaves; run it by itself"]
fn better_leaves_mod_renders() -> Result<()> {
    use crate::modding::{mod_events::HostView, mod_host::ModHost};
    use glam::{DVec3, IVec3, Vec3};
    // With OXIDE_TEST_PACK naming a texture pack, as that pack draws it.
    let pack = std::env::var_os("OXIDE_TEST_PACK").map(std::path::PathBuf::from);
    let mut atlas = match &pack {
        Some(pack) => vanilla_test_atlas()?.with_pack(pack)?,
        None => vanilla_test_atlas()?,
    };
    let root = std::env::temp_dir().join(format!("oxide-gpu-better-leaves-{}", std::process::id()));
    let installed = root.join("mods/local/better-leaves");
    fn copy(source: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/better-leaves"),
        &installed,
    )?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());

    // A lawn, an oak and a spruce.
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.lighting.fancy = true;
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    let mut leaf_blocks = Vec::new();
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 63, z), crate::block::GRASS, 0);
        }
    }
    for (trunk, kind) in [(IVec3::new(5, 64, 8), 0), (IVec3::new(11, 64, 8), 1)] {
        for y in 0..5 {
            terrain.set_remote_block(trunk + IVec3::Y * y, crate::block::LOG, kind);
        }
        for y in 3..7 {
            let reach: i32 = if y < 5 { 2 } else { 1 };
            for x in -reach..=reach {
                for z in -reach..=reach {
                    let at = trunk + IVec3::new(x, y, z);
                    if terrain.block(at) == 0 && (x.abs() + z.abs() < reach * 2 || y == 3) {
                        terrain.set_remote_block(at, crate::block::LEAVES, kind);
                        leaf_blocks.push((at, crate::block::LEAVES, kind));
                    }
                }
            }
        }
    }
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 67.5, 17.5), Vec3::new(8., 67., 8.));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/screenshots")
        .join(if pack.is_some() {
            "better-leaves-pack"
        } else {
            "better-leaves"
        });
    std::fs::create_dir_all(&dir)?;

    // As the game draws it.
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (854, 480),
    ))?;
    renderer.update_camera(&camera);
    let plain = renderer.capture_image()?;
    plain.save(dir.join("plain.png"))?;

    // As the mod does: its tiles in the atlas, its model in the mesher.
    let tiles = host.take_tiles().context("the mod filled no tiles")?;
    let models = host.take_models().context("the mod set no model")?;
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(tiles);
    drawing.paint(&mut atlas, pack.as_deref());
    crate::mesh::set_opaque_tiles(atlas.opaque_tiles());
    crate::mesh::set_block_models(Some(crate::mesh::BlockModels::new(models)));
    let bushy = Mesh::build(&terrain);
    crate::mesh::set_block_models(None);
    let mut renderer = pollster::block_on(Renderer::new(None, &bushy, &atlas, (854, 480)))?;
    renderer.update_camera(&camera);
    let modded = renderer.capture_image()?;
    modded.save(dir.join("bushy.png"))?;
    let changed = plain
        .pixels()
        .zip(modded.pixels())
        .filter(|(a, b)| a != b)
        .count();
    anyhow::ensure!(changed > 5_000, "the mod changed {changed} pixels");
    // Its textures are drawn whole, in an atlas enlarged for them, and the lawn in front of
    // the trees is to the pixel what it was.
    anyhow::ensure!(atlas.pixels.width() >= 32 * 16);
    anyhow::ensure!(
        (400..480).all(|y| (0..854).all(|x| plain.get_pixel(x, y) == modded.get_pixel(x, y))),
        "the lawn changed"
    );

    // The leaves it drops: the display ticks of every leaf block, until some have fallen.
    let mut chunks = std::collections::BTreeMap::new();
    chunks.insert((0, 0), terrain.chunks[&(0, 0)].clone());
    let view = HostView {
        in_world: true,
        blocks: Some(Arc::new(crate::modding::mod_events::WorldView {
            chunks,
            rain: 0.,
            thunder: 0.,
        })),
        ..HostView::default()
    };
    let origin = camera.precise_position();
    let mut ambient = crate::ambient_particles::Ambient::default();
    ambient.advance(0., &terrain, origin);
    host.advance(view, false, Vec::new(), &[], 0.05);
    let mut dropped = 0;
    for _ in 0..400 {
        host.display_ticks(&leaf_blocks);
        for particle in host.take_particles() {
            dropped += usize::from(ambient.spawn_mod(particle));
        }
        ambient.advance(0.05, &terrain, DVec3::new(8., 66., 8.));
    }
    anyhow::ensure!(
        dropped > 20,
        "only {dropped} leaves fell: {:#?}",
        host.log(20)
    );
    renderer.replace_relative_particles(&ambient.build(&terrain, origin, camera.forward()), origin);
    renderer.update_camera(&camera);
    let falling = renderer.capture_image()?;
    falling.save(dir.join("falling.png"))?;
    let leaves = modded
        .pixels()
        .zip(falling.pixels())
        .filter(|(a, b)| a != b)
        .count();
    println!("{dropped} leaves fell; they cover {leaves} pixels; the bushes changed {changed}");
    anyhow::ensure!(leaves > 50, "the fallen leaves cover {leaves} pixels");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// `oxide.blocks.light` as better-light used it up to 0.11.0, run by the real mod host: a floor
/// with a torch, a lit redstone torch, glowstone and lava, as the game draws it and as the mod
/// does, at night. The pictures go to `.local/screenshots/painted-light/`. It sets the mesher's light
/// colours, which every mesh in the process reads: run it by itself.
#[test]
#[ignore = "GPU: captures the corners a mod paints in a light's colour; run it by itself"]
fn painted_light_renders() -> Result<()> {
    use crate::modding::mod_host::ModHost;
    use glam::{IVec3, Vec3};
    let atlas = vanilla_test_atlas()?;
    let root = std::env::temp_dir().join(format!("oxide-gpu-painted-light-{}", std::process::id()));
    let installed = root.join("mods/local/painter");
    std::fs::create_dir_all(installed.join("scripts"))?;
    std::fs::write(
        installed.join("mod.json"),
        r#"{"format":1,"id":"painter","name":"Painter","version":"1.0.0","api":"0.3"}"#,
    )?;
    std::fs::write(
        installed.join("scripts/main.luau"),
        "for _, id in { 51, 50, 89, 10, 11 } do oxide.blocks.light(id, 0xFFD249) end\n\
         oxide.blocks.light(76, 0xFF0000)\n",
    )?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let lights = host.take_light_colors().context("the mod set no colours")?;

    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    // Night: the sky gives four of its fifteen.
    terrain.lighting.sky_subtracted = 11;
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 63, z), crate::block::STONE, 0);
        }
    }
    for x in 10..13 {
        for z in 9..12 {
            terrain.set_remote_block(IVec3::new(x, 63, z), crate::block::LAVA_STILL, 0);
        }
    }
    terrain.set_remote_block(IVec3::new(4, 64, 6), crate::block::TORCH, 5);
    terrain.set_remote_block(IVec3::new(7, 64, 9), 76, 5);
    terrain.set_remote_block(IVec3::new(4, 64, 11), crate::block::GLOWSTONE, 0);
    terrain.set_remote_block(IVec3::new(8, 64, 5), crate::block::STONE, 0);
    terrain.set_remote_block(IVec3::new(8, 65, 5), crate::block::STONE, 0);
    terrain.set_remote_block(IVec3::new(8, 65, 6), crate::block::TORCH, 3);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 70., 17.), Vec3::new(8., 63., 8.));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/painted-light");
    std::fs::create_dir_all(&dir)?;
    let capture = |mesh: &Mesh| -> Result<image::RgbaImage> {
        let mut renderer = pollster::block_on(Renderer::new(None, mesh, &atlas, (854, 480)))?;
        renderer.set_environment(&terrain, 18_000, 0., Vec3::new(8., 70., 17.));
        renderer.update_camera(&camera);
        renderer.capture_image()
    };
    let plain = capture(&Mesh::build(&terrain))?;
    plain.save(dir.join("plain.png"))?;
    crate::mesh::set_light_colors(Some(crate::mesh::LightColors::new(
        lights
            .into_iter()
            .map(|(block, color)| (block, crate::biome::rgb(color))),
    )));
    let coloured = Mesh::build(&terrain);
    crate::mesh::set_light_colors(None);
    let lit = capture(&coloured)?;
    lit.save(dir.join("coloured.png"))?;
    let changed = plain
        .pixels()
        .zip(lit.pixels())
        .filter(|(a, b)| a != b)
        .count();
    println!("the lights changed {changed} pixels");
    anyhow::ensure!(changed > 2_000, "the mod changed {changed} pixels");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
#[ignore = "GPU: tall grass off its block's middle beside centred flowers, and a dropped grass block in the dark"]
fn tall_grass_offsets_and_dark_drops_render() -> Result<()> {
    use crate::{
        chunk::Chunk,
        entities::{Entities, Kind, Metadata, Update},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    let mut terrain = Terrain::empty();
    for cx in -1..=2 {
        for cz in -1..=1 {
            let mut c = Chunk::new();
            // The chunk to the east is unlit but for the cells the dropped blocks lie in.
            let sky = if cx == 1 { 0 } else { 255 };
            Arc::make_mut(&mut c).sky_light.inner.fill(sky);
            terrain.chunks.insert((cx, cz), c);
        }
    }
    for x in 0..32 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 63, z), crate::block::GRASS, 0);
        }
    }
    // Rows of tall grass, ferns and flowers, a block apart so each one's place shows.
    for x in (2..14).step_by(2) {
        terrain.set_remote_block(IVec3::new(x, 64, 4), crate::block::DANDELION, 0);
        terrain.set_remote_block(IVec3::new(x, 64, 6), crate::block::TALL_GRASS, 1);
        terrain.set_remote_block(IVec3::new(x, 64, 8), crate::block::TALL_GRASS, 2);
        terrain.set_remote_block(IVec3::new(x, 64, 10), crate::block::POPPY, 0);
    }
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let drops = [
        (2, DVec3::new(8.5, 64.125, 13.5)),
        (44, DVec3::new(10.5, 64.125, 13.5)),
        (2, DVec3::new(20.5, 64.125, 8.5)),
        (44, DVec3::new(22.5, 64.125, 8.5)),
    ];
    for (i, (id, position)) in drops.into_iter().enumerate() {
        let cell = position.floor().as_ivec3();
        if cell.x >= 16 {
            let chunk = terrain.chunks.get_mut(&(1, 0)).unwrap();
            Arc::make_mut(chunk).set_block_light(cell, 7);
        }
        entities.apply(
            Update::Spawn {
                id: i as i32,
                kind: Kind::Item {
                    id,
                    damage: 0,
                    count: 1,
                },
                position,
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut camera = Camera::new(&terrain);
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1100, 750),
    ))?;
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/v1.1.4");
    std::fs::create_dir_all(&dir)?;
    for (name, eye, target) in [
        // From straight above, a plant's cross shows where in its block it stands.
        (
            "plants-above",
            Vec3::new(8., 76., 7.01),
            Vec3::new(8., 64., 7.),
        ),
        ("plants", Vec3::new(8., 67., 14.), Vec3::new(8., 64., 6.)),
        (
            "drops-lit",
            Vec3::new(9.5, 65.2, 15.5),
            Vec3::new(9.5, 64.3, 13.5),
        ),
        (
            "drops-dark",
            Vec3::new(21.5, 65.2, 10.5),
            Vec3::new(21.5, 64.3, 8.5),
        ),
    ] {
        camera.look_at(eye, target);
        let origin = camera.precise_position();
        renderer.set_environment(&terrain, 6000, 0., camera.position);
        let objects = crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&terrain),
            origin,
            camera.forward(),
        );
        renderer.replace_relative_entities(&objects, origin);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        if name == "drops-dark" {
            // The grass block, on the left, is dim all over: its sides were bright, lit by
            // no light. The sky and the lit chunk beyond are outside this part.
            let brightest = image
                .enumerate_pixels()
                .filter(|(x, y, _)| (200..400).contains(x) && (300..450).contains(y))
                .map(|(_, _, p)| p[0].max(p[1]).max(p[2]))
                .max()
                .unwrap();
            assert!(
                (20..110).contains(&brightest),
                "the grass block's brightest pixel is {brightest}"
            );
        }
    }
    Ok(())
}

/// A dimension a mod adds, as the game makes and draws it: the land is generated and
/// decorated from the mod's description, with the mod's own blocks, and pictures are taken
/// of it. With `OXIDE_TEST_MOD` naming a mod's folder it is that mod's first dimension; left
/// out, a small mod made here of Beta's own pictures.
#[test]
#[ignore = "GPU: generates and draws a mod's dimension; pictures in .local/screenshots/mod-dimension"]
fn mod_dimension_renders() -> Result<()> {
    use crate::modding::mod_host::ModHost;
    use glam::{IVec3, Vec3};
    let mut atlas = vanilla_test_atlas()?;
    let root = std::env::temp_dir().join(format!("oxide-gpu-mod-dimension-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let installed = root.join("mods/local/islands");
    fn copy(source: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    let given = std::env::var_os("OXIDE_TEST_MOD").map(std::path::PathBuf::from);
    match &given {
        Some(folder) => copy(folder, &installed)?,
        None => {
            std::fs::create_dir_all(installed.join("scripts"))?;
            std::fs::write(
                installed.join("mod.json"),
                r#"{"format":1,"id":"islands","version":"1.0.0","api":"0.10"}"#,
            )?;
            std::fs::write(
                installed.join("scripts/main.luau"),
                r#"
                oxide.blocks.add(200, { name = "Sky Stone", tile = 16, hardness = 1, tool = "pickaxe" })
                oxide.blocks.add(201, { name = "Sky Turf", tiles = { top = 66, side = 68, bottom = 2 }, sound = "grass" })
                oxide.blocks.add(202, { name = "Sky Soil", tile = 2, sound = "gravel" })
                oxide.blocks.add(203, { name = "Cloud", shape = "clear", solid = false, tile = 66, opacity = 3,
                    colors = { [1] = 0x38ACEC } })
                oxide.blocks.add(204, { name = "Glow Ore", tile = 105, light = 12 })
                oxide.blocks.add(205, { name = "Sky Flower", shape = "cross", tile = 12, on = { 201, 202 } })
                oxide.dimensions.add(5, {
                    name = "the Sky",
                    land = { stone = 200, top = 201, filler = 202 },
                    features = {
                        { kind = "vein", block = 204, size = 12, count = 12 },
                        { kind = "plants", block = 205, count = 3 },
                        { kind = "cloud", block = { 203, 1 }, size = 12, chance = 4, from = 40, span = 50 },
                        { kind = "cloud", block = 203, size = 40, flat = true, chance = 6, from = 4, span = 20 },
                        { kind = "trees", count = 1, kinds = { { log = 17, leaves = 18 } } },
                        { kind = "lake", liquid = 9, chance = 3 },
                    },
                    sky = 0xC0C0FF, fog = 0x8080A0, time = 6000, clouds = false, weather = false,
                })
                "#,
            )?;
        }
    }
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let content = host
        .take_content()
        .filter(|content| !content.dimensions.is_empty())
        .with_context(|| format!("the mod added no dimension: {:#?}", host.log(20)))?;
    let (&dimension, spec) = content.dimensions.iter().next().expect("checked");
    let (sky, land) = (spec.sky, spec.land);
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(host.take_tiles().unwrap_or_default());
    drawing.paint(&mut atlas, None);
    drawing.set_item_tiles(host.take_item_tiles().unwrap_or_default());
    drawing.paint_items(&mut atlas);
    crate::mesh::set_opaque_tiles(atlas.opaque_tiles());
    let blocks = content.blocks.len();
    let _installed = crate::content::Installing::new(content);

    // The land about the origin, generated and decorated as a world's is.
    let generator = crate::generation::Generator::of(20_261_220, dimension)
        .context("the game knows no such dimension")?;
    let mut area = crate::decoration::tests::Area::new(&generator);
    let reach = 7;
    for cx in -reach..=reach {
        for cz in -reach..=reach {
            area.load((cx, cz));
        }
    }
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.lighting.fancy = true;
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    terrain.lighting.dimension = dimension;
    let mut used = std::collections::BTreeMap::new();
    for (&key, chunk) in &area.chunks {
        for &id in &chunk.block {
            *used.entry(id).or_insert(0_usize) += 1;
        }
        terrain.chunks.insert(key, chunk.clone());
    }
    anyhow::ensure!(
        used.get(&land.stone).copied().unwrap_or(0) > 10_000
            && used.get(&land.top).copied().unwrap_or(0) > 1_000,
        "the land is not made of the mod's blocks: {used:?}"
    );
    println!("{blocks} blocks added; in the land: {used:?}");

    // The highest land near the middle, to stand on and to look at.
    let top = |x: i32, z: i32| {
        (1..127)
            .rev()
            .find(|&y| terrain.block(IVec3::new(x, y, z)) == land.top)
    };
    let (mut best, mut at) = (0, IVec3::ZERO);
    for x in -40..40 {
        for z in -40..40 {
            if let Some(y) = top(x, z).filter(|&y| y > best) {
                (best, at) = (y, IVec3::new(x, y, z));
            }
        }
    }
    anyhow::ensure!(best > 0, "no land near the middle");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mod-dimension");
    std::fs::create_dir_all(&dir)?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let mut camera = Camera::new(&terrain);
    let stand = at.as_vec3() + Vec3::new(0.5, 2.62, 0.5);
    let mut pictures = Vec::new();
    for (name, eye, target) in [
        ("standing", stand, stand + Vec3::new(10., -1.5, 6.)),
        (
            "across",
            stand + Vec3::new(0., 6., 0.),
            stand + Vec3::new(-20., -4., -12.),
        ),
        ("above", Vec3::new(0., 150., 70.), Vec3::new(0., 60., 0.)),
        ("below", Vec3::new(30., 6., 30.), Vec3::new(0., 60., 0.)),
    ] {
        camera.look_at(eye, target);
        renderer.set_environment(&terrain, 6000, 0., camera.position);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        pictures.push((name, image));
    }
    // The sky has the mod's colour, and the land is in the picture.
    if let Some(sky) = sky {
        let (_, above) = &pictures[2];
        let corner = above.get_pixel(4, 4).0;
        let want = sky.map(|channel| (channel * 255.) as i32);
        anyhow::ensure!(
            (0..3).all(|i| (i32::from(corner[i]) - want[i]).abs() < 60),
            "the sky is {corner:?}, not near {want:?}"
        );
    }
    for (name, image) in &pictures {
        let first = image.get_pixel(0, 0);
        let other = image.pixels().filter(|pixel| *pixel != first).count();
        anyhow::ensure!(
            other > 20_000,
            "{name} shows next to nothing: {other} pixels"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
