//! The fluid block callbacks of Minecraft Beta 1.9 pre6 (`BlockFluid`, `BlockFlowing`, `BlockStationary`) as
//! far as `ComponentNetherBridgeEntrance` needs them: it places a lava source in its well and ticks it with
//! `World.scheduledUpdatesAreImmediate` set, so the lava (and any fluid it wakes) spreads to rest at once.
//!
//! Only fluids (ids 8..=11) receive `onBlockAdded` / `onNeighborBlockChange` here; the callbacks of every
//! other block (falling gravel, fire, ...) are not run.
#![allow(dead_code, clippy::all)]

use super::framework::{World, WORLD_HEIGHT};

/// `Block.waterMoving`.
pub const WATER_MOVING: i32 = 8;
/// `Block.waterStill`.
pub const WATER_STILL: i32 = 9;
/// `Block.lavaMoving`.
pub const LAVA_MOVING: i32 = 10;
/// `Block.lavaStill`.
pub const LAVA_STILL: i32 = 11;
const STONE: i32 = 1;
const COBBLESTONE: i32 = 4;
const OBSIDIAN: i32 = 49;

/// `Block.blocksList[id].blockMaterial.getIsSolid()` for ids 0..256, one bit each (dumped from Java,
/// `golden/solid.txt`).
const GET_IS_SOLID_BITS: [u64; 4] = [0xf773fe1e27fff0be, 0x037778ff9bf787d9, 0, 0];
/// `Block.blocksList[id].blockMaterial.isSolid()` for ids 0..256: differs from the above for cobweb (30).
const IS_SOLID_BITS: [u64; 4] = [0xf773fe1e67fff0be, 0x037778ff9bf787d9, 0, 0];

/// `Block.blocksList[id].blockMaterial.getIsSolid()`; false for air and unused ids.
pub fn material_get_is_solid(id: i32) -> bool {
    (0..256).contains(&id) && GET_IS_SOLID_BITS[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// `Block.blocksList[id].blockMaterial.isSolid()`; false for air and unused ids.
pub fn material_is_solid(id: i32) -> bool {
    (0..256).contains(&id) && IS_SOLID_BITS[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// The material of a fluid block: 0 water, 1 lava. `None` for anything else.
fn fluid_kind(id: i32) -> Option<usize> {
    match id {
        WATER_MOVING | WATER_STILL => Some(0),
        LAVA_MOVING | LAVA_STILL => Some(1),
        _ => None,
    }
}

/// The part of `World` and of the fluid `Block` instances that fluid updates go through.
pub struct Fluids<'w, 'a> {
    /// The world written to.
    pub world: &'w mut World<'a>,
    /// `World.scheduledUpdatesAreImmediate`.
    pub scheduled_updates_are_immediate: bool,
    /// `World.editingBlocks`: neighbour notifications are suppressed while set.
    pub editing_blocks: bool,
    /// `WorldProvider.isHellWorld`: lava thins by 1 a block instead of 2.
    pub is_hell_world: bool,
    /// `BlockFlowing.isOptimalFlowDirection` of `Block.waterMoving` and `Block.lavaMoving`: one array per
    /// block instance, shared by every (nested) update of that fluid.
    is_optimal_flow_direction: [[bool; 4]; 2],
    /// `BlockFlowing.numAdjacentSources`, per block instance.
    num_adjacent_sources: [i32; 2],
}

impl<'w, 'a> Fluids<'w, 'a> {
    /// Fluid access to `world`, with `scheduledUpdatesAreImmediate` and `editingBlocks` false.
    pub fn new(world: &'w mut World<'a>, is_hell_world: bool) -> Self {
        Self {
            world,
            scheduled_updates_are_immediate: false,
            editing_blocks: false,
            is_hell_world,
            is_optimal_flow_direction: [[false; 4]; 2],
            num_adjacent_sources: [0; 2],
        }
    }

    /// `World.getBlockMaterial(x, y, z) == Block.blocksList[fluid].blockMaterial` for fluid kind `kind`.
    fn is_material(&self, x: i32, y: i32, z: i32, kind: usize) -> bool {
        fluid_kind(self.world.get_block_id(x, y, z)) == Some(kind)
    }

    /// `World.setBlockAndMetadata` with `Chunk.setBlockIDWithMetadata`: false if out of height or unchanged;
    /// runs `onBlockAdded` of a fluid.
    pub fn set_block_and_metadata(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        if !(0..WORLD_HEIGHT).contains(&y) {
            return false;
        }
        if self.world.get_block_id(x, y, z) == id && self.world.get_block_metadata(x, y, z) == meta {
            return false;
        }
        self.world.set_block_and_metadata(x, y, z, id, meta);
        self.on_block_added(id, x, y, z);
        true
    }

    /// `World.setBlock` with `Chunk.setBlockID`: false if out of height or the id is unchanged; metadata
    /// becomes 0; runs `onBlockAdded` of a fluid.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: i32) -> bool {
        if !(0..WORLD_HEIGHT).contains(&y) {
            return false;
        }
        if self.world.get_block_id(x, y, z) == id {
            return false;
        }
        self.world.set_block_and_metadata(x, y, z, id, 0);
        self.on_block_added(id, x, y, z);
        true
    }

    /// `World.setBlockWithNotify`.
    pub fn set_block_with_notify(&mut self, x: i32, y: i32, z: i32, id: i32) -> bool {
        if self.set_block(x, y, z, id) {
            self.notify_blocks_of_neighbor_change(x, y, z);
            return true;
        }
        false
    }

    /// `World.setBlockAndMetadataWithNotify`.
    pub fn set_block_and_metadata_with_notify(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        if self.set_block_and_metadata(x, y, z, id, meta) {
            self.notify_blocks_of_neighbor_change(x, y, z);
            return true;
        }
        false
    }

    /// `World.setBlockMetadataWithNotify` (with `Chunk.setBlockMetadata`): notifies the neighbours if the
    /// metadata changed.
    pub fn set_block_metadata_with_notify(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        if !(0..WORLD_HEIGHT).contains(&y) || self.world.get_block_metadata(x, y, z) == meta {
            return;
        }
        let id = self.world.get_block_id(x, y, z);
        self.world.set_block_and_metadata(x, y, z, id, meta);
        self.notify_blocks_of_neighbor_change(x, y, z);
    }

    /// `World.notifyBlocksOfNeighborChange`: `onNeighborBlockChange` of the six neighbours, fluids only.
    pub fn notify_blocks_of_neighbor_change(&mut self, x: i32, y: i32, z: i32) {
        for (nx, ny, nz) in [(x - 1, y, z), (x + 1, y, z), (x, y - 1, z), (x, y + 1, z), (x, y, z - 1), (x, y, z + 1)] {
            // World.notifyBlockOfNeighborChange
            if !self.editing_blocks {
                let id = self.world.get_block_id(nx, ny, nz);
                if fluid_kind(id).is_some() {
                    self.on_neighbor_block_change(id, nx, ny, nz);
                }
            }
        }
    }

    /// `World.checkChunksExist`.
    fn check_chunks_exist(&self, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) -> bool {
        if y1 >= 0 && y0 < WORLD_HEIGHT {
            for cx in (x0 >> 4)..=(x1 >> 4) {
                for cz in (z0 >> 4)..=(z1 >> 4) {
                    if !self.world.blocks.chunk_exists(cx, cz) {
                        return false;
                    }
                }
            }
            return true;
        }
        false
    }

    /// `World.scheduleBlockUpdate`: in immediate mode ticks the block at once if it still is `id`; otherwise
    /// hands the request to `Blocks::schedule_block_update`. Nothing happens unless the chunks within
    /// 8 blocks exist.
    pub fn schedule_block_update(&mut self, x: i32, y: i32, z: i32, id: i32, delay: i32) {
        if !self.check_chunks_exist(x - 8, y - 8, z - 8, x + 8, y + 8, z + 8) {
            return;
        }
        if self.scheduled_updates_are_immediate {
            let here = self.world.get_block_id(x, y, z);
            if here == id && here > 0 {
                self.update_tick(here, x, y, z);
            }
        } else {
            self.world.blocks.schedule_block_update(x, y, z, id, delay);
        }
    }

    /// `BlockFluid.tickRate`.
    fn tick_rate(kind: usize) -> i32 {
        if kind == 0 {
            5
        } else {
            30
        }
    }

    /// `BlockFluid.onBlockAdded` / `BlockFlowing.onBlockAdded` for fluid block `id`; nothing for other blocks.
    pub fn on_block_added(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let Some(kind) = fluid_kind(id) else { return };
        self.check_for_harden(id, x, y, z);
        if (id == WATER_MOVING || id == LAVA_MOVING) && self.world.get_block_id(x, y, z) == id {
            self.schedule_block_update(x, y, z, id, Self::tick_rate(kind));
        }
    }

    /// `BlockFluid.onNeighborBlockChange` / `BlockStationary.onNeighborBlockChange` for fluid block `id`.
    pub fn on_neighbor_block_change(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let Some(kind) = fluid_kind(id) else { return };
        self.check_for_harden(id, x, y, z);
        if (id == WATER_STILL || id == LAVA_STILL) && self.world.get_block_id(x, y, z) == id {
            // BlockStationary.func_30004_j: the still fluid becomes flowing and asks for a tick.
            let meta = self.world.get_block_metadata(x, y, z);
            self.editing_blocks = true;
            self.set_block_and_metadata(x, y, z, id - 1, meta);
            self.schedule_block_update(x, y, z, id - 1, Self::tick_rate(kind));
            self.editing_blocks = false;
        }
    }

    /// `BlockFluid.checkForHarden`: lava touching water on a side or above turns to obsidian (source) or
    /// cobblestone (decay up to 4).
    fn check_for_harden(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if self.world.get_block_id(x, y, z) == id && fluid_kind(id) == Some(1) {
            let water = self.is_material(x, y, z - 1, 0)
                || self.is_material(x, y, z + 1, 0)
                || self.is_material(x - 1, y, z, 0)
                || self.is_material(x + 1, y, z, 0)
                || self.is_material(x, y + 1, z, 0);
            if water {
                let meta = self.world.get_block_metadata(x, y, z);
                if meta == 0 {
                    self.set_block_with_notify(x, y, z, OBSIDIAN);
                } else if meta <= 4 {
                    self.set_block_with_notify(x, y, z, COBBLESTONE);
                }
            }
        }
    }

    /// `BlockFluid.getFlowDecay`: the metadata of a block of fluid `kind`, -1 for anything else.
    fn get_flow_decay(&self, x: i32, y: i32, z: i32, kind: usize) -> i32 {
        if self.is_material(x, y, z, kind) {
            self.world.get_block_metadata(x, y, z)
        } else {
            -1
        }
    }

    /// `Block.updateTick` of fluid block `id` (`BlockFlowing.updateTick`, `BlockStationary.updateTick`).
    /// Draws `World.rand` through `Blocks::world_rand_next_int`.
    pub fn update_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        match id {
            WATER_MOVING => self.flowing_update_tick(0, x, y, z),
            LAVA_MOVING => self.flowing_update_tick(1, x, y, z),
            WATER_STILL => {
                // BlockStationary.updateTick, water branch.
                let meta = self.world.get_block_metadata(x, y, z);
                if meta > 0 && meta <= 8 {
                    if self.get_flow_decay(x + 1, y, z, 0) == 0
                        && self.get_flow_decay(x - 1, y, z, 0) == 0
                        && self.get_flow_decay(x, y, z + 1, 0) == 0
                        && self.get_flow_decay(x, y, z - 1, 0) == 0
                    {
                        self.set_block_metadata_with_notify(x, y, z, 0);
                    } else if self.world.get_block_id(x, y + 1, z) == WATER_STILL {
                        self.set_block_metadata_with_notify(x, y, z, 0);
                    }
                }
            }
            // BlockStationary.updateTick of still lava (setting fire) is a random tick: never scheduled.
            _ => {}
        }
    }

    /// `BlockFlowing.func_30003_j`: the flowing block comes to rest as the still block.
    fn come_to_rest(&mut self, kind: usize, x: i32, y: i32, z: i32) {
        let moving = if kind == 0 { WATER_MOVING } else { LAVA_MOVING };
        let mut meta = self.world.get_block_metadata(x, y, z);
        if self.get_flow_decay(x - 1, y, z, kind) == 0
            && self.get_flow_decay(x + 1, y, z, kind) == 0
            && self.get_flow_decay(x, y, z - 1, kind) == 0
            && self.get_flow_decay(x, y, z + 1, kind) == 0
        {
            meta = 0;
        }
        self.set_block_and_metadata(x, y, z, moving + 1, meta);
        if meta != 0 && kind == 0 {
            self.schedule_block_update(x, y, z, moving + 1, Self::tick_rate(kind));
        }
    }

    /// `BlockFlowing.updateTick` of `Block.waterMoving` (`kind` 0) or `Block.lavaMoving` (`kind` 1), whatever
    /// block is at the position.
    pub fn flowing_update_tick(&mut self, kind: usize, x: i32, y: i32, z: i32) {
        let moving = if kind == 0 { WATER_MOVING } else { LAVA_MOVING };
        let mut decay = self.get_flow_decay(x, y, z, kind);
        let step = if kind == 1 && !self.is_hell_world { 2 } else { 1 };
        let mut rest = true;
        if decay > 0 {
            self.num_adjacent_sources[kind] = 0;
            let mut smallest = self.get_smallest_flow_decay(x - 1, y, z, -100, kind);
            smallest = self.get_smallest_flow_decay(x + 1, y, z, smallest, kind);
            smallest = self.get_smallest_flow_decay(x, y, z - 1, smallest, kind);
            smallest = self.get_smallest_flow_decay(x, y, z + 1, smallest, kind);
            let mut new_decay = smallest + step;
            if new_decay >= 8 || smallest < 0 {
                new_decay = -1;
            }
            if self.get_flow_decay(x, y + 1, z, kind) >= 0 {
                let above = self.get_flow_decay(x, y + 1, z, kind);
                new_decay = if above >= 8 { above } else { above + 8 };
            }
            if self.num_adjacent_sources[kind] >= 2 && kind == 0 {
                let below = self.world.get_block_id(x, y - 1, z);
                if material_is_solid(below) {
                    new_decay = 0;
                } else if fluid_kind(below) == Some(kind) && self.world.get_block_metadata(x, y, z) == 0 {
                    new_decay = 0;
                }
            }
            if kind == 1
                && decay < 8
                && new_decay < 8
                && new_decay > decay
                && self.world.blocks.world_rand_next_int(4) != 0
            {
                new_decay = decay;
                rest = false;
            }
            if new_decay != decay {
                decay = new_decay;
                if decay < 0 {
                    self.set_block_with_notify(x, y, z, 0);
                } else {
                    self.set_block_metadata_with_notify(x, y, z, decay);
                    self.schedule_block_update(x, y, z, moving, Self::tick_rate(kind));
                    self.notify_blocks_of_neighbor_change(x, y, z);
                }
            } else if rest {
                self.come_to_rest(kind, x, y, z);
            }
        } else {
            self.come_to_rest(kind, x, y, z);
        }
        if self.liquid_can_displace_block(x, y - 1, z, kind) {
            if kind == 1 && self.is_material(x, y - 1, z, 0) {
                self.set_block_with_notify(x, y - 1, z, STONE);
                return;
            }
            if decay >= 8 {
                self.set_block_and_metadata_with_notify(x, y - 1, z, moving, decay);
            } else {
                self.set_block_and_metadata_with_notify(x, y - 1, z, moving, decay + 8);
            }
        } else if decay >= 0 && (decay == 0 || self.block_blocks_flow(x, y - 1, z)) {
            self.get_optimal_flow_directions(x, y, z, kind);
            let mut spread = decay + step;
            if decay >= 8 {
                spread = 1;
            }
            if spread >= 8 {
                return;
            }
            // Java keeps reading the block instance's shared array, which nested updates overwrite.
            if self.is_optimal_flow_direction[kind][0] {
                self.flow_into_block(x - 1, y, z, spread, kind);
            }
            if self.is_optimal_flow_direction[kind][1] {
                self.flow_into_block(x + 1, y, z, spread, kind);
            }
            if self.is_optimal_flow_direction[kind][2] {
                self.flow_into_block(x, y, z - 1, spread, kind);
            }
            if self.is_optimal_flow_direction[kind][3] {
                self.flow_into_block(x, y, z + 1, spread, kind);
            }
        }
    }

    /// `BlockFlowing.flowIntoBlock`. The displaced block is simply replaced (no item drop).
    fn flow_into_block(&mut self, x: i32, y: i32, z: i32, decay: i32, kind: usize) {
        if self.liquid_can_displace_block(x, y, z, kind) {
            let moving = if kind == 0 { WATER_MOVING } else { LAVA_MOVING };
            self.set_block_and_metadata_with_notify(x, y, z, moving, decay);
        }
    }

    /// The neighbour of `(x, z)` in direction 0 = -x, 1 = +x, 2 = -z, 3 = +z.
    fn step(x: i32, z: i32, direction: usize) -> (i32, i32) {
        match direction {
            0 => (x - 1, z),
            1 => (x + 1, z),
            2 => (x, z - 1),
            _ => (x, z + 1),
        }
    }

    /// Whether fluid `kind` may flow into the position sideways: not blocked and not a source of its own.
    fn open_to_flow(&self, x: i32, y: i32, z: i32, kind: usize) -> bool {
        !self.block_blocks_flow(x, y, z)
            && (!self.is_material(x, y, z, kind) || self.world.get_block_metadata(x, y, z) != 0)
    }

    /// `BlockFlowing.calculateFlowCost`: steps to the nearest drop, searching at most 4 blocks.
    fn calculate_flow_cost(&self, x: i32, y: i32, z: i32, cost: i32, from: usize, kind: usize) -> i32 {
        let mut best = 1000;
        for direction in 0..4 {
            if (direction != 0 || from != 1)
                && (direction != 1 || from != 0)
                && (direction != 2 || from != 3)
                && (direction != 3 || from != 2)
            {
                let (nx, nz) = Self::step(x, z, direction);
                if self.open_to_flow(nx, y, nz, kind) {
                    if !self.block_blocks_flow(nx, y - 1, nz) {
                        return cost;
                    }
                    if cost < 4 {
                        let found = self.calculate_flow_cost(nx, y, nz, cost + 1, direction, kind);
                        if found < best {
                            best = found;
                        }
                    }
                }
            }
        }
        best
    }

    /// `BlockFlowing.getOptimalFlowDirections`: fills the block instance's `isOptimalFlowDirection`.
    fn get_optimal_flow_directions(&mut self, x: i32, y: i32, z: i32, kind: usize) {
        let mut flow_cost = [1000; 4];
        for (direction, cost) in flow_cost.iter_mut().enumerate() {
            let (nx, nz) = Self::step(x, z, direction);
            if self.open_to_flow(nx, y, nz, kind) {
                *cost = if !self.block_blocks_flow(nx, y - 1, nz) {
                    0
                } else {
                    self.calculate_flow_cost(nx, y, nz, 1, direction, kind)
                };
            }
        }
        let least = flow_cost.iter().copied().min().unwrap_or(1000);
        for direction in 0..4 {
            self.is_optimal_flow_direction[kind][direction] = flow_cost[direction] == least;
        }
    }

    /// `BlockFlowing.blockBlocksFlow`: doors, signs, ladders, reed and solid materials stop a fluid.
    fn block_blocks_flow(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.world.get_block_id(x, y, z);
        if id == 64 || id == 71 || id == 63 || id == 65 || id == 83 {
            return true;
        }
        id != 0 && material_get_is_solid(id)
    }

    /// `BlockFlowing.getSmallestFlowDecay`.
    fn get_smallest_flow_decay(&mut self, x: i32, y: i32, z: i32, smallest: i32, kind: usize) -> i32 {
        let mut decay = self.get_flow_decay(x, y, z, kind);
        if decay < 0 {
            return smallest;
        }
        if decay == 0 {
            self.num_adjacent_sources[kind] += 1;
        }
        if decay >= 8 {
            decay = 0;
        }
        if smallest >= 0 && decay >= smallest {
            smallest
        } else {
            decay
        }
    }

    /// `BlockFlowing.liquidCanDisplaceBlock`: not the same fluid, not lava, not something that blocks flow.
    fn liquid_can_displace_block(&self, x: i32, y: i32, z: i32, kind: usize) -> bool {
        if self.is_material(x, y, z, kind) || self.is_material(x, y, z, 1) {
            return false;
        }
        !self.block_blocks_flow(x, y, z)
    }
}
