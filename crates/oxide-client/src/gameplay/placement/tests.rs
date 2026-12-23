use super::*;
use crate::chunk::Chunk;
#[test]
fn fills_gap_through_diagonal_edges() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    let cell = IVec3::new(8, 64, 8);
    for offset in [IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
        terrain.set_remote_block(cell + offset, STONE, 0);
    }
    for (x, z) in [(7., 7.), (10., 7.), (7., 10.), (10., 10.), (8.5, 8.5)] {
        let eye = DVec3::new(x, 67., z);
        let aim = DVec3::new(8.5, 64., 8.5);
        let Some(crate::targeting::Target::Block(hit)) =
            crate::targeting::pick(&terrain, None, eye, aim - eye, std::time::Instant::now())
        else {
            panic!("gap not targeted from {eye}");
        };
        assert_eq!(hit.pos, cell - IVec3::Y, "from {eye}: {hit:?}");
        assert_eq!(hit.face, 1);
        let plan = plan(
            &terrain,
            hit,
            ItemStack {
                id: STONE as u16,
                count: 64,
                damage: 0,
                enchants: Default::default(),
            },
            eye - DVec3::Y * 1.62,
            0.,
        )
        .unwrap();
        assert_eq!(plan.blocks, vec![(cell, STONE, 0)]);
    }
}
#[test]
fn enclosed_cell_fills_from_any_angle() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    let cell = IVec3::new(8, 64, 8);
    for face in 0..6 {
        terrain.set_remote_block(cell + delta(face), STONE, 0);
    }
    for axis in [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ] {
        for skew in [-0.3, 0., 0.3] {
            let direction = (axis + DVec3::new(skew, skew * 0.5, -skew * 0.25)).normalize();
            let target = crate::targeting::pick(
                &terrain,
                None,
                cell.as_dvec3() + DVec3::splat(0.5),
                direction,
                std::time::Instant::now(),
            );
            let Some(crate::targeting::Target::Block(hit)) = target else {
                panic!("missing face {direction}");
            };
            let placed = plan(
                &terrain,
                hit,
                ItemStack {
                    id: STONE as u16,
                    count: 64,
                    damage: 0,
                    enchants: Default::default(),
                },
                DVec3::new(3., 64., 3.),
                0.,
            )
            .unwrap();
            assert_eq!(
                placed.blocks,
                vec![(cell, STONE, 0)],
                "{direction}: {hit:?}"
            );
        }
    }
}
#[test]
fn swing_needs_successful_use() {
    let terrain = Terrain::empty();
    let hit = BlockHit {
        pos: IVec3::ZERO,
        face: 1,
        state: (STONE, 0),
        bounds: crate::geometry::BoundingBox::CUBE,
        distance: 1.,
    };
    let tool = ItemStack {
        id: 278,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    assert!(!item_use_swings(&terrain, hit, None));
    assert!(!item_use_swings(&terrain, hit, Some(tool)));
    assert!(item_use_swings(
        &terrain,
        hit,
        Some(ItemStack { id: 259, ..tool })
    ));
    assert!(!activates((JUKEBOX, 0)));
    assert!(activates((JUKEBOX, 1)));
    for id in [CHEST, LEVER, WOOD_DOOR, IRON_DOOR, CRAFTING_TABLE] {
        assert!(activates((id, 0)));
    }
}
#[test]
fn entities_but_not_items_block_placement() {
    use crate::entities::{Entities, Kind, Update};
    let now = std::time::Instant::now();
    let cell = IVec3::new(8, 64, 8);
    let plan = Placement {
        blocks: vec![(cell, STONE, 0)],
    };
    let torch = Placement {
        blocks: vec![(cell, TORCH, 5)],
    };
    let mut entities = Entities::default();
    let spawn = |id, kind| Update::Spawn {
        id,
        kind,
        position: DVec3::new(8.5, 64., 8.5),
        yaw: 0.,
        pitch: 0.,
        metadata: Default::default(),
    };
    let item = Kind::Item {
        id: 1,
        count: 1,
        damage: 0,
    };
    entities.apply(spawn(1, item), now).unwrap();
    assert!(entities_clear(&plan, &entities, now));
    assert!(entities_clear(&torch, &entities, now));
    entities.apply(spawn(2, Kind::Mob(90)), now).unwrap();
    assert!(!entities_clear(&plan, &entities, now));
    entities.own_id = Some(2);
    assert!(
        entities_clear(&plan, &entities, now),
        "own body is checked by plan"
    );
}
#[test]
fn support_facing_and_collision() {
    let mut t = Terrain::empty();
    for x in -1..=1 {
        for z in -1..=1 {
            t.chunks.insert((x, z), Chunk::new());
        }
    }
    let p = IVec3::new(8, 0, 8);
    t.set_remote_block(p, STONE, 0);
    let h = BlockHit {
        pos: p,
        face: 1,
        state: (STONE, 0),
        bounds: crate::geometry::BoundingBox::CUBE,
        distance: 1.,
    };
    let feet = DVec3::new(5., 1., 5.);
    let s = ItemStack {
        id: WOOD_STAIR as u16,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    assert_eq!(plan(&t, h, s, feet, 0.).unwrap().blocks[0].2, 2);
    assert!(plan(&t, h, s, DVec3::new(8.5, 1., 8.5), 0.).is_none());
    assert!(plan(&t, h, ItemStack { id: 355, ..s }, feet, 0.).is_none());
    assert!(plan(&t, h, ItemStack { id: 324, ..s }, feet, 0.).is_some());
}

#[test]
fn pumpkin_piston_and_dust_rules() {
    let mut t = Terrain::empty();
    t.chunks.insert((0, 0), Chunk::new());
    let ground = IVec3::new(8, 63, 8);
    t.set_remote_block(ground, STONE, 0);
    let hit = |pos, state| BlockHit {
        pos,
        face: 1,
        state,
        bounds: crate::geometry::BoundingBox::CUBE,
        distance: 1.,
    };
    let feet = DVec3::new(8.5, 64., 5.5);
    let stack = |id: u16| ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    // BlockPumpkin.onBlockPlacedBy: looking south (yaw 0), the face is on the north side.
    let placed = plan(
        &t,
        hit(ground, (STONE, 0)),
        stack(u16::from(PUMPKIN)),
        feet,
        0.,
    )
    .unwrap();
    assert_eq!(placed.blocks, vec![(ground + IVec3::Y, PUMPKIN, 2)]);
    // BlockPistonBase.func_31039_c: overhead but three blocks off, it faces as the player does.
    let high = IVec3::new(8, 70, 12);
    t.set_remote_block(high, STONE, 0);
    let placed = plan(
        &t,
        hit(high, (STONE, 0)),
        stack(u16::from(PISTON)),
        DVec3::new(8.5, 64., 8.5),
        0.,
    )
    .unwrap();
    assert_eq!(placed.blocks, vec![(high + IVec3::Y, PISTON, 2)]);
    // ItemRedstone: not into water, though a block goes there.
    t.set_remote_block(ground + IVec3::Y, WATER_STILL, 0);
    assert!(plan(&t, hit(ground, (STONE, 0)), stack(331), feet, 0.).is_none());
    assert!(
        plan(
            &t,
            hit(ground, (STONE, 0)),
            stack(u16::from(STONE)),
            feet,
            0.
        )
        .is_some()
    );
}
