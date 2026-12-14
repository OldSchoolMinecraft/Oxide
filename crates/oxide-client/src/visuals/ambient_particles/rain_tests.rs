use super::*;
#[test]
fn splashes_hit_exposed_surfaces() {
    let mut terrain = crate::weather::test_world();
    let viewer = DVec3::new(8., 67., 8.);
    let mut ambient = Ambient::default();
    ambient.advance_rain(0.05, &terrain, viewer, 0., true);
    assert_eq!(ambient.count(), 0);
    ambient.advance_rain(0.05, &terrain, viewer, 1., true);
    assert!(ambient.count() > 0);
    assert!(
        ambient
            .particles
            .iter()
            .all(|p| p.kind == Kind::Rain && p.position.y > 65. && (19..=22).contains(&p.sprite))
    );
    let p = &mut ambient.particles[0];
    let initial = p.velocity.y;
    p.tick(&terrain);
    assert!((p.velocity.y - (initial - f64::from(0.06_f32)) * f64::from(0.98_f32)).abs() < 1e-8);
    let run = |fps| {
        let mut a = Ambient::default();
        for _ in 0..fps {
            a.advance_rain(1. / fps as f64, &terrain, viewer, 1., true);
        }
        a.count()
    };
    assert_eq!(run(30), run(144));
    ambient.clear();
    for x in -1..=17 {
        for z in -1..=17 {
            terrain.set_remote_block(IVec3::new(x, 90, z), 1, 0);
        }
    }
    ambient.advance_rain(0.05, &terrain, viewer, 1., true);
    assert_eq!(ambient.count(), 0);
    terrain.lighting.dimension = -1;
    ambient.advance_rain(0.05, &terrain, viewer, 1., true);
    assert_eq!(ambient.count(), 0);
}

#[test]
fn reduced_particles_spawn_about_half() {
    let terrain = crate::weather::test_world();
    let viewer = DVec3::new(8., 67., 8.);
    let count = |reduced| {
        let mut ambient = Ambient {
            reduced,
            ..Default::default()
        };
        for _ in 0..20 {
            ambient.advance_rain(0.05, &terrain, viewer, 1., true);
        }
        ambient.count()
    };
    let (all, reduced) = (count(false), count(true));
    assert!(all >= 200, "{all}");
    assert!(
        reduced * 5 > all * 2 && reduced * 5 < all * 3,
        "{reduced} of {all}"
    );
}

#[test]
fn emitters_stop_past_sixteen_blocks() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 64, 8);
    terrain.set_remote_block(pos, 62, 2);
    let viewer = pos.as_dvec3();
    let mut fx = Ambient::default();
    for _ in 0..200 {
        fx.advance(0.05, &terrain, viewer);
    }
    // BlockFurnace.randomDisplayTick: facing north, at the north face.
    assert!(
        fx.particles
            .iter()
            .any(|p| p.kind == Kind::Flame && p.start.z < f64::from(pos.z))
    );
    fx.clear();
    fx.spawn(Kind::Lava, viewer + DVec3::Y, DVec3::ZERO, false, None);
    let spark = fx.particles.last().unwrap();
    assert!(
        spark.kind == Kind::Lava
            && spark.sprite == 49
            && spark.lifetime >= 16
            && spark.velocity.y > 0.
    );
    // RenderGlobal.spawnParticle.
    fx.clear();
    fx.spawn(
        Kind::Smoke,
        viewer + DVec3::X * 17.,
        DVec3::ZERO,
        false,
        None,
    );
    assert_eq!(fx.count(), 0);
    fx.spawn(
        Kind::Smoke,
        viewer + DVec3::X * 15.,
        DVec3::ZERO,
        false,
        None,
    );
    assert_eq!(fx.count(), 1);
}

/// A mod's weather rains under some clouds and not others: the ground is splashed only
/// where it does. BetterWeather for Java splashed everywhere the server's rain fell.
#[test]
fn splashes_fall_only_where_it_is_said_to_rain() {
    let terrain = crate::weather::test_world();
    let viewer = DVec3::new(8.5, 66., 8.5);
    let mut everywhere = Ambient::default();
    let mut east = Ambient::default();
    let mut nowhere = Ambient::default();
    for _ in 0..40 {
        everywhere.advance_rain(0.05, &terrain, viewer, 1., true);
        east.advance_rain_where(0.05, &terrain, viewer, 1., true, &|x, _| x >= 9);
        nowhere.advance_rain_where(0.05, &terrain, viewer, 1., true, &|_, _| false);
    }
    assert!(everywhere.particles.len() > 100);
    assert!(nowhere.particles.is_empty());
    assert!(!east.particles.is_empty() && east.particles.len() < everywhere.particles.len());
    assert!(
        east.particles
            .iter()
            .all(|p| p.start.x >= 9. || p.position.x >= 8.9)
    );
}
