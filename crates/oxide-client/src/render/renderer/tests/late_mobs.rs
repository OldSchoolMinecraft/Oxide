//! The mobs of Beta 1.8 and Release 1.0 (`entity_mesh::late`), in the player's own jar's skins.

use super::*;

/// Every one of them on a floor, by the kind, the bytes it is drawn by, how far it walks, and
/// whether it was just hurt or is dying.
#[test]
#[ignore = "GPU: captures the late mobs still, walking and in their own poses"]
fn late_mobs_review() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, LivingPose},
        terrain::Terrain,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::time::Instant;
    let _known = crate::late::Opened::new(crate::late::Groups::all());
    let mut terrain = Terrain::empty();
    for cx in 0..2 {
        terrain
            .chunks
            .insert((cx, 0), crate::chunk::Chunk::new());
    }
    for x in 0..32 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), crate::block::GRASS, 0);
        }
    }
    let now = Instant::now();
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (1280, 720),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    struct Shown {
        kind: u8,
        bytes: [u8; 3],
        walk: f32,
        look: (f32, f32),
        hurt: u8,
        death: Option<u8>,
    }
    let one = |kind, bytes| Shown {
        kind,
        bytes,
        walk: 0.,
        look: (0., 0.),
        hurt: 0,
        death: None,
    };
    let walking = |kind, bytes| Shown {
        walk: 1.,
        look: (0.6, 0.3),
        ..one(kind, bytes)
    };
    let struck = |kind, bytes| Shown {
        hurt: 8,
        ..one(kind, bytes)
    };
    let dying = |kind, bytes| Shown {
        hurt: 5,
        death: Some(9),
        ..one(kind, bytes)
    };
    let (grass, rose, melon) = (crate::block::GRASS, crate::block::POPPY, 103);
    let scenes: [(&str, Vec<Shown>, f32); 7] = [
        (
            "endermen",
            vec![
                one(58, [0; 3]),
                walking(58, [0; 3]),
                one(58, [0, 0, 1]),
                one(58, [grass, 0, 0]),
                walking(58, [rose, 0, 0]),
                one(58, [melon, 0, 1]),
            ],
            1.,
        ),
        (
            "small",
            vec![
                one(60, [0; 3]),
                walking(60, [0; 3]),
                one(59, [0; 3]),
                walking(59, [0; 3]),
                one(52, [0; 3]),
            ],
            0.45,
        ),
        (
            "mooshrooms-golems",
            vec![
                one(96, [0; 3]),
                walking(96, [0; 3]),
                one(97, [0; 3]),
                walking(97, [0; 3]),
            ],
            0.8,
        ),
        (
            "villagers",
            (0..6).map(|kind| one(120, [kind, 0, 0])).collect(),
            0.9,
        ),
        (
            "villagers-walking",
            (0..6).map(|kind| walking(120, [kind, 0, 0])).collect(),
            0.9,
        ),
        (
            "hurt",
            [58, 60, 59, 96, 97, 120].map(|kind| struck(kind, [0; 3])).into(),
            1.,
        ),
        (
            "dying",
            [58, 60, 59, 96, 97, 120].map(|kind| dying(kind, [0; 3])).into(),
            1.,
        ),
    ];
    for (name, shown, near) in scenes {
        let mut entities = Entities::default();
        let apart = 1.9 * near.max(0.7);
        let first = 16. - apart * (shown.len() - 1) as f32 / 2.;
        for (i, one) in shown.iter().enumerate() {
            let id = i as i32 + 1;
            let at = DVec3::new(f64::from(first + apart * i as f32), 1., 6.);
            entities.mirror(id, Kind::Mob(one.kind), (at, at), 0.35, now);
            entities.pose(
                id,
                LivingPose {
                    yaw: (0.35 + one.look.0, 0.35 + one.look.0),
                    pitch: (one.look.1, one.look.1),
                    body_yaw: (0.35, 0.35),
                    limb_phase: (2., 2.),
                    limb_amount: (one.walk, one.walk),
                    hurt: one.hurt,
                    death: one.death,
                    flags: 0,
                    health: 20,
                    squish: (0., 0.),
                    squid: [(0., 0.); 3],
                    fuse: 0,
                    wolf: (false, (0., 0.), false),
                    powered: false,
                },
            );
            let e = entities.tracked.get_mut(&id).expect("mirrored");
            for (index, byte) in [16, 17, 19].into_iter().zip(one.bytes) {
                e.metadata.insert(index, byte);
            }
        }
        let mut camera = Camera::new(&terrain);
        camera.look_at(
            Vec3::new(16., 1.6 + 1.6 * near, 6. + 8.5 * near),
            Vec3::new(16., 1. + 1.1 * near, 6.),
        );
        let origin = camera.precise_position();
        let mesh = crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&terrain),
            origin,
            camera.forward(),
        );
        assert!(!mesh.indices.is_empty());
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        renderer.snapshot(&camera, &dir.join(format!("late-mobs-{name}.png")))?;
    }
    Ok(())
}
