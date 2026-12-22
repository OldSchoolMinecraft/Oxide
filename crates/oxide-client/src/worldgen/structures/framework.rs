//! Structure framework of Minecraft Beta 1.9 pre6, ported value for value.
//!
//! Ports `StructureBoundingBox`, `StructureComponent`, `StructureStart`, `MapGenBase`/`MapGenStructure`,
//! `WeightedRandom` (as used for loot), `ItemDoor.placeDoorBlock`, and the parts of `java.util.Random` and
//! `java.util.HashMap` (iteration order) the structure code depends on.
//!
//! Copied from the port that was checked value for value against the Java classes, and merged from its
//! four copies: the stronghold's `StructureComponent::center` and the fortress's three `Blocks` methods are
//! both here. `java.util.Random` is the client's `JavaRandom`, by the port's names (`JavaRandomExt`). The
//! ids are vanilla 1.9pre6's all the way through; what Oxide lacks is swapped where the world is written
//! (`super::LevelBlocks`, by `worldgen::substitute`). The order of every expression is the one that was
//! checked: nothing here is to be tidied.
#![allow(dead_code, clippy::all)]

use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------------------
// java.util.Random
// ---------------------------------------------------------------------------------------------------------

/// `java.util.Random`: the client's own, which is the same generator bit for bit. The port's copy is gone.
pub(crate) use crate::biome::JavaRandom;

/// The names the ported structure code calls `java.util.Random` by, over the client's `JavaRandom`.
pub trait JavaRandomExt {
    /// `Random.setSeed`.
    fn set_seed(&mut self, seed: i64);
    /// `Random.nextInt()`.
    fn next_int_raw(&mut self) -> i32;
    /// `Random.nextInt(bound)`; `bound` must be positive (Java throws otherwise, this panics).
    fn next_int(&mut self, bound: i32) -> i32;
    /// `Random.nextLong()`.
    fn next_long(&mut self) -> i64;
    /// `Random.nextFloat()`.
    fn next_float(&mut self) -> f32;
    /// `Random.nextDouble()`.
    fn next_double(&mut self) -> f64;
    /// `Random.nextBoolean()`.
    fn next_boolean(&mut self) -> bool;
}

impl JavaRandomExt for JavaRandom {
    fn set_seed(&mut self, seed: i64) {
        *self = JavaRandom::new(seed);
    }
    fn next_int_raw(&mut self) -> i32 {
        self.bits(32) as i32
    }
    fn next_int(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "Random.nextInt: bound must be positive");
        self.int(bound as u32) as i32
    }
    fn next_long(&mut self) -> i64 {
        self.long()
    }
    fn next_float(&mut self) -> f32 {
        self.float()
    }
    fn next_double(&mut self) -> f64 {
        self.double()
    }
    fn next_boolean(&mut self) -> bool {
        self.boolean()
    }
}

// ---------------------------------------------------------------------------------------------------------
// Block and item constants and tables (dumped from the vanilla classes, checked by tests/tables.rs)
// ---------------------------------------------------------------------------------------------------------

/// Vanilla 1.9pre6 block ids used by the framework itself.
pub mod block {
    pub const AIR: i32 = 0;
    pub const STONE: i32 = 1;
    pub const DIRT: i32 = 3;
    pub const COBBLESTONE: i32 = 4;
    pub const PLANKS: i32 = 5;
    pub const WEB: i32 = 30;
    pub const TORCH: i32 = 50;
    pub const MOB_SPAWNER: i32 = 52;
    pub const STAIRS_PLANKS: i32 = 53;
    pub const CHEST: i32 = 54;
    pub const DOOR_WOOD: i32 = 64;
    pub const LADDER: i32 = 65;
    pub const RAIL: i32 = 66;
    pub const STAIRS_COBBLESTONE: i32 = 67;
    pub const DOOR_IRON: i32 = 71;
    pub const BUTTON: i32 = 77;
    pub const FENCE: i32 = 85;
    /// `Block.stairsStoneBrickSmooth` (above 96: not in Beta 1.7.3).
    pub const STAIRS_STONE_BRICK: i32 = 109;
    /// `Block.field_40204_bD`, nether brick stairs (above 96: not in Beta 1.7.3).
    pub const STAIRS_NETHER_BRICK: i32 = 114;
}

/// `World.field_35472_c`: the world height; block reads outside `0..128` give air, writes are dropped.
pub const WORLD_HEIGHT: i32 = 128;
/// `World.field_35469_d`: the highest block y.
pub const WORLD_MAX_Y: i32 = 127;
/// `World.field_35470_e`: sea level minus one (`height / 2 - 1`).
pub const WORLD_SEA_LEVEL: i32 = 63;
/// `TileEntityChest.getSizeInventory`.
pub const CHEST_SLOTS: usize = 27;

/// `Block.opaqueCubeLookup` for ids 0..256, one bit each.
const OPAQUE_CUBE_BITS: [u64; 4] = [0x6703e60803eff0be, 0x0201409e8bd50600, 0, 0];
/// `World.isBlockNormalCube` (opaque material and `renderAsNormalBlock`) for ids 0..256, one bit each.
const NORMAL_CUBE_BITS: [u64; 4] = [0x6753ae0803ebf0be, 0x0201409e8bd50600, 0, 0];
/// `Item.itemsList[id].getItemStackLimit()` where it is not 64.
const STACK_LIMITS: &[(i32, i32)] = &[
    (256, 1), (257, 1), (258, 1), (259, 1), (261, 1), (267, 1), (268, 1), (269, 1), (270, 1), (271, 1),
    (272, 1), (273, 1), (274, 1), (275, 1), (276, 1), (277, 1), (278, 1), (279, 1), (282, 1), (283, 1),
    (284, 1), (285, 1), (286, 1), (290, 1), (291, 1), (292, 1), (293, 1), (294, 1), (298, 1), (299, 1),
    (300, 1), (301, 1), (302, 1), (303, 1), (304, 1), (305, 1), (306, 1), (307, 1), (308, 1), (309, 1),
    (310, 1), (311, 1), (312, 1), (313, 1), (314, 1), (315, 1), (316, 1), (317, 1), (323, 1), (324, 1),
    (325, 1), (326, 1), (327, 1), (328, 1), (329, 1), (330, 1), (332, 16), (333, 1), (335, 1), (342, 1),
    (343, 1), (344, 16), (346, 1), (354, 1), (355, 1), (358, 1), (359, 1), (368, 16), (373, 1), (2256, 1),
    (2257, 1), (2258, 1), (2259, 1), (2260, 1), (2261, 1), (2262, 1), (2263, 1), (2264, 1), (2265, 1),
    (2266, 1),
];

/// `Block.blocksList[id].blockMaterial.getIsLiquid()`: water and lava, flowing and still.
pub fn is_liquid(id: i32) -> bool {
    (8..=11).contains(&id)
}

/// `Block.opaqueCubeLookup[id]`. Leaves (18) count as opaque: the table is filled before fancy graphics apply.
pub fn is_opaque_cube(id: i32) -> bool {
    (0..256).contains(&id) && OPAQUE_CUBE_BITS[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// `World.isBlockNormalCube` for a block id.
pub fn is_normal_cube(id: i32) -> bool {
    (0..256).contains(&id) && NORMAL_CUBE_BITS[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// `Item.itemsList[id].getItemStackLimit()` for a 1.9pre6 item or block id.
pub fn item_stack_limit(id: i32) -> i32 {
    STACK_LIMITS.iter().find(|(item, _)| *item == id).map_or(64, |(_, limit)| *limit)
}

// ---------------------------------------------------------------------------------------------------------
// World access
// ---------------------------------------------------------------------------------------------------------

/// Block storage the structures read and write: `(id, metadata)` at world coordinates.
///
/// The framework never calls it with `y` outside `0..128`. `set` replaces any block, so an implementation
/// that keeps tile entities must drop the one at a position whose block is replaced (as `Chunk.setBlockID` does).
pub trait Blocks {
    fn get(&self, x: i32, y: i32, z: i32) -> (u8, u8);
    fn set(&mut self, x: i32, y: i32, z: i32, id: u8, meta: u8);
    /// `World.chunkExists` (fortress addition, used by the lava well of `ComponentNetherBridgeEntrance`):
    /// whether the chunk is loaded. Fluids only tick at once where every chunk within 8 blocks exists.
    fn chunk_exists(&self, _chunk_x: i32, _chunk_z: i32) -> bool {
        true
    }
    /// `World.rand.nextInt(bound)` (fortress addition): the world's unseeded `Random`, drawn by
    /// `BlockFlowing.updateTick` when a lava block is about to thin out. Vanilla is not reproducible here.
    fn world_rand_next_int(&mut self, _bound: i32) -> i32 {
        0
    }
    /// `World.scheduleBlockUpdate` outside immediate mode (fortress addition): block `id` at the position
    /// asks for `Block.updateTick` in `delay` ticks. Only called where the chunks within 8 blocks exist.
    fn schedule_block_update(&mut self, _x: i32, _y: i32, _z: i32, _id: i32, _delay: i32) {}
    /// The `World` sea level field (63 in Java). Oxide's addition: a world of other rules has its own.
    fn sea_level(&self) -> i32 {
        WORLD_SEA_LEVEL
    }
}

/// `ItemStack`: item id, stack size, damage value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemStack {
    pub id: i32,
    pub count: i32,
    pub damage: i32,
}

/// Receiver of the tile entities the structures create. Each call follows the `Blocks::set` of its block.
pub trait TileSink {
    /// A chest (block 54) placed at this position with these slot contents (`TileEntityChest`).
    fn chest(&mut self, x: i32, y: i32, z: i32, slots: &[Option<ItemStack>; CHEST_SLOTS]);
    /// A mob spawner (block 52) placed at this position (`TileEntityMobSpawner.setMobID`).
    fn spawner(&mut self, x: i32, y: i32, z: i32, mob: &str);
}

/// The part of `World` the structures use, over a [`Blocks`] and a [`TileSink`].
pub struct World<'a> {
    pub blocks: &'a mut dyn Blocks,
    pub tiles: &'a mut dyn TileSink,
}

impl<'a> World<'a> {
    /// Wraps the block storage and tile entity sink.
    pub fn new(blocks: &'a mut dyn Blocks, tiles: &'a mut dyn TileSink) -> Self {
        Self { blocks, tiles }
    }
    /// `World.getBlockId`: air outside `0..128`.
    pub fn get_block_id(&self, x: i32, y: i32, z: i32) -> i32 {
        if !(0..WORLD_HEIGHT).contains(&y) {
            return 0;
        }
        i32::from(self.blocks.get(x, y, z).0)
    }
    /// `World.getBlockMetadata`: 0 outside `0..128`.
    pub fn get_block_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        if !(0..WORLD_HEIGHT).contains(&y) {
            return 0;
        }
        i32::from(self.blocks.get(x, y, z).1)
    }
    /// `World.isAirBlock`.
    pub fn is_air_block(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block_id(x, y, z) == 0
    }
    /// `World.getBlockMaterial(x, y, z).getIsLiquid()`.
    pub fn is_liquid(&self, x: i32, y: i32, z: i32) -> bool {
        is_liquid(self.get_block_id(x, y, z))
    }
    /// `World.isBlockNormalCube`.
    pub fn is_block_normal_cube(&self, x: i32, y: i32, z: i32) -> bool {
        is_normal_cube(self.get_block_id(x, y, z))
    }
    /// `World.setBlockAndMetadata` (also stands for `setBlockWithNotify`/`setBlockAndMetadataWithNotify`:
    /// no neighbour updates are run). Returns false outside `0..128`.
    pub fn set_block_and_metadata(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        if !(0..WORLD_HEIGHT).contains(&y) {
            return false;
        }
        self.blocks.set(x, y, z, id as u8, (meta & 15) as u8);
        true
    }
}

// ---------------------------------------------------------------------------------------------------------
// StructureBoundingBox
// ---------------------------------------------------------------------------------------------------------

/// `StructureBoundingBox`: an inclusive block box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureBoundingBox {
    pub min_x: i32,
    pub min_y: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_z: i32,
}

impl StructureBoundingBox {
    /// `StructureBoundingBox(int, int, int, int, int, int)`.
    pub fn new(min_x: i32, min_y: i32, min_z: i32, max_x: i32, max_y: i32, max_z: i32) -> Self {
        Self { min_x, min_y, min_z, max_x, max_y, max_z }
    }
    /// `StructureBoundingBox(int, int, int, int)`: a column box, y from 0 to 65536.
    pub fn new_xz(min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> Self {
        Self { min_x, min_y: 0, min_z, max_x, max_y: 65536, max_z }
    }
    /// `StructureBoundingBox.getNewBoundingBox`: the inverted box that any `resize_bounding_box_to` replaces.
    pub fn get_new_bounding_box() -> Self {
        Self::new(i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN)
    }
    /// `StructureBoundingBox.getComponentToAddBoundingBox`: the box of a piece of size `(sx, sy, sz)` whose
    /// local origin offset by `(ox, oy, oz)` sits at `(x, y, z)`, facing `mode`.
    #[allow(clippy::too_many_arguments)]
    pub fn get_component_to_add_bounding_box(
        x: i32,
        y: i32,
        z: i32,
        ox: i32,
        oy: i32,
        oz: i32,
        sx: i32,
        sy: i32,
        sz: i32,
        mode: i32,
    ) -> Self {
        match mode {
            1 => Self::new(x - sz + 1 + oz, y + oy, z + ox, x + oz, y + sy - 1 + oy, z + sx - 1 + ox),
            2 => Self::new(x + ox, y + oy, z - sz + 1 + oz, x + sx - 1 + ox, y + sy - 1 + oy, z + oz),
            3 => Self::new(x + oz, y + oy, z + ox, x + sz - 1 + oz, y + sy - 1 + oy, z + sx - 1 + ox),
            _ => Self::new(x + ox, y + oy, z + oz, x + sx - 1 + ox, y + sy - 1 + oy, z + sz - 1 + oz),
        }
    }
    /// `StructureBoundingBox.intersectsWith`.
    pub fn intersects_with(&self, other: &Self) -> bool {
        self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_z >= other.min_z
            && self.min_z <= other.max_z
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
    }
    /// `StructureBoundingBox.isInsideStructureBB`: overlap with a column box.
    pub fn is_inside_structure_bb(&self, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> bool {
        self.max_x >= min_x && self.min_x <= max_x && self.max_z >= min_z && self.min_z <= max_z
    }
    /// `StructureBoundingBox.resizeBoundingBoxTo`: grows to cover `other`.
    pub fn resize_bounding_box_to(&mut self, other: &Self) {
        self.min_x = self.min_x.min(other.min_x);
        self.min_y = self.min_y.min(other.min_y);
        self.min_z = self.min_z.min(other.min_z);
        self.max_x = self.max_x.max(other.max_x);
        self.max_y = self.max_y.max(other.max_y);
        self.max_z = self.max_z.max(other.max_z);
    }
    /// `StructureBoundingBox.offset`.
    pub fn offset(&mut self, x: i32, y: i32, z: i32) {
        self.min_x = self.min_x.wrapping_add(x);
        self.min_y = self.min_y.wrapping_add(y);
        self.min_z = self.min_z.wrapping_add(z);
        self.max_x = self.max_x.wrapping_add(x);
        self.max_y = self.max_y.wrapping_add(y);
        self.max_z = self.max_z.wrapping_add(z);
    }
    /// `StructureBoundingBox.isVecInside`.
    pub fn is_vec_inside(&self, x: i32, y: i32, z: i32) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z && y >= self.min_y && y <= self.max_y
    }
    /// `StructureBoundingBox.getXSize`.
    pub fn get_x_size(&self) -> i32 {
        self.max_x.wrapping_sub(self.min_x).wrapping_add(1)
    }
    /// `StructureBoundingBox.getYSize`.
    pub fn get_y_size(&self) -> i32 {
        self.max_y.wrapping_sub(self.min_y).wrapping_add(1)
    }
    /// `StructureBoundingBox.getZSize`.
    pub fn get_z_size(&self) -> i32 {
        self.max_z.wrapping_sub(self.min_z).wrapping_add(1)
    }
    /// `StructureBoundingBox.func_40597_e`: centre x.
    pub fn center_x(&self) -> i32 {
        self.min_x + self.get_x_size() / 2
    }
    /// `StructureBoundingBox.func_40596_f`: centre y.
    pub fn center_y(&self) -> i32 {
        self.min_y + self.get_y_size() / 2
    }
    /// `StructureBoundingBox.func_40598_g`: centre z.
    pub fn center_z(&self) -> i32 {
        self.min_z + self.get_z_size() / 2
    }
}

// ---------------------------------------------------------------------------------------------------------
// StructureComponent
// ---------------------------------------------------------------------------------------------------------

/// `StructurePieceTreasure`: one weighted loot entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructurePieceTreasure {
    /// `field_35596_a`: item (or block) id.
    pub item_id: i32,
    /// `field_35594_b`: damage value.
    pub damage: i32,
    /// `field_35595_c`: smallest count.
    pub min: i32,
    /// `field_35593_e`: largest count.
    pub max: i32,
    /// `WeightedRandomChoice.field_35590_d`: weight.
    pub weight: i32,
}

impl StructurePieceTreasure {
    /// `StructurePieceTreasure(id, damage, min, max, weight)`.
    pub const fn new(item_id: i32, damage: i32, min: i32, max: i32, weight: i32) -> Self {
        Self { item_id, damage, min, max, weight }
    }
}

/// `StructurePieceBlockSelector`: picks the block of each position of a randomized fill.
pub trait StructurePieceBlockSelector {
    /// `StructurePieceBlockSelector.selectBlocks` followed by `getSelectedBlockId`/`getSelectedBlockMetaData`:
    /// returns `(id, metadata)` for local position `(x, y, z)`; `edge` is true on the faces of the filled box.
    fn select_blocks(&mut self, rand: &mut JavaRandom, x: i32, y: i32, z: i32, edge: bool) -> (i32, i32);
}

/// The fields of `StructureComponent` with all of its helpers. Pieces embed it and use local coordinates:
/// `x` across, `y` up from the box floor, `z` along the facing direction `coord_base_mode`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentBase {
    /// `StructureComponent.boundingBox`.
    pub bounding_box: StructureBoundingBox,
    /// `StructureComponent.coordBaseMode`: 0 = +z, 1 = -x, 2 = -z, 3 = +x, -1 = local coordinates are world
    /// coordinates (the constructor default).
    pub coord_base_mode: i32,
    /// `StructureComponent.field_35026_i`: the generation depth of the piece.
    pub component_type: i32,
}

impl ComponentBase {
    /// `StructureComponent(int)` plus the assignments every piece constructor makes.
    pub fn new(component_type: i32, coord_base_mode: i32, bounding_box: StructureBoundingBox) -> Self {
        Self { bounding_box, coord_base_mode, component_type }
    }

    /// `StructureComponent.func_40008_a_`: the centre of the box as a `ChunkPosition`.
    pub fn center(&self) -> (i32, i32, i32) {
        (self.bounding_box.center_x(), self.bounding_box.center_y(), self.bounding_box.center_z())
    }

    /// `StructureComponent.isLiquidInStructureBoundingBox`: scans the shell of the box grown by one, clipped
    /// to `clip`, for water or lava.
    pub fn is_liquid_in_structure_bounding_box(&self, world: &World, clip: &StructureBoundingBox) -> bool {
        let bb = &self.bounding_box;
        let x0 = (bb.min_x - 1).max(clip.min_x);
        let y0 = (bb.min_y - 1).max(clip.min_y);
        let z0 = (bb.min_z - 1).max(clip.min_z);
        let x1 = (bb.max_x + 1).min(clip.max_x);
        let y1 = (bb.max_y + 1).min(clip.max_y);
        let z1 = (bb.max_z + 1).min(clip.max_z);
        for x in x0..=x1 {
            for z in z0..=z1 {
                if world.is_liquid(x, y0, z) || world.is_liquid(x, y1, z) {
                    return true;
                }
            }
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                if world.is_liquid(x, y, z0) || world.is_liquid(x, y, z1) {
                    return true;
                }
            }
        }
        for z in z0..=z1 {
            for y in y0..=y1 {
                if world.is_liquid(x0, y, z) || world.is_liquid(x1, y, z) {
                    return true;
                }
            }
        }
        false
    }

    /// `StructureComponent.getXWithOffset`: world x of local `(x, z)`.
    pub fn get_x_with_offset(&self, x: i32, z: i32) -> i32 {
        match self.coord_base_mode {
            0 | 2 => self.bounding_box.min_x + x,
            1 => self.bounding_box.max_x - z,
            3 => self.bounding_box.min_x + z,
            _ => x,
        }
    }

    /// `StructureComponent.getYWithOffset`: world y of local `y`.
    pub fn get_y_with_offset(&self, y: i32) -> i32 {
        if self.coord_base_mode == -1 {
            y
        } else {
            y + self.bounding_box.min_y
        }
    }

    /// `StructureComponent.getZWithOffset`: world z of local `(x, z)`.
    pub fn get_z_with_offset(&self, x: i32, z: i32) -> i32 {
        match self.coord_base_mode {
            0 => self.bounding_box.min_z + z,
            1 | 3 => self.bounding_box.min_z + x,
            2 => self.bounding_box.max_z - z,
            _ => z,
        }
    }

    /// `StructureComponent.func_35009_c`: turns the metadata of a rail, door, stair, ladder or button written
    /// for facing 2 into the metadata for this piece's facing. Other blocks keep their metadata.
    pub fn get_metadata_with_offset(&self, id: i32, meta: i32) -> i32 {
        let mode = self.coord_base_mode;
        if id == block::RAIL {
            if mode == 1 || mode == 3 {
                return if meta == 1 { 0 } else { 1 };
            }
        } else if id == block::DOOR_WOOD || id == block::DOOR_IRON {
            if mode == 0 {
                if meta == 0 {
                    return 2;
                }
                if meta == 2 {
                    return 0;
                }
            } else {
                if mode == 1 {
                    return (meta + 1) & 3;
                }
                if mode == 3 {
                    return (meta + 3) & 3;
                }
            }
        } else if id == block::STAIRS_COBBLESTONE
            || id == block::STAIRS_PLANKS
            || id == block::STAIRS_NETHER_BRICK
            || id == block::STAIRS_STONE_BRICK
        {
            let table: Option<[i32; 4]> = match mode {
                0 => Some([0, 1, 3, 2]),
                1 => Some([2, 3, 0, 1]),
                3 => Some([2, 3, 1, 0]),
                _ => None,
            };
            if let Some(table) = table {
                if (0..4).contains(&meta) {
                    return table[meta as usize];
                }
            }
        } else if id == block::LADDER {
            match (mode, meta) {
                (0, 2) => return 3,
                (0, 3) => return 2,
                (1, 2) => return 4,
                (1, 3) => return 5,
                (1, 4) => return 2,
                (1, 5) => return 3,
                (3, 2) => return 5,
                (3, 3) => return 4,
                (3, 4) => return 2,
                (3, 5) => return 3,
                _ => {}
            }
        } else if id == block::BUTTON {
            match (mode, meta) {
                (0, 3) => return 4,
                (0, 4) => return 3,
                (1, 3) => return 1,
                (1, 4) => return 2,
                (1, 2) => return 3,
                (1, 1) => return 4,
                (3, 3) => return 2,
                (3, 4) => return 1,
                (3, 2) => return 3,
                (3, 1) => return 4,
                _ => {}
            }
        }
        meta
    }

    /// `StructureComponent.placeBlockAtCurrentPosition`: sets the block at local `(x, y, z)` if inside `clip`.
    #[allow(clippy::too_many_arguments)]
    pub fn place_block_at_current_position(
        &self,
        world: &mut World,
        id: i32,
        meta: i32,
        x: i32,
        y: i32,
        z: i32,
        clip: &StructureBoundingBox,
    ) {
        let wx = self.get_x_with_offset(x, z);
        let wy = self.get_y_with_offset(y);
        let wz = self.get_z_with_offset(x, z);
        if clip.is_vec_inside(wx, wy, wz) {
            world.set_block_and_metadata(wx, wy, wz, id, meta);
        }
    }

    /// `StructureComponent.getBlockIdAtCurrentPosition`: the block id at local `(x, y, z)`, 0 outside `clip`.
    pub fn get_block_id_at_current_position(
        &self,
        world: &World,
        x: i32,
        y: i32,
        z: i32,
        clip: &StructureBoundingBox,
    ) -> i32 {
        let wx = self.get_x_with_offset(x, z);
        let wy = self.get_y_with_offset(y);
        let wz = self.get_z_with_offset(x, z);
        if !clip.is_vec_inside(wx, wy, wz) {
            0
        } else {
            world.get_block_id(wx, wy, wz)
        }
    }

    /// `StructureComponent.fillWithBlocks`: fills the local box, `edge_id` on its faces and `inner_id` inside,
    /// metadata 0; with `only_non_air` positions holding air (or outside `clip`) are left alone.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_with_blocks(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        edge_id: i32,
        inner_id: i32,
        only_non_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if !only_non_air || self.get_block_id_at_current_position(world, x, y, z, clip) != 0 {
                        if y != y0 && y != y1 && x != x0 && x != x1 && z != z0 && z != z1 {
                            self.place_block_at_current_position(world, inner_id, 0, x, y, z, clip);
                        } else {
                            self.place_block_at_current_position(world, edge_id, 0, x, y, z, clip);
                        }
                    }
                }
            }
        }
    }

    /// `StructureComponent.fillWithRandomizedBlocks`: fills the local box with what `selector` picks. The
    /// selector runs (and draws random numbers) for positions outside `clip` too.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_with_randomized_blocks(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        only_non_air: bool,
        rand: &mut JavaRandom,
        selector: &mut dyn StructurePieceBlockSelector,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if !only_non_air || self.get_block_id_at_current_position(world, x, y, z, clip) != 0 {
                        let edge = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                        let (id, meta) = selector.select_blocks(rand, x, y, z, edge);
                        self.place_block_at_current_position(world, id, meta, x, y, z, clip);
                    }
                }
            }
        }
    }

    /// `StructureComponent.randomlyFillWithBlocks`: `fill_with_blocks` where each position is filled with
    /// probability `chance` (`nextFloat() <= chance`, drawn for every position, before the air test).
    #[allow(clippy::too_many_arguments)]
    pub fn randomly_fill_with_blocks(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        rand: &mut JavaRandom,
        chance: f32,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        edge_id: i32,
        inner_id: i32,
        only_non_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if rand.next_float() <= chance
                        && (!only_non_air || self.get_block_id_at_current_position(world, x, y, z, clip) != 0)
                    {
                        if y != y0 && y != y1 && x != x0 && x != x1 && z != z0 && z != z1 {
                            self.place_block_at_current_position(world, inner_id, 0, x, y, z, clip);
                        } else {
                            self.place_block_at_current_position(world, edge_id, 0, x, y, z, clip);
                        }
                    }
                }
            }
        }
    }

    /// `StructureComponent.randomlyPlaceBlock`: places the block with probability `chance`
    /// (`nextFloat() < chance`, drawn whether or not the position is inside `clip`).
    #[allow(clippy::too_many_arguments)]
    pub fn randomly_place_block(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        rand: &mut JavaRandom,
        chance: f32,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        meta: i32,
    ) {
        if rand.next_float() < chance {
            self.place_block_at_current_position(world, id, meta, x, y, z, clip);
        }
    }

    /// `StructureComponent.randomlyRareFillWithBlocks`: fills the upper half ellipsoid (a dome) inscribed in
    /// the local box; the arithmetic is in `float` as in Java.
    #[allow(clippy::too_many_arguments)]
    pub fn randomly_rare_fill_with_blocks(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        id: i32,
        only_non_air: bool,
    ) {
        let size_x = (x1 - x0 + 1) as f32;
        let size_y = (y1 - y0 + 1) as f32;
        let size_z = (z1 - z0 + 1) as f32;
        let center_x = x0 as f32 + size_x / 2.0;
        let center_z = z0 as f32 + size_z / 2.0;
        for y in y0..=y1 {
            let dy = (y - y0) as f32 / size_y;
            for x in x0..=x1 {
                let dx = (x as f32 - center_x) / (size_x * 0.5);
                for z in z0..=z1 {
                    let dz = (z as f32 - center_z) / (size_z * 0.5);
                    if !only_non_air || self.get_block_id_at_current_position(world, x, y, z, clip) != 0 {
                        let distance = dx * dx + dy * dy + dz * dz;
                        if distance <= 1.05 {
                            self.place_block_at_current_position(world, id, 0, x, y, z, clip);
                        }
                    }
                }
            }
        }
    }

    /// `StructureComponent.clearCurrentPositionBlocksUpwards`: clears the column from local `(x, y, z)` up to
    /// the first air block (below y 127).
    pub fn clear_current_position_blocks_upwards(
        &self,
        world: &mut World,
        x: i32,
        y: i32,
        z: i32,
        clip: &StructureBoundingBox,
    ) {
        let wx = self.get_x_with_offset(x, z);
        let mut wy = self.get_y_with_offset(y);
        let wz = self.get_z_with_offset(x, z);
        if clip.is_vec_inside(wx, wy, wz) {
            while !world.is_air_block(wx, wy, wz) && wy < WORLD_MAX_Y {
                world.set_block_and_metadata(wx, wy, wz, 0, 0);
                wy += 1;
            }
        }
    }

    /// `StructureComponent.fillCurrentPositionBlocksDownwards`: fills the column from local `(x, y, z)` down
    /// through air and liquid (above y 1).
    #[allow(clippy::too_many_arguments)]
    pub fn fill_current_position_blocks_downwards(
        &self,
        world: &mut World,
        id: i32,
        meta: i32,
        x: i32,
        y: i32,
        z: i32,
        clip: &StructureBoundingBox,
    ) {
        let wx = self.get_x_with_offset(x, z);
        let mut wy = self.get_y_with_offset(y);
        let wz = self.get_z_with_offset(x, z);
        if clip.is_vec_inside(wx, wy, wz) {
            while (world.is_air_block(wx, wy, wz) || world.is_liquid(wx, wy, wz)) && wy > 1 {
                world.set_block_and_metadata(wx, wy, wz, id, meta);
                wy -= 1;
            }
        }
    }

    /// `StructureComponent.createTreasureChestAtCurrentPosition`: places a chest (metadata 0) with `count`
    /// loot rolls at local `(x, y, z)` unless the position is outside `clip` or already holds a chest.
    /// Returns the world position and slots of the chest it made, after reporting them to the sink.
    #[allow(clippy::too_many_arguments)]
    pub fn create_treasure_chest_at_current_position(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        loot: &[StructurePieceTreasure],
        count: i32,
    ) -> Option<((i32, i32, i32), [Option<ItemStack>; CHEST_SLOTS])> {
        let wx = self.get_x_with_offset(x, z);
        let wy = self.get_y_with_offset(y);
        let wz = self.get_z_with_offset(x, z);
        if clip.is_vec_inside(wx, wy, wz) && world.get_block_id(wx, wy, wz) != block::CHEST {
            // World.setBlockWithNotify fails outside 0..128, leaving no tile entity to fill.
            if !world.set_block_and_metadata(wx, wy, wz, block::CHEST, 0) {
                return None;
            }
            let slots = fill_treasure_chest_with_loot(rand, loot, count);
            world.tiles.chest(wx, wy, wz, &slots);
            return Some(((wx, wy, wz), slots));
        }
        None
    }

    /// The mob spawner placement written inline in the pieces (`setBlockWithNotify(mobSpawner)` then
    /// `TileEntityMobSpawner.setMobID`), at a world position the caller has already checked against its clip.
    pub fn place_mob_spawner(world: &mut World, wx: i32, wy: i32, wz: i32, mob: &str) {
        if world.set_block_and_metadata(wx, wy, wz, block::MOB_SPAWNER, 0) {
            world.tiles.spawner(wx, wy, wz, mob);
        }
    }

    /// `StructureComponent.placeDoorAtCurrentPosition`: a wooden door at local `(x, y, z)` facing `direction`
    /// (already turned with `get_metadata_with_offset(DOOR_WOOD, ..)` by the caller, as in vanilla).
    #[allow(clippy::too_many_arguments)]
    pub fn place_door_at_current_position(
        &self,
        world: &mut World,
        clip: &StructureBoundingBox,
        _rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        direction: i32,
    ) {
        let wx = self.get_x_with_offset(x, z);
        let wy = self.get_y_with_offset(y);
        let wz = self.get_z_with_offset(x, z);
        if clip.is_vec_inside(wx, wy, wz) {
            place_door_block(world, wx, wy, wz, direction, block::DOOR_WOOD);
        }
    }
}

/// `WeightedRandom.func_35735_a` over loot entries: one weighted pick. `None` only if the weights are bad.
pub fn weighted_random_choice<'a>(
    rand: &mut JavaRandom,
    choices: &'a [StructurePieceTreasure],
) -> Option<&'a StructurePieceTreasure> {
    let total: i32 = choices.iter().map(|choice| choice.weight).sum();
    assert!(total > 0, "WeightedRandom: IllegalArgumentException");
    let mut roll = rand.next_int(total);
    for choice in choices {
        roll -= choice.weight;
        if roll < 0 {
            return Some(choice);
        }
    }
    None
}

/// `StructureComponent.fillTreasureChestWithLoot`: `count` rolls, each put in a random slot (overwriting what
/// is there); a count above the item's stack limit is spread as single items over that many random slots.
pub fn fill_treasure_chest_with_loot(
    rand: &mut JavaRandom,
    loot: &[StructurePieceTreasure],
    count: i32,
) -> [Option<ItemStack>; CHEST_SLOTS] {
    let mut slots = [None; CHEST_SLOTS];
    for _ in 0..count {
        let entry = *weighted_random_choice(rand, loot).expect("WeightedRandom returned null");
        let amount = entry.min + rand.next_int(entry.max - entry.min + 1);
        if item_stack_limit(entry.item_id) >= amount {
            let slot = rand.next_int(CHEST_SLOTS as i32) as usize;
            slots[slot] = Some(ItemStack { id: entry.item_id, count: amount, damage: entry.damage });
        } else {
            for _ in 0..amount {
                let slot = rand.next_int(CHEST_SLOTS as i32) as usize;
                slots[slot] = Some(ItemStack { id: entry.item_id, count: 1, damage: entry.damage });
            }
        }
    }
    slots
}

/// `ItemDoor.placeDoorBlock`: the two halves of a door, hinge side chosen from the neighbours.
pub fn place_door_block(world: &mut World, x: i32, y: i32, z: i32, direction: i32, door_id: i32) {
    let mut direction = direction;
    let (dx, dz) = match direction {
        0 => (0, 1),
        1 => (-1, 0),
        2 => (0, -1),
        3 => (1, 0),
        _ => (0, 0),
    };
    let left = i32::from(world.is_block_normal_cube(x - dx, y, z - dz))
        + i32::from(world.is_block_normal_cube(x - dx, y + 1, z - dz));
    let right = i32::from(world.is_block_normal_cube(x + dx, y, z + dz))
        + i32::from(world.is_block_normal_cube(x + dx, y + 1, z + dz));
    let door_left =
        world.get_block_id(x - dx, y, z - dz) == door_id || world.get_block_id(x - dx, y + 1, z - dz) == door_id;
    let door_right =
        world.get_block_id(x + dx, y, z + dz) == door_id || world.get_block_id(x + dx, y + 1, z + dz) == door_id;
    let mirrored = (door_left && !door_right) || right > left;
    if mirrored {
        direction = (direction - 1) & 3;
        direction += 4;
    }
    world.set_block_and_metadata(x, y, z, door_id, direction);
    world.set_block_and_metadata(x, y + 1, z, door_id, direction + 8);
}

/// A structure piece: `StructureComponent` as the framework sees it once the structure is laid out.
/// (`buildComponent` is not part of it: each structure lays its pieces out with its own typed list.)
pub trait StructureComponent: Send {
    /// The simple name of the Java class this piece ports (for dumps and debugging).
    fn class_name(&self) -> &'static str;
    /// The embedded `StructureComponent` fields.
    fn base(&self) -> &ComponentBase;
    /// The embedded `StructureComponent` fields, mutable (the start shifts every box vertically).
    fn base_mut(&mut self) -> &mut ComponentBase;
    /// `StructureComponent.addComponentParts`: writes the part of the piece inside `clip`. Returning false
    /// removes the piece from its structure for good.
    fn add_component_parts(&mut self, world: &mut World, rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool;
    /// `StructureComponent.func_40008_a_`: the position `find_nearest` reports for the piece, the centre of
    /// its box unless the class overrides it (`ComponentStrongholdStairs2` answers with its portal room).
    fn center(&self) -> (i32, i32, i32) {
        self.base().center()
    }
}

/// `StructureComponent.getIntersectingStructureComponent`: the index of the first piece (in list order)
/// whose box intersects `bb`.
pub fn get_intersecting_structure_component<'a, I>(boxes: I, bb: &StructureBoundingBox) -> Option<usize>
where
    I: IntoIterator<Item = &'a StructureBoundingBox>,
{
    boxes.into_iter().position(|other| other.intersects_with(bb))
}

// ---------------------------------------------------------------------------------------------------------
// StructureStart
// ---------------------------------------------------------------------------------------------------------

/// `StructureStart`: a laid out structure, its pieces in creation order.
pub struct StructureStart {
    /// `StructureStart.components`.
    pub components: Vec<Box<dyn StructureComponent>>,
    /// `StructureStart.boundingBox`.
    pub bounding_box: StructureBoundingBox,
    /// `StructureStart.isSizeableStructure`: false makes the generator ignore the structure.
    pub sizeable: bool,
}

impl StructureStart {
    /// A start holding `components`, its box computed with `update_bounding_box`.
    pub fn new(components: Vec<Box<dyn StructureComponent>>) -> Self {
        let mut start = Self { components, bounding_box: StructureBoundingBox::get_new_bounding_box(), sizeable: true };
        start.update_bounding_box();
        start
    }

    /// `StructureStart.generateStructure`: builds every piece touching `clip`, dropping those that refuse.
    pub fn generate_structure(&mut self, world: &mut World, rand: &mut JavaRandom, clip: &StructureBoundingBox) {
        let mut index = 0;
        while index < self.components.len() {
            let piece = &mut self.components[index];
            if piece.base().bounding_box.intersects_with(clip) && !piece.add_component_parts(world, rand, clip) {
                self.components.remove(index);
            } else {
                index += 1;
            }
        }
    }

    /// `StructureStart.updateBoundingBox`: the union of the piece boxes.
    pub fn update_bounding_box(&mut self) {
        self.bounding_box = StructureBoundingBox::get_new_bounding_box();
        for piece in &self.components {
            self.bounding_box.resize_bounding_box_to(&piece.base().bounding_box);
        }
    }

    /// `StructureStart.markAvailableHeight`: moves the structure so its top is at a random height that keeps
    /// it `margin` blocks under sea level (world sea level field 63; here the world's own, `sea_level`).
    pub fn mark_available_height(&mut self, rand: &mut JavaRandom, sea_level: i32, margin: i32) {
        let limit = sea_level - margin;
        let mut top = self.bounding_box.get_y_size() + 1;
        if top < limit {
            top += rand.next_int(limit - top);
        }
        let shift = top - self.bounding_box.max_y;
        self.offset_y(shift);
    }

    /// `StructureStart.func_40559_a`: moves the structure so its floor is at a random height in `min..=max`
    /// that keeps its top at or under `max`.
    pub fn set_random_height(&mut self, rand: &mut JavaRandom, min: i32, max: i32) {
        let room = max - min + 1 - self.bounding_box.get_y_size();
        let floor = if room > 1 { min + rand.next_int(room) } else { min };
        let shift = floor - self.bounding_box.min_y;
        self.offset_y(shift);
    }

    /// The shared tail of `markAvailableHeight` and `func_40559_a`: shifts the start and every piece.
    fn offset_y(&mut self, shift: i32) {
        self.bounding_box.offset(0, shift, 0);
        for piece in &mut self.components {
            piece.base_mut().bounding_box.offset(0, shift, 0);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------
// java.util.HashMap<Long, V> iteration order
// ---------------------------------------------------------------------------------------------------------

/// A map from `Long` keys that iterates in the order of `java.util.HashMap` (Java 8 and later):
/// `MapGenStructure.coordMap`. Vanilla builds pieces in `coordMap.values()` order with one shared `Random`,
/// so the order is part of the output wherever two structures of a kind meet in a chunk.
///
/// Exact as long as no bucket has been turned into a tree (nine keys in one bucket of a table of 64 or more);
/// [`JavaLongHashMap::treeified`] tells if that ever happened.
pub struct JavaLongHashMap<V> {
    entries: Vec<(i64, V)>,
    index: HashMap<i64, usize>,
    table: Vec<Vec<usize>>,
    /// True once Java would have treeified a bucket: from then on the iteration order may differ from Java's.
    pub treeified: bool,
}

impl<V> Default for JavaLongHashMap<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> JavaLongHashMap<V> {
    /// `new HashMap()`.
    pub fn new() -> Self {
        Self { entries: Vec::new(), index: HashMap::new(), table: Vec::new(), treeified: false }
    }

    /// `HashMap.hash(Long.valueOf(key))`.
    fn hash(key: i64) -> u32 {
        let h = (key ^ ((key as u64) >> 32) as i64) as u32;
        h ^ (h >> 16)
    }

    /// `HashMap.resize`: doubles the table; each bucket splits in two keeping its order.
    fn resize(&mut self) {
        let capacity = if self.table.is_empty() { 16 } else { self.table.len() * 2 };
        let mut table = vec![Vec::new(); capacity];
        for bucket in &self.table {
            for &entry in bucket {
                table[Self::hash(self.entries[entry].0) as usize & (capacity - 1)].push(entry);
            }
        }
        self.table = table;
    }

    /// `HashMap.containsKey`.
    pub fn contains_key(&self, key: i64) -> bool {
        self.index.contains_key(&key)
    }

    /// `HashMap.get`.
    pub fn get(&self, key: i64) -> Option<&V> {
        self.index.get(&key).map(|&entry| &self.entries[entry].1)
    }

    /// `HashMap.put`: a known key keeps its place in the iteration order.
    pub fn put(&mut self, key: i64, value: V) {
        if let Some(&entry) = self.index.get(&key) {
            self.entries[entry].1 = value;
            return;
        }
        if self.table.is_empty() {
            self.resize();
        }
        let entry = self.entries.len();
        self.entries.push((key, value));
        self.index.insert(key, entry);
        let bucket = Self::hash(key) as usize & (self.table.len() - 1);
        self.table[bucket].push(entry);
        if self.table[bucket].len() > 8 {
            // HashMap.treeifyBin: small tables grow instead of treeifying.
            if self.table.len() < 64 {
                self.resize();
            } else {
                self.treeified = true;
            }
        }
        if self.entries.len() > self.table.len() / 4 * 3 {
            self.resize();
        }
    }

    /// `HashMap.size`.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `HashMap.isEmpty`.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry indices in `HashMap` iteration order, for use with `key_at`/`value_at`/`value_at_mut`.
    pub fn order(&self) -> Vec<usize> {
        self.table.iter().flatten().copied().collect()
    }

    /// The key of an entry index from `order`.
    pub fn key_at(&self, entry: usize) -> i64 {
        self.entries[entry].0
    }

    /// The value of an entry index from `order`.
    pub fn value_at(&self, entry: usize) -> &V {
        &self.entries[entry].1
    }

    /// The value of an entry index from `order`, mutable.
    pub fn value_at_mut(&mut self, entry: usize) -> &mut V {
        &mut self.entries[entry].1
    }
}

// ---------------------------------------------------------------------------------------------------------
// MapGenBase / MapGenStructure
// ---------------------------------------------------------------------------------------------------------

/// `ChunkCoordIntPair.chunkXZ2Int`: the `coordMap` key of a chunk.
pub fn chunk_xz_to_int(chunk_x: i32, chunk_z: i32) -> i64 {
    (i64::from(chunk_x) & 0xffff_ffff) | ((i64::from(chunk_z) & 0xffff_ffff) << 32)
}

/// The two abstract methods of `MapGenStructure`, implemented once per kind of structure.
pub trait StructureKind {
    /// `MapGenStructure.canSpawnStructureAtCoords`: whether a structure starts in this chunk. `rand` is the
    /// generator's `Random`, seeded for the chunk and advanced by one `nextInt()`.
    fn can_spawn_structure_at_coords(
        &mut self,
        world_seed: i64,
        rand: &mut JavaRandom,
        chunk_x: i32,
        chunk_z: i32,
    ) -> bool;
    /// `MapGenStructure.getStructureStart`: lays the structure out, continuing with the same `rand`.
    fn get_structure_start(
        &mut self,
        world_seed: i64,
        rand: &mut JavaRandom,
        chunk_x: i32,
        chunk_z: i32,
    ) -> StructureStart;
    /// `MapGenStructure.func_40482_a`: fixed positions to fall back on in `find_nearest` (strongholds).
    fn fixed_positions(&self) -> Option<Vec<(i32, i32, i32)>> {
        None
    }
}

/// `MapGenStructure` (with `MapGenBase.generate`): finds the structures starting near generated chunks,
/// remembers them for good, and builds them chunk by chunk.
pub struct MapGenStructure<K: StructureKind> {
    /// The concrete generator (`MapGenMineshaft`, ...).
    pub kind: K,
    /// `MapGenBase.field_1306_a`: how many chunks away a start is looked for, 8.
    pub range: i32,
    /// `MapGenBase.rand`.
    pub rand: JavaRandom,
    /// `MapGenStructure.coordMap`: every start found so far, by chunk key, never pruned.
    pub coord_map: JavaLongHashMap<StructureStart>,
}

impl<K: StructureKind> MapGenStructure<K> {
    /// `new MapGenStructure()`.
    pub fn new(kind: K) -> Self {
        Self { kind, range: 8, rand: JavaRandom::new(0), coord_map: JavaLongHashMap::new() }
    }

    /// `MapGenBase.generate`: called once for each chunk whose terrain is generated; looks for structure
    /// starts in the 17 by 17 chunks around it, x outer loop, z inner loop.
    pub fn generate(&mut self, world_seed: i64, chunk_x: i32, chunk_z: i32) {
        self.rand.set_seed(world_seed);
        let mul_x = self.rand.next_long();
        let mul_z = self.rand.next_long();
        for x in chunk_x - self.range..=chunk_x + self.range {
            for z in chunk_z - self.range..=chunk_z + self.range {
                let seed = i64::from(x).wrapping_mul(mul_x) ^ i64::from(z).wrapping_mul(mul_z) ^ world_seed;
                self.rand.set_seed(seed);
                self.recursive_generate(world_seed, x, z);
            }
        }
    }

    /// `MapGenStructure.recursiveGenerate`: decides once per chunk whether a structure starts there.
    /// A chunk without a start is asked again by every later `generate` near it, with the same answer.
    fn recursive_generate(&mut self, world_seed: i64, chunk_x: i32, chunk_z: i32) {
        let key = chunk_xz_to_int(chunk_x, chunk_z);
        if !self.coord_map.contains_key(key) {
            self.rand.next_int_raw();
            if self.kind.can_spawn_structure_at_coords(world_seed, &mut self.rand, chunk_x, chunk_z) {
                let start = self.kind.get_structure_start(world_seed, &mut self.rand, chunk_x, chunk_z);
                self.coord_map.put(key, start);
            }
        }
    }

    /// `MapGenStructure.generateStructuresInChunk`: called while populating chunk `(chunk_x, chunk_z)` with the
    /// populate `Random`; builds the pieces of every known structure inside the 16 by 16 column at block
    /// offset +8, in `coordMap.values()` order. Returns whether any structure's box touched the column.
    pub fn generate_structures_in_chunk(
        &mut self,
        world: &mut World,
        rand: &mut JavaRandom,
        chunk_x: i32,
        chunk_z: i32,
    ) -> bool {
        let x = (chunk_x << 4) + 8;
        let z = (chunk_z << 4) + 8;
        let mut generated = false;
        for entry in self.coord_map.order() {
            let start = self.coord_map.value_at_mut(entry);
            if start.sizeable && start.bounding_box.is_inside_structure_bb(x, z, x + 15, z + 15) {
                start.generate_structure(world, rand, &StructureBoundingBox::new_xz(x, z, x + 15, z + 15));
                generated = true;
            }
        }
        generated
    }

    /// `MapGenStructure.func_40483_a`: whether the block position is inside a piece of a known structure.
    pub fn is_inside_structure(&self, x: i32, y: i32, z: i32) -> bool {
        for entry in self.coord_map.order() {
            let start = self.coord_map.value_at(entry);
            if start.sizeable
                && start.bounding_box.is_inside_structure_bb(x, z, x, z)
                && start.components.iter().any(|piece| piece.base().bounding_box.is_vec_inside(x, y, z))
            {
                return true;
            }
        }
        false
    }

    /// `MapGenStructure.func_40484_a`: the centre of the first piece of the "nearest" known structure. The
    /// distance is vanilla's broken `dx + dx * dy * dy + dz * dz` in wrapping int arithmetic, ties keep the
    /// first in `coordMap` order. It also runs `recursiveGenerate` for the asked chunk, so it can add a start.
    pub fn find_nearest(&mut self, world_seed: i64, x: i32, y: i32, z: i32) -> Option<(i32, i32, i32)> {
        self.rand.set_seed(world_seed);
        let mul_x = self.rand.next_long();
        let mul_z = self.rand.next_long();
        let seed = i64::from(x >> 4).wrapping_mul(mul_x) ^ i64::from(z >> 4).wrapping_mul(mul_z) ^ world_seed;
        self.rand.set_seed(seed);
        self.recursive_generate(world_seed, x >> 4, z >> 4);
        let distance = |position: (i32, i32, i32)| -> f64 {
            let dx = position.0.wrapping_sub(x);
            let dy = position.1.wrapping_sub(y);
            let dz = position.2.wrapping_sub(z);
            f64::from(dx.wrapping_add(dx.wrapping_mul(dy).wrapping_mul(dy)).wrapping_add(dz.wrapping_mul(dz)))
        };
        let mut best = f64::MAX;
        let mut found = None;
        for entry in self.coord_map.order() {
            let start = self.coord_map.value_at(entry);
            if start.sizeable {
                // Java's `components.get(0)` throws on a start whose pieces were all removed.
                let position = start.components[0].center();
                let d = distance(position);
                if d < best {
                    best = d;
                    found = Some(position);
                }
            }
        }
        if found.is_some() {
            return found;
        }
        let positions = self.kind.fixed_positions()?;
        for position in positions {
            let d = distance(position);
            if d < best {
                best = d;
                found = Some(position);
            }
        }
        found
    }
}
