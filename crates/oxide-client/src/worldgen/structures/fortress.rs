//! Nether fortresses of Minecraft Beta 1.9 pre6: `MapGenNetherBridge`, `StructureNetherBridgeStart`,
//! `StructureNetherBridgePieces`, `StructureNetherBridgePieceWeight`, `ComponentNetherBridgePiece`,
//! `StructureNetherBridgeEnd` and every `ComponentNetherBridge*` piece, on top of `framework.rs`.
//!
//! Block ids above 96 written here: 112 (nether brick), 113 (nether brick fence), 114 (nether brick stairs),
//! 115 (nether wart). No items are produced.
#![allow(dead_code, clippy::all)]

use super::fluid::{Fluids, LAVA_MOVING};
use super::framework::{
    block, get_intersecting_structure_component, ComponentBase, JavaRandom, JavaRandomExt, MapGenStructure, StructureBoundingBox,
    StructureComponent, StructureKind, StructureStart, World,
};
use std::cmp::{max, min};

/// `Block.field_40206_bB` (netherBrick).
pub const NETHER_BRICK: i32 = 112;
/// `Block.field_40207_bC` (netherFence).
pub const NETHER_FENCE: i32 = 113;
/// `Block.field_40204_bD` (stairsNetherBrick).
pub const NETHER_STAIRS: i32 = block::STAIRS_NETHER_BRICK;
/// `Block.field_40205_bE` (netherStalk, nether wart).
pub const NETHER_WART: i32 = 115;
/// `Block.slowSand` (soul sand).
pub const SOUL_SAND: i32 = 88;

/// `SpawnListEntry`: what spawns inside a fortress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnListEntry {
    /// The `EntityList` name of `SpawnListEntry.entityClass`.
    pub entity: &'static str,
    /// `WeightedRandomChoice.itemWeight`.
    pub weight: i32,
    /// `SpawnListEntry.field_35591_b`: smallest group.
    pub min_group: i32,
    /// `SpawnListEntry.field_35592_c`: largest group.
    pub max_group: i32,
}

/// `MapGenNetherBridge.field_40486_a`, returned by `MapGenNetherBridge.func_40485_b`: the monster spawn
/// list `ChunkProviderHell.func_40377_a` uses instead of the biome's wherever
/// `MapGenStructure::is_inside_structure` holds (`EntityBlaze`, `EntityPigZombie`, `EntityMagmaCube`).
pub const FORTRESS_SPAWN_LIST: [SpawnListEntry; 3] = [
    SpawnListEntry { entity: "Blaze", weight: 10, min_group: 2, max_group: 3 },
    SpawnListEntry { entity: "PigZombie", weight: 10, min_group: 4, max_group: 4 },
    SpawnListEntry { entity: "LavaSlime", weight: 3, min_group: 4, max_group: 4 },
];

/// The Java class of a fortress piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeKind {
    /// `ComponentNetherBridgeStartPiece` (a `ComponentNetherBridgeCrossing3`).
    Start,
    /// `ComponentNetherBridgeStraight`.
    Straight,
    /// `ComponentNetherBridgeCrossing3`.
    Crossing3,
    /// `ComponentNetherBridgeCrossing`.
    Crossing,
    /// `ComponentNetherBridgeStairs`.
    Stairs,
    /// `ComponentNetherBridgeThrone` (the blaze spawner platform).
    Throne,
    /// `ComponentNetherBridgeEntrance` (the hall with the lava well).
    Entrance,
    /// `ComponentNetherBridgeCorridor5`.
    Corridor5,
    /// `ComponentNetherBridgeCrossing2`.
    Crossing2,
    /// `ComponentNetherBridgeCorridor2`.
    Corridor2,
    /// `ComponentNetherBridgeCorridor`.
    Corridor,
    /// `ComponentNetherBridgeCorridor3`.
    Corridor3,
    /// `ComponentNetherBridgeCorridor4`.
    Corridor4,
    /// `ComponentNetherBridgeNetherBrickRoom` (the nether wart room).
    NetherBrickRoom,
    /// `StructureNetherBridgeEnd` (a broken bridge end).
    End,
}

impl BridgeKind {
    /// `Class.getSimpleName()` of the Java class.
    pub fn class_name(self) -> &'static str {
        match self {
            BridgeKind::Start => "ComponentNetherBridgeStartPiece",
            BridgeKind::Straight => "ComponentNetherBridgeStraight",
            BridgeKind::Crossing3 => "ComponentNetherBridgeCrossing3",
            BridgeKind::Crossing => "ComponentNetherBridgeCrossing",
            BridgeKind::Stairs => "ComponentNetherBridgeStairs",
            BridgeKind::Throne => "ComponentNetherBridgeThrone",
            BridgeKind::Entrance => "ComponentNetherBridgeEntrance",
            BridgeKind::Corridor5 => "ComponentNetherBridgeCorridor5",
            BridgeKind::Crossing2 => "ComponentNetherBridgeCrossing2",
            BridgeKind::Corridor2 => "ComponentNetherBridgeCorridor2",
            BridgeKind::Corridor => "ComponentNetherBridgeCorridor",
            BridgeKind::Corridor3 => "ComponentNetherBridgeCorridor3",
            BridgeKind::Corridor4 => "ComponentNetherBridgeCorridor4",
            BridgeKind::NetherBrickRoom => "ComponentNetherBridgeNetherBrickRoom",
            BridgeKind::End => "StructureNetherBridgeEnd",
        }
    }

    /// The arguments each class's static factory (`func_40029_a`, `func_40033_a`, ...) passes to
    /// `StructureBoundingBox.getComponentToAddBoundingBox`: offset x, y, z and size x, y, z.
    fn placement(self) -> (i32, i32, i32, i32, i32, i32) {
        match self {
            BridgeKind::Straight => (-1, -3, 0, 5, 10, 19),
            BridgeKind::Start | BridgeKind::Crossing3 => (-8, -3, 0, 19, 10, 19),
            BridgeKind::Crossing => (-2, 0, 0, 7, 9, 7),
            BridgeKind::Stairs => (-2, 0, 0, 7, 11, 7),
            BridgeKind::Throne => (-2, 0, 0, 7, 8, 9),
            BridgeKind::Entrance | BridgeKind::NetherBrickRoom => (-5, -3, 0, 13, 14, 13),
            BridgeKind::Corridor5 | BridgeKind::Crossing2 | BridgeKind::Corridor2 | BridgeKind::Corridor => {
                (-1, 0, 0, 5, 7, 5)
            }
            BridgeKind::Corridor3 => (-1, -7, 0, 5, 14, 10),
            BridgeKind::Corridor4 => (-3, 0, 0, 9, 7, 9),
            BridgeKind::End => (-1, -3, 0, 5, 10, 8),
        }
    }
}

/// `StructureNetherBridgePieceWeight`: how often a piece class is picked and how many a fortress may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PieceWeight {
    /// `field_40699_a`: the piece class.
    pub kind: BridgeKind,
    /// `field_40697_b`: the weight.
    pub weight: i32,
    /// `field_40698_c`: how many this fortress holds so far.
    pub placed: i32,
    /// `field_40695_d`: the most a fortress may hold, 0 for no limit.
    pub limit: i32,
    /// `field_40696_e`: whether the class may follow itself.
    pub allow_repeat: bool,
}

impl PieceWeight {
    const fn new(kind: BridgeKind, weight: i32, limit: i32, allow_repeat: bool) -> Self {
        Self { kind, weight, placed: 0, limit, allow_repeat }
    }

    /// `StructureNetherBridgePieceWeight.func_40693_a` and `func_40694_a` (the same test: the depth
    /// argument of the first is unused).
    pub fn can_place_more(&self) -> bool {
        self.limit == 0 || self.placed < self.limit
    }
}

/// `StructureNetherBridgePieces.field_40692_a` (`func_40689_a`): the bridge pieces, counts at 0.
pub const PRIMARY_WEIGHTS: [PieceWeight; 6] = [
    PieceWeight::new(BridgeKind::Straight, 30, 0, true),
    PieceWeight::new(BridgeKind::Crossing3, 10, 4, false),
    PieceWeight::new(BridgeKind::Crossing, 10, 4, false),
    PieceWeight::new(BridgeKind::Stairs, 10, 3, false),
    PieceWeight::new(BridgeKind::Throne, 5, 2, false),
    PieceWeight::new(BridgeKind::Entrance, 5, 1, false),
];

/// `StructureNetherBridgePieces.field_40691_b` (`func_40687_b`): the corridor pieces, counts at 0.
pub const SECONDARY_WEIGHTS: [PieceWeight; 7] = [
    PieceWeight::new(BridgeKind::Corridor5, 25, 0, true),
    PieceWeight::new(BridgeKind::Crossing2, 15, 5, false),
    PieceWeight::new(BridgeKind::Corridor2, 5, 10, false),
    PieceWeight::new(BridgeKind::Corridor, 5, 10, false),
    PieceWeight::new(BridgeKind::Corridor3, 10, 3, true),
    PieceWeight::new(BridgeKind::Corridor4, 7, 2, false),
    PieceWeight::new(BridgeKind::NetherBrickRoom, 5, 2, false),
];

/// A fortress piece: any `ComponentNetherBridgePiece` subclass, told apart by `kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgePiece {
    /// The `StructureComponent` fields.
    pub base: ComponentBase,
    /// The Java class.
    pub kind: BridgeKind,
    /// `StructureNetherBridgeEnd.field_40024_a`: the seed of the broken end's shape (0 for other classes).
    pub end_seed: i32,
    /// `ComponentNetherBridgeThrone.field_40027_a`: whether the blaze spawner has been placed.
    pub has_spawner: bool,
}

/// The state `ComponentNetherBridgeStartPiece` carries through the layout.
#[derive(Clone, Debug)]
pub struct BridgeLayout {
    /// The fortress pieces in creation order (`StructureStart.components`); the start piece is first.
    pub pieces: Vec<BridgePiece>,
    /// `ComponentNetherBridgeStartPiece.field_40037_a`: the weight entry picked last, by its class.
    pub last_picked: Option<BridgeKind>,
    /// `ComponentNetherBridgeStartPiece.field_40035_b`: bridge pieces still available.
    pub primary: Vec<PieceWeight>,
    /// `ComponentNetherBridgeStartPiece.field_40036_c`: corridor pieces still available.
    pub secondary: Vec<PieceWeight>,
    /// `ComponentNetherBridgeStartPiece.field_40034_d`: indices (into `pieces`) of pieces whose
    /// `buildComponent` has not run yet.
    pub pending: Vec<usize>,
}

/// `ComponentNetherBridgePiece.func_40021_a`: a piece must sit above y 10.
fn is_above_floor(bb: &StructureBoundingBox) -> bool {
    bb.min_y > 10
}

/// The static factory of every piece class (`ComponentNetherBridgeStraight.func_40029_a`,
/// `ComponentNetherBridgeCrossing3.func_40033_a`, `ComponentNetherBridgeCrossing.func_40028_a`,
/// `ComponentNetherBridgeStairs.func_40031_a`, `ComponentNetherBridgeThrone.func_40026_a`,
/// `ComponentNetherBridgeEntrance.func_40030_a`, `ComponentNetherBridgeCorridor5.func_40032_a`,
/// `ComponentNetherBridgeCrossing2.func_40025_a`, `ComponentNetherBridgeCorridor2.func_40041_a`,
/// `ComponentNetherBridgeCorridor.func_40038_a`, `ComponentNetherBridgeCorridor3.func_40042_a`,
/// `ComponentNetherBridgeCorridor4.func_40039_a`, `ComponentNetherBridgeNetherBrickRoom.func_40040_a`,
/// `StructureNetherBridgeEnd.func_40023_a`, dispatched by `StructureNetherBridgePieces.func_40690_b` /
/// `func_40688_a`) with the class's constructor: the piece at `(x, y, z)` facing `mode`, unless it would
/// reach y 10 or intersect an existing piece. Only `StructureNetherBridgeEnd` draws from `rand`.
#[allow(clippy::too_many_arguments)]
pub fn create_piece(
    kind: BridgeKind,
    pieces: &[BridgePiece],
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    mode: i32,
    component_type: i32,
) -> Option<BridgePiece> {
    let (ox, oy, oz, sx, sy, sz) = kind.placement();
    let bb = StructureBoundingBox::get_component_to_add_bounding_box(x, y, z, ox, oy, oz, sx, sy, sz, mode);
    if is_above_floor(&bb)
        && get_intersecting_structure_component(pieces.iter().map(|piece| &piece.base.bounding_box), &bb).is_none()
    {
        let end_seed = if kind == BridgeKind::End { rand.next_int_raw() } else { 0 };
        Some(BridgePiece { base: ComponentBase::new(component_type, mode, bb), kind, end_seed, has_spawner: false })
    } else {
        None
    }
}

/// `ComponentNetherBridgeStartPiece(Random, int, int)` (with `ComponentNetherBridgeCrossing3(Random, int,
/// int)`): the 19 by 19 crossing a fortress starts from, at y 64..=73, facing `rand.nextInt(4)`, and fresh
/// weight lists.
pub fn start_piece(rand: &mut JavaRandom, x: i32, z: i32) -> BridgeLayout {
    let mode = rand.next_int(4);
    let bb = StructureBoundingBox::new(x, 64, z, x + 19 - 1, 73, z + 19 - 1);
    let piece = BridgePiece { base: ComponentBase::new(0, mode, bb), kind: BridgeKind::Start, end_seed: 0, has_spawner: false };
    BridgeLayout {
        pieces: vec![piece],
        last_picked: None,
        primary: PRIMARY_WEIGHTS.to_vec(),
        secondary: SECONDARY_WEIGHTS.to_vec(),
        pending: Vec::new(),
    }
}

/// `ComponentNetherBridgePiece.func_40017_a`: the sum of the weights, or -1 when no limited class has
/// room left.
fn total_weight(weights: &[PieceWeight]) -> i32 {
    let mut any = false;
    let mut total = 0;
    for weight in weights {
        if weight.limit > 0 && weight.placed < weight.limit {
            any = true;
        }
        total += weight.weight;
    }
    if any {
        total
    } else {
        -1
    }
}

/// `ComponentNetherBridgePiece.func_40020_a`: up to five weighted picks from the bridge (`corridor` false)
/// or corridor list, then a `StructureNetherBridgeEnd` if nothing fitted.
#[allow(clippy::too_many_arguments)]
fn pick_piece(
    layout: &mut BridgeLayout,
    corridor: bool,
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    mode: i32,
    component_type: i32,
) -> Option<BridgePiece> {
    let total = total_weight(if corridor { &layout.secondary } else { &layout.primary });
    let try_weights = total > 0 && component_type <= 30;
    let mut attempts = 0;
    while attempts < 5 && try_weights {
        attempts += 1;
        let mut pick = rand.next_int(total);
        let count = if corridor { layout.secondary.len() } else { layout.primary.len() };
        for index in 0..count {
            let weight = if corridor { layout.secondary[index] } else { layout.primary[index] };
            pick -= weight.weight;
            if pick < 0 {
                if !weight.can_place_more() || (layout.last_picked == Some(weight.kind) && !weight.allow_repeat) {
                    break;
                }
                // A class that does not fit does not end the scan: the entries after it are tried in turn.
                if let Some(piece) = create_piece(weight.kind, &layout.pieces, rand, x, y, z, mode, component_type) {
                    let list = if corridor { &mut layout.secondary } else { &mut layout.primary };
                    list[index].placed += 1;
                    layout.last_picked = Some(weight.kind);
                    if !list[index].can_place_more() {
                        list.remove(index);
                    }
                    return Some(piece);
                }
            }
        }
    }
    create_piece(BridgeKind::End, &layout.pieces, rand, x, y, z, mode, component_type)
}

/// `ComponentNetherBridgePiece.func_40018_a`: the next piece at `(x, y, z)`; beyond 112 blocks of the start
/// piece's corner only a `StructureNetherBridgeEnd`, which is created (drawing its seed) but **not** added
/// to the fortress. Returns the index of the piece added.
#[allow(clippy::too_many_arguments)]
fn next_piece(
    layout: &mut BridgeLayout,
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    mode: i32,
    component_type: i32,
    corridor: bool,
) -> Option<usize> {
    let start = layout.pieces[0].base.bounding_box;
    if x.wrapping_sub(start.min_x).wrapping_abs() <= 112 && z.wrapping_sub(start.min_z).wrapping_abs() <= 112 {
        let piece = pick_piece(layout, corridor, rand, x, y, z, mode, component_type + 1)?;
        layout.pieces.push(piece);
        layout.pending.push(layout.pieces.len() - 1);
        Some(layout.pieces.len() - 1)
    } else {
        let _ = create_piece(BridgeKind::End, &layout.pieces, rand, x, y, z, mode, component_type);
        None
    }
}

/// `ComponentNetherBridgePiece.func_40022_a`: a piece straight ahead of piece `index`, `across` blocks
/// along its near edge and `up` blocks above its floor.
fn next_forward(layout: &mut BridgeLayout, index: usize, rand: &mut JavaRandom, across: i32, up: i32, corridor: bool) -> Option<usize> {
    let ComponentBase { bounding_box: bb, coord_base_mode: mode, component_type } = layout.pieces[index].base;
    match mode {
        0 => next_piece(layout, rand, bb.min_x + across, bb.min_y + up, bb.max_z + 1, mode, component_type, corridor),
        1 => next_piece(layout, rand, bb.min_x - 1, bb.min_y + up, bb.min_z + across, mode, component_type, corridor),
        2 => next_piece(layout, rand, bb.min_x + across, bb.min_y + up, bb.min_z - 1, mode, component_type, corridor),
        3 => next_piece(layout, rand, bb.max_x + 1, bb.min_y + up, bb.min_z + across, mode, component_type, corridor),
        _ => None,
    }
}

/// `ComponentNetherBridgePiece.func_40019_b`: a piece on the -x side (facing 1) or -z side (facing 2) of
/// piece `index`, `up` blocks above its floor and `along` blocks along that side.
fn next_left(layout: &mut BridgeLayout, index: usize, rand: &mut JavaRandom, up: i32, along: i32, corridor: bool) -> Option<usize> {
    let ComponentBase { bounding_box: bb, coord_base_mode: mode, component_type } = layout.pieces[index].base;
    match mode {
        0 | 2 => next_piece(layout, rand, bb.min_x - 1, bb.min_y + up, bb.min_z + along, 1, component_type, corridor),
        1 | 3 => next_piece(layout, rand, bb.min_x + along, bb.min_y + up, bb.min_z - 1, 2, component_type, corridor),
        _ => None,
    }
}

/// `ComponentNetherBridgePiece.func_40016_c`: a piece on the +x side (facing 3) or +z side (facing 0) of
/// piece `index`, `up` blocks above its floor and `along` blocks along that side.
fn next_right(layout: &mut BridgeLayout, index: usize, rand: &mut JavaRandom, up: i32, along: i32, corridor: bool) -> Option<usize> {
    let ComponentBase { bounding_box: bb, coord_base_mode: mode, component_type } = layout.pieces[index].base;
    match mode {
        0 | 2 => next_piece(layout, rand, bb.max_x + 1, bb.min_y + up, bb.min_z + along, 3, component_type, corridor),
        1 | 3 => next_piece(layout, rand, bb.min_x + along, bb.min_y + up, bb.max_z + 1, 0, component_type, corridor),
        _ => None,
    }
}

/// `buildComponent` of every piece class (`ComponentNetherBridgeStraight.buildComponent`,
/// `ComponentNetherBridgeCrossing3.buildComponent`, ..., `StructureNetherBridgeEnd.buildComponent`): adds
/// the pieces that continue piece `index`.
pub fn build_component(layout: &mut BridgeLayout, index: usize, rand: &mut JavaRandom) {
    match layout.pieces[index].kind {
        BridgeKind::Straight => {
            next_forward(layout, index, rand, 1, 3, false);
        }
        BridgeKind::Start | BridgeKind::Crossing3 => {
            next_forward(layout, index, rand, 8, 3, false);
            next_left(layout, index, rand, 3, 8, false);
            next_right(layout, index, rand, 3, 8, false);
        }
        BridgeKind::Crossing => {
            next_forward(layout, index, rand, 2, 0, false);
            next_left(layout, index, rand, 0, 2, false);
            next_right(layout, index, rand, 0, 2, false);
        }
        BridgeKind::Stairs => {
            next_right(layout, index, rand, 6, 2, false);
        }
        BridgeKind::Throne | BridgeKind::End => {}
        BridgeKind::Entrance => {
            next_forward(layout, index, rand, 5, 3, true);
        }
        BridgeKind::Corridor5 | BridgeKind::Corridor3 => {
            next_forward(layout, index, rand, 1, 0, true);
        }
        BridgeKind::Crossing2 => {
            next_forward(layout, index, rand, 1, 0, true);
            next_left(layout, index, rand, 0, 1, true);
            next_right(layout, index, rand, 0, 1, true);
        }
        BridgeKind::Corridor2 => {
            next_right(layout, index, rand, 0, 1, true);
        }
        BridgeKind::Corridor => {
            next_left(layout, index, rand, 0, 1, true);
        }
        BridgeKind::Corridor4 => {
            let mode = layout.pieces[index].base.coord_base_mode;
            let along = if mode == 1 || mode == 2 { 5 } else { 1 };
            let corridor = rand.next_int(8) > 0;
            next_left(layout, index, rand, 0, along, corridor);
            let corridor = rand.next_int(8) > 0;
            next_right(layout, index, rand, 0, along, corridor);
        }
        BridgeKind::NetherBrickRoom => {
            next_forward(layout, index, rand, 5, 3, true);
            next_forward(layout, index, rand, 5, 11, true);
        }
    }
}

/// The layout half of `StructureNetherBridgeStart(World, Random, int, int)`: the start piece at block
/// `(chunk_x * 16 + 2, chunk_z * 16 + 2)`, then every pending piece built in random order. Heights are
/// those before the start is moved (start piece at y 64).
pub fn layout_fortress(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> BridgeLayout {
    let mut layout = start_piece(rand, (chunk_x << 4) + 2, (chunk_z << 4) + 2);
    build_component(&mut layout, 0, rand);
    while !layout.pending.is_empty() {
        let pick = rand.next_int(layout.pending.len() as i32) as usize;
        let index = layout.pending.remove(pick);
        build_component(&mut layout, index, rand);
    }
    layout
}

/// `StructureNetherBridgeStart(World, Random, int, int)`: lays the fortress out and moves it to a random
/// floor height in 48..=70 (`StructureStart.func_40559_a(world, rand, 48, 70)`).
pub fn fortress_start(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
    let layout = layout_fortress(rand, chunk_x, chunk_z);
    let components = layout.pieces.into_iter().map(|piece| Box::new(piece) as Box<dyn StructureComponent>).collect();
    let mut start = StructureStart::new(components);
    start.set_random_height(rand, 48, 70);
    start
}

/// `MapGenNetherBridge`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NetherBridgeKind;

impl NetherBridgeKind {
    /// `MapGenNetherBridge.func_40485_b`: the monsters spawning inside a fortress.
    pub fn spawn_list(&self) -> &'static [SpawnListEntry] {
        &FORTRESS_SPAWN_LIST
    }
}

impl StructureKind for NetherBridgeKind {
    /// `MapGenNetherBridge.canSpawnStructureAtCoords`: each 16 by 16 chunk region holds a fortress with
    /// chance 1 in 3, at chunk offset 4..=11 on both axes. Reseeds `rand` from the region and world seed.
    fn can_spawn_structure_at_coords(&mut self, world_seed: i64, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> bool {
        let region_x = chunk_x >> 4;
        let region_z = chunk_z >> 4;
        rand.set_seed(i64::from(region_x ^ region_z.wrapping_shl(4)) ^ world_seed);
        rand.next_int_raw();
        if rand.next_int(3) != 0 {
            return false;
        }
        if chunk_x != (region_x << 4) + 4 + rand.next_int(8) {
            return false;
        }
        chunk_z == (region_z << 4) + 4 + rand.next_int(8)
    }

    /// `MapGenNetherBridge.getStructureStart`.
    fn get_structure_start(&mut self, _world_seed: i64, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
        fortress_start(rand, chunk_x, chunk_z)
    }
}

/// `MapGenNetherBridge` as a ready generator: `MapGenNetherBridge::new(NetherBridgeKind)`.
pub type MapGenNetherBridge = MapGenStructure<NetherBridgeKind>;

impl StructureComponent for BridgePiece {
    fn class_name(&self) -> &'static str {
        self.kind.class_name()
    }
    fn base(&self) -> &ComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ComponentBase {
        &mut self.base
    }
    /// `addComponentParts` of the piece's class.
    fn add_component_parts(&mut self, world: &mut World, rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        let _ = rand;
        let b = self.base.clone();
        match self.kind {
            BridgeKind::Straight => parts_straight(&b, world, clip),
            BridgeKind::Start | BridgeKind::Crossing3 => parts_crossing_3(&b, world, clip),
            BridgeKind::Crossing => parts_crossing(&b, world, clip),
            BridgeKind::Stairs => parts_stairs(&b, world, clip),
            BridgeKind::Throne => parts_throne(self, world, clip),
            BridgeKind::Entrance => parts_entrance(&b, world, clip),
            BridgeKind::Corridor5 => parts_corridor_5(&b, world, clip),
            BridgeKind::Crossing2 => parts_crossing_2(&b, world, clip),
            BridgeKind::Corridor2 => parts_corridor_2(&b, world, clip),
            BridgeKind::Corridor => parts_corridor(&b, world, clip),
            BridgeKind::Corridor3 => parts_corridor_3(&b, world, clip),
            BridgeKind::Corridor4 => parts_corridor_4(&b, world, clip),
            BridgeKind::NetherBrickRoom => parts_nether_brick_room(&b, world, clip),
            BridgeKind::End => parts_end(self, world, clip),
        }
        true
    }
}

/// `StructureNetherBridgeEnd.addComponentParts`: a bridge stub broken off at lengths drawn from a
/// `Random` seeded with the piece's own seed (not the populate `Random`).
fn parts_end(piece: &BridgePiece, w: &mut World, clip: &StructureBoundingBox) {
    let b = &piece.base;
    let mut r = JavaRandom::new(i64::from(piece.end_seed));
    for x in 0..=4 {
        for y in 3..=4 {
            let z = r.next_int(8);
            b.fill_with_blocks(w, clip, x, y, 0, x, y, z, NETHER_BRICK, NETHER_BRICK, false);
        }
    }
    let z = r.next_int(8);
    b.fill_with_blocks(w, clip, 0, 5, 0, 0, 5, z, NETHER_BRICK, NETHER_BRICK, false);
    let z = r.next_int(8);
    b.fill_with_blocks(w, clip, 4, 5, 0, 4, 5, z, NETHER_BRICK, NETHER_BRICK, false);
    for x in 0..=4 {
        let z = r.next_int(5);
        b.fill_with_blocks(w, clip, x, 2, 0, x, 2, z, NETHER_BRICK, NETHER_BRICK, false);
    }
    for x in 0..=4 {
        for y in 0..=1 {
            let z = r.next_int(3);
            b.fill_with_blocks(w, clip, x, y, 0, x, y, z, NETHER_BRICK, NETHER_BRICK, false);
        }
    }
}

/// `ComponentNetherBridgeStraight.addComponentParts`.
fn parts_straight(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 3, 0, 4, 4, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 5, 0, 3, 7, 18, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 5, 0, 0, 5, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 5, 0, 4, 5, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 4, 2, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 13, 4, 2, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 0, 0, 4, 1, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 0, 15, 4, 1, 18, NETHER_BRICK, NETHER_BRICK, false);

        for var4 in 0..=4 {
            for var5 in 0..=2 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, 18 - var5, clip);
            }
        }

        b.fill_with_blocks(w, clip, 0, 1, 1, 0, 4, 1, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 3, 4, 0, 4, 4, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 3, 14, 0, 4, 14, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 1, 17, 0, 4, 17, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 1, 1, 4, 4, 1, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 3, 4, 4, 4, 4, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 3, 14, 4, 4, 14, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 1, 17, 4, 4, 17, NETHER_FENCE, NETHER_FENCE, false);
}

/// `ComponentNetherBridgeCrossing3.addComponentParts`.
fn parts_crossing_3(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 7, 3, 0, 11, 4, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 3, 7, 18, 4, 11, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 8, 5, 0, 10, 7, 18, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 5, 8, 18, 7, 10, 0, 0, false);
        b.fill_with_blocks(w, clip, 7, 5, 0, 7, 5, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 7, 5, 11, 7, 5, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 11, 5, 0, 11, 5, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 11, 5, 11, 11, 5, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 5, 7, 7, 5, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 11, 5, 7, 18, 5, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 5, 11, 7, 5, 11, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 11, 5, 11, 18, 5, 11, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 7, 2, 0, 11, 2, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 7, 2, 13, 11, 2, 18, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 7, 0, 0, 11, 1, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 7, 0, 15, 11, 1, 18, NETHER_BRICK, NETHER_BRICK, false);
        for var4 in 7..=11 {
            for var5 in 0..=2 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, 18 - var5, clip);
            }
        }

        b.fill_with_blocks(w, clip, 0, 2, 7, 5, 2, 11, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 13, 2, 7, 18, 2, 11, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 0, 7, 3, 1, 11, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 15, 0, 7, 18, 1, 11, NETHER_BRICK, NETHER_BRICK, false);

        for var4 in 0..=2 {
            for var5 in 7..=11 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, 18 - var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeCrossing.addComponentParts`.
fn parts_crossing(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 6, 1, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 6, 7, 6, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 1, 6, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 6, 1, 6, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 2, 0, 6, 6, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 2, 6, 6, 6, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 0, 6, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 5, 0, 6, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 2, 0, 6, 6, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 2, 5, 6, 6, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 6, 0, 4, 6, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 0, 4, 5, 0, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 2, 6, 6, 4, 6, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 6, 4, 5, 6, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 6, 2, 0, 6, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 5, 2, 0, 5, 4, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 6, 6, 2, 6, 6, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 5, 2, 6, 5, 4, NETHER_FENCE, NETHER_FENCE, false);

        for var4 in 0..=6 {
            for var5 in 0..=6 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeStairs.addComponentParts`.
fn parts_stairs(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 6, 1, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 6, 10, 6, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 1, 8, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 2, 0, 6, 8, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 1, 0, 8, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 2, 1, 6, 8, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 2, 6, 5, 8, 6, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 3, 2, 0, 5, 4, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 6, 3, 2, 6, 5, 2, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 6, 3, 4, 6, 5, 4, NETHER_FENCE, NETHER_FENCE, false);
        b.place_block_at_current_position(w, NETHER_BRICK, 0, 5, 2, 5, clip);
        b.fill_with_blocks(w, clip, 4, 2, 5, 4, 3, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 3, 2, 5, 3, 4, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 2, 5, 2, 5, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 2, 5, 1, 6, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 7, 1, 5, 7, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 8, 2, 6, 8, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 2, 6, 0, 4, 8, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 0, 4, 5, 0, NETHER_FENCE, NETHER_FENCE, false);

        for var4 in 0..=6 {
            for var5 in 0..=6 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeThrone.addComponentParts`; places the "Blaze" spawner once.
fn parts_throne(piece: &mut BridgePiece, w: &mut World, clip: &StructureBoundingBox) {
    let b = piece.base.clone();
        b.fill_with_blocks(w, clip, 0, 2, 0, 6, 7, 7, 0, 0, false);
        b.fill_with_blocks(w, clip, 1, 0, 0, 5, 1, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 2, 1, 5, 2, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 3, 2, 5, 3, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 4, 3, 5, 4, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 2, 0, 1, 4, 2, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 2, 0, 5, 4, 2, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 5, 2, 1, 5, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 5, 2, 5, 5, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 5, 3, 0, 5, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 5, 3, 6, 5, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 5, 8, 5, 5, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 1, 6, 3, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 5, 6, 3, clip);
        b.fill_with_blocks(w, clip, 0, 6, 3, 0, 6, 8, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 6, 6, 3, 6, 6, 8, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 1, 6, 8, 5, 7, 8, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 2, 8, 8, 4, 8, 8, NETHER_FENCE, NETHER_FENCE, false);
        if !piece.has_spawner {
            let var4 = b.get_y_with_offset(5);
            let var5 = b.get_x_with_offset(3, 5);
            let var6 = b.get_z_with_offset(3, 5);
            if clip.is_vec_inside(var5, var4, var6) {
                piece.has_spawner = true;
                // setBlockWithNotify: a still fluid beside the spawner is woken (made flowing, tick requested).
                Fluids::new(w, true).set_block_with_notify(var5, var4, var6, block::MOB_SPAWNER);
                if w.get_block_id(var5, var4, var6) == block::MOB_SPAWNER {
                    w.tiles.spawner(var5, var4, var6, "Blaze");
                }
            }
        }

        for var4 in 0..=6 {
            for var5 in 0..=6 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeEntrance.addComponentParts`: the hall, then the lava well, whose source is ticked
/// at once with `World.scheduledUpdatesAreImmediate` so the lava runs down (and out) before returning.
fn parts_entrance(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 3, 0, 12, 4, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 5, 0, 12, 13, 12, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 5, 0, 1, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 11, 5, 0, 12, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 11, 4, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 8, 5, 11, 10, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 9, 11, 7, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 0, 4, 12, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 8, 5, 0, 10, 12, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 9, 0, 7, 12, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 11, 2, 10, 12, 10, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 8, 0, 7, 8, 0, NETHER_FENCE, NETHER_FENCE, false);
        for var4 in (1..=11).step_by(2) {
            b.fill_with_blocks(w, clip, var4, 10, 0, var4, 11, 0, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, var4, 10, 12, var4, 11, 12, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, 0, 10, var4, 0, 11, var4, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, 12, 10, var4, 12, 11, var4, NETHER_FENCE, NETHER_FENCE, false);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, var4, 13, 0, clip);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, var4, 13, 12, clip);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, 0, 13, var4, clip);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, 12, 13, var4, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, var4 + 1, 13, 0, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, var4 + 1, 13, 12, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, var4 + 1, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, 12, 13, var4 + 1, clip);
        }

        b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, 0, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, 12, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, 0, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 12, 13, 0, clip);

        for var4 in (3..=9).step_by(2) {
            b.fill_with_blocks(w, clip, 1, 7, var4, 1, 8, var4, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, 11, 7, var4, 11, 8, var4, NETHER_FENCE, NETHER_FENCE, false);
        }

        b.fill_with_blocks(w, clip, 4, 2, 0, 8, 2, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 4, 12, 2, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 0, 0, 8, 1, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 0, 9, 8, 1, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 0, 4, 3, 1, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 9, 0, 4, 12, 1, 8, NETHER_BRICK, NETHER_BRICK, false);
        for var4 in 4..=8 {
            for var5 in 0..=2 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, 12 - var5, clip);
            }
        }

        for var4 in 0..=2 {
            for var5 in 4..=8 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, 12 - var4, -1, var5, clip);
            }
        }

        b.fill_with_blocks(w, clip, 5, 5, 5, 7, 5, 7, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 1, 6, 6, 4, 6, 0, 0, false);
        b.place_block_at_current_position(w, NETHER_BRICK, 0, 6, 0, 6, clip);
        let var4 = b.get_x_with_offset(6, 6);
        let var5 = b.get_y_with_offset(5);
        let var6 = b.get_z_with_offset(6, 6);
        if clip.is_vec_inside(var4, var5, var6) {
            // Fortresses only exist in the Nether: WorldProvider.isHellWorld is true.
            let mut fluids = Fluids::new(w, true);
            // placeBlockAtCurrentPosition(lavaMoving): Chunk.setBlockIDWithMetadata runs BlockFlowing.onBlockAdded.
            fluids.set_block_and_metadata(var4, var5, var6, LAVA_MOVING, 0);
            fluids.scheduled_updates_are_immediate = true;
            fluids.flowing_update_tick(1, var4, var5, var6);
        }
}

/// `ComponentNetherBridgeCorridor5.addComponentParts`.
fn parts_corridor_5(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 4, 1, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 0, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 2, 0, 4, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 3, 1, 0, 4, 1, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 3, 3, 0, 4, 3, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 3, 1, 4, 4, 1, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 3, 3, 4, 4, 3, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 6, 0, 4, 6, 4, NETHER_BRICK, NETHER_BRICK, false);

        for var4 in 0..=4 {
            for var5 in 0..=4 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeCrossing2.addComponentParts`.
fn parts_crossing_2(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 4, 1, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 0, 5, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 2, 0, 4, 5, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 4, 0, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 2, 4, 4, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 6, 0, 4, 6, 4, NETHER_BRICK, NETHER_BRICK, false);

        for var4 in 0..=4 {
            for var5 in 0..=4 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeCorridor2.addComponentParts`.
fn parts_corridor_2(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 4, 1, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 0, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 3, 1, 0, 4, 1, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 3, 3, 0, 4, 3, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 2, 0, 4, 5, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 2, 4, 4, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 3, 4, 1, 4, 4, NETHER_FENCE, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 3, 3, 4, 3, 4, 4, NETHER_FENCE, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 6, 0, 4, 6, 4, NETHER_BRICK, NETHER_BRICK, false);

        for var4 in 0..=4 {
            for var5 in 0..=4 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeCorridor.addComponentParts`.
fn parts_corridor(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 4, 1, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 4, 2, 0, 4, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 3, 1, 4, 4, 1, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 4, 3, 3, 4, 4, 3, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 0, 5, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 4, 3, 5, 4, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 3, 4, 1, 4, 4, NETHER_FENCE, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 3, 3, 4, 3, 4, 4, NETHER_FENCE, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 6, 0, 4, 6, 4, NETHER_BRICK, NETHER_BRICK, false);

        for var4 in 0..=4 {
            for var5 in 0..=4 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var4, -1, var5, clip);
            }
        }
}

/// `ComponentNetherBridgeCorridor3.addComponentParts`.
fn parts_corridor_3(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        let var4 = b.get_metadata_with_offset(NETHER_STAIRS, 2);

        for var5 in 0..=9 {
            let var6 = max(1, 7 - var5);
            let var7 = min(max(var6 + 5, 14 - var5), 13);
            let var8 = var5;
            b.fill_with_blocks(w, clip, 0, 0, var5, 4, var6, var5, NETHER_BRICK, NETHER_BRICK, false);
            b.fill_with_blocks(w, clip, 1, var6 + 1, var5, 3, var7 - 1, var5, 0, 0, false);
            if var5 <= 6 {
                b.place_block_at_current_position(w, NETHER_STAIRS, var4, 1, var6 + 1, var5, clip);
                b.place_block_at_current_position(w, NETHER_STAIRS, var4, 2, var6 + 1, var5, clip);
                b.place_block_at_current_position(w, NETHER_STAIRS, var4, 3, var6 + 1, var5, clip);
            }

            b.fill_with_blocks(w, clip, 0, var7, var5, 4, var7, var5, NETHER_BRICK, NETHER_BRICK, false);
            b.fill_with_blocks(w, clip, 0, var6 + 1, var5, 0, var7 - 1, var5, NETHER_BRICK, NETHER_BRICK, false);
            b.fill_with_blocks(w, clip, 4, var6 + 1, var5, 4, var7 - 1, var5, NETHER_BRICK, NETHER_BRICK, false);
            if (var5 & 1) == 0 {
                b.fill_with_blocks(w, clip, 0, var6 + 2, var5, 0, var6 + 3, var5, NETHER_FENCE, NETHER_FENCE, false);
                b.fill_with_blocks(w, clip, 4, var6 + 2, var5, 4, var6 + 3, var5, NETHER_FENCE, NETHER_FENCE, false);
            }

            for var9 in 0..=4 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var9, -1, var8, clip);
            }
        }
}

/// `ComponentNetherBridgeCorridor4.addComponentParts`.
fn parts_corridor_4(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 0, 0, 8, 1, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 8, 5, 8, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 6, 0, 8, 6, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 0, 2, 5, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 2, 0, 8, 5, 0, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 3, 0, 1, 4, 0, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 7, 3, 0, 7, 4, 0, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 2, 4, 8, 2, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 1, 4, 2, 2, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 6, 1, 4, 7, 2, 4, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 3, 8, 8, 3, 8, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 3, 6, 0, 3, 7, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 8, 3, 6, 8, 3, 7, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 0, 3, 4, 0, 5, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 8, 3, 4, 8, 5, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 3, 5, 2, 5, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 6, 3, 5, 7, 5, 5, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 1, 4, 5, 1, 5, 5, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 7, 4, 5, 7, 5, 5, NETHER_FENCE, NETHER_FENCE, false);

        for var4 in 0..=5 {
            for var5 in 0..=8 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var5, -1, var4, clip);
            }
        }
}

/// `ComponentNetherBridgeNetherBrickRoom.addComponentParts`.
fn parts_nether_brick_room(b: &ComponentBase, w: &mut World, clip: &StructureBoundingBox) {
        b.fill_with_blocks(w, clip, 0, 3, 0, 12, 4, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 5, 0, 12, 13, 12, 0, 0, false);
        b.fill_with_blocks(w, clip, 0, 5, 0, 1, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 11, 5, 0, 12, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 11, 4, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 8, 5, 11, 10, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 9, 11, 7, 12, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 0, 4, 12, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 8, 5, 0, 10, 12, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 5, 9, 0, 7, 12, 1, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 11, 2, 10, 12, 10, NETHER_BRICK, NETHER_BRICK, false);
        for var4 in (1..=11).step_by(2) {
            b.fill_with_blocks(w, clip, var4, 10, 0, var4, 11, 0, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, var4, 10, 12, var4, 11, 12, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, 0, 10, var4, 0, 11, var4, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, 12, 10, var4, 12, 11, var4, NETHER_FENCE, NETHER_FENCE, false);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, var4, 13, 0, clip);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, var4, 13, 12, clip);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, 0, 13, var4, clip);
            b.place_block_at_current_position(w, NETHER_BRICK, 0, 12, 13, var4, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, var4 + 1, 13, 0, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, var4 + 1, 13, 12, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, var4 + 1, clip);
            b.place_block_at_current_position(w, NETHER_FENCE, 0, 12, 13, var4 + 1, clip);
        }

        b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, 0, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, 12, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 0, 13, 0, clip);
        b.place_block_at_current_position(w, NETHER_FENCE, 0, 12, 13, 0, clip);

        for var4 in (3..=9).step_by(2) {
            b.fill_with_blocks(w, clip, 1, 7, var4, 1, 8, var4, NETHER_FENCE, NETHER_FENCE, false);
            b.fill_with_blocks(w, clip, 11, 7, var4, 11, 8, var4, NETHER_FENCE, NETHER_FENCE, false);
        }

        let var4 = b.get_metadata_with_offset(NETHER_STAIRS, 3);
        for var5 in 0..=6 {
            let var6 = var5 + 4;

            for var7 in 5..=7 {
                b.place_block_at_current_position(w, NETHER_STAIRS, var4, var7, 5 + var5, var6, clip);
            }

            if var6 >= 5 && var6 <= 8 {
                b.fill_with_blocks(w, clip, 5, 5, var6, 7, var5 + 4, var6, NETHER_BRICK, NETHER_BRICK, false);
            } else if var6 >= 9 && var6 <= 10 {
                b.fill_with_blocks(w, clip, 5, 8, var6, 7, var5 + 4, var6, NETHER_BRICK, NETHER_BRICK, false);
            }

            if var5 >= 1 {
                b.fill_with_blocks(w, clip, 5, 6 + var5, var6, 7, 9 + var5, var6, 0, 0, false);
            }
        }

        for var5 in 5..=7 {
            b.place_block_at_current_position(w, NETHER_STAIRS, var4, var5, 12, 11, clip);
        }

        b.fill_with_blocks(w, clip, 5, 6, 7, 5, 7, 7, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 7, 6, 7, 7, 7, 7, NETHER_FENCE, NETHER_FENCE, false);
        b.fill_with_blocks(w, clip, 5, 13, 12, 7, 13, 12, 0, 0, false);
        b.fill_with_blocks(w, clip, 2, 5, 2, 3, 5, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 9, 3, 5, 10, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 2, 5, 4, 2, 5, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 9, 5, 2, 10, 5, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 9, 5, 9, 10, 5, 10, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 10, 5, 4, 10, 5, 8, NETHER_BRICK, NETHER_BRICK, false);
        let var5 = b.get_metadata_with_offset(NETHER_STAIRS, 0);
        let var6 = b.get_metadata_with_offset(NETHER_STAIRS, 1);
        b.place_block_at_current_position(w, NETHER_STAIRS, var6, 4, 5, 2, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var6, 4, 5, 3, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var6, 4, 5, 9, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var6, 4, 5, 10, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var5, 8, 5, 2, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var5, 8, 5, 3, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var5, 8, 5, 9, clip);
        b.place_block_at_current_position(w, NETHER_STAIRS, var5, 8, 5, 10, clip);
        b.fill_with_blocks(w, clip, 3, 4, 4, 4, 4, 8, SOUL_SAND, SOUL_SAND, false);
        b.fill_with_blocks(w, clip, 8, 4, 4, 9, 4, 8, SOUL_SAND, SOUL_SAND, false);
        b.fill_with_blocks(w, clip, 3, 5, 4, 4, 5, 8, NETHER_WART, NETHER_WART, false);
        b.fill_with_blocks(w, clip, 8, 5, 4, 9, 5, 8, NETHER_WART, NETHER_WART, false);
        b.fill_with_blocks(w, clip, 4, 2, 0, 8, 2, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 2, 4, 12, 2, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 0, 0, 8, 1, 3, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 4, 0, 9, 8, 1, 12, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 0, 0, 4, 3, 1, 8, NETHER_BRICK, NETHER_BRICK, false);
        b.fill_with_blocks(w, clip, 9, 0, 4, 12, 1, 8, NETHER_BRICK, NETHER_BRICK, false);
        for var7 in 4..=8 {
            for var8 in 0..=2 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var7, -1, var8, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var7, -1, 12 - var8, clip);
            }
        }

        for var7 in 0..=2 {
            for var8 in 4..=8 {
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, var7, -1, var8, clip);
                b.fill_current_position_blocks_downwards(w, NETHER_BRICK, 0, 12 - var7, -1, var8, clip);
            }
        }
}
