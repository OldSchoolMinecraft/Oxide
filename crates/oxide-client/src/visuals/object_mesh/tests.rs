use super::*;
use crate::entities::{Entities, Kind, Metadata, Update};
use std::{sync::Arc, time::Instant};
#[test]
fn objects_use_real_geometry() {
    let now = Instant::now();
    for (kind, count) in [
        (1, 120),
        (10, 144),
        (11, 168),
        (12, 168),
        (50, 24),
        (60, 24),
        (61, 4),
        (62, 4),
        (63, 4),
        (70, 24),
        (71, 24),
        (90, 4),
    ] {
        let mut entities = Entities::default();
        entities
            .apply(
                Update::Spawn {
                    id: 1,
                    kind: Kind::Object { kind },
                    position: DVec3::ZERO,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                },
                now,
            )
            .unwrap();
        let mesh = crate::entity_mesh::build(&entities, now, 0.);
        assert_eq!(mesh.vertices.len(), count, "object {kind}");
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.mode != 2. && v.position.iter().all(|v| v.is_finite())),
            "object {kind}"
        );
    }
    for (title, w, h, _, _) in &capture().art {
        let mut mesh = Mesh::default();
        painting(&mut mesh, title, Vec3::ZERO, 0., |_, _| 1.);
        assert_eq!(
            mesh.vertices.len(),
            usize::from(*w / 16) * usize::from(*h / 16) * 24
        );
        assert!(mesh.vertices.iter().all(|v| v.tile == Skin::Art as u32));
    }
}
#[test]
fn painting_tiles_lighting() {
    // A 32x16 painting hung facing south (direction 2) on the wall at z = 0.
    let mut t = Terrain::empty();
    let mut c = crate::chunk::Chunk::new();
    Arc::make_mut(&mut c).sky_light.inner.fill(0);
    Arc::make_mut(&mut c).set_block_light(IVec3::new(4, 64, 1), 15);
    t.chunks.insert((0, 0), c);
    let mut entities = Entities::default();
    let now = Instant::now();
    let centre = DVec3::new(4., 64.5, 1.0625);
    entities
        .apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Painting {
                    title: "Pool".into(),
                    direction: 2,
                    width: 32,
                    height: 16,
                },
                position: centre,
                yaw: std::f32::consts::PI,
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )
        .unwrap();
    // Facing south, the tile 8 pixels along is at x - 0.5 and the other at x + 0.5.
    assert_eq!(painting_tile(centre, 2, 8., 0.), IVec3::new(3, 64, 1));
    assert_eq!(painting_tile(centre, 2, -8., 0.), IVec3::new(4, 64, 1));
    let mut mesh = Mesh::default();
    append_entity(
        &mut mesh,
        &entities.tracked[&1],
        now,
        Some(&t),
        DVec3::ZERO,
        Vec3::Z,
    );
    assert_eq!(mesh.vertices.len(), 48);
    let lit = t.brightness(IVec3::new(4, 64, 1), 0);
    let dark = t.brightness(IVec3::new(3, 64, 1), 0);
    assert!(lit > dark);
    let tints: Vec<f32> = mesh.vertices.chunks(24).map(|v| v[0].tint[0]).collect();
    assert_eq!(tints, [lit, dark]);
    // The front faces south and is lit as such; the top edge has Beta's downward normal.
    let front = mesh.vertices[0].shade;
    assert!((front - crate::lighting::model_light(Vec3::Z)).abs() < 1e-5);
    assert!((mesh.vertices[8].shade - crate::lighting::model_light(Vec3::NEG_Y)).abs() < 1e-5);
}
#[test]
fn sign_geometry_matches_java() {
    let mut t = Terrain::empty();
    let mut c = crate::chunk::Chunk::new();
    Arc::make_mut(&mut c).sky_light.inner.fill(255);
    Arc::make_mut(&mut c).set_block(IVec3::new(8, 64, 8), 63, 0);
    t.chunks.insert((0, 0), c);
    t.update_sign(
        IVec3::new(8, 64, 8),
        ["A".into(), String::new(), String::new(), String::new()],
    );
    let mut mesh = Mesh::default();
    sign(&mut mesh, &t, IVec3::new(8, 64, 8), 63, 0);
    assert_eq!(mesh.vertices.len(), 48);
    let lo = mesh
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::INFINITY, f32::min);
    let hi = mesh
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert_eq!(lo, 64.);
    assert!((hi - (65. + 1. / 12.)).abs() < 1e-5);
    let mut text = Mesh::default();
    sign_text(&mut text, &t, DVec3::ZERO, &[6; 256]);
    assert_eq!(text.vertices.len(), 4);
    assert!(text.vertices.iter().all(|v| v.position[2] > 8.5 + 1. / 24.));
    for meta in [2, 3, 4, 5] {
        let mut wall = Mesh::default();
        sign(&mut wall, &t, IVec3::new(8, 64, 8), 68, meta);
        assert_eq!(wall.vertices.len(), 24);
    }
}
#[test]
fn distant_signs_keep_geometry() {
    let terrain = Terrain::empty();
    for (id, meta) in (0..16)
        .map(|meta| (63, meta))
        .chain((2..=5).map(|meta| (68, meta)))
    {
        let mut reference = Mesh::default();
        sign(&mut reference, &terrain, IVec3::new(9, 64, 9), id, meta);
        for offset in [
            65_536,
            -65_536,
            1_048_576,
            -1_048_576,
            30_000_000,
            -30_000_000,
        ] {
            let mut mesh = Mesh::default();
            sign(
                &mut mesh,
                &terrain,
                IVec3::new(offset + 9, 64, offset + 9),
                id,
                meta,
            );
            let translation = DVec3::new(offset as f64, 0., offset as f64);
            let bounds = crate::render_scene::Bounds::of(&mesh).unwrap();
            for (v, expected) in mesh.vertices.iter().zip(&reference.vertices) {
                let exact = Vec3::from_array(v.position).as_dvec3()
                    + Vec3::from_array(v.position_low).as_dvec3();
                let relative = exact - translation;
                let expected_position = Vec3::from_array(expected.position).as_dvec3()
                    + Vec3::from_array(expected.position_low).as_dvec3();
                assert!(
                    relative.abs_diff_eq(expected_position, 1e-7),
                    "id={id}, meta={meta}, offset={offset}"
                );
                assert_eq!(v.tint, expected.tint);
                assert_eq!(v.shade, expected.shade);
                assert!(exact.cmpge(bounds.min.as_dvec3()).all());
                assert!(exact.cmple(bounds.max.as_dvec3()).all());
            }
        }
    }
}

#[test]
fn carts_follow_rail_centers() {
    let mut t = Terrain::empty();
    t.chunks.insert((-1, -1), crate::chunk::Chunk::new());
    let cell = IVec3::new(-8, 64, -8);
    let pos = cell.as_dvec3() + DVec3::new(0.5, 0.3, 0.5);
    for (meta, height) in [(0, 64.5), (1, 64.5), (2, 65.), (3, 65.), (4, 65.), (5, 65.)] {
        t.set_remote_block(cell, 66, meta);
        let (point, yaw, pitch) = cart_pose(&t, pos).unwrap();
        assert!((point.y - height).abs() < 1e-12, "rail {meta}");
        assert!(yaw.is_finite());
        assert_eq!(pitch != 0., meta >= 2);
    }
    t.set_remote_block(cell, 66, 6);
    let point = rail_point(&t, pos).unwrap();
    assert!((point.x - (-7.25)).abs() < 1e-12);
    assert!((point.z - (-7.25)).abs() < 1e-12);
}

/// RenderArrow's model as one matrix places it, position and all: the numbers `ArrowShape`
/// has to give.
fn arrow_by_matrix(mesh: &mut Mesh, pos: Vec3, yaw: f32, pitch: f32, brightness: f32) {
    let frame = Mat4::from_translation(pos)
        * Mat4::from_rotation_y(yaw - std::f32::consts::FRAC_PI_2)
        * Mat4::from_rotation_z(pitch)
        * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_4)
        * Mat4::from_scale(Vec3::splat(0.05625))
        * Mat4::from_translation(Vec3::new(-4., 0., 0.));
    for reverse in [false, true] {
        let mut p = [
            [-7., -2., -2.],
            [-7., -2., 2.],
            [-7., 2., 2.],
            [-7., 2., -2.],
        ];
        if reverse {
            p.reverse();
        }
        quad(
            mesh,
            p.map(|p| frame.transform_point3(p.into())),
            [
                [0., 5. / 32.],
                [5. / 32., 5. / 32.],
                [5. / 32., 10. / 32.],
                [0., 10. / 32.],
            ],
            14.,
            Skin::Arrow as u32,
            [brightness; 3],
            1.,
        );
    }
    for i in 1..=4 {
        let rotation = Quat::from_rotation_x(i as f32 * std::f32::consts::FRAC_PI_2);
        quad(
            mesh,
            [[-8., -2., 0.], [8., -2., 0.], [8., 2., 0.], [-8., 2., 0.]]
                .map(|p| frame.transform_point3(rotation * Vec3::from_array(p))),
            [[0., 0.], [0.5, 0.], [0.5, 5. / 32.], [0., 5. / 32.]],
            14.,
            Skin::Arrow as u32,
            [brightness; 3],
            1.,
        );
    }
}

/// Both meshes hold the same vertices, number for number, and the same triangles.
fn assert_same_mesh(a: &Mesh, b: &Mesh, what: &str) {
    assert_eq!(a.indices, b.indices, "{what}");
    assert_eq!(a.vertices.len(), b.vertices.len(), "{what}");
    for (i, (a, b)) in a.vertices.iter().zip(&b.vertices).enumerate() {
        assert_eq!(a.position, b.position, "{what}, vertex {i}");
        assert_eq!(a.position_low, b.position_low, "{what}, vertex {i}");
        assert_eq!(a.uv, b.uv, "{what}, vertex {i}");
        assert_eq!(a.tint, b.tint, "{what}, vertex {i}");
        assert_eq!(
            (a.shade, a.mode, a.tile),
            (b.shade, b.mode, b.tile),
            "{what}, vertex {i}"
        );
    }
}

#[test]
fn arrow_shape_is_its_matrix_to_the_bit() {
    let mut random = crate::biome::JavaRandom::new(60);
    let mut turns = vec![(0., 0.), (std::f32::consts::FRAC_PI_2, 0.), (-3., 1.5)];
    turns.extend((0..300).map(|_| (random.float() * 8. - 4., random.float() * 4. - 2.)));
    for (yaw, pitch) in turns {
        let shape = ArrowShape::new(yaw, pitch);
        assert!(shape.turned(yaw, pitch) && !shape.turned(yaw + 0.001, pitch));
        let mut places = vec![
            Vec3::ZERO,
            Vec3::new(-0., 64., 0.),
            Vec3::new(-31.5, -7.25, 30.),
        ];
        places.extend((0..4).map(|_| {
            Vec3::new(
                random.float() - 0.5,
                random.float() - 0.5,
                random.float() - 0.5,
            ) * 80.
        }));
        // One shape serves the arrow wherever it is drawn from.
        for pos in places {
            let light = random.float();
            let (mut by_matrix, mut by_shape) = (Mesh::default(), Mesh::default());
            arrow_by_matrix(&mut by_matrix, pos, yaw, pitch, light);
            shape.append(&mut by_shape, pos, light);
            assert_same_mesh(
                &by_matrix,
                &by_shape,
                &format!("yaw {yaw} pitch {pitch} at {pos}"),
            );
        }
    }
}

#[test]
fn arrows_keep_shape_and_light_between_frames() {
    use std::time::Duration;
    let tick = Instant::now();
    let kind = || Kind::Object { kind: 60 };
    let at = DVec3::new(8.5, 64.1, 8.5);
    let (yaw, pitch) = (0.7, -0.4);
    let mut entities = Entities::default();
    // Stuck where the local world last ticked it.
    entities.mirror(1, kind(), (at, at), yaw, tick);
    entities.aim(1, (yaw, yaw), (pitch, pitch));
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    // Under the open sky, with a lamp's worth of block light in the arrow's own block.
    Arc::make_mut(&mut chunk).set_block_light(IVec3::new(8, 64, 8), 13);
    terrain.chunks.insert((0, 0), chunk);
    let draw = |entities: &Entities, terrain: Option<&Terrain>, now: Instant, origin: DVec3| {
        let mut mesh = Mesh::default();
        let arrow = &entities.tracked[&1];
        assert!(append_entity(
            &mut mesh,
            arrow,
            now,
            terrain,
            origin,
            Vec3::NEG_Z
        ));
        mesh
    };
    let fresh = |origin: DVec3, yaw: f32, light: f32| {
        let mut mesh = Mesh::default();
        arrow_by_matrix(&mut mesh, (at - origin).as_vec3(), yaw, pitch, light);
        mesh
    };
    let day = terrain.brightness(IVec3::new(8, 64, 8), 0);
    let first = draw(&entities, Some(&terrain), tick, DVec3::ZERO);
    assert_same_mesh(&first, &fresh(DVec3::ZERO, yaw, day), "first frame");
    // Later in the tick and from somewhere else, it is the same arrow moved over.
    let later = tick + Duration::from_millis(30);
    let origin = DVec3::new(3.25, 60., -12.5);
    let moved = draw(&entities, Some(&terrain), later, origin);
    assert_same_mesh(&moved, &fresh(origin, yaw, day), "from elsewhere");
    // Its light is read once a tick: the sky darkening shows from the next one.
    terrain.lighting.sky_subtracted = 11;
    let night = terrain.brightness(IVec3::new(8, 64, 8), 0);
    assert!(night < day);
    let same_tick = draw(&entities, Some(&terrain), later, DVec3::ZERO);
    assert_same_mesh(&same_tick, &first, "the same tick");
    let next = tick + Duration::from_millis(50);
    entities.mirror(1, kind(), (at, at), yaw, next);
    entities.aim(1, (yaw, yaw), (pitch, pitch));
    let darker = draw(&entities, Some(&terrain), next, DVec3::ZERO);
    assert_same_mesh(&darker, &fresh(DVec3::ZERO, yaw, night), "the next tick");
    // Moved within a tick, it is lit where it is now: out of the lamp's block, dark.
    let dark = terrain.brightness(IVec3::new(8, 70, 8), 0);
    assert!(dark < night);
    let up = at + DVec3::Y * 6.;
    entities.mirror(1, kind(), (up, up), yaw, next);
    entities.aim(1, (yaw, yaw), (pitch, pitch));
    let lifted = draw(&entities, Some(&terrain), next, DVec3::Y * 6.);
    assert_same_mesh(&lifted, &fresh(DVec3::ZERO, yaw, dark), "moved");
    // Turned, it takes a new shape; with no terrain it is fully lit, and what it kept of
    // the terrain's light is still there after.
    entities.mirror(1, kind(), (at, at), yaw + 1., next);
    entities.aim(1, (yaw + 1., yaw + 1.), (pitch, pitch));
    let turned = draw(&entities, None, next, DVec3::ZERO);
    assert_same_mesh(&turned, &fresh(DVec3::ZERO, yaw + 1., 1.), "turned, unlit");
    let lit = draw(&entities, Some(&terrain), next, DVec3::ZERO);
    assert_same_mesh(&lit, &fresh(DVec3::ZERO, yaw + 1., night), "turned");
    // In flight between two ticks it is drawn part of the way, turning as it goes.
    let ahead = at + DVec3::new(1., 0.5, 0.);
    entities.mirror(1, kind(), (at, ahead), yaw, next);
    entities.aim(1, (yaw, yaw + 0.2), (pitch, pitch));
    let half = next + Duration::from_millis(25);
    let flying = draw(&entities, None, half, DVec3::ZERO);
    let (place, turn) = entities.tracked[&1].transform(half);
    let mut expected = Mesh::default();
    arrow_by_matrix(&mut expected, place.as_vec3(), turn, pitch, 1.);
    assert_same_mesh(&flying, &expected, "in flight");
    assert!(place.x > at.x && place.x < ahead.x && turn > yaw && turn < yaw + 0.2);
}

#[test]
fn dropped_items_have_release_1_12s_thickness_when_chosen() {
    let now = Instant::now();
    // The mesh of a dropped stack, where it lies and its own phase.
    let draw = |id: i16, count: u8| {
        let mut entities = Entities::default();
        let kind = Kind::Item {
            id,
            damage: 0,
            count,
        };
        entities
            .apply(
                Update::Spawn {
                    id: 1,
                    kind,
                    position: DVec3::new(2., 64.125, -3.),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                },
                now,
            )
            .unwrap();
        let item = &entities.tracked[&1];
        let mut mesh = Mesh::default();
        assert!(append_entity(
            &mut mesh,
            item,
            now,
            None,
            DVec3::ZERO,
            Vec3::NEG_Z
        ));
        (mesh, item.transform(now).0.as_vec3(), item.drop_phase)
    };
    // Beta's until the other is chosen: a quad for each copy, facing the viewer.
    assert_eq!(draw(264, 1).0.vertices.len(), 4);
    assert_eq!(draw(264, 64).0.vertices.len(), 16);
    let stone = draw(1, 21).0;
    set_items_3d(true);
    // The sprite's two faces and the 64 strips between them, for each of 1.12's copies.
    for (count, copies) in [
        (1, 1),
        (2, 2),
        (16, 2),
        (17, 3),
        (32, 3),
        (33, 4),
        (48, 4),
        (49, 5),
        (64, 5),
    ] {
        assert_eq!(
            draw(264, count).0.vertices.len(),
            copies * 66 * 4,
            "{count} diamonds"
        );
    }
    // A block was a model already, and is the one it was.
    assert_same_mesh(&draw(1, 21).0, &stone, "stone");
    // One diamond, newly dropped: half a block across, a thirty-second thick, standing on the
    // item's feet (an eighth under where Beta draws it from) and turned by its phase alone.
    let (mesh, place, phase) = draw(264, 1);
    let bob = crate::entities::animation_sin(phase) * 0.1 + 0.1;
    let unturn = Quat::from_rotation_y(-phase);
    let own: Vec<Vec3> = mesh
        .vertices
        .iter()
        .map(|v| unturn * (Vec3::from_array(v.position) - place))
        .collect();
    let lo = own.iter().copied().fold(Vec3::INFINITY, Vec3::min);
    let hi = own.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
    // The strips end where the faces do.
    let near = |a: Vec3, b: Vec3| a.abs_diff_eq(b, 1e-5);
    assert!(near(lo, Vec3::new(-0.25, bob - 0.125, -1. / 64.)), "{lo}");
    assert!(near(hi, Vec3::new(0.25, bob + 0.375, 1. / 64.)), "{hi}");
    // Its face to the south reads the right way round: left to right, top to bottom.
    let tile = crate::hud::item_tile(crate::inventory::ItemStack {
        id: 264,
        damage: 0,
        count: 1,
        enchants: Default::default(),
    })
    .unwrap();
    let middle = [tile % 16, tile / 16].map(|n| (n as f32 + 0.5) / 16.);
    let south: Vec<_> = (0..mesh.vertices.len())
        .filter(|&i| {
            let at = own[i] - Vec3::Y * (bob + 0.125);
            at.z > 0.015 && at.x.abs() > 0.24 && at.y.abs() > 0.24
        })
        .take(4)
        .collect();
    assert_eq!(south.len(), 4);
    for i in south {
        let [u, v] = mesh.vertices[i].uv;
        assert!((u - middle[0]).abs() > 0.03 && (v - middle[1]).abs() > 0.03);
        assert_eq!(u > middle[0], own[i].x > 0., "vertex {i}");
        assert_eq!(v > middle[1], own[i].y < bob + 0.125, "vertex {i}");
        assert_eq!(mesh.vertices[i].mode, 17.);
    }
    // A pile's copies stand 0.046875 apart through it, centred on the item, each after the
    // first a little aside; the same pile every frame, and another for another item.
    let depths = |id: i16| {
        let (mesh, place, phase) = draw(id, 64);
        let unturn = Quat::from_rotation_y(-phase);
        mesh.vertices
            .chunks(66 * 4)
            .map(|copy| {
                let sum: Vec3 = copy[..8]
                    .iter()
                    .map(|v| unturn * (Vec3::from_array(v.position) - place))
                    .sum();
                sum / 8.
            })
            .collect::<Vec<_>>()
    };
    let pile = depths(264);
    assert_eq!(pile.len(), 5);
    for (copy, middle) in pile.iter().enumerate() {
        assert!(
            (middle.z - (copy as f32 - 2.) * 0.046875).abs() < 1e-4,
            "copy {copy}"
        );
        assert!(middle.x.abs() <= 0.075 + 1e-4 && (copy == 0) == (middle.x.abs() < 1e-4));
    }
    assert_eq!(pile, depths(264));
    assert!(pile[1].x != depths(265)[1].x);
    set_items_3d(false);
    assert_eq!(draw(264, 64).0.vertices.len(), 16);
}

#[test]
fn a_block_in_the_dark_is_dark_on_every_face() {
    // fs_terrain lights the dirt of a grass block's side by the vertex's shade and only the
    // overlay by its tint: light kept in the tint left the sides bright in the dark.
    let (mut lit, mut dark) = (Mesh::default(), Mesh::default());
    block_cube(&mut lit, crate::block::GRASS, 0, Mat4::IDENTITY, 1.);
    block_cube(&mut dark, crate::block::GRASS, 0, Mat4::IDENTITY, 0.25);
    assert_eq!(lit.vertices.iter().filter(|v| v.mode == 1.).count(), 16);
    for (lit, dark) in lit.vertices.iter().zip(&dark.vertices) {
        assert_eq!(dark.tint, lit.tint);
        assert_eq!(dark.shade, lit.shade * 0.25);
    }
    // A dropped slab is a shape of its own: its faces keep their shades under the light.
    let now = Instant::now();
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(0);
    Arc::make_mut(&mut chunk).set_block_light(IVec3::new(2, 64, 3), 7);
    terrain.chunks.insert((0, 0), chunk);
    let mut entities = Entities::default();
    entities
        .apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Item {
                    id: 44,
                    damage: 0,
                    count: 1,
                },
                position: DVec3::new(2.5, 64.125, 3.5),
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )
        .unwrap();
    let mut slab = Mesh::default();
    append_entity(
        &mut slab,
        &entities.tracked[&1],
        now,
        Some(&terrain),
        DVec3::ZERO,
        Vec3::Z,
    );
    let light = crate::lighting::entity_brightness(&terrain, &entities.tracked[&1]);
    assert!(light > 0. && light < 1., "{light}");
    let shades: std::collections::BTreeSet<_> = slab
        .vertices
        .iter()
        .map(|v| (v.shade / light * 100.).round() as u32)
        .collect();
    assert_eq!(shades, [50, 60, 80, 100].into());
}
