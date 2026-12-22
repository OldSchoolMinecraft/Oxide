//! What stands in for the blocks, items and mobs of Beta 1.8 and Release 1.0 that Oxide lacks.
//!
//! Oxide has Beta 1.7.3's blocks (1 to 96) and items (up to 359, and the two records); block ids
//! 97 to 255 are for mods' blocks. The world generation brought in from Beta 1.9 pre6 names its
//! blocks by that version's ids, and every block it writes, every item it puts in a chest and
//! every mob it gives a spawner goes through here, the one table. Metadata that turns with a
//! piece (stairs, doors, rails, torches, ladders) is turned before it gets here.

use crate::block;

/// Nothing is written for a block that comes out as this: `block` gives it for what has no
/// stand-in, and a caller leaves the place as it was.
pub(crate) const SKIP: (u8, u8) = (block::AIR, 0);

/// The Beta 1.7.3 block and metadata to write for a Beta 1.9 pre6 block. Air for a block that
/// is left out (`SKIP`): the caller writes nothing there, unless air is what it asked for.
pub(crate) fn block(id: u8, meta: u8) -> (u8, u8) {
    match id {
        // BlockStep and its double: Beta 1.8 added the brick (4) and stone brick (5) slabs.
        block::SLAB | block::DOUBLE_SLAB if meta & 7 >= 4 => (id, 3),
        0..=96 => (id, meta),
        // BlockSilverfish hides in stone (0), cobblestone (1) or stone brick (2).
        97 if meta == 0 => (block::STONE, 0),
        97 => (block::COBBLESTONE, 0),
        // Stone brick: plain (0), mossy (1), cracked (2).
        98 if meta == 1 => (block::MOSSY_COBBLESTONE, 0),
        98 => (block::COBBLESTONE, 0),
        // Iron bars, the fence gate and the nether brick fence.
        101 | 107 | 113 => (block::FENCE, 0),
        // Glass pane.
        102 => (block::GLASS, 0),
        // Brick, stone brick and nether brick stairs keep the way they face.
        108 | 109 | 114 => (block::COBBLESTONE_STAIR, meta & 3),
        // Mycelium.
        110 => (block::GRASS, 0),
        // Nether brick. Netherrack would vanish into the Nether around it.
        112 => (block::BRICK, 0),
        // End portal frame.
        120 => (block::OBSIDIAN, 0),
        // Huge mushrooms (99, 100), melon (103), stems (104, 105), vines (106), lily pad (111),
        // nether wart (115), enchantment table (116), brewing stand (117), cauldron (118), the
        // End's own (119, 121, 122) and whatever came later.
        _ => SKIP,
    }
}

/// The item to put in a chest for a Beta 1.9 pre6 item and its damage, or `None` for one
/// Oxide lacks, which is dropped from the loot.
pub(crate) fn item(id: i32, damage: i32) -> Option<(i16, i16)> {
    let known = match id {
        // A block as an item: only what `block` leaves as it is.
        1..=96 => true,
        // Iron shovel (256) to shears (359); Beta 1.8 starts at 360, the melon.
        256..=359 => true,
        // The records "13" and "cat".
        2256 | 2257 => true,
        _ => false,
    };
    known.then_some((id as i16, damage as i16))
}

/// The mob a spawner makes, for the name Beta 1.9 pre6 gives it.
pub(crate) fn spawner_mob(name: &str) -> &'static str {
    match name {
        "CaveSpider" | "Spider" => "Spider",
        "Silverfish" | "Zombie" => "Zombie",
        "Blaze" | "PigZombie" => "PigZombie",
        "LavaSlime" | "Slime" => "Slime",
        "Skeleton" => "Skeleton",
        "Creeper" => "Creeper",
        "Ghast" => "Ghast",
        "Giant" => "Giant",
        "Pig" => "Pig",
        "Sheep" => "Sheep",
        "Cow" => "Cow",
        "Chicken" => "Chicken",
        "Squid" => "Squid",
        "Wolf" => "Wolf",
        // Enderman, the villager and the rest of what came after Beta 1.7.3.
        _ => "Zombie",
    }
}
