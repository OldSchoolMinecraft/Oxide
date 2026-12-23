//! Where the blocks of Beta 1.8 and Release 1.0 go, and which way they then face
//! (Block.canPlaceBlockOnSide, onBlockPlaced and onBlockPlacedBy of each).
use super::{delta, solid};
use crate::{block::AIR, late::*, late_shapes::holds_vines, targeting::BlockHit, terrain::Terrain};
use glam::IVec3;

/// Blocks that a click uses, which then does nothing else.
pub(super) fn activated(id: u8) -> bool {
    matches!(
        id,
        FENCE_GATE | ENCHANTMENT_TABLE | BREWING_STAND | CAULDRON | DRAGON_EGG
    ) && one(id)
}

/// Whether something can go in the place of a block of these: a vine
/// (World.canBlockBePlacedAt).
pub(super) fn replaceable(id: u8) -> bool {
    is(id, VINE)
}

/// Whether a block of these can go at `p`, clicked there on `face`; `None` for any other,
/// and for one that is held by what `stands_on` says alone.
pub(super) fn held(
    t: &Terrain,
    id: u8,
    item: u16,
    hit: BlockHit,
    p: IVec3,
    face: u8,
) -> Option<bool> {
    if !one(id) {
        return None;
    }
    let below = p - IVec3::Y;
    match id {
        // ItemLilyPad finds its own place, on water that no click on a block meets
        // (`LocalWorld::float_lily_pad`).
        LILY_PAD => Some(false),
        // ItemSeeds: on the top of its soil alone, and into air.
        PUMPKIN_STEM | MELON_STEM | NETHER_WART if item > 255 => {
            let soil = &crate::content::kind(id)?.stands_on;
            Some(hit.face == 1 && soil.contains(&hit.state.0) && t.block(p) == AIR)
        }
        VINE => Some(match face {
            0 => false,
            1 => holds_vines(t.block(p + IVec3::Y)),
            _ => holds_vines(t.block(p - delta(face))),
        }),
        FENCE_GATE => Some(solid(t, below)),
        _ => None,
    }
}

/// The metadata one of these is put down with, where it is not its item's: `quarter` is the
/// way the player looks, 0 to 3 from the south round by the west.
pub(super) fn facing(id: u8, face: u8, quarter: u8) -> Option<u8> {
    if !one(id) {
        return None;
    }
    match id {
        BRICK_STAIR | STONE_BRICK_STAIR | NETHER_BRICK_STAIR => {
            Some([2, 1, 3, 0][usize::from(quarter & 3)])
        }
        FENCE_GATE => Some(quarter & 3),
        END_PORTAL_FRAME => Some((quarter + 2) & 3),
        VINE => Some(match face {
            2 => 1,
            3 => 4,
            4 => 8,
            5 => 2,
            _ => 0,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
