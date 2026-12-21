//! What mods change of how blocks are drawn beside `BlockModel`: shapes of their own for
//! blocks that are not whole cubes (`oxide.blocks.shape`), and which blocks' light has a
//! colour (`oxide.blocks.glow`). The coloured light itself is in no mesh: see
//! `crate::glow`.
//!
//! With neither, nothing here is asked for and the terrain is meshed as it always was.

use std::{
    collections::BTreeMap,
    sync::{Arc, RwLock},
};

use glam::{IVec3, Vec3};

use super::{ColumnClimate, FACES, Mesh, Vertex, face_uv, material};
use crate::{block, terrain::Terrain};

/// A face of a box that is not drawn, in place of a tile.
pub const NO_FACE: u16 = u16::MAX;

/// One box of a block's shape, in the block's own space: 0 to 1 along each axis, and up to
/// a block past it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeBox {
    pub low: [f32; 3],
    pub high: [f32; 3],
    /// The atlas tile of each face, in the order +X, -X, +Y, -Y, +Z, -Z; `None` keeps the
    /// block's own, and `NO_FACE` draws none.
    pub tiles: [Option<u16>; 6],
}

/// The boxes a block is drawn as: by its metadata where that has its own, else the same
/// for all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockShape {
    pub boxes: Vec<ShapeBox>,
    pub states: BTreeMap<u8, Vec<ShapeBox>>,
}

impl BlockShape {
    pub fn of(&self, state: u8) -> &[ShapeBox] {
        self.states.get(&(state & 15)).unwrap_or(&self.boxes)
    }
}

/// The mods' shapes and spreading colours, as the meshers read them.
pub struct Looks {
    shapes: Box<[Option<Arc<BlockShape>>; 256]>,
    /// By block id and metadata.
    glows: Box<[Option<[f32; 3]>; 4096]>,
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

/// Sets what mods change of the blocks' looks; `None` for nothing. Returns whether the
/// meshes made before are out of date: those of the blocks' shapes are, the light's colours
/// are in none.
pub fn set_looks(looks: Option<Looks>) -> bool {
    let mut held = LOOKS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let shapes = |looks: Option<&Looks>, id: u8| {
        looks.and_then(|looks| looks.shapes[usize::from(id)].clone())
    };
    let changed = (0..=255).any(|id| shapes(held.as_deref(), id) != shapes(looks.as_ref(), id));
    *held = looks.map(Arc::new);
    changed
}

/// The light an item is drawn in: that of where it is, or, for a block whose light a mod has
/// coloured, its own if that is more, as it is where it stands: dropped, held by anyone or
/// worn.
pub fn own_light(item: u16, brightness: f32) -> f32 {
    match u8::try_from(item) {
        Ok(block) if lamp_glows(block) => {
            let own = crate::lighting::properties(block).emission;
            brightness.max(crate::lighting::display_brightness(own, 0))
        }
        _ => brightness,
    }
}

/// Whether a block's light has a colour (`oxide.blocks.glow`).
pub fn lamp_glows(id: u8) -> bool {
    looks().is_some_and(|looks| {
        (0..16).any(|state| looks.glows[usize::from(id) * 16 + state].is_some())
    })
}

/// The tint of a lit redstone ore's faces. Its picture is the dull ore's: where light has
/// colours, a shade off white tells the renderer that this one glows. Anywhere else it is
/// white, as it has always been.
pub(super) fn lit_ore_tint() -> [f32; 3] {
    let lit = looks()
        .is_some_and(|looks| looks.glows[usize::from(block::REDSTONE_ORE_LIT) * 16].is_some());
    [1., 1., if lit { 254. / 255. } else { 1. }]
}

pub(super) fn looks() -> Option<Arc<Looks>> {
    LOOKS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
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
        self.shaped_boxes(terrain, climate, pos, (id, state), shape.of(state));
    }

    /// A block drawn as boxes: a shape's, or the look a mod gave it where it stands.
    pub(super) fn shaped_boxes(
        &mut self,
        terrain: &Terrain,
        climate: &mut ColumnClimate,
        pos: IVec3,
        (id, state): (u8, u8),
        boxes: &[ShapeBox],
    ) {
        for part in boxes {
            let (low, high) = (Vec3::from_array(part.low), Vec3::from_array(part.high));
            for (side, face) in FACES.iter().enumerate() {
                if part.tiles[side] == Some(NO_FACE) {
                    continue;
                }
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
