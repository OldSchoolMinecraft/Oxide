use crate::geometry::BoundingBox;
use crate::{block, chunk::CHUNK_HEIGHT};
use bytemuck::{Pod, Zeroable};
use glam::IVec3;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::terrain::{ChunkPos, Terrain};

mod greedy;
pub use greedy::GreedyStats;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no mods
mod looks;
mod order;
#[cfg(test)]
pub use order::Coat;
pub use order::{COATS, Faces, Ways};
#[cfg(not(target_arch = "wasm32"))]
pub use looks::{BlockShape, Looks, NO_FACE, ShapeBox, set_looks};
// What an item is drawn in: the browser has it too, without mods to colour any light.
pub use looks::own_light;

/// Where in a GPU-lit vertex's shade code the ninth bit of its tile is (`Vertex::gpu_lit`).
pub(crate) const TILE_BIT: u32 = 13;
pub use crate::assets::{ATLAS_TILES, atlas_uv};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub tint: [f32; 3],
    pub shade: f32,
    // 0 = atlas, 1 = grass-side overlay, 2 = static liquid color.
    pub mode: f32,
    pub tile: u32,
    // Sub-block remainder, added only after subtracting the camera high part.
    pub position_low: [f32; 3],
    #[cfg(debug_assertions)]
    pub prism: PrismVertex,
}

impl Vertex {
    /// Terrain light resolved on the GPU, so sky darkening needs no remesh.
    /// The low 8 bits of an atlas tile stay in `tile`, whose upper bits hold light samples
    /// 0-2. A negative `shade` is -(1 + factor index + 4 * sample 3 + 8192 * the tile's ninth
    /// bit), to which a chunk's packing adds 1024 times the way the face looks (`face_way`,
    /// 0 to 6): bits the game's own shaders shift out.
    /// Returns `(shade, tile)`; samples are block << 4 | sky.
    pub(crate) fn gpu_lit(factor: f32, samples: [u8; 4], tile: u32) -> (f32, u32) {
        let index = crate::lighting::FACE_FACTORS
            .iter()
            .position(|&f| f == factor)
            .expect("terrain face factor");
        assert!(tile < ATLAS_TILES, "GPU-lit terrain tile {tile}");
        let [a, b, c, d] = samples.map(u32::from);
        (
            -((1 + index as u32 + 4 * d + (tile >> 8 << TILE_BIT)) as f32),
            tile & 255 | (a | b << 8 | c << 16) << 8,
        )
    }
    #[cfg(test)]
    fn gpu_light(&self) -> Option<(usize, [u8; 4])> {
        (self.shade < 0.).then(|| {
            let code = (-self.shade) as u32 - 1;
            let [a, b, c, _] = (self.tile >> 8).to_le_bytes();
            ((code & 3) as usize, [a, b, c, (code >> 2) as u8])
        })
    }
    /// The atlas tile, without GPU light samples.
    pub fn atlas_tile(&self) -> u32 {
        if self.shade < 0. {
            let code = (-self.shade) as u32 - 1;
            self.tile & 255 | (code >> TILE_BIT & 1) << 8
        } else {
            self.tile
        }
    }
    /// The shade the GPU computes, for CPU checks and baked copies.
    #[cfg(test)]
    pub fn lit_shade(&self, sky_subtracted: u8, dimension: i8) -> f32 {
        self.gpu_light().map_or(self.shade, |(factor, samples)| {
            crate::lighting::FACE_FACTORS[factor]
                * crate::lighting::sample_brightness(samples, sky_subtracted, dimension)
        })
    }
    /// A copy with CPU-baked light, as the renderer drew before GPU lighting.
    #[cfg(test)]
    pub fn baked(&self, sky_subtracted: u8, dimension: i8) -> Self {
        Self {
            shade: self.lit_shade(sky_subtracted, dimension),
            tile: self.atlas_tile(),
            ..*self
        }
    }
}

#[cfg(debug_assertions)]
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct PrismVertex {
    pub atlas_uv: [f32; 2],
    pub normal: [i8; 4],
    pub color: [u8; 4],
    pub light: [u8; 2],
    padding: [u8; 2],
    pub material: f32,
}

#[derive(Default, Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Opaque chunk vertex as uploaded: 32 bytes, against 56 for `Vertex`.
/// Positions are relative to the chunk's `origin`. Tint bytes match the 8-bit
/// colour maps they came from, and the fourth byte holds the mode.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ChunkVertex {
    pub local: [f32; 3],
    pub uv: [f32; 2],
    pub tint_mode: [u8; 4],
    pub shade: f32,
    pub tile: u32,
}

/// 16-bit indices whenever a chunk has at most 65536 vertices.
pub enum ChunkIndices {
    U16(Vec<u16>),
    U32(Vec<u32>),
}
impl ChunkIndices {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::U16(indices) => bytemuck::cast_slice(indices),
            Self::U32(indices) => bytemuck::cast_slice(indices),
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::U16(indices) => indices.len(),
            Self::U32(indices) => indices.len(),
        }
    }
}

/// Atlas tiles whose texels all pass the alpha test and that nothing animates,
/// as a 256-bit set. Empty until the client loads an atlas, which keeps every
/// face on the alpha-tested path.
static OPAQUE_TILES: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// Sets the tiles that may skip the alpha test. Callers remesh afterwards.
pub fn set_opaque_tiles(tiles: [u64; 8]) {
    for (slot, bits) in OPAQUE_TILES.iter().zip(tiles) {
        slot.store(bits, Ordering::Relaxed);
    }
}

/// A cube a mod asked to be drawn its own way (`oxide.blocks.model`): its faces on other
/// tiles, turned by a quarter turn chosen by where the block is, and with two crossed
/// planes through it that reach past its sides, as Better Leaves draws a bush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockModel {
    /// The tile of every face by the block's metadata; `None` keeps the block's own.
    pub tiles: [Option<u16>; 16],
    /// The six faces are drawn. Without them only the cross is.
    pub cube: bool,
    /// Each block's faces are turned by a number of quarter turns its position chooses.
    pub rotate: bool,
    pub cross: Option<Cross>,
    /// A block shut in on all six sides by its own kind or by opaque cubes is not drawn.
    pub hide_enclosed: bool,
}

/// Two upright planes crossing on a block's diagonals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cross {
    /// The planes' tile by the block's metadata; `None` is the block's own.
    pub tiles: [Option<u16>; 16],
    /// How far the planes reach from their centre along each axis; 0.5 is the block's side.
    pub size: f32,
    /// How far the centre may be moved from the block's, in all, along each axis: the
    /// position chooses where.
    pub jitter: [f32; 3],
    /// The planes' brightness beside the block's own light.
    pub shade: f32,
}

/// The mods' block models by block id.
pub struct BlockModels(Box<[Option<BlockModel>; 256]>);
impl BlockModels {
    pub fn new(models: impl IntoIterator<Item = (u8, BlockModel)>) -> Self {
        let mut table = Box::new([None; 256]);
        for (id, model) in models {
            table[usize::from(id)] = Some(model);
        }
        Self(table)
    }
    pub(crate) fn get(&self, id: u8) -> Option<&BlockModel> {
        self.0[usize::from(id)].as_ref()
    }
}

static BLOCK_MODELS: RwLock<Option<Arc<BlockModels>>> = RwLock::new(None);

/// Sets the blocks mods draw their own way; `None` when there are none. Callers remesh
/// afterwards.
pub fn set_block_models(models: Option<BlockModels>) {
    *BLOCK_MODELS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = models.map(Arc::new);
}

fn block_models() -> Option<Arc<BlockModels>> {
    BLOCK_MODELS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// The colours mods gave the light of blocks (`oxide.blocks.light`), as BetterLight has
/// them: the corners of faces that touch such a block take its colour.
pub struct LightColors {
    /// By block id and metadata.
    colors: Box<[Option<[f32; 3]>; 4096]>,
    /// The ids with a colour for any metadata.
    lit: [bool; 256],
}
impl LightColors {
    /// `colors` by block id and, for one kind of a block alone, its metadata.
    pub fn new(colors: impl IntoIterator<Item = ((u8, Option<u8>), [f32; 3])>) -> Self {
        let mut table = Self {
            colors: Box::new([None; 4096]),
            lit: [false; 256],
        };
        let mut colors: Vec<_> = colors.into_iter().collect();
        // A colour for one metadata goes over the block's colour for all of them.
        colors.sort_by_key(|((_, metadata), _)| metadata.is_some());
        for ((id, metadata), color) in colors {
            table.lit[usize::from(id)] = true;
            for state in 0..16 {
                if metadata.is_none_or(|metadata| metadata & 15 == state) {
                    table.colors[usize::from(id) * 16 + usize::from(state)] = Some(color);
                }
            }
        }
        table
    }

    fn get(&self, id: u8, metadata: u8) -> Option<[f32; 3]> {
        if !self.lit[usize::from(id)] {
            return None;
        }
        self.colors[usize::from(id) * 16 + usize::from(metadata & 15)]
    }

    /// RenderBlocks.light_getColor of BetterLight, for the corner `corner` of the block at
    /// `pos` (0 to 1 along each axis): the colours of the lit blocks among the eight that
    /// meet at the corner, and how far the corner's own colour gives way to them, from 0
    /// to 1. `None` where none of the eight is lit.
    fn glow(&self, terrain: &Terrain, pos: IVec3, corner: glam::Vec3) -> Option<([f32; 3], f32)> {
        let mut sum = [0_f32; 3];
        let mut any = false;
        for dx in 0..2 {
            for dy in 0..2 {
                for dz in 0..2 {
                    let cell = pos
                        + (corner - 0.5 + glam::Vec3::new(dx as f32, dy as f32, dz as f32))
                            .floor()
                            .as_ivec3();
                    let (id, metadata) = terrain.block_state(cell);
                    if let Some(color) = self.get(id, metadata) {
                        any = true;
                        for channel in 0..3 {
                            sum[channel] += color[channel];
                        }
                    }
                }
            }
        }
        if !any {
            return None;
        }
        // The original's test, as written: only where the green of several lights adds up
        // past one are the colours brought back toward a length of one.
        if sum[0] > 0. && sum[1] > 1. && sum[2] > 0. {
            let mut length = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
            if length > 1. {
                length = (length - 1.) * 0.3 + 1.;
            }
            sum = sum.map(|channel| channel / length);
        }
        let saturation = (sum[0] - sum[1])
            .abs()
            .max((sum[0] - sum[2]).abs())
            .max((sum[1] - sum[2]).abs());
        Some((sum, saturation.max((sum[0] * 2.).min(1.))))
    }

    /// Whether a lit block is in the section or against it, so that its faces may take a
    /// colour.
    fn near_section(&self, terrain: &Terrain, (cx, cz): ChunkPos, section: usize) -> bool {
        let Some(chunk) = terrain.chunks.get(&(cx, cz)) else {
            return false;
        };
        let low = (section * 16).saturating_sub(1);
        let high = (section * 16 + 17).min(CHUNK_HEIGHT);
        for column in 0..256 {
            let ids = &chunk.block[column * CHUNK_HEIGHT..][low..high];
            if ids.iter().any(|id| self.lit[usize::from(*id)]) {
                return true;
            }
        }
        // The columns of the four chunks beside it, and of the four at its corners.
        for x in -1..17 {
            for z in -1..17 {
                if (0..16).contains(&x) && (0..16).contains(&z) {
                    continue;
                }
                for y in low..high {
                    let id = terrain.block(IVec3::new(cx * 16 + x, y as i32, cz * 16 + z));
                    if self.lit[usize::from(id)] {
                        return true;
                    }
                }
            }
        }
        false
    }
}

static LIGHT_COLORS: RwLock<Option<Arc<LightColors>>> = RwLock::new(None);

/// Sets the colours mods give the light of blocks; `None` when there are none. Callers
/// remesh afterwards.
pub fn set_light_colors(colors: Option<LightColors>) {
    *LIGHT_COLORS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = colors.map(Arc::new);
}

fn light_colors() -> Option<Arc<LightColors>> {
    LIGHT_COLORS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// RenderBlocks' position hash, as Better Leaves and tall grass take their variety from it.
fn position_hash(pos: IVec3) -> i64 {
    let hash = i64::from(pos.x.wrapping_mul(3129871))
        ^ i64::from(pos.z).wrapping_mul(116129781)
        ^ i64::from(pos.y);
    hash.wrapping_mul(hash)
        .wrapping_mul(42317861)
        .wrapping_add(hash.wrapping_mul(11))
}

/// Four bits of the hash as a fraction from 0 to 1.
fn hash_fraction(hash: i64, shift: u32) -> f32 {
    (hash >> shift & 15) as f32 / 15.
}

/// The grass block's item tint as 0xRRGGBB. Defaults to Beta's grasscolor.png
/// at the climate GrassBlockRenderFix uses until an atlas sets its own.
static ITEM_GRASS_TINT: AtomicU32 = AtomicU32::new(0x8bc049);

/// GrassBlockRenderFix tints grass items with ColorizerGrass.getGrassColor(0.96, 0.44),
/// so texture packs that change grasscolor.png change the item too.
pub fn set_item_grass_tint(colors: &crate::biome::ColorMaps) {
    ITEM_GRASS_TINT.store(item_grass_color(colors), Ordering::Relaxed);
}

fn item_grass_color(colors: &crate::biome::ColorMaps) -> u32 {
    let [r, g, b] = colors
        .color(false, 0.96, 0.44)
        .map(|c| (c * 255.).round() as u32);
    r << 16 | g << 8 | b
}

/// The colour every grass block drawn as an item is tinted with.
pub(crate) fn item_grass_tint() -> [f32; 3] {
    crate::biome::rgb(ITEM_GRASS_TINT.load(Ordering::Relaxed))
}

/// The way a triangle looks, for coloured light: 1 and 2 to +X and -X, 3 and 4 to +Y and -Y, 5
/// and 6 to +Z and -Z, and 0 for one that lies across the axes.
fn face_way([a, b, c]: [glam::Vec3; 3]) -> u32 {
    let normal = (b - a).cross(c - a);
    let size = normal.abs();
    let most = size.max_element();
    if size.element_sum() > most * 1.001 || most == 0. {
        return 0;
    }
    let axis = size.max_position();
    1 + 2 * axis as u32 + u32::from(normal[axis] < 0.)
}

pub struct PackedChunk {
    pub vertices: Vec<ChunkVertex>,
    /// Integer world position the local positions are relative to, and in the fourth which
    /// section this is, for coloured light alone (`section_number`).
    pub origin: [f32; 4],
    /// In the order of `faces`: what skips the alpha test comes first.
    pub indices: ChunkIndices,
    pub faces: Faces,
    pub ways: Ways,
}
impl PackedChunk {
    /// Leaves cover the faces of the vertices from `covered` on.
    pub fn new(mesh: &Mesh, covered: usize) -> Self {
        Self::with_opaque_tiles(
            mesh,
            covered,
            &OPAQUE_TILES.each_ref().map(|t| t.load(Ordering::Relaxed)),
        )
    }
    pub fn with_opaque_tiles(mesh: &Mesh, covered: usize, opaque: &[u64; 8]) -> Self {
        let origin = mesh
            .vertices
            .iter()
            .map(|v| glam::Vec3::from_array(v.position))
            .reduce(glam::Vec3::min)
            .unwrap_or_default()
            .floor();
        let (mut ordered, faces, ways) = order::ordered(mesh, covered, opaque);
        // The vertices lie in the order of the triangles, for the card to read them one after
        // another: an integrated one draws a forest a quarter faster for it.
        let mut moved = vec![u32::MAX; mesh.vertices.len()];
        let mut vertices: Vec<ChunkVertex> = Vec::with_capacity(mesh.vertices.len());
        for triangle in ordered.as_chunks_mut::<3>().0 {
            let local = |v: &Vertex| {
                // The high part and the origin are both near whole numbers, so their
                // difference is exact before the remainder is added.
                glam::Vec3::from_array(v.position) - origin
                    + glam::Vec3::from_array(v.position_low)
            };
            let corners = triangle.map(|i| local(&mesh.vertices[i as usize]));
            let mut way = None;
            for index in triangle {
                let to = &mut moved[*index as usize];
                if *to == u32::MAX {
                    *to = vertices.len() as u32;
                    let v = &mesh.vertices[*index as usize];
                    let mut shade = v.shade;
                    // The way of the first triangle it is a corner of.
                    if shade < 0. {
                        shade -= *way.get_or_insert_with(|| face_way(corners) as f32 * 1024.);
                    }
                    vertices.push(ChunkVertex {
                        local: local(v).to_array(),
                        uv: v.uv,
                        tint_mode: [v.tint[0], v.tint[1], v.tint[2], v.mode / 255.]
                            .map(|c| (c * 255.).round().clamp(0., 255.) as u8),
                        shade,
                        tile: v.tile,
                    });
                }
                *index = *to;
            }
        }
        let indices = if mesh.vertices.len() <= 1 << 16 {
            ChunkIndices::U16(ordered.iter().map(|&i| i as u16).collect())
        } else {
            ChunkIndices::U32(ordered)
        };
        Self {
            vertices,
            origin: origin.extend(0.).to_array(),
            indices,
            faces,
            ways,
        }
    }
    pub fn bytes(&self) -> usize {
        std::mem::size_of_val(self.vertices.as_slice()) + 16 + self.indices.bytes().len()
    }
}

/// One rebuilt 16-block section of a column, ready to upload.
pub struct MeshedSection {
    pub section: u8,
    /// Plain-cube faces and the rectangles they were merged into.
    pub greedy: GreedyStats,
    pub prepared: PreparedChunk,
    pub visibility: crate::render_scene::Visibility,
}

/// How many chunks the index of coloured light (`renderer::glow`) holds along X and Z before
/// it comes round again: a power of two.
pub const GLOW_ROUND: i32 = 128;

/// Where a section is in the index of coloured light, plus one: 0 is a mesh of no one section.
fn section_number((cx, cz): ChunkPos, section: usize) -> f32 {
    let round = |chunk: i32| chunk & (GLOW_ROUND - 1);
    (1 + section as i32 + 8 * (round(cx) + GLOW_ROUND * round(cz))) as f32
}

/// Meshes the sections of `key` set in `sections`, or returns `None` once
/// `cancelled` reports true.
pub fn mesh_sections(
    terrain: &Terrain,
    key: ChunkPos,
    sections: u8,
    cancelled: impl Fn() -> bool,
) -> Option<Vec<MeshedSection>> {
    let chunk = terrain.chunks.get(&key)?;
    let mut climate = ColumnClimate::default();
    let mut meshed = Vec::new();
    for section in (0..crate::terrain::SECTIONS).filter(|&s| sections & 1 << s != 0) {
        let mut mesh = Mesh::default();
        let greedy = mesh.append_chunk_cancellable(
            terrain,
            key,
            section * 16..section * 16 + 16,
            &mut climate,
            &cancelled,
        );
        if cancelled() {
            return None;
        }
        let covered = std::mem::take(&mut climate.3);
        let mut prepared = PreparedChunk::covered(mesh, covered);
        prepared.packed.origin[3] = section_number(key, section);
        meshed.push(MeshedSection {
            section: section as u8,
            greedy,
            prepared,
            visibility: crate::render_scene::Visibility::of_section(
                chunk, section, climate.2,
            ),
        });
    }
    Some(meshed)
}

/// Whether faces of a mode are drawn after the solid ones, sorted: water, portals and ice.
fn drawn_with_water(mode: f32) -> bool {
    matches!(mode, 11. | 19. | 40.)
}

pub struct PreparedChunk {
    /// Full vertices; only the debug shader-pack pipeline draws these.
    pub opaque: Mesh,
    pub packed: PackedChunk,
    pub water: crate::render_scene::WaterSource,
    pub bounds: Option<crate::render_scene::Bounds>,
    /// Some vertices (sign models) bake the current sky darkening on the CPU.
    pub sky_baked: bool,
    /// A portal is among what is drawn with the water.
    pub portal: bool,
}
impl PreparedChunk {
    #[cfg(test)]
    pub fn new(mesh: &Mesh) -> Self {
        Self::covered(mesh.clone(), Mesh::default())
    }
    /// `new`, with the faces that leaves cover.
    fn covered(mesh: Mesh, covered: Mesh) -> Self {
        // Most sections have no water, and need no copy to be taken apart.
        let (opaque, water) = if mesh.vertices.iter().any(|v| drawn_with_water(v.mode)) {
            mesh.split_water()
        } else {
            (mesh, Mesh::default())
        };
        let from = opaque.vertices.len();
        let all = (!covered.indices.is_empty()).then(|| {
            let mut all = opaque.clone();
            all.vertices.extend(covered.vertices);
            all.indices
                .extend(covered.indices.iter().map(|index| from as u32 + index));
            all
        });
        let all = all.as_ref().unwrap_or(&opaque);
        let bounds = crate::render_scene::Bounds::of(all);
        let sky_baked = opaque.vertices.iter().any(|v| v.shade >= 0.);
        let portal = water.vertices.iter().any(|v| v.mode == 19.);
        Self {
            portal,
            packed: PackedChunk::new(all, from),
            opaque,
            water: crate::render_scene::WaterSource::new(water),
            bounds,
            sky_baked,
        }
    }
    pub fn bytes(&self) -> usize {
        self.packed.bytes()
            + self.water.mesh.vertices.len() * std::mem::size_of::<Vertex>()
            + self.water.mesh.indices.len() * 4
    }
}

pub(crate) struct Face {
    pub normal: IVec3,
    pub corners: [[f32; 3]; 4],
    pub shade: f32,
}

pub(crate) const FACES: [Face; 6] = [
    Face {
        normal: IVec3::X,
        corners: [[1., 0., 1.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]],
        shade: 0.6,
    },
    Face {
        normal: IVec3::NEG_X,
        corners: [[0., 1., 1.], [0., 1., 0.], [0., 0., 0.], [0., 0., 1.]],
        shade: 0.6,
    },
    Face {
        normal: IVec3::Y,
        corners: [[1., 1., 1.], [1., 1., 0.], [0., 1., 0.], [0., 1., 1.]],
        shade: 1.0,
    },
    Face {
        normal: IVec3::NEG_Y,
        corners: [[0., 0., 1.], [0., 0., 0.], [1., 0., 0.], [1., 0., 1.]],
        shade: 0.5,
    },
    Face {
        normal: IVec3::Z,
        corners: [[0., 1., 1.], [0., 0., 1.], [1., 0., 1.], [1., 1., 1.]],
        shade: 0.8,
    },
    Face {
        normal: IVec3::NEG_Z,
        corners: [[0., 1., 0.], [1., 1., 0.], [1., 0., 0.], [0., 0., 0.]],
        shade: 0.8,
    },
];

/// Block UVs belong to face axes, never a face's starting vertex or winding.
pub(crate) fn face_uv(normal: IVec3, p: glam::Vec3) -> [f32; 2] {
    match normal {
        IVec3::X => [1. - p.z, 1. - p.y],
        IVec3::NEG_X => [p.z, 1. - p.y],
        IVec3::Y => [p.x, p.z],
        IVec3::NEG_Y => [p.x, p.z],
        IVec3::Z => [p.x, 1. - p.y],
        _ => [1. - p.x, 1. - p.y],
    }
}

/// Climate noise for the columns of the chunk being meshed. Leaf and grass
/// faces in one column share the same tint, and the noise dominates their cost.
struct ColumnClimate(
    [Option<(f64, f64)>; 256],
    /// The colours of the lights near the blocks being meshed, when there are any.
    Option<Arc<LightColors>>,
    /// Whether what is against leaves is hidden by them (`whole_leaves`), and those faces:
    /// they are apart, for they are seen from inside the leaves alone.
    bool,
    Mesh,
);
impl Default for ColumnClimate {
    fn default() -> Self {
        Self([None; 256], None, false, Mesh::default())
    }
}
impl ColumnClimate {
    fn at(&mut self, terrain: &Terrain, pos: IVec3) -> (f64, f64) {
        let column = (pos.x.rem_euclid(16) * 16 + pos.z.rem_euclid(16)) as usize;
        *self.0[column].get_or_insert_with(|| terrain.vegetation_climate(pos))
    }
}

fn is_water(id: u8) -> bool {
    matches!(id, block::WATER_MOVING | block::WATER_STILL)
}

fn is_lava(id: u8) -> bool {
    matches!(id, block::LAVA_MOVING | block::LAVA_STILL)
}

/// Which liquid a block is (`block_update::family`): Beta's water or lava, or a mod's.
fn fluid(id: u8) -> Option<u8> {
    crate::block_update::family(id)
}

/// A liquid's tiles, still and flowing, and the mode it is drawn in: water's sheer one, or
/// lava's solid one.
fn liquid_look(fluid: u8) -> (u32, u32, f32) {
    match fluid {
        block::WATER_MOVING => (205, 206, 11.),
        block::LAVA_MOVING => (237, 238, 37.),
        own => crate::content::liquid(own).map_or((205, 206, 11.), |(_, kind)| {
            let mode = if kind.lava { 37. } else { 11. };
            (u32::from(kind.still), u32::from(kind.flowing), mode)
        }),
    }
}

/// What the mesher reads of a block's id and metadata where no mod draws it its own way.
/// BlockFluid draws by its material and metadata, whichever of its two blocks is there, and
/// leaves by the kind of tree in their metadata's two low bits.
fn plain_look((id, metadata): (u8, u8)) -> (u8, u8) {
    match id {
        block::WATER_MOVING | block::WATER_STILL => (block::WATER_STILL, metadata),
        block::LAVA_MOVING | block::LAVA_STILL => (block::LAVA_STILL, metadata),
        block::LEAVES => (id, metadata & 3),
        // A mod's liquid, by its still block, as Beta's.
        _ if id > block::LAVA_STILL => match crate::content::liquid(id) {
            Some((flowing, _)) => (flowing + 1, metadata),
            None => (id, metadata),
        },
        _ => (id, metadata),
    }
}

/// Whether a block that changes from `before` to `after` (each an id and its metadata) is
/// drawn as it was, so that no mesh needs building again for it. Beta writes such changes
/// all the time: a liquid that has come to rest turns from its flowing block into its still
/// one (BlockFlowing.func_30003_j) and back when a neighbour changes, and leaves drop the
/// flag that asks for a decay check (BlockLeaves.updateTick). New terrain makes thousands
/// of them a second.
///
/// `terrain` says how the meshes are drawn: a shader pack's terrain is handed each block's
/// id, and so can tell a liquid's two blocks apart.
pub fn same_look(terrain: &Terrain, before: (u8, u8), after: (u8, u8)) -> bool {
    if before == after {
        return true;
    }
    // Nearly every change is one that shows: it is turned away before the mods' tables
    // are asked for.
    plain_look(before) == plain_look(after)
        && looks::looks().is_none_or(|looks| looks.alike(before, after))
        && same_look_with(
            block_models().as_deref(),
            light_colors().as_deref(),
            // Debug builds draw per-block faces only for a shader pack's terrain.
            !terrain.lighting.greedy,
            before,
            after,
        )
}

/// `same_look` for the given block models and light colours of the mods. `ids_drawn` is
/// set where a shader pack's terrain draws the meshes.
fn same_look_with(
    models: Option<&BlockModels>,
    colors: Option<&LightColors>,
    ids_drawn: bool,
    before: (u8, u8),
    after: (u8, u8),
) -> bool {
    if before == after {
        return true;
    }
    if plain_look(before) != plain_look(after) {
        return false;
    }
    let ((a, a_state), (b, b_state)) = (before, after);
    let model = |id: u8| models.and_then(|models| models.get(id));
    if a != b {
        // A liquid's other block. A mod's model is its own block's alone, and it hides a
        // block shut in by blocks of the same id; a mod's light makes every section near
        // a block it names be meshed face by face. With neither, the two are one to draw.
        if ids_drawn
            || model(a).is_some()
            || model(b).is_some()
            || colors.is_some_and(|colors| colors.lit[usize::from(a)] != colors.lit[usize::from(b)])
        {
            return false;
        }
    }
    // A mod's model may name a tile for one metadata and not another, and its light a
    // colour.
    let tiles = |id: u8, state: u8| {
        let state = usize::from(state & 15);
        model(id).map(|model| {
            (
                model.tiles[state],
                model.cross.map(|cross| cross.tiles[state]),
            )
        })
    };
    tiles(a, a_state) == tiles(b, b_state)
        && colors.is_none_or(|colors| colors.get(a, a_state) == colors.get(b, b_state))
}

fn face_visible(id: u8, neighbor: u8) -> bool {
    if neighbor == block::AIR {
        true
    } else if fluid(id).is_some() {
        false
    } else {
        !block::material::is_opaque_cube(neighbor)
            && !(id == neighbor
                && (matches!(id, block::ICE | block::GLASS)
                    || crate::content::shape(id) == Some(crate::content::Shape::Clear)))
    }
}

fn is_common_terrain_cube(id: u8) -> bool {
    matches!(
        id,
        block::STONE
            | block::GRASS
            | block::DIRT
            | block::COBBLESTONE
            | block::BEDROCK
            | block::SAND
            | block::GRAVEL
            | block::SANDSTONE
            | block::NETHERRACK
    )
}

pub(crate) fn material(id: u8, state: u8, face: &Face) -> (u16, [f32; 3], f32) {
    let white = [1.; 3];
    match id {
        // GrassBlockRenderFix's item: a tinted top, dirt below, and sides with the
        // tinted overlay. World faces take their biome tint in face_material.
        block::GRASS if face.normal == IVec3::Y => (0, item_grass_tint(), 0.),
        block::GRASS if face.normal == IVec3::NEG_Y => (2, white, 0.),
        block::GRASS => (3, item_grass_tint(), 1.),
        block::STONE => (1, white, 0.),
        block::DIRT => (2, white, 0.),
        block::COBBLESTONE => (16, white, 0.),
        block::WOOD => (4, white, 0.),
        block::WOOD_STAIR => (4, white, 0.),
        block::COBBLESTONE_STAIR => (16, white, 0.),
        block::GLASS => (49, white, 0.),
        block::BRICK => (7, white, 0.),
        block::SLAB | block::DOUBLE_SLAB => match state & 3 {
            1 => material(block::SANDSTONE, 0, face),
            2 => (4, white, 0.),
            3 => (16, white, 0.),
            _ => (if face.normal.y == 0 { 5 } else { 6 }, white, 0.),
        },
        block::BEDROCK => (17, white, 0.),
        block::SAND => (18, white, 0.),
        block::GRAVEL => (19, white, 0.),
        block::GOLD_ORE => (32, white, 0.),
        block::IRON_ORE => (33, white, 0.),
        block::COAL_ORE => (34, white, 0.),
        block::LOG if face.normal.y != 0 => (21, white, 0.),
        block::LOG => (
            match state & 3 {
                1 => 116,
                2 => 117,
                _ => 20,
            },
            white,
            0.,
        ),
        block::LEAVES => (
            if state & 3 == 1 { 132 } else { 52 },
            match state & 3 {
                1 => [0.38, 0.60, 0.38],
                2 => [0.50, 0.65, 0.28],
                _ => [0.5, 0.75, 0.3],
            },
            0.,
        ),
        block::SANDSTONE if face.normal == IVec3::Y => (176, white, 0.),
        block::SANDSTONE if face.normal == IVec3::NEG_Y => (208, white, 0.),
        block::SANDSTONE => (192, white, 0.),
        block::SNOW | block::SNOW_BLOCK => (66, white, 0.),
        block::ICE => (67, white, 40.),
        block::CLAY => (72, white, 0.),
        block::CACTUS => (
            if face.normal.y > 0 {
                69
            } else if face.normal.y < 0 {
                71
            } else {
                70
            },
            white,
            0.,
        ),
        block::SOULSAND => (104, white, 0.),
        block::TRAPDOOR => (84, white, 0.),
        52 => (65, white, 0.), // BlockMobSpawner's cage uses the cutout terrain tile.
        // BlockFurnace and BlockDispenser.getBlockTexture: the front is the side the metadata
        // names; an item (metadata 0 or 1) shows it south, as getBlockTextureFromSide does.
        block::FURNACE | block::FURNACE_LIT | block::DISPENSER => {
            let side = match face.normal {
                IVec3::NEG_Y => 0,
                IVec3::Y => 1,
                IVec3::NEG_Z => 2,
                IVec3::Z => 3,
                IVec3::NEG_X => 4,
                _ => 5,
            };
            let front = if state & 7 < 2 { 3 } else { state & 7 };
            let tile = if side < 2 {
                62
            } else if side != front {
                45
            } else {
                match id {
                    block::DISPENSER => 46,
                    block::FURNACE => 44,
                    _ => 61,
                }
            };
            (tile, white, 0.)
        }
        id if is_water(id) => (if face.normal.y == 0 { 206 } else { 205 }, white, 11.),
        id if is_lava(id) => (if face.normal.y == 0 { 238 } else { 237 }, white, 37.),
        _ => {
            let side = match face.normal {
                IVec3::NEG_Y => 0,
                IVec3::Y => 1,
                IVec3::NEG_Z => 2,
                IVec3::Z => 3,
                IVec3::NEG_X => 4,
                _ => 5,
            };
            let tile = crate::registry::block(id).map_or(1, |b| {
                b.textures[usize::from(state & 15)][side]
                    .unsigned_abs()
                    .min(ATLAS_TILES as u16 - 1)
            });
            // A mod's block has the colour the mod gave it, and one that is seen through
            // is drawn as ice is.
            let (tint, clear) = crate::content::kind(id).map_or((white, false), |kind| {
                (
                    kind.colors[usize::from(state & 15)],
                    kind.shape == crate::content::Shape::Clear,
                )
            });
            (tile, tint, if clear { 40. } else { 0. })
        }
    }
}

/// Every tile the solid blocks are drawn with, a bit each.
fn solid_tiles() -> [u64; 8] {
    let mut tiles = [0; 8];
    for id in (0..=255).filter(|&id| block::material::is_opaque_cube(id)) {
        for (state, face) in (0..16).flat_map(|state| FACES.iter().map(move |face| (state, face))) {
            let tile = usize::from(material(id, state, face).0);
            if tile < ATLAS_TILES as usize {
                tiles[tile / 64] |= 1 << (tile % 64);
            }
        }
    }
    tiles
}

#[cfg(test)]
thread_local! {
    /// For tests, which share the tiles set: whether Fast leaves are whole.
    static WHOLE_LEAVES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether leaves are whole: drawn with Fast's tiles, and those without a hole, so that what
/// is against them cannot be seen through them. A texture pack's may have holes, and a mod may
/// draw leaves its own way.
fn whole_leaves(
    terrain: &Terrain,
    (cx, cz): ChunkPos,
    models: Option<&BlockModels>,
    looks: Option<&looks::Looks>,
) -> bool {
    #[cfg(test)]
    if let Some(whole) = WHOLE_LEAVES.get() {
        return whole && !terrain.lighting.fancy;
    }
    // Without merging a shader pack draws the terrain, and may move the leaves in the wind.
    !terrain.lighting.fancy
        && terrain.lighting.greedy
        // Nor where a mod gave blocks of its own a look, each in its place.
        && [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)].iter().all(|(dx, dz)| {
            let chunk = terrain.chunks.get(&(cx + dx, cz + dz));
            chunk.is_none_or(|chunk| chunk.looks.is_empty())
        })
        // Leaves have no face against a solid block, so those have to be solid indeed.
        && (0..=255).all(|id| {
            let changed = models.is_some_and(|models| models.get(id).is_some())
                || looks.is_some_and(|looks| looks.shape(id).is_some());
            !changed || id != block::LEAVES && !block::material::is_opaque_cube(id)
        })
        && {
            static SOLID: crate::content::Table<[u64; 8]> = crate::content::Table::new();
            let solid = SOLID.get(solid_tiles);
            (solid.iter().zip(&OPAQUE_TILES))
                .all(|(tiles, opaque)| tiles & !opaque.load(Ordering::Relaxed) == 0)
        }
        && [0, 1].into_iter().all(|state| {
            let tile = usize::from(material(block::LEAVES, state, &FACES[0]).0 + 1);
            OPAQUE_TILES[tile / 64].load(Ordering::Relaxed) >> (tile % 64) & 1 != 0
        })
}

#[cfg(test)]
pub(crate) fn leaves_are_whole(terrain: &Terrain, key: ChunkPos) -> bool {
    whole_leaves(terrain, key, None, None)
}
#[cfg(test)]
pub(crate) fn tiles_that_open_leaves(opaque: &[u64; 8]) -> Vec<usize> {
    let solid = solid_tiles();
    (0..512)
        .filter(|tile| (solid[tile / 64] & !opaque[tile / 64]) >> (tile % 64) & 1 != 0)
        .collect()
}

/// The tile, tint and mode of one face of a cube, or `None` when Fast leaves
/// hide it against more leaves.
fn face_material(
    terrain: &Terrain,
    climate: &mut ColumnClimate,
    pos: IVec3,
    id: u8,
    state: u8,
    face: &Face,
) -> Option<(u16, [f32; 3], f32)> {
    let (mut tile, mut tint, mut mode) = material(id, state, face);
    if id == block::CHEST {
        tile = chest_texture(terrain, pos, face.normal);
    }
    if id == block::LEAVES {
        if !terrain.lighting.fancy {
            if terrain.block(pos + face.normal) == block::LEAVES {
                return None;
            }
            tile += 1;
        }
        tint = terrain.vegetation_in(|| climate.at(terrain, pos), true, state);
    } else if id == block::REDSTONE_ORE_LIT {
        tint = looks::lit_ore_tint();
    } else if id == block::GRASS {
        // Alpha's RenderBlocks tints only the top.
        if terrain.lighting.alpha && face.normal.y == 0 {
            (tint, mode) = ([1.; 3], 0.);
        } else if face.normal == IVec3::Y || mode == 1. {
            tint = terrain.vegetation_in(|| climate.at(terrain, pos), false, 0);
        }
        if face.normal.y == 0
            && matches!(
                terrain.block(pos + IVec3::Y),
                block::SNOW | block::SNOW_BLOCK
            )
        {
            tile = 68;
            tint = [1.; 3];
            mode = 0.;
        }
    }
    Some((tile, tint, mode))
}

/// Registry textures stored negative are mirrored along U.
fn flipped_u(id: u8, state: u8, normal: IVec3) -> bool {
    let side = match normal {
        IVec3::NEG_Y => 0,
        IVec3::Y => 1,
        IVec3::NEG_Z => 2,
        IVec3::Z => 3,
        IVec3::NEG_X => 4,
        _ => 5,
    };
    crate::registry::block(id).is_some_and(|b| b.textures[usize::from(state & 15)][side] < 0)
}

impl Mesh {
    pub fn upload_bytes(&self) -> usize {
        std::mem::size_of_val(self.vertices.as_slice())
            + std::mem::size_of_val(self.indices.as_slice())
    }

    pub fn split_water(&self) -> (Mesh, Mesh) {
        let mut opaque = Mesh::default();
        let mut water = Mesh::default();
        let mut remap = vec![u32::MAX; self.vertices.len()];
        for triangle in self.indices.as_chunks::<3>().0 {
            let dst = if drawn_with_water(self.vertices[triangle[0] as usize].mode) {
                &mut water
            } else {
                &mut opaque
            };
            for &index in triangle {
                let mapped = &mut remap[index as usize];
                if *mapped == u32::MAX {
                    *mapped = dst.vertices.len() as u32;
                    dst.vertices.push(self.vertices[index as usize]);
                }
                dst.indices.push(*mapped);
            }
        }
        (opaque, water)
    }
    /// Moves the triangles drawn in `mode` into a mesh of their own.
    pub fn take_mode(&mut self, mode: f32) -> Mesh {
        let mut taken = Mesh::default();
        if !self.vertices.iter().any(|vertex| vertex.mode == mode) {
            return taken;
        }
        let mut kept = Vec::with_capacity(self.indices.len());
        let mut moved = std::collections::HashMap::new();
        for triangle in self.indices.as_chunks::<3>().0 {
            if triangle
                .iter()
                .all(|&i| self.vertices[i as usize].mode == mode)
            {
                for &i in triangle {
                    let index = *moved.entry(i).or_insert_with(|| {
                        taken.vertices.push(self.vertices[i as usize]);
                        taken.vertices.len() as u32 - 1
                    });
                    taken.indices.push(index);
                }
            } else {
                kept.extend_from_slice(triangle);
            }
        }
        self.indices = kept;
        taken
    }

    pub fn append(&mut self, other: Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(other.vertices);
        self.indices
            .extend(other.indices.into_iter().map(|i| i + base));
    }

    pub fn build(terrain: &Terrain) -> Self {
        let mut mesh = Self::default();
        for &key in terrain.chunks.keys() {
            mesh.append_chunk(terrain, key);
        }
        mesh
    }

    #[cfg(test)]
    pub fn build_chunk(terrain: &Terrain, key: ChunkPos) -> Self {
        let mut mesh = Self::default();
        mesh.append_chunk(terrain, key);
        mesh
    }

    /// The blocks of one 16-block section of a column.
    #[cfg(test)]
    pub fn build_section(terrain: &Terrain, key: ChunkPos, section: usize) -> Self {
        let mut mesh = Self::default();
        mesh.append_chunk_cancellable(
            terrain,
            key,
            section * 16..section * 16 + 16,
            &mut ColumnClimate::default(),
            &|| false,
        );
        mesh
    }

    fn append_chunk(&mut self, terrain: &Terrain, key: ChunkPos) {
        self.append_chunk_cancellable(
            terrain,
            key,
            0..CHUNK_HEIGHT,
            &mut ColumnClimate::default(),
            &|| false,
        );
    }

    /// Meshes the blocks of `ys` in a column. Checks between block columns, so
    /// invalidated jobs release snapshots promptly.
    fn append_chunk_cancellable(
        &mut self,
        terrain: &Terrain,
        (cx, cz): ChunkPos,
        ys: std::ops::Range<usize>,
        climate: &mut ColumnClimate,
        cancelled: &impl Fn() -> bool,
    ) -> GreedyStats {
        let mut stats = GreedyStats::default();
        let Some(chunk) = terrain.chunks.get(&(cx, cz)) else {
            return stats;
        };
        // Faces beside a coloured light take its colour corner by corner, so they are not
        // merged: where one is near, the sections are meshed block by block.
        climate.1 = light_colors().filter(|colors| {
            (ys.start / 16..ys.end.div_ceil(16))
                .any(|section| colors.near_section(terrain, (cx, cz), section))
        });
        let looks = looks::looks();
        let shaped = |id: u8| looks.as_deref().and_then(|looks| looks.shape(id));
        let greedy = terrain.lighting.greedy && climate.1.is_none();
        let models = block_models();
        let modelled = |id: u8| models.as_deref().and_then(|models| models.get(id));
        climate.2 = whole_leaves(terrain, (cx, cz), models.as_deref(), looks.as_deref());
        let mut rects = Vec::new();
        if greedy {
            assert!(
                ys.start.is_multiple_of(16) && ys.end.is_multiple_of(16),
                "whole sections"
            );
            for section in ys.start / 16..ys.end / 16 {
                if cancelled() {
                    return stats;
                }
                stats += greedy::append_section(
                    &mut rects,
                    terrain,
                    (cx, cz),
                    section,
                    climate,
                    models.as_deref(),
                );
            }
        }
        static OPAQUE: crate::content::Table<[bool; 256]> = crate::content::Table::new();
        let opaque =
            OPAQUE.get(|| std::array::from_fn(|id| block::material::is_opaque_cube(id as u8)));
        const X_STRIDE: usize = 16 * CHUNK_HEIGHT;
        let mesh = self;
        for x in 0..16 {
            for z in 0..16 {
                if cancelled() {
                    return stats;
                }
                let column = (x * 16 + z) as usize * CHUNK_HEIGHT;
                let interior = (1..15).contains(&x) && (1..15).contains(&z);
                for (y, &id) in chunk.block[column + ys.start..column + ys.end]
                    .iter()
                    .enumerate()
                    .map(|(offset, id)| (ys.start + offset, id))
                {
                    if id == block::AIR
                        || id == block::PISTON_MOVING
                        || greedy && greedy::mergeable(id) && modelled(id).is_none()
                    {
                        continue;
                    }
                    // These cubes have only boundary faces. Skip the model path
                    // when direct reads in this chunk show every face is hidden.
                    let index = column + y;
                    if interior
                        && (1..CHUNK_HEIGHT - 1).contains(&y)
                        && is_common_terrain_cube(id)
                        && modelled(id).is_none()
                        && [1, CHUNK_HEIGHT, X_STRIDE].into_iter().all(|stride| {
                            opaque[usize::from(chunk.block[index - stride])]
                                && opaque[usize::from(chunk.block[index + stride])]
                        })
                    {
                        continue;
                    }
                    // Liquid inside a body of it shows no face: the Far Lands flood
                    // thousands of such cells a chunk. `liquid_block` has the rule.
                    if interior && (1..CHUNK_HEIGHT - 1).contains(&y) && fluid(id).is_some() {
                        let joined = |n: u8| n == block::ICE || fluid(n) == fluid(id);
                        if joined(chunk.block[index + 1])
                            && [
                                index - 1,
                                index - CHUNK_HEIGHT,
                                index + CHUNK_HEIGHT,
                                index - X_STRIDE,
                                index + X_STRIDE,
                            ]
                            .into_iter()
                            .all(|i| {
                                let n = chunk.block[i];
                                joined(n) || opaque[usize::from(n)]
                            })
                        {
                            continue;
                        }
                    }
                    let pos = IVec3::new(cx * 16 + x, y as i32, cz * 16 + z);
                    let state = chunk.metadata.get(index);
                    #[cfg(debug_assertions)]
                    let start = (mesh.vertices.len(), mesh.indices.len());
                    // A mod's block it gave a look where it stands is drawn so, and nothing else.
                    let look = (!chunk.looks.is_empty())
                        .then(|| chunk.looks.get(&(index as u16)))
                        .flatten();
                    if let Some(look) = look {
                        mesh.shaped_boxes(terrain, climate, pos, (id, state), &look.boxes);
                    } else if id > block::LAVA_STILL && crate::content::liquid(id).is_some() {
                        mesh.liquid_block(terrain, pos);
                    } else if let Some(shape) = shaped(id) {
                        mesh.shaped_block(terrain, climate, pos, (id, state), shape);
                    } else if let Some(model) = modelled(id) {
                        mesh.modelled_block(terrain, climate, pos, id, state, model);
                    } else if !crate::special_blocks::append(mesh, terrain, pos, id, state) {
                        if matches!(id, 63 | 68) {
                            crate::object_mesh::sign(mesh, terrain, pos, id, state);
                        } else if let Some((tile, mut tint)) = plant(id, state) {
                            if id == block::TALL_GRASS && state != 0 {
                                let hash = i64::from(
                                    pos.x
                                        .wrapping_mul(3129871)
                                        .wrapping_add(pos.z.wrapping_mul(6129781))
                                        .wrapping_add(pos.y),
                                );
                                let hash = hash
                                    .wrapping_mul(hash)
                                    .wrapping_mul(42317861)
                                    .wrapping_add(hash.wrapping_mul(11));
                                let sample = pos
                                    + IVec3::new(
                                        ((hash >> 14) & 31) as i32,
                                        0,
                                        ((hash >> 24) & 31) as i32,
                                    );
                                tint = terrain.vegetation(sample, false, 0);
                            }
                            // Only Block.tallGrass stands off its block's middle; a flower,
                            // a sapling or a mushroom is drawn in the middle of its own.
                            let offset = if id == block::TALL_GRASS {
                                tall_grass_offset(pos)
                            } else {
                                glam::Vec3::ZERO
                            };
                            mesh.crossed_plant(
                                pos,
                                offset,
                                tile,
                                tint,
                                terrain.brightness_sample(pos, id),
                            );
                        } else if id == block::SNOW {
                            mesh.block_box(
                                terrain,
                                climate,
                                pos,
                                id,
                                state,
                                BoundingBox {
                                    min: glam::DVec3::ZERO,
                                    max: glam::DVec3::new(1., f64::from((state & 7) + 1) / 8., 1.),
                                },
                            );
                        } else if matches!(
                            id,
                            block::SLAB
                                | block::WOOD_STAIR
                                | block::COBBLESTONE_STAIR
                                | block::CACTUS
                                | block::TRAPDOOR
                        ) {
                            for bb in crate::shapes::collision(pos, id, state) {
                                mesh.block_box(
                                    terrain,
                                    climate,
                                    pos,
                                    id,
                                    state,
                                    bb.offset(-pos.as_dvec3()),
                                );
                            }
                        } else if let Some(bb) = crate::shapes::selection(pos, id, state) {
                            mesh.block_box(
                                terrain,
                                climate,
                                pos,
                                id,
                                state,
                                bb.offset(-pos.as_dvec3()),
                            );
                        } else if matches!(
                            id,
                            block::WATER_MOVING
                                | block::WATER_STILL
                                | block::LAVA_MOVING
                                | block::LAVA_STILL
                        ) {
                            mesh.liquid_block(terrain, pos);
                        }
                    }
                    #[cfg(debug_assertions)]
                    mesh.set_prism_attributes(terrain, pos, id, state, start);
                }
            }
        }
        greedy::emit_rects(mesh, &mut climate.3, terrain, (cx, cz), &rects);
        stats
    }

    #[cfg(debug_assertions)]
    fn set_prism_attributes(
        &mut self,
        terrain: &Terrain,
        cell: IVec3,
        id: u8,
        state: u8,
        (first_vertex, first_index): (usize, usize),
    ) {
        // Only a shader pack's terrain reads these, and it turns greedy meshing off and
        // remeshes everything when it is loaded (`App::sync_debug_shaders`).
        if terrain.lighting.greedy || first_index == self.indices.len() {
            return;
        }
        let own_light = terrain.prism_light(cell).unwrap_or_default();
        let vertices = &mut self.vertices[first_vertex..];
        for triangle in self.indices[first_index..].as_chunks::<3>().0 {
            let indices = triangle.map(|index| index as usize - first_vertex);
            let [a, b, c] = indices.map(|index| {
                let v = &vertices[index];
                glam::Vec3::from_array(v.position) + glam::Vec3::from_array(v.position_low)
            });
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let face = normal.round().as_ivec3();
            let adjacent = if face.abs().element_sum() == 1 {
                cell + face
            } else {
                cell
            };
            let face_light = terrain.prism_light(adjacent).unwrap_or_default();
            let block_light = own_light[0]
                .max(face_light[0])
                .max(crate::lighting::properties(id).emission);
            let sky_light = own_light[1].max(face_light[1]);
            // SEUS removes the directional factors baked by the legacy renderer.
            // Pass those factors with the tint, and send light levels separately.
            let directional = if normal.y < -0.85 {
                0.5
            } else if normal.x.abs() > 0.85 {
                0.6
            } else if normal.z.abs() > 0.85 {
                0.8
            } else {
                1.
            };
            for index in indices {
                let vertex = &mut vertices[index];
                // Adjacent triangles of a quad share the same flat attributes.
                if vertex.prism.color[3] != 0 {
                    continue;
                }
                let [u, v] = vertex.uv;
                // A grass side's tint belongs to its overlay, and a sign's is
                // the brightness the pack works out from the light levels.
                let tint = if vertex.mode == 1. || vertex.mode == 14. {
                    [1.; 3]
                } else {
                    vertex.tint
                };
                let [r, g, b] = tint.map(|c| (c * directional * 255.).round() as u8);
                // Captured block models (torches, fire, doors, rails) and
                // portals already address the whole atlas, and a sign its
                // whole skin layer. Every other mode addresses one tile.
                let atlas_uv = if vertex.mode == 14. {
                    [u.clamp(0., 0.9999), v.clamp(0., 0.9999)]
                } else if vertex.mode == 16. || vertex.mode == 19. {
                    [u, v]
                } else {
                    atlas_uv(vertex.atlas_tile(), u.min(0.9999), v.min(0.9999))
                };
                vertex.prism = PrismVertex {
                    atlas_uv,
                    normal: normal
                        .extend(0.)
                        .to_array()
                        .map(|n| (n * 127.).round() as i8),
                    color: [r, g, b, 255],
                    light: [block_light, sky_light].map(|level| 8 + 16 * level),
                    padding: [0; 2],
                    // The metadata rides in sixteenths, which a float holds
                    // exactly; the pack's vertex stage takes the two apart. It is
                    // the metadata as drawn (`plain_look`): a leaf's decay flags
                    // change without a remesh (`same_look`), so the pack sees only
                    // the kind of tree. The id stays the block's own.
                    material: f32::from(id) + f32::from(plain_look((id, state)).1 & 15) / 16.,
                };
            }
        }
    }

    #[cfg(test)]
    fn water_block(&mut self, terrain: &Terrain, pos: IVec3) {
        self.liquid_block(terrain, pos);
    }
    fn liquid_block(&mut self, terrain: &Terrain, pos: IVec3) {
        let kind = fluid(terrain.block(pos));
        let same = |id| fluid(id) == kind;
        let (still_tile, flowing_tile, mode) = liquid_look(kind.unwrap_or(block::WATER_MOVING));
        // BlockFluid.shouldSideBeRendered: never against its own kind or ice, and the
        // top even under a solid block.
        let neighbors = FACES
            .each_ref()
            .map(|face| terrain.block(pos + face.normal));
        let hidden = |face: &Face, neighbor: u8| {
            same(neighbor)
                || neighbor == block::ICE
                || face.normal.y <= 0 && block::material::is_opaque_cube(neighbor)
        };
        if FACES.iter().zip(neighbors).all(|(face, n)| hidden(face, n)) {
            return;
        }
        let height = |x: i32, z: i32| -> f32 {
            let (mut sum, mut weight) = (0_f32, 0_f32);
            for dx in [0, -1] {
                for dz in [0, -1] {
                    let p = pos + IVec3::new(x + dx, 0, z + dz);
                    if same(terrain.block(p + IVec3::Y)) {
                        return 1.;
                    }
                    let (id, meta) = terrain.block_state(p);
                    if same(id) {
                        let level = if meta >= 8 { 0 } else { meta };
                        let h = f32::from(level + 1) / 9.;
                        if meta == 0 || meta >= 8 {
                            sum += h * 10.;
                            weight += 10.;
                        }
                        sum += h;
                        weight += 1.;
                    } else if !crate::registry::block(id).is_some_and(|b| b.solid) {
                        sum += 1.;
                        weight += 1.;
                    }
                }
            }
            1. - sum / weight.max(1.)
        };
        let heights = [height(0, 0), height(1, 0), height(1, 1), height(0, 1)];
        let flow = crate::movement_environment::flow(terrain, pos);
        let moving = flow.x != 0. || flow.z != 0.;
        let angle = (flow.z.atan2(flow.x) - std::f64::consts::FRAC_PI_2) as f32;
        let (s, c) = crate::geometry::mc_sin_cos(angle);
        for (face, neighbor) in FACES.iter().zip(neighbors) {
            if hidden(face, neighbor) {
                continue;
            }
            // BlockFluid.getBlockBrightness: the brighter of a cell and the one above it;
            // the top face asks for the liquid's own cell.
            let lit = if face.normal.y > 0 {
                pos
            } else {
                pos + face.normal
            };
            let light = crate::lighting::max_sample(
                terrain.brightness_sample(lit, 0),
                terrain.brightness_sample(lit + IVec3::Y, 0),
            );
            let tile = if face.normal.y < 0 || (face.normal.y > 0 && !moving) {
                still_tile
            } else {
                flowing_tile
            };
            let (shade, tile) = Vertex::gpu_lit(face.shade, [light; 4], tile);
            let base = self.vertices.len() as u32;
            for corner in face.corners {
                let [x, mut y, z] = corner;
                if y > 0. {
                    y = heights[match (x as i32, z as i32) {
                        (0, 0) => 0,
                        (1, 0) => 1,
                        (1, 1) => 2,
                        _ => 3,
                    }];
                }
                let uv = if face.normal.y > 0 {
                    if moving {
                        let u = x - 0.5;
                        let v = z - 0.5;
                        // RenderBlocks centers flowing UVs between four repeated
                        // 16-pixel sprites, with an eight-pixel rotation radius.
                        [1. + u * c + v * s, 1. + v * c - u * s]
                    } else {
                        [x, z]
                    }
                } else if face.normal.y < 0 {
                    [x, z]
                } else {
                    let u = match face.normal {
                        IVec3::X => z,
                        IVec3::NEG_X => 1. - z,
                        IVec3::Z => 1. - x,
                        _ => x,
                    };
                    [u.min(15.99 / 16.), (1. - y).min(15.99 / 16.)]
                };
                self.vertices.push(Vertex {
                    #[cfg(debug_assertions)]
                    prism: Default::default(),
                    position_low: [0.; 3],
                    position: (pos.as_vec3() + glam::Vec3::new(x, y, z)).to_array(),
                    uv,
                    tint: [1.; 3],
                    shade,
                    mode,
                    tile,
                });
            }
            self.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    fn block_box(
        &mut self,
        terrain: &Terrain,
        climate: &mut ColumnClimate,
        pos: IVec3,
        id: u8,
        state: u8,
        bb: BoundingBox,
    ) {
        self.styled_box(terrain, climate, pos, id, state, bb, None, 0);
    }

    /// `block_box` with every face on `tile`, if one is given, and its texture turned by
    /// `turns` quarter turns.
    #[allow(clippy::too_many_arguments)]
    fn styled_box(
        &mut self,
        terrain: &Terrain,
        climate: &mut ColumnClimate,
        pos: IVec3,
        id: u8,
        state: u8,
        bb: BoundingBox,
        tile_override: Option<u16>,
        turns: u8,
    ) {
        for face in &FACES {
            let axis = if face.normal.x != 0 {
                0
            } else if face.normal.y != 0 {
                1
            } else {
                2
            };
            let positive = face.normal[axis] > 0;
            let boundary = if positive {
                (bb.max[axis] - 1.).abs() < 1e-9
            } else {
                bb.min[axis].abs() < 1e-9
            };
            if boundary && !face_visible(id, terrain.block(pos + face.normal)) {
                continue;
            }
            let Some((tile, tint, mode)) = face_material(terrain, climate, pos, id, state, face)
            else {
                continue;
            };
            let covered = boundary
                && climate.2
                && id != block::LEAVES
                && !drawn_with_water(mode)
                && terrain.block(pos + face.normal) == block::LEAVES;
            let tile = tile_override.unwrap_or(tile);
            let base = self.vertices.len() as u32;
            let light = terrain.face_light_corners(pos, id, face.normal, &face.corners, !boundary);
            let flip = flipped_u(id, state, face.normal);
            for (corner, samples) in face.corners.into_iter().zip(light) {
                let p = bb.min.as_vec3() + glam::Vec3::from_array(corner) * bb.size().as_vec3();
                let mut uv = face_uv(face.normal, p);
                if flip {
                    uv[0] = 1. - uv[0];
                }
                for _ in 0..turns & 3 {
                    uv = [uv[1], 1. - uv[0]];
                }
                let (mut shade, mut packed) = Vertex::gpu_lit(face.shade, samples, u32::from(tile));
                let mut tint = tint;
                // BetterLight: the corner's colour gives way to the lights that touch it.
                // The grass block's tinted sides are left as they are.
                if mode == 0.
                    && let Some(colors) = &climate.1
                    && let Some((glow, share)) = colors.glow(terrain, pos, p)
                {
                    if share >= 1. {
                        // The light's own colour whatever the hour: full light, by the GPU.
                        tint = glow.map(|channel| channel.min(1.));
                        (shade, packed) = Vertex::gpu_lit(1., [0xF0; 4], u32::from(tile));
                    } else {
                        // Part of it still follows the sky: baked now, and again when the
                        // sky's light changes.
                        let lit = face.shade
                            * crate::lighting::sample_brightness(
                                samples,
                                terrain.lighting.sky_subtracted,
                                terrain.lighting.dimension,
                            );
                        tint = std::array::from_fn(|channel| {
                            (tint[channel] * lit * (1. - share) + glow[channel] * share).min(1.)
                        });
                        (shade, packed) = (1., u32::from(tile));
                    }
                }
                self.vertices.push(Vertex {
                    #[cfg(debug_assertions)]
                    prism: Default::default(),
                    position_low: [0.; 3],
                    position: (pos.as_vec3() + p).to_array(),
                    uv,
                    tint,
                    shade,
                    mode,
                    tile: packed,
                });
            }
            self.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            if covered {
                let vertices = self.vertices.split_off(base as usize);
                self.indices.truncate(self.indices.len() - 6);
                let base = climate.3.vertices.len() as u32;
                climate.3.vertices.extend(vertices);
                (climate.3.indices).extend([0, 1, 2, 0, 2, 3].map(|corner| base + corner));
            }
        }
    }

    /// A cube drawn as a mod's model has it (`BlockModel`).
    fn modelled_block(
        &mut self,
        terrain: &Terrain,
        climate: &mut ColumnClimate,
        pos: IVec3,
        id: u8,
        state: u8,
        model: &BlockModel,
    ) {
        // RenderUtils.blockHasVisibleSide: a side shows unless an opaque cube or the same
        // block is against it.
        if model.hide_enclosed
            && FACES.iter().all(|face| {
                let neighbor = terrain.block(pos + face.normal);
                neighbor == id || block::material::is_opaque_cube(neighbor)
            })
        {
            return;
        }
        let hash = position_hash(pos);
        let tile_override = model.tiles[usize::from(state & 15)];
        if model.cube {
            // uvRotate: MathHelper.floor_float of 0 to 3.5.
            let turns = if model.rotate {
                (hash_fraction(hash, 4) * 3.5) as u8
            } else {
                0
            };
            self.styled_box(
                terrain,
                climate,
                pos,
                id,
                state,
                BoundingBox {
                    min: glam::DVec3::ZERO,
                    max: glam::DVec3::ONE,
                },
                tile_override,
                turns,
            );
        }
        let Some(cross) = model.cross else {
            return;
        };
        let (own_tile, mut tint, _) = material(id, state, &FACES[2]);
        if id == block::LEAVES {
            tint = terrain.vegetation_in(|| climate.at(terrain, pos), true, state);
        } else if id == block::GRASS {
            tint = terrain.vegetation_in(|| climate.at(terrain, pos), false, 0);
        }
        let tint = tint.map(|channel| channel * cross.shade.clamp(0., 1.));
        let (shade, tile) = Vertex::gpu_lit(
            1.,
            [terrain.brightness_sample(pos, id); 4],
            u32::from(cross.tiles[usize::from(state & 15)].unwrap_or(own_tile)),
        );
        // From the block's own corner.
        let center = glam::Vec3::splat(0.5)
            + glam::Vec3::new(
                (hash_fraction(hash, 16) - 0.5) * cross.jitter[0],
                (hash_fraction(hash, 20) - 0.5) * cross.jitter[1],
                (hash_fraction(hash, 24) - 0.5) * cross.jitter[2],
            );
        let (u0, u1) = if hash_fraction(hash, 8) < 0.5 {
            (1., 0.)
        } else {
            (0., 1.)
        };
        let (v0, v1) = if hash_fraction(hash, 4) < 0.5 {
            (1., 0.)
        } else {
            (0., 1.)
        };
        let (low, high) = (center - cross.size, center + cross.size);
        // RenderUtils.renderCrossedQuads: each diagonal from both sides.
        for [(ax, az), (bx, bz)] in [
            [(high.x, high.z), (low.x, low.z)],
            [(low.x, high.z), (high.x, low.z)],
            [(low.x, low.z), (high.x, high.z)],
            [(high.x, low.z), (low.x, high.z)],
        ] {
            let base = self.vertices.len() as u32;
            for (position, uv) in [
                ([ax, high.y, az], [u0, v0]),
                ([ax, low.y, az], [u0, v1]),
                ([bx, low.y, bz], [u1, v1]),
                ([bx, high.y, bz], [u1, v0]),
            ] {
                // The block's own corner is exact however far from the origin it is; the
                // rest, which is not a whole number, is kept apart from it.
                self.vertices.push(Vertex {
                    #[cfg(debug_assertions)]
                    prism: Default::default(),
                    position_low: position,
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

    /// RenderBlocks.renderCrossedSquares: two planes corner to corner, 0.45 either side of
    /// the block's middle, moved `offset` from it.
    fn crossed_plant(
        &mut self,
        pos: IVec3,
        offset: glam::Vec3,
        tile: u32,
        tint: [f32; 3],
        sample: u8,
    ) {
        let (shade, tile) = Vertex::gpu_lit(1., [sample; 4], tile);
        for corners in [
            [[0., 0., 0.], [1., 0., 1.], [1., 1., 1.], [0., 1., 0.]],
            [[1., 0., 0.], [0., 0., 1.], [0., 1., 1.], [1., 1., 0.]],
        ] {
            for order in [[0, 1, 2, 3], [1, 0, 3, 2]] {
                let base = self.vertices.len() as u32;
                for (index, uv) in order
                    .into_iter()
                    .zip([[0., 1.], [1., 1.], [1., 0.], [0., 0.]])
                {
                    self.vertices.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position_low: [0.; 3],
                        position: (pos.as_vec3() + {
                            let mut p = glam::Vec3::from_array(corners[index]);
                            p.x = 0.5 + (p.x - 0.5) * 0.9;
                            p.z = 0.5 + (p.z - 0.5) * 0.9;
                            p + offset
                        })
                        .to_array(),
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

/// RenderBlocks.renderBlockReed: tall grass, whichever of its three kinds, is drawn off the
/// middle of its block by a hash of where it is: up to a quarter of a block along x and z,
/// and up to a fifth of a block into the ground. The numbers are Beta's, step for step.
pub(crate) fn tall_grass_offset(pos: IVec3) -> glam::Vec3 {
    // (long)(x * 3129871) ^ (long)z * 116129781L ^ (long)y: x wraps as an int, z does not.
    let hash = i64::from(pos.x.wrapping_mul(3129871))
        ^ i64::from(pos.z).wrapping_mul(116129781)
        ^ i64::from(pos.y);
    let hash = hash
        .wrapping_mul(hash)
        .wrapping_mul(42317861)
        .wrapping_add(hash.wrapping_mul(11));
    let part = |shift: u32| f64::from((hash >> shift & 15) as f32 / 15.);
    glam::DVec3::new(
        (part(16) - 0.5) * 0.5,
        (part(20) - 1.) * 0.2,
        (part(24) - 0.5) * 0.5,
    )
    .as_vec3()
}

pub(crate) fn plant(id: u8, state: u8) -> Option<(u32, [f32; 3])> {
    let tile = match id {
        block::TALL_GRASS => match state {
            0 => 55,
            2 => 56,
            _ => 39,
        },
        block::DEAD_BUSH => 55,
        block::SAPLING => match state & 3 {
            1 => 63,
            2 => 79,
            _ => 15,
        },
        block::DANDELION => 13,
        block::POPPY => 12,
        block::BROWN_MUSHROOM => 29,
        block::RED_MUSHROOM => 28,
        block::SUGAR_CANES => 73,
        block::WHEAT => 88 + u32::from(state.min(7)),
        // A mod's plant.
        _ => match crate::content::kind(id) {
            Some(kind)
                if matches!(
                    kind.shape,
                    crate::content::Shape::Cross
                        | crate::content::Shape::Torch
                        | crate::content::Shape::Pane
                ) =>
            {
                u32::from(kind.tiles[usize::from(state & 15)][0])
            }
            _ => return None,
        },
    };
    Some((
        tile,
        if id == block::TALL_GRASS && state != 0 {
            [0.57, 0.79, 0.32]
        } else {
            [1.; 3]
        },
    ))
}

// BlockChest.getBlockTexture: Beta chests use terrain atlas halves, not tile entities.
fn chest_texture(t: &Terrain, p: IVec3, normal: IVec3) -> u16 {
    if normal.y != 0 {
        return 25;
    }
    let north = p + IVec3::NEG_Z;
    let south = p + IVec3::Z;
    let west = p + IVec3::NEG_X;
    let east = p + IVec3::X;
    let chest = |q| t.block(q) == block::CHEST;
    let opaque = |q| block::material::is_opaque_cube(t.block(q));
    if chest(north) || chest(south) {
        if normal.z != 0 {
            return 26;
        }
        let other = if chest(north) { north } else { south };
        let mut front = IVec3::X;
        if (opaque(east) || opaque(other + IVec3::X)) && !opaque(west) && !opaque(other - IVec3::X)
        {
            front = IVec3::NEG_X;
        }
        let mut half = if chest(north) { -1 } else { 0 };
        if normal == IVec3::NEG_X {
            half = -1 - half;
        }
        ((if normal == front { 42 } else { 58 }) + half) as u16
    } else if chest(west) || chest(east) {
        if normal.x != 0 {
            return 26;
        }
        let other = if chest(west) { west } else { east };
        let mut front = IVec3::Z;
        if (opaque(south) || opaque(other + IVec3::Z))
            && !opaque(north)
            && !opaque(other - IVec3::Z)
        {
            front = IVec3::NEG_Z;
        }
        let mut half = if chest(west) { -1 } else { 0 };
        if normal == IVec3::Z {
            half = -1 - half;
        }
        ((if normal == front { 42 } else { 58 }) + half) as u16
    } else {
        let mut front = IVec3::Z;
        if opaque(south) && !opaque(north) {
            front = IVec3::NEG_Z;
        }
        if opaque(west) && !opaque(east) {
            front = IVec3::X;
        }
        if opaque(east) && !opaque(west) {
            front = IVec3::NEG_X;
        }
        if normal == front { 27 } else { 26 }
    }
}

#[cfg(test)]
mod tests;
