//! What the blocks of Beta 1.8 and Release 1.0 (`late`) do in the world: how they grow and
//! spread, what they hold on to, what they leave and how they burn. The numbers and the order
//! of the random draws are Release 1.0's Block*.updateTick and its other methods.
//!
//! Everything here asks first whether a block is one of these (`ours`): in a world without
//! them, and for a mod's block at the same id, none of it is reached and nothing is drawn.
use crate::{
    block,
    block_update::{Blocks, Level, in_height, normal, water},
    content::{self, Shape},
    inventory::ItemStack,
    late,
};
use glam::IVec3;

/// Whether a block is one of the game's own newer ones, in a world that has them.
pub(crate) fn ours(id: u8) -> bool {
    id >= content::FIRST_BLOCK && content::kind(id).is_some_and(|kind| kind.fixed.is_some())
}

/// Whether the world's rules give the group one of these blocks is of: `block` itself is
/// known in every world that has any of them.
pub(crate) fn given(block: u8) -> bool {
    late::known() && !content::hidden(block.into())
}

pub(crate) fn stem(id: u8) -> bool {
    matches!(id, late::PUMPKIN_STEM | late::MELON_STEM) && ours(id)
}

/// Block.tickOnLoad of these: what `Blocks::late_random_tick` handles.
pub(crate) fn ticks_randomly(id: u8) -> bool {
    matches!(
        id,
        late::PUMPKIN_STEM
            | late::MELON_STEM
            | late::VINE
            | late::MYCELIUM
            | late::LILY_PAD
            | late::NETHER_WART
    ) && ours(id)
}

/// BlockFire's chances for one of these; none for any other block.
pub(crate) fn fire_chances(id: u8) -> (i32, i32) {
    if ours(id) {
        late::burns(id).unwrap_or_default()
    } else {
        (0, 0)
    }
}

/// Material.getCanBurn of these: wood and vines.
pub(crate) fn burns(id: u8) -> bool {
    matches!(
        id,
        late::BROWN_CAP | late::RED_CAP | late::FENCE_GATE | late::VINE
    ) && ours(id)
}

/// Block.getMobilityFlag of these, `None` for any other block: 0 moves, 1 breaks, 2 stays.
pub(crate) fn mobility(id: u8) -> Option<u8> {
    ours(id).then_some(match id {
        late::MELON_BLOCK
        | late::PUMPKIN_STEM
        | late::MELON_STEM
        | late::VINE
        | late::LILY_PAD
        | late::NETHER_WART
        | late::DRAGON_EGG => 1,
        late::END_PORTAL => 2,
        _ => 0,
    })
}

/// Block.isBlockContainer of these.
pub(crate) fn container(id: u8) -> bool {
    matches!(
        id,
        late::ENCHANTMENT_TABLE | late::BREWING_STAND | late::END_PORTAL
    ) && ours(id)
}

/// BlockVine.canBePlacedOn: a whole cube of something solid, leaves and glass among them.
pub(crate) fn holds_vine(id: u8) -> bool {
    match id {
        // Beta's `normal` has the chest, which Release 1.0 draws as a model.
        block::CHEST => false,
        block::LEAVES | block::GLASS | block::TNT | block::ICE => true,
        _ => {
            normal(id)
                || late::is(id, late::END_PORTAL_FRAME)
                || content::kind(id).is_some_and(|kind| {
                    kind.fixed.is_none()
                        && kind.solid
                        && matches!(kind.shape, Shape::Cube | Shape::Cutout | Shape::Clear)
                })
        }
    }
}

/// Direction.offsetX and offsetZ: the sides by the bit of a vine's metadata.
const VINE_SIDES: [IVec3; 4] = [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X];

impl<L: Level> Blocks<'_, L> {
    /// `World.rand.nextInt(bound)`.
    fn draw(&mut self, bound: u32) -> i32 {
        self.world_random.int(bound) as i32
    }

    /// Whether this random tick is one Release 1.0 would give. It ticks 20 blocks of a chunk
    /// at a time where Beta ticks 80, and its chances are made for that.
    pub(crate) fn late_turn(&mut self) -> bool {
        self.draw(4) == 0
    }

    /// Block.updateTick of these blocks.
    pub(crate) fn late_random_tick(&mut self, p: IVec3, id: u8) {
        match id {
            late::PUMPKIN_STEM | late::MELON_STEM => self.stem_tick(p, id),
            late::NETHER_WART => self.wart_tick(p),
            late::VINE => self.vine_tick(p),
            late::MYCELIUM => self.mycelium_tick(p),
            _ => {
                self.stay_or_go(p, id);
            }
        }
    }

    /// BlockStem.updateTick: in light 9 or more it grows as wheat does, and a grown one sets
    /// its fruit on a free side that is farmland, unless one of its sides has one.
    fn stem_tick(&mut self, p: IVec3, id: u8) {
        if !self.stay_or_go(p, id) || self.light(p + IVec3::Y) < 9 {
            return;
        }
        let rate = self.growth_rate(p, id);
        if self.draw((25. / rate) as u32 + 1) != 0 {
            return;
        }
        let meta = self.meta(p);
        if meta < 7 {
            self.set_meta_notify(p, meta + 1);
            return;
        }
        let fruit = if id == late::PUMPKIN_STEM {
            block::PUMPKIN
        } else {
            late::MELON_BLOCK
        };
        let sides = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z];
        if sides.iter().any(|&side| self.id(p + side) == fruit) {
            return;
        }
        let q = p + sides[self.draw(4) as usize];
        if self.air(q) && self.id(q - IVec3::Y) == block::FARMLAND {
            self.set_notify(q, fruit);
        }
    }

    /// BlockNetherStalk.updateTick: it grows in the Nether alone (BiomeGenHell).
    fn wart_tick(&mut self, p: IVec3) {
        let meta = self.meta(p);
        if meta < 3 && self.level.hell() && self.draw(15) == 0 {
            self.set_meta_notify(p, meta + 1);
        }
        self.stay_or_go(p, late::NETHER_WART);
    }

    /// BlockMycelium.updateTick: dies in the dark under what stops light, or else spreads to
    /// dirt as grass does, four tries at a time.
    fn mycelium_tick(&mut self, p: IVec3) {
        let up = p + IVec3::Y;
        let stops = |id: u8| crate::lighting::properties(id).opacity > 2;
        if self.light(up) < 4 && stops(self.id(up)) {
            self.set_notify(p, block::DIRT);
        } else if self.light(up) >= 9 {
            for _ in 0..4 {
                let x = p.x + self.draw(3) - 1;
                let y = p.y + self.draw(5) - 3;
                let z = p.z + self.draw(3) - 1;
                let q = IVec3::new(x, y, z);
                let above = self.id(q + IVec3::Y);
                if self.id(q) == block::DIRT && self.light(q + IVec3::Y) >= 4 && !stops(above) {
                    self.set_notify(q, late::MYCELIUM);
                }
            }
        }
    }

    /// Whether five of a block are within four blocks of `p`, a block up or down.
    fn crowded(&mut self, p: IVec3, id: u8) -> bool {
        let mut left = 5;
        for x in p.x - 4..=p.x + 4 {
            for z in p.z - 4..=p.z + 4 {
                for y in p.y - 1..=p.y + 1 {
                    if self.id(IVec3::new(x, y, z)) == id {
                        left -= 1;
                        if left <= 0 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// BlockMushroom.updateTick of Release 1.0: one in 25 ticks, unless there are five about,
    /// it wanders up to four steps over places it could stay in and grows at the last.
    pub(crate) fn late_mushroom(&mut self, mut p: IVec3, id: u8) {
        if self.draw(25) != 0 || self.crowded(p, id) {
            return;
        }
        let step = |w: &mut Self, p: IVec3| {
            let x = p.x + w.draw(3) - 1;
            let y = p.y + w.draw(2) - w.draw(2);
            let z = p.z + w.draw(3) - 1;
            IVec3::new(x, y, z)
        };
        let mut q = step(self, p);
        for _ in 0..4 {
            if self.air(q) && self.can_stay(q, id) {
                p = q;
            }
            q = step(self, p);
        }
        if self.air(q) && self.can_stay(q, id) {
            self.set_notify(q, id);
        }
    }

    /// BlockVine.updateTick: one tick in four it grows up, to a side or down. Up and to the
    /// sides only where there are fewer than five about.
    fn vine_tick(&mut self, p: IVec3) {
        if self.draw(4) != 0 {
            return;
        }
        let crowded = self.crowded(p, late::VINE);
        let meta = self.meta(p);
        let way = self.draw(6);
        // Direction.vineGrowth, for the ways 2 to 5.
        let toward = [0, 0, 2, 0, 1, 3][way as usize];
        let up = p + IVec3::Y;
        if way == 1 && p.y < 127 && self.air(up) {
            if crowded {
                return;
            }
            let mut held = self.draw(16) as u8 & meta;
            for (bit, side) in VINE_SIDES.into_iter().enumerate() {
                if held != 0 && !holds_vine(self.id(up + side)) {
                    held &= !(1 << bit);
                }
            }
            if held > 0 {
                self.set_with_meta_notify(up, late::VINE, held);
            }
        } else if way >= 2 && meta & 1 << toward == 0 {
            if crowded {
                return;
            }
            self.vine_sideways(p, meta, toward);
        } else if p.y > 1 {
            let below = p - IVec3::Y;
            let under = self.id(below);
            if under == block::AIR {
                let held = self.draw(16) as u8 & meta;
                if held > 0 {
                    self.set_with_meta_notify(below, late::VINE, held);
                }
            } else if under == late::VINE {
                let held = self.draw(16) as u8 & meta;
                let had = self.meta(below);
                if had != had | held {
                    self.set_meta_notify(below, had | held);
                }
            }
        }
    }

    /// BlockVine.updateTick's growth to the side `toward`: along the wall it is on, round an
    /// inner or an outer corner, under what is above, or onto the block there itself.
    fn vine_sideways(&mut self, p: IVec3, meta: u8, toward: usize) {
        let next = p + VINE_SIDES[toward];
        let there = self.id(next);
        if there != block::AIR {
            if normal(there) {
                self.set_meta_notify(p, meta | 1 << toward);
            }
            return;
        }
        let turns = [toward + 1 & 3, toward + 3 & 3];
        for turn in turns {
            if meta & 1 << turn != 0 && holds_vine(self.id(next + VINE_SIDES[turn])) {
                self.set_with_meta_notify(next, late::VINE, 1 << turn);
                return;
            }
        }
        for turn in turns {
            let round = next + VINE_SIDES[turn];
            if meta & 1 << turn != 0 && self.air(round) && holds_vine(self.id(p + VINE_SIDES[turn]))
            {
                self.set_with_meta_notify(round, late::VINE, 1 << (toward + 2 & 3));
                return;
            }
        }
        if holds_vine(self.id(next + IVec3::Y)) {
            self.set_with_meta_notify(next, late::VINE, 0);
        }
    }

    /// BlockVine.canVineStay: the sides it still holds on to, by a block there or by the vine
    /// above on the same side; `None` where nothing holds it.
    fn vine_held(&mut self, p: IVec3) -> Option<u8> {
        let meta = self.meta(p);
        let up = p + IVec3::Y;
        let above = self.id(up);
        let hangs = if above == late::VINE {
            self.meta(up)
        } else {
            0
        };
        let mut held = meta;
        for (bit, side) in VINE_SIDES.into_iter().enumerate() {
            let bit = 1 << bit;
            if meta & bit != 0 && hangs & bit == 0 && !holds_vine(self.id(p + side)) {
                held &= !bit;
            }
        }
        (held != 0 || holds_vine(above)).then_some(held)
    }

    /// canBlockStay of these blocks.
    pub(crate) fn late_can_stay(&mut self, p: IVec3, id: u8) -> bool {
        let below = self.id(p - IVec3::Y);
        let soil = match id {
            late::PUMPKIN_STEM | late::MELON_STEM => block::FARMLAND,
            late::NETHER_WART => block::SOULSAND,
            late::LILY_PAD => {
                return in_height(p) && water(below) && self.meta(p - IVec3::Y) == 0;
            }
            late::VINE => return self.vine_held(p).is_some(),
            _ => return true,
        };
        // BlockFlower.canBlockStay.
        below == soil && (self.full_light(p) >= 8 || self.sees_sky(p))
    }

    /// onNeighborBlockChange of these blocks.
    pub(crate) fn late_changed(&mut self, p: IVec3, id: u8) {
        match id {
            late::VINE => match self.vine_held(p) {
                None => self.break_off(p),
                Some(held) => {
                    if held != self.meta(p) {
                        self.set_meta_notify(p, held);
                    }
                }
            },
            late::DRAGON_EGG => self.schedule_egg(p),
            _ => {
                if !self.late_can_stay(p, id) {
                    self.break_off(p);
                }
            }
        }
    }

    /// BlockDragonEgg.onBlockAdded and onNeighborBlockChange, with its tickRate.
    pub(crate) fn schedule_egg(&mut self, p: IVec3) {
        self.schedule_in(p, late::DRAGON_EGG, 3);
    }

    /// dropBlockAsItemWithChance of these blocks, with the level of Fortune of the tool. What
    /// the world's rules do not give is not left.
    pub(crate) fn late_drops(&mut self, p: IVec3, id: u8, meta: u8, chance: f32, fortune: u32) {
        let one = |item: u16, damage: u16| ItemStack {
            id: item,
            count: 1,
            damage,
            enchants: Default::default(),
        };
        match id {
            // BlockNetherStalk: every one of them, whatever the chance.
            late::NETHER_WART => {
                let mut count = 1;
                if meta >= 3 {
                    count = 2 + self.draw(3);
                    if fortune > 0 {
                        count += self.draw(fortune + 1);
                    }
                }
                for _ in 0..count {
                    self.late_drop(p, one(late::NETHER_WART_ITEM, 0));
                }
            }
            // BlockStem: nothing of its own, and up to three seeds, likelier the older it is.
            late::PUMPKIN_STEM | late::MELON_STEM => {
                self.world_random.float();
                let seeds = if id == late::PUMPKIN_STEM {
                    late::PUMPKIN_SEEDS
                } else {
                    late::MELON_SEEDS
                };
                for _ in 0..3 {
                    if self.draw(15) <= i32::from(meta) {
                        self.late_drop(p, one(seeds, 0));
                    }
                }
            }
            _ => {
                let Some(drop) = content::kind(id)
                    .and_then(|kind| kind.drops.iter().find(|d| d.metadata == Some(meta)))
                else {
                    return;
                };
                let count = match id {
                    late::MELON_BLOCK => {
                        let slices = 3 + self.draw(5);
                        (slices + self.draw(1 + fortune)).min(9)
                    }
                    late::BROWN_CAP | late::RED_CAP => (self.draw(10) - 7).max(0),
                    _ => drop.count.0.into(),
                };
                for _ in 0..count {
                    if self.world_random.float() <= chance && drop.item != 0 {
                        self.late_drop(p, one(drop.item, drop.damage.unwrap_or(0)));
                    }
                }
            }
        }
    }

    fn late_drop(&mut self, p: IVec3, stack: ItemStack) {
        if !content::hidden(stack.id) {
            self.drop_stack(p, stack);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
