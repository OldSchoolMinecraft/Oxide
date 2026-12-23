//! Strongholds of Minecraft Beta 1.9 pre6: `MapGenStronghold`, `StructureStrongholdStart`,
//! `StructureStrongholdPieces` and every `ComponentStronghold*` piece, value for value.
//!
//! Java keeps the weighted piece list, the forced next piece and the total weight in statics of
//! `StructureStrongholdPieces`; here they are the fields of [`StrongholdLayout`], made anew for each start
//! (which is what `prepareStructurePieces` does), with the same draw order.
#![allow(dead_code, clippy::all)]
use super::framework::*;

/// Block ids used by strongholds beyond those in `framework::block` (vanilla 1.9pre6 numbering).
pub mod sblock {
    pub const WATER_MOVING: i32 = 8;
    pub const LAVA_MOVING: i32 = 10;
    pub const DOUBLE_SLAB: i32 = 43;
    pub const SLAB: i32 = 44;
    pub const BOOKSHELF: i32 = 47;
    /// `Block.silverfish` (97).
    pub const SILVERFISH: i32 = 97;
    /// `Block.stoneBrick` (98).
    pub const STONE_BRICK: i32 = 98;
    /// `Block.fenceIron` (101), iron bars.
    pub const IRON_BARS: i32 = 101;
    /// `Block.field_40202_bJ` (120), the end portal frame.
    pub const END_PORTAL_FRAME: i32 = 120;
}
use sblock::*;

/// Biome ids of `MapGenStronghold.allowedBiomeGenBases`, in its order: desert, forest, extreme hills, swampland.
pub const ALLOWED_BIOMES: [i32; 4] = [2, 4, 3, 6];
/// Release 1.0's, which adds the taiga, the ice plains and the ice mountains.
const RELEASE_BIOMES: [i32; 7] = [2, 4, 3, 6, 5, 12, 13];

/// `ComponentStrongholdRoomCrossing.field_35061_c`: the loot of the storeroom chest.
pub const ROOM_CROSSING_LOOT: [StructurePieceTreasure; 7] = [
    StructurePieceTreasure::new(265, 0, 1, 5, 10), // ingotIron
    StructurePieceTreasure::new(266, 0, 1, 3, 5),  // ingotGold
    StructurePieceTreasure::new(331, 0, 4, 9, 5),  // redstone
    StructurePieceTreasure::new(263, 0, 3, 8, 10), // coal
    StructurePieceTreasure::new(297, 0, 1, 3, 15), // bread
    StructurePieceTreasure::new(260, 0, 1, 3, 15), // appleRed
    StructurePieceTreasure::new(257, 0, 1, 1, 1),  // pickaxeSteel
];

/// `ComponentStrongholdChestCorridor.field_40013_a`: the loot of the corridor chest.
pub const CHEST_CORRIDOR_LOOT: [StructurePieceTreasure; 14] = [
    StructurePieceTreasure::new(368, 0, 1, 1, 10), // enderPearl
    StructurePieceTreasure::new(264, 0, 1, 3, 3),  // diamond
    StructurePieceTreasure::new(265, 0, 1, 5, 10), // ingotIron
    StructurePieceTreasure::new(266, 0, 1, 3, 5),  // ingotGold
    StructurePieceTreasure::new(331, 0, 4, 9, 5),  // redstone
    StructurePieceTreasure::new(297, 0, 1, 3, 15), // bread
    StructurePieceTreasure::new(260, 0, 1, 3, 15), // appleRed
    StructurePieceTreasure::new(257, 0, 1, 1, 5),  // pickaxeSteel
    StructurePieceTreasure::new(267, 0, 1, 1, 5),  // swordSteel
    StructurePieceTreasure::new(307, 0, 1, 1, 5),  // plateSteel
    StructurePieceTreasure::new(306, 0, 1, 1, 5),  // helmetSteel
    StructurePieceTreasure::new(308, 0, 1, 1, 5),  // legsSteel
    StructurePieceTreasure::new(309, 0, 1, 1, 5),  // bootsSteel
    StructurePieceTreasure::new(322, 0, 1, 1, 1),  // appleGold
];

/// `ComponentStrongholdLibrary.field_35056_b`: the loot of the library chests.
pub const LIBRARY_LOOT: [StructurePieceTreasure; 4] = [
    StructurePieceTreasure::new(340, 0, 1, 3, 20), // book
    StructurePieceTreasure::new(339, 0, 2, 7, 20), // paper
    StructurePieceTreasure::new(358, 0, 1, 1, 1),  // map
    StructurePieceTreasure::new(345, 0, 1, 1, 1),  // compass
];

/// `EnumDoor`: what closes the entrance of a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnumDoor {
    Opening,
    WoodDoor,
    Grates,
    IronDoor,
}

/// `StructureStrongholdStones`: the wall material of strongholds.
pub struct StrongholdStones;

impl StructurePieceBlockSelector for StrongholdStones {
    /// `StructureStrongholdStones.selectBlocks`: air inside; on the faces stone brick, 20 % cracked
    /// (metadata 2), 30 % mossy (1), 5 % silverfish block with metadata 2, else plain. One `nextFloat` per
    /// face position, none inside.
    fn select_blocks(&mut self, rand: &mut JavaRandom, _x: i32, _y: i32, _z: i32, edge: bool) -> (i32, i32) {
        if !edge {
            return (0, 0);
        }
        let f = rand.next_float();
        if f < 0.2 {
            (STONE_BRICK, 2)
        } else if f < 0.5 {
            (STONE_BRICK, 1)
        } else if f < 0.55 {
            (SILVERFISH, 2)
        } else {
            (STONE_BRICK, 0)
        }
    }
}

/// The piece classes that take part in the weighted selection (`StructureStrongholdPieceWeight.pieceClass`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceClass {
    Straight,
    Prison,
    LeftTurn,
    RightTurn,
    RoomCrossing,
    StairsStraight,
    Stairs,
    Crossing,
    ChestCorridor,
    Library,
    PortalRoom,
}

/// `StructureStrongholdPieceWeight` (and its subclasses `...Weight2` for the library and `...Weight3` for the
/// portal room, told apart by `piece_class`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PieceWeight {
    /// `pieceClass`.
    pub piece_class: PieceClass,
    /// `pieceWeight`.
    pub weight: i32,
    /// `instancesSpawned`.
    pub spawned: i32,
    /// `instancesLimit`, 0 = unlimited.
    pub limit: i32,
}

impl PieceWeight {
    /// `StructureStrongholdPieceWeight.canSpawnMoreStructuresOfType`: under the limit, and for the library
    /// (`Weight2`) only at depth above 4, for the portal room (`Weight3`) only at depth above 5.
    pub fn can_spawn_more_structures_of_type(&self, depth: i32) -> bool {
        self.can_spawn_more_structures()
            && match self.piece_class {
                PieceClass::Library => depth > 4,
                PieceClass::PortalRoom => depth > 5,
                _ => true,
            }
    }

    /// `StructureStrongholdPieceWeight.canSpawnMoreStructures`.
    pub fn can_spawn_more_structures(&self) -> bool {
        self.limit == 0 || self.spawned < self.limit
    }
}

/// `StructureStrongholdPieces.pieceWeightArray`: class, weight, limit, in vanilla order.
pub const PIECE_WEIGHTS: [(PieceClass, i32, i32); 11] = [
    (PieceClass::Straight, 40, 0),
    (PieceClass::Prison, 5, 5),
    (PieceClass::LeftTurn, 20, 0),
    (PieceClass::RightTurn, 20, 0),
    (PieceClass::RoomCrossing, 10, 6),
    (PieceClass::StairsStraight, 5, 5),
    (PieceClass::Stairs, 5, 5),
    (PieceClass::Crossing, 5, 4),
    (PieceClass::ChestCorridor, 5, 4),
    (PieceClass::Library, 10, 2),
    (PieceClass::PortalRoom, 20, 1),
];

/// `pieceWeightArray` of Beta 1.8.1: no chest corridor and no portal room, one library, and more stairs.
const ADVENTURE_WEIGHTS: [(PieceClass, i32, i32); 9] = [
    (PieceClass::Straight, 40, 0),
    (PieceClass::Prison, 5, 5),
    (PieceClass::LeftTurn, 20, 0),
    (PieceClass::RightTurn, 20, 0),
    (PieceClass::RoomCrossing, 10, 6),
    (PieceClass::StairsStraight, 5, 10),
    (PieceClass::Stairs, 5, 10),
    (PieceClass::Crossing, 5, 4),
    (PieceClass::Library, 10, 1),
];

/// The class-specific fields of a piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PieceData {
    /// `ComponentStrongholdStairs`; `is_start` is `field_35036_a` and marks the `ComponentStrongholdStairs2`
    /// the stronghold starts with. `portal_room` is `ComponentStrongholdStairs2.field_40009_b`: the box of the
    /// portal room as it was laid out (before the start was moved down), if one was made.
    Stairs { is_start: bool, portal_room: Option<StructureBoundingBox> },
    /// `ComponentStrongholdStraight`: `field_35048_b` (side exit on the left), `field_35049_c` (on the right).
    Straight { left: bool, right: bool },
    /// `ComponentStrongholdPrison`.
    Prison,
    /// `ComponentStrongholdLeftTurn`.
    LeftTurn,
    /// `ComponentStrongholdRightTurn`. Ported for completeness; vanilla never makes one (see `construct`).
    RightTurn,
    /// `ComponentStrongholdRoomCrossing`: `field_35060_b`, 0 = pillar, 1 = fountain, 2 = storeroom, 3 and 4 empty.
    RoomCrossing { room_type: i32 },
    /// `ComponentStrongholdStairsStraight`.
    StairsStraight,
    /// `ComponentStrongholdCrossing`: `field_35042_b`, `field_35043_c`, `field_35040_d`, `field_35041_e`.
    Crossing { left_low: bool, left_high: bool, right_low: bool, right_high: bool },
    /// `ComponentStrongholdChestCorridor`: `field_40012_c`, set once the chest has been placed.
    ChestCorridor { has_chest: bool },
    /// `ComponentStrongholdLibrary`: `field_35057_c`, the two-storey variant.
    Library { tall: bool },
    /// `ComponentStrongholdPortalRoom`: `field_40015_a`, set once the silverfish spawner has been placed.
    PortalRoom { has_spawner: bool },
    /// `ComponentStrongholdCorridor`: `field_35052_a`, its length (1 to 3).
    Corridor { steps: i32 },
}

/// The y of the floor of the start staircase while the stronghold is laid out.
const LAYOUT_START_Y: i32 = 64;

/// A stronghold piece: `ComponentStronghold` and its subclasses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrongholdPiece {
    /// The `StructureComponent` fields.
    pub base: ComponentBase,
    /// The entrance door of the piece (the `EnumDoor` field each class has; `Opening` where it has none).
    pub door: EnumDoor,
    /// The class and its own fields.
    pub data: PieceData,
}

/// `ComponentStronghold.getRandomDoor`: one `nextInt(5)`; 0 and 1 give an opening.
pub fn get_random_door(rand: &mut JavaRandom) -> EnumDoor {
    match rand.next_int(5) {
        2 => EnumDoor::WoodDoor,
        3 => EnumDoor::Grates,
        4 => EnumDoor::IronDoor,
        _ => EnumDoor::Opening,
    }
}

/// `ComponentStronghold.canStrongholdGoDeeper`.
fn can_stronghold_go_deeper(bb: &StructureBoundingBox) -> bool {
    bb.min_y > 10
}

/// `StructureComponent.getIntersectingStructureComponent` over the typed piece list.
fn intersecting(pieces: &[StrongholdPiece], bb: &StructureBoundingBox) -> Option<usize> {
    get_intersecting_structure_component(pieces.iter().map(|piece| &piece.base.bounding_box), bb)
}

/// The test shared by the static factories: deep enough and touching no other piece.
fn fits(pieces: &[StrongholdPiece], bb: &StructureBoundingBox) -> bool {
    can_stronghold_go_deeper(bb) && intersecting(pieces, bb).is_none()
}

impl StrongholdPiece {
    /// `new ComponentStrongholdStairs2(0, rand, x, z)` (through `ComponentStrongholdStairs(int, Random, int,
    /// int)`): the start staircase, facing `nextInt(4)`, at y 64 to 74.
    pub fn new_start(rand: &mut JavaRandom, x: i32, z: i32) -> Self {
        let mode = rand.next_int(4);
        let bb = StructureBoundingBox::new(x, LAYOUT_START_Y, z, x + 5 - 1, 74, z + 5 - 1);
        Self {
            base: ComponentBase::new(0, mode, bb),
            door: EnumDoor::Opening,
            data: PieceData::Stairs { is_start: true, portal_room: None },
        }
    }

    /// The constructor `(int, Random, StructureBoundingBox, int)` of the class `class`, with its draws in
    /// order: the door first (`nextInt(5)`, not for the portal room), then the class's own.
    fn construct(class: PieceClass, depth: i32, rand: &mut JavaRandom, bb: StructureBoundingBox, mode: i32) -> Self {
        let base = ComponentBase::new(depth, mode, bb);
        let (door, data) = match class {
            PieceClass::Straight => {
                let door = get_random_door(rand);
                let left = rand.next_int(2) == 0;
                let right = rand.next_int(2) == 0;
                (door, PieceData::Straight { left, right })
            }
            PieceClass::Prison => (get_random_door(rand), PieceData::Prison),
            PieceClass::LeftTurn => (get_random_door(rand), PieceData::LeftTurn),
            // Java quirk: `ComponentStrongholdRightTurn.func_35045_a` is the static method inherited from
            // `ComponentStrongholdLeftTurn`, so the right-turn entry of the weight list makes a second kind
            // of *left* turn. `ComponentStrongholdRightTurn` is never instantiated by vanilla.
            PieceClass::RightTurn => (get_random_door(rand), PieceData::LeftTurn),
            PieceClass::RoomCrossing => {
                let door = get_random_door(rand);
                (door, PieceData::RoomCrossing { room_type: rand.next_int(5) })
            }
            PieceClass::StairsStraight => (get_random_door(rand), PieceData::StairsStraight),
            PieceClass::Stairs => (get_random_door(rand), PieceData::Stairs { is_start: false, portal_room: None }),
            PieceClass::Crossing => {
                let door = get_random_door(rand);
                let left_low = rand.next_boolean();
                let left_high = rand.next_boolean();
                let right_low = rand.next_boolean();
                let right_high = rand.next_int(3) > 0;
                (door, PieceData::Crossing { left_low, left_high, right_low, right_high })
            }
            PieceClass::ChestCorridor => (get_random_door(rand), PieceData::ChestCorridor { has_chest: false }),
            PieceClass::Library => (get_random_door(rand), PieceData::Library { tall: bb.get_y_size() > 6 }),
            PieceClass::PortalRoom => (EnumDoor::Opening, PieceData::PortalRoom { has_spawner: false }),
        };
        Self { base, door, data }
    }

    /// `new ComponentStrongholdCorridor(depth, rand, bb, mode)`: no draws; its length is the box size along
    /// the facing.
    fn new_corridor(depth: i32, bb: StructureBoundingBox, mode: i32) -> Self {
        let steps = if mode != 2 && mode != 0 { bb.get_x_size() } else { bb.get_z_size() };
        Self { base: ComponentBase::new(depth, mode, bb), door: EnumDoor::Opening, data: PieceData::Corridor { steps } }
    }

    /// The simple name of the Java class of the piece.
    pub fn java_class_name(&self) -> &'static str {
        match self.data {
            PieceData::Stairs { is_start: true, .. } => "ComponentStrongholdStairs2",
            PieceData::Stairs { .. } => "ComponentStrongholdStairs",
            PieceData::Straight { .. } => "ComponentStrongholdStraight",
            PieceData::Prison => "ComponentStrongholdPrison",
            PieceData::LeftTurn => "ComponentStrongholdLeftTurn",
            PieceData::RightTurn => "ComponentStrongholdRightTurn",
            PieceData::RoomCrossing { .. } => "ComponentStrongholdRoomCrossing",
            PieceData::StairsStraight => "ComponentStrongholdStairsStraight",
            PieceData::Crossing { .. } => "ComponentStrongholdCrossing",
            PieceData::ChestCorridor { .. } => "ComponentStrongholdChestCorridor",
            PieceData::Library { .. } => "ComponentStrongholdLibrary",
            PieceData::PortalRoom { .. } => "ComponentStrongholdPortalRoom",
            PieceData::Corridor { .. } => "ComponentStrongholdCorridor",
        }
    }

    /// `StructureComponent.func_40008_a_`, with the override of `ComponentStrongholdStairs2.func_40008_a_`:
    /// the start staircase answers with the centre of its portal room when it has one.
    pub fn position(&self) -> (i32, i32, i32) {
        if let PieceData::Stairs { is_start: true, portal_room: Some(room) } = &self.data {
            // Every box of a start moves by the same amount; the start staircase was laid out at y 64.
            let mut room = *room;
            room.offset(0, self.base.bounding_box.min_y - LAYOUT_START_Y, 0);
            return (room.center_x(), room.center_y(), room.center_z());
        }
        self.base.center()
    }
}

/// The per-start state Java keeps in statics of `StructureStrongholdPieces` and in fields of the start
/// staircase (`ComponentStrongholdStairs2`).
#[derive(Clone, Debug)]
pub struct StrongholdLayout {
    /// `StructureStrongholdPieces.structurePieceList`: the classes still available, in array order.
    pub piece_list: Vec<PieceWeight>,
    /// `StructureStrongholdPieces.field_40752_d`: a class to try first for the next piece.
    pub forced_class: Option<PieceClass>,
    /// `StructureStrongholdPieces.totalWeight`.
    pub total_weight: i32,
    /// `ComponentStrongholdStairs2.field_35038_a`: the class of the last piece picked by weight, which
    /// cannot be picked twice in a row.
    pub last_class: Option<PieceClass>,
    /// `ComponentStrongholdStairs2.field_35037_b`: indices of pieces whose `buildComponent` is still to run.
    pub pending: Vec<usize>,
    /// Beta 1.8.1's crossing and start.
    adventure: bool,
}

impl StrongholdLayout {
    /// `StructureStrongholdPieces.prepareStructurePieces`.
    pub fn new() -> Self {
        Self {
            piece_list: PIECE_WEIGHTS
                .iter()
                .map(|&(piece_class, weight, limit)| PieceWeight { piece_class, weight, spawned: 0, limit })
                .collect(),
            forced_class: None,
            total_weight: 0,
            last_class: None,
            pending: Vec::new(),
            adventure: false,
        }
    }

    /// `prepareStructurePieces` of Beta 1.8.1.
    fn adventure() -> Self {
        let mut layout = Self::new();
        layout.piece_list = ADVENTURE_WEIGHTS
            .map(|(piece_class, weight, limit)| PieceWeight { piece_class, weight, spawned: 0, limit })
            .to_vec();
        layout.adventure = true;
        layout
    }

    /// `StructureStrongholdPieces.canAddStructurePieces`: sums the weights of the remaining classes into
    /// `total_weight`; true while a class with a limit is still under it.
    fn can_add_structure_pieces(&mut self) -> bool {
        self.total_weight = self.piece_list.iter().map(|w| w.weight).sum();
        self.piece_list.iter().any(|w| w.limit > 0 && w.spawned < w.limit)
    }
}

impl Default for StrongholdLayout {
    fn default() -> Self {
        Self::new()
    }
}

/// `StructureStrongholdPieces.getStrongholdComponentFromWeightedPiece`: the static factory of the class
/// (`func_35047_a`, `func_35063_a`, `func_35045_a`, `func_35059_a`, `func_35053_a`,
/// `getStrongholdStairsComponent`, `func_35039_a`, `func_40010_a`, `func_35055_a`, `func_40014_a`): the piece
/// at `(x, y, z)` facing `mode`, or `None` when its box is too low (`minY <= 10`) or touches another piece.
#[allow(clippy::too_many_arguments)]
fn get_stronghold_component_from_weighted_piece(
    class: PieceClass,
    pieces: &[StrongholdPiece],
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    mode: i32,
    depth: i32,
    adventure: bool,
) -> Option<StrongholdPiece> {
    let make = |ox, oy, sx, sy, sz| StructureBoundingBox::get_component_to_add_bounding_box(x, y, z, ox, oy, 0, sx, sy, sz, mode);
    let bb = match class {
        PieceClass::Straight => make(-1, -1, 5, 5, 7),
        PieceClass::Prison => make(-1, -1, 9, 5, 11),
        PieceClass::LeftTurn | PieceClass::RightTurn => make(-1, -1, 5, 5, 5),
        PieceClass::RoomCrossing => make(-4, -1, 11, 7, 11),
        PieceClass::StairsStraight => make(-1, -7, 5, 11, 8),
        PieceClass::Stairs => make(-1, -7, 5, 11, 5),
        PieceClass::Crossing => make(-4, -3, 10, 9, 11),
        PieceClass::ChestCorridor => make(-1, -1, 5, 5, 7),
        PieceClass::Library => {
            // ComponentStrongholdLibrary.func_35055_a: the tall library, else the low one.
            let tall = make(-4, -1, 14, 11, 15);
            if fits(pieces, &tall) {
                tall
            } else {
                make(-4, -1, 14, 6, 15)
            }
        }
        PieceClass::PortalRoom => make(-4, -1, 11, 8, 16),
    };
    if !fits(pieces, &bb) {
        return None;
    }
    if adventure && class == PieceClass::Crossing {
        // ComponentStrongholdCrossing of Beta 1.8.1 tosses a coin for its fourth door as for the others.
        let door = get_random_door(rand);
        let [left_low, left_high, right_low, right_high] = std::array::from_fn(|_| rand.next_boolean());
        let data = PieceData::Crossing { left_low, left_high, right_low, right_high };
        return Some(StrongholdPiece { base: ComponentBase::new(depth, mode, bb), door, data });
    }
    Some(StrongholdPiece::construct(class, depth, rand, bb, mode))
}

/// `ComponentStrongholdCorridor.func_35051_a`: the box of a filler corridor of 1 to 3 blocks leading up to the
/// piece in the way, if that piece is on the same level.
fn corridor_box(pieces: &[StrongholdPiece], x: i32, y: i32, z: i32, mode: i32) -> Option<StructureBoundingBox> {
    let make = |length| StructureBoundingBox::get_component_to_add_bounding_box(x, y, z, -1, -1, 0, 5, 5, length, mode);
    let bb = make(4);
    let other = pieces[intersecting(pieces, &bb)?].base.bounding_box;
    if other.min_y == bb.min_y {
        for length in (1..=3).rev() {
            if !other.intersects_with(&make(length - 1)) {
                return Some(make(length));
            }
        }
    }
    None
}

/// `StructureStrongholdPieces.func_35847_b`: picks and makes the next piece. The forced class first; then up
/// to five weighted draws; then a filler corridor.
#[allow(clippy::too_many_arguments)]
fn pick_piece(
    layout: &mut StrongholdLayout,
    pieces: &[StrongholdPiece],
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    mode: i32,
    depth: i32,
) -> Option<StrongholdPiece> {
    if !layout.can_add_structure_pieces() {
        return None;
    }
    if let Some(class) = layout.forced_class.take() {
        // Not counted in instancesSpawned and not remembered as the last class.
        if let Some(piece) = get_stronghold_component_from_weighted_piece(class, pieces, rand, x, y, z, mode, depth, layout.adventure) {
            return Some(piece);
        }
    }
    for _ in 0..5 {
        let mut roll = rand.next_int(layout.total_weight);
        let mut index = 0;
        while index < layout.piece_list.len() {
            let weight = layout.piece_list[index];
            roll -= weight.weight;
            if roll < 0 {
                if !weight.can_spawn_more_structures_of_type(depth) || layout.last_class == Some(weight.piece_class) {
                    break;
                }
                let piece = get_stronghold_component_from_weighted_piece(weight.piece_class, pieces, rand, x, y, z, mode, depth, layout.adventure);
                if let Some(piece) = piece {
                    layout.piece_list[index].spawned += 1;
                    layout.last_class = Some(weight.piece_class);
                    if !layout.piece_list[index].can_spawn_more_structures() {
                        layout.piece_list.remove(index);
                    }
                    return Some(piece);
                }
                // Java keeps iterating with the roll still negative: every later class in the list is
                // tried in turn until one fits or one is refused.
            }
            index += 1;
        }
    }
    let bb = corridor_box(pieces, x, y, z, mode)?;
    if bb.min_y > 1 {
        Some(StrongholdPiece::new_corridor(depth, bb, mode))
    } else {
        None
    }
}

/// `StructureStrongholdPieces.func_35850_a` / `func_35848_c`: adds the next piece at `(x, y, z)` facing
/// `mode` for a parent of depth `depth`, unless the depth is over 50 or the place is more than 112 blocks
/// (in x or z) from the start staircase. Returns its index.
#[allow(clippy::too_many_arguments)]
fn next_component(
    layout: &mut StrongholdLayout,
    pieces: &mut Vec<StrongholdPiece>,
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    mode: i32,
    depth: i32,
) -> Option<usize> {
    if depth > 50 {
        return None;
    }
    let start = pieces[0].base.bounding_box;
    if (x - start.min_x).abs() <= 112 && (z - start.min_z).abs() <= 112 {
        let piece = pick_piece(layout, pieces, rand, x, y, z, mode, depth + 1)?;
        pieces.push(piece);
        layout.pending.push(pieces.len() - 1);
        return Some(pieces.len() - 1);
    }
    None
}

/// `ComponentStronghold.func_35028_a`: the next piece straight ahead, `across` blocks across and `up` blocks
/// above the floor.
fn next_forward(
    layout: &mut StrongholdLayout,
    pieces: &mut Vec<StrongholdPiece>,
    rand: &mut JavaRandom,
    base: &ComponentBase,
    across: i32,
    up: i32,
) -> Option<usize> {
    let bb = &base.bounding_box;
    let mode = base.coord_base_mode;
    let depth = base.component_type;
    match mode {
        0 => next_component(layout, pieces, rand, bb.min_x + across, bb.min_y + up, bb.max_z + 1, mode, depth),
        1 => next_component(layout, pieces, rand, bb.min_x - 1, bb.min_y + up, bb.min_z + across, mode, depth),
        2 => next_component(layout, pieces, rand, bb.min_x + across, bb.min_y + up, bb.min_z - 1, mode, depth),
        3 => next_component(layout, pieces, rand, bb.max_x + 1, bb.min_y + up, bb.min_z + across, mode, depth),
        _ => None,
    }
}

/// `ComponentStronghold.func_35032_b`: the next piece through the low-coordinate side wall (west for
/// facings 0 and 2, north for 1 and 3), `up` blocks above the floor and `along` blocks along the wall.
fn next_left(
    layout: &mut StrongholdLayout,
    pieces: &mut Vec<StrongholdPiece>,
    rand: &mut JavaRandom,
    base: &ComponentBase,
    up: i32,
    along: i32,
) -> Option<usize> {
    let bb = &base.bounding_box;
    let depth = base.component_type;
    match base.coord_base_mode {
        0 | 2 => next_component(layout, pieces, rand, bb.min_x - 1, bb.min_y + up, bb.min_z + along, 1, depth),
        1 | 3 => next_component(layout, pieces, rand, bb.min_x + along, bb.min_y + up, bb.min_z - 1, 2, depth),
        _ => None,
    }
}

/// `ComponentStronghold.func_35029_c`: the next piece through the high-coordinate side wall (east for
/// facings 0 and 2, south for 1 and 3).
fn next_right(
    layout: &mut StrongholdLayout,
    pieces: &mut Vec<StrongholdPiece>,
    rand: &mut JavaRandom,
    base: &ComponentBase,
    up: i32,
    along: i32,
) -> Option<usize> {
    let bb = &base.bounding_box;
    let depth = base.component_type;
    match base.coord_base_mode {
        0 | 2 => next_component(layout, pieces, rand, bb.max_x + 1, bb.min_y + up, bb.min_z + along, 3, depth),
        1 | 3 => next_component(layout, pieces, rand, bb.min_x + along, bb.min_y + up, bb.max_z + 1, 0, depth),
        _ => None,
    }
}

/// `buildComponent` of every stronghold piece class: asks for the pieces behind the exits of `pieces[index]`.
/// `pieces[0]` is the start staircase (`var1` in Java).
pub fn build_component(
    layout: &mut StrongholdLayout,
    pieces: &mut Vec<StrongholdPiece>,
    index: usize,
    rand: &mut JavaRandom,
) {
    let base = pieces[index].base.clone();
    let mode = base.coord_base_mode;
    let turned = mode == 2 || mode == 3;
    match pieces[index].data.clone() {
        // ComponentStrongholdStairs.buildComponent
        PieceData::Stairs { is_start, .. } => {
            if is_start && !layout.adventure {
                layout.forced_class = Some(PieceClass::Crossing);
            }
            next_forward(layout, pieces, rand, &base, 1, 1);
        }
        // ComponentStrongholdStraight.buildComponent
        PieceData::Straight { left, right } => {
            next_forward(layout, pieces, rand, &base, 1, 1);
            if left {
                next_left(layout, pieces, rand, &base, 1, 2);
            }
            if right {
                next_right(layout, pieces, rand, &base, 1, 2);
            }
        }
        // ComponentStrongholdPrison / StairsStraight / ChestCorridor .buildComponent
        PieceData::Prison | PieceData::StairsStraight | PieceData::ChestCorridor { .. } => {
            next_forward(layout, pieces, rand, &base, 1, 1);
        }
        // ComponentStrongholdLeftTurn.buildComponent
        PieceData::LeftTurn => {
            if !turned {
                next_right(layout, pieces, rand, &base, 1, 1);
            } else {
                next_left(layout, pieces, rand, &base, 1, 1);
            }
        }
        // ComponentStrongholdRightTurn.buildComponent
        PieceData::RightTurn => {
            if !turned {
                next_left(layout, pieces, rand, &base, 1, 1);
            } else {
                next_right(layout, pieces, rand, &base, 1, 1);
            }
        }
        // ComponentStrongholdRoomCrossing.buildComponent
        PieceData::RoomCrossing { .. } => {
            next_forward(layout, pieces, rand, &base, 4, 1);
            next_left(layout, pieces, rand, &base, 1, 4);
            next_right(layout, pieces, rand, &base, 1, 4);
        }
        // ComponentStrongholdCrossing.buildComponent
        PieceData::Crossing { left_low, left_high, right_low, right_high } => {
            let (mut low, mut high) = (3, 5);
            if (mode == 1 || mode == 2) && !layout.adventure {
                low = 8 - low;
                high = 8 - high;
            }
            next_forward(layout, pieces, rand, &base, 5, 1);
            if left_low {
                next_left(layout, pieces, rand, &base, low, 1);
            }
            if left_high {
                next_left(layout, pieces, rand, &base, high, 7);
            }
            if right_low {
                next_right(layout, pieces, rand, &base, low, 1);
            }
            if right_high {
                next_right(layout, pieces, rand, &base, high, 7);
            }
        }
        // ComponentStrongholdPortalRoom.buildComponent
        PieceData::PortalRoom { .. } => {
            if let PieceData::Stairs { portal_room, .. } = &mut pieces[0].data {
                *portal_room = Some(base.bounding_box);
            }
        }
        // ComponentStrongholdLibrary / Corridor .buildComponent: dead ends.
        PieceData::Library { .. } | PieceData::Corridor { .. } => {}
    }
}

/// The layout half of `new StructureStrongholdStart(world, rand, chunk_x, chunk_z)`: the start staircase at
/// block `(chunk * 16 + 2)` and everything grown from it, in creation order, at layout height (start at
/// y 64; `stronghold_start` then moves it underground).
pub fn layout_stronghold(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> Vec<StrongholdPiece> {
    layout_with(StrongholdLayout::new(), rand, chunk_x, chunk_z)
}

fn layout_with(mut layout: StrongholdLayout, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> Vec<StrongholdPiece> {
    let mut pieces = vec![StrongholdPiece::new_start(rand, (chunk_x << 4) + 2, (chunk_z << 4) + 2)];
    build_component(&mut layout, &mut pieces, 0, rand);
    while !layout.pending.is_empty() {
        let pick = rand.next_int(layout.pending.len() as i32) as usize;
        let index = layout.pending.remove(pick);
        build_component(&mut layout, &mut pieces, index, rand);
    }
    pieces
}

/// `new StructureStrongholdStart(world, rand, chunk_x, chunk_z)`: lays the stronghold out, then
/// `updateBoundingBox` and `markAvailableHeight(world, rand, 10)`.
pub fn stronghold_start(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
    stronghold_start_under(rand, chunk_x, chunk_z, WORLD_SEA_LEVEL)
}

/// `stronghold_start` in a world of this sea level (Java's is 63).
pub fn stronghold_start_under(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32, sea_level: i32) -> StructureStart {
    raise(layout_stronghold(rand, chunk_x, chunk_z), rand, sea_level)
}

/// The rest of `StructureStrongholdStart`: the pieces as a start, moved underground.
fn raise(pieces: Vec<StrongholdPiece>, rand: &mut JavaRandom, sea_level: i32) -> StructureStart {
    let components: Vec<Box<dyn StructureComponent>> =
        pieces.into_iter().map(|piece| Box::new(piece) as Box<dyn StructureComponent>).collect();
    let mut start = StructureStart::new(components);
    start.mark_available_height(rand, sea_level, 10);
    start
}

impl StrongholdPiece {
    /// Shorthand for `placeBlockAtCurrentPosition`.
    #[allow(clippy::too_many_arguments)]
    fn put(&self, world: &mut World, clip: &StructureBoundingBox, id: i32, meta: i32, x: i32, y: i32, z: i32) {
        self.base.place_block_at_current_position(world, id, meta, x, y, z, clip);
    }

    /// Shorthand for `fillWithBlocks(.., id, id, false)`.
    #[allow(clippy::too_many_arguments)]
    fn fill(&self, world: &mut World, clip: &StructureBoundingBox, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, id: i32) {
        self.base.fill_with_blocks(world, clip, x0, y0, z0, x1, y1, z1, id, id, false);
    }

    /// Shorthand for `fillWithRandomizedBlocks(.., rand, StructureStrongholdPieces.getStrongholdStones())`.
    #[allow(clippy::too_many_arguments)]
    fn stones(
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
    ) {
        self.base.fill_with_randomized_blocks(world, clip, x0, y0, z0, x1, y1, z1, only_non_air, rand, &mut StrongholdStones);
    }

    /// `ComponentStronghold.placeDoor`: a 3 by 3 doorway at local `(x, y, z)`. Door halves are written with
    /// fixed metadata 0 and 8 whatever the facing; only the buttons of the iron door are turned.
    #[allow(clippy::too_many_arguments)]
    pub fn place_door(&self, world: &mut World, clip: &StructureBoundingBox, door: EnumDoor, x: i32, y: i32, z: i32) {
        let frame = |piece: &Self, world: &mut World, id: i32| {
            piece.put(world, clip, id, 0, x, y, z);
            piece.put(world, clip, id, 0, x, y + 1, z);
            piece.put(world, clip, id, 0, x, y + 2, z);
            piece.put(world, clip, id, 0, x + 1, y + 2, z);
            piece.put(world, clip, id, 0, x + 2, y + 2, z);
            piece.put(world, clip, id, 0, x + 2, y + 1, z);
            piece.put(world, clip, id, 0, x + 2, y, z);
        };
        match door {
            EnumDoor::Opening => {
                self.base.fill_with_blocks(world, clip, x, y, z, x + 3 - 1, y + 3 - 1, z, 0, 0, false);
            }
            EnumDoor::WoodDoor => {
                frame(self, world, STONE_BRICK);
                self.put(world, clip, block::DOOR_WOOD, 0, x + 1, y, z);
                self.put(world, clip, block::DOOR_WOOD, 8, x + 1, y + 1, z);
            }
            EnumDoor::Grates => {
                self.put(world, clip, 0, 0, x + 1, y, z);
                self.put(world, clip, 0, 0, x + 1, y + 1, z);
                frame(self, world, IRON_BARS);
            }
            EnumDoor::IronDoor => {
                frame(self, world, STONE_BRICK);
                self.put(world, clip, block::DOOR_IRON, 0, x + 1, y, z);
                self.put(world, clip, block::DOOR_IRON, 8, x + 1, y + 1, z);
                let meta = self.base.get_metadata_with_offset(block::BUTTON, 4);
                self.put(world, clip, block::BUTTON, meta, x + 2, y + 1, z + 1);
                let meta = self.base.get_metadata_with_offset(block::BUTTON, 3);
                self.put(world, clip, block::BUTTON, meta, x + 2, y + 1, z - 1);
            }
        }
    }

    /// `ComponentStrongholdStairs.addComponentParts`: the spiral staircase (also the start,
    /// `ComponentStrongholdStairs2`).
    fn add_stairs(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox) {
        self.stones(w, c, 0, 0, 0, 4, 10, 4, true, rand);
        self.place_door(w, c, self.door, 1, 7, 0);
        self.place_door(w, c, EnumDoor::Opening, 1, 1, 4);
        self.put(w, c, STONE_BRICK, 0, 2, 6, 1);
        self.put(w, c, STONE_BRICK, 0, 1, 5, 1);
        self.put(w, c, SLAB, 0, 1, 6, 1);
        self.put(w, c, STONE_BRICK, 0, 1, 5, 2);
        self.put(w, c, STONE_BRICK, 0, 1, 4, 3);
        self.put(w, c, SLAB, 0, 1, 5, 3);
        self.put(w, c, STONE_BRICK, 0, 2, 4, 3);
        self.put(w, c, STONE_BRICK, 0, 3, 3, 3);
        self.put(w, c, SLAB, 0, 3, 4, 3);
        self.put(w, c, STONE_BRICK, 0, 3, 3, 2);
        self.put(w, c, STONE_BRICK, 0, 3, 2, 1);
        self.put(w, c, SLAB, 0, 3, 3, 1);
        self.put(w, c, STONE_BRICK, 0, 2, 2, 1);
        self.put(w, c, STONE_BRICK, 0, 1, 1, 1);
        self.put(w, c, SLAB, 0, 1, 2, 1);
        self.put(w, c, STONE_BRICK, 0, 1, 1, 2);
        self.put(w, c, SLAB, 0, 1, 1, 3);
    }

    /// `ComponentStrongholdStraight.addComponentParts`.
    fn add_straight(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox, left: bool, right: bool) {
        self.stones(w, c, 0, 0, 0, 4, 4, 6, true, rand);
        self.place_door(w, c, self.door, 1, 1, 0);
        self.place_door(w, c, EnumDoor::Opening, 1, 1, 6);
        self.base.randomly_place_block(w, c, rand, 0.1, 1, 2, 1, block::TORCH, 0);
        self.base.randomly_place_block(w, c, rand, 0.1, 3, 2, 1, block::TORCH, 0);
        self.base.randomly_place_block(w, c, rand, 0.1, 1, 2, 5, block::TORCH, 0);
        self.base.randomly_place_block(w, c, rand, 0.1, 3, 2, 5, block::TORCH, 0);
        if left {
            self.fill(w, c, 0, 1, 2, 0, 3, 4, 0);
        }
        if right {
            self.fill(w, c, 4, 1, 2, 4, 3, 4, 0);
        }
    }

    /// `ComponentStrongholdPrison.addComponentParts`.
    fn add_prison(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox) {
        self.stones(w, c, 0, 0, 0, 8, 4, 10, true, rand);
        self.place_door(w, c, self.door, 1, 1, 0);
        self.fill(w, c, 1, 1, 10, 3, 3, 10, 0);
        self.stones(w, c, 4, 1, 1, 4, 3, 1, false, rand);
        self.stones(w, c, 4, 1, 3, 4, 3, 3, false, rand);
        self.stones(w, c, 4, 1, 7, 4, 3, 7, false, rand);
        self.stones(w, c, 4, 1, 9, 4, 3, 9, false, rand);
        self.fill(w, c, 4, 1, 4, 4, 3, 6, IRON_BARS);
        self.fill(w, c, 5, 1, 5, 7, 3, 5, IRON_BARS);
        self.put(w, c, IRON_BARS, 0, 4, 3, 2);
        self.put(w, c, IRON_BARS, 0, 4, 3, 8);
        let meta = self.base.get_metadata_with_offset(block::DOOR_IRON, 3);
        self.put(w, c, block::DOOR_IRON, meta, 4, 1, 2);
        self.put(w, c, block::DOOR_IRON, meta + 8, 4, 2, 2);
        self.put(w, c, block::DOOR_IRON, meta, 4, 1, 8);
        self.put(w, c, block::DOOR_IRON, meta + 8, 4, 2, 8);
    }

    /// `ComponentStrongholdLeftTurn.addComponentParts` and `ComponentStrongholdRightTurn.addComponentParts`
    /// (`right` selects the latter).
    fn add_turn(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox, right: bool) {
        self.stones(w, c, 0, 0, 0, 4, 4, 4, true, rand);
        self.place_door(w, c, self.door, 1, 1, 0);
        let mode = self.base.coord_base_mode;
        let turned = mode == 2 || mode == 3;
        if turned == right {
            self.fill(w, c, 4, 1, 1, 4, 3, 3, 0);
        } else {
            self.fill(w, c, 0, 1, 1, 0, 3, 3, 0);
        }
    }

    /// `ComponentStrongholdRoomCrossing.addComponentParts`.
    fn add_room_crossing(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox, room_type: i32) {
        self.stones(w, c, 0, 0, 0, 10, 6, 10, true, rand);
        self.place_door(w, c, self.door, 4, 1, 0);
        self.fill(w, c, 4, 1, 10, 6, 3, 10, 0);
        self.fill(w, c, 0, 1, 4, 0, 3, 6, 0);
        self.fill(w, c, 10, 1, 4, 10, 3, 6, 0);
        match room_type {
            0 => {
                self.put(w, c, STONE_BRICK, 0, 5, 1, 5);
                self.put(w, c, STONE_BRICK, 0, 5, 2, 5);
                self.put(w, c, STONE_BRICK, 0, 5, 3, 5);
                self.put(w, c, block::TORCH, 0, 4, 3, 5);
                self.put(w, c, block::TORCH, 0, 6, 3, 5);
                self.put(w, c, block::TORCH, 0, 5, 3, 4);
                self.put(w, c, block::TORCH, 0, 5, 3, 6);
                self.put(w, c, SLAB, 0, 4, 1, 4);
                self.put(w, c, SLAB, 0, 4, 1, 5);
                self.put(w, c, SLAB, 0, 4, 1, 6);
                self.put(w, c, SLAB, 0, 6, 1, 4);
                self.put(w, c, SLAB, 0, 6, 1, 5);
                self.put(w, c, SLAB, 0, 6, 1, 6);
                self.put(w, c, SLAB, 0, 5, 1, 4);
                self.put(w, c, SLAB, 0, 5, 1, 6);
            }
            1 => {
                for i in 0..5 {
                    self.put(w, c, STONE_BRICK, 0, 3, 1, 3 + i);
                    self.put(w, c, STONE_BRICK, 0, 7, 1, 3 + i);
                    self.put(w, c, STONE_BRICK, 0, 3 + i, 1, 3);
                    self.put(w, c, STONE_BRICK, 0, 3 + i, 1, 7);
                }
                self.put(w, c, STONE_BRICK, 0, 5, 1, 5);
                self.put(w, c, STONE_BRICK, 0, 5, 2, 5);
                self.put(w, c, STONE_BRICK, 0, 5, 3, 5);
                self.put(w, c, WATER_MOVING, 0, 5, 4, 5);
            }
            2 => {
                let cobble = block::COBBLESTONE;
                for i in 1..=9 {
                    self.put(w, c, cobble, 0, 1, 3, i);
                    self.put(w, c, cobble, 0, 9, 3, i);
                }
                for i in 1..=9 {
                    self.put(w, c, cobble, 0, i, 3, 1);
                    self.put(w, c, cobble, 0, i, 3, 9);
                }
                self.put(w, c, cobble, 0, 5, 1, 4);
                self.put(w, c, cobble, 0, 5, 1, 6);
                self.put(w, c, cobble, 0, 5, 3, 4);
                self.put(w, c, cobble, 0, 5, 3, 6);
                self.put(w, c, cobble, 0, 4, 1, 5);
                self.put(w, c, cobble, 0, 6, 1, 5);
                self.put(w, c, cobble, 0, 4, 3, 5);
                self.put(w, c, cobble, 0, 6, 3, 5);
                for i in 1..=3 {
                    self.put(w, c, cobble, 0, 4, i, 4);
                    self.put(w, c, cobble, 0, 6, i, 4);
                    self.put(w, c, cobble, 0, 4, i, 6);
                    self.put(w, c, cobble, 0, 6, i, 6);
                }
                self.put(w, c, block::TORCH, 0, 5, 3, 5);
                for i in 2..=8 {
                    self.put(w, c, block::PLANKS, 0, 2, 3, i);
                    self.put(w, c, block::PLANKS, 0, 3, 3, i);
                    if i <= 3 || i >= 7 {
                        self.put(w, c, block::PLANKS, 0, 4, 3, i);
                        self.put(w, c, block::PLANKS, 0, 5, 3, i);
                        self.put(w, c, block::PLANKS, 0, 6, 3, i);
                    }
                    self.put(w, c, block::PLANKS, 0, 7, 3, i);
                    self.put(w, c, block::PLANKS, 0, 8, 3, i);
                }
                let meta = self.base.get_metadata_with_offset(block::LADDER, 4);
                self.put(w, c, block::LADDER, meta, 9, 1, 3);
                self.put(w, c, block::LADDER, meta, 9, 2, 3);
                self.put(w, c, block::LADDER, meta, 9, 3, 3);
                // The count is an argument: drawn whether or not the chest is placed by this call.
                let count = 1 + rand.next_int(4);
                self.base.create_treasure_chest_at_current_position(w, c, rand, 3, 4, 8, &ROOM_CROSSING_LOOT, count);
            }
            _ => {}
        }
    }

    /// `ComponentStrongholdStairsStraight.addComponentParts`.
    fn add_stairs_straight(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox) {
        self.stones(w, c, 0, 0, 0, 4, 10, 7, true, rand);
        self.place_door(w, c, self.door, 1, 7, 0);
        self.place_door(w, c, EnumDoor::Opening, 1, 1, 7);
        let meta = self.base.get_metadata_with_offset(block::STAIRS_COBBLESTONE, 2);
        for i in 0..6 {
            self.put(w, c, block::STAIRS_COBBLESTONE, meta, 1, 6 - i, 1 + i);
            self.put(w, c, block::STAIRS_COBBLESTONE, meta, 2, 6 - i, 1 + i);
            self.put(w, c, block::STAIRS_COBBLESTONE, meta, 3, 6 - i, 1 + i);
            if i < 5 {
                self.put(w, c, STONE_BRICK, 0, 1, 5 - i, 1 + i);
                self.put(w, c, STONE_BRICK, 0, 2, 5 - i, 1 + i);
                self.put(w, c, STONE_BRICK, 0, 3, 5 - i, 1 + i);
            }
        }
    }

    /// `ComponentStrongholdCrossing.addComponentParts`.
    #[allow(clippy::too_many_arguments)]
    fn add_crossing(
        &mut self,
        w: &mut World,
        rand: &mut JavaRandom,
        c: &StructureBoundingBox,
        left_low: bool,
        left_high: bool,
        right_low: bool,
        right_high: bool,
    ) {
        self.stones(w, c, 0, 0, 0, 9, 8, 10, true, rand);
        self.place_door(w, c, self.door, 4, 3, 0);
        if left_low {
            self.fill(w, c, 0, 3, 1, 0, 5, 3, 0);
        }
        if right_low {
            self.fill(w, c, 9, 3, 1, 9, 5, 3, 0);
        }
        if left_high {
            self.fill(w, c, 0, 5, 7, 0, 7, 9, 0);
        }
        if right_high {
            self.fill(w, c, 9, 5, 7, 9, 7, 9, 0);
        }
        self.fill(w, c, 5, 1, 10, 7, 3, 10, 0);
        self.stones(w, c, 1, 2, 1, 8, 2, 6, false, rand);
        self.stones(w, c, 4, 1, 5, 4, 4, 9, false, rand);
        self.stones(w, c, 8, 1, 5, 8, 4, 9, false, rand);
        self.stones(w, c, 1, 4, 7, 3, 4, 9, false, rand);
        self.stones(w, c, 1, 3, 5, 3, 3, 6, false, rand);
        self.fill(w, c, 1, 3, 4, 3, 3, 4, SLAB);
        self.fill(w, c, 1, 4, 6, 3, 4, 6, SLAB);
        self.stones(w, c, 5, 1, 7, 7, 1, 8, false, rand);
        self.fill(w, c, 5, 1, 9, 7, 1, 9, SLAB);
        self.fill(w, c, 5, 2, 7, 7, 2, 7, SLAB);
        self.fill(w, c, 4, 5, 7, 4, 5, 9, SLAB);
        self.fill(w, c, 8, 5, 7, 8, 5, 9, SLAB);
        self.fill(w, c, 5, 5, 7, 7, 5, 9, DOUBLE_SLAB);
        self.put(w, c, block::TORCH, 0, 6, 5, 6);
    }

    /// `ComponentStrongholdChestCorridor.addComponentParts`.
    fn add_chest_corridor(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox) {
        self.stones(w, c, 0, 0, 0, 4, 4, 6, true, rand);
        self.place_door(w, c, self.door, 1, 1, 0);
        self.place_door(w, c, EnumDoor::Opening, 1, 1, 6);
        self.fill(w, c, 3, 1, 2, 3, 1, 4, STONE_BRICK);
        self.put(w, c, SLAB, 5, 3, 1, 1);
        self.put(w, c, SLAB, 5, 3, 1, 5);
        self.put(w, c, SLAB, 5, 3, 2, 2);
        self.put(w, c, SLAB, 5, 3, 2, 4);
        for z in 2..=4 {
            self.put(w, c, SLAB, 5, 2, 1, z);
        }
        if let PieceData::ChestCorridor { has_chest } = &mut self.data {
            if !*has_chest {
                let y = self.base.get_y_with_offset(2);
                let x = self.base.get_x_with_offset(3, 3);
                let z = self.base.get_z_with_offset(3, 3);
                if c.is_vec_inside(x, y, z) {
                    *has_chest = true;
                    let count = 2 + rand.next_int(2);
                    self.base.create_treasure_chest_at_current_position(w, c, rand, 3, 2, 3, &CHEST_CORRIDOR_LOOT, count);
                }
            }
        }
    }

    /// `ComponentStrongholdLibrary.addComponentParts`.
    fn add_library(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox, tall: bool) {
        let height = if tall { 11 } else { 6 };
        let (planks, shelf, fence, torch) = (block::PLANKS, BOOKSHELF, block::FENCE, block::TORCH);
        self.stones(w, c, 0, 0, 0, 13, height - 1, 14, true, rand);
        self.place_door(w, c, self.door, 4, 1, 0);
        self.base.randomly_fill_with_blocks(w, c, rand, 0.07, 2, 1, 1, 11, 4, 13, block::WEB, block::WEB, false);
        for z in 1..=13 {
            if (z - 1) % 4 == 0 {
                self.fill(w, c, 1, 1, z, 1, 4, z, planks);
                self.fill(w, c, 12, 1, z, 12, 4, z, planks);
                self.put(w, c, torch, 0, 2, 3, z);
                self.put(w, c, torch, 0, 11, 3, z);
                if tall {
                    self.fill(w, c, 1, 6, z, 1, 9, z, planks);
                    self.fill(w, c, 12, 6, z, 12, 9, z, planks);
                }
            } else {
                self.fill(w, c, 1, 1, z, 1, 4, z, shelf);
                self.fill(w, c, 12, 1, z, 12, 4, z, shelf);
                if tall {
                    self.fill(w, c, 1, 6, z, 1, 9, z, shelf);
                    self.fill(w, c, 12, 6, z, 12, 9, z, shelf);
                }
            }
        }
        let mut z = 3;
        while z < 12 {
            self.fill(w, c, 3, 1, z, 4, 3, z, shelf);
            self.fill(w, c, 6, 1, z, 7, 3, z, shelf);
            self.fill(w, c, 9, 1, z, 10, 3, z, shelf);
            z += 2;
        }
        if tall {
            self.fill(w, c, 1, 5, 1, 3, 5, 13, planks);
            self.fill(w, c, 10, 5, 1, 12, 5, 13, planks);
            self.fill(w, c, 4, 5, 1, 9, 5, 2, planks);
            self.fill(w, c, 4, 5, 12, 9, 5, 13, planks);
            self.put(w, c, planks, 0, 9, 5, 11);
            self.put(w, c, planks, 0, 8, 5, 11);
            self.put(w, c, planks, 0, 9, 5, 10);
            self.fill(w, c, 3, 6, 2, 3, 6, 12, fence);
            self.fill(w, c, 10, 6, 2, 10, 6, 10, fence);
            self.fill(w, c, 4, 6, 2, 9, 6, 2, fence);
            self.fill(w, c, 4, 6, 12, 8, 6, 12, fence);
            self.put(w, c, fence, 0, 9, 6, 11);
            self.put(w, c, fence, 0, 8, 6, 11);
            self.put(w, c, fence, 0, 9, 6, 10);
            let meta = self.base.get_metadata_with_offset(block::LADDER, 3);
            for y in 1..=7 {
                self.put(w, c, block::LADDER, meta, 10, y, 13);
            }
            let (x, z) = (7, 7);
            self.put(w, c, fence, 0, x - 1, 9, z);
            self.put(w, c, fence, 0, x, 9, z);
            self.put(w, c, fence, 0, x - 1, 8, z);
            self.put(w, c, fence, 0, x, 8, z);
            self.put(w, c, fence, 0, x - 1, 7, z);
            self.put(w, c, fence, 0, x, 7, z);
            self.put(w, c, fence, 0, x - 2, 7, z);
            self.put(w, c, fence, 0, x + 1, 7, z);
            self.put(w, c, fence, 0, x - 1, 7, z - 1);
            self.put(w, c, fence, 0, x - 1, 7, z + 1);
            self.put(w, c, fence, 0, x, 7, z - 1);
            self.put(w, c, fence, 0, x, 7, z + 1);
            self.put(w, c, torch, 0, x - 2, 8, z);
            self.put(w, c, torch, 0, x + 1, 8, z);
            self.put(w, c, torch, 0, x - 1, 8, z - 1);
            self.put(w, c, torch, 0, x - 1, 8, z + 1);
            self.put(w, c, torch, 0, x, 8, z - 1);
            self.put(w, c, torch, 0, x, 8, z + 1);
        }
        // The counts are arguments: drawn in every chunk the library touches, chest placed or not.
        let count = 1 + rand.next_int(4);
        self.base.create_treasure_chest_at_current_position(w, c, rand, 3, 3, 5, &LIBRARY_LOOT, count);
        if tall {
            self.put(w, c, 0, 0, 12, 9, 1);
            let count = 1 + rand.next_int(4);
            self.base.create_treasure_chest_at_current_position(w, c, rand, 12, 8, 1, &LIBRARY_LOOT, count);
        }
    }

    /// `ComponentStrongholdPortalRoom.addComponentParts`. No liquid test; end portal frames (120) get the
    /// facing in metadata bits 0-1 and an eye (bit 2) with `nextFloat() > 0.9`, twelve draws in every chunk
    /// the room touches.
    fn add_portal_room(&mut self, w: &mut World, rand: &mut JavaRandom, c: &StructureBoundingBox) {
        self.stones(w, c, 0, 0, 0, 10, 7, 15, false, rand);
        self.place_door(w, c, EnumDoor::Grates, 4, 1, 0);
        let top = 6;
        self.stones(w, c, 1, top, 1, 1, top, 14, false, rand);
        self.stones(w, c, 9, top, 1, 9, top, 14, false, rand);
        self.stones(w, c, 2, top, 1, 8, top, 2, false, rand);
        self.stones(w, c, 2, top, 14, 8, top, 14, false, rand);
        self.stones(w, c, 1, 1, 1, 2, 1, 4, false, rand);
        self.stones(w, c, 8, 1, 1, 9, 1, 4, false, rand);
        self.fill(w, c, 1, 1, 1, 1, 1, 3, LAVA_MOVING);
        self.fill(w, c, 9, 1, 1, 9, 1, 3, LAVA_MOVING);
        self.stones(w, c, 3, 1, 8, 7, 1, 12, false, rand);
        self.fill(w, c, 4, 1, 9, 6, 1, 11, LAVA_MOVING);
        let mut z = 3;
        while z < 14 {
            self.fill(w, c, 0, 3, z, 0, 4, z, IRON_BARS);
            self.fill(w, c, 10, 3, z, 10, 4, z, IRON_BARS);
            z += 2;
        }
        let mut x = 2;
        while x < 9 {
            self.fill(w, c, x, 3, 15, x, 4, 15, IRON_BARS);
            x += 2;
        }
        let stairs = self.base.get_metadata_with_offset(block::STAIRS_STONE_BRICK, 3);
        self.stones(w, c, 4, 1, 5, 6, 1, 7, false, rand);
        self.stones(w, c, 4, 2, 6, 6, 2, 7, false, rand);
        self.stones(w, c, 4, 3, 7, 6, 3, 7, false, rand);
        for x in 4..=6 {
            self.put(w, c, block::STAIRS_STONE_BRICK, stairs, x, 1, 4);
            self.put(w, c, block::STAIRS_STONE_BRICK, stairs, x, 2, 5);
            self.put(w, c, block::STAIRS_STONE_BRICK, stairs, x, 3, 6);
        }
        let (near, far, left, right) = match self.base.coord_base_mode {
            0 => (0, 2, 3, 1),
            1 => (1, 3, 0, 2),
            3 => (3, 1, 0, 2),
            _ => (2, 0, 3, 1),
        };
        let mut frame = |piece: &Self, w: &mut World, facing: i32, x: i32, z: i32| {
            let meta = facing + if rand.next_float() > 0.9 { 4 } else { 0 };
            piece.put(w, c, END_PORTAL_FRAME, meta, x, 3, z);
        };
        frame(self, w, near, 4, 8);
        frame(self, w, near, 5, 8);
        frame(self, w, near, 6, 8);
        frame(self, w, far, 4, 12);
        frame(self, w, far, 5, 12);
        frame(self, w, far, 6, 12);
        frame(self, w, left, 3, 9);
        frame(self, w, left, 3, 10);
        frame(self, w, left, 3, 11);
        frame(self, w, right, 7, 9);
        frame(self, w, right, 7, 10);
        frame(self, w, right, 7, 11);
        if let PieceData::PortalRoom { has_spawner } = &mut self.data {
            if !*has_spawner {
                let y = self.base.get_y_with_offset(3);
                let x = self.base.get_x_with_offset(5, 6);
                let z = self.base.get_z_with_offset(5, 6);
                if c.is_vec_inside(x, y, z) {
                    *has_spawner = true;
                    ComponentBase::place_mob_spawner(w, x, y, z, "Silverfish");
                }
            }
        }
    }

    /// `ComponentStrongholdCorridor.addComponentParts`: a 5 by 5 tube of plain stone brick.
    fn add_corridor(&mut self, w: &mut World, c: &StructureBoundingBox, steps: i32) {
        for z in 0..steps {
            for x in 0..=4 {
                self.put(w, c, STONE_BRICK, 0, x, 0, z);
            }
            for y in 1..=3 {
                self.put(w, c, STONE_BRICK, 0, 0, y, z);
                self.put(w, c, 0, 0, 1, y, z);
                self.put(w, c, 0, 0, 2, y, z);
                self.put(w, c, 0, 0, 3, y, z);
                self.put(w, c, STONE_BRICK, 0, 4, y, z);
            }
            for x in 0..=4 {
                self.put(w, c, STONE_BRICK, 0, x, 4, z);
            }
        }
    }
}

impl StructureComponent for StrongholdPiece {
    fn class_name(&self) -> &'static str {
        self.java_class_name()
    }
    fn base(&self) -> &ComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ComponentBase {
        &mut self.base
    }
    /// `addComponentParts` of the piece's class. Every class but the portal room first gives up (for good)
    /// when `isLiquidInStructureBoundingBox` finds water or lava around the part of its box in this chunk.
    fn add_component_parts(&mut self, world: &mut World, rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        if !matches!(self.data, PieceData::PortalRoom { .. }) && self.base.is_liquid_in_structure_bounding_box(world, clip) {
            return false;
        }
        match self.data.clone() {
            PieceData::Stairs { .. } => self.add_stairs(world, rand, clip),
            PieceData::Straight { left, right } => self.add_straight(world, rand, clip, left, right),
            PieceData::Prison => self.add_prison(world, rand, clip),
            PieceData::LeftTurn => self.add_turn(world, rand, clip, false),
            PieceData::RightTurn => self.add_turn(world, rand, clip, true),
            PieceData::RoomCrossing { room_type } => self.add_room_crossing(world, rand, clip, room_type),
            PieceData::StairsStraight => self.add_stairs_straight(world, rand, clip),
            PieceData::Crossing { left_low, left_high, right_low, right_high } => {
                self.add_crossing(world, rand, clip, left_low, left_high, right_low, right_high)
            }
            PieceData::ChestCorridor { .. } => self.add_chest_corridor(world, rand, clip),
            PieceData::Library { tall } => self.add_library(world, rand, clip, tall),
            PieceData::PortalRoom { .. } => self.add_portal_room(world, rand, clip),
            PieceData::Corridor { steps } => self.add_corridor(world, clip, steps),
        }
        true
    }
    /// `ComponentStrongholdStairs2.func_40008_a_` for the start staircase, `StructureComponent.func_40008_a_`
    /// otherwise.
    fn center(&self) -> (i32, i32, i32) {
        self.position()
    }
}

/// `WorldChunkManager.func_35556_a`: a random position (block coordinates, multiples of 4) within `radius`
/// blocks of `(x, z)` whose biome is in `allowed`, each match replacing the earlier pick with probability
/// 1 / (matches so far + 1). `layer(x, z, w, h)` is `GenLayer.func_35500_a` of the biome layer at 1:4 scale
/// (`WorldChunkManager.field_34903_b`): biome ids for the `w` by `h` area at quarter-block-resolution
/// coordinates `(x, z)`, row by row (index `i + j * w`).
pub fn find_biome_position(
    layer: &mut dyn FnMut(i32, i32, i32, i32) -> Vec<i32>,
    x: i32,
    z: i32,
    radius: i32,
    allowed: &[i32],
    rand: &mut JavaRandom,
) -> Option<(i32, i32)> {
    let x0 = (x - radius) >> 2;
    let z0 = (z - radius) >> 2;
    let x1 = (x + radius) >> 2;
    let z1 = (z + radius) >> 2;
    let w = x1 - x0 + 1;
    let h = z1 - z0 + 1;
    let biomes = layer(x0, z0, w, h);
    let mut found = None;
    let mut matches = 0;
    for (i, biome) in biomes.iter().enumerate() {
        let i = i as i32;
        let bx = (x0 + i % w) << 2;
        let bz = (z0 + i / w) << 2;
        if allowed.contains(biome) && (found.is_none() || rand.next_int(matches + 1) == 0) {
            found = Some((bx, bz));
            matches += 1;
        }
    }
    found
}

/// `Math.round(double)` for the magnitudes used here: nearest integer, ties towards positive infinity.
fn java_round(v: f64) -> i32 {
    let floor = v.floor();
    (if v - floor >= 0.5 { floor + 1.0 } else { floor }) as i64 as i32
}

/// `MapGenStronghold`: three strongholds per world, on a ring 40 to 72 chunks from the origin, 120 degrees
/// apart, each moved to an allowed biome within 112 blocks when there is one.
pub struct StrongholdKind<B: FnMut(i32, i32, i32, i32) -> Vec<i32>> {
    /// The biome lookup: `GenLayer.func_35500_a(x, z, w, h)` of `WorldChunkManager.field_34903_b` (see
    /// [`find_biome_position`]).
    pub biome_layer: B,
    /// `MapGenStronghold.structureCoords`: the three start chunks, `None` until the first question
    /// (`ranBiomeCheck`).
    pub structure_coords: Option<[(i32, i32); 3]>,
    /// The world's sea level: 63 in Java.
    pub sea_level: i32,
    /// Whose strongholds these are.
    pub edition: super::Edition,
    /// Each has a portal room, whoever's they are: the End is reached through no other place.
    pub portal: bool,
}

impl<B: FnMut(i32, i32, i32, i32) -> Vec<i32>> StrongholdKind<B> {
    /// `new MapGenStronghold()` over a biome lookup.
    pub fn new(biome_layer: B) -> Self {
        Self { biome_layer, structure_coords: None, sea_level: WORLD_SEA_LEVEL, edition: super::Edition::Pre6, portal: false }
    }

    /// The first-call half of `MapGenStronghold.canSpawnStructureAtCoords`: reseeds `rand` with the world
    /// seed and places the three strongholds. Leaves `rand` wherever the biome searches left it.
    pub fn locate(&mut self, world_seed: i64, rand: &mut JavaRandom) -> [(i32, i32); 3] {
        rand.set_seed(world_seed);
        let mut angle = rand.next_double() * std::f64::consts::PI * 2.0;
        let mut coords = [(0, 0); 3];
        let allowed: &[i32] = if self.edition == super::Edition::Release { &RELEASE_BIOMES } else { &ALLOWED_BIOMES };
        for coord in &mut coords {
            let distance = (1.25 + rand.next_double()) * 32.0;
            let mut cx = java_round(angle.cos() * distance);
            let mut cz = java_round(angle.sin() * distance);
            let found = find_biome_position(&mut self.biome_layer, (cx << 4) + 8, (cz << 4) + 8, 112, allowed, rand);
            if let Some((x, z)) = found {
                cx = x >> 4;
                cz = z >> 4;
            }
            *coord = (cx, cz);
            angle += std::f64::consts::PI * 2.0 / 3.0;
        }
        self.structure_coords = Some(coords);
        coords
    }
}

impl<B: FnMut(i32, i32, i32, i32) -> Vec<i32>> StructureKind for StrongholdKind<B> {
    /// `MapGenStronghold.canSpawnStructureAtCoords`. The first call reseeds the generator's `rand` (see
    /// [`StrongholdKind::locate`]); later calls draw nothing.
    fn can_spawn_structure_at_coords(&mut self, world_seed: i64, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> bool {
        let coords = match self.structure_coords {
            Some(coords) => coords,
            None => self.locate(world_seed, rand),
        };
        coords.contains(&(chunk_x, chunk_z))
    }
    /// `MapGenStronghold.getStructureStart`.
    fn get_structure_start(&mut self, _world_seed: i64, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
        match self.edition {
            super::Edition::Pre6 if !self.portal => stronghold_start_under(rand, chunk_x, chunk_z, self.sea_level),
            super::Edition::Adventure if !self.portal => {
                raise(layout_with(StrongholdLayout::adventure(), rand, chunk_x, chunk_z), rand, self.sea_level)
            }
            // Release 1.0 lays it out again, with the random numbers that follow, until it has a portal room.
            // So is one of any other land that is to lead to the End.
            _ => loop {
                let pieces = layout_stronghold(rand, chunk_x, chunk_z);
                let portal = matches!(pieces[0].data, PieceData::Stairs { portal_room: Some(_), .. });
                let start = raise(pieces, rand, self.sea_level);
                if portal {
                    return start;
                }
            },
        }
    }
    /// `MapGenStronghold.func_40482_a`: the middle of each start chunk at y 64 (`ChunkCoordIntPair.func_40737_a`);
    /// empty before the strongholds are placed.
    fn fixed_positions(&self) -> Option<Vec<(i32, i32, i32)>> {
        Some(self.structure_coords.iter().flatten().map(|&(cx, cz)| ((cx << 4) + 8, 64, (cz << 4) + 8)).collect())
    }
}

/// `MapGenStronghold` as a ready generator: `MapGenStronghold::new(StrongholdKind::new(biome_layer))`.
pub type MapGenStronghold<B> = MapGenStructure<StrongholdKind<B>>;
