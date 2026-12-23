use super::super::{Placement, activates, plan};
use super::*;
use crate::{block, chunk::Chunk, inventory::ItemStack, late};
use glam::DVec3;

const AT: IVec3 = IVec3::new(8, 64, 8);

fn world(blocks: &[(IVec3, u8, u8)]) -> Terrain {
    let mut terrain = Terrain::empty();
    for key in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        terrain.chunks.insert(key, Chunk::new());
    }
    for &(pos, id, meta) in blocks {
        terrain.set_remote_block(pos, id, meta);
    }
    terrain
}

/// What a click on `face` of the block at `AT` puts down, by a player looking `yaw`.
fn put(t: &Terrain, item: u16, damage: u16, face: u8, yaw: f32) -> Option<(IVec3, u8, u8)> {
    let hit = BlockHit {
        pos: AT,
        face,
        state: t.block_state(AT),
        bounds: Default::default(),
        distance: 1.,
    };
    let stack = ItemStack {
        id: item,
        count: 1,
        damage,
        enchants: Default::default(),
    };
    let Placement { blocks } = plan(t, hit, stack, DVec3::new(2., 64., 2.), yaw)?;
    assert_eq!(blocks.len(), 1);
    Some(blocks[0])
}

#[test]
fn late_blocks_face_as_the_player_looks() {
    let _late = late::Opened::new(late::Groups::all());
    let t = world(&[(AT, block::STONE, 0)]);
    let up = AT + IVec3::Y;
    // Looking south, west, north and east.
    for (quarter, yaw) in [0., 90., 180., 270.].into_iter().enumerate() {
        for id in [BRICK_STAIR, STONE_BRICK_STAIR, NETHER_BRICK_STAIR] {
            let meta = [2, 1, 3, 0][quarter];
            assert_eq!(put(&t, id.into(), 0, 1, yaw), Some((up, id, meta)));
        }
        let gate = Some((up, FENCE_GATE, quarter as u8));
        assert_eq!(put(&t, FENCE_GATE.into(), 0, 1, yaw), gate);
        let frame = Some((up, END_PORTAL_FRAME, (quarter as u8 + 2) & 3));
        assert_eq!(put(&t, END_PORTAL_FRAME.into(), 0, 1, yaw), frame);
    }
    assert_eq!(
        put(&t, STONE_BRICK.into(), 2, 1, 0.),
        Some((up, STONE_BRICK, 2))
    );
    assert_eq!(put(&t, CAULDRON_ITEM, 0, 1, 0.), Some((up, CAULDRON, 0)));
    assert_eq!(
        put(&t, BREWING_STAND_ITEM, 0, 1, 0.),
        Some((up, BREWING_STAND, 0))
    );
}

#[test]
fn late_vines_go_on_walls_and_give_way() {
    let _late = late::Opened::new(late::Groups::all());
    let vine = u16::from(VINE);
    let t = world(&[(AT, block::STONE, 0)]);
    for (face, side, meta) in [
        (2, IVec3::NEG_Z, 1),
        (3, IVec3::Z, 4),
        (4, IVec3::NEG_X, 8),
        (5, IVec3::X, 2),
    ] {
        assert_eq!(put(&t, vine, 0, face, 0.), Some((AT + side, VINE, meta)));
    }
    assert_eq!(put(&t, vine, 0, 0, 0.), None);
    assert_eq!(put(&t, vine, 0, 1, 0.), None);
    // Under a ceiling it hangs from that.
    let t = world(&[(AT, block::STONE, 0), (AT + IVec3::Y * 2, block::STONE, 0)]);
    assert_eq!(put(&t, vine, 0, 1, 0.), Some((AT + IVec3::Y, VINE, 0)));
    // A slab holds none, and what is put against a vine takes its place.
    assert_eq!(put(&world(&[(AT, block::SLAB, 0)]), vine, 0, 2, 0.), None);
    let t = world(&[(AT, VINE, 1), (AT + IVec3::Z, block::STONE, 0)]);
    assert_eq!(put(&t, 1, 0, 2, 0.), Some((AT, block::STONE, 0)));
}

#[test]
fn late_blocks_ask_for_what_they_stand_on() {
    let _late = late::Opened::new(late::Groups::all());
    let stone = world(&[(AT, block::STONE, 0)]);
    // A gate needs something solid under it; Release 1.0's fence nothing.
    assert_eq!(put(&stone, FENCE_GATE.into(), 0, 2, 0.), None);
    assert!(put(&stone, NETHER_FENCE.into(), 0, 2, 0.).is_some());
    // Seeds, on their own soil and from above.
    let farm = world(&[(AT, block::FARMLAND, 7)]);
    let sand = world(&[(AT, block::SOULSAND, 0)]);
    let up = AT + IVec3::Y;
    assert_eq!(put(&farm, MELON_SEEDS, 0, 1, 0.), Some((up, MELON_STEM, 0)));
    assert_eq!(
        put(&farm, PUMPKIN_SEEDS, 0, 1, 0.),
        Some((up, PUMPKIN_STEM, 0))
    );
    assert_eq!(put(&farm, NETHER_WART_ITEM, 0, 1, 0.), None);
    assert_eq!(
        put(&sand, NETHER_WART_ITEM, 0, 1, 0.),
        Some((up, NETHER_WART, 0))
    );
    assert_eq!(put(&farm, MELON_SEEDS, 0, 2, 0.), None);
    assert_eq!(put(&stone, MELON_SEEDS, 0, 1, 0.), None);
    // A lily pad only by its own ray, onto water.
    assert_eq!(put(&stone, LILY_PAD.into(), 0, 1, 0.), None);
    // A torch stands on the new fence as on the old.
    let fence = world(&[(AT, NETHER_FENCE, 0)]);
    assert_eq!(put(&fence, 50, 0, 1, 0.), Some((up, block::TORCH, 5)));
}

#[test]
fn late_slabs_keep_their_kind_and_only_there() {
    let t = world(&[(AT, block::STONE, 0)]);
    let up = AT + IVec3::Y;
    let opened = late::Opened::new(late::Groups::all());
    for kind in [4, 5] {
        let slab = Some((up, block::SLAB, kind as u8));
        assert_eq!(put(&t, 44, kind, 1, 0.), slab);
    }
    assert!(activates((FENCE_GATE, 0)) && activates((CAULDRON, 0)));
    drop(opened);
    let _held = crate::content::Installing::new(Default::default());
    assert_eq!(put(&t, 44, 5, 1, 0.), Some((up, block::SLAB, 1)));
    assert!(!activates((FENCE_GATE, 0)));
}
