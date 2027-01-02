//! Pistons in native singleplayer: when a piston base pushes or pulls, the blocks it moves as
//! moving blocks with their tile entities, and the head. The tile entities' ticks are in
//! `local_world`, and `pistons` draws them.
use crate::{
    block,
    block_update::{Blocks, Level},
    pistons::{mobility, movable},
    targeting::delta,
    world_tiles::Piston,
};
use glam::{DVec3, IVec3};

fn sticky(id: u8) -> usize {
    usize::from(id == block::STICKY_PISTON)
}

impl<L: Level> Blocks<'_, L> {
    /// BlockPistonBase.canPushBlock: a container's tile entity holds it in place.
    fn can_push(&mut self, p: IVec3, id: u8, breaking: bool) -> bool {
        movable(id, self.meta(p), breaking) && !crate::pistons::container(id)
    }

    /// BlockPistonBase.func_31045_h: up to 12 blocks in a row, ending in air or a block that
    /// breaks, and none that can't move.
    fn can_extend(&mut self, p: IVec3, facing: u8) -> bool {
        let mut at = p + delta(facing);
        for n in 0..13 {
            if at.y <= 0 || at.y >= 127 {
                return false;
            }
            let id = self.id(at);
            if id == block::AIR {
                break;
            }
            if !self.can_push(at, id, true) {
                return false;
            }
            if mobility(id) == 1 {
                break;
            }
            if n == 12 {
                return false;
            }
            at += delta(facing);
        }
        true
    }

    /// BlockPistonBase.func_31041_f: power from any side but the front, or into the block
    /// above.
    fn piston_powered(&mut self, p: IVec3, facing: u8) -> bool {
        [0, 1, 2, 3, 5, 4]
            .into_iter()
            .any(|face| facing != face && self.indirect_provides(p + delta(face), face))
            || self.indirect_provides(p, 0)
            || (1..6).any(|face| self.indirect_provides(p + IVec3::Y + delta(face), face))
    }

    /// BlockPistonBase.func_31043_h: a powered base that can push marks itself out, an
    /// unpowered one in, and World.playNoteAt moves the blocks at once.
    pub(crate) fn update_piston(&mut self, p: IVec3) {
        let (id, meta) = (self.id(p), self.meta(p));
        let facing = meta & 7;
        let powered = self.piston_powered(p, facing);
        if meta == 7 {
            return;
        }
        if powered && meta & 8 == 0 {
            if self.can_extend(p, facing) {
                self.set_meta(p, facing | 8);
                self.piston_moved(p, id, 0, facing);
            }
        } else if !powered && meta & 8 != 0 {
            self.set_meta(p, facing);
            self.piston_moved(p, id, 1, facing);
        }
    }

    /// BlockPistonBase.onNeighborBlockChange: not while this kind of piston is moving blocks.
    pub(crate) fn piston_changed(&mut self, p: IVec3, id: u8) {
        if !self.piston_busy[sticky(id)] {
            self.update_piston(p);
        }
    }

    /// BlockPistonBase.onBlockPlacedBy: facing the player, then a look at the power.
    pub(crate) fn piston_placed(&mut self, p: IVec3, meta: u8) {
        self.set_meta_notify(p, meta);
        self.update_piston(p);
    }

    /// Notifies with the piston's own flag down, as playBlock does around setBlockWithNotify.
    fn clear_notify(&mut self, p: IVec3, id: u8) {
        let kind = sticky(id);
        self.piston_busy[kind] = false;
        self.set_notify(p, block::AIR);
        self.piston_busy[kind] = true;
    }

    /// TileEntityPiston.func_31011_l: a block still moving lands where it is going.
    pub(crate) fn finish_piston(&mut self, p: IVec3) {
        let Some(moving) = self.level.piston(p) else {
            return;
        };
        if moving.last < 1. {
            self.level.remove_tile_entity(p);
            if self.id(p) == block::PISTON_MOVING {
                self.set_with_meta_notify(p, moving.block, moving.meta);
            }
        }
    }

    /// A moving block in place of what is at `p`.
    fn start_moving(&mut self, p: IVec3, moving: Piston) {
        self.set_with_meta(p, block::PISTON_MOVING, moving.meta);
        self.level.set_piston(p, moving);
    }

    /// BlockPistonBase.playBlock: 0 pushes, 1 pulls back.
    fn piston_moved(&mut self, p: IVec3, id: u8, action: u8, facing: u8) {
        let kind = sticky(id);
        self.piston_busy[kind] = true;
        let head = p + delta(facing);
        if action == 0 {
            if self.push(p, id, facing) {
                self.set_meta_notify(p, facing | 8);
                let pitch = self.world_random.float() * 0.25 + 0.6;
                self.piston_sound(p, "tile.piston.out", pitch);
                self.level.piston_told(p, 0, facing);
            }
        } else {
            self.level.piston_told(p, 1, facing);
            self.finish_piston(head);
            self.start_moving(p, Piston::new(id, facing, facing, false, true));
            let mut at = p;
            if kind == 1 {
                let far = head + delta(facing);
                let (mut far_id, mut far_meta) = (self.id(far), self.meta(far));
                let mut caught = false;
                if far_id == block::PISTON_MOVING
                    && let Some(moving) = self.level.piston(far)
                    && moving.facing == facing
                    && moving.extending
                {
                    self.finish_piston(far);
                    (far_id, far_meta) = (moving.block, moving.meta);
                    caught = true;
                }
                let pistons = matches!(far_id, block::PISTON | block::STICKY_PISTON);
                if caught
                    || far_id == block::AIR
                    || !self.can_push(far, far_id, false)
                    || mobility(far_id) != 0 && !pistons
                {
                    if !caught {
                        self.clear_notify(head, id);
                    }
                } else {
                    self.clear_notify(far, id);
                    at = head;
                    self.start_moving(head, Piston::new(far_id, far_meta, facing, false, false));
                }
            } else {
                self.clear_notify(head, id);
            }
            let pitch = self.world_random.float() * 0.15 + 0.6;
            self.piston_sound(at, "tile.piston.in", pitch);
        }
        self.piston_busy[kind] = false;
    }

    fn piston_sound(&mut self, p: IVec3, name: &'static str, pitch: f32) {
        let at = p.as_dvec3() + DVec3::splat(0.5);
        self.level.play_sound(name, 0.5, pitch, at);
    }

    /// BlockPistonBase.func_31047_i: what breaks in front drops, then everything from the far
    /// end back to the head starts moving.
    fn push(&mut self, p: IVec3, id: u8, facing: u8) -> bool {
        let step = delta(facing);
        let mut at = p + step;
        for n in 0..13 {
            if at.y <= 0 || at.y >= 127 {
                return false;
            }
            let found = self.id(at);
            if found == block::AIR {
                break;
            }
            if !self.can_push(at, found, true) {
                return false;
            }
            if mobility(found) == 1 {
                let meta = self.meta(at);
                self.drop_as_item(at, found, meta);
                self.set_notify(at, block::AIR);
                break;
            }
            if n == 12 {
                return false;
            }
            at += step;
        }
        let head_meta = facing | if sticky(id) == 1 { 8 } else { 0 };
        while at != p {
            let from = at - step;
            let (from_id, from_meta) = (self.id(from), self.meta(from));
            let moving = if from_id == id && from == p {
                Piston::new(block::PISTON_EXT, head_meta, facing, true, false)
            } else {
                Piston::new(from_id, from_meta, facing, true, false)
            };
            self.start_moving(at, moving);
            at = from;
        }
        true
    }

    /// BlockPistonExtension.onNeighborBlockChange: without its base it goes, otherwise the
    /// base hears of it.
    pub(crate) fn head_changed(&mut self, p: IVec3) {
        let base = p - delta(self.meta(p) & 7);
        let id = self.id(base);
        if matches!(id, block::PISTON | block::STICKY_PISTON) {
            self.piston_changed(base, id);
        } else {
            self.set_notify(p, block::AIR);
        }
    }

    /// BlockPistonExtension.onBlockRemoval: an extended base behind it breaks too.
    pub(crate) fn head_removed(&mut self, p: IVec3) {
        let base = p - delta(self.meta(p) & 7);
        let id = self.id(base);
        if matches!(id, block::PISTON | block::STICKY_PISTON) {
            let meta = self.meta(base);
            if meta & 8 != 0 {
                self.drop_as_item(base, id, meta);
                self.set_notify(base, block::AIR);
            }
        }
    }
}
