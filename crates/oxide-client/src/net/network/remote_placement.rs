//! Other players' block placements, heard.
//!
//! A Beta server sends a sound for a block broken (Packet61 2001) but none for one placed:
//! ItemBlock.onItemUse plays it on the placer's client alone. What the others do get is the
//! placer's swing (Minecraft.clickMouse(1) swings once ItemBlock placed the block, and
//! NetServerHandler.handleArmAnimation passes it on) and then the block. So a block that
//! appears where there was room for one, beside a player who has just swung while holding
//! it, was placed by them, and sounds as it did for them. Falling sand, trees grown by bone
//! meal, flowing water and the like are not held in a swinging hand and stay silent.

use std::time::{Duration, Instant};

use glam::{DVec3, IVec3};

/// How far apart a swing and its block may arrive. The swing goes out as the server reads
/// it; the block with the next flush of the chunk's changes, within a tick on a server that
/// keeps up.
const WINDOW: Duration = Duration::from_millis(1000);

/// NetServerHandler.handlePlace places nothing for a click on a block 8 or more blocks from
/// the player, and the block placed is next to the one clicked; a little more for where the
/// player is drawn and where the server has them.
const REACH: f64 = 10.;

/// What is kept unmatched at most, of either.
const KEPT: usize = 64;

struct Swing {
    at: DVec3,
    held: u16,
    time: Instant,
}

struct Placed {
    pos: IVec3,
    before: (u8, u8),
    id: u8,
    time: Instant,
}

#[derive(Default)]
pub(super) struct RemotePlacements {
    swings: Vec<Swing>,
    blocks: Vec<Placed>,
}

impl RemotePlacements {
    /// Another player at `at` swung holding `held`. Gives the block they placed, and the
    /// item it was placed with, when it had arrived before the swing.
    pub(super) fn swing(
        &mut self,
        at: DVec3,
        held: Option<u16>,
        now: Instant,
    ) -> Option<(IVec3, u8, u16)> {
        self.forget(now);
        let held = held?;
        if let Some(i) = self
            .blocks
            .iter()
            .position(|b| within_reach(at, b.pos) && places(held, b.before, b.id))
        {
            let block = self.blocks.remove(i);
            return Some((block.pos, block.id, held));
        }
        if self.swings.len() >= KEPT {
            self.swings.remove(0);
        }
        self.swings.push(Swing {
            at,
            held,
            time: now,
        });
        None
    }

    /// The server changed a block the player did not. Gives the item it was placed with,
    /// when a player who swung holding it stands near.
    pub(super) fn block(
        &mut self,
        pos: IVec3,
        before: (u8, u8),
        now_state: (u8, u8),
        now: Instant,
    ) -> Option<u16> {
        self.forget(now);
        let id = now_state.0;
        if !room_for(before, id) {
            return None;
        }
        // The latest swing first: of two players placing the same block side by side, the
        // one who swung last is the likelier.
        if let Some(i) = self
            .swings
            .iter()
            .rposition(|s| within_reach(s.at, pos) && places(s.held, before, id))
        {
            return Some(self.swings.remove(i).held);
        }
        if self.blocks.len() >= KEPT {
            self.blocks.remove(0);
        }
        self.blocks.push(Placed {
            pos,
            before,
            id,
            time: now,
        });
        None
    }

    fn forget(&mut self, now: Instant) {
        let fresh = |time: Instant| now.saturating_duration_since(time) <= WINDOW;
        self.swings.retain(|s| fresh(s.time));
        self.blocks.retain(|b| fresh(b.time));
    }
}

fn within_reach(at: DVec3, pos: IVec3) -> bool {
    at.distance_squared(pos.as_dvec3() + DVec3::splat(0.5)) < REACH * REACH
}

/// Whether a block could be placed where `before` was (World.canBlockPlaceAt: air, water,
/// lava, fire and snow give way; ItemBlock puts a block in the snow's place), or a slab on a
/// slab made a double one (BlockStep.onBlockAdded).
fn room_for(before: (u8, u8), id: u8) -> bool {
    (matches!(before.0, 0 | 8..=11 | 51 | 78) && !matches!(id, 0 | 8..=11 | 51))
        || (before.0 == 44 && id == 43)
}

/// Whether the item held places this block: an ItemBlock its own (a slab's double on a slab,
/// a redstone torch put out at once by power), ItemReed its block. Doors, beds, signs, seeds
/// and redstone place theirs without a sound in Beta, as `sound_rules::placement` has it.
fn places(held: u16, before: (u8, u8), id: u8) -> bool {
    match held {
        1..=255 => {
            u16::from(id) == held
                || held == 44 && id == 43 && before.0 == 44
                || held == 76 && id == 75
        }
        338 => id == 83,
        354 => id == 92,
        356 => id == 93,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIR: (u8, u8) = (0, 0);

    #[test]
    fn a_block_after_a_swing_holding_it_is_heard() {
        let mut p = RemotePlacements::default();
        let now = Instant::now();
        assert_eq!(p.swing(DVec3::new(0., 64., 0.), Some(4), now), None);
        assert_eq!(p.block(IVec3::new(2, 64, 0), AIR, (4, 0), now), Some(4));
        // One swing places one block.
        assert_eq!(p.block(IVec3::new(3, 64, 0), AIR, (4, 0), now), None);
    }

    #[test]
    fn a_swing_after_its_block_is_heard() {
        let mut p = RemotePlacements::default();
        let now = Instant::now();
        assert_eq!(p.block(IVec3::new(2, 64, 0), AIR, (1, 0), now), None);
        assert_eq!(
            p.swing(DVec3::new(0., 64., 0.), Some(1), now),
            Some((IVec3::new(2, 64, 0), 1, 1))
        );
    }

    #[test]
    fn what_no_hand_placed_is_silent() {
        let mut p = RemotePlacements::default();
        let now = Instant::now();
        let at = DVec3::new(0., 64., 0.);
        // Gravel falls by a player digging with a shovel.
        p.swing(at, Some(273), now);
        assert_eq!(p.block(IVec3::new(1, 64, 0), AIR, (13, 0), now), None);
        // A tree grows from bone meal.
        p.swing(at, Some(351), now);
        assert_eq!(p.block(IVec3::new(1, 65, 0), AIR, (17, 0), now), None);
        // A block broken, and water flowing.
        p.swing(at, Some(8), now);
        assert_eq!(p.block(IVec3::new(1, 64, 0), (1, 0), AIR, now), None);
        assert_eq!(p.block(IVec3::new(1, 63, 0), AIR, (8, 1), now), None);
        // A block that was not room for one.
        p.swing(at, Some(4), now);
        assert_eq!(p.block(IVec3::new(1, 64, 0), (3, 0), (4, 0), now), None);
    }

    #[test]
    fn too_far_or_too_late_is_silent() {
        let mut p = RemotePlacements::default();
        let now = Instant::now();
        p.swing(DVec3::new(0., 64., 0.), Some(4), now);
        assert_eq!(p.block(IVec3::new(30, 64, 0), AIR, (4, 0), now), None);
        let later = now + WINDOW + Duration::from_millis(1);
        assert_eq!(p.block(IVec3::new(1, 64, 0), AIR, (4, 0), later), None);
    }

    #[test]
    fn slabs_reeds_and_snow() {
        let mut p = RemotePlacements::default();
        let now = Instant::now();
        let at = DVec3::new(0., 64., 0.);
        p.swing(at, Some(44), now);
        assert_eq!(
            p.block(IVec3::new(1, 63, 0), (44, 2), (43, 2), now),
            Some(44)
        );
        p.swing(at, Some(338), now);
        assert_eq!(p.block(IVec3::new(1, 64, 0), AIR, (83, 0), now), Some(338));
        p.swing(at, Some(20), now);
        assert_eq!(
            p.block(IVec3::new(1, 64, 0), (78, 0), (20, 0), now),
            Some(20)
        );
    }
}
