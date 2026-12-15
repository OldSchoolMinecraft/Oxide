use super::*;
use crate::{
    decoration::tests::{Area, with_stack},
    generation::Generator,
};
use std::sync::Arc;

/// 3x3 empty chunks around the origin chunk with a stone floor at y 63.
pub(crate) fn floor(area: &mut Area) {
    for x in -1..=1 {
        for z in -1..=1 {
            let chunk = Arc::make_mut(area.chunks.entry((x, z)).or_insert_with(Chunk::new));
            for i in 0..16 {
                for k in 0..16 {
                    chunk.set_block(IVec3::new(i, 63, k), block::STONE, 0);
                }
            }
        }
    }
}
/// Advances world time one tick at a time, running due ticks as World.tick does.
pub(crate) fn run(area: &mut Area, ticks: i64) {
    let mut random = JavaRandom::new(7);
    for _ in 0..ticks {
        area.time += 1;
        let mut blocks = Blocks::new(area, JavaRandom::new(0), random);
        blocks.run_ticks();
        random = blocks.world_random;
    }
}

#[test]
fn broken_wall_releases_water() {
    with_stack(|| {
        let generator = Generator::new(1);
        let mut area = Area::new(&generator);
        floor(&mut area);
        let source = IVec3::new(8, 64, 8);
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
        for side in SIDES {
            w.set(source + side, block::STONE);
        }
        w.set(source, block::WATER_STILL);
        w.set_notify(source + IVec3::X, block::AIR);
        assert_eq!(w.id(source), block::WATER_MOVING, "the source wakes up");
        assert_eq!(w.id(source + IVec3::X), block::AIR, "nothing flows at once");
        run(&mut area, 4);
        assert_eq!(area.block(source + IVec3::X), (block::AIR, 0));
        run(&mut area, 200);
        for d in 1..=8 {
            let (id, meta) = area.block(source + IVec3::X * d);
            if d < 8 {
                assert!(water(id) && meta == d as u8, "{d} along: {id} {meta}");
            } else {
                assert_eq!(id, block::AIR, "{d} along");
            }
        }
        assert_eq!(area.block(source), (block::WATER_STILL, 0));
        assert!(area.ticks().due.is_empty(), "the water settled");
    });
}

#[test]
fn sand_falls_after_its_tick_delay() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let top = IVec3::new(4, 70, 4);
    Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0)).set_notify(top, block::SAND);
    run(&mut area, 2);
    assert_eq!(area.block(top).0, block::SAND);
    run(&mut area, 1);
    assert_eq!(area.block(top).0, block::AIR);
    assert_eq!(area.block(IVec3::new(4, 64, 4)).0, block::SAND);
}

#[test]
fn attached_blocks_go_with_their_support() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let wall = IVec3::new(2, 64, 2);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
    w.set(wall, block::STONE);
    w.set_with_meta(wall + IVec3::X, block::TORCH, 1);
    w.set_with_meta(wall + IVec3::NEG_X, block::TORCH, 5);
    w.set_with_meta(wall + IVec3::Z, block::LADDER, 3);
    w.set_notify(wall, block::AIR);
    assert_eq!(w.id(wall + IVec3::X), block::AIR, "wall torch");
    assert_eq!(w.id(wall + IVec3::Z), block::AIR, "ladder");
    assert_eq!(w.id(wall + IVec3::NEG_X), block::TORCH, "floor torch stays");
    w.set_notify(wall - IVec3::X - IVec3::Y, block::AIR);
    assert_eq!(
        w.id(wall + IVec3::NEG_X),
        block::AIR,
        "floor torch without floor"
    );
}

#[test]
fn slab_bed_and_torch_rules() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
    let slab = IVec3::new(2, 64, 2);
    w.set_with_meta_notify(slab, block::SLAB, 1);
    w.set_with_meta_notify(slab + IVec3::Y, block::SLAB, 1);
    assert_eq!((w.id(slab), w.meta(slab)), (block::DOUBLE_SLAB, 1));
    assert_eq!(w.id(slab + IVec3::Y), block::AIR);
    w.set_with_meta_notify(slab + IVec3::Y, block::SLAB, 0);
    assert_eq!(w.id(slab + IVec3::Y), block::SLAB, "not on a double slab");

    // Foot facing +Z (metadata 0), head one block toward +Z (metadata 8).
    let foot = IVec3::new(6, 64, 6);
    w.set_with_meta(foot, block::BED, 0);
    w.set_with_meta(foot + IVec3::Z, block::BED, 8);
    w.set_notify(foot + IVec3::Z, block::AIR);
    assert_eq!(w.id(foot), block::AIR, "the foot goes with the head");

    let glow = IVec3::new(10, 64, 10);
    let leaves = IVec3::new(10, 64, 13);
    w.set(glow, block::GLOWSTONE);
    w.set(leaves, block::LEAVES);
    w.set_with_meta(glow + IVec3::X, block::TORCH, 1);
    w.set_with_meta(leaves + IVec3::X, block::TORCH, 1);
    w.set_notify(glow + IVec3::X + IVec3::Y, block::STONE);
    w.set_notify(leaves + IVec3::X + IVec3::Y, block::STONE);
    assert_eq!(
        w.id(glow + IVec3::X),
        block::TORCH,
        "glowstone is a full rock cube"
    );
    assert_eq!(
        w.id(leaves + IVec3::X),
        block::AIR,
        "leaves are translucent"
    );
}

#[test]
fn blocks_drop_what_beta_drops() {
    let generator = Generator::new(0);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let p = IVec3::new(4, 70, 4);
    let mut drops = |id: u8, meta: u8, seed: i64| {
        area.drops.clear();
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(seed));
        w.drop_as_item(p, id, meta);
        for (at, _) in &area.drops {
            let inside = *at - p.as_dvec3();
            assert!(
                inside.cmpge(DVec3::splat(0.15)).all() && inside.cmple(DVec3::splat(0.85)).all()
            );
        }
        area.drops
            .iter()
            .map(|&(_, s)| (s.id, s.count, s.damage))
            .collect::<Vec<_>>()
    };
    assert_eq!(drops(block::STONE, 0, 1), [(4, 1, 0)]);
    assert_eq!(drops(block::GRASS, 0, 1), [(3, 1, 0)]);
    assert_eq!(drops(block::DOUBLE_SLAB, 3, 1), [(44, 1, 3), (44, 1, 3)]);
    assert_eq!(drops(block::LOG, 2, 1), [(17, 1, 2)]);
    assert_eq!(drops(block::WOOD_DOOR, 8, 1), []);
    assert_eq!(drops(block::WOOD_DOOR, 0, 1), [(324, 1, 0)]);
    assert_eq!(drops(block::GLASS, 0, 1), []);
    assert_eq!(drops(block::SNOW_BLOCK, 0, 1), [(332, 1, 0); 4]);
    let lapis = drops(block::LAPIS_ORE, 0, 1);
    assert!((4..=8).contains(&lapis.len()) && lapis.iter().all(|&d| d == (351, 1, 4)));
    // Leaves give a sapling one time in 20; ripe wheat gives wheat and up to three seeds,
    // and unripe wheat only the seeds.
    let (mut saplings, mut seeds) = (0, 0);
    for seed in 0..400 {
        saplings += drops(block::LEAVES, 2, seed).len();
        let ripe = drops(block::WHEAT, 7, seed);
        assert_eq!(ripe[0], (296, 1, 0));
        assert!(ripe[1..].iter().all(|&d| d == (295, 1, 0)) && ripe.len() <= 4);
        seeds += ripe.len() - 1;
        assert!(
            drops(block::WHEAT, 0, seed)
                .iter()
                .all(|&d| d == (295, 1, 0))
        );
    }
    assert!((8..40).contains(&saplings), "{saplings}");
    assert!(seeds > 600, "{seeds}");
    // A wall torch that loses its wall drops itself.
    area.drops.clear();
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
    w.set_notify(p, block::STONE);
    w.set_with_meta_notify(p + IVec3::X, block::TORCH, 1);
    w.set_notify(p, block::AIR);
    assert_eq!(area.drops.len(), 1);
    assert_eq!(area.drops[0].1.id, u16::from(block::TORCH));
}

#[test]
fn doors_levers_buttons_and_repeaters() {
    let generator = Generator::new(0);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let door = IVec3::new(4, 64, 4);
    let wall = IVec3::new(8, 64, 8);
    {
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
        w.set_with_meta(door, block::WOOD_DOOR, 0);
        w.set_with_meta(door + IVec3::Y, block::WOOD_DOOR, 8);
        // Using the upper half opens both.
        w.use_block(door + IVec3::Y);
        assert_eq!((w.meta(door), w.meta(door + IVec3::Y)), (4, 12));
        w.use_block(door);
        assert_eq!((w.meta(door), w.meta(door + IVec3::Y)), (0, 8));
        w.set_notify(wall, block::STONE);
        w.set_with_meta_notify(wall + IVec3::X, block::LEVER, 1);
        w.use_block(wall + IVec3::X);
        assert_eq!(w.meta(wall + IVec3::X), 9);
        w.use_block(wall + IVec3::X);
        assert_eq!(w.meta(wall + IVec3::X), 1);
        w.set_with_meta_notify(wall + IVec3::X, block::BUTTON, 1);
        w.use_block(wall + IVec3::X);
        assert_eq!(w.meta(wall + IVec3::X), 9);
        let repeater = IVec3::new(2, 64, 10);
        w.set_with_meta_notify(repeater, block::REPEATER, 1);
        let delays: Vec<u8> = (0..4)
            .map(|_| {
                w.use_block(repeater);
                w.meta(repeater)
            })
            .collect();
        assert_eq!(delays, [5, 9, 13, 1]);
    }
    // The button stays in for 20 ticks.
    run(&mut area, 19);
    assert_eq!(area.block(wall + IVec3::X), (block::BUTTON, 9));
    run(&mut area, 1);
    assert_eq!(area.block(wall + IVec3::X), (block::BUTTON, 1));
}

#[test]
fn block_queued_once_per_tick() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let p = IVec3::new(4, 70, 4);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
    w.set(p, block::SAND);
    w.schedule(p, block::SAND);
    w.schedule(p, block::GRAVEL);
    assert_eq!(area.ticks().due.len(), 2);
    assert_eq!(area.ticks().pending.len(), 1);
    run(&mut area, 3);
    // Landing schedules one fresh check at the new position.
    let landed = IVec3::new(4, 64, 4);
    assert_eq!(area.block(landed).0, block::SAND);
    assert_eq!(area.ticks().pending[&(0, 0)].len(), 1);
    assert!(area.ticks().pending[&(0, 0)].contains(&(landed, block::SAND)));
    run(&mut area, 3);
    assert!(area.ticks().pending.is_empty());
}
