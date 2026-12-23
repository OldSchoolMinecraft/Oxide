#[test]
fn spawner_emits_smoke_and_flame() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 64, 8);
    terrain.set_remote_block(pos, 52, 0);
    let mut fx = Ambient::default();
    fx.advance(0.05, &terrain, pos.as_dvec3());
    assert!(fx.particles.iter().any(|p| p.kind == Kind::Smoke));
    assert!(fx.particles.iter().any(|p| p.kind == Kind::Flame));
}
#[test]
fn snowball_poofs_use_icon() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let mut fx = Ambient::default();
    let at = DVec3::new(8.5, 70., 8.5);
    for _ in 0..8 {
        fx.spawned(Spawned::SnowballPoof, at, DVec3::ZERO, 0);
    }
    fx.spawned(Spawned::LargeSmoke, at, DVec3::ZERO, 0);
    assert_eq!(
        fx.particles.iter().filter(|p| p.kind == Kind::Poof).count(),
        8
    );
    let tile = crate::hud::item_tile(crate::inventory::ItemStack {
        id: 332,
        damage: 0,
        count: 1,
        enchants: Default::default(),
    });
    assert!(
        fx.particles
            .iter()
            .filter(|p| p.kind == Kind::Poof)
            .all(|p| Some(p.sprite) == tile)
    );
    let mesh = fx.build(&terrain, at - DVec3::Z * 4., Vec3::Z);
    assert!(mesh.vertices.iter().filter(|v| v.mode == 17.).count() == 8 * 4);
    let p = &mut fx.particles[0];
    let (y, vy) = (p.position.y, p.velocity.y);
    p.lifetime = 100;
    p.tick(&terrain);
    assert!(p.velocity.y < vy && p.position.y != y);
}
#[test]
fn water_entry_bubbles_and_splashes() {
    use super::*;
    let reference: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../data/vanilla-visual-effects.json"
    ))
    .unwrap();
    let mut fx = Ambient::default();
    fx.water_entry(
        crate::visual_effects::WaterEntry {
            position: DVec3::new(8.5, 3., 8.5),
            velocity: DVec3::new(0.1, -0.2, -0.1),
            width: 0.6,
        },
        0,
    );
    assert_eq!(
        fx.particles.len(),
        reference["entry"].as_array().unwrap().len()
    );
    assert_eq!(
        fx.particles
            .iter()
            .filter(|p| p.kind == Kind::Bubble)
            .count(),
        13
    );
    assert!(fx.particles.iter().all(|p| p.position.y == 4.));
    assert!(
        fx.particles
            .iter()
            .filter(|p| p.kind == Kind::Bubble)
            .all(|p| p.sprite == 32)
    );
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for y in 0..9 {
        for x in 0..16 {
            for z in 0..16 {
                terrain.set_remote_block(IVec3::new(x, y, z), 9, 0);
            }
        }
    }
    let p = &mut fx.particles[0];
    p.position = DVec3::new(8.5, 3., 8.5);
    p.previous = p.position;
    p.velocity = DVec3::new(0.1, 0.2, -0.1);
    p.lifetime = 100;
    for sample in reference["bubbles"].as_array().unwrap() {
        p.tick(&terrain);
        for (i, value) in p
            .position
            .to_array()
            .into_iter()
            .chain(p.velocity.to_array())
            .enumerate()
        {
            assert!((value - sample[i + 1].as_f64().unwrap()).abs() < 1e-10);
        }
    }
    p.position.y = 12.;
    p.tick(&terrain);
    assert!(p.age > p.lifetime);
}
#[test]
fn debris_ticks_match_java() {
    use super::*;
    let mut scenario = "";
    let mut terrain = Terrain::empty();
    let mut fx = Ambient::default();
    for line in include_str!("../../../../../data/vanilla-debris.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        if scenario != c[0] {
            scenario = c[0];
            terrain = Terrain::empty();
            terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
            if scenario == "floor" {
                for x in 0..16 {
                    for z in 0..16 {
                        terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
                    }
                }
            }
            fx.clear();
            let pos = IVec3::new(8, 3, 8);
            fx.block_debris(
                crate::targeting::BlockHit {
                    pos,
                    state: (1, 0),
                    face: 1,
                    bounds: crate::shapes::selection(pos, 1, 0).unwrap(),
                    distance: 1.,
                },
                true,
                &terrain,
            );
            let p = &mut fx.particles[0];
            p.position = DVec3::new(8.5, 3., 8.5);
            p.previous = p.position;
            p.velocity = DVec3::new(0.1, 0.2, -0.1);
            p.lifetime = 100;
        }
        let p = &mut fx.particles[0];
        p.tick(&terrain);
        let expected: Vec<f64> = c[2..].iter().map(|n| n.parse().unwrap()).collect();
        for (actual, want) in p
            .position
            .to_array()
            .into_iter()
            .chain(p.velocity.to_array())
            .zip(expected)
        {
            assert!((actual - want).abs() < 1e-10, "{line}: {actual} != {want}");
        }
    }
}
#[test]
fn break_and_hit_fragments_match_beta() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 4, 8);
    let mut fx = Ambient::default();
    let hit = crate::targeting::BlockHit {
        pos,
        face: 5,
        state: (2, 0),
        bounds: crate::shapes::selection(pos, 2, 0).unwrap(),
        distance: 1.,
    };
    fx.block_debris(hit, true, &terrain);
    assert_eq!(fx.particles.len(), 64);
    for (i, p) in fx.particles.iter().enumerate() {
        assert_eq!(p.kind, Kind::Debris);
        // GrassBlockRenderFix: grass breaks into dirt, not grass-side, fragments.
        assert_eq!(p.sprite, 2);
        assert_eq!(p.tint, [0.6; 3]);
        let expected = pos.as_dvec3()
            + DVec3::new(
                (i / 16) as f64 + 0.5,
                ((i / 4) % 4) as f64 + 0.5,
                (i % 4) as f64 + 0.5,
            ) / 4.;
        assert_eq!(p.position, expected);
        assert!((0.5..1.).contains(&p.scale));
        assert!((4..=40).contains(&p.lifetime));
        assert!(p.jitter.iter().all(|v| *v >= 0. && *v < 3.));
    }
    let p = &mut fx.particles[0];
    p.position = DVec3::new(8., 4., 8.);
    p.previous = p.position;
    p.velocity = DVec3::new(0.1, 0.2, 0.3);
    p.tick(&terrain);
    assert!(p.position.abs_diff_eq(DVec3::new(8.1, 4.16, 8.3), 1e-12));
    assert!(
        p.velocity
            .abs_diff_eq(DVec3::new(0.1, 0.16, 0.3) * f64::from(0.98_f32), 1e-12)
    );
    fx.clear();
    fx.block_debris(hit, false, &terrain);
    assert_eq!(fx.particles.len(), 1);
    let p = &fx.particles[0];
    assert!((p.position.x - (9. + f64::from(0.1_f32))).abs() < 1e-12);
    assert!(p.scale >= 0.3 && p.scale <= 0.6);
    assert_eq!(p.sprite, 2);
    let mesh = fx.build(&terrain, DVec3::new(8., 4., 0.), Vec3::Z);
    assert_eq!(mesh.vertices.len(), 4);
    assert!(mesh.vertices.iter().all(|v| v.mode == 19.));
    let min = mesh
        .vertices
        .iter()
        .map(|v| v.uv[0])
        .fold(f32::INFINITY, f32::min);
    let max = mesh
        .vertices
        .iter()
        .map(|v| v.uv[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((max - min - 0.999 / 64.).abs() < 1e-6);
}
#[test]
fn death_burst_matches_beta() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let mut fx = Ambient::default();
    let center = DVec3::new(8., 5., 8.);
    fx.death_burst(
        crate::entities::DeathBurst {
            position: center,
            width: 0.6,
            height: 1.8,
        },
        0,
    );
    assert_eq!(fx.particles.len(), 20);
    for p in &fx.particles {
        assert_eq!(p.kind, Kind::Explode);
        assert!((1. ..=7.).contains(&p.scale));
        assert!(p.tint[0] >= 0.7 && p.tint[0] <= 1.);
        assert!((18..=82).contains(&p.lifetime));
        assert!((p.position.x - center.x).abs() <= 0.6_f32 as f64);
    }
    let p = &mut fx.particles[0];
    p.velocity = DVec3::new(0.01, 0.02, -0.03);
    let before = p.position;
    p.tick(&terrain);
    assert!(
        p.position
            .abs_diff_eq(before + DVec3::new(0.01, 0.024, -0.03), 1e-12)
    );
    assert!(
        p.velocity
            .abs_diff_eq(DVec3::new(0.01, 0.024, -0.03) * f64::from(0.9_f32), 1e-12)
    );
    for _ in 0..85 {
        fx.advance(0.05, &terrain, center);
    }
    assert!(fx.particles.is_empty());
}
use super::*;
use std::sync::Arc;
fn world() -> Terrain {
    let mut t = Terrain::empty();
    let mut c = crate::chunk::Chunk::new();
    Arc::make_mut(&mut c).sky_light.inner.fill(255);
    for (pos, id, meta) in [
        (IVec3::new(8, 64, 8), 50, 1),
        (IVec3::new(9, 64, 8), 76, 5),
        (IVec3::new(10, 64, 8), 90, 0),
    ] {
        Arc::make_mut(&mut c).set_block(pos, id, meta);
    }
    t.chunks.insert((0, 0), c);
    t
}
#[test]
fn emitters_follow_mounting_state() {
    let mut t = world();
    let mut fx = Ambient::default();
    let pos = IVec3::new(8, 64, 8);
    fx.display_tick(&t, pos);
    assert_eq!(fx.particles.len(), 2);
    for p in &fx.particles {
        assert!((p.position - DVec3::new(8.23, 64.92, 8.5)).length() < 1e-12);
    }
    t.set_remote_block(pos, 75, 1);
    fx.display_tick(&t, pos);
    assert_eq!(fx.particles.len(), 2);
    fx.display_tick(&t, IVec3::new(9, 64, 8));
    assert_eq!(fx.particles.last().unwrap().kind, Kind::Dust);
    fx.display_tick(&t, IVec3::new(10, 64, 8));
    assert_eq!(
        fx.particles
            .iter()
            .filter(|p| p.kind == Kind::Portal)
            .count(),
        4
    );
    // Powered wire and repeaters glow red; unpowered wire doesn't.
    let wire = IVec3::new(11, 64, 8);
    t.set_remote_block(wire, 55, 0);
    let before = fx.particles.len();
    fx.display_tick(&t, wire);
    assert_eq!(fx.particles.len(), before);
    t.set_remote_block(wire, 55, 15);
    fx.display_tick(&t, wire);
    let glow = fx.particles.last().unwrap();
    assert_eq!(glow.kind, Kind::Dust);
    assert!(glow.tint[0] > 0.4 && glow.tint[0] > glow.tint[1] && glow.tint[1] > glow.tint[2]);
    t.set_remote_block(wire, 94, 1);
    fx.display_tick(&t, wire);
    let glow = fx.particles.last().unwrap();
    assert_eq!(
        (glow.kind, glow.tint[1], glow.tint[2]),
        (Kind::Dust, 0., 0.)
    );
}
#[test]
fn particles_ignore_frame_rate() {
    let t = world();
    let mut outputs = Vec::new();
    for fps in [30, 60, 144] {
        let mut fx = Ambient::default();
        for _ in 0..fps * 3 {
            fx.advance(1. / f64::from(fps), &t, DVec3::new(9., 64., 8.));
        }
        assert!(!fx.particles.is_empty());
        outputs.push(
            fx.particles
                .iter()
                .map(|p| (p.kind, p.age, p.position))
                .collect::<Vec<_>>(),
        );
        let mesh = fx.build(&t, DVec3::new(9., 64., 8.), Vec3::NEG_Z);
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.mode == 18. && v.position.iter().all(|v| v.is_finite()))
        );
        fx.advance(0.05, &Terrain::empty(), DVec3::ZERO);
        assert!(fx.particles.is_empty());
    }
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[0], outputs[2]);
}
#[test]
fn notes_coloured_by_pitch() {
    let mut fx = Ambient::default();
    fx.spawned(Spawned::Note, DVec3::new(8.5, 65.2, 8.5), DVec3::ZERO, 0);
    let p = &fx.particles[0];
    assert_eq!((p.sprite, p.lifetime), (64, 6));
    assert!(p.velocity.y > 0.19 && p.velocity.y < 0.21);
    // Pitch 0: sin(0), sin(120 degrees), sin(240 degrees) round 0.35.
    let expected = [0.35, 0.35 + 0.65 * 0.866, 0.35 - 0.65 * 0.866];
    for (c, e) in p.tint.iter().zip(expected) {
        assert!((c - e).abs() < 0.01, "{:?}", p.tint);
    }
}

#[test]
fn portal_particles_curve_back() {
    let t = world();
    let mut fx = Ambient::default();
    let start = DVec3::new(8., 64., 8.);
    for _ in 0..MAX_PARTICLES + 1 {
        fx.spawn(Kind::Portal, start, DVec3::X, false, None);
    }
    assert_eq!(fx.particles.len(), MAX_PARTICLES);
    let p = &mut fx.particles[0];
    p.tick(&t);
    assert_eq!(p.position, start + DVec3::X + DVec3::Y);
    p.age = p.lifetime;
    p.tick(&t);
    assert_eq!(p.position, start);
    fx.clear();
    assert!(fx.particles.is_empty());
}

fn leaf(position: DVec3) -> ModParticle {
    ModParticle {
        position,
        velocity: DVec3::new(0.05, -0.049, 0.),
        tile: 200,
        size: 2.,
        lifetime: 300,
        gravity: 0.001,
        drag: 0.98,
        fade: 20,
        tint: [0.5, 1., 0.25],
        flip: true,
        collide: true,
    }
}

#[test]
fn a_mods_particle_sinks_lands_and_fades() {
    let mut t = world();
    // A floor to land on.
    for x in 0..16 {
        for z in 0..16 {
            t.set_remote_block(IVec3::new(x, 60, z), 1, 0);
        }
    }
    let mut fx = Ambient::default();
    let viewer = DVec3::new(4., 66., 8.);
    // The first turn in a dimension starts it with no particles.
    fx.advance(0., &t, viewer);
    assert!(fx.spawn_mod(leaf(DVec3::new(4., 70., 8.))));
    // LeafParticle: with this gravity and drag the fall stays at a twentieth of a block.
    for tick in 1..=20 {
        fx.advance(0.05, &t, viewer);
        let p = &fx.mod_particles[0];
        assert_eq!(p.age, tick);
        assert!((p.spec.position.y - (70. - 0.05 * f64::from(tick))).abs() < 1e-9);
    }
    // It drifts less and less, and comes to rest on the floor: 0.1 is half its height.
    for _ in 0..200 {
        fx.advance(0.05, &t, viewer);
    }
    let p = &fx.mod_particles[0];
    assert!(
        (p.spec.position.y - 61.1).abs() < 1e-9,
        "{}",
        p.spec.position.y
    );
    assert!(p.spec.position.x > 4.5 && p.spec.position.x < 7.);
    assert!(p.spec.velocity.x.abs() < 1e-6);
    // One quad from the terrain atlas, tinted and mirrored. The mods' particles come
    // first in the mesh; the torches' own follow.
    let quad = |fx: &Ambient| {
        let mut mesh = fx.build(&t, viewer, Vec3::NEG_Z);
        mesh.vertices.truncate(4);
        mesh
    };
    let mesh = quad(&fx);
    assert_eq!(mesh.vertices.len(), 4);
    assert!(mesh.vertices.iter().all(|v| v.mode == 19.));
    let (u, v) = (200 % 16, 200 / 16);
    for vertex in &mesh.vertices {
        assert!(vertex.uv[0] >= u as f32 / 16. && vertex.uv[0] <= (u + 1) as f32 / 16.);
        let rows = crate::assets::ATLAS_ROWS as f32;
        assert!(vertex.uv[1] >= v as f32 / rows && vertex.uv[1] <= (v + 1) as f32 / rows);
        assert!((vertex.tint[2] / vertex.tint[1] - 0.25).abs() < 1e-6);
    }
    let width = |mesh: &Mesh| {
        (glam::Vec3::from_array(mesh.vertices[0].position)
            - glam::Vec3::from_array(mesh.vertices[1].position))
        .length()
    };
    assert!((width(&mesh) - 0.4).abs() < 1e-5);
    // Over its last second it shrinks away, and then it is gone.
    for _ in 0..70 {
        fx.advance(0.05, &t, viewer);
    }
    assert_eq!(fx.mod_particles[0].age, 290);
    assert!((width(&quad(&fx)) - 0.2).abs() < 1e-5);
    for _ in 0..10 {
        fx.advance(0.05, &t, viewer);
    }
    assert!(fx.mod_particles.is_empty());
}

#[test]
fn the_mods_share_a_thousand_particles() {
    let mut fx = Ambient::default();
    for _ in 0..MAX_MOD_PARTICLES {
        assert!(fx.spawn_mod(leaf(DVec3::new(4., 70., 8.))));
    }
    assert!(!fx.spawn_mod(leaf(DVec3::new(4., 70., 8.))));
    fx.clear();
    assert!(fx.spawn_mod(leaf(DVec3::new(4., 70., 8.))));
}

#[test]
fn display_ticks_of_watched_blocks_are_kept_for_the_mods() {
    let t = world();
    let mut fx = Ambient::default();
    let torch = IVec3::new(8, 64, 8);
    fx.display_tick(&t, torch);
    assert!(fx.take_display_hits().is_empty());
    let mut watched = Box::new([false; 256]);
    watched[50] = true;
    fx.watch_blocks(Some(watched));
    fx.display_tick(&t, torch);
    fx.display_tick(&t, IVec3::new(9, 64, 8));
    fx.display_tick(&t, IVec3::new(0, 0, 0));
    assert_eq!(fx.take_display_hits(), [(torch, 50, 1)]);
    assert!(fx.take_display_hits().is_empty());
    for _ in 0..MAX_DISPLAY_HITS + 10 {
        fx.display_tick(&t, torch);
    }
    assert_eq!(fx.display_hits.len(), MAX_DISPLAY_HITS);
    fx.watch_blocks(None);
    assert!(fx.take_display_hits().is_empty());
}
#[test]
fn late_stands_smoke_and_potions_break_in_their_colour() {
    use super::*;
    use crate::late::{Groups, Opened};
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 64, 8);
    terrain.set_remote_block(pos, crate::late::BREWING_STAND, 0);
    let mut fx = Ambient::default();
    // Where no late world is open the block is a mod's, and does nothing.
    (0..50).for_each(|_| fx.display_tick(&terrain, pos));
    assert_eq!(fx.count(), 0);
    let _late = Opened::new(Groups::all());
    fx.display_tick(&terrain, pos);
    let wisp = &fx.particles[0];
    assert!(wisp.kind == Kind::Smoke && fx.count() == 1);
    let local = wisp.position - pos.as_dvec3();
    assert!((0.7..1.).contains(&local.y) && (0.4..0.6).contains(&local.x));
    fx.clear();
    for (damage, first) in [(16386, 128), (16389, 144)] {
        fx.clear();
        fx.potion_broken(pos, damage, 0);
        let glass = fx.particles.iter().filter(|p| p.kind == Kind::Debris);
        assert!(glass.count() == 8 && fx.count() == 108);
        let color = crate::potions::color(damage);
        let red = (color >> 16) as f32 / 255.;
        for swirl in fx.particles.iter().filter(|p| p.kind == Kind::Spell) {
            assert_eq!(swirl.sprite, first);
            assert!(swirl.tint[0] <= red && swirl.tint[0] >= red * 0.749);
        }
    }
    let mesh = fx.build(&terrain, pos.as_dvec3() - DVec3::Z * 4., Vec3::Z);
    assert_eq!(mesh.vertices.len(), 108 * 4);
    // Too far off to be seen.
    fx.clear();
    fx.viewer = Some(pos.as_dvec3() + DVec3::X * 20.);
    fx.potion_broken(pos, 16386, 0);
    assert_eq!(fx.count(), 0);
}
