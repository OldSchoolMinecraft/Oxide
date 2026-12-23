//! Abandoned mineshafts of Minecraft Beta 1.9 pre6: `MapGenMineshaft`, `StructureMineshaftStart`,
//! `StructureMineshaftPieces` and the four `ComponentMineshaft*` pieces, on top of `framework.rs`.
#![allow(dead_code, clippy::all)]

use super::framework::{
    block, get_intersecting_structure_component, ComponentBase, JavaRandom, JavaRandomExt, MapGenStructure, StructureBoundingBox,
    StructureComponent, StructureKind, StructurePieceTreasure, StructureStart, World,
};

/// `StructureMineshaftPieces.lootArray`: iron ingot, gold ingot, redstone, lapis (dye 4), diamond, coal, bread,
/// iron pickaxe, rail (block 66), melon seeds (362), pumpkin seeds (361).
pub const MINESHAFT_LOOT: [StructurePieceTreasure; 11] = [
    StructurePieceTreasure::new(265, 0, 1, 5, 10),
    StructurePieceTreasure::new(266, 0, 1, 3, 5),
    StructurePieceTreasure::new(331, 0, 4, 9, 5),
    StructurePieceTreasure::new(351, 4, 4, 9, 5),
    StructurePieceTreasure::new(264, 0, 1, 2, 3),
    StructurePieceTreasure::new(263, 0, 3, 8, 10),
    StructurePieceTreasure::new(297, 0, 1, 3, 15),
    StructurePieceTreasure::new(257, 0, 1, 1, 1),
    StructurePieceTreasure::new(66, 0, 4, 8, 1),
    StructurePieceTreasure::new(362, 0, 2, 4, 10),
    StructurePieceTreasure::new(361, 0, 2, 4, 10),
];

/// `StructureMineshaftPieces.lootArray` of Beta 1.8.1: the same without the pumpkin seeds.
const ADVENTURE_LOOT: [StructurePieceTreasure; 10] = {
    let all = MINESHAFT_LOOT;
    [all[0], all[1], all[2], all[3], all[4], all[5], all[6], all[7], all[8], all[9]]
};

/// `ComponentMineshaftRoom`: the dirt-floored start room.
#[derive(Clone, Debug)]
pub struct MineshaftRoom {
    pub base: ComponentBase,
    /// `field_35065_a`: the openings toward the pieces attached to the room.
    pub exits: Vec<StructureBoundingBox>,
}

/// `ComponentMineshaftCorridor`: a corridor of 2 to 4 five-block sections with wooden supports.
#[derive(Clone, Debug)]
pub struct MineshaftCorridor {
    pub base: ComponentBase,
    /// `field_35070_a`: has rails.
    pub has_rails: bool,
    /// `field_35068_b`: has cobwebs and a cave spider spawner.
    pub has_spiders: bool,
    /// `field_35069_c`: the spawner has been placed (it is placed once, in whichever chunk comes first).
    pub spawner_placed: bool,
    /// `field_35067_d`: the number of five-block sections.
    pub section_count: i32,
    /// The chests may hold pumpkin seeds, which Beta 1.8.1's have not in their list.
    pub pumpkin_seeds: bool,
}

/// `ComponentMineshaftCross`: a crossing, one or two floors high. Its `coord_base_mode` stays -1.
#[derive(Clone, Debug)]
pub struct MineshaftCross {
    pub base: ComponentBase,
    /// `field_35073_a`: the direction the crossing was entered in.
    pub direction: i32,
    /// `field_35072_b`: two floors.
    pub two_floors: bool,
}

/// `ComponentMineshaftStairs`: a slope five blocks down.
#[derive(Clone, Debug)]
pub struct MineshaftStairs {
    pub base: ComponentBase,
}

/// Any mineshaft piece.
#[derive(Clone, Debug)]
pub enum MineshaftPiece {
    Room(MineshaftRoom),
    Corridor(MineshaftCorridor),
    Cross(MineshaftCross),
    Stairs(MineshaftStairs),
}

impl StructureComponent for MineshaftPiece {
    /// The Java class name of the piece.
    fn class_name(&self) -> &'static str {
        match self {
            Self::Room(_) => "ComponentMineshaftRoom",
            Self::Corridor(_) => "ComponentMineshaftCorridor",
            Self::Cross(_) => "ComponentMineshaftCross",
            Self::Stairs(_) => "ComponentMineshaftStairs",
        }
    }
    /// `StructureComponent` fields of the piece.
    fn base(&self) -> &ComponentBase {
        match self {
            Self::Room(piece) => &piece.base,
            Self::Corridor(piece) => &piece.base,
            Self::Cross(piece) => &piece.base,
            Self::Stairs(piece) => &piece.base,
        }
    }
    /// `StructureComponent` fields of the piece, mutable.
    fn base_mut(&mut self) -> &mut ComponentBase {
        match self {
            Self::Room(piece) => &mut piece.base,
            Self::Corridor(piece) => &mut piece.base,
            Self::Cross(piece) => &mut piece.base,
            Self::Stairs(piece) => &mut piece.base,
        }
    }
    /// `ComponentMineshaft*.addComponentParts`.
    fn add_component_parts(&mut self, world: &mut World, rand: &mut JavaRandom, clip: &StructureBoundingBox) -> bool {
        match self {
            Self::Room(piece) => piece.add_component_parts(world, rand, clip),
            Self::Corridor(piece) => piece.add_component_parts(world, rand, clip),
            Self::Cross(piece) => piece.add_component_parts(world, rand, clip),
            Self::Stairs(piece) => piece.add_component_parts(world, rand, clip),
        }
    }
}

/// `StructureComponent.getIntersectingStructureComponent` over the pieces laid out so far.
fn intersects_any(list: &[MineshaftPiece], bb: &StructureBoundingBox) -> bool {
    get_intersecting_structure_component(list.iter().map(|piece| &piece.base().bounding_box), bb).is_some()
}

impl MineshaftRoom {
    /// `ComponentMineshaftRoom(int, Random, int, int)`: a room 8 to 13 wide and long, 5 to 10 high, at y 50.
    pub fn new(component_type: i32, rand: &mut JavaRandom, x: i32, z: i32) -> Self {
        let max_x = x + 7 + rand.next_int(6);
        let max_y = 54 + rand.next_int(6);
        let max_z = z + 7 + rand.next_int(6);
        Self {
            base: ComponentBase::new(component_type, -1, StructureBoundingBox::new(x, 50, z, max_x, max_y, max_z)),
            exits: Vec::new(),
        }
    }

    /// `ComponentMineshaftRoom.addComponentParts`.
    pub fn add_component_parts(
        &mut self,
        world: &mut World,
        _rand: &mut JavaRandom,
        clip: &StructureBoundingBox,
    ) -> bool {
        let base = &self.base;
        let bb = base.bounding_box;
        if base.is_liquid_in_structure_bounding_box(world, clip) {
            return false;
        }
        base.fill_with_blocks(world, clip, bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.min_y, bb.max_z, block::DIRT, 0, true);
        base.fill_with_blocks(
            world,
            clip,
            bb.min_x,
            bb.min_y + 1,
            bb.min_z,
            bb.max_x,
            (bb.min_y + 3).min(bb.max_y),
            bb.max_z,
            0,
            0,
            false,
        );
        for exit in &self.exits {
            base.fill_with_blocks(
                world, clip, exit.min_x, exit.max_y - 2, exit.min_z, exit.max_x, exit.max_y, exit.max_z, 0, 0, false,
            );
        }
        base.randomly_rare_fill_with_blocks(
            world, clip, bb.min_x, bb.min_y + 4, bb.min_z, bb.max_x, bb.max_y, bb.max_z, 0, false,
        );
        true
    }
}

impl MineshaftCorridor {
    /// `ComponentMineshaftCorridor(int, Random, StructureBoundingBox, int)`.
    pub fn new(component_type: i32, rand: &mut JavaRandom, bb: StructureBoundingBox, direction: i32) -> Self {
        let has_rails = rand.next_int(3) == 0;
        let has_spiders = !has_rails && rand.next_int(23) == 0;
        let section_count = if direction != 2 && direction != 0 { bb.get_x_size() / 5 } else { bb.get_z_size() / 5 };
        Self {
            base: ComponentBase::new(component_type, direction, bb),
            has_rails,
            has_spiders,
            spawner_placed: false,
            section_count,
            pumpkin_seeds: true,
        }
    }

    /// `ComponentMineshaftCorridor.func_35066_a`: the longest box of 4, 3 or 2 sections (starting from a
    /// random length) that fits among the pieces laid out so far.
    pub fn find_box(
        list: &[MineshaftPiece],
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        direction: i32,
    ) -> Option<StructureBoundingBox> {
        let mut bb = StructureBoundingBox::new(x, y, z, x, y + 2, z);
        let mut sections = rand.next_int(3) + 2;
        while sections > 0 {
            let length = sections * 5;
            match direction {
                0 => {
                    bb.max_x = x + 2;
                    bb.max_z = z + (length - 1);
                }
                1 => {
                    bb.min_x = x - (length - 1);
                    bb.max_z = z + 2;
                }
                2 => {
                    bb.max_x = x + 2;
                    bb.min_z = z - (length - 1);
                }
                3 => {
                    bb.max_x = x + (length - 1);
                    bb.max_z = z + 2;
                }
                _ => {}
            }
            if !intersects_any(list, &bb) {
                break;
            }
            sections -= 1;
        }
        if sections > 0 {
            Some(bb)
        } else {
            None
        }
    }

    /// `ComponentMineshaftCorridor.addComponentParts`.
    pub fn add_component_parts(
        &mut self,
        world: &mut World,
        rand: &mut JavaRandom,
        clip: &StructureBoundingBox,
    ) -> bool {
        if self.base.is_liquid_in_structure_bounding_box(world, clip) {
            return false;
        }
        let end = self.section_count * 5 - 1;
        let loot: &[StructurePieceTreasure] = if self.pumpkin_seeds { &MINESHAFT_LOOT } else { &ADVENTURE_LOOT };
        self.base.fill_with_blocks(world, clip, 0, 0, 0, 2, 1, end, 0, 0, false);
        self.base.randomly_fill_with_blocks(world, clip, rand, 0.8, 0, 2, 0, 2, 2, end, 0, 0, false);
        if self.has_spiders {
            self.base.randomly_fill_with_blocks(world, clip, rand, 0.6, 0, 0, 0, 2, 1, end, block::WEB, 0, false);
        }
        for section in 0..self.section_count {
            let z = 2 + section * 5;
            self.base.fill_with_blocks(world, clip, 0, 0, z, 0, 1, z, block::FENCE, 0, false);
            self.base.fill_with_blocks(world, clip, 2, 0, z, 2, 1, z, block::FENCE, 0, false);
            if rand.next_int(4) != 0 {
                self.base.fill_with_blocks(world, clip, 0, 2, z, 2, 2, z, block::PLANKS, 0, false);
            } else {
                self.base.fill_with_blocks(world, clip, 0, 2, z, 0, 2, z, block::PLANKS, 0, false);
                self.base.fill_with_blocks(world, clip, 2, 2, z, 2, 2, z, block::PLANKS, 0, false);
            }
            self.base.randomly_place_block(world, clip, rand, 0.1, 0, 2, z - 1, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.1, 2, 2, z - 1, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.1, 0, 2, z + 1, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.1, 2, 2, z + 1, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.05, 0, 2, z - 2, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.05, 2, 2, z - 2, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.05, 0, 2, z + 2, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.05, 2, 2, z + 2, block::WEB, 0);
            self.base.randomly_place_block(world, clip, rand, 0.05, 1, 2, z - 1, block::TORCH, 0);
            self.base.randomly_place_block(world, clip, rand, 0.05, 1, 2, z + 1, block::TORCH, 0);
            if rand.next_int(100) == 0 {
                let count = 3 + rand.next_int(4);
                self.base.create_treasure_chest_at_current_position(world, clip, rand, 2, 0, z - 1, loot, count);
            }
            if rand.next_int(100) == 0 {
                let count = 3 + rand.next_int(4);
                self.base.create_treasure_chest_at_current_position(world, clip, rand, 0, 0, z + 1, loot, count);
            }
            if self.has_spiders && !self.spawner_placed {
                let wy = self.base.get_y_with_offset(0);
                let local_z = z - 1 + rand.next_int(3);
                let wx = self.base.get_x_with_offset(1, local_z);
                let wz = self.base.get_z_with_offset(1, local_z);
                if clip.is_vec_inside(wx, wy, wz) {
                    self.spawner_placed = true;
                    ComponentBase::place_mob_spawner(world, wx, wy, wz, "CaveSpider");
                }
            }
        }
        if self.has_rails {
            for z in 0..=end {
                let floor = self.base.get_block_id_at_current_position(world, 1, -1, z, clip);
                if floor > 0 && super::framework::is_opaque_cube(floor) {
                    let meta = self.base.get_metadata_with_offset(block::RAIL, 0);
                    self.base.randomly_place_block(world, clip, rand, 0.7, 1, 0, z, block::RAIL, meta);
                }
            }
        }
        true
    }
}

impl MineshaftCross {
    /// `ComponentMineshaftCross(int, Random, StructureBoundingBox, int)`.
    pub fn new(component_type: i32, bb: StructureBoundingBox, direction: i32) -> Self {
        Self { base: ComponentBase::new(component_type, -1, bb), direction, two_floors: bb.get_y_size() > 3 }
    }

    /// `ComponentMineshaftCross.func_35071_a`: the crossing's box (two floors one time in four) if it fits.
    pub fn find_box(
        list: &[MineshaftPiece],
        rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        direction: i32,
    ) -> Option<StructureBoundingBox> {
        let mut bb = StructureBoundingBox::new(x, y, z, x, y + 2, z);
        if rand.next_int(4) == 0 {
            bb.max_y += 4;
        }
        match direction {
            0 => {
                bb.min_x = x - 1;
                bb.max_x = x + 3;
                bb.max_z = z + 4;
            }
            1 => {
                bb.min_x = x - 4;
                bb.min_z = z - 1;
                bb.max_z = z + 3;
            }
            2 => {
                bb.min_x = x - 1;
                bb.max_x = x + 3;
                bb.min_z = z - 4;
            }
            3 => {
                bb.max_x = x + 4;
                bb.min_z = z - 1;
                bb.max_z = z + 3;
            }
            _ => {}
        }
        if intersects_any(list, &bb) {
            None
        } else {
            Some(bb)
        }
    }

    /// `ComponentMineshaftCross.addComponentParts`.
    pub fn add_component_parts(
        &mut self,
        world: &mut World,
        _rand: &mut JavaRandom,
        clip: &StructureBoundingBox,
    ) -> bool {
        let base = &self.base;
        let bb = base.bounding_box;
        if base.is_liquid_in_structure_bounding_box(world, clip) {
            return false;
        }
        if self.two_floors {
            base.fill_with_blocks(world, clip, bb.min_x + 1, bb.min_y, bb.min_z, bb.max_x - 1, bb.min_y + 3 - 1, bb.max_z, 0, 0, false);
            base.fill_with_blocks(world, clip, bb.min_x, bb.min_y, bb.min_z + 1, bb.max_x, bb.min_y + 3 - 1, bb.max_z - 1, 0, 0, false);
            base.fill_with_blocks(world, clip, bb.min_x + 1, bb.max_y - 2, bb.min_z, bb.max_x - 1, bb.max_y, bb.max_z, 0, 0, false);
            base.fill_with_blocks(world, clip, bb.min_x, bb.max_y - 2, bb.min_z + 1, bb.max_x, bb.max_y, bb.max_z - 1, 0, 0, false);
            base.fill_with_blocks(world, clip, bb.min_x + 1, bb.min_y + 3, bb.min_z + 1, bb.max_x - 1, bb.min_y + 3, bb.max_z - 1, 0, 0, false);
        } else {
            base.fill_with_blocks(world, clip, bb.min_x + 1, bb.min_y, bb.min_z, bb.max_x - 1, bb.max_y, bb.max_z, 0, 0, false);
            base.fill_with_blocks(world, clip, bb.min_x, bb.min_y, bb.min_z + 1, bb.max_x, bb.max_y, bb.max_z - 1, 0, 0, false);
        }
        let planks = block::PLANKS;
        base.fill_with_blocks(world, clip, bb.min_x + 1, bb.min_y, bb.min_z + 1, bb.min_x + 1, bb.max_y, bb.min_z + 1, planks, 0, false);
        base.fill_with_blocks(world, clip, bb.min_x + 1, bb.min_y, bb.max_z - 1, bb.min_x + 1, bb.max_y, bb.max_z - 1, planks, 0, false);
        base.fill_with_blocks(world, clip, bb.max_x - 1, bb.min_y, bb.min_z + 1, bb.max_x - 1, bb.max_y, bb.min_z + 1, planks, 0, false);
        base.fill_with_blocks(world, clip, bb.max_x - 1, bb.min_y, bb.max_z - 1, bb.max_x - 1, bb.max_y, bb.max_z - 1, planks, 0, false);
        true
    }
}

impl MineshaftStairs {
    /// `ComponentMineshaftStairs(int, Random, StructureBoundingBox, int)`.
    pub fn new(component_type: i32, bb: StructureBoundingBox, direction: i32) -> Self {
        Self { base: ComponentBase::new(component_type, direction, bb) }
    }

    /// `ComponentMineshaftStairs.func_35027_a`: the slope's box, 3 by 8 by 9, going five down, if it fits.
    pub fn find_box(
        list: &[MineshaftPiece],
        _rand: &mut JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        direction: i32,
    ) -> Option<StructureBoundingBox> {
        let mut bb = StructureBoundingBox::new(x, y - 5, z, x, y + 2, z);
        match direction {
            0 => {
                bb.max_x = x + 2;
                bb.max_z = z + 8;
            }
            1 => {
                bb.min_x = x - 8;
                bb.max_z = z + 2;
            }
            2 => {
                bb.max_x = x + 2;
                bb.min_z = z - 8;
            }
            3 => {
                bb.max_x = x + 8;
                bb.max_z = z + 2;
            }
            _ => {}
        }
        if intersects_any(list, &bb) {
            None
        } else {
            Some(bb)
        }
    }

    /// `ComponentMineshaftStairs.addComponentParts`.
    pub fn add_component_parts(
        &mut self,
        world: &mut World,
        _rand: &mut JavaRandom,
        clip: &StructureBoundingBox,
    ) -> bool {
        let base = &self.base;
        if base.is_liquid_in_structure_bounding_box(world, clip) {
            return false;
        }
        base.fill_with_blocks(world, clip, 0, 5, 0, 2, 7, 1, 0, 0, false);
        base.fill_with_blocks(world, clip, 0, 0, 7, 2, 2, 8, 0, 0, false);
        for step in 0..5 {
            let low = 5 - step - if step < 4 { 1 } else { 0 };
            base.fill_with_blocks(world, clip, 0, low, 2 + step, 2, 7 - step, 2 + step, 0, 0, false);
        }
        true
    }
}

/// `StructureMineshaftPieces.getRandomComponent`: 20 % crossing, 10 % stairs, 70 % corridor; nothing if the
/// chosen piece does not fit.
fn get_random_component(
    list: &[MineshaftPiece],
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    direction: i32,
    component_type: i32,
) -> Option<MineshaftPiece> {
    let roll = rand.next_int(100);
    if roll >= 80 {
        let bb = MineshaftCross::find_box(list, rand, x, y, z, direction)?;
        Some(MineshaftPiece::Cross(MineshaftCross::new(component_type, bb, direction)))
    } else if roll >= 70 {
        let bb = MineshaftStairs::find_box(list, rand, x, y, z, direction)?;
        Some(MineshaftPiece::Stairs(MineshaftStairs::new(component_type, bb, direction)))
    } else {
        let bb = MineshaftCorridor::find_box(list, rand, x, y, z, direction)?;
        Some(MineshaftPiece::Corridor(MineshaftCorridor::new(component_type, rand, bb, direction)))
    }
}

/// What every piece asks of the start: the least corner of its room, and how many pieces deep the shaft may go
/// (8, and 10 in Beta 1.8.1).
#[derive(Clone, Copy)]
struct Start {
    x: i32,
    z: i32,
    deepest: i32,
}

/// `StructureMineshaftPieces.getNextComponent`/`getNextMineShaftComponent`: adds a piece at `(x, y, z)` going
/// `direction` and lays out what follows it, unless 8 pieces deep or more than 80 blocks from the start room's
/// corner `start`. Returns the index of the new piece in `list`.
#[allow(clippy::too_many_arguments)]
fn get_next_component(
    start: Start,
    list: &mut Vec<MineshaftPiece>,
    rand: &mut JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    direction: i32,
    component_type: i32,
) -> Option<usize> {
    if component_type > start.deepest {
        return None;
    }
    if (x - start.x).abs() <= 80 && (z - start.z).abs() <= 80 {
        let piece = get_random_component(list, rand, x, y, z, direction, component_type + 1)?;
        list.push(piece);
        let index = list.len() - 1;
        build_component(start, list, index, rand);
        Some(index)
    } else {
        None
    }
}

/// `ComponentMineshaft*.buildComponent` of the piece at `index`: lays out the pieces attached to it.
fn build_component(start: Start, list: &mut Vec<MineshaftPiece>, index: usize, rand: &mut JavaRandom) {
    let bb = list[index].base().bounding_box;
    let depth = list[index].base().component_type;
    let mode = list[index].base().coord_base_mode;
    enum Kind {
        Room,
        Corridor,
        Cross(i32, bool),
        Stairs,
    }
    let kind = match &list[index] {
        MineshaftPiece::Room(_) => Kind::Room,
        MineshaftPiece::Corridor(_) => Kind::Corridor,
        MineshaftPiece::Cross(cross) => Kind::Cross(cross.direction, cross.two_floors),
        MineshaftPiece::Stairs(_) => Kind::Stairs,
    };
    match kind {
        // ComponentMineshaftRoom.buildComponent
        Kind::Room => {
            let mut height = bb.get_y_size() - 3 - 1;
            if height <= 0 {
                height = 1;
            }
            let mut exits = Vec::new();
            let mut offset = 0;
            while offset < bb.get_x_size() {
                offset += rand.next_int(bb.get_x_size());
                if offset + 3 > bb.get_x_size() {
                    break;
                }
                let y = bb.min_y + rand.next_int(height) + 1;
                if let Some(next) = get_next_component(start, list, rand, bb.min_x + offset, y, bb.min_z - 1, 2, depth) {
                    let other = list[next].base().bounding_box;
                    exits.push(StructureBoundingBox::new(other.min_x, other.min_y, bb.min_z, other.max_x, other.max_y, bb.min_z + 1));
                }
                offset += 4;
            }
            offset = 0;
            while offset < bb.get_x_size() {
                offset += rand.next_int(bb.get_x_size());
                if offset + 3 > bb.get_x_size() {
                    break;
                }
                let y = bb.min_y + rand.next_int(height) + 1;
                if let Some(next) = get_next_component(start, list, rand, bb.min_x + offset, y, bb.max_z + 1, 0, depth) {
                    let other = list[next].base().bounding_box;
                    exits.push(StructureBoundingBox::new(other.min_x, other.min_y, bb.max_z - 1, other.max_x, other.max_y, bb.max_z));
                }
                offset += 4;
            }
            offset = 0;
            while offset < bb.get_z_size() {
                offset += rand.next_int(bb.get_z_size());
                if offset + 3 > bb.get_z_size() {
                    break;
                }
                let y = bb.min_y + rand.next_int(height) + 1;
                if let Some(next) = get_next_component(start, list, rand, bb.min_x - 1, y, bb.min_z + offset, 1, depth) {
                    let other = list[next].base().bounding_box;
                    exits.push(StructureBoundingBox::new(bb.min_x, other.min_y, other.min_z, bb.min_x + 1, other.max_y, other.max_z));
                }
                offset += 4;
            }
            offset = 0;
            while offset < bb.get_z_size() {
                offset += rand.next_int(bb.get_z_size());
                if offset + 3 > bb.get_z_size() {
                    break;
                }
                let y = bb.min_y + rand.next_int(height) + 1;
                if let Some(next) = get_next_component(start, list, rand, bb.max_x + 1, y, bb.min_z + offset, 3, depth) {
                    let other = list[next].base().bounding_box;
                    exits.push(StructureBoundingBox::new(bb.max_x - 1, other.min_y, other.min_z, bb.max_x, other.max_y, other.max_z));
                }
                offset += 4;
            }
            if let MineshaftPiece::Room(room) = &mut list[index] {
                room.exits.extend(exits);
            }
        }
        // ComponentMineshaftCorridor.buildComponent
        Kind::Corridor => {
            let turn = rand.next_int(4);
            match mode {
                0 => {
                    let y = bb.min_y - 1 + rand.next_int(3);
                    if turn <= 1 {
                        get_next_component(start, list, rand, bb.min_x, y, bb.max_z + 1, mode, depth);
                    } else if turn == 2 {
                        get_next_component(start, list, rand, bb.min_x - 1, y, bb.max_z - 3, 1, depth);
                    } else {
                        get_next_component(start, list, rand, bb.max_x + 1, y, bb.max_z - 3, 3, depth);
                    }
                }
                1 => {
                    let y = bb.min_y - 1 + rand.next_int(3);
                    if turn <= 1 {
                        get_next_component(start, list, rand, bb.min_x - 1, y, bb.min_z, mode, depth);
                    } else if turn == 2 {
                        get_next_component(start, list, rand, bb.min_x, y, bb.min_z - 1, 2, depth);
                    } else {
                        get_next_component(start, list, rand, bb.min_x, y, bb.max_z + 1, 0, depth);
                    }
                }
                2 => {
                    let y = bb.min_y - 1 + rand.next_int(3);
                    if turn <= 1 {
                        get_next_component(start, list, rand, bb.min_x, y, bb.min_z - 1, mode, depth);
                    } else if turn == 2 {
                        get_next_component(start, list, rand, bb.min_x - 1, y, bb.min_z, 1, depth);
                    } else {
                        get_next_component(start, list, rand, bb.max_x + 1, y, bb.min_z, 3, depth);
                    }
                }
                3 => {
                    let y = bb.min_y - 1 + rand.next_int(3);
                    if turn <= 1 {
                        get_next_component(start, list, rand, bb.max_x + 1, y, bb.min_z, mode, depth);
                    } else if turn == 2 {
                        get_next_component(start, list, rand, bb.max_x - 3, y, bb.min_z - 1, 2, depth);
                    } else {
                        get_next_component(start, list, rand, bb.max_x - 3, y, bb.max_z + 1, 0, depth);
                    }
                }
                _ => {}
            }
            if depth < start.deepest {
                if mode != 2 && mode != 0 {
                    let mut x = bb.min_x + 3;
                    while x + 3 <= bb.max_x {
                        let side = rand.next_int(5);
                        if side == 0 {
                            get_next_component(start, list, rand, x, bb.min_y, bb.min_z - 1, 2, depth + 1);
                        } else if side == 1 {
                            get_next_component(start, list, rand, x, bb.min_y, bb.max_z + 1, 0, depth + 1);
                        }
                        x += 5;
                    }
                } else {
                    let mut z = bb.min_z + 3;
                    while z + 3 <= bb.max_z {
                        let side = rand.next_int(5);
                        if side == 0 {
                            get_next_component(start, list, rand, bb.min_x - 1, bb.min_y, z, 1, depth + 1);
                        } else if side == 1 {
                            get_next_component(start, list, rand, bb.max_x + 1, bb.min_y, z, 3, depth + 1);
                        }
                        z += 5;
                    }
                }
            }
        }
        // ComponentMineshaftCross.buildComponent
        Kind::Cross(direction, two_floors) => {
            match direction {
                0 => {
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y, bb.max_z + 1, 0, depth);
                    get_next_component(start, list, rand, bb.min_x - 1, bb.min_y, bb.min_z + 1, 1, depth);
                    get_next_component(start, list, rand, bb.max_x + 1, bb.min_y, bb.min_z + 1, 3, depth);
                }
                1 => {
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y, bb.min_z - 1, 2, depth);
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y, bb.max_z + 1, 0, depth);
                    get_next_component(start, list, rand, bb.min_x - 1, bb.min_y, bb.min_z + 1, 1, depth);
                }
                2 => {
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y, bb.min_z - 1, 2, depth);
                    get_next_component(start, list, rand, bb.min_x - 1, bb.min_y, bb.min_z + 1, 1, depth);
                    get_next_component(start, list, rand, bb.max_x + 1, bb.min_y, bb.min_z + 1, 3, depth);
                }
                3 => {
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y, bb.min_z - 1, 2, depth);
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y, bb.max_z + 1, 0, depth);
                    get_next_component(start, list, rand, bb.max_x + 1, bb.min_y, bb.min_z + 1, 3, depth);
                }
                _ => {}
            }
            if two_floors {
                if rand.next_boolean() {
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y + 3 + 1, bb.min_z - 1, 2, depth);
                }
                if rand.next_boolean() {
                    get_next_component(start, list, rand, bb.min_x - 1, bb.min_y + 3 + 1, bb.min_z + 1, 1, depth);
                }
                if rand.next_boolean() {
                    get_next_component(start, list, rand, bb.max_x + 1, bb.min_y + 3 + 1, bb.min_z + 1, 3, depth);
                }
                if rand.next_boolean() {
                    get_next_component(start, list, rand, bb.min_x + 1, bb.min_y + 3 + 1, bb.max_z + 1, 0, depth);
                }
            }
        }
        // ComponentMineshaftStairs.buildComponent
        Kind::Stairs => match mode {
            0 => {
                get_next_component(start, list, rand, bb.min_x, bb.min_y, bb.max_z + 1, 0, depth);
            }
            1 => {
                get_next_component(start, list, rand, bb.min_x - 1, bb.min_y, bb.min_z, 1, depth);
            }
            2 => {
                get_next_component(start, list, rand, bb.min_x, bb.min_y, bb.min_z - 1, 2, depth);
            }
            3 => {
                get_next_component(start, list, rand, bb.max_x + 1, bb.min_y, bb.min_z, 3, depth);
            }
            _ => {}
        },
    }
}

/// The layout half of `StructureMineshaftStart(World, Random, int, int)`: the start room at the chunk's
/// corner +2 and everything grown from it, in creation order, still at the layout height (room floor y 50).
pub fn layout_mineshaft(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> Vec<MineshaftPiece> {
    layout_to(8, rand, chunk_x, chunk_z)
}

fn layout_to(deepest: i32, rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> Vec<MineshaftPiece> {
    let room = MineshaftRoom::new(0, rand, (chunk_x << 4) + 2, (chunk_z << 4) + 2);
    let start = Start { x: room.base.bounding_box.min_x, z: room.base.bounding_box.min_z, deepest };
    let mut list = vec![MineshaftPiece::Room(room)];
    build_component(start, &mut list, 0, rand);
    list
}

/// `StructureMineshaftStart(World, Random, int, int)`: the layout, its bounding box, and the random shift
/// that puts the top of the whole structure at least 10 under sea level.
pub fn mineshaft_start(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
    mineshaft_start_under(rand, chunk_x, chunk_z, super::framework::WORLD_SEA_LEVEL)
}

/// `mineshaft_start` in a world of this sea level (Java's is 63).
pub fn mineshaft_start_under(rand: &mut JavaRandom, chunk_x: i32, chunk_z: i32, sea_level: i32) -> StructureStart {
    raise(layout_mineshaft(rand, chunk_x, chunk_z), rand, sea_level)
}

fn raise(pieces: Vec<MineshaftPiece>, rand: &mut JavaRandom, sea_level: i32) -> StructureStart {
    let components = pieces.into_iter().map(|piece| Box::new(piece) as Box<dyn StructureComponent>).collect();
    let mut start = StructureStart::new(components);
    start.mark_available_height(rand, sea_level, 10);
    start
}

/// `MapGenMineshaft`.
#[derive(Clone, Copy, Debug)]
pub struct MineshaftKind {
    /// The world's sea level: 63 in Java.
    pub sea_level: i32,
    /// Beta 1.8.1's: 1 chunk in 80, 10 pieces deep, and no pumpkin seeds in the chests.
    pub adventure: bool,
}

impl Default for MineshaftKind {
    fn default() -> Self {
        Self { sea_level: super::framework::WORLD_SEA_LEVEL, adventure: false }
    }
}

impl StructureKind for MineshaftKind {
    /// `MapGenMineshaft.canSpawnStructureAtCoords`: 1 chunk in 100, thinned within 80 chunks of the origin.
    fn can_spawn_structure_at_coords(
        &mut self,
        _world_seed: i64,
        rand: &mut JavaRandom,
        chunk_x: i32,
        chunk_z: i32,
    ) -> bool {
        rand.next_int(if self.adventure { 80 } else { 100 }) == 0
            && rand.next_int(80) < chunk_x.wrapping_abs().max(chunk_z.wrapping_abs())
    }
    /// `MapGenMineshaft.getStructureStart`.
    fn get_structure_start(
        &mut self,
        _world_seed: i64,
        rand: &mut JavaRandom,
        chunk_x: i32,
        chunk_z: i32,
    ) -> StructureStart {
        if self.adventure {
            let mut pieces = layout_to(10, rand, chunk_x, chunk_z);
            for piece in &mut pieces {
                if let MineshaftPiece::Corridor(corridor) = piece {
                    corridor.pumpkin_seeds = false;
                }
            }
            return raise(pieces, rand, self.sea_level);
        }
        mineshaft_start_under(rand, chunk_x, chunk_z, self.sea_level)
    }
}

/// `MapGenMineshaft` as a ready generator: `MapGenMineshaft::new(MineshaftKind)`.
pub type MapGenMineshaft = MapGenStructure<MineshaftKind>;
