#[test]
fn local_player_walks_classic_when_set() {
    use crate::{
        entities::Entities,
        player_appearance::{Appearances, Look},
        protocol::Pose,
    };
    let start = std::time::Instant::now();
    let mut entities = Entities::default();
    for tick in 0..10 {
        entities.update_local(
            "Local",
            Pose {
                feet: glam::DVec3::new(tick as f64 * 0.1, 0., 0.),
                yaw: 0.,
                pitch: 0.,
            },
            false,
            start + std::time::Duration::from_millis(tick * 50),
        );
    }
    let now = start + std::time::Duration::from_millis(500);
    let appearances = Appearances::fixture(&[(
        "Local",
        Look {
            layer: 0,
            cape: false,
            modern: false,
            slim: false,
        },
    )]);
    let mut make = |classic| {
        entities.set_local_classic_walk(classic);
        super::build_world_appearance(
            &entities,
            now,
            0.,
            None,
            glam::DVec3::ZERO,
            -glam::Vec3::Z,
            Some(&appearances),
        )
    };
    let standard = make(false);
    let classic = make(true);
    assert!(!classic.vertices.is_empty());
    assert!(
        standard
            .vertices
            .iter()
            .zip(&classic.vertices)
            .any(|(a, b)| a.position != b.position),
        "the local player's classic walk setting must change its moving pose"
    );
}
#[test]
fn hydra_walk_matches_java() {
    let mut rows = 0;
    for line in include_str!("../../../../../data/hydra-walking.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        let f = |i: usize| c[i].parse::<f32>().unwrap();
        let mut pose = classic_pose(
            ModelAngles {
                body_yaw: 0.,
                head_turn: f(4) / 57.29578,
                pitch: f(5) / 57.29578,
            },
            f(0),
            f(1),
            f(2),
        );
        classic_idle(&mut pose, f(1), f(3));
        let (pivot, angles) = match c[6] {
            "head" => ([0., pose.head_y, 0.], [pose.head[0], pose.head[1], 0.]),
            "body" => ([0., pose.body_y, 0.], pose.body),
            "right_arm" => (pose.arm_pivots[0], pose.arms[0]),
            "left_arm" => (pose.arm_pivots[1], pose.arms[1]),
            "right_leg" => (pose.leg_pivots[0], pose.legs[0]),
            "left_leg" => (pose.leg_pivots[1], pose.legs[1]),
            _ => panic!("bad part"),
        };
        for (i, actual) in pivot.into_iter().chain(angles).enumerate() {
            assert!(
                (actual - f(i + 7)).abs() < 2e-6,
                "{line} component {i}: {actual}"
            );
        }
        rows += 1;
    }
    assert_eq!(rows, 288);
}

#[test]
fn powered_creeper_glows_separately() {
    use super::*;
    let now = Instant::now();
    let mut entities = Entities::default();
    let at = (glam::DVec3::ZERO, glam::DVec3::ZERO);
    entities.mirror(1, Kind::Mob(50), at, 0., now);
    let plain = build(&entities, now, 0.);
    assert!(plain.vertices.iter().all(|v| v.mode != 45.));
    entities.tracked.get_mut(&1).unwrap().metadata.insert(17, 1);
    let mut mesh = build(&entities, now, 0.);
    let glow = mesh.take_mode(45.);
    // Six boxes, six faces each, two triangles a face; the creeper itself stays.
    assert_eq!(glow.indices.len(), 6 * 6 * 6);
    assert_eq!(mesh.indices.len(), plain.indices.len());
    assert!(
        glow.vertices
            .iter()
            .all(|v| v.tint == [0.5; 3] && v.tile == Skin::Power as u32)
    );
    // ModelCreeper(2.0): the glow's head reaches 2 pixels past the creeper's.
    let top = |m: &Mesh| {
        m.vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max)
    };
    assert!((top(&glow) - top(&plain) - 2. / 16.).abs() < 1e-4);
}
/// A pet dog's model hangs on WolfModel's parts: where release 1.20 has each, standing and
/// sitting, with the body turned a quarter turn (under a radian when it sits, which is how
/// a pack's animations tell), the legs swinging in pairs and the head looking where it looks.
#[test]
fn a_dogs_parts_are_posed_as_wolf_model_poses_them() {
    use super::dog::{Stance, wolf_parts};
    use std::f32::consts::FRAC_PI_2;
    let standing = wolf_parts(Stance::default());
    let places: Vec<[f32; 3]> = standing.iter().map(|part| part.t).collect();
    assert_eq!(
        places,
        [
            [-1., 13.5, -7.],
            [0., 14., 2.],
            [-1., 14., -3.],
            [-2.5, 16., 7.],
            [0.5, 16., 7.],
            [-2.5, 16., -4.],
            [0.5, 16., -4.],
            [-1., 12., 8.],
        ]
    );
    assert_eq!((standing[1].r[0], standing[2].r[0]), (FRAC_PI_2, FRAC_PI_2));
    assert!(standing.iter().all(|part| part.s == [1.; 3]));
    // At rest the legs hang straight; walking, each swings against the one beside it and
    // with the one across from it, and the tail swings with them.
    assert!(standing[3..7].iter().all(|leg| leg.r == [0.; 3]));
    let walking = wolf_parts(Stance {
        limb_swing: 1.,
        limb_speed: 1.,
        head_pitch: 0.2,
        head_turn: -0.3,
        head_roll: 0.1,
        ..Stance::default()
    });
    let swing = (0.6662_f32).cos() * 1.4;
    for (leg, expected) in [(3, swing), (4, -swing), (5, -swing), (6, swing)] {
        assert!((walking[leg].r[0] - expected).abs() < 1e-3, "leg {leg}");
    }
    assert!((walking[7].r[1] - swing).abs() < 1e-3);
    assert_eq!(walking[0].r, [0.2, -0.3, 0.1]);
    // Sitting: the body and what is on it lower and tilted, the hind legs out before it.
    let sitting = wolf_parts(Stance {
        sitting: true,
        ..Stance::default()
    });
    assert!(sitting[1].r[0] < 1. && standing[1].r[0] > 1.);
    assert_eq!(sitting[1].t, [0., 18., 0.]);
    assert_eq!(sitting[3].t, [-2.5, 22.7, 2.]);
    assert_eq!(sitting[7].t, [-1., 21., 6.]);
    assert_eq!(sitting[0], standing[0]);
}

#[test]
fn ghast_tentacles_use_entity_age() -> anyhow::Result<()> {
    use super::*;
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        crate::entities::Update::Spawn {
            id: 1,
            kind: Kind::Mob(56),
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let a = build_world(&entities, now, 0., None, glam::DVec3::ZERO);
    let b = build_world(
        &entities,
        now + std::time::Duration::from_millis(100),
        0.,
        None,
        glam::DVec3::ZERO,
    );
    assert_eq!(a.indices.len(), 10 * 36);
    assert!(
        a.vertices
            .iter()
            .zip(&b.vertices)
            .any(|(a, b)| a.position != b.position)
    );
    let same = build_world(&entities, now, 1000., None, glam::DVec3::ZERO);
    assert!(
        a.vertices
            .iter()
            .zip(&same.vertices)
            .all(|(a, b)| a.position == b.position)
    );
    Ok(())
}
#[test]
fn equipment_and_armour_meshes() -> anyhow::Result<()> {
    use super::*;
    use crate::{entities::Update, inventory::ItemStack};
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(51),
            position: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    assert_eq!(entities.tracked[&1].equipment[0].unwrap().id, 261);
    let bow = build(&entities, now, 0.);
    assert!(bow.vertices.iter().any(|v| v.mode == 17.));
    for (slot, id) in [(1, 313), (2, 312), (3, 311), (4, 310)] {
        entities.apply(
            Update::Equipment {
                id: 1,
                slot,
                stack: Some(ItemStack {
                    id,
                    count: 1,
                    damage: 17,
                    enchants: Default::default(),
                }),
            },
            now,
        )?;
    }
    let armoured = build(&entities, now, 0.);
    assert!(armoured.vertices.len() > bow.vertices.len());
    for slot in 0..5 {
        entities.apply(
            Update::Equipment {
                id: 1,
                slot,
                stack: None,
            },
            now,
        )?;
    }
    let bare = build(&entities, now, 0.);
    assert!(!bare.vertices.iter().any(|v| v.mode == 17.));
    assert!(bare.vertices.len() < bow.vertices.len());
    for id in [1, 44, 50, 267, 261, 322, 359] {
        entities.apply(
            Update::Equipment {
                id: 1,
                slot: 0,
                stack: Some(ItemStack {
                    id,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                }),
            },
            now,
        )?;
        let mesh = build(&entities, now, 0.);
        assert!(
            mesh.vertices.len() > bare.vertices.len(),
            "missing held item {id}"
        );
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.position.iter().all(|p| p.is_finite()))
        );
    }
    Ok(())
}
#[test]
fn crowded_world_skips_offscreen() {
    use super::*;
    use crate::{
        camera::Camera,
        entities::{Metadata, Update},
        terrain::Terrain,
    };
    let now = Instant::now();
    let mut crowd = Entities::default();
    for id in 0..4096 {
        crowd
            .apply(
                Update::Spawn {
                    id,
                    kind: Kind::Mob(90),
                    position: glam::DVec3::new(
                        0.,
                        0.,
                        if id == 0 { -12. } else { 32. + f64::from(id) },
                    ),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                },
                now,
            )
            .unwrap();
    }
    let mut camera = Camera::new(&Terrain::empty());
    camera.set_remote(crate::protocol::Pose {
        feet: glam::DVec3::new(0., -1.62, 0.),
        yaw: 180.,
        pitch: 0.,
    });
    let started = Instant::now();
    let (culled, visible) =
        build_visible_world(&crowd, now, 0., None, &camera, (640, 480), 1., None);
    let culled_ms = started.elapsed().as_secs_f64() * 1000.;
    assert_eq!(visible, 1);
    let started = Instant::now();
    let full = build_world(&crowd, now, 0., None, glam::DVec3::ZERO);
    let full_ms = started.elapsed().as_secs_f64() * 1000.;
    assert_eq!(full.vertices.len(), culled.vertices.len() * 4096);
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&full.vertices[..culled.vertices.len()]),
        bytemuck::cast_slice::<_, u8>(&culled.vertices)
    );
    println!(
        "4096 pigs (1 visible): full {full_ms:.3}ms, culled {culled_ms:.3}ms; vertices {} -> {}",
        full.vertices.len(),
        culled.vertices.len()
    );
    assert!(
        crowd
            .apply(
                Update::Spawn {
                    id: 5000,
                    kind: Kind::Mob(90),
                    position: glam::DVec3::ZERO,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new()
                },
                now
            )
            .is_err()
    );
    crowd.tracked.clear();
    assert!(
        build_visible_world(&crowd, now, 0., None, &camera, (640, 480), 1., None)
            .0
            .indices
            .is_empty()
    );
}

#[test]
fn entities_cull_beyond_range() {
    use super::*;
    let now = Instant::now();
    let item = || Kind::Item {
        id: 1,
        damage: 0,
        count: 1,
    };
    let cases = [
        (Kind::Mob(90), 57., true), // pig: 0.9 * 64 = 57.6 blocks
        (Kind::Mob(90), 58., false),
        (item(), 15., true), // item: 0.25 * 64 = 16 blocks
        (item(), 17., false),
        (Kind::Player("Far".into()), 600., true), // other players reach 10x further
        (Kind::Object { kind: 90 }, 60., true),   // fishing hooks reach 4x further
        (Kind::Mob(255), 10_000., true),          // unknown size: never range-culled
    ];
    let mut entities = Entities::default();
    for (id, (kind, z, _)) in cases.iter().enumerate() {
        entities
            .apply(
                crate::entities::Update::Spawn {
                    id: id as i32,
                    kind: kind.clone(),
                    position: glam::DVec3::new(0., 0., *z),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Default::default(),
                },
                now,
            )
            .unwrap();
    }
    for (id, (kind, z, expected)) in cases.iter().enumerate() {
        let entity = &entities.tracked[&(id as i32)];
        let position = entity.transform(now).0;
        assert_eq!(
            in_render_range(entity, position, glam::DVec3::ZERO, 1.),
            *expected,
            "{kind:?} at {z}"
        );
        // Drawn twice as far, what was in range still is, and so is all of this.
        assert!(in_render_range(entity, position, glam::DVec3::ZERO, 2.));
    }
    // Twice a pig's 57.6 blocks, and no further.
    let pig = &entities.tracked[&0];
    for (z, expected) in [(115., true), (116., false)] {
        let at = glam::DVec3::new(0., 0., z);
        assert_eq!(in_render_range(pig, at, glam::DVec3::ZERO, 2.), expected);
    }
}

#[test]
fn bounds_enclose_models() {
    use super::*;
    let (_, mut entities) = preview();
    let now = Instant::now();
    for (id, kind) in [
        (100, Kind::Mob(53)),
        (101, Kind::Mob(56)),
        (102, Kind::Mob(55)),
    ] {
        entities
            .apply(
                crate::entities::Update::Spawn {
                    id,
                    kind,
                    position: glam::DVec3::ZERO,
                    yaw: 0.7,
                    pitch: 1.,
                    metadata: [(16, 255)].into(),
                },
                now,
            )
            .unwrap();
    }
    for entity in entities.tracked.values() {
        let bounds = visibility_bounds(entity, now, glam::DVec3::ZERO);
        let mesh = build_filtered(
            std::iter::once(entity),
            now,
            0.3,
            None,
            glam::DVec3::ZERO,
            Vec3::NEG_Z,
            None,
        );
        assert!(
            mesh.vertices.iter().all(|v| {
                let p = Vec3::from_array(v.position);
                p.cmpge(bounds.min).all() && p.cmple(bounds.max).all()
            }),
            "Bounds do not contain {:?}",
            entity.kind
        );
    }
}
use super::*;
#[test]
fn inventory_pose_follows_cursor() {
    let inventory = crate::inventory::Inventory::default();
    let normal = |mesh: &Mesh| {
        let [a, b, c] = std::array::from_fn(|i| Vec3::from_array(mesh.vertices[16 + i].position));
        (b - a).cross(c - a).normalize()
    };
    let zero = portrait(&inventory, None, PortraitPose::default());
    assert!(normal(&zero).abs_diff_eq(Vec3::Z, 1e-6));
    for (dx, dy) in [(40., 0.), (-40., 0.), (0., 40.), (0., -40.)] {
        let pose = PortraitPose::from_cursor(dx, dy);
        // atan(1) * 20 degrees, from GuiInventory's original transforms.
        if dx != 0. {
            assert!((pose.body_yaw.abs() - 0.27415568).abs() < 1e-6);
            assert_eq!(pose.body_yaw, pose.head_turn);
        }
        let facing = normal(&portrait(&inventory, None, pose));
        if dx != 0. {
            assert!(facing.x * dx < 0., "{facing:?}");
        }
        if dy != 0. {
            assert!(facing.y * dy > 0., "{facing:?}");
        }
    }
}

#[test]
fn inventory_player_lighting() {
    let doll = portrait(
        &crate::inventory::Inventory::default(),
        None,
        PortraitPose::default(),
    );
    let point = |i: u32| Vec3::from_array(doll.vertices[i as usize].position);
    let front = doll.indices.as_chunks::<6>().0.iter().find(|q| {
        (point(q[1]) - point(q[0]))
            .cross(point(q[2]) - point(q[0]))
            .normalize()
            .z
            > 0.999
    });
    // One light from up, left and in front, the other up, right and behind.
    let shade = doll.vertices[front.expect("a face toward the viewer")[0] as usize].shade;
    assert!((shade - 0.5717).abs() < 1e-3, "{shade}");
}
#[test]
fn inventory_player_holds_items() {
    let inventory = crate::inventory::Inventory::default();
    let mut entities = Entities::default();
    let now = Instant::now();
    let pose = crate::protocol::Pose {
        feet: glam::DVec3::ZERO,
        yaw: 0.,
        pitch: 0.,
    };
    entities.update_local("Steve", pose, false, now);
    let still = portrait_with_fire(&inventory, None, PortraitPose::default(), false, None);
    let bare = portrait_with_fire(
        &inventory,
        None,
        PortraitPose::default(),
        false,
        entities.tracked.get(&0),
    );
    assert_eq!(bare.vertices.len(), still.vertices.len());
    let sword = crate::inventory::ItemStack {
        id: 276,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    entities.set_local_held(Some(sword));
    let held = portrait_with_fire(
        &inventory,
        None,
        PortraitPose::default(),
        false,
        entities.tracked.get(&0),
    );
    assert!(
        held.vertices.len() > bare.vertices.len(),
        "the sword is drawn"
    );
}

#[test]
fn inventory_uses_modern_limbs() {
    let inventory = crate::inventory::Inventory::default();
    let make = |modern, slim| {
        portrait(
            &inventory,
            Some(crate::player_appearance::Look {
                layer: 6,
                cape: false,
                modern,
                slim,
            }),
            PortraitPose::default(),
        )
    };
    let classic = make(false, false);
    let modern = make(true, false);
    let slim = make(true, true);
    assert!(modern.vertices.len() > classic.vertices.len());
    assert!(modern.vertices.iter().all(|v| v.mode == 15. && v.tile == 6));
    assert!(modern.vertices.iter().any(|v| v.uv[1] > 0.75));
    assert!(classic.vertices.iter().all(|v| v.uv[1] < 0.51));
    let width = |mesh: &Mesh| {
        let bounds = crate::render_scene::Bounds::of(mesh).unwrap();
        bounds.max.x - bounds.min.x
    };
    assert!(width(&slim) < width(&modern));
}

#[test]
fn head_follows_yaw_and_pitch() {
    let now = Instant::now();
    let mut entities = Entities::default();
    entities
        .apply(
            crate::entities::Update::Spawn {
                id: 1,
                kind: Kind::Mob(92),
                position: glam::DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )
        .unwrap();
    let entity = entities.tracked.get_mut(&1).unwrap();
    entity.body_yaw = 0.6;
    entity.head_turn = 0.4;
    entity.pitch = 0.3;
    let mesh = build(&entities, now + std::time::Duration::from_millis(50), 0.);
    // The head is first; original ModelRenderer face 4 is the front (-Z).
    let face = &mesh.vertices[16..20];
    let [a, b, c] = [face[0].position, face[1].position, face[2].position].map(Vec3::from_array);
    let normal = (b - a).cross(c - a).normalize();
    let yaw = 1_f32;
    let pitch = 0.3_f32;
    let expected = Vec3::new(
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    );
    assert!(
        normal.abs_diff_eq(expected, 1e-6),
        "Head points the wrong way: {normal:?}"
    );
}
#[test]
fn cuboid_mapping_matches_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-model-boxes.json")).unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let mesh = cuboid_reference_mesh(case);
        for (i, vertex) in mesh.vertices.iter().enumerate() {
            let want = &case["faces"][i / 4][i % 4];
            let p = Vec3::new(
                -want[5].as_f64().unwrap() as f32,
                24. - want[6].as_f64().unwrap() as f32,
                want[7].as_f64().unwrap() as f32,
            );
            assert!(
                Vec3::from_array(vertex.position).abs_diff_eq(p, 1e-5),
                "Rotated vertex mismatch: {i}"
            );
            let packed = vertex.tile;
            let (u, v, w, h) = (
                ((packed >> 5) & 63) as f32,
                ((packed >> 11) & 63) as f32,
                ((packed >> 17) & 63) as f32,
                ((packed >> 23) & 63) as f32,
            );
            let uv = [(u + vertex.uv[0] * w) / 64., (v + vertex.uv[1] * h) / 32.];
            for k in 0..2 {
                assert!(
                    (f64::from(uv[k]) - want[k + 3].as_f64().unwrap()).abs() < 1e-7,
                    "Rotated UV mismatch: {i}"
                );
            }
        }
    }
}
use crate::entities::{Metadata, Update};

#[test]
fn self_disguise_draws_pig() {
    use crate::player_appearance::{Appearances, Look};
    let now = Instant::now();
    let mut entities = Entities::default();
    let appearances = Appearances::fixture(&[(
        "Local",
        Look {
            layer: 4,
            cape: false,
            modern: true,
            slim: true,
        },
    )]);
    let mut pose = crate::protocol::Pose {
        feet: glam::DVec3::new(5., 64., 8.),
        yaw: 30.,
        pitch: -15.,
    };
    let mut inventory = crate::inventory::Inventory::default();
    inventory.slots[5] = Some(crate::inventory::ItemStack {
        id: 310,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    });
    let pig = Kind::Mob(90);
    for (disguise, skin) in [(None, None), (Some(&pig), Some(Skin::Pig)), (None, None)] {
        entities.update_local_disguise("Local", pose, false, disguise, now);
        // The classic walk is a player's; a disguise's model is drawn as that mob.
        entities.set_local_classic_walk(true);
        let mesh = build_world_appearance(
            &entities,
            now,
            0.,
            None,
            pose.feet,
            -Vec3::Z,
            Some(&appearances),
        );
        assert!(!mesh.vertices.is_empty());
        if let Some(skin) = skin {
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.mode == 3. && v.tile & 31 == skin as u32)
            );
            assert!(
                local_armor(&entities, &inventory, now, None, pose.feet)
                    .vertices
                    .is_empty()
            );
            // Updating a moving disguise must retain its animation state, not respawn it each frame.
            entities.tracked.get_mut(&0).unwrap().metadata.insert(16, 1);
            pose.feet.x += 0.1;
            entities.update_local_disguise("Local", pose, false, disguise, now);
            assert_eq!(entities.tracked[&0].metadata.get(&16), Some(&1));
            assert_eq!(entities.tracked[&0].transform(now).0, pose.feet);
        } else {
            assert!(mesh.vertices.iter().all(|v| v.mode == 15.));
            assert!(
                !local_armor(&entities, &inventory, now, None, pose.feet)
                    .vertices
                    .is_empty()
            );
        }
    }
}

#[test]
fn self_disguise_as_a_player_draws_their_skin() {
    use crate::player_appearance::{Appearances, Look};
    let now = Instant::now();
    let look = |layer| Look {
        layer,
        cape: false,
        modern: true,
        slim: false,
    };
    let appearances = Appearances::fixture(&[("Local", look(4)), ("Other", look(8))]);
    let mut pose = crate::protocol::Pose {
        feet: glam::DVec3::new(5., 64., 8.),
        yaw: 30.,
        pitch: -15.,
    };
    let mut entities = Entities::default();
    let layers = |entities: &Entities| {
        let mesh = build_world_appearance(
            entities,
            now,
            0.,
            None,
            pose.feet,
            -Vec3::Z,
            Some(&appearances),
        );
        assert!(!mesh.vertices.is_empty());
        assert!(mesh.vertices.iter().all(|v| v.mode == 15.));
        mesh.vertices
            .iter()
            .map(|v| v.tile)
            .collect::<std::collections::BTreeSet<_>>()
    };
    entities.update_local_disguise("Local", pose, false, None, now);
    let own = layers(&entities);
    // `/md p Other`: the same body, in the other player's skin.
    let other = Kind::Player("Other".into());
    entities.update_local_disguise("Local", pose, false, Some(&other), now);
    assert_eq!(entities.tracked[&0].kind, other);
    let disguised = layers(&entities);
    assert_eq!((own, disguised), ([4].into(), [8].into()));
    // While the disguise lasts the body is kept, not spawned again each frame.
    entities.tracked.get_mut(&0).unwrap().metadata.insert(16, 1);
    pose.feet.x += 0.1;
    entities.update_local_disguise("Local", pose, false, Some(&other), now);
    assert_eq!(entities.tracked[&0].metadata.get(&16), Some(&1));
    // Undisguised, it is this player's own again.
    entities.update_local_disguise("Local", pose, false, None, now);
    assert_eq!(entities.tracked[&0].kind, Kind::Player("Local".into()));
}

#[test]
fn monster_disguise_restores_model() {
    use crate::player_appearance::{Appearances, Look};
    let now = Instant::now();
    let mut entities = Entities::default();
    let appearances = Appearances::fixture(&[(
        "Disguised",
        Look {
            layer: 4,
            cape: false,
            modern: true,
            slim: true,
        },
    )]);
    let mut spawn = |kind| {
        entities
            .apply(
                Update::Spawn {
                    id: 7,
                    kind,
                    position: glam::DVec3::ZERO,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                },
                now,
            )
            .unwrap();
        entities.tracked.get_mut(&7).unwrap().classic_walk = true;
        build_world_appearance(
            &entities,
            now,
            0.,
            None,
            glam::DVec3::ZERO,
            -Vec3::Z,
            Some(&appearances),
        )
    };
    assert!(
        spawn(Kind::Player("Disguised".into()))
            .vertices
            .iter()
            .all(|v| v.mode == 15.)
    );
    for kind in [48, 49] {
        let mob = spawn(Kind::Mob(kind));
        assert_eq!(
            mob.vertices.len(),
            7 * 24,
            "generic living entities use the complete biped"
        );
        assert!(
            mob.vertices
                .iter()
                .all(|v| v.mode == 3. && v.tile & 31 == Skin::Player as u32),
            "Steve disguises must use char.png, not a debug box or downloaded player skin"
        );
        assert!(crate::targeting::entity_bounds(&Kind::Mob(kind), 0, glam::DVec3::ZERO).is_some());
    }
    assert!(
        spawn(Kind::Player("Disguised".into()))
            .vertices
            .iter()
            .all(|v| v.mode == 15.)
    );
}
#[test]
fn mob_models_are_finite() {
    let now = Instant::now();
    let mut entities = Entities::default();
    for (id, kind) in [
        48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 90, 91, 92, 93, 94, 95,
    ]
    .into_iter()
    .enumerate()
    {
        entities
            .apply(
                Update::Spawn {
                    id: id as i32,
                    kind: Kind::Mob(kind),
                    position: glam::DVec3::ZERO,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                },
                now,
            )
            .unwrap();
    }
    let mesh = build(&entities, now, 0.);
    assert!(mesh.indices.len() > 1000);
    assert!(mesh.vertices.iter().all(
        |v| v.position.iter().all(|p| p.is_finite()) && matches!(v.mode, 3. | 17. | 35. | 48.)
    ));
    assert!(
        mesh.indices
            .iter()
            .all(|&index| (index as usize) < mesh.vertices.len())
    );
    let skin_vertices: Vec<_> = mesh.vertices.iter().filter(|v| v.mode == 3.).collect();
    for cuboid in skin_vertices.as_chunks::<24>().0.iter() {
        let center = cuboid
            .iter()
            .map(|v| Vec3::from_array(v.position))
            .sum::<Vec3>()
            / 24.;
        for face in cuboid.as_chunks::<4>().0.iter() {
            let a = Vec3::from_array(face[0].position);
            let b = Vec3::from_array(face[1].position);
            let c = Vec3::from_array(face[2].position);
            let face_center = face
                .iter()
                .map(|v| Vec3::from_array(v.position))
                .sum::<Vec3>()
                / 4.;
            assert!((b - a).cross(c - a).dot(face_center - center) > 0.);
        }
    }
}

#[test]
fn bent_limb_folds_at_its_middle_and_stays_joined() {
    use glam::Vec3;
    let joint = Vec3::new(0., 6., 0.);
    let quarter = std::f32::consts::FRAC_PI_2;
    let knee = |bend: [f32; 3]| super::Bend {
        turn: super::bend_turn(bend, 1.).unwrap(),
        upper: false,
    };
    let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-4;
    let fold = knee([quarter, 0., 0.]);
    // Above the knee nothing moves; the foot swings back (+Z) to the knee's height.
    assert_eq!(
        super::bend_point(Vec3::new(2., 0., -2.), joint, fold),
        Vec3::new(2., 0., -2.)
    );
    assert!(near(
        super::bend_point(Vec3::new(0., 12., 0.), joint, fold),
        Vec3::new(0., 6., 6.)
    ));
    // The ring between the halves lies on both halves' walls: the thigh's back (z = 2) and,
    // a quarter turn on, the shin's (y = 4).
    assert!(near(
        super::bend_point(Vec3::new(2., 6., 2.), joint, fold),
        Vec3::new(2., 4., 2.)
    ));
    // The hinge turned a quarter about the limb folds it sideways instead.
    assert!(near(
        super::bend_point(Vec3::new(0., 12., 0.), joint, knee([quarter, quarter, 0.])),
        Vec3::new(6., 6., 0.)
    ));
    // A twist turns the foot about the shin and the ring half as far, with no fold.
    let twist = knee([0., 0., quarter]);
    assert!(near(
        super::bend_point(Vec3::new(2., 12., 0.), joint, twist),
        Vec3::new(0., 12., -2.)
    ));
    let ring = super::bend_point(Vec3::new(2., 6., 0.), joint, twist);
    assert!(near(ring, Vec3::new(2_f32.sqrt(), 6., -(2_f32.sqrt()))));
    // At the waist it is the upper half that moves: a bow carries the neck forward (-Z).
    let waist = super::Bend {
        turn: super::bend_turn([quarter, 0., 0.], 1.).unwrap(),
        upper: true,
    };
    assert_eq!(
        super::bend_point(Vec3::new(1., 12., 1.), joint, waist),
        Vec3::new(1., 12., 1.)
    );
    assert!(near(
        super::bend_point(Vec3::new(0., 0., 0.), joint, waist),
        Vec3::new(0., 6., -6.)
    ));
}

#[test]
fn emote_poses_the_player_and_leaves_it_alone_before_it_fades_in() {
    use crate::{
        emote::{Clip, Playing},
        entities::{Entities, Kind, Update},
    };
    use std::sync::Arc;
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities
        .apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Emoter".into()),
                position: glam::DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )
        .unwrap();
    let plain = super::build(&entities, now, 0.);
    let clip = Clip::parse(
        "kneel",
        r#"{"format": 1, "length": 40, "fade_in": 4, "bones": {
            "root": {"pos": [{"t": 0, "v": [0, 6, 0]}]},
            "right_leg": {"bend": [{"t": 0, "v": 90}]},
            "left_arm": {"rot": [{"t": 0, "v": [-90, 0, 0]}]}
        }}"#,
    )
    .unwrap();
    entities.tracked.get_mut(&1).unwrap().emote = Some(Playing::new(Arc::new(clip), now));
    // At its first instant the clip has no weight: the mesh is the vanilla one, to the bit.
    let start = super::build(&entities, now, 0.);
    assert_eq!(start.vertices.len(), plain.vertices.len());
    assert!(
        start
            .vertices
            .iter()
            .zip(&plain.vertices)
            .all(|(a, b)| a.position == b.position && a.uv == b.uv)
    );
    // Faded in, the bent leg's four sides are each cut in two, and the model sits lower.
    let posed = super::build(&entities, now + std::time::Duration::from_secs(1), 0.);
    assert_eq!(posed.vertices.len(), plain.vertices.len() + 4 * 4);
    let top = |mesh: &crate::mesh::Mesh| {
        mesh.vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max)
    };
    let dropped = top(&plain) - top(&posed);
    assert!((dropped - 6. * 0.9375 / 16.).abs() < 1e-4, "{dropped}");
}

/// A player playing `clip`, built a second in, when the clip has faded in.
fn emoting(clip: &str) -> crate::mesh::Mesh {
    use crate::{
        emote::{Clip, Playing},
        entities::{Entities, Kind, Update},
    };
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities
        .apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Emoter".into()),
                position: glam::DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )
        .unwrap();
    if !clip.is_empty() {
        let clip = Clip::parse("test", clip).unwrap();
        entities.tracked.get_mut(&1).unwrap().emote =
            Some(Playing::new(std::sync::Arc::new(clip), now));
    }
    super::build(&entities, now + std::time::Duration::from_secs(1), 0.)
}

#[test]
fn waist_bend_carries_the_head_and_arms() {
    use glam::Vec3;
    let bounds = |mesh: &crate::mesh::Mesh| {
        mesh.vertices.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(min, max), v| {
                let p = Vec3::from_array(v.position);
                (min.min(p), max.max(p))
            },
        )
    };
    let plain = emoting("");
    let (plain_min, plain_max) = bounds(&plain);
    let bowed = emoting(
        r#"{"format": 1, "length": 60, "fade_in": 2, "bones": {
            "torso": {"bend": [{"t": 0, "v": 90}]}
        }}"#,
    );
    let (min, max) = bounds(&bowed);
    // Bowed a quarter turn, the head is level with the waist and far out in front, while the
    // legs have not moved: the model is lower, deeper front to back, and stands where it did.
    let pixel = 0.9375 / 16.;
    assert!(
        (plain_max.y - max.y) > 8. * pixel,
        "the head must come down"
    );
    assert!((min.y - plain_min.y).abs() < 1e-4, "the feet must stay");
    let reach = (max - min).z - (plain_max - plain_min).z;
    assert!(
        reach > 10. * pixel,
        "the head and arms must lean out: {reach}"
    );
    // The four sides of the torso are cut in two; nothing else gains a face.
    assert_eq!(bowed.vertices.len(), plain.vertices.len() + 4 * 4);
}

#[test]
fn scale_grows_a_bone_about_its_pivot_and_the_root_from_the_feet() {
    let top = |mesh: &crate::mesh::Mesh| {
        mesh.vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max)
    };
    let bottom = |mesh: &crate::mesh::Mesh| {
        mesh.vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MAX, f32::min)
    };
    let plain = emoting("");
    let pixel = 0.9375 / 16.;
    // The box of the head is eight pixels above its pivot at the neck: doubled, eight more
    // (and the hat layer around it, half a pixel thick, a half more).
    let head = emoting(
        r#"{"format": 1, "length": 60, "fade_in": 2, "bones": {
            "head": {"scale": [{"t": 0, "v": 2}]}
        }}"#,
    );
    assert!((top(&head) - top(&plain) - 8.5 * pixel).abs() < 1e-4);
    assert!((bottom(&head) - bottom(&plain)).abs() < 1e-4);
    // The whole model grows from its feet.
    let giant = emoting(
        r#"{"format": 1, "length": 60, "fade_in": 2, "bones": {
            "root": {"scale": [{"t": 0, "v": 2}]}
        }}"#,
    );
    assert!((top(&giant) - 2. * top(&plain)).abs() < 1e-3);
    assert!((bottom(&giant) - bottom(&plain)).abs() < 1e-4);
}

/// A clip that brings one model: `bones` is the model's bones (Bedrock geometry), `attach` the
/// socket, `tracks` the clip's own `bones`. The player is keyed still, so nothing but the
/// tracks moves it.
fn prop_clip(bones: &str, attach: &str, tracks: &str) -> String {
    let texture =
        crate::emote::Texture::from_png(&crate::emote::model::tests::png(16, 16, [7, 7, 7, 255]))
            .unwrap()
            .base64();
    format!(
        r#"{{"format": 1, "length": 60, "fade_in": 2,
            "models": {{"prop": {{
                "geometry": {{"minecraft:geometry": [{{
                    "description": {{"texture_width": 16, "texture_height": 16}},
                    "bones": {bones}
                }}]}},
                "texture": "{texture}",
                "attach": "{attach}"
            }}}},
            "bones": {{
                "right_arm": {{"rot": [{{"t": 0, "v": [0, 0, 0]}}]}},
                "left_arm": {{"rot": [{{"t": 0, "v": [0, 0, 0]}}]}}
                {tracks}
            }}
        }}"#
    )
}

/// The middle of the model's vertices of an emoting player, in model pixels as the test's
/// player stands: X as the model has it, Y up from the feet, Z toward the player's back.
fn prop_middle(mesh: &crate::mesh::Mesh) -> Option<glam::Vec3> {
    let pixel = 0.9375 / 16.;
    let points: Vec<glam::Vec3> = mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
        .map(|v| glam::Vec3::from_array(v.position) / pixel)
        .collect();
    (!points.is_empty()).then(|| {
        let middle = points.iter().sum::<glam::Vec3>() / points.len() as f32;
        // The test's player faces +Z in the world; the model's front is its -Z.
        glam::Vec3::new(middle.x, middle.y, -middle.z)
    })
}

fn near(a: glam::Vec3, b: [f32; 3]) -> bool {
    (a - glam::Vec3::from(b)).length() < 1e-3
}

#[test]
fn a_model_sits_where_it_was_made_on_a_player_at_rest() {
    // A two pixel cube made a pixel above the head, on each socket in turn: with the player
    // at rest it is where the file puts it, whatever it rides on.
    let cube = r#"[{"name": "gem", "pivot": [0, 34, 0],
        "cubes": [{"origin": [-1, 33, -1], "size": [2, 2, 2], "uv": [0, 0]}]}]"#;
    for socket in crate::emote::Socket::ALL {
        let mesh = emoting(&prop_clip(cube, socket.name(), ""));
        let middle = prop_middle(&mesh).expect("the model is drawn");
        assert!(near(middle, [0., 34., 0.]), "{socket:?}: {middle}");
    }
    // Its six faces are drawn from the model's own texture layer, a quad each.
    let mesh = emoting(&prop_clip(cube, "head", ""));
    let own = mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
        .count();
    assert_eq!(own, 6 * 4);
    assert_eq!(mesh.vertices.len(), emoting("").vertices.len() + 6 * 4);
}

#[test]
fn a_box_mapped_cube_has_its_underside_the_way_round_its_top_is() {
    // A stick lying front to back, as a cigarette does: box UV puts its top at (5, 0) and its
    // underside at (6, 0), each a texel wide and five long, the front end in the last row of
    // both.
    let stick = r#"[{"name": "stick", "pivot": [0, 34, 0],
        "cubes": [{"origin": [0, 33, -3], "size": [1, 1, 5], "uv": [0, 0]}]}]"#;
    let mesh = emoting(&prop_clip(stick, "root", ""));
    let own: Vec<_> = mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
        .collect();
    // The two faces that lie flat, each a quad of one height.
    let flat: Vec<_> = own
        .chunks(4)
        .filter(|quad| {
            quad.iter()
                .all(|v| (v.position[1] - quad[0].position[1]).abs() < 1e-6)
        })
        .collect();
    assert_eq!(flat.len(), 2);
    let mut columns = Vec::new();
    for quad in flat {
        // The test's player faces +Z in the world: the stick's front end is its greatest Z.
        let middle = quad.iter().map(|v| v.position[2]).sum::<f32>() / 4.;
        for vertex in quad {
            let row = vertex.uv[1] * 16.;
            let front = vertex.position[2] > middle;
            assert!(
                (row - if front { 5. } else { 0. }).abs() < 0.1,
                "front {front}: row {row}"
            );
        }
        columns.push((quad.iter().map(|v| v.uv[0]).sum::<f32>() / 4. * 16.).floor());
    }
    columns.sort_by(f32::total_cmp);
    assert_eq!(columns, [5., 6.]);
}

#[test]
fn a_model_follows_the_part_it_rides() {
    let cube = r#"[{"name": "gem", "pivot": [0, 34, 0],
        "cubes": [{"origin": [-1, 33, -1], "size": [2, 2, 2], "uv": [0, 0]}]}]"#;
    // The head nods a quarter turn down about the neck (24 up): what was ten above it is ten
    // in front. The same nod leaves a model on the hips where it was.
    let nod = r#", "head": {"rot": [{"t": 0, "v": [90, 0, 0]}]}"#;
    let on_head = prop_middle(&emoting(&prop_clip(cube, "head", nod))).unwrap();
    assert!(near(on_head, [0., 24., -10.]), "{on_head}");
    let on_hips = prop_middle(&emoting(&prop_clip(cube, "hips", nod))).unwrap();
    assert!(near(on_hips, [0., 34., 0.]), "{on_hips}");
    // A bow at the waist (18 up) carries the chest and the head, with what rides them.
    let bow = r#", "torso": {"bend": [{"t": 0, "v": 90}]}"#;
    for socket in ["chest", "head"] {
        let bowed = prop_middle(&emoting(&prop_clip(cube, socket, bow))).unwrap();
        assert!(near(bowed, [0., 18., -16.]), "{socket}: {bowed}");
    }
    let hips = prop_middle(&emoting(&prop_clip(cube, "hips", bow))).unwrap();
    assert!(near(hips, [0., 34., 0.]), "{hips}");
    // The whole player dropped six pixels takes every socket down.
    let drop = r#", "root": {"pos": [{"t": 0, "v": [0, 6, 0]}]}"#;
    let dropped = prop_middle(&emoting(&prop_clip(cube, "left_shin", drop))).unwrap();
    assert!(near(dropped, [0., 28., 0.]), "{dropped}");
}

#[test]
fn the_forearm_carries_what_the_hand_holds() {
    // A cube in the right hand: the arm hangs from (-5, 22), the hand is at its end.
    let cube = r#"[{"name": "ball", "pivot": [-6, 13, 0],
        "cubes": [{"origin": [-7, 12, -1], "size": [2, 2, 2], "uv": [0, 0]}]}]"#;
    let rest = prop_middle(&emoting(&prop_clip(cube, "right_forearm", ""))).unwrap();
    assert!(near(rest, [-6., 13., 0.]), "{rest}");
    // The elbow, at 18 up, folds a quarter turn forward: the hand is level with it, five in
    // front. On the upper arm the same cube stays where it hung.
    let fold = r#", "right_arm": {"rot": [{"t": 0, "v": [0, 0, 0]}], "bend": [{"t": 0, "v": 90}]}"#;
    let clip = |socket: &str| {
        prop_clip(cube, socket, "").replace(
            r#""right_arm": {"rot": [{"t": 0, "v": [0, 0, 0]}]},"#,
            &format!("{},", &fold[2..]),
        )
    };
    let held = prop_middle(&emoting(&clip("right_forearm"))).unwrap();
    assert!(near(held, [-6., 18., -5.]), "{held}");
    let on_arm = prop_middle(&emoting(&clip("right_arm"))).unwrap();
    assert!(near(on_arm, [-6., 13., 0.]), "{on_arm}");
    // A knee folds the shin back the same way.
    let knee = r#", "left_leg": {"bend": [{"t": 0, "v": 90}]}"#;
    let foot = r#"[{"name": "spur", "pivot": [2, 1, 0],
        "cubes": [{"origin": [1, 0, -1], "size": [2, 2, 2], "uv": [0, 0]}]}]"#;
    let spur = prop_middle(&emoting(&prop_clip(foot, "left_shin", knee))).unwrap();
    assert!(near(spur, [2., 6., 5.]), "{spur}");
}

#[test]
fn a_models_own_bones_are_keyed() {
    // A pole standing on the ground with a flag at its top, hung from the pole.
    let flag = r#"[
        {"name": "flag", "parent": "pole", "pivot": [0, 10, 0],
         "cubes": [{"origin": [0, 8, -1], "size": [6, 2, 2], "uv": [0, 0]}]},
        {"name": "pole", "pivot": [0, 0, 0],
         "cubes": [{"origin": [-1, 0, -1], "size": [2, 10, 2], "uv": [0, 0]}]}
    ]"#;
    let flag_alone = |tracks: &str| -> glam::Vec3 {
        // The flag's eight corners are the vertices farthest from the pole's axis.
        let mesh = emoting(&prop_clip(flag, "root", tracks));
        let pixel = 0.9375 / 16.;
        let points: Vec<glam::Vec3> = mesh
            .vertices
            .iter()
            .filter(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
            .map(|v| glam::Vec3::from_array(v.position) / pixel)
            .collect();
        // Pole first (parents are drawn before their children): 24 vertices, then the flag's.
        assert_eq!(points.len(), 48);
        let flag = &points[24..];
        let middle = flag.iter().sum::<glam::Vec3>() / 24.;
        glam::Vec3::new(middle.x, middle.y, -middle.z)
    };
    assert!(near(flag_alone(""), [3., 9., 0.]));
    // The flag turned a quarter about its own pivot, on the pole's axis: it swings from
    // pointing along +X to pointing forward.
    let swung = flag_alone(r#", "prop.flag": {"rot": [{"t": 0, "v": [0, 90, 0]}]}"#);
    assert!(near(swung, [0., 9., -3.]), "{swung}");
    // The pole laid a quarter turn forward about its foot takes the flag with it.
    let laid = flag_alone(r#", "prop.pole": {"rot": [{"t": 0, "v": [90, 0, 0]}]}"#);
    assert!(near(laid, [3., 0., -9.]), "{laid}");
    // The model as a whole moves, and grows about its own middle (the pole and flag span
    // -1 to 6 across and 0 to 10 up).
    let moved = flag_alone(r#", "prop": {"pos": [{"t": 0, "v": [4, -2, 0]}]}"#);
    assert!(near(moved, [7., 11., 0.]), "{moved}");
    let grown = flag_alone(r#", "prop": {"scale": [{"t": 0, "v": 2}]}"#);
    assert!(near(grown, [3.5, 13., 0.]), "{grown}");
    // Scaled to nothing, a bone and what hangs from it are not drawn at all.
    let hidden = emoting(&prop_clip(
        flag,
        "root",
        r#", "prop.pole": {"scale": [{"t": 0, "v": 0}]}"#,
    ));
    assert!(prop_middle(&hidden).is_none());
}

#[test]
fn a_models_player_bones_ride_the_player() {
    // Made over a player template: the template's head is still in the file, with a horn
    // added to it, and a tail on a bone of the model's own.
    let horned = r#"[
        {"name": "head", "pivot": [0, 24, 0], "cubes": [
            {"origin": [-4, 24, -4], "size": [8, 8, 8], "uv": [0, 0]},
            {"origin": [-1, 32, -1], "size": [2, 4, 2], "uv": [0, 0]}
        ]},
        {"name": "tail", "pivot": [0, 12, 2],
         "cubes": [{"origin": [-1, 10, 2], "size": [2, 2, 6], "uv": [0, 0]}]}
    ]"#;
    let nod = r#", "head": {"rot": [{"t": 0, "v": [90, 0, 0]}]}"#;
    let mesh = emoting(&prop_clip(horned, "hips", nod));
    let pixel = 0.9375 / 16.;
    let points: Vec<glam::Vec3> = mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
        .map(|v| glam::Vec3::from_array(v.position) / pixel)
        .collect();
    // The template's head is the player's to draw: the horn and the tail are all there is.
    assert_eq!(points.len(), 2 * 24);
    let middle = |points: &[glam::Vec3]| {
        let middle = points.iter().sum::<glam::Vec3>() / points.len() as f32;
        glam::Vec3::new(middle.x, middle.y, -middle.z)
    };
    // The horn nods with the head, though the model is attached to the hips; the tail stays.
    assert!(near(middle(&points[..24]), [0., 24., -10.]));
    assert!(near(middle(&points[24..]), [0., 11., 5.]));
}

#[test]
fn picks_name_the_bone_under_each_vertex() {
    use crate::emote::{Bone, Clip, Playing, Target};
    let now = std::time::Instant::now();
    let mut entities = crate::entities::Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet: glam::DVec3::new(3., 64., -2.),
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let flag = r#"[
        {"name": "pole", "pivot": [0, 0, 0],
         "cubes": [{"origin": [-1, 0, -1], "size": [2, 10, 2], "uv": [0, 0]}]},
        {"name": "rightArm", "pivot": [-5, 22, 0],
         "cubes": [{"origin": [-9, 12, -1], "size": [1, 2, 2], "uv": [0, 0]}]}
    ]"#;
    let clip = Clip::parse("test", &prop_clip(flag, "root", "")).unwrap();
    let entity = entities.tracked.get_mut(&0).unwrap();
    entity.emote = Some(Playing::held(std::sync::Arc::new(clip), 0., now));
    let origin = glam::DVec3::new(3., 64., -2.);
    let (mesh, picks) = super::player_picks(entity, now, origin, None);
    // Every vertex belongs to exactly one pick, in order.
    let mut next = 0;
    for pick in &picks {
        assert_eq!(pick.vertices.start, next);
        next = pick.vertices.end;
    }
    assert_eq!(next, mesh.vertices.len());
    let targets: Vec<Target> = picks.iter().map(|pick| pick.target).collect();
    assert_eq!(
        targets,
        [
            Target::Bone(Bone::Head),
            Target::Bone(Bone::Torso),
            Target::Bone(Bone::RightArm),
            Target::Bone(Bone::RightLeg),
            Target::Bone(Bone::LeftArm),
            Target::Bone(Bone::LeftLeg),
            // The model's own bone, then its cuff on the player's arm, which picks the arm.
            Target::ModelBone(0, 0),
            Target::Bone(Bone::RightArm),
        ]
    );
    // The head's two boxes (the head and the hat layer over it).
    assert_eq!(picks[0].vertices.len(), 2 * 24);
    // The mesh is about the origin it was asked for: the player stands at it.
    let low = mesh
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MAX, f32::min);
    assert!(low.abs() < 1e-4, "{low}");
}

/// ModelDragon's boxes, all of them: 17 of the neck's (5 in the neck, 12 in the tail), the
/// head with its lip, scales, nostrils and jaw, the body and its scales, and on each side a
/// wing and its tip, two legs of three boxes, and the two skins' top and bottom.
#[test]
fn dragon_is_whole_on_both_sides_and_across_its_tiles() {
    use crate::entities::{Entities, Kind, Metadata, Update};
    use crate::pet::{ENDER_DRAGON, RED_DRAGON, dragon::SCALE};
    use glam::{DVec3, Vec3};
    // In model pixels: what the boxes' faces come to, and what the boxes hold.
    let area = 17. * 688. + 3064. + 7944. + 2. * 23136.;
    let volume = 17. * 1048. + 5952. + 37296. + 2. * 22784.;
    let terrain = crate::terrain::Terrain::empty();
    let start = std::time::Instant::now();
    for (kind, young, scale) in [(ENDER_DRAGON, 0, SCALE.0), (RED_DRAGON, 1, SCALE.1)] {
        let mut entities = Entities::default();
        entities
            .apply(
                Update::Spawn {
                    id: 1,
                    kind: Kind::Mob(kind),
                    position: DVec3::new(3., 5., -2.),
                    yaw: 0.7,
                    pitch: 0.,
                    metadata: Metadata::from([(12, young)]),
                },
                start,
            )
            .unwrap();
        // As it is spawned, and a second and a half into a climbing turn.
        for ticks in [0_u32, 30] {
            let mut now = start;
            for tick in 0..ticks {
                now += std::time::Duration::from_millis(50);
                entities
                    .apply(
                        Update::Teleport {
                            id: 1,
                            position: DVec3::new(3., 5. + f64::from(tick) * 0.02, -2.),
                            yaw: 0.7 + tick as f32 * 0.07,
                            pitch: 0.,
                        },
                        now,
                    )
                    .unwrap();
                entities.advance(now, &terrain);
            }
            let mesh = super::build_world_appearance(
                &entities,
                now,
                0.,
                None,
                DVec3::ZERO,
                -Vec3::Z,
                None,
            );
            let unit = scale / 16.;
            let (mut faces, mut held) = (0., 0.);
            let mut layers = std::collections::BTreeSet::new();
            for quad in mesh.vertices.chunks(4) {
                let [a, b, c, d] = [0, 1, 2, 3].map(|i| Vec3::from_array(quad[i].position));
                faces += ((b - a).cross(c - a).length() + (c - a).cross(d - a).length()) / 2.;
                held += (a.dot(b.cross(c)) + a.dot(c.cross(d))) / 6.;
                // A piece is drawn from one layer, and from inside it.
                assert!(quad.iter().all(|v| v.tile == quad[0].tile && v.mode == 15.));
                assert!(
                    quad.iter()
                        .all(|v| v.uv.iter().all(|c| (0. ..=1.).contains(c)))
                );
                layers.insert(quad[0].tile);
            }
            // Cut along the tiles' edges, the faces still come to all of every box.
            let faces = faces / (unit * unit);
            assert!((faces - area).abs() < area * 1e-3, "{faces} of {area}");
            // And every box is the right way out: a side drawn inside out would take its boxes
            // away from the sum rather than add them.
            let held = held.abs() / (unit * unit * unit);
            assert!((held - volume).abs() < volume * 0.02, "{held} of {volume}");
            // The sheet's four tiles; two that look alike share a layer.
            assert!((2..=4).contains(&layers.len()), "{layers:?}");
            assert!(
                layers
                    .iter()
                    .all(|l| *l >= crate::emote::model::layers::FIRST)
            );
            assert!(mesh.vertices.len() > 61 * 24, "some faces are cut in two");
        }
    }
}

/// The lit end of the smoking emote's cigarette, where its smoke is given off, is at the
/// player's mouth while it is puffed.
#[test]
fn an_emotes_emitter_is_where_its_model_has_gone() {
    use crate::emote::{Library, Playing};
    let now = std::time::Instant::now();
    let feet = glam::DVec3::new(3., 64., -2.);
    let mut entities = crate::entities::Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get_mut(&0).unwrap();
    assert!(super::emote_emitters(entity, None, now).is_empty());
    let clip = Library::built_in().find("smoking").unwrap().clone();
    // Fifteen ticks in, the cigarette is at the mouth.
    let started = now - std::time::Duration::from_millis(750);
    entity.emote = Some(Playing::new(clip, started));
    let mut places = super::emote_emitters(entity, None, now);
    places.sort_by_key(|(index, ..)| *index);
    assert_eq!(places.len(), 2);
    let (index, place, still) = places[0];
    assert_eq!(still, glam::DVec3::ZERO);
    assert_eq!(index, 0);
    let up = place.y - feet.y;
    let out = ((place.x - feet.x).powi(2) + (place.z - feet.z).powi(2)).sqrt();
    assert!((1.2..1.9).contains(&up), "{up} up");
    assert!((0.2..0.8).contains(&out), "{out} out");
    // The other is the mouth: on the front of the head, near the cigarette's end.
    let (index, mouth, blown) = places[1];
    assert_eq!(index, 1);
    let up = mouth.y - feet.y;
    let out = ((mouth.x - feet.x).powi(2) + (mouth.z - feet.z).powi(2)).sqrt();
    assert!((1.4..1.7).contains(&up), "{up} up");
    assert!((0.3..0.5).contains(&out), "{out} out");
    assert!(mouth.distance(place) < 0.6, "{}", mouth.distance(place));
    // It is blown out, away from the player and a little up, clear of the face.
    let away = (mouth - feet) * glam::DVec3::new(1., 0., 1.);
    assert!(
        blown.dot(away.normalize()) > 0.03 && blown.y > 0.005,
        "{blown}"
    );
}

/// In first person the smoking emote shows its player the arm that holds the cigarette and
/// the cigarette, and nothing else of them; an emote that is not one to see so shows nothing.
#[test]
fn a_first_person_emote_shows_its_arm_and_model() {
    use crate::emote::{Library, Playing};
    let now = std::time::Instant::now();
    let feet = glam::DVec3::new(3., 64., -2.);
    let mut entities = crate::entities::Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get_mut(&0).unwrap();
    let eyes = feet + glam::DVec3::Y * 1.62;
    // The way the player faces: where a point in front of their body is from their feet.
    let ahead = {
        let front = crate::emote::Clip::parse(
            "front",
            r#"{"format": 1, "length": 40, "fade_in": 0,
                "particles": [{"kind": "smoke", "on": "root", "at": [0, 12, -8]}],
                "bones": {"left_arm": {"rot": [{"t": 0, "v": [-10, 0, 0]}]}}}"#,
        )
        .unwrap();
        entity.emote = Some(Playing::new(
            std::sync::Arc::new(front),
            now - std::time::Duration::from_millis(750),
        ));
        let point = super::emote_emitters(entity, None, now)[0].1;
        entity.emote = None;
        ((point - feet) * glam::DVec3::new(1., 0., 1.))
            .normalize()
            .as_vec3()
    };
    // Looking level the way the body faces, nothing is turned.
    let level = super::first_person_turn(entity, now, ahead);
    assert!(level.angle_between(glam::Quat::IDENTITY) < 1e-3, "{level}");
    let library = Library::built_in();
    let started = now - std::time::Duration::from_millis(750);
    assert!(
        super::first_person_emote(entity, None, now, eyes, ahead, None)
            .vertices
            .is_empty()
    );
    entity.emote = Some(Playing::new(library.find("wave").unwrap().clone(), started));
    assert!(
        super::first_person_emote(entity, None, now, eyes, ahead, None)
            .vertices
            .is_empty()
    );
    let smoking = library.find("smoking").unwrap().clone();
    assert_eq!(smoking.first_person, crate::emote::FirstPerson::Hands);
    entity.emote = Some(Playing::new(smoking, started));
    let mesh = super::first_person_emote(entity, None, now, eyes, ahead, None);
    let (whole, picks) = super::player_picks(entity, now, eyes, None);
    // The left arm's vertices and the cigarette's six faces: far fewer than the player's.
    let arm: usize = picks
        .iter()
        .filter(|pick| pick.target == crate::emote::Target::Bone(crate::emote::Bone::LeftArm))
        .map(|pick| pick.vertices.len())
        .sum();
    assert!(arm > 0);
    assert_eq!(mesh.vertices.len(), arm + 24);
    assert!(mesh.vertices.len() < whole.vertices.len() / 3);
    // Every face is whole, and all of it is on the player's left, up by the mouth.
    assert_eq!(mesh.indices.len() % 3, 0);
    assert!(
        mesh.indices
            .iter()
            .all(|index| (*index as usize) < mesh.vertices.len())
    );
    assert!(mesh.indices.len() >= mesh.vertices.len());
    let high = mesh
        .vertices
        .iter()
        .map(|vertex| vertex.position[1])
        .fold(f32::MIN, f32::max);
    assert!((-0.4..0.1).contains(&high), "{high}");
    // Looking up, or round, it comes with the view: as far from the eyes, and as far from
    // where the player looks, as it was.
    let middle = |mesh: &crate::mesh::Mesh| {
        mesh.vertices
            .iter()
            .map(|vertex| glam::Vec3::from(vertex.position))
            .sum::<glam::Vec3>()
            / mesh.vertices.len() as f32
    };
    let level = middle(&mesh);
    for view in [
        glam::Vec3::new(ahead.x, 1., ahead.z).normalize(),
        glam::Vec3::new(ahead.x, -2., ahead.z).normalize(),
        glam::Quat::from_rotation_y(0.6) * ahead,
    ] {
        let turned = middle(&super::first_person_emote(
            entity, None, now, eyes, view, None,
        ));
        assert!((turned.length() - level.length()).abs() < 1e-3);
        assert!((turned.dot(view) - level.dot(ahead)).abs() < 1e-3, "{view}");
        assert!(turned.distance(level) > 0.1);
    }
}

/// An arm an emote turns stays where it is while the other arm swings at a block: the swing
/// twists the shoulders, which carries along only the arm the emote leaves alone.
#[test]
fn a_swing_does_not_carry_the_arm_an_emote_holds() {
    use crate::emote::{Clip, Playing};
    let clip = Clip::parse(
        "hold",
        r#"{"format": 1, "length": 10, "bones": {"left_arm": {"rot": [{"t": 0, "v": [-45, 0, 0]}]}}}"#,
    )
    .unwrap();
    let now = std::time::Instant::now();
    let held = Playing::held(std::sync::Arc::new(clip), 5., now);
    let angles = ModelAngles {
        body_yaw: 0.,
        head_turn: 0.,
        pitch: 0.,
    };
    // Early in a swing the shoulders are twisted their farthest.
    let mut pose = classic_pose(angles, 0., 0., 0.0625);
    let swung = pose.arm_pivots;
    assert!((swung[1][0] - 5.).abs() > 0.05, "{swung:?}");
    super::apply_emote(&mut pose, held.pose(now));
    assert_eq!(pose.arm_pivots[0], swung[0]);
    assert_eq!(
        [pose.arm_pivots[1][0], pose.arm_pivots[1][2]],
        [5., 0.],
        "the held arm is at its own shoulder"
    );
    assert_eq!(pose.arm_pivots[1][1], swung[1][1]);
    assert!((pose.arms[1][0] + 45_f32.to_radians()).abs() < 1e-6);
}

/// Sitting, a player in first person sees their body below the head, where it is, from eyes
/// that have gone down with it.
#[test]
fn a_sitting_player_sees_their_lap() {
    use crate::emote::{Bone, FirstPerson, Library, Playing, Target};
    let now = std::time::Instant::now();
    let feet = glam::DVec3::new(3., 64., -2.);
    let mut entities = crate::entities::Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get_mut(&0).unwrap();
    let sit = Library::built_in().find("sit").unwrap().clone();
    assert_eq!(sit.first_person, FirstPerson::Body);
    // Two seconds in, the player is down: ten pixels of the model, and the eyes with them.
    let playing = Playing::new(sit, now - std::time::Duration::from_secs(2));
    let drop = playing.eye_drop(now);
    assert!((drop - 10. * 0.9375 / 16.).abs() < 1e-4, "{drop}");
    // A clip that is not seen so takes the eyes nowhere.
    let wave = Library::built_in().find("wave").unwrap().clone();
    assert_eq!(Playing::new(wave, now).eye_drop(now), 0.);
    entity.emote = Some(playing);
    let eyes = feet + glam::DVec3::Y * (1.62 - f64::from(drop));
    let ahead = glam::Vec3::NEG_X;
    let mesh = super::first_person_emote(entity, None, now, eyes, ahead, None);
    let (whole, picks) = super::player_picks(entity, now, eyes, None);
    // All of the player but the head.
    let head: usize = picks
        .iter()
        .filter(|pick| pick.target == Target::Bone(Bone::Head))
        .map(|pick| pick.vertices.len())
        .sum();
    assert!(head > 0);
    assert_eq!(mesh.vertices.len(), whole.vertices.len() - head);
    // It is the body where it stands, whichever way the player looks: all of it below the
    // eyes, down to the ground the player sits on.
    let up = super::first_person_emote(entity, None, now, eyes, glam::Vec3::Y, None);
    assert_eq!(up.vertices.len(), mesh.vertices.len());
    for (a, b) in mesh.vertices.iter().zip(&up.vertices) {
        assert_eq!(a.position, b.position);
    }
    let heights = mesh.vertices.iter().map(|vertex| vertex.position[1]);
    let (low, high) = heights.fold((f32::MAX, f32::MIN), |(low, high), y| {
        (low.min(y), high.max(y))
    });
    assert!(high < 0., "{high}");
    assert!((low + 1.62 - drop).abs() < 0.2, "{low}");
}

#[test]
fn world_mesh_buffers_are_filled_again() {
    use crate::{
        camera::Camera,
        entities::{Metadata, Update},
        terrain::Terrain,
    };
    let now = Instant::now();
    let mut crowd = Entities::default();
    for id in 0..300 {
        let spawn = Update::Spawn {
            id,
            kind: Kind::Mob(51),
            position: glam::DVec3::new(f64::from(id % 20) - 10., 0., -8. - f64::from(id / 20)),
            yaw: 0.,
            pitch: 0.,
            metadata: Metadata::new(),
        };
        crowd.apply(spawn, now).unwrap();
    }
    let mut camera = Camera::new(&Terrain::empty());
    camera.set_remote(crate::protocol::Pose {
        feet: glam::DVec3::new(0., 2., 6.),
        yaw: 180.,
        pitch: 10.,
    });
    let build =
        |crowd: &Entities| build_visible_world(crowd, now, 0., None, &camera, (640, 480), 1., None);
    let bytes = |mesh: &Mesh| bytemuck::cast_slice::<_, u8>(&mesh.vertices).to_vec();
    let (first, seen) = build(&crowd);
    assert!(seen > 100 && first.vertices.len() > 40_000);
    let (drawn, indices) = (bytes(&first), first.indices.clone());
    let buffers = (first.vertices.as_ptr(), first.indices.as_ptr());
    let room = first.vertices.capacity();
    // Given back, its buffers hold the next frame's mesh, which is the same mesh.
    recycle(first);
    let (second, _) = build(&crowd);
    assert_eq!((second.vertices.as_ptr(), second.indices.as_ptr()), buffers);
    assert_eq!(second.vertices.capacity(), room);
    assert_eq!(bytes(&second), drawn);
    assert_eq!(second.indices, indices);
    // Not given back, the next frame starts from nothing, as do the other meshes built
    // while this one is out.
    let (third, _) = build(&crowd);
    assert_ne!(third.vertices.as_ptr(), buffers.0);
    assert_eq!(bytes(&third), drawn);
    recycle(second);
    recycle(third);
    // A buffer many times roomier than the frame needed is let go rather than kept.
    crowd.tracked.retain(|&id, _| id < 2);
    let (few, seen) = build(&crowd);
    assert_eq!(seen, 2);
    assert!(few.vertices.capacity() >= room);
    recycle(few);
    let (fresh, _) = build(&crowd);
    assert!(fresh.vertices.capacity() < room / 8);
    // A small mesh keeps its buffer however little of it is used.
    let small = fresh.vertices.as_ptr();
    recycle(fresh);
    crowd.tracked.clear();
    let (none, _) = build(&crowd);
    assert!(none.vertices.is_empty());
    assert_eq!(none.vertices.as_ptr(), small);
}

#[test]
fn a_torso_lies_where_its_emote_lays_it() {
    use super::props::sockets;
    use crate::emote::{Clip, Playing, model::Socket};
    // A player laid on their back: the torso turned level, 22 pixels down and 10 back, and
    // bowed 40 degrees at the waist, with the head keyed to the neck.
    let pose = |carries: bool| {
        let text = format!(
            r#"{{"format": 1, "length": 40, "fade_in": 0, "hold": true,
                "waist_carries": {carries}, "head_follows_look": false, "bones": {{
                "torso": {{"rot": [{{"t": 0, "v": [-90, 0, 0]}}],
                           "pos": [{{"t": 0, "v": [3, 22, 10]}}],
                           "bend": [{{"t": 0, "v": 40}}]}},
                "head": {{"pos": [{{"t": 0, "v": [3, 18, 8]}}]}}
            }}}}"#
        );
        let now = std::time::Instant::now();
        let playing = Playing::new(std::sync::Arc::new(Clip::parse("lie", &text).unwrap()), now);
        let mut pose = super::classic_pose(super::ModelAngles::default(), 0., 0., 0.);
        (pose.body_y, pose.head_y) = (0., 0.);
        super::apply_emote(
            &mut pose,
            playing.pose(now + std::time::Duration::from_secs(1)),
        );
        sockets(&pose, false)
    };
    let sockets = pose(false);
    let near = |a: Vec3, b: Vec3, by: f32| assert!((a - b).length() < by, "{a} {b}");
    // The hips are twelve pixels before the neck's keyed place, level with it: the offset
    // counts on every axis.
    let hips = sockets[Socket::Hips as usize].transform_point3(Vec3::new(0., 12., 0.));
    near(hips, Vec3::new(3., 22., -2.), 1e-3);
    // The bow lifts the neck to where the head is keyed, and the head stays there.
    let neck = sockets[Socket::Chest as usize].transform_point3(Vec3::ZERO);
    let head = sockets[Socket::Head as usize].transform_point3(Vec3::ZERO);
    near(head, Vec3::new(3., 18., 8.), 1e-3);
    near(neck, head, 1.);
    // A bend that carries takes it further.
    let carried = pose(true)[Socket::Head as usize].transform_point3(Vec3::ZERO);
    assert!((carried - head).length() > 4., "{carried}");
}

/// A player who crouches with an emote keeps the crouch: the torso leans over the legs, an arm
/// the emote has hanging goes back with it, and one raised to something stays there.
#[test]
fn a_crouch_is_kept_under_an_emote() {
    use crate::emote::{Clip, Playing};
    let now = std::time::Instant::now();
    let mut entities = crate::entities::Entities::default();
    let mut posed = |sneaking: bool, clip: Option<&str>| {
        entities.update_local(
            "Local",
            crate::protocol::Pose {
                feet: glam::DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
            },
            sneaking,
            now,
        );
        let entity = entities.tracked.get_mut(&0).unwrap();
        entity.emote = clip.map(|clip| {
            let clip = std::sync::Arc::new(Clip::parse("crouched", clip).unwrap());
            Playing::held(clip, 5., now)
        });
        let angles = entity.model_angles(now);
        super::models::biped_pose(angles, entity, [0.; 2], false, now, false)
    };
    let clip = r#"{"format": 1, "length": 10, "bones": {
        "torso": {"rot": [{"t": 0, "v": [0, 10, 0]}]},
        "right_arm": {"rot": [{"t": 0, "v": [0, 0, 0]}]},
        "left_arm": {"rot": [{"t": 0, "v": [-90, 0, 0]}]}
    }}"#;
    let bare = posed(true, None);
    let (standing, crouched) = (posed(false, Some(clip)), posed(true, Some(clip)));
    assert_eq!(standing.body[0], 0.);
    assert!((crouched.body[0] - bare.body[0]).abs() < 1e-6 && bare.body[0] > 0.4);
    assert!((crouched.body[1] - 10_f32.to_radians()).abs() < 1e-6);
    assert_eq!(crouched.leg_pivots, bare.leg_pivots);
    assert!((crouched.arms[0][0] - standing.arms[0][0] - 0.4).abs() < 1e-6);
    assert!((crouched.arms[1][0] + 90_f32.to_radians()).abs() < 1e-6);
    // Lying down, there is nothing to crouch: it is the pose it is when standing up to it.
    let lying = r#"{"format": 1, "length": 10, "bones": {
        "torso": {"rot": [{"t": 0, "v": [-90, 0, 0]}], "pos": [{"t": 0, "v": [0, 17, 9]}]},
        "right_leg": {"rot": [{"t": 0, "v": [-90, 0, 0]}], "pos": [{"t": 0, "v": [0, 9, 0]}]}
    }}"#;
    let (standing, crouched) = (posed(false, Some(lying)), posed(true, Some(lying)));
    for (a, b) in [
        (standing.body, crouched.body),
        (standing.leg_pivots[0], crouched.leg_pivots[0]),
        (standing.leg_pivots[1], crouched.leg_pivots[1]),
        (standing.arms[0], crouched.arms[0]),
        ([0., standing.head_y, 0.], [0., crouched.head_y, 0.]),
    ] {
        assert!(glam::Vec3::from(a).distance(b.into()) < 1e-5, "{a:?} {b:?}");
    }
}

/// The joint is in view in first person for as long as it is out: at the mouth while its player
/// leans back with it, and raised into view where it is held low.
#[test]
fn the_joint_stays_in_view_in_first_person() {
    use crate::emote::{Library, Playing};
    let now = std::time::Instant::now();
    let mut entities = crate::entities::Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get_mut(&0).unwrap();
    let clip = Library::built_in().find("joint_smoking").unwrap().clone();
    let eyes = glam::DVec3::Y * 1.62;
    // Yaw nought looks along +Z.
    let ahead = glam::Vec3::Z;
    let joint = clip.models[0].model.texture.clone();
    let mut before: Option<glam::Vec3> = None;
    for tick in 8..240 {
        let started = now - std::time::Duration::from_secs_f32(tick as f32 / 20.);
        entity.emote = Some(Playing::new(clip.clone(), started));
        let mesh = super::first_person_emote(entity, None, now, eyes, ahead, None);
        let layer = crate::emote::model::layers::layer(&joint).unwrap();
        let points: Vec<glam::Vec3> = (mesh.vertices.iter())
            .filter(|vertex| vertex.tile == layer)
            .map(|vertex| glam::Vec3::from(vertex.position))
            .collect();
        assert!(!points.is_empty(), "tick {tick}: not drawn");
        let middle = points.iter().sum::<glam::Vec3>() / points.len() as f32;
        // Half the usual field of view, up and down, is 35 degrees.
        let below = (-middle.y).atan2(middle.z).to_degrees();
        assert!(
            middle.z > 0.1 && (-12. ..33.).contains(&below),
            "tick {tick}: {below}"
        );
        if let Some(before) = before {
            assert!(middle.distance(before) < 0.45, "tick {tick} jumps");
        }
        before = Some(middle);
    }
}

/// Every emote that is held in view shows one arm, the left: the right hand on the screen is the
/// game's own.
#[test]
fn a_first_person_emote_shows_the_left_arm_alone() {
    use crate::emote::{Bone, FirstPerson, Library, Playing, Target};
    let now = std::time::Instant::now();
    let mut entities = crate::entities::Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get_mut(&0).unwrap();
    let eyes = glam::DVec3::Y * 1.62;
    let mut seen = 0;
    for clip in Library::built_in().clips {
        if !matches!(clip.first_person, FirstPerson::Hands | FirstPerson::Head) {
            continue;
        }
        seen += 1;
        let started = now - std::time::Duration::from_millis(1500);
        entity.emote = Some(Playing::new(clip.clone(), started));
        let (_, picks) = super::player_picks(entity, now, eyes, None);
        let count = |wanted: fn(&Target) -> bool| -> usize {
            let wanted = picks.iter().filter(|pick| wanted(&pick.target));
            wanted.map(|pick| pick.vertices.len()).sum()
        };
        let left = count(|target| *target == Target::Bone(Bone::LeftArm));
        let model = count(|target| matches!(target, Target::ModelBone(..)));
        let mesh = super::first_person_emote(entity, None, now, eyes, glam::Vec3::Z, None);
        assert!(left > 0 && model > 0, "{}", clip.id);
        assert_eq!(mesh.vertices.len(), left + model, "{}", clip.id);
    }
    assert_eq!(seen, 4);
}

/// What drawing a crowd costs at each Entity Distance: 400 mobs of every kind on the ground,
/// 20 to 250 blocks around the camera. The mesh is built as a frame builds it, and handed back.
#[test]
#[ignore = "prints timings; run on purpose, in release"]
fn entity_distance_timings() -> anyhow::Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::DVec3;
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let mut random = crate::biome::JavaRandom::new(7);
    let kinds = [50, 51, 52, 54, 90, 91, 92, 93, 95, 55];
    for id in 0..400 {
        let angle = random.double() * std::f64::consts::TAU;
        let far = 20. + random.double() * 230.;
        let kind = kinds[id as usize % kinds.len()];
        entities.apply(
            Update::Spawn {
                id: id + 1,
                kind: Kind::Mob(kind),
                position: DVec3::new(angle.cos() * far, 64., angle.sin() * far),
                yaw: (random.double() * 360.) as f32,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = crate::camera::Camera::new(&terrain);
    for times in [1., 1.5, 2., 3., 4.] {
        let (mut took, mut vertices, mut visible) = (Vec::new(), 0, 0);
        for turn in 0..64 {
            let yaw = turn as f32 * std::f32::consts::TAU / 64.;
            camera.set_remote(crate::protocol::Pose {
                feet: DVec3::new(0., 68., 0.),
                yaw: yaw.to_degrees(),
                pitch: 8.,
            });
            let started = std::time::Instant::now();
            for _ in 0..5 {
                let (mesh, seen) = crate::entity_mesh::build_visible_world(
                    &entities,
                    now,
                    0.,
                    None,
                    &camera,
                    (1280, 720),
                    times,
                    None,
                );
                (vertices, visible) = (vertices + mesh.vertices.len(), visible + seen);
                crate::entity_mesh::recycle(mesh);
            }
            took.push(started.elapsed().as_secs_f64() * 1e6 / 5.);
        }
        took.sort_by(f64::total_cmp);
        let mean = took.iter().sum::<f64>() / took.len() as f64;
        println!(
            "{times}x: mesh {:.0} us at the median, {mean:.0} us mean; {} entities, {} KiB a frame",
            took[took.len() / 2],
            visible / 320,
            vertices / 320 * size_of::<crate::mesh::Vertex>() / 1024,
        );
    }
    Ok(())
}

/// A crowd built by the crew of threads is the mesh one thread would have built, to the bit:
/// mobs of every kind among players and arrows, whose meshes are built on the game's thread.
#[test]
fn a_crowd_built_by_many_is_built_as_by_one() -> anyhow::Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::DVec3;
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let mut random = crate::biome::JavaRandom::new(3);
    for id in 0..200 {
        let kind = match id % 23 {
            0 => Kind::Player(format!("p{id}")),
            11 => Kind::Mob(156),
            _ => Kind::Mob(
                [50, 51, 52, 53, 54, 55, 56, 57, 90, 91, 92, 93, 94, 95][id as usize % 14],
            ),
        };
        entities.apply(
            Update::Spawn {
                id: id + 1,
                kind,
                position: DVec3::new(
                    random.double() * 40. - 20.,
                    64.,
                    10. + random.double() * 30.,
                ),
                yaw: (random.double() * 360.) as f32,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = crate::camera::Camera::new(&terrain);
    camera.set_remote(crate::protocol::Pose {
        feet: DVec3::new(0., 66., 0.),
        yaw: 0.,
        pitch: 5.,
    });
    let (mesh, visible) =
        super::build_visible_world(&entities, now, 0., None, &camera, (1280, 720), 4., None);
    assert!(
        visible >= super::CROWD && super::crew::crew().is_some(),
        "{visible} in view"
    );
    let view: Vec<_> = (entities.tracked.values()).collect();
    let mut seen = Vec::new();
    let frustum = crate::render_scene::Frustum::new(camera.relative_matrix(1280. / 720.));
    let origin = camera.precise_position();
    for entity in view {
        if entity.byte(0) & 0x20 == 0
            && super::in_render_range(entity, entity.transform(now).0, origin, 4.)
            && frustum.contains(super::visibility_bounds(entity, now, origin))
        {
            seen.push(entity);
        }
    }
    let alone = super::build_filtered(
        seen.into_iter(),
        now,
        0.,
        None,
        origin,
        camera.forward(),
        None,
    );
    assert_eq!(mesh.indices, alone.indices);
    assert!(mesh.vertices.len() == alone.vertices.len());
    let bits =
        |mesh: &crate::mesh::Mesh| -> Vec<u8> { bytemuck::cast_slice(&mesh.vertices).to_vec() };
    assert!(bits(&mesh) == bits(&alone), "the vertices differ");
    Ok(())
}
