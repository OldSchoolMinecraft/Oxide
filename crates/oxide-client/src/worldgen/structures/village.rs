//! Villages of Beta 1.9 pre6: `MapGenVillage`, `StructureVillageStart`, `StructureVillagePieces` and the
//! `ComponentVillage*` pieces. The building bodies are in `buildings.rs` (generated from the Java).
#![allow(dead_code, clippy::all)]
use super::framework::*;
use std::sync::{Arc, Mutex};

/// Vanilla 1.9pre6 block ids the village pieces write.
pub mod blocks {
    pub const DIRT: i32 = 3;
    pub const COBBLESTONE: i32 = 4;
    pub const PLANKS: i32 = 5;
    /// `Block.waterMoving` (flowing water, metadata 0).
    pub const WATER_MOVING: i32 = 8;
    /// `Block.lavaMoving` (flowing lava, metadata 0).
    pub const LAVA_MOVING: i32 = 10;
    pub const GRAVEL: i32 = 13;
    /// `Block.wood`.
    pub const LOG: i32 = 17;
    /// `Block.cloth`.
    pub const WOOL: i32 = 35;
    /// `Block.stairDouble`.
    pub const DOUBLE_SLAB: i32 = 43;
    /// `Block.stairSingle`.
    pub const SLAB: i32 = 44;
    pub const BOOKSHELF: i32 = 47;
    pub const TORCH: i32 = 50;
    pub const STAIRS_PLANKS: i32 = 53;
    pub const WORKBENCH: i32 = 58;
    pub const CROPS: i32 = 59;
    /// `Block.tilledField`.
    pub const FARMLAND: i32 = 60;
    /// `Block.stoneOvenIdle`.
    pub const FURNACE: i32 = 61;
    pub const DOOR_WOOD: i32 = 64;
    pub const LADDER: i32 = 65;
    pub const STAIRS_COBBLESTONE: i32 = 67;
    pub const PRESSURE_PLATE_PLANKS: i32 = 72;
    pub const FENCE: i32 = 85;
    /// `Block.fenceIron` (above 96: not in Beta 1.7.3).
    pub const IRON_BARS: i32 = 101;
    /// `Block.thinGlass` (above 96: not in Beta 1.7.3).
    pub const GLASS_PANE: i32 = 102;
}
use blocks::*;

/// An `EntityVillage` a building asked for: the entity stands at `(x + 0.5, y, z + 0.5)`, yaw and pitch 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VillagerSpawn {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `EntityVillage.field_40141_a`: 0 farmer, 1 librarian, 2 priest, 3 smith, 4 butcher.
    pub profession: i32,
}

/// Where the pieces record their villagers, in spawn order; shared by every piece of a generator.
pub type VillagerList = Arc<Mutex<Vec<VillagerSpawn>>>;

/// `WorldChunkManager.areBiomesViable(x, z, radius, MapGenVillage.villageSpawnBiomes)`: whether every biome
/// cell (4 by 4 blocks) of the block square `x - radius ..= x + radius`, `z - radius ..= z + radius` is
/// plains or desert.
pub type BiomeCheck<'a> = dyn FnMut(i32, i32, i32) -> bool + 'a;

/// `MathHelper.getRandomIntegerInRange`: draws nothing when `min >= max`.
pub fn get_random_integer_in_range(rand: &mut JavaRandom, min: i32, max: i32) -> i32 {
    if min >= max {
        min
    } else {
        rand.next_int(max - min + 1) + min
    }
}

/// `Material.getIsSolid() && material != Material.leaves` for block ids 0..256, one bit each (dumped from Java).
const SOLID_NOT_LEAVES_BITS: [u64; 4] = [0xf773fe1e27fbf0be, 0x037778ff9bf787d9, 0, 0];

/// The block test of `World.getTopSolidOrLiquidBlock`: a solid material other than leaves.
pub fn is_solid_not_leaves(id: i32) -> bool {
    (0..256).contains(&id) && SOLID_NOT_LEAVES_BITS[(id >> 6) as usize] >> (id & 63) & 1 == 1
}

/// `World.getTopSolidOrLiquidBlock`: one above the highest block of a solid, non-leaf material, scanning
/// from y 127 down to y 1 (y 0 is never looked at); -1 if there is none. Despite its name liquids are skipped.
pub fn get_top_solid_or_liquid_block(world: &World, x: i32, z: i32) -> i32 {
    let mut y = WORLD_HEIGHT - 1;
    while y > 0 {
        if is_solid_not_leaves(world.get_block_id(x, y, z)) {
            return y + 1;
        }
        y -= 1;
    }
    -1
}

/// The concrete class of a village piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VillagePieceKind {
    /// `ComponentVillageStartPiece` (a `ComponentVillageWell`; vanilla never makes a plain well).
    StartPiece,
    /// `ComponentVillagePathGen` (the only `ComponentVillageRoadPiece`).
    PathGen,
    /// `ComponentVillageTorch`.
    Torch,
    /// `ComponentVillageHouse4_Garden`.
    House4Garden,
    /// `ComponentVillageChurch`.
    Church,
    /// `ComponentVillageHouse1`.
    House1,
    /// `ComponentVillageWoodHut`.
    WoodHut,
    /// `ComponentVillageHall`.
    Hall,
    /// `ComponentVillageField`.
    Field,
    /// `ComponentVillageField2`.
    Field2,
    /// `ComponentVillageHouse2`.
    House2,
    /// `ComponentVillageHouse3`.
    House3,
}

/// Any `ComponentVillage` subclass: the shared fields plus the few a subclass adds.
#[derive(Clone, Debug)]
pub struct VillagePiece {
    pub base: ComponentBase,
    pub kind: VillagePieceKind,
    /// `ComponentVillage.field_39009_a`: how many of the building's villagers were spawned so far.
    pub villagers_spawned: i32,
    /// The `averageGroundLevel`-like field of each class: -1 until the piece is first built.
    pub ground_level: i32,
    /// `ComponentVillageHouse4_Garden.field_35083_b` (roof terrace) / `ComponentVillageWoodHut.field_35092_b`
    /// (low roof).
    pub flag: bool,
    /// `ComponentVillageWoodHut.field_35093_c`: local x of the table, 0 for none.
    pub table_x: i32,
    /// `ComponentVillagePathGen.field_35088_a`: the longer side of the path.
    pub path_length: i32,
    /// Where `func_40044_a` records villagers.
    pub villagers: VillagerList,
}

impl VillagePiece {
    /// The constructors of the `ComponentVillage*` classes: type, facing and box (their `Random` draws are
    /// made by the callers).
    fn new(kind: VillagePieceKind, component_type: i32, mode: i32, bb: StructureBoundingBox, villagers: &VillagerList) -> Self {
        Self {
            base: ComponentBase::new(component_type, mode, bb),
            kind,
            villagers_spawned: 0,
            ground_level: -1,
            flag: false,
            table_x: 0,
            path_length: 0,
            villagers: villagers.clone(),
        }
    }

    /// `ComponentVillage.getAverageGroundLevel`: the mean of `max(top solid block, 63)` over the columns of
    /// the piece inside `clip`, -1 if there are none.
    pub fn get_average_ground_level(&self, world: &World, clip: &StructureBoundingBox) -> i32 {
        let bb = &self.base.bounding_box;
        let mut sum = 0;
        let mut count = 0;
        for z in bb.min_z..=bb.max_z {
            for x in bb.min_x..=bb.max_x {
                if clip.is_vec_inside(x, 64, z) {
                    sum += get_top_solid_or_liquid_block(world, x, z).max(world.blocks.sea_level());
                    count += 1;
                }
            }
        }
        if count == 0 {
            -1
        } else {
            sum / count
        }
    }

    /// The head of every building's `addComponentParts`: on the first call measures the ground inside `clip`
    /// and moves the box so that its top is `height - 1` above it (`top_offset` is the constant added to
    /// `ground - maxY`). False when no column was inside `clip` (the Java method then returns true at once).
    fn settle_by(&mut self, world: &World, clip: &StructureBoundingBox, top_offset: i32) -> bool {
        if self.ground_level < 0 {
            self.ground_level = self.get_average_ground_level(world, clip);
            if self.ground_level < 0 {
                return false;
            }
            let shift = self.ground_level - self.base.bounding_box.max_y + top_offset;
            self.base.bounding_box.offset(0, shift, 0);
        }
        true
    }

    /// The head of the buildings' `addComponentParts`, `boundingBox.offset(0, ground - maxY + height - 1, 0)`.
    pub(crate) fn settle(&mut self, world: &World, clip: &StructureBoundingBox, height: i32) -> bool {
        self.settle_by(world, clip, height - 1)
    }

    /// `ComponentVillage.func_40043_a` and its overrides: the profession of the building's `index`-th villager.
    pub fn villager_profession(&self, index: i32) -> i32 {
        match self.kind {
            VillagePieceKind::Church => 2,
            VillagePieceKind::Hall => {
                if index == 0 {
                    4
                } else {
                    0
                }
            }
            VillagePieceKind::House1 => 1,
            VillagePieceKind::House2 => 3,
            _ => 0,
        }
    }

    /// `ComponentVillage.func_40044_a`: spawns the building's villagers not spawned yet, side by side from
    /// local `(x, y, z)`, stopping at the first one outside `clip` (it is tried again by a later chunk).
    pub(crate) fn spawn_villagers(&mut self, _world: &mut World, clip: &StructureBoundingBox, x: i32, y: i32, z: i32, count: i32) {
        if self.villagers_spawned < count {
            for index in self.villagers_spawned..count {
                let wx = self.base.get_x_with_offset(x + index, z);
                let wy = self.base.get_y_with_offset(y);
                let wz = self.base.get_z_with_offset(x + index, z);
                if !clip.is_vec_inside(wx, wy, wz) {
                    break;
                }
                self.villagers_spawned += 1;
                let profession = self.villager_profession(index);
                self.villagers.lock().unwrap().push(VillagerSpawn { x: wx, y: wy, z: wz, profession });
            }
        }
    }

    /// `ComponentVillageWell.addComponentParts` (the start piece).
    fn build_well(&mut self, world: &mut World, _rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        if !self.settle_by(world, clip, 3) {
            return true;
        }
        let b = &self.base;
        b.fill_with_blocks(world, clip, 1, 0, 1, 4, 12, 4, COBBLESTONE, WATER_MOVING, false);
        b.place_block_at_current_position(world, 0, 0, 2, 12, 2, clip);
        b.place_block_at_current_position(world, 0, 0, 3, 12, 2, clip);
        b.place_block_at_current_position(world, 0, 0, 2, 12, 3, clip);
        b.place_block_at_current_position(world, 0, 0, 3, 12, 3, clip);
        b.place_block_at_current_position(world, FENCE, 0, 1, 13, 1, clip);
        b.place_block_at_current_position(world, FENCE, 0, 1, 14, 1, clip);
        b.place_block_at_current_position(world, FENCE, 0, 4, 13, 1, clip);
        b.place_block_at_current_position(world, FENCE, 0, 4, 14, 1, clip);
        b.place_block_at_current_position(world, FENCE, 0, 1, 13, 4, clip);
        b.place_block_at_current_position(world, FENCE, 0, 1, 14, 4, clip);
        b.place_block_at_current_position(world, FENCE, 0, 4, 13, 4, clip);
        b.place_block_at_current_position(world, FENCE, 0, 4, 14, 4, clip);
        b.fill_with_blocks(world, clip, 1, 15, 1, 4, 15, 4, COBBLESTONE, COBBLESTONE, false);
        for z in 0..=5 {
            for x in 0..=5 {
                if x == 0 || x == 5 || z == 0 || z == 5 {
                    b.place_block_at_current_position(world, GRAVEL, 0, x, 11, z, clip);
                    b.clear_current_position_blocks_upwards(world, x, 12, z, clip);
                }
            }
        }
        true
    }

    /// `ComponentVillagePathGen.addComponentParts`: gravel in place of the top solid block of every column
    /// of the path inside `clip` (whatever that block is, at whatever height).
    fn build_path(&mut self, world: &mut World, _rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        let bb = self.base.bounding_box;
        for x in bb.min_x..=bb.max_x {
            for z in bb.min_z..=bb.max_z {
                if clip.is_vec_inside(x, 64, z) {
                    let y = get_top_solid_or_liquid_block(world, x, z) - 1;
                    world.set_block_and_metadata(x, y, z, GRAVEL, 0);
                }
            }
        }
        true
    }

    /// `ComponentVillageTorch.addComponentParts`: the lamp post. The torches are written with metadata 15.
    fn build_torch(&mut self, world: &mut World, _rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        if !self.settle(world, clip, 4) {
            return true;
        }
        let b = &self.base;
        b.fill_with_blocks(world, clip, 0, 0, 0, 2, 3, 1, 0, 0, false);
        b.place_block_at_current_position(world, FENCE, 0, 1, 0, 0, clip);
        b.place_block_at_current_position(world, FENCE, 0, 1, 1, 0, clip);
        b.place_block_at_current_position(world, FENCE, 0, 1, 2, 0, clip);
        b.place_block_at_current_position(world, WOOL, 15, 1, 3, 0, clip);
        b.place_block_at_current_position(world, TORCH, 15, 0, 3, 0, clip);
        b.place_block_at_current_position(world, TORCH, 15, 1, 3, 1, clip);
        b.place_block_at_current_position(world, TORCH, 15, 2, 3, 0, clip);
        b.place_block_at_current_position(world, TORCH, 15, 1, 3, -1, clip);
        true
    }
}

impl StructureComponent for VillagePiece {
    /// The simple name of the ported `ComponentVillage*` class.
    fn class_name(&self) -> &'static str {
        match self.kind {
            VillagePieceKind::StartPiece => "ComponentVillageStartPiece",
            VillagePieceKind::PathGen => "ComponentVillagePathGen",
            VillagePieceKind::Torch => "ComponentVillageTorch",
            VillagePieceKind::House4Garden => "ComponentVillageHouse4_Garden",
            VillagePieceKind::Church => "ComponentVillageChurch",
            VillagePieceKind::House1 => "ComponentVillageHouse1",
            VillagePieceKind::WoodHut => "ComponentVillageWoodHut",
            VillagePieceKind::Hall => "ComponentVillageHall",
            VillagePieceKind::Field => "ComponentVillageField",
            VillagePieceKind::Field2 => "ComponentVillageField2",
            VillagePieceKind::House2 => "ComponentVillageHouse2",
            VillagePieceKind::House3 => "ComponentVillageHouse3",
        }
    }
    /// `StructureComponent` fields.
    fn base(&self) -> &ComponentBase {
        &self.base
    }
    /// `StructureComponent` fields.
    fn base_mut(&mut self) -> &mut ComponentBase {
        &mut self.base
    }
    /// `ComponentVillage*.addComponentParts` of the piece's class. Always true: village pieces are never dropped.
    fn add_component_parts(&mut self, world: &mut World, rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        match self.kind {
            VillagePieceKind::StartPiece => self.build_well(world, rand, clip),
            VillagePieceKind::PathGen => self.build_path(world, rand, clip),
            VillagePieceKind::Torch => self.build_torch(world, rand, clip),
            VillagePieceKind::House4Garden => self.build_house4_garden(world, rand, clip),
            VillagePieceKind::Church => self.build_church(world, rand, clip),
            VillagePieceKind::House1 => self.build_house1(world, rand, clip),
            VillagePieceKind::WoodHut => self.build_wood_hut(world, rand, clip),
            VillagePieceKind::Hall => self.build_hall(world, rand, clip),
            VillagePieceKind::Field => self.build_field(world, rand, clip),
            VillagePieceKind::Field2 => self.build_field2(world, rand, clip),
            VillagePieceKind::House2 => self.build_house2(world, rand, clip),
            VillagePieceKind::House3 => self.build_house3(world, rand, clip),
        }
    }
}

/// `StructureVillagePieceWeight`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureVillagePieceWeight {
    /// `villagePieceClass`.
    pub kind: VillagePieceKind,
    /// `villagePieceWeight`.
    pub weight: i32,
    /// `villagePiecesSpawned`.
    pub spawned: i32,
    /// `villagePiecesLimit`.
    pub limit: i32,
}

impl StructureVillagePieceWeight {
    /// `StructureVillagePieceWeight.canSpawnMoreVillagePieces` (and `canSpawnMoreVillagePiecesOfType`, which
    /// ignores its argument).
    pub fn can_spawn_more_village_pieces(&self) -> bool {
        self.limit == 0 || self.spawned < self.limit
    }
}

/// `StructureVillagePieces.getStructureVillageWeightedPieceList`: the building kinds of one village with
/// their weights and random limits (nine draws at most), kinds limited to 0 removed.
pub fn get_structure_village_weighted_piece_list(rand: &mut JavaRandom, size: i32) -> Vec<StructureVillagePieceWeight> {
    use VillagePieceKind::*;
    let mut list = Vec::new();
    let mut add = |kind, weight, limit| list.push(StructureVillagePieceWeight { kind, weight, spawned: 0, limit });
    add(House4Garden, 4, get_random_integer_in_range(rand, 2 + size, 4 + size * 2));
    add(Church, 20, get_random_integer_in_range(rand, size, 1 + size));
    add(House1, 20, get_random_integer_in_range(rand, size, 2 + size));
    add(WoodHut, 3, get_random_integer_in_range(rand, 2 + size, 5 + size * 3));
    add(Hall, 15, get_random_integer_in_range(rand, size, 2 + size));
    add(Field, 3, get_random_integer_in_range(rand, 1 + size, 4 + size));
    add(Field2, 3, get_random_integer_in_range(rand, 2 + size, 4 + size * 2));
    add(House2, 15, get_random_integer_in_range(rand, 0, 1 + size));
    add(House3, 8, get_random_integer_in_range(rand, size, 3 + size * 2));
    list.retain(|w| w.limit != 0);
    list
}

/// The state of `ComponentVillageStartPiece` and the component list while a village is laid out.
pub struct VillageLayout<'a> {
    /// `StructureStart.components`: index 0 is the start piece.
    pub pieces: Vec<VillagePiece>,
    /// `ComponentVillageStartPiece.structureVillageWeightedPieceList`.
    pub weights: Vec<StructureVillagePieceWeight>,
    /// `ComponentVillageStartPiece.structVillagePieceWeight`: the kind of the last building made.
    pub last_weight: Option<VillagePieceKind>,
    /// `ComponentVillageStartPiece.field_35108_e`: buildings whose `buildComponent` has not run (indices).
    pub pending_buildings: Vec<usize>,
    /// `ComponentVillageStartPiece.field_35106_f`: paths whose `buildComponent` has not run (indices).
    pub pending_paths: Vec<usize>,
    /// `ComponentVillageStartPiece.field_35109_b`: the village size, 0 in vanilla.
    pub size: i32,
    /// `ComponentVillageStartPiece.worldChunkMngr.areBiomesViable`.
    pub biomes: &'a mut BiomeCheck<'a>,
    /// Handed to every piece.
    pub villagers: VillagerList,
}

impl VillageLayout<'_> {
    /// `StructureComponent.getIntersectingStructureComponent(components, bb) != null`.
    fn intersects(&self, bb: &StructureBoundingBox) -> bool {
        get_intersecting_structure_component(self.pieces.iter().map(|p| &p.base.bounding_box), bb).is_some()
    }

    /// The biome test shared by `getNextVillageStructureComponent` and `getNextComponentVillagePath`: the
    /// square around the box centre with half the longer side plus 4 as radius.
    fn box_biomes_viable(&mut self, bb: &StructureBoundingBox) -> bool {
        let cx = (bb.min_x + bb.max_x) / 2;
        let cz = (bb.min_z + bb.max_z) / 2;
        let dx = bb.max_x - bb.min_x;
        let dz = bb.max_z - bb.min_z;
        let side = if dx > dz { dx } else { dz };
        (self.biomes)(cx, cz, side / 2 + 4)
    }

    /// `StructureVillagePieces.getAvailablePieceWeight`: the sum of all weights in the list, -1 when no
    /// kind may spawn any more.
    fn get_available_piece_weight(&self) -> i32 {
        let mut any = false;
        let mut total = 0;
        for w in &self.weights {
            if w.limit > 0 && w.spawned < w.limit {
                any = true;
            }
            total += w.weight;
        }
        if any {
            total
        } else {
            -1
        }
    }

    /// `StructureVillagePieces.getVillageComponentFromWeightedPiece` with the static `func_350xx_a` finder
    /// and constructor of the chosen class: the box at `(x, y, z)` facing `mode`, refused when it is not above
    /// y 10 (`canVillageGoDeeper`; `ComponentVillageHouse4_Garden` skips that test) or meets another piece.
    #[allow(clippy::too_many_arguments)]
    fn get_village_component_from_weighted_piece(
        &mut self,
        kind: VillagePieceKind,
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        mode: i32,
        component_type: i32,
    ) -> Option<VillagePiece> {
        use VillagePieceKind::*;
        let (sx, sy, sz) = match kind {
            House4Garden => (5, 6, 5),
            Church => (5, 12, 9),
            House1 => (9, 9, 6),
            WoodHut => (4, 6, 5),
            Hall => (9, 7, 11),
            Field => (13, 4, 9),
            Field2 => (7, 4, 9),
            House2 => (10, 6, 7),
            House3 => (9, 7, 12),
            StartPiece | PathGen | Torch => return None,
        };
        let bb = StructureBoundingBox::get_component_to_add_bounding_box(x, y, z, 0, 0, 0, sx, sy, sz, mode);
        if kind != House4Garden && bb.min_y <= 10 {
            return None;
        }
        if self.intersects(&bb) {
            return None;
        }
        let mut piece = VillagePiece::new(kind, component_type, mode, bb, &self.villagers);
        match kind {
            House4Garden => piece.flag = rand.next_boolean(),
            WoodHut => {
                piece.flag = rand.next_boolean();
                piece.table_x = rand.next_int(3);
            }
            _ => {}
        }
        Some(piece)
    }

    /// `StructureVillagePieces.getNextVillageComponent`: up to five weighted picks of a building kind, then
    /// a lamp post (`ComponentVillageTorch.func_35099_a`) if none fitted. A pick whose box does not fit falls
    /// through to the kinds after it in the list, as in vanilla.
    #[allow(clippy::too_many_arguments)]
    fn get_next_village_component(
        &mut self,
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        mode: i32,
        component_type: i32,
    ) -> Option<VillagePiece> {
        let total = self.get_available_piece_weight();
        if total <= 0 {
            return None;
        }
        for _ in 0..5 {
            let mut pick = rand.next_int(total);
            let mut i = 0;
            while i < self.weights.len() {
                let w = self.weights[i];
                pick -= w.weight;
                if pick < 0 {
                    if !w.can_spawn_more_village_pieces() || (self.last_weight == Some(w.kind) && self.weights.len() > 1) {
                        break;
                    }
                    if let Some(piece) = self.get_village_component_from_weighted_piece(w.kind, rand, x, y, z, mode, component_type) {
                        self.weights[i].spawned += 1;
                        self.last_weight = Some(w.kind);
                        if !self.weights[i].can_spawn_more_village_pieces() {
                            self.weights.remove(i);
                        }
                        return Some(piece);
                    }
                }
                i += 1;
            }
        }
        let bb = StructureBoundingBox::get_component_to_add_bounding_box(x, y, z, 0, 0, 0, 3, 4, 2, mode);
        if self.intersects(&bb) {
            None
        } else {
            Some(VillagePiece::new(VillagePieceKind::Torch, component_type, mode, bb, &self.villagers))
        }
    }

    /// `StructureVillagePieces.getNextStructureComponent` (`getNextVillageStructureComponent`): a building or
    /// lamp post at `(x, y, z)`, kept only within 112 blocks of the start and in village biomes. A building
    /// refused for its biome still counts against its kind's limit.
    #[allow(clippy::too_many_arguments)]
    fn get_next_structure_component(
        &mut self,
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        mode: i32,
        component_type: i32,
    ) -> Option<usize> {
        if component_type > 50 {
            return None;
        }
        let start = self.pieces[0].base.bounding_box;
        if (x - start.min_x).abs() > 112 || (z - start.min_z).abs() > 112 {
            return None;
        }
        let piece = self.get_next_village_component(rand, x, y, z, mode, component_type + 1)?;
        if !self.box_biomes_viable(&piece.base.bounding_box) {
            return None;
        }
        self.pieces.push(piece);
        self.pending_buildings.push(self.pieces.len() - 1);
        Some(self.pieces.len() - 1)
    }

    /// `ComponentVillagePathGen.func_35087_a`: the longest free path box of 35, 28, 21, 14 or 7 blocks,
    /// starting from a random length of 21 to 35.
    fn path_find_box(&mut self, rand: &mut JavaRandom, x: i32, y: i32, z: i32, mode: i32) -> Option<StructureBoundingBox> {
        let mut length = 7 * get_random_integer_in_range(rand, 3, 5);
        while length >= 7 {
            let bb = StructureBoundingBox::get_component_to_add_bounding_box(x, y, z, 0, 0, 0, 3, 3, length, mode);
            if !self.intersects(&bb) {
                return Some(bb);
            }
            length -= 7;
        }
        None
    }

    /// `StructureVillagePieces.getNextStructureComponentVillagePath` (`getNextComponentVillagePath`): a path
    /// from `(x, y, z)`. The new path gets `component_type` unchanged, so the depth limit never applies.
    #[allow(clippy::too_many_arguments)]
    fn get_next_structure_component_village_path(
        &mut self,
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        mode: i32,
        component_type: i32,
    ) -> Option<usize> {
        if component_type > 3 + self.size {
            return None;
        }
        let start = self.pieces[0].base.bounding_box;
        if (x - start.min_x).abs() > 112 || (z - start.min_z).abs() > 112 {
            return None;
        }
        let bb = self.path_find_box(rand, x, y, z, mode)?;
        if bb.min_y <= 10 {
            return None;
        }
        let mut piece = VillagePiece::new(VillagePieceKind::PathGen, component_type, mode, bb, &self.villagers);
        piece.path_length = bb.get_x_size().max(bb.get_z_size());
        if !self.box_biomes_viable(&bb) {
            return None;
        }
        self.pieces.push(piece);
        self.pending_paths.push(self.pieces.len() - 1);
        Some(self.pieces.len() - 1)
    }

    /// `ComponentVillage.func_35077_a` (`right == false`) and `func_35076_b` (`right == true`): a building
    /// beside piece `index`, `along` blocks down its length, on the low or the high side.
    fn next_component_beside(&mut self, index: usize, rand: &mut JavaRandom, up: i32, along: i32, right: bool) -> Option<usize> {
        let base = self.pieces[index].base.clone();
        let bb = base.bounding_box;
        let depth = base.component_type;
        match (base.coord_base_mode, right) {
            (0 | 2, false) => self.get_next_structure_component(rand, bb.min_x - 1, bb.min_y + up, bb.min_z + along, 1, depth),
            (1 | 3, false) => self.get_next_structure_component(rand, bb.min_x + along, bb.min_y + up, bb.min_z - 1, 2, depth),
            (0 | 2, true) => self.get_next_structure_component(rand, bb.max_x + 1, bb.min_y + up, bb.min_z + along, 3, depth),
            (1 | 3, true) => self.get_next_structure_component(rand, bb.min_x + along, bb.min_y + up, bb.max_z + 1, 0, depth),
            _ => None,
        }
    }

    /// `ComponentVillageWell.buildComponent`: a path from each side of the start piece.
    fn well_build_component(&mut self, rand: &mut JavaRandom) {
        let base = self.pieces[0].base.clone();
        let bb = base.bounding_box;
        let depth = base.component_type;
        self.get_next_structure_component_village_path(rand, bb.min_x - 1, bb.max_y - 4, bb.min_z + 1, 1, depth);
        self.get_next_structure_component_village_path(rand, bb.max_x + 1, bb.max_y - 4, bb.min_z + 1, 3, depth);
        self.get_next_structure_component_village_path(rand, bb.min_x + 1, bb.max_y - 4, bb.min_z - 1, 2, depth);
        self.get_next_structure_component_village_path(rand, bb.min_x + 1, bb.max_y - 4, bb.max_z + 1, 0, depth);
    }

    /// `ComponentVillagePathGen.buildComponent`: buildings down both sides of the path, then (two times in
    /// three each, and only if a building was placed) a side path at each side of its far end.
    fn path_build_component(&mut self, index: usize, rand: &mut JavaRandom) {
        let base = self.pieces[index].base.clone();
        let bb = base.bounding_box;
        let depth = base.component_type;
        let length = self.pieces[index].path_length;
        let mut any = false;
        for right in [false, true] {
            let mut along = rand.next_int(5);
            while along < length - 8 {
                if let Some(made) = self.next_component_beside(index, rand, 0, along, right) {
                    let made_bb = self.pieces[made].base.bounding_box;
                    along += made_bb.get_x_size().max(made_bb.get_z_size());
                    any = true;
                }
                along += 2 + rand.next_int(5);
            }
        }
        if any && rand.next_int(3) > 0 {
            match base.coord_base_mode {
                0 => self.get_next_structure_component_village_path(rand, bb.min_x - 1, bb.min_y, bb.max_z - 2, 1, depth),
                1 => self.get_next_structure_component_village_path(rand, bb.min_x, bb.min_y, bb.min_z - 1, 2, depth),
                2 => self.get_next_structure_component_village_path(rand, bb.min_x - 1, bb.min_y, bb.min_z, 1, depth),
                3 => self.get_next_structure_component_village_path(rand, bb.max_x - 2, bb.min_y, bb.min_z - 1, 2, depth),
                _ => None,
            };
        }
        if any && rand.next_int(3) > 0 {
            match base.coord_base_mode {
                0 => self.get_next_structure_component_village_path(rand, bb.max_x + 1, bb.min_y, bb.max_z - 2, 3, depth),
                1 => self.get_next_structure_component_village_path(rand, bb.min_x, bb.min_y, bb.max_z + 1, 0, depth),
                2 => self.get_next_structure_component_village_path(rand, bb.max_x + 1, bb.min_y, bb.min_z, 3, depth),
                3 => self.get_next_structure_component_village_path(rand, bb.max_x - 2, bb.min_y, bb.max_z + 1, 0, depth),
                _ => None,
            };
        }
    }

    /// `StructureComponent.buildComponent` of piece `index`: only the start piece and paths have children.
    fn build_component(&mut self, index: usize, rand: &mut JavaRandom) {
        match self.pieces[index].kind {
            VillagePieceKind::StartPiece => self.well_build_component(rand),
            VillagePieceKind::PathGen => self.path_build_component(index, rand),
            _ => {}
        }
    }
}

/// The layout half of `StructureVillageStart(World, Random, int, int)`, with its hardcoded size 0 as a
/// parameter: the pieces in creation order, index 0 the start piece at block `(chunk << 4) + 2`.
pub fn village_layout(
    rand: &mut JavaRandom,
    chunk_x: i32,
    chunk_z: i32,
    size: i32,
    biomes: &mut BiomeCheck,
    villagers: &VillagerList,
) -> Vec<VillagePiece> {
    let weights = get_structure_village_weighted_piece_list(rand, size);
    // ComponentVillageStartPiece -> ComponentVillageWell(0, rand, x, z)
    let x = (chunk_x << 4) + 2;
    let z = (chunk_z << 4) + 2;
    let mode = rand.next_int(4);
    let bb = StructureBoundingBox::new(x, 64, z, x + 6 - 1, 78, z + 6 - 1);
    let start = VillagePiece::new(VillagePieceKind::StartPiece, 0, mode, bb, villagers);
    let mut layout = VillageLayout {
        pieces: vec![start],
        weights,
        last_weight: None,
        pending_buildings: Vec::new(),
        pending_paths: Vec::new(),
        size,
        biomes,
        villagers: villagers.clone(),
    };
    layout.build_component(0, rand);
    while !layout.pending_paths.is_empty() || !layout.pending_buildings.is_empty() {
        if !layout.pending_paths.is_empty() {
            let pick = rand.next_int(layout.pending_paths.len() as i32) as usize;
            let index = layout.pending_paths.remove(pick);
            layout.build_component(index, rand);
        } else {
            let pick = rand.next_int(layout.pending_buildings.len() as i32) as usize;
            let index = layout.pending_buildings.remove(pick);
            layout.build_component(index, rand);
        }
    }
    layout.pieces
}

/// `new StructureVillageStart(world, rand, chunk_x, chunk_z)` with the size as a parameter (vanilla: 0).
/// `sizeable` (`isSizeableStructure`) is whether more than two pieces are not paths; the start is not
/// moved vertically (each piece finds its own ground when first built).
pub fn structure_village_start(
    rand: &mut JavaRandom,
    chunk_x: i32,
    chunk_z: i32,
    size: i32,
    biomes: &mut BiomeCheck,
    villagers: &VillagerList,
) -> StructureStart {
    let pieces = village_layout(rand, chunk_x, chunk_z, size, biomes, villagers);
    let not_roads = pieces.iter().filter(|p| p.kind != VillagePieceKind::PathGen).count();
    let components: Vec<Box<dyn StructureComponent>> =
        pieces.into_iter().map(|p| Box::new(p) as Box<dyn StructureComponent>).collect();
    let mut start = StructureStart::new(components);
    start.sizeable = not_roads > 2;
    start
}

/// `World.setRandomSeed(x, z, salt)`: the seed vanilla gives `World.rand` (which it reseeds as a side effect).
pub fn world_random_seed(world_seed: i64, x: i32, z: i32, salt: i32) -> i64 {
    i64::from(x)
        .wrapping_mul(341873128712)
        .wrapping_add(i64::from(z).wrapping_mul(132897987541))
        .wrapping_add(world_seed)
        .wrapping_add(i64::from(salt))
}

/// `MapGenVillage.canSpawnStructureAtCoords` without the biome test: the one candidate chunk of the
/// 32 by 32 chunk region holding `(chunk_x, chunk_z)`, at a random offset 0..24 on each axis.
pub fn village_candidate_chunk(world_seed: i64, chunk_x: i32, chunk_z: i32) -> (i32, i32) {
    let mut x = chunk_x;
    let mut z = chunk_z;
    if x < 0 {
        x -= 31;
    }
    if z < 0 {
        z -= 31;
    }
    let mut region_x = x / 32;
    let mut region_z = z / 32;
    let mut rand = JavaRandom::new(world_random_seed(world_seed, region_x, region_z, 10387312));
    region_x *= 32;
    region_z *= 32;
    region_x += rand.next_int(24);
    region_z += rand.next_int(24);
    (region_x, region_z)
}

/// `MapGenVillage`: the biome test and the list its pieces record villagers in.
pub struct VillageKind {
    /// `WorldChunkManager.areBiomesViable(x, z, radius, villageSpawnBiomes)`; see [`BiomeCheck`].
    pub biomes: Box<dyn FnMut(i32, i32, i32) -> bool + Send>,
    /// Villagers asked for by the pieces built so far, in order; the integrator drains it.
    pub villagers: VillagerList,
    /// The `var5` of `StructureVillageStart`: 0 in vanilla.
    pub size: i32,
}

impl VillageKind {
    /// A vanilla (size 0) village generator over a biome test.
    pub fn new(biomes: Box<dyn FnMut(i32, i32, i32) -> bool + Send>) -> Self {
        Self { biomes, villagers: VillagerList::default(), size: 0 }
    }
}

impl StructureKind for VillageKind {
    /// `MapGenVillage.canSpawnStructureAtCoords`: the chunk is its region's candidate and the biome at its
    /// centre (`chunk * 16 + 8`, radius 0) is plains or desert. The generator's `rand` is not used.
    fn can_spawn_structure_at_coords(&mut self, world_seed: i64, _rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> bool {
        village_candidate_chunk(world_seed, chunk_x, chunk_z) == (chunk_x, chunk_z)
            && (self.biomes)(chunk_x * 16 + 8, chunk_z * 16 + 8, 0)
    }
    /// `MapGenVillage.getStructureStart`.
    fn get_structure_start(&mut self, _world_seed: i64, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
        structure_village_start(rand, chunk_x, chunk_z, self.size, &mut *self.biomes, &self.villagers)
    }
}

/// `MapGenVillage` as a ready generator: `MapGenVillage::new(VillageKind::new(biomes))`.
pub type MapGenVillage = MapGenStructure<VillageKind>;
