use super::*;

#[test]
fn middle_button_picks_what_a_block_is_placed_as() {
    let picked = |id, meta| picked_item(id, meta).map(|s| (s.id, s.damage));
    // Most blocks are their own item.
    assert_eq!(picked(block::STONE, 0), Some((1, 0)));
    assert_eq!(picked(block::CHEST, 3), Some((54, 0)));
    // A kind kept in the metadata comes with it, less the bits that are not the kind.
    assert_eq!(picked(35, 14), Some((35, 14)));
    assert_eq!(picked(17, 2 | 8), Some((17, 2)));
    assert_eq!(picked(18, 1 | 4), Some((18, 1)));
    assert_eq!(picked(44, 3), Some((44, 3)));
    assert_eq!(picked(43, 2), Some((44, 2)));
    // What is placed as something else: a bed, a door, a sign, wire, a repeater, crops.
    assert_eq!(picked(block::BED, 9), Some((355, 0)));
    assert_eq!(picked(block::WOOD_DOOR, 8), Some((324, 0)));
    assert_eq!(picked(block::IRON_DOOR, 0), Some((330, 0)));
    assert_eq!(picked(block::WALL_SIGN, 2), Some((323, 0)));
    assert_eq!(picked(55, 15), Some((331, 0)));
    assert_eq!(picked(94, 5), Some((356, 0)));
    assert_eq!(picked(59, 7), Some((295, 0)));
    assert_eq!(picked(block::FURNACE_LIT, 2), Some((61, 0)));
    assert_eq!(picked(block::REDSTONE_ORE_LIT, 0), Some((73, 0)));
    assert_eq!(picked(75, 1), Some((76, 0)));
    // A piston's head is the piston it belongs to.
    assert_eq!(picked(block::PISTON_EXT, 1), Some((33, 0)));
    assert_eq!(picked(block::PISTON_EXT, 1 | 8), Some((29, 0)));
    // Nothing to take from air, a fluid, fire or a portal.
    for id in [block::AIR, 8, 9, 10, 11, block::FIRE, block::PORTAL] {
        assert_eq!(picked(id, 0), None, "block {id}");
    }
}
