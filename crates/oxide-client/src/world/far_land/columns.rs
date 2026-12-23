//! What a chunk shows from afar: each of its columns as the layers that stand in it, from
//! the highest down, with the air between them. A tree is a layer for each tier of its
//! leaves and one for the ground under it; a cliff that leans out is one, and so is what is
//! under that.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::IVec3;

use super::Land;
use crate::{biome::rgb, chunk::Chunk};

/// The most layers told apart in a column. What is under the last is not drawn.
pub const MOST: usize = 10;

/// A stretch of a column with nothing to be seen through it. `height` is one above its
/// highest block and `bottom` the lowest of them: 0 for what goes on down into the ground.
/// `top` is the terrain atlas tile of its top, and its sides are `bands` from the top down,
/// each a tile and how many blocks of it, with `deep` below them: a grass block's side,
/// three of dirt, then stone. `tint` is the biome's colour for those that take one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct Layer {
    pub height: u8,
    pub bottom: u8,
    pub top: u8,
    pub tint: [u8; 3],
    pub bands: [[u8; 2]; 3],
    pub deep: u8,
    /// The light of torches, lava and the like on it: from 0 to 15 over its top, and in the
    /// high four bits under its bottom.
    pub light: u8,
    /// `WATER`, `PLANT` or neither.
    pub flags: u8,
    /// Of water, how deep it is, no more than `DEPTHS`, and the tile of its bed.
    pub depth: u8,
    pub bed: u8,
}

/// Its top is water's or ice's: the bed is seen through it.
pub const WATER: u8 = 1;
/// A flower, grass or the like: two pictures crossed, not a cube.
pub const PLANT: u8 = 2;
/// Water this deep lets no more of its bed through than water deeper still: Beta's light
/// is gone three levels a block.
pub const DEPTHS: u8 = 5;

/// The terrain atlas tiles the land is made of where it is estimated, and those that are
/// drawn in a way of their own.
pub mod tiles {
    pub const GRASS: u8 = 0;
    pub const STONE: u8 = 1;
    pub const DIRT: u8 = 2;
    pub const GRASS_SIDE: u8 = 3;
    pub const SAND: u8 = 18;
    pub const LOG: u8 = 20;
    pub const LEAVES: u8 = 52;
    pub const SNOW: u8 = 66;
    pub const ICE: u8 = 67;
    pub const SNOWY_SIDE: u8 = 68;
    pub const PINE_LOG: u8 = 116;
    pub const PINE_LEAVES: u8 = 132;
    pub const SANDSTONE_SIDE: u8 = 192;
    pub const WATER: u8 = 205;

    /// Whether the tile is drawn in its biome's colour: grass, a grass block's side (whose
    /// overlay is) and leaves, Fancy's and Fast's.
    pub fn tinted(tile: u8) -> bool {
        matches!(tile, GRASS | GRASS_SIDE) || leaves(tile)
    }
    pub fn leaves(tile: u8) -> bool {
        matches!(tile, 52 | 53 | 132 | 133)
    }
}

/// No tint.
pub const WHITE: [u8; 3] = [255; 3];
/// ColorizerFoliage's pine and birch.
pub const PINE: u32 = 0x619961;
const BIRCH: u32 = 0x80A755;

/// A tint in bytes, to the nearest of 64 steps: land whose colour drifts by less than can be
/// seen is then one face, not one for every four blocks.
pub fn bytes(color: [f32; 3]) -> [u8; 3] {
    color.map(|c| ((c.clamp(0., 1.) * 63.).round() * 255. / 63.) as u8)
}

impl Layer {
    /// From `bottom` up to `height`: its top's tile, its tint, and its sides from the top
    /// down, each a tile and how many blocks of it, with `deep` below them.
    pub fn stacked(
        (bottom, height): (i32, i32),
        top: u8,
        tint: [u8; 3],
        sides: &[(u8, u8)],
        deep: u8,
    ) -> Self {
        let mut bands = [[0; 2]; 3];
        for (band, &(tile, tall)) in bands.iter_mut().zip(sides) {
            *band = [tile, tall];
        }
        Self {
            height: height.clamp(1, 128) as u8,
            bottom: bottom.clamp(0, 127) as u8,
            top,
            tint,
            bands,
            deep,
            ..Self::default()
        }
    }
    /// Water `height` high, over a bed of the tile `bed` that is `floor` high.
    pub fn sea(height: i32, floor: i32, bed: u8) -> Self {
        let height = height.clamp(1, 128);
        let depth = (height - floor).clamp(1, i32::from(DEPTHS)) as u8;
        Self {
            flags: WATER,
            depth,
            // Too deep to tell what the bed is: one tile for all of it, so the sea is one face.
            bed: if depth == DEPTHS { tiles::DIRT } else { bed },
            ..Self::stacked((0, height), tiles::WATER, WHITE, &[], tiles::WATER)
        }
    }
    /// The same frozen over. Under ice the water's surface is not drawn (BlockFluid's
    /// shouldSideBeRendered), so what shows through is the bed.
    pub fn ice(height: i32, floor: i32, bed: u8) -> Self {
        Self {
            top: tiles::ICE,
            bands: [[tiles::ICE, 1], [0; 2], [0; 2]],
            ..Self::sea(height, floor, bed)
        }
    }
    pub fn is(self, flag: u8) -> bool {
        self.flags & flag != 0
    }
    /// The tile of its sides `depth` blocks under its top.
    pub fn side(self, mut depth: i32) -> u8 {
        for [tile, tall] in self.bands {
            if tall == 0 {
                break;
            }
            if depth < i32::from(tall) {
                return tile;
            }
            depth -= i32::from(tall);
        }
        self.deep
    }
    /// The tile of its underside.
    pub fn underside(self) -> u8 {
        self.side(i32::from(self.height) - i32::from(self.bottom) - 1)
    }
}

/// What a block is to the land seen from afar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Looked through: air, glass, torches, fences and the like.
    Hidden,
    /// A cube, or near enough to one.
    Solid,
    Leaves,
    Water,
    /// A layer of snow: a cover on the block under it, not a block of its own.
    Snow,
    Plant,
}

/// A block's kind, and the tiles of its top and of its sides.
#[derive(Clone, Copy)]
struct Look {
    kind: Kind,
    top: u8,
    side: u8,
}

/// Every block's look, by its id and metadata: the tiles are the mesher's own
/// (`mesh::material`), so the far land is textured as the chunks are.
fn looks() -> &'static [Look] {
    static LOOKS: crate::content::Table<Vec<Look>> = crate::content::Table::new();
    LOOKS.get(|| {
        use crate::{block, mesh};
        let face = |normal: IVec3| {
            mesh::FACES
                .iter()
                .find(|face| face.normal == normal)
                .expect("a cube has a face each way")
        };
        let (up, across) = (face(IVec3::Y), face(IVec3::NEG_Z));
        (0..=255_u8)
            .flat_map(|id| (0..16_u8).map(move |state| (id, state)))
            .map(|(id, state)| {
                let late = crate::late::one(id);
                if !late && let Some((tile, _)) = mesh::plant(id, state) {
                    let tile = tile as u8;
                    return Look {
                        kind: Kind::Plant,
                        top: tile,
                        side: tile,
                    };
                }
                let kind = match id {
                    block::SNOW => Kind::Snow,
                    block::LEAVES => Kind::Leaves,
                    block::WATER_MOVING | block::WATER_STILL | block::ICE => Kind::Water,
                    block::LAVA_MOVING
                    | block::LAVA_STILL
                    | block::SLAB
                    | block::WOOD_STAIR
                    | block::COBBLESTONE_STAIR
                    | block::CACTUS
                    | block::FARMLAND => Kind::Solid,
                    id if block::material::is_opaque_cube(id) || crate::late::stair(id) => {
                        Kind::Solid
                    }
                    _ => Kind::Hidden,
                };
                // A vertex of the far land has a byte for its tile: one of a mod's in the
                // atlas's lower rows is drawn there as stone.
                let tile = |face: &mesh::Face| {
                    let tile = mesh::material(id, state, face).0;
                    if late || matches!(id, block::SLAB | block::DOUBLE_SLAB) {
                        return crate::late_blocks::far_tile(tile);
                    }
                    u8::try_from(tile).unwrap_or(tiles::STONE)
                };
                let (top, side) = match (kind, id) {
                    (_, block::ICE) => (tiles::ICE, tiles::ICE),
                    // Still water's tile all round: its flowing tile is two tiles wide.
                    (Kind::Water, _) => (tiles::WATER, tiles::WATER),
                    _ => (tile(up), tile(across)),
                };
                Look { kind, top, side }
            })
            .collect()
    })
}

/// Air in the ground is told from it only when what is over it is no thicker than this, a
/// ledge or a bridge and not a hill with a cave in it; or when the air is at least so high,
/// under a cliff that leans out or a floating hill. And how far down a layer's sides are
/// read: past it they are as the last read.
const THICKEST: usize = 16;
const OPEN: usize = 8;
const DEEPEST: usize = 24;

/// Where each level of a chunk's cells begins: 16 by 16 of one block, then 8 by 8 of two,
/// down to the one cell that is the whole chunk.
const LEVELS: [usize; 5] = [0, 256, 320, 336, 340];
pub const CELLS: usize = 341;

/// A chunk as it shows from afar, at each cell size up to its own width. Many of its columns
/// are alike, so each kind is held once.
#[derive(Clone, PartialEq, Eq)]
pub struct ChunkLod {
    /// The kinds' layers one after another, and where each kind's begin: one more than
    /// there are kinds.
    layers: Box<[Layer]>,
    starts: Box<[u16]>,
    /// Each cell's kind.
    which: Box<[u16; CELLS]>,
}

impl ChunkLod {
    /// From the cells' columns, finest level first.
    fn new<'a>(columns: impl Iterator<Item = &'a [Layer]>) -> Self {
        let mut places: HashMap<&[Layer], u16> = HashMap::with_capacity(128);
        let (mut layers, mut starts) = (Vec::with_capacity(256), vec![0]);
        let mut which = Box::new([0; CELLS]);
        for (cell, column) in which.iter_mut().zip(columns) {
            *cell = *places.entry(column).or_insert_with(|| {
                layers.extend_from_slice(column);
                starts.push(layers.len() as u16);
                starts.len() as u16 - 2
            });
        }
        Self {
            layers: layers.into_boxed_slice(),
            starts: starts.into_boxed_slice(),
            which,
        }
    }

    fn at(&self, index: usize) -> &[Layer] {
        let kind = usize::from(self.which[index]);
        &self.layers[usize::from(self.starts[kind])..usize::from(self.starts[kind + 1])]
    }

    /// The cell of `level` (4 at most) that holds the chunk's column `x`, `z`: its layers
    /// from the highest down.
    pub fn column(&self, level: u8, x: i32, z: i32) -> &[Layer] {
        let level = usize::from(level.min(4));
        let side = 16 >> level;
        let (x, z) = ((x & 15) as usize >> level, (z & 15) as usize >> level);
        self.at(LEVELS[level] + x * side + z)
    }

    #[cfg(test)]
    pub fn kinds(&self) -> usize {
        self.starts.len() - 1
    }

    /// Puts it into a file's body, and takes it back out of one.
    pub fn write(&self, body: &mut Vec<u8>) {
        body.extend_from_slice(&(self.starts.len() as u16).to_le_bytes());
        for value in self.starts.iter().chain(&self.which[..]) {
            body.extend_from_slice(&value.to_le_bytes());
        }
        body.extend_from_slice(bytemuck::cast_slice(&self.layers));
    }
    pub fn parse<'a>(mut body: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let mut take = |bytes: usize| -> Option<&'a [u8]> {
            let (taken, rest) = body.split_at_checked(bytes)?;
            body = rest;
            Some(taken)
        };
        let words = |bytes: &[u8]| -> Vec<u16> {
            let word = |pair: &[u8]| u16::from_le_bytes([pair[0], pair[1]]);
            bytes.chunks_exact(2).map(word).collect()
        };
        let kinds = usize::from(words(take(2)?)[0]);
        if !(2..=CELLS + 1).contains(&kinds) {
            return None;
        }
        let starts = words(take(kinds * 2)?).into_boxed_slice();
        let which: Box<[u16; CELLS]> =
            words(take(CELLS * 2)?).into_boxed_slice().try_into().ok()?;
        if starts[0] != 0
            || starts.windows(2).any(|pair| pair[0] > pair[1])
            || which.iter().any(|&kind| usize::from(kind) + 1 >= kinds)
        {
            return None;
        }
        let bytes = take(usize::from(starts[kinds - 1]) * size_of::<Layer>())?;
        let layers = bytes
            .chunks_exact(size_of::<Layer>())
            .map(bytemuck::pod_read_unaligned)
            .collect();
        let chunk = Self {
            layers,
            starts,
            which,
        };
        Some((chunk, body))
    }

    /// Reads the chunk at (`cx`, `cz`) of `land`'s world.
    pub fn read(chunk: &Chunk, cx: i32, cz: i32, land: &Land) -> Self {
        // The climate changes slowly: one reading serves four blocks by four.
        let mut climate = [([0.; 3], [0.; 3]); 16];
        for (i, tint) in climate.iter_mut().enumerate() {
            let (x, z) = ((i / 4) as i32 * 4 + 2, (i % 4) as i32 * 4 + 2);
            *tint = land.tints(cx * 16 + x, cz * 16 + z);
        }
        let mut layers: Vec<Layer> = Vec::with_capacity(512);
        let mut cells: Vec<(usize, usize)> = Vec::with_capacity(CELLS);
        for x in 0..16 {
            for z in 0..16 {
                let from = layers.len();
                read_column(chunk, (x, z), climate[(x / 4) * 4 + z / 4], &mut layers);
                cells.push((from, layers.len()));
            }
        }
        // A coarser cell takes after the second highest of its four: one tree does not
        // make a forest of a meadow, nor one pit a hole of a hill. It has no plants, which
        // are a block wide.
        for level in 1..5 {
            let side = 16 >> level;
            for x in 0..side {
                for z in 0..side {
                    let finer = |dx: usize, dz: usize| {
                        cells[LEVELS[level - 1] + (x * 2 + dx) * side * 2 + z * 2 + dz]
                    };
                    let solid = |(from, to): (usize, usize)| {
                        let plants = layers[from..to].iter().take_while(|l| l.is(PLANT)).count();
                        (from + plants, to)
                    };
                    let mut four = [finer(0, 0), finer(1, 0), finer(0, 1), finer(1, 1)].map(solid);
                    four.sort_unstable_by_key(|&(from, to)| {
                        std::cmp::Reverse(layers[from..to].first().map_or(0, |l| l.height))
                    });
                    cells.push(four[1]);
                }
            }
        }
        Self::new(cells.iter().map(|&(from, to)| &layers[from..to]))
    }
}

/// Reads one column of a chunk, from the highest block down, and adds its layers.
fn read_column(
    chunk: &Chunk,
    (x, z): (usize, usize),
    (grass, foliage): ([f32; 3], [f32; 3]),
    layers: &mut Vec<Layer>,
) {
    let looks = looks();
    let hidden = looks[0];
    let column = (x * 16 + z) * 128;
    let id = |y: usize| chunk.block[column + y];
    let look = |y: usize| match id(y) {
        0 => hidden,
        id => looks[usize::from(id) << 4 | usize::from(chunk.metadata.get(column + y))],
    };
    // The biome's colour for a block that takes one.
    let tint = |y: usize| match (id(y), chunk.metadata.get(column + y)) {
        (crate::block::GRASS, _) => Some(bytes(grass)),
        (crate::block::TALL_GRASS, state) if state != 0 => Some(bytes(grass)),
        (crate::block::LEAVES, state) => Some(bytes(match state & 3 {
            1 => rgb(PINE),
            2 => rgb(BIRCH),
            _ => foliage,
        })),
        _ => None,
    };
    // The light over the block at `y`: what is in the air there, or all there is where the
    // block is lava.
    let lit = |y: usize| match id(y) {
        crate::block::LAVA_MOVING | crate::block::LAVA_STILL => 15,
        _ if y < 127 => chunk.block_light.get(column + y + 1),
        _ => 0,
    };
    let first = layers.len();
    let mut next = (0..128).rev();
    while let Some(top) = next.next() {
        if layers.len() - first == MOST {
            break;
        }
        let mut seen = look(top);
        let mut snowed = false;
        let mut top = top;
        match seen.kind {
            Kind::Hidden => continue,
            Kind::Plant => {
                layers.push(Layer {
                    flags: PLANT,
                    light: chunk.block_light.get(column + top),
                    ..Layer::stacked(
                        (top as i32, top as i32 + 1),
                        seen.top,
                        tint(top).unwrap_or(WHITE),
                        &[],
                        seen.top,
                    )
                });
                continue;
            }
            Kind::Snow => {
                if top == 0 || !matches!(look(top - 1).kind, Kind::Solid | Kind::Leaves) {
                    continue;
                }
                top -= 1;
                next.next();
                seen = look(top);
                snowed = true;
            }
            _ => {}
        }
        if seen.kind == Kind::Water {
            // It is alike all the way down; what shows of it is its bed.
            let bed = (0..top).rev().find(|&y| look(y).kind != Kind::Water);
            let floor = bed.map_or(0, |y| y as i32 + 1);
            let tile = bed
                .map(look)
                .filter(|bed| !matches!(bed.kind, Kind::Hidden | Kind::Plant))
                .map_or(tiles::DIRT, |bed| bed.top);
            let water = if seen.top == tiles::ICE {
                Layer::ice(top as i32 + 1, floor, tile)
            } else {
                Layer::sea(top as i32 + 1, floor, tile)
            };
            layers.push(Layer {
                light: lit(top),
                ..water
            });
            break;
        }
        let mut layer = Layer {
            height: top as u8 + 1,
            top: if snowed { tiles::SNOW } else { seen.top },
            light: lit(top),
            tint: WHITE,
            ..Layer::default()
        };
        // Down through it to the air under it: its sides, run by run. A tree's leaves and
        // trunk are told from the air whatever there is of it, and from the ground.
        let wood = |y: usize| matches!(id(y), crate::block::LEAVES | crate::block::LOG);
        let tree = wood(top);
        let (mut tinted, mut runs, mut deep, mut lowest) = (false, 0, None, None);
        for y in (0..=top).rev() {
            let below = look(y);
            if matches!(
                below.kind,
                Kind::Hidden | Kind::Snow | Kind::Plant | Kind::Water
            ) {
                let gap = (0..=y)
                    .rev()
                    .take(OPEN)
                    .take_while(|&y| matches!(look(y).kind, Kind::Hidden | Kind::Plant))
                    .count();
                if tree || top - y <= THICKEST || gap == OPEN {
                    lowest = Some(y + 1);
                    break;
                }
                continue;
            }
            if tree && !wood(y) {
                // The ground a trunk stands on is a layer of its own.
                lowest = Some(y + 1);
                break;
            }
            if !tinted && let Some(color) = tint(y) {
                layer.tint = color;
                tinted = true;
            }
            let side = if y == top && snowed && id(y) == crate::block::GRASS {
                tiles::SNOWY_SIDE
            } else {
                below.side
            };
            if deep.is_some() || top - y > DEEPEST {
                // Its sides are known; only the air under it is looked for.
            } else if runs > 0 && layer.bands[runs - 1][0] == side && layer.bands[runs - 1][1] < 255
            {
                layer.bands[runs - 1][1] += 1;
            } else if runs < 3 {
                layer.bands[runs] = [side, 1];
                runs += 1;
            } else {
                deep = Some(side);
            }
        }
        layer.deep = deep.unwrap_or(layer.bands[runs.saturating_sub(1)][0]);
        let Some(lowest) = lowest.filter(|&lowest| lowest > 0) else {
            layers.push(layer);
            break;
        };
        layer.bottom = lowest as u8;
        layer.light |= chunk.block_light.get(column + lowest - 1) << 4;
        layers.push(layer);
        // On from the block under it.
        next = (0..lowest).rev();
    }
}
