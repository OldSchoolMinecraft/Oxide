use super::*;
use crate::{chunk::Chunk, late, terrain::Terrain};

fn world(blocks: &[(IVec3, u8, u8)]) -> Terrain {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    for &(pos, id, meta) in blocks {
        terrain.set_remote_block(pos, id, meta);
    }
    terrain
}

const AT: IVec3 = IVec3::new(8, 64, 8);

/// A block's boxes in its own space, the least corner and the greatest in sixteenths.
fn boxes(terrain: &Terrain) -> Vec<[f64; 6]> {
    (terrain.collision(AT))
        .map(|bb| {
            let (a, b) = (bb.min - AT.as_dvec3(), bb.max - AT.as_dvec3());
            [a.x, a.y, a.z, b.x, b.y, b.z].map(|v| v * 16.)
        })
        .collect()
}

fn pointed(terrain: &Terrain) -> [f64; 6] {
    let bb = terrain.selection(AT).expect("pointed at");
    let (a, b) = (bb.min - AT.as_dvec3(), bb.max - AT.as_dvec3());
    [a.x, a.y, a.z, b.x, b.y, b.z].map(|v| v * 16.)
}

#[test]
fn late_gate_stops_until_it_is_open() {
    let _late = late::Opened::new(late::Groups::all());
    for facing in 0..4 {
        let shut = world(&[(AT, FENCE_GATE, facing)]);
        assert_eq!(boxes(&shut), [[0., 0., 0., 16., 24., 16.]]);
        let open = world(&[(AT, FENCE_GATE, facing | 4)]);
        assert!(boxes(&open).is_empty());
        assert_eq!(pointed(&open), [0., 0., 0., 16., 16., 16.]);
    }
}

#[test]
fn late_panes_and_fences_reach_what_they_join() {
    let _late = late::Opened::new(late::Groups::all());
    // Alone a pane is a cross, and a fence a post.
    let alone = world(&[(AT, GLASS_PANE, 0)]);
    assert_eq!(
        boxes(&alone),
        [[0., 0., 7., 16., 16., 9.], [7., 0., 0., 9., 16., 16.]]
    );
    assert_eq!(pointed(&alone), [0., 0., 0., 16., 16., 16.]);
    let post = world(&[(AT, NETHER_FENCE, 0)]);
    assert_eq!(boxes(&post), [[6., 0., 6., 10., 24., 10.]]);
    assert_eq!(pointed(&post), [6., 0., 6., 10., 16., 10.]);
    // Toward stone in the east alone: half a sheet, and an arm.
    let beside = world(&[(AT, IRON_BARS, 0), (AT + IVec3::X, block::STONE, 0)]);
    assert_eq!(boxes(&beside), [[8., 0., 7., 16., 16., 9.]]);
    assert_eq!(pointed(&beside), [7., 0., 7., 16., 16., 9.]);
    let beside = world(&[(AT, NETHER_FENCE, 0), (AT + IVec3::X, block::STONE, 0)]);
    assert_eq!(boxes(&beside), [[6., 0., 6., 16., 24., 10.]]);
    // A fence joins a gate and no pumpkin, no melon, no fence of wood and no glass; a pane
    // joins glass and leaves, and no bars.
    for (id, other, joined) in [
        (NETHER_FENCE, FENCE_GATE, true),
        (NETHER_FENCE, STONE_BRICK, true),
        (NETHER_FENCE, block::PUMPKIN, false),
        (NETHER_FENCE, MELON_BLOCK, false),
        (NETHER_FENCE, block::FENCE, false),
        (NETHER_FENCE, block::GLASS, false),
        (GLASS_PANE, block::GLASS, true),
        (GLASS_PANE, block::LEAVES, true),
        (GLASS_PANE, IRON_BARS, false),
        (GLASS_PANE, BRICK_STAIR, false),
    ] {
        let t = world(&[(AT, id, 0), (AT + IVec3::Z, other, 0)]);
        assert_eq!(joins(&t, AT, id).south, joined, "{id} beside {other}");
    }
}

#[test]
fn late_stairs_have_the_boxes_of_betas() {
    let _late = late::Opened::new(late::Groups::all());
    for id in [BRICK_STAIR, STONE_BRICK_STAIR, NETHER_BRICK_STAIR] {
        for meta in 0..4 {
            assert_eq!(
                boxes(&world(&[(AT, id, meta)])),
                boxes(&world(&[(AT, block::WOOD_STAIR, meta)]))
            );
        }
    }
}

#[test]
fn late_small_blocks_have_their_own_sizes() {
    let _late = late::Opened::new(late::Groups::all());
    let of = |id, meta| world(&[(AT, id, meta)]);
    assert_eq!(boxes(&of(LILY_PAD, 0)), [[0., 0., 0., 16., 0.25, 16.]]);
    assert_eq!(
        boxes(&of(ENCHANTMENT_TABLE, 0)),
        [[0., 0., 0., 16., 12., 16.]]
    );
    assert_eq!(boxes(&of(CAULDRON, 0)).len(), 5);
    assert_eq!(boxes(&of(BREWING_STAND, 0)).len(), 2);
    assert_eq!(boxes(&of(END_PORTAL_FRAME, 1)).len(), 1);
    assert_eq!(
        boxes(&of(END_PORTAL_FRAME, 5))[1],
        [5., 13., 5., 11., 16., 11.]
    );
    for id in [VINE, PUMPKIN_STEM, MELON_STEM, NETHER_WART, END_PORTAL] {
        assert!(boxes(&of(id, 1)).is_empty(), "{id}");
    }
    assert_eq!(pointed(&of(MELON_STEM, 0)), [6., 0., 6., 10., 2., 10.]);
    assert_eq!(pointed(&of(MELON_STEM, 7)), [6., 0., 6., 10., 16., 10.]);
    // A vine by its walls: south 1, west 2, north 4, east 8; two sides make one box.
    assert_eq!(pointed(&of(VINE, 1)), [0., 0., 15., 16., 16., 16.]);
    assert_eq!(pointed(&of(VINE, 2)), [0., 0., 0., 1., 16., 16.]);
    assert_eq!(pointed(&of(VINE, 4)), [0., 0., 0., 16., 16., 1.]);
    assert_eq!(pointed(&of(VINE, 8)), [15., 0., 0., 16., 16., 16.]);
    assert_eq!(pointed(&of(VINE, 3)), [0., 0., 0., 16., 16., 16.]);
    assert_eq!(pointed(&of(VINE, 0)), [0., 15., 0., 16., 16., 16.]);
}

/// With no such world open these ids are no blocks at all, and a mod's keep the mod's shape.
#[test]
fn late_shapes_leave_other_worlds_and_mods_alone() {
    use crate::content::{BlockKind, Content, Installing};
    let mut mods = Content::default();
    mods.blocks.insert(FENCE_GATE, BlockKind::default());
    let _held = Installing::new(mods);
    let t = world(&[(AT, FENCE_GATE, 4), (AT + IVec3::X, block::FENCE, 0)]);
    assert_eq!(boxes(&t), [[0., 0., 0., 16., 16., 16.]]);
    assert!(!joining(GLASS_PANE) && !late::one(FENCE_GATE) && !late::stair(BRICK_STAIR));
    assert_eq!(
        crate::special_blocks::variant(&t, AT + IVec3::X, block::FENCE),
        0
    );
    let none = world(&[(AT, GLASS_PANE, 0)]);
    assert!(none.selection(AT).is_none());
}

#[test]
fn late_vines_hang_on_whole_solid_blocks() {
    let _late = late::Opened::new(late::Groups::all());
    for (id, holds) in [
        (block::STONE, true),
        (block::GLASS, true),
        (block::LEAVES, true),
        (STONE_BRICK, true),
        (END_PORTAL_FRAME, true),
        (block::AIR, false),
        (block::SLAB, false),
        (block::FENCE, false),
        (VINE, false),
        (GLASS_PANE, false),
        (BRICK_STAIR, false),
    ] {
        assert_eq!(holds_vines(id), holds, "{id}");
    }
}
