//! Beta numeric block IDs (protocol data).
#![allow(dead_code)]
pub const AIR: u8 = 0;
pub const STONE: u8 = 1;
pub const GRASS: u8 = 2;
pub const DIRT: u8 = 3;
pub const COBBLESTONE: u8 = 4;
pub const WOOD: u8 = 5;
pub const SAPLING: u8 = 6;
pub const BEDROCK: u8 = 7;
pub const WATER_MOVING: u8 = 8;
pub const WATER_STILL: u8 = 9;
pub const LAVA_MOVING: u8 = 10;
pub const LAVA_STILL: u8 = 11;
pub const SAND: u8 = 12;
pub const GRAVEL: u8 = 13;
pub const GOLD_ORE: u8 = 14;
pub const IRON_ORE: u8 = 15;
pub const COAL_ORE: u8 = 16;
pub const LOG: u8 = 17;
pub const LEAVES: u8 = 18;
pub const SPONGE: u8 = 19;
pub const GLASS: u8 = 20;
pub const LAPIS_ORE: u8 = 21;
pub const LAPIS_BLOCK: u8 = 22;
pub const DISPENSER: u8 = 23;
pub const SANDSTONE: u8 = 24;
pub const NOTE_BLOCK: u8 = 25;
pub const BED: u8 = 26;
pub const POWERED_RAIL: u8 = 27;
pub const DETECTOR_RAIL: u8 = 28;
pub const STICKY_PISTON: u8 = 29;
pub const COBWEB: u8 = 30;
pub const TALL_GRASS: u8 = 31;
pub const DEAD_BUSH: u8 = 32;
pub const PISTON: u8 = 33;
pub const PISTON_EXT: u8 = 34;
pub const WOOL: u8 = 35;
pub const PISTON_MOVING: u8 = 36;
pub const DANDELION: u8 = 37;
pub const POPPY: u8 = 38;
pub const BROWN_MUSHROOM: u8 = 39;
pub const RED_MUSHROOM: u8 = 40;
pub const GOLD_BLOCK: u8 = 41;
pub const IRON_BLOCK: u8 = 42;
pub const DOUBLE_SLAB: u8 = 43;
pub const SLAB: u8 = 44;
pub const BRICK: u8 = 45;
pub const TNT: u8 = 46;
pub const BOOKSHELF: u8 = 47;
pub const MOSSY_COBBLESTONE: u8 = 48;
pub const OBSIDIAN: u8 = 49;
pub const TORCH: u8 = 50;
pub const FIRE: u8 = 51;
pub const SPAWNER: u8 = 52;
pub const WOOD_STAIR: u8 = 53;
pub const CHEST: u8 = 54;
pub const REDSTONE: u8 = 55;
pub const DIAMOND_ORE: u8 = 56;
pub const DIAMOND_BLOCK: u8 = 57;
pub const CRAFTING_TABLE: u8 = 58;
pub const WHEAT: u8 = 59;
pub const FARMLAND: u8 = 60;
pub const FURNACE: u8 = 61;
pub const FURNACE_LIT: u8 = 62;
pub const SIGN: u8 = 63;
pub const WOOD_DOOR: u8 = 64;
pub const LADDER: u8 = 65;
pub const RAIL: u8 = 66;
pub const COBBLESTONE_STAIR: u8 = 67;
pub const WALL_SIGN: u8 = 68;
pub const LEVER: u8 = 69;
pub const STONE_PRESSURE_PLATE: u8 = 70;
pub const IRON_DOOR: u8 = 71;
pub const WOOD_PRESSURE_PLATE: u8 = 72;
pub const REDSTONE_ORE: u8 = 73;
pub const REDSTONE_ORE_LIT: u8 = 74;
pub const REDSTONE_TORCH: u8 = 75;
pub const REDSTONE_TORCH_LIT: u8 = 76;
pub const BUTTON: u8 = 77;
pub const SNOW: u8 = 78;
pub const ICE: u8 = 79;
pub const SNOW_BLOCK: u8 = 80;
pub const CACTUS: u8 = 81;
pub const CLAY: u8 = 82;
pub const SUGAR_CANES: u8 = 83;
pub const JUKEBOX: u8 = 84;
pub const FENCE: u8 = 85;
pub const PUMPKIN: u8 = 86;
pub const NETHERRACK: u8 = 87;
pub const SOULSAND: u8 = 88;
pub const GLOWSTONE: u8 = 89;
pub const PORTAL: u8 = 90;
pub const PUMPKIN_LIT: u8 = 91;
pub const CAKE: u8 = 92;
pub const REPEATER: u8 = 93;
pub const REPEATER_LIT: u8 = 94;
pub const LOCKED_CHEST: u8 = 95;
pub const TRAPDOOR: u8 = 96;

pub mod material {
    pub fn is_opaque_cube(id: u8) -> bool {
        id != super::LEAVES && crate::registry::block(id).is_some_and(|b| b.opaque)
    }
    pub fn get_slipperiness(id: u8) -> f32 {
        if id == super::ICE {
            0.98
        } else {
            crate::content::kind(id).map_or(0.6, |kind| kind.slipperiness)
        }
    }
}
