//! The blaze, the magma cube, a blaze's fireballs and the young of animals (Release 1.0).

use super::*;
use crate::{
    entities::{Entities, Kind, Metadata, Update},
    terrain::Terrain,
};
use glam::{DVec3, IVec3, Vec3};
use std::time::Instant;

fn floor(id: u8) -> Terrain {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 0, z), id, 0);
        }
    }
    terrain
}

/// An entity standing there with this DataWatcher, as (index, value).
fn stand(entities: &mut Entities, id: i32, kind: Kind, at: [f64; 3], yaw: f32, data: &[(u8, u8)]) {
    let spawn = Update::Spawn {
        id,
        kind,
        position: at.into(),
        yaw: yaw.to_radians(),
        pitch: 0.,
        metadata: data.iter().copied().collect::<Metadata>(),
    };
    entities.apply(spawn, Instant::now()).expect("spawned");
}

#[test]
#[ignore = "GPU: captures the Nether's mobs of Release 1.0, small fireballs and young animals"]
fn late_nether_mobs_and_young_animals() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    let shoot = |name: &str,
                 terrain: &Terrain,
                 entities: &Entities,
                 after: u64,
                 eye: Vec3,
                 to: Vec3|
     -> Result<()> {
        let mut renderer = pollster::block_on(Renderer::new(
            None,
            &Mesh::build(terrain),
            &atlas,
            (1100, 700),
        ))?;
        let now = Instant::now() + Duration::from_millis(after);
        let view = (to - eye).normalize();
        let mut mesh = crate::entity_mesh::build_world_view(
            entities,
            now,
            0.,
            Some(terrain),
            DVec3::ZERO,
            view,
        );
        crate::spawners::append(&mut mesh, terrain, now, DVec3::ZERO);
        assert!(!mesh.indices.is_empty());
        renderer.replace_entities(&mesh);
        let mut camera = Camera::new(terrain);
        camera.look_at(eye, to);
        renderer.snapshot(&camera, &dir.join(name))?;
        Ok(())
    };

    // Calm, about to shoot, hurt and seen from the side; and one turning in its cage.
    let mut nether = floor(crate::block::NETHERRACK);
    let cage = IVec3::new(13, 1, 6);
    nether.set_remote_block(cage, crate::block::SPAWNER, 0);
    nether.spawners.insert(
        (cage.x, cage.y, cage.z),
        crate::spawners::Caged {
            mob: Some(61),
            last_yaw: 3.,
            yaw: 3.,
            at: Instant::now(),
        },
    );
    let mut blazes = Entities::default();
    stand(&mut blazes, 1, Kind::Mob(61), [3., 1., 8.], 0., &[]);
    stand(
        &mut blazes,
        2,
        Kind::Mob(61),
        [6., 1., 8.],
        20.,
        &[(0, 1), (16, 1)],
    );
    stand(&mut blazes, 3, Kind::Mob(61), [9., 1., 8.], 0., &[]);
    stand(&mut blazes, 4, Kind::Mob(61), [12., 1., 9.], 90., &[]);
    blazes.apply(Update::Status { id: 3, status: 2 }, Instant::now())?;
    let (eye, to) = (Vec3::new(8., 3.5, 15.5), Vec3::new(8., 1.6, 8.));
    shoot("late-blazes.png", &nether, &blazes, 700, eye, to)?;
    shoot("late-blazes-later.png", &nether, &blazes, 1500, eye, to)?;

    // Sizes 1, 2 and 4 at rest, then one in its leap and one landing.
    let mut cubes = Entities::default();
    for (id, size, x, squish) in [
        (1, 1, 1.5, 0.),
        (2, 2, 3.5, 0.),
        (3, 4, 6.5, 0.),
        (4, 2, 10., 1.),
        (5, 2, 13., -0.5),
    ] {
        stand(
            &mut cubes,
            id,
            Kind::Mob(62),
            [x, 1., 8.],
            25.,
            &[(16, size)],
        );
        let animation = &mut cubes.tracked.get_mut(&id).unwrap().mob_animation;
        animation.mirror((squish, squish), Default::default());
    }
    shoot("late-magma-cubes.png", &nether, &cubes, 60, eye, to)?;

    // The three fireballs of a blaze beside a ghast's.
    let mut balls = Entities::default();
    for (id, x) in [(1, 5.), (2, 6.5), (3, 8.)] {
        stand(
            &mut balls,
            id,
            Kind::Object { kind: 64 },
            [x, 1.8, 10.],
            0.,
            &[(0, 1)],
        );
    }
    stand(
        &mut balls,
        4,
        Kind::Object { kind: 64 },
        [9.5, 1.8, 10.],
        0.,
        &[],
    );
    stand(
        &mut balls,
        5,
        Kind::Object { kind: 63 },
        [12., 1.8, 9.],
        0.,
        &[],
    );
    let (eye, to) = (Vec3::new(8., 2.5, 14.5), Vec3::new(8., 1.8, 10.));
    shoot("late-fireballs.png", &nether, &balls, 60, eye, to)?;

    // Each animal with its young beside it.
    let meadow = floor(crate::block::GRASS);
    let mut herd = Entities::default();
    for (n, mob) in (90..=93_u8).enumerate() {
        let x = 1.8 + n as f64 * 3.7;
        let id = n as i32 * 3;
        stand(&mut herd, id, Kind::Mob(mob), [x, 1., 7.], 35., &[]);
        stand(
            &mut herd,
            id + 1,
            Kind::Mob(mob),
            [x + 1.6, 1., 8.5],
            35.,
            &[(12, 2)],
        );
    }
    let (eye, to) = (Vec3::new(8., 4., 15.), Vec3::new(8., 1.2, 7.5));
    shoot("late-young-animals.png", &meadow, &herd, 60, eye, to)?;
    Ok(())
}
