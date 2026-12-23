//! What the player's clicks do to the blocks and simple items of Beta 1.8 and Release 1.0
//! (`late`): gates, the dragon egg, vines under shears, bone meal, lily pads and records.
//! How the blocks live by themselves is `late_growth`'s.
use super::*;
use crate::{big_mushroom, late, late_growth};

/// ItemRecord.recordName of Release 1.0's nine more records.
const RECORDS: [&str; 9] = [
    "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11",
];

/// The music on one of those records, in a world that has them.
pub(crate) fn record(item: u16) -> Option<&'static str> {
    let at = item.checked_sub(*late::RECORDS.start())?;
    let name = RECORDS.get(usize::from(at))?;
    // No mod's: a world is not opened where a mod has taken the number.
    late::known().then_some(*name)
}

/// Blocks whose blockActivated does something with nothing asked of the hand.
pub(crate) fn activated(id: u8) -> bool {
    late::is(id, late::FENCE_GATE) || late::is(id, late::DRAGON_EGG)
}

/// ItemSeeds.onItemUse of Release 1.0: what one of its seeds is planted in, clicked from
/// above with air there.
pub(crate) fn planted_in(item: u16) -> Option<u8> {
    let soil = match item {
        late::PUMPKIN_SEEDS | late::MELON_SEEDS => block::FARMLAND,
        late::NETHER_WART_ITEM => block::SOULSAND,
        _ => return None,
    };
    late::known().then_some(soil)
}

/// ItemDye's bone meal does something to this block beyond what Beta's does.
pub(crate) fn fertile(id: u8) -> bool {
    late_growth::stem(id)
        || matches!(id, block::BROWN_MUSHROOM | block::RED_MUSHROOM)
            && late_growth::given(late::BROWN_CAP)
}

/// Block.canPlaceBlockOnSide for those of these blocks that ask something of where they are
/// put, against `face` of the block clicked.
pub(crate) fn may_place(terrain: &Terrain, p: IVec3, id: u8, face: u8) -> bool {
    if !late_growth::ours(id) {
        return true;
    }
    let below = terrain.block(p - IVec3::Y);
    match id {
        late::LILY_PAD => below == block::WATER_STILL,
        late::FENCE_GATE => block_update::solid(below),
        late::VINE => match face {
            1 => late_growth::holds_vine(terrain.block(p + IVec3::Y)),
            2..=5 => late_growth::holds_vine(terrain.block(p - delta(face))),
            _ => false,
        },
        _ => true,
    }
}

impl LocalWorld {
    /// blockActivated of the blocks `activated` names.
    pub(super) fn use_late_block(&mut self, p: IVec3) {
        match self.terrain.block(p) {
            late::FENCE_GATE => self.swing_gate(p),
            late::DRAGON_EGG => self.move_egg(p),
            _ => {}
        }
    }

    /// BlockFenceGate.blockActivated: shut, or open away from the player. Release 1.0's gate
    /// does not listen to redstone.
    fn swing_gate(&mut self, p: IVec3) {
        let mut meta = self.terrain.block_state(p).1;
        if meta & 4 != 0 {
            meta &= !4;
        } else {
            let turn = f64::from(self.player.yaw * 4. / 360.) + 0.5;
            let facing = (turn.floor() as i32 & 3) as u8;
            if meta & 3 == (facing + 2) % 4 {
                meta = facing;
            }
            meta |= 4;
        }
        self.blocks(|b| {
            b.set_meta_notify(p, meta);
            b.door_sound(p);
        });
    }

    /// BlockDragonEgg's blockActivated and onBlockClicked: a thousand tries at an empty place
    /// within 16 blocks and 8 up or down, and a trail to it.
    ///
    /// Java takes a place over or under the world for an empty one, and the egg is lost there.
    /// Here only a place that can hold it will do.
    pub(super) fn move_egg(&mut self, p: IVec3) {
        let (id, meta) = self.terrain.block_state(p);
        if !late::is(id, late::DRAGON_EGG) {
            return;
        }
        for _ in 0..1000 {
            let r = &mut self.random;
            let mut off = |n: u32| r.int(n) as i32 - r.int(n) as i32;
            let q = p + IVec3::new(off(16), off(8), off(16));
            if !block_update::in_height(q)
                || !self.terrain.chunks.contains_key(&chunk_of(q))
                || self.terrain.block(q) != block::AIR
            {
                continue;
            }
            self.set_block(q, id, meta);
            self.set_block(p, block::AIR, 0);
            for _ in 0..128 {
                let r = &mut self.random;
                let along = r.double();
                let mut speed = || f64::from((r.float() - 0.5) * 0.2);
                let velocity = DVec3::new(speed(), speed(), speed());
                let mut at = q.as_dvec3() + (p - q).as_dvec3() * along;
                at.x += r.double() - 0.5 + 0.5;
                at.y += r.double() - 0.5;
                at.z += r.double() - 0.5 + 0.5;
                self.particle(crate::ambient_particles::Spawned::Portal, at, velocity);
            }
            return;
        }
    }

    /// Block.onBlockDestroyedByPlayer of these blocks: a silverfish leaves its stone.
    pub(super) fn late_destroyed(&mut self, p: IVec3, id: u8) {
        if late::is(id, late::SILVERFISH_STONE) {
            self.release_silverfish(p);
        }
    }

    /// harvestBlock of these blocks with a tool: whether it did all there is to do.
    /// BlockVine: shears take the vine itself.
    pub(super) fn harvest_late(&mut self, p: IVec3, id: u8, tool: u16) -> bool {
        if tool != 359 || !late::is(id, late::VINE) {
            return false;
        }
        if late_growth::given(late::VINE) {
            let vine = ItemStack {
                id: late::VINE.into(),
                count: 1,
                damage: 0,
                enchants: Default::default(),
            };
            self.blocks(|b| b.drop_stack(p, vine));
        }
        true
    }

    /// ItemDye's bone meal on a stem or a mushroom, which `fertile` said yes to: whether it is
    /// used up. BlockStem.fertilize grows a stem up at once; BlockMushroom.fertilizeMushroom
    /// makes a huge one, and puts the small one back where there is no room.
    pub(super) fn fertilize_late(&mut self, p: IVec3) -> bool {
        let (id, meta) = self.terrain.block_state(p);
        self.blocks(|b| {
            if late_growth::stem(id) {
                b.set_meta_notify(p, 7);
                return true;
            }
            b.set(p, block::AIR);
            let kind = u8::from(id == block::RED_MUSHROOM);
            let grew = big_mushroom::grow(b.level, &mut b.world_random, p, Some(kind));
            if !grew {
                b.set_with_meta(p, id, meta);
            }
            grew
        })
    }

    /// ItemLilyPad.onItemRightClick: on the still water looked at, where there is air above.
    pub(super) fn put_lily_pad(&mut self, slot: &mut Option<ItemStack>) {
        let Some(stack) = *slot else {
            return;
        };
        let Some(hit) = self.look_ray(true) else {
            return;
        };
        let (id, meta) = self.terrain.block_state(hit.pos);
        let above = hit.pos + IVec3::Y;
        if block_update::water(id)
            && meta == 0
            && self.terrain.block(above) == block::AIR
            && self.set_block(above, late::LILY_PAD, 0)
        {
            *slot = (stack.count > 1).then_some(ItemStack {
                count: stack.count - 1,
                ..stack
            });
        }
    }
}

#[cfg(test)]
mod tests;
