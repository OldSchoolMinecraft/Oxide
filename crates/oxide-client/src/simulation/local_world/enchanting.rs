//! What Release 1.0's enchantments do in the world (EnchantmentHelper and where it is asked),
//! and the enchantment table: its window, its offers (ContainerEnchantment), and the book that
//! turns over it (TileEntityEnchantmentTable).

use super::{life::Source, *};
use crate::{
    enchanting::{self as rules, WINDOW},
    late::{self, Group},
    world_mobs::Species,
};

/// The table's offers, and the random numbers of the enchantments, which are none of the
/// world's.
pub(super) struct State {
    /// ContainerEnchantment's Random and EnchantmentHelper's.
    random: JavaRandom,
    /// ContainerEnchantment.nameSeed: what the offers are written in.
    names: i64,
    /// Its enchantLevels.
    offers: [i32; 3],
    /// What was in the table when they were made.
    item: Option<ItemStack>,
}

impl State {
    pub(super) fn new(seed: i64) -> Self {
        Self {
            random: JavaRandom::new(seed),
            names: 0,
            offers: [0; 3],
            item: None,
        }
    }
}

/// ItemStack.damageItem: unbreaking on what the player holds spares whatever would have worn,
/// more often the higher its level. Without it no random number is drawn.
pub(super) fn spared(held: Option<ItemStack>, random: &mut JavaRandom) -> bool {
    let level = held.map_or(0, |stack| stack.enchants.level(rules::UNBREAKING));
    level > 0 && random.int(u32::from(level) + 1) > 0
}

/// EntityLiving.func_40124_t, by EntityList's names: the undead.
fn undead(species: Species) -> bool {
    matches!(species.name(), "Zombie" | "Skeleton" | "PigZombie")
}
/// And the arthropods.
fn arthropod(species: Species) -> bool {
    matches!(species.name(), "Spider" | "CaveSpider" | "Silverfish")
}

/// What of a block silk touch takes whole: Block.harvestBlock's renderAsNormalBlock with no
/// tile entity, and each block's func_41049_c_. `None` for one it leaves as it is dug.
fn whole(id: u8, meta: u8) -> Option<ItemStack> {
    let damage = match id {
        1..=5 | 7 | 12..=16 | 19..=22 | 24 | 41 | 42 | 45 | 47..=49 => 0,
        56..=58 | 73 | 80 | 82 | 86..=89 | 91 | 95 => 0,
        block::LOG | block::WOOL => meta,
        // Its low bits are the tree; the others say whether it is to fall.
        block::LEAVES => meta & 3,
        block::DOUBLE_SLAB => meta,
        block::REDSTONE_ORE_LIT => 0,
        _ if !late::known() => return None,
        late::STONE_BRICK => meta,
        late::SILVERFISH_STONE => 0,
        late::BROWN_CAP | late::RED_CAP | late::MELON_BLOCK | late::MYCELIUM => 0,
        late::NETHER_BRICK | late::END_PORTAL_FRAME | late::END_STONE => 0,
        _ => return None,
    };
    let id = match id {
        block::REDSTONE_ORE_LIT => block::REDSTONE_ORE,
        block::DOUBLE_SLAB => block::SLAB,
        // BlockSilverfish: what it looks like.
        97 => match meta {
            1 => block::COBBLESTONE,
            2 => late::STONE_BRICK,
            _ => block::STONE,
        },
        id => id,
    };
    Some(ItemStack {
        id: id.into(),
        count: 1,
        damage: damage.into(),
        enchants: Default::default(),
    })
}

impl LocalWorld {
    /// EntityPlayer.func_40128_b: what is left of `amount` once the protections worn have had
    /// their share, by EnchantmentHelper.getEnchantmentModifierDamage.
    pub(super) fn warded(&mut self, amount: i32, source: Source) -> i32 {
        if amount <= 0 || source == Source::Void {
            return amount;
        }
        // EnchantmentProtection.calcModifierDamage.
        let ward = |(id, level): (u8, u8)| {
            let level = i32::from(level);
            let own = (6 + level * level) / 2;
            match (id, source) {
                (0, _)
                | (1, Source::Fire | Source::Burn)
                | (3, Source::Blast)
                | (4, Source::Shot) => own,
                (rules::FEATHER_FALLING, Source::Fall) => own * 2,
                _ => 0,
            }
        };
        let wards: i32 = (self.player.slots[5..9].iter().flatten())
            .flat_map(|stack| stack.enchants.iter())
            .map(ward)
            .sum();
        if wards == 0 {
            return amount;
        }
        let wards = wards.min(25);
        let more = self.enchanting.random.int((wards as u32 >> 1) + 1) as i32;
        let share = (((wards + 1) >> 1) + more).min(20);
        let total = amount * (25 - share) + self.life.remainder;
        self.life.remainder = total % 25;
        total / 25
    }

    /// EnchantmentHelper.getEnchantmentModifierLiving: what sharpness, smite and bane of
    /// arthropods add to a blow, a random part of the most they may.
    pub(super) fn sharpened(&mut self, held: Option<ItemStack>, species: Species) -> i32 {
        let enchants = held.map_or_else(Default::default, |stack| stack.enchants);
        // EnchantmentDamage.calcModifierLiving.
        let most: u32 = (enchants.iter())
            .map(|(id, level)| match id {
                rules::SHARPNESS => u32::from(level) * 3,
                rules::SMITE if undead(species) => u32::from(level) * 4,
                rules::BANE_OF_ARTHROPODS if arthropod(species) => u32::from(level) * 4,
                _ => 0,
            })
            .sum();
        if most == 0 {
            0
        } else {
            1 + self.enchanting.random.int(most) as i32
        }
    }

    /// Block.harvestBlock of Release 1.0 with silk touch or fortune on the tool. Returns false
    /// where neither has a say, and the block drops as ever.
    pub(super) fn harvest_enchanted(
        &mut self,
        pos: IVec3,
        id: u8,
        meta: u8,
        tool: Option<ItemStack>,
    ) -> bool {
        let level = |id| tool.map_or(0, |stack| stack.enchants.level(id));
        // A mod's block leaves what its mod says it does.
        if id >= 97 && !late::known() {
            return false;
        }
        if level(rules::SILK_TOUCH) > 0 {
            // BlockTNT and BlockIce.func_41049_c_: nothing at all, as they leave without it.
            let Some(stack) = whole(id, meta) else {
                return false;
            };
            self.blocks(|b| b.drop_stack(pos, stack));
            return true;
        }
        let fortune = level(rules::FORTUNE);
        fortune > 0 && self.blocks(|b| b.drop_with_fortune(pos, id, meta, u32::from(fortune)))
    }

    /// EntityPlayerSP.func_40181_c: the enchantment table's window.
    pub(super) fn open_table(&mut self, p: IVec3, inventory: &mut Inventory) {
        self.window_id = self.window_id % 100 + 1;
        let id = self.window_id;
        inventory.open(id, WINDOW, "Enchant".into(), 1);
        let mut slots = vec![None];
        slots.extend_from_slice(&inventory.slots[9..45]);
        inventory.set_items(id, &slots);
        self.open = Some(Open {
            kind: WINDOW,
            at: vec![p],
            serials: vec![u64::MAX],
            cart: None,
        });
        self.must_close = false;
        (self.enchanting.item, self.enchanting.offers) = (None, [0; 3]);
        self.show_offers(inventory);
    }

    /// Whether the window open is the enchantment table's.
    pub(super) fn at_table(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.kind == WINDOW)
    }

    /// Container.updateCraftingResults: the window's three levels, and what they are written in.
    pub(super) fn show_offers(&self, inventory: &mut Inventory) {
        if let Some(window) = &mut inventory.window
            && window.id == self.window_id
        {
            window.progress = self.enchanting.offers.map(|level| level as i16);
            window.names = self.enchanting.names;
        }
    }

    /// ContainerEnchantment.onCraftMatrixChanged, when another thing is in the table: new
    /// offers for what can be enchanted, by the bookshelves about the table.
    pub(super) fn table_changed(&mut self, inventory: &Inventory) {
        let Some(window) = (inventory.window.as_ref()).filter(|w| w.id == self.window_id) else {
            return;
        };
        let item = window.slots.first().copied().flatten();
        if item == self.enchanting.item {
            return;
        }
        self.enchanting.item = item;
        self.make_offers();
    }

    fn make_offers(&mut self) {
        self.enchanting.offers = [0; 3];
        let Some(item) = (self.enchanting.item).filter(|&item| rules::enchantable(item)) else {
            return;
        };
        let Some(&table) = self.open.as_ref().and_then(|open| open.at.first()) else {
            return;
        };
        let shelves = self.shelves(table);
        let State {
            random,
            names,
            offers,
            ..
        } = &mut self.enchanting;
        *names = random.long();
        *offers = [0, 1, 2].map(|row| rules::offer(random, row, shelves, item));
    }

    /// The bookshelves a table at `p` reads: two blocks away and as high as it or one higher,
    /// with nothing but air between.
    fn shelves(&self, p: IVec3) -> i32 {
        let shelf = |x: i32, z: i32| {
            (0..=1)
                .filter(|&y| self.terrain.block(p + IVec3::new(x, y, z)) == block::BOOKSHELF)
                .count() as i32
        };
        let mut found = 0;
        for z in -1..=1 {
            for x in -1..=1 {
                let open = |y| self.terrain.block(p + IVec3::new(x, y, z)) == block::AIR;
                if (x, z) == (0, 0) || !open(0) || !open(1) {
                    continue;
                }
                found += shelf(x * 2, z * 2);
                if x != 0 && z != 0 {
                    found += shelf(x * 2, z) + shelf(x, z * 2);
                }
            }
        }
        found
    }

    /// ContainerEnchantment.func_40233_a: takes the `row`th offer for the item in the table, if
    /// the player has the levels for it. In a world without experience there are none to have,
    /// and an offer costs nothing; nor does it in Creative (release 1.6.4). Returns whether
    /// anything was enchanted.
    pub(crate) fn enchant(&mut self, row: usize, inventory: &mut Inventory) -> bool {
        if !self.at_table() {
            return false;
        }
        self.table_changed(inventory);
        let Some(&level) = self.enchanting.offers.get(row).filter(|&&level| level > 0) else {
            return false;
        };
        let Some(mut item) = self.enchanting.item else {
            return false;
        };
        let costs = self.rules.mechanics.experience && !self.creative;
        if costs && self.player.experience.level < level {
            return false;
        }
        let enchants = rules::choose(&mut self.enchanting.random, item, level);
        if enchants.is_empty() {
            return false;
        }
        if costs {
            self.player.experience.level -= level;
        }
        item.enchants = enchants;
        if let Some(slot) = inventory.window.as_mut().and_then(|w| w.slots.first_mut()) {
            *slot = Some(item);
        }
        self.table_changed(inventory);
        self.show_offers(inventory);
        true
    }

    /// Block.blockActivated's window for the table, in a world with enchanting.
    pub(super) fn enchants_at(&self, id: u8) -> bool {
        late::is(id, late::ENCHANTMENT_TABLE) && self.rules.mechanics.late.has(Group::Enchanting)
    }

    /// TileEntityEnchantmentTable.updateEntity for the tables near enough to be drawn: each
    /// one's book opens to a player beside it and turns to face them.
    pub(super) fn tick_books(&mut self) {
        if !late::known() {
            self.terrain.books.clear();
            return;
        }
        let eyes = self.eyes();
        let near = crate::enchanting_table::nearby(&self.terrain, eyes);
        self.terrain
            .books
            .retain(|&(x, y, z), _| near.contains(&IVec3::new(x, y, z)));
        for p in near {
            let book = self.terrain.books.entry(tile_key(p)).or_default();
            book.tick(p, eyes, &mut self.enchanting.random);
        }
    }
}

#[cfg(test)]
mod tests;
