//! A tile of the far land as faces: the tops, undersides and sides of its columns' layers,
//! like ones beside each other as one, grouped by the way they look.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use super::{
    Land, Store, TILE, TileKey,
    columns::{ChunkLod, Layer, PLANT, WATER, tiles},
};

/// A corner of a tile's mesh, in 12 bytes. `position` is where it is from the tile's corner
/// of least x and z: how many cells along x, how many along z, and its height in 72nds
/// of a block (`STEPS`), low byte first. `tint` is its colour, and then the light of torches
/// and the like on it, from 0 to 15. `info` is its face's atlas tile, its shade out of 255,
/// which way the face looks (its place in `FACINGS`), which says how the tile is laid on it
/// and which cell it belongs to, and for water how many blocks deep it is: `tint`'s first
/// byte is then the tile of its bed. The last byte of a tile's skirts, of plants and of
/// curtains is `IS_SKIRT`, `IS_PLANT` and `IS_CURTAIN`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct LodVertex {
    pub position: [u8; 4],
    pub tint: [u8; 4],
    pub info: [u8; 4],
}

impl LodVertex {
    /// Its height, in blocks.
    #[cfg(test)]
    pub fn height(self) -> f32 {
        f32::from(u16::from_le_bytes([self.position[2], self.position[3]])) / STEPS as f32
    }
}

/// What goes down past the land beside a tile, in case that is coarser and lower there: not
/// drawn beside a chunk drawn in full, which is neither.
pub const IS_SKIRT: u8 = 253;
pub const IS_PLANT: u8 = 254;
pub const IS_CURTAIN: u8 = 255;

/// Steps of height in a block: ninths are whole numbers of them, for water.
const STEPS: i32 = 72;

/// The ways a face looks, in the order a tile's faces are kept: those a camera beside the
/// tile and over it sees lie next to each other, and are drawn at once.
pub const NORTH: u8 = 0;
pub const WEST: u8 = 1;
pub const UP: u8 = 2;
pub const EAST: u8 = 3;
pub const SOUTH: u8 = 4;
pub const DOWN: u8 = 5;
/// After them the plants, drawn only where they are large enough to be seen.
pub const PLANTS: u8 = 6;
/// And the curtains: what is under the land's surface along the edges of its chunks, seen
/// only from a chunk drawn in full beside it, through its water or out of a cave.
pub const CURTAINS: u8 = 7;
pub const FACINGS: usize = 8;

/// A tile ready to draw: four corners a face.
pub struct TileMesh {
    pub key: TileKey,
    pub vertices: Vec<LodVertex>,
    /// Where the corners of the faces that look each way begin, and where the last end.
    pub starts: [u32; FACINGS + 1],
    /// The lowest and the highest its faces reach.
    pub heights: (f32, f32),
}

/// The most faces drawn in one go: a tile with more is drawn in several.
pub const MAX_FACES: usize = 1 << 16;

/// A tile's cells with a ring of its neighbours' around them.
pub const RING: usize = TILE as usize + 2;

/// A tile's columns and those of the ring around it, each the layers of one cell.
#[derive(Debug, PartialEq)]
pub struct Cells {
    layers: Vec<Layer>,
    starts: Vec<u32>,
}

impl Cells {
    pub fn new() -> Self {
        Self {
            layers: Vec::with_capacity(RING * RING * 2),
            starts: vec![0],
        }
    }
    /// Adds the next cell, along z and then along x.
    pub fn push(&mut self, column: &[Layer]) {
        self.layers.extend_from_slice(column);
        self.starts.push(self.layers.len() as u32);
    }
    /// The cell at `x`, `z` of the tile: from -1 to `TILE`.
    pub fn at(&self, x: i32, z: i32) -> &[Layer] {
        let index = (x + 1) as usize * RING + (z + 1) as usize;
        &self.layers[self.starts[index] as usize..self.starts[index + 1] as usize]
    }
}

/// Reads the cells of a tile and the ring around it: from the chunks kept, and else from
/// the land's estimate, if there is one.
pub fn tile_cells(key: TileKey, store: &Store, land: Option<&Land>) -> Cells {
    let (origin_x, origin_z) = key.origin();
    let size = key.cell();
    let place = |index: usize| {
        (
            origin_x + ((index / RING) as i32 - 1) * size,
            origin_z + ((index % RING) as i32 - 1) * size,
        )
    };
    let [x, z] = key.chunks();
    store.read_around((x.0, z.0), (x.1, z.1));
    // The store is held only to look the chunks up: the estimating is done after.
    let mut kept: HashMap<(i32, i32), Arc<ChunkLod>> = HashMap::new();
    {
        let chunks = store.lock();
        let step = (size >> 4).max(1) as usize;
        let of = |least: (i32, i32)| (least.0..=least.1).step_by(step);
        if step == 1 {
            for cx in of(x) {
                for cz in of(z) {
                    if let Some(chunk) = chunks.kept.get(&(cx, cz)) {
                        kept.insert((cx, cz), Arc::clone(&chunk.lod));
                    }
                }
            }
        } else {
            for index in 0..RING * RING {
                let (x, z) = place(index);
                let chunk = ((x + size / 2) >> 4, (z + size / 2) >> 4);
                if let Some(held) = chunks.kept.get(&chunk) {
                    kept.insert(chunk, Arc::clone(&held.lod));
                }
            }
        }
    }
    let mut memo = HashMap::new();
    let mut cells = Cells::new();
    for index in 0..RING * RING {
        let (x, z) = place(index);
        let (mid_x, mid_z) = (x + size / 2, z + size / 2);
        match (kept.get(&(mid_x >> 4, mid_z >> 4)), land) {
            (Some(chunk), _) => cells.push(chunk.column(key.level, mid_x, mid_z)),
            (None, Some(land)) => cells.push(&land.column(&mut memo, x, z, key.level)),
            (None, None) => cells.push(&[]),
        }
    }
    cells
}

/// Notch's shade for a block's faces: the top's whole light, half of it underneath, 0.8 of
/// it north and south, 0.6 east and west. And the light under a crown.
const TOP: f32 = 1.;
const UNDERSIDE: f32 = 0.5;
const EAST_WEST: f32 = 0.6;
const NORTH_SOUTH: f32 = 0.8;
const SHADED: f32 = 0.7;
/// Less of it is kept from a lower tier of the same crown.
const TIERED: f32 = 0.85;

/// How bright a corner is with this many of the four blocks that meet there opaque: smooth
/// lighting's average of their light, an opaque block's being Beta's least.
fn corner(opaque: u8) -> f32 {
    1. - f32::from(opaque) * 0.95 / 4.
}

/// How bright what lies `depth` blocks under water is by day, beside what does not: three
/// levels of light fewer for each.
fn drowned(depth: i32) -> f32 {
    crate::lighting::brightness(15 - (depth * 3).clamp(0, 15) as u8, 0)
}

/// How bright a layer is for what is over it in its column.
fn shaded(over: Option<Layer>, layer: Layer) -> f32 {
    match over {
        None => TOP,
        Some(_) if tiles::leaves(layer.side(0)) => TIERED,
        Some(_) => SHADED,
    }
}

fn byte(shade: f32) -> u8 {
    (shade * 255.) as u8
}

/// A level face of one cell: which way it looks, its height, its tile, tint and light, what
/// its last byte is, and the shade of its corners: at the least x and z, then the most z,
/// the most of both, and the most x.
type Level = (u8, i32, u8, [u8; 4], u8, [u8; 4]);

/// A piece of a cell's side that shows: which way it looks, the plane it lies in, from what
/// height up to what, its tile, tint (with its light), the shades of its bottom and its
/// top, its last byte, and how far along the plane it is.
type Side = (u8, i32, i32, i32, u8, [u8; 4], [u8; 2], u8, i32);

/// The mesh of a tile from its cells and the ring around them (`tile_cells`): a top for
/// each run of like cells, and a side wherever a layer stands clear of its neighbours, cut
/// where its texture changes. At the tile's edge the sides go further down, to close what
/// a coarser neighbour leaves open. Leaves are Fancy's or Fast's, as `fancy` says, and the
/// corners where blocks meet are darkened if `smooth`, as the mesher's are.
pub fn tile_mesh(key: TileKey, cells: &Cells, fancy: bool, smooth: bool) -> TileMesh {
    let mut facing: [Vec<LodVertex>; FACINGS] = Default::default();
    let mut heights = (i32::MAX, i32::MIN);
    let mut face = |group: u8,
                    way: u8,
                    corners: [[i32; 3]; 4],
                    tile: u8,
                    tint: [u8; 4],
                    shades: [u8; 4],
                    last: u8| {
        // Fast graphics' leaves are the tile after Fancy's, as the mesher has them.
        let tile = match tile {
            tiles::LEAVES | tiles::PINE_LEAVES if !fancy => tile + 1,
            tile => tile,
        };
        for ([x, y, z], shade) in corners.into_iter().zip(shades) {
            if group != CURTAINS {
                heights = (heights.0.min(y), heights.1.max(y));
            }
            let [low, high] = (y as u16).to_le_bytes();
            facing[usize::from(group)].push(LodVertex {
                position: [x as u8, z as u8, low, high],
                tint,
                info: [tile, shade, way, last],
            });
        }
    };
    let smooth = smooth && key.level == 0;
    // Whether a column has something at this height that darkens the corners it touches.
    let opaque = |column: &[Layer], y: i32| {
        column.iter().any(|layer| {
            layer.flags == 0
                && (i32::from(layer.bottom)..i32::from(layer.height)).contains(&y)
                && !tiles::leaves(layer.side(i32::from(layer.height) - 1 - y))
        })
    };
    let coloured = |tile: u8, [r, g, b]: [u8; 3], light: u8| {
        if tiles::tinted(tile) {
            [r, g, b, light]
        } else {
            [255, 255, 255, light]
        }
    };
    let mut levels: Vec<(Level, u8, u8)> = Vec::new();
    for x in 0..TILE {
        for z in 0..TILE {
            let column = cells.at(x, z);
            let mut over: Option<Layer> = None;
            for &layer in column {
                let (bottom, height) = (i32::from(layer.bottom), i32::from(layer.height));
                let light = layer.light & 15;
                if layer.is(PLANT) {
                    let (low, high) = (bottom * STEPS, height * STEPS);
                    let [r, g, b] = layer.tint;
                    let shade = byte(shaded(over, layer));
                    for [(x0, z0), (x1, z1)] in [[(x, z), (x + 1, z + 1)], [(x + 1, z), (x, z + 1)]]
                    {
                        face(
                            PLANTS,
                            SOUTH,
                            [[x0, low, z0], [x1, low, z1], [x1, high, z1], [x0, high, z0]],
                            layer.top,
                            [r, g, b, light],
                            [shade; 4],
                            IS_PLANT,
                        );
                    }
                    continue;
                }
                let covered = over.is_some_and(|over| i32::from(over.bottom) == height);
                if !covered {
                    let lit = shaded(over, layer);
                    let level = if layer.is(WATER) {
                        // Still water stands a ninth of a block under its block's top.
                        let sunk = if layer.top == tiles::ICE {
                            0
                        } else {
                            STEPS / 9
                        };
                        let bed = [layer.bed, 0, 0, light];
                        let shade = [byte(lit); 4];
                        (
                            UP,
                            height * STEPS - sunk,
                            layer.top,
                            bed,
                            layer.depth,
                            shade,
                        )
                    } else {
                        let mut shade = [byte(lit); 4];
                        if smooth {
                            let beside =
                                |dx: i32, dz: i32| opaque(cells.at(x + dx, z + dz), height);
                            let (west, east) = (beside(-1, 0), beside(1, 0));
                            let (north, south) = (beside(0, -1), beside(0, 1));
                            let at = |a: bool, b: bool, dx: i32, dz: i32| {
                                let both = a && b || beside(dx, dz);
                                let count = u8::from(a) + u8::from(b) + u8::from(both);
                                byte(lit * corner(count))
                            };
                            shade = [
                                at(west, north, -1, -1),
                                at(west, south, -1, 1),
                                at(east, south, 1, 1),
                                at(east, north, 1, -1),
                            ];
                        }
                        let tint = coloured(layer.top, layer.tint, light);
                        (UP, height * STEPS, layer.top, tint, 0, shade)
                    };
                    levels.push((level, x as u8, z as u8));
                }
                let standing = bottom > 0
                    && column
                        .iter()
                        .any(|under| i32::from(under.height) == bottom && !under.is(PLANT));
                if bottom > 0 && !standing {
                    let tile = layer.underside();
                    let tint = coloured(tile, layer.tint, layer.light >> 4);
                    let level = (DOWN, bottom * STEPS, tile, tint, 0, [byte(UNDERSIDE); 4]);
                    levels.push((level, x as u8, z as u8));
                }
                over = Some(layer);
            }
        }
    }
    // Like faces of cells side by side are one: as far along z as they go, then as far
    // along x as whole rows do. One whose shade changes along the way stays its own.
    levels.sort_unstable();
    for like in levels.chunk_by(|a, b| a.0 == b.0) {
        let (way, y, tile, tint, last, shades) = like[0].0;
        let [a, b, c, d] = shades;
        let (along_z, along_x) = (a == b && c == d, a == d && b == c);
        let mut rows = [0_u64; TILE as usize];
        for &(_, x, z) in like {
            rows[usize::from(x)] |= 1 << z;
        }
        for x in 0..TILE as usize {
            while rows[x] != 0 {
                let z = rows[x].trailing_zeros();
                let deep = if along_z {
                    (rows[x] >> z).trailing_ones()
                } else {
                    1
                };
                let run = (u64::MAX >> (64 - deep)) << z;
                let mut wide = 1;
                while along_x && x + wide < TILE as usize && rows[x + wide] & run == run {
                    wide += 1;
                }
                for row in &mut rows[x..x + wide] {
                    *row &= !run;
                }
                let (x0, x1) = (x as i32, (x + wide) as i32);
                let (z0, z1) = (z as i32, (z + deep) as i32);
                let corners = [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
                face(way, way, corners, tile, tint, shades, last);
            }
        }
    }
    let mut sides: Vec<Side> = Vec::new();
    let mut curtains: Vec<Side> = Vec::new();
    let skirt = (2 << key.level).min(32) * STEPS;
    for x in 0..TILE {
        for z in 0..TILE {
            let column = cells.at(x, z);
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, nz) = (x + dx, z + dz);
                let beside = cells.at(nx, nz);
                let edge = !(0..TILE).contains(&nx) || !(0..TILE).contains(&nz);
                let (way, plane, along) = match (dx, dz) {
                    (-1, 0) => (WEST, x, z),
                    (1, 0) => (EAST, x + 1, z),
                    (0, -1) => (NORTH, z, x),
                    _ => (SOUTH, z + 1, x),
                };
                let lit = if dx != 0 { EAST_WEST } else { NORTH_SOUTH };
                let mut over = None;
                for &layer in column.iter().filter(|layer| !layer.is(PLANT)) {
                    let shade = lit * shaded(over, layer);
                    over = Some(layer);
                    layer_sides(layer, beside, edge.then_some(skirt), |piece| {
                        let Piece {
                            low,
                            high,
                            tile,
                            grounded,
                            wet,
                            skirt,
                        } = piece;
                        let last = if skirt { IS_SKIRT } else { 0 };
                        let tint = coloured(tile, layer.tint, layer.light & 15);
                        // Beside water its side has the light that is in the water; and the
                        // block that stands on the ground beside it is darkened there.
                        let shade = if wet { shade * drowned(1) } else { shade };
                        let mut put = |low: i32, high: i32, bottom: f32| {
                            let shades = [byte(shade * bottom), byte(shade)];
                            sides.push((way, plane, low, high, tile, tint, shades, last, along));
                        };
                        if smooth && grounded && !wet {
                            let first = high.min(low + STEPS);
                            put(low, first, corner(2));
                            if first < high {
                                put(first, high, 1.);
                            }
                        } else {
                            put(low, high, 1.);
                        }
                    });
                }
                // Where two chunks meet, what is under the surface of both.
                let border = if dx != 0 { nx } else { nz };
                let meets = if dx + dz < 0 { 15 } else { 0 };
                if key.level == 0
                    && border & 15 == meets
                    && let Some(&ground) = column.last().filter(|layer| !layer.is(PLANT))
                    && let Some(&other) = beside.last().filter(|layer| !layer.is(PLANT))
                {
                    let mut hang = |low: i32, high: i32, tile: u8, shade: f32| {
                        if low < high {
                            let tint = coloured(tile, ground.tint, 0);
                            let shades = [byte(shade); 2];
                            let last = IS_CURTAIN;
                            curtains.push((way, plane, low, high, tile, tint, shades, last, along));
                        }
                    };
                    let (mine, theirs) = (i32::from(ground.height), i32::from(other.height));
                    if ground.is(WATER) {
                        // The bed, as it shows through the water over it.
                        let shade = drowned(i32::from(ground.depth));
                        hang(0, mine.min(theirs) * STEPS - STEPS / 9, ground.bed, shade);
                    } else if other.is(WATER) {
                        // The shore going down under their water, darker by the block.
                        let mut top = mine.min(theirs - 1);
                        for depth in 2..=5 {
                            let low = (theirs - depth).max(0);
                            let tile = ground.side(mine - top);
                            hang(low * STEPS, top * STEPS, tile, lit * drowned(depth));
                            top = top.min(low);
                        }
                        hang(0, top * STEPS, ground.deep, lit * drowned(5));
                    } else {
                        let top = mine.min(theirs);
                        hang(0, top * STEPS, ground.side(mine - top), drowned(5));
                    }
                }
            }
        }
    }
    // Pieces alike that follow one another along a plane are one face: a terrace's edge,
    // a shore, a wall.
    for (pieces, group) in [(&mut sides, None), (&mut curtains, Some(CURTAINS))] {
        pieces.sort_unstable();
        let mut next = 0;
        while next < pieces.len() {
            let like = pieces[next];
            let (way, p, b, t, tile, tint, [dark, bright], last, start) = like;
            let mut end = start + 1;
            next += 1;
            while next < pieces.len()
                && pieces[next] == (way, p, b, t, tile, tint, like.6, last, end)
            {
                end += 1;
                next += 1;
            }
            let (a0, a1) = (start, end);
            let corners = match way {
                WEST => [[p, b, a0], [p, b, a1], [p, t, a1], [p, t, a0]],
                EAST => [[p, b, a1], [p, b, a0], [p, t, a0], [p, t, a1]],
                NORTH => [[a1, b, p], [a0, b, p], [a0, t, p], [a1, t, p]],
                _ => [[a0, b, p], [a1, b, p], [a1, t, p], [a0, t, p]],
            };
            let shades = [dark, dark, bright, bright];
            face(group.unwrap_or(way), way, corners, tile, tint, shades, last);
        }
    }
    let mut starts = [0; FACINGS + 1];
    for (way, faces) in facing.iter().enumerate() {
        starts[way + 1] = starts[way] + faces.len() as u32;
    }
    let blocks = |steps: i32| steps as f32 / STEPS as f32;
    TileMesh {
        key,
        vertices: facing.concat(),
        starts,
        heights: if heights.0 > heights.1 {
            (0., 0.)
        } else {
            (blocks(heights.0), blocks(heights.1))
        },
    }
}

/// A stretch of a layer's side of one tile, in `STEPS`: whether it goes down to the ground
/// beside it, whether water stands against it, and whether it is under the land there.
struct Piece {
    low: i32,
    high: i32,
    tile: u8,
    grounded: bool,
    wet: bool,
    skirt: bool,
}

/// What of a layer's side the column beside it leaves showing, tile by tile. With a `skirt`
/// what goes down into the ground is taken that much further, as a piece apart.
fn layer_sides(layer: Layer, beside: &[Layer], skirt: Option<i32>, mut put: impl FnMut(Piece)) {
    let (bottom, height) = (i32::from(layer.bottom), i32::from(layer.height));
    let sunk = if layer.top == tiles::WATER {
        STEPS / 9
    } else {
        0
    };
    let mut high = height * STEPS - sunk;
    // Down past each thing beside it in turn, from the highest.
    let mut show = |low: i32, high: i32, grounded: bool, wet: bool, skirt: bool| {
        if low >= high {
            return;
        }
        // Band by band from the top down, and what is deeper under them.
        let mut top = height * STEPS;
        let bands = layer.bands.into_iter().take_while(|&[_, tall]| tall > 0);
        for [tile, tall] in bands.chain([[layer.deep, 255]]) {
            let under = top - i32::from(tall) * STEPS;
            let (from, to) = (low.max(under), high.min(top));
            if from < to {
                put(Piece {
                    low: from,
                    high: to,
                    tile,
                    grounded: grounded && from == low,
                    wet,
                    skirt,
                });
            }
            top = under;
        }
    };
    for other in beside.iter().filter(|other| !other.is(PLANT)) {
        let (under, over) = (i32::from(other.bottom), i32::from(other.height));
        let mut over = over * STEPS;
        let water = other.is(WATER) && !layer.is(WATER);
        if water {
            // Its surface is low and seen through: the block at it shows.
            over -= STEPS;
        }
        let ground = under == 0;
        if over < high || ground && bottom == 0 && skirt.is_some() {
            let low = over.min(high).max(bottom * STEPS);
            if water && high > over + STEPS {
                show((over + STEPS).max(low), high, false, false, false);
                high = over + STEPS;
            }
            let reaches = low == over;
            show(
                low,
                high,
                reaches && !tiles::leaves(other.top),
                water,
                false,
            );
            if let Some(skirt) = skirt
                && ground
                && bottom == 0
            {
                show((low - skirt).max(0), low, false, false, true);
            }
        }
        high = high.min(under * STEPS);
        if high <= bottom * STEPS {
            return;
        }
    }
    // Nothing more beside it: all the rest shows.
    show(bottom * STEPS, high, false, false, false);
}
