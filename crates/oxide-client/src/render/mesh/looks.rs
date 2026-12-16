//! What mods change of how blocks are drawn beside `BlockModel`: shapes of their own for
//! blocks that are not whole cubes (`oxide.blocks.shape`), and the light of a block in a
//! colour that spreads as the light does (`oxide.blocks.glow`).
//!
//! With neither, nothing here is asked for and the terrain is meshed as it always was.

use std::{
    collections::BTreeMap,
    sync::{Arc, RwLock},
};

use glam::{IVec3, Vec3};

use super::{ColumnClimate, FACES, Mesh, Vertex, face_uv, material};
use crate::{
    block,
    chunk::CHUNK_HEIGHT,
    terrain::{ChunkPos, Terrain},
};

/// One box of a block's shape, in the block's own space: 0 to 1 along each axis, and up to
/// a block past it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeBox {
    pub low: [f32; 3],
    pub high: [f32; 3],
    /// The atlas tile of each face, in the order +X, -X, +Y, -Y, +Z, -Z; `None` keeps the
    /// block's own.
    pub tiles: [Option<u8>; 6],
}

/// The boxes a block is drawn as: by its metadata where that has its own, else the same
/// for all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockShape {
    pub boxes: Vec<ShapeBox>,
    pub states: BTreeMap<u8, Vec<ShapeBox>>,
}

impl BlockShape {
    fn of(&self, state: u8) -> &[ShapeBox] {
        self.states.get(&(state & 15)).unwrap_or(&self.boxes)
    }
}

/// How far a light reaches: less than Beta's brightest, 15.
const REACH: i32 = 14;

/// The mods' shapes and spreading colours, as the meshers read them.
pub struct Looks {
    shapes: Box<[Option<Arc<BlockShape>>; 256]>,
    /// By block id and metadata.
    glows: Box<[Option<[f32; 3]>; 4096]>,
    glowing: [bool; 256],
    any_glow: bool,
}

impl Looks {
    /// `None` if there is nothing to look at.
    pub fn new(
        shapes: impl IntoIterator<Item = (u8, Arc<BlockShape>)>,
        glows: impl IntoIterator<Item = ((u8, Option<u8>), [f32; 3])>,
    ) -> Option<Self> {
        let mut looks = Self {
            shapes: Box::new([const { None }; 256]),
            glows: Box::new([None; 4096]),
            glowing: [false; 256],
            any_glow: false,
        };
        let mut any = false;
        for (id, shape) in shapes {
            looks.shapes[usize::from(id)] = Some(shape);
            any = true;
        }
        let mut glows: Vec<_> = glows.into_iter().collect();
        // A colour for one metadata goes over the block's colour for all of them.
        glows.sort_by_key(|((_, metadata), _)| metadata.is_some());
        for ((id, metadata), color) in glows {
            looks.any_glow = true;
            looks.glowing[usize::from(id)] = true;
            for state in 0..16 {
                if metadata.is_none_or(|metadata| metadata & 15 == state) {
                    looks.glows[usize::from(id) * 16 + usize::from(state)] = Some(color);
                }
            }
        }
        (any || looks.any_glow).then_some(looks)
    }

    pub(super) fn shape(&self, id: u8) -> Option<&BlockShape> {
        self.shapes[usize::from(id)].as_deref()
    }

    /// Whether a block is drawn alike, and lights alike, as two ids and their metadata.
    pub(super) fn alike(&self, (a, a_state): (u8, u8), (b, b_state): (u8, u8)) -> bool {
        let glow = |id: u8, state: u8| self.glows[usize::from(id) * 16 + usize::from(state & 15)];
        let shape = |id: u8, state: u8| self.shape(id).map(|shape| shape.of(state));
        glow(a, a_state) == glow(b, b_state) && shape(a, a_state) == shape(b, b_state)
    }
}

static LOOKS: RwLock<Option<Arc<Looks>>> = RwLock::new(None);

/// Sets what mods change of the blocks' looks; `None` for nothing. Callers remesh
/// afterwards.
pub fn set_looks(looks: Option<Looks>) {
    *LOOKS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = looks.map(Arc::new);
}

pub(super) fn looks() -> Option<Arc<Looks>> {
    LOOKS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// The coloured light about the blocks being meshed: how bright each cell is in red, green
/// and blue, from 0 to 15, as the lights near them spread it.
pub(super) struct Glow {
    low: IVec3,
    size: IVec3,
    cells: Vec<[f32; 3]>,
}

impl Glow {
    /// The light of the coloured lights that reach the blocks `ys` of a column; `None` if
    /// there are none. It spreads as Beta's block light does: a step takes one, or what the
    /// block it goes into takes if that is more.
    pub(super) fn spread(
        looks: &Looks,
        terrain: &Terrain,
        (cx, cz): ChunkPos,
        ys: std::ops::Range<usize>,
    ) -> Option<Self> {
        if !looks.any_glow {
            return None;
        }
        // One cell more than the blocks, whose outer faces are lit from beside them.
        let margin = REACH + 1;
        let low = IVec3::new(
            cx * 16 - margin,
            (ys.start as i32 - margin).max(0),
            cz * 16 - margin,
        );
        let high = IVec3::new(
            cx * 16 + 16 + margin,
            (ys.end as i32 + margin).min(CHUNK_HEIGHT as i32),
            cz * 16 + 16 + margin,
        );
        let mut lights = Vec::new();
        for x in (low.x >> 4)..=((high.x - 1) >> 4) {
            for z in (low.z >> 4)..=((high.z - 1) >> 4) {
                let Some(chunk) = terrain.chunks.get(&(x, z)) else {
                    continue;
                };
                for column in 0..256 {
                    let at = IVec3::new(x * 16 + (column >> 4), 0, z * 16 + (column & 15));
                    if at.x < low.x || at.x >= high.x || at.z < low.z || at.z >= high.z {
                        continue;
                    }
                    let ids = chunk.column(column >> 4, column & 15);
                    for y in low.y..high.y {
                        let id = ids[y as usize];
                        if looks.glowing[usize::from(id)] {
                            let at = at.with_y(y);
                            let (_, state) = terrain.block_state(at);
                            let index = usize::from(id) * 16 + usize::from(state & 15);
                            if let Some(color) = looks.glows[index] {
                                lights.push((at, id, color));
                            }
                        }
                    }
                }
            }
        }
        if lights.is_empty() {
            return None;
        }
        let size = high - low;
        let mut glow = Self {
            low,
            size,
            cells: vec![[0.; 3]; (size.x * size.y * size.z) as usize],
        };
        for (at, id, color) in lights {
            glow.add(terrain, at, crate::lighting::properties(id).emission, color);
        }
        Some(glow)
    }

    fn index(&self, at: IVec3) -> Option<usize> {
        let at = at - self.low;
        (at.cmpge(IVec3::ZERO).all() && at.cmplt(self.size).all())
            .then(|| ((at.x * self.size.z + at.z) * self.size.y + at.y) as usize)
    }

    /// Spreads one light, where it is brighter than what is there already.
    fn add(&mut self, terrain: &Terrain, from: IVec3, emission: u8, color: [f32; 3]) {
        let mut edge = vec![(from, f32::from(emission))];
        while !edge.is_empty() {
            let mut next = Vec::new();
            for (at, level) in edge {
                let Some(index) = self.index(at) else {
                    continue;
                };
                let cell = &mut self.cells[index];
                let mut brighter = false;
                for channel in 0..3 {
                    let light = color[channel] * level;
                    if light > cell[channel] + 1e-3 {
                        cell[channel] = light;
                        brighter = true;
                    }
                }
                if !brighter || level <= 1. {
                    continue;
                }
                for face in &FACES {
                    let to = at + face.normal;
                    let taken = crate::lighting::properties(terrain.block(to))
                        .opacity
                        .max(1);
                    let left = level - f32::from(taken);
                    if left > 0. {
                        next.push((to, left));
                    }
                }
            }
            edge = next;
        }
    }

    /// The coloured light where up to eight cells meet, those that let light in alone.
    fn at(&self, terrain: &Terrain, place: Vec3) -> Option<([f32; 3], f32, f32)> {
        let (mut sum, mut stored, mut sky, mut count) = ([0.; 3], 0., 0., 0.);
        for corner in 0..8 {
            let shift = Vec3::new(
                (corner & 1) as f32 - 0.5,
                (corner >> 1 & 1) as f32 - 0.5,
                (corner >> 2) as f32 - 0.5,
            ) * 0.9;
            let cell = (place + shift).floor().as_ivec3();
            let Some(index) = self.index(cell) else {
                continue;
            };
            if block::material::is_opaque_cube(terrain.block(cell)) {
                continue;
            }
            let sample = terrain.brightness_sample(cell, 0);
            for (sum, light) in sum.iter_mut().zip(self.cells[index]) {
                *sum += light;
            }
            stored += f32::from(sample >> 4);
            sky += f32::from((sample & 15).saturating_sub(terrain.lighting.sky_subtracted));
            count += 1.;
        }
        (count > 0.).then(|| (sum.map(|light| light / count), stored / count, sky / count))
    }

    /// Colours the vertices from `start` on: each keeps the brightness the game gives it,
    /// less what the coloured light has none of.
    pub(super) fn tint(&self, terrain: &Terrain, vertices: &mut [Vertex]) {
        let dimension = terrain.lighting.dimension;
        let bright = |level: f32| {
            let (low, share) = (level.floor(), level.fract());
            let at = |level: f32| crate::lighting::display_brightness(level as u8, dimension);
            at(low) + (at((low + 1.).min(15.)) - at(low)) * share
        };
        for vertex in vertices {
            // The grass block's side is two pictures, of which its tint colours one.
            if vertex.mode != 0. {
                continue;
            }
            let place = Vec3::from_array(vertex.position) + Vec3::from_array(vertex.position_low);
            let Some((light, stored, sky)) = self.at(terrain, place) else {
                continue;
            };
            let brightest = light[0].max(light[1]).max(light[2]);
            if brightest < 0.05 {
                continue;
            }
            // Light of another, plain block's that is brighter than the coloured.
            let plain = if stored > brightest + 1. { stored } else { 0. };
            // What follows the sky is worked out now, and again when the sky's light
            // changes: the light the GPU would have given is put into the shade.
            if let Some((face, samples)) = vertex.gpu_light() {
                vertex.tile = vertex.atlas_tile();
                vertex.shade = crate::lighting::FACE_FACTORS[face]
                    * crate::lighting::sample_brightness(
                        samples,
                        terrain.lighting.sky_subtracted,
                        dimension,
                    );
            }
            let white = bright(brightest.max(sky).max(plain));
            for (tint, light) in vertex.tint.iter_mut().zip(light) {
                *tint *= (bright(light.max(sky).max(plain)) / white).min(1.);
            }
        }
    }
}

impl Mesh {
    /// A block drawn as a mod's shape has it: each box's faces, lit as a slab's are.
    pub(super) fn shaped_block(
        &mut self,
        terrain: &Terrain,
        climate: &mut ColumnClimate,
        pos: IVec3,
        (id, state): (u8, u8),
        shape: &BlockShape,
    ) {
        for part in shape.of(state) {
            let (low, high) = (Vec3::from_array(part.low), Vec3::from_array(part.high));
            for (side, face) in FACES.iter().enumerate() {
                let axis = side / 2;
                let edge = if side % 2 == 0 {
                    (high[axis] - 1.).abs() < 1e-5
                } else {
                    low[axis].abs() < 1e-5
                };
                // A face flat against an opaque cube is never seen.
                if edge && block::material::is_opaque_cube(terrain.block(pos + face.normal)) {
                    continue;
                }
                let (own, mut tint, _) = material(id, state, face);
                let tile = part.tiles[side].unwrap_or(own);
                if id == block::LEAVES {
                    tint = terrain.vegetation_in(|| climate.at(terrain, pos), true, state);
                }
                let light = terrain.face_light_corners(pos, id, face.normal, &face.corners, !edge);
                let base = self.vertices.len() as u32;
                for (corner, samples) in face.corners.into_iter().zip(light) {
                    let place = low + Vec3::from_array(corner) * (high - low);
                    // A box past the block's side shows the tile's edge, not the next tile.
                    let uv = face_uv(face.normal, place).map(|v| v.clamp(0., 1.));
                    let (shade, tile) = Vertex::gpu_lit(face.shade, samples, u32::from(tile));
                    self.vertices.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position_low: place.to_array(),
                        position: pos.as_vec3().to_array(),
                        uv,
                        tint,
                        shade,
                        mode: 0.,
                        tile,
                    });
                }
                self.indices
                    .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
    }
}

#[cfg(test)]
mod tests;
