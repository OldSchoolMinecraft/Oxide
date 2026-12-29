//! Binary greedy meshing of plain opaque cubes in one 16-block section.
//!
//! Opaque cells are kept as bit columns along each axis, so a face is visible
//! where a cube's bit is set and the next bit along the normal is clear. Faces
//! in one slice are then merged into rectangles when every merged face has the
//! same tile, tint, mode, mirroring and light at all four corners. Faces whose
//! corners differ (smooth lighting gradients) stay single, byte for byte as the
//! per-block path emits them, so merging never changes a face's texture, tint
//! or light. Rectangle edges are split where other faces' corners touch them,
//! so the merged surface stays watertight (`emit_rects`).
use super::{ColumnClimate, FACES, Face, Mesh, Vertex, face_material, face_uv, flipped_u};
use crate::{block, chunk::CHUNK_HEIGHT, terrain::Terrain};
use glam::{IVec3, Vec3};
use std::sync::OnceLock;

/// Cubes drawn as six unit faces whose look depends only on the block, its
/// metadata and the face (grass under snow aside, which `face_material` reads),
/// so equal neighbours can share one quad. Everything else keeps its own path.
const CANDIDATES: [u8; 37] = [
    block::STONE,
    block::GRASS,
    block::DIRT,
    block::COBBLESTONE,
    block::WOOD,
    block::BEDROCK,
    block::SAND,
    block::GRAVEL,
    block::GOLD_ORE,
    block::IRON_ORE,
    block::COAL_ORE,
    block::LOG,
    block::SPONGE,
    block::LAPIS_ORE,
    block::LAPIS_BLOCK,
    block::DISPENSER,
    block::SANDSTONE,
    block::NOTE_BLOCK,
    block::WOOL,
    block::GOLD_BLOCK,
    block::IRON_BLOCK,
    block::DOUBLE_SLAB,
    block::BRICK,
    block::TNT,
    block::BOOKSHELF,
    block::MOSSY_COBBLESTONE,
    block::OBSIDIAN,
    block::DIAMOND_ORE,
    block::DIAMOND_BLOCK,
    block::CRAFTING_TABLE,
    block::FURNACE,
    block::FURNACE_LIT,
    block::REDSTONE_ORE,
    block::REDSTONE_ORE_LIT,
    block::SNOW_BLOCK,
    block::CLAY,
    block::NETHERRACK,
];

/// Whether `id` is meshed here rather than block by block.
pub(super) fn mergeable(id: u8) -> bool {
    static TABLE: OnceLock<[bool; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [false; 256];
        for id in CANDIDATES {
            table[usize::from(id)] = block::material::is_opaque_cube(id);
        }
        table
    })[usize::from(id)]
}

/// Plain-cube faces found and the rectangles they merged into, for profiling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GreedyStats {
    pub faces: u32,
    pub quads: u32,
}
impl std::ops::AddAssign for GreedyStats {
    fn add_assign(&mut self, other: Self) {
        self.faces += other.faces;
        self.quads += other.quads;
    }
}

/// Everything that must match for two faces to share a quad. Tints compare by
/// bits, so merged faces keep exactly the colour each would have had.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct FaceKey {
    tile: u16,
    mode: u32,
    tint: [u32; 3],
    flip: bool,
    light: [u8; 4],
    /// False when the four corners are lit differently: drawn alone.
    uniform: bool,
}

const PAD: usize = 18;

/// Bit columns of a padded 18³ block: index `[a * 18 + b]`, bit = coordinate
/// along the column's axis, all offset by one so neighbours fit at 0 and 17.
struct Columns {
    /// Along X, indexed by (y, z).
    x: [u32; PAD * PAD],
    /// Along Y, indexed by (x, z).
    y: [u32; PAD * PAD],
    /// Along Z, indexed by (y, x).
    z: [u32; PAD * PAD],
}
impl Columns {
    fn new() -> Self {
        Self {
            x: [0; PAD * PAD],
            y: [0; PAD * PAD],
            z: [0; PAD * PAD],
        }
    }
    /// Marks padded cell (px, py, pz).
    fn set(&mut self, px: usize, py: usize, pz: usize) {
        self.x[py * PAD + pz] |= 1 << px;
        self.y[px * PAD + pz] |= 1 << py;
        self.z[py * PAD + px] |= 1 << pz;
    }
}

/// One merged rectangle of equal faces, emitted once the rest of the column
/// is meshed so its edges can match every vertex beside them.
pub(super) struct Rect {
    /// World cell of the first face.
    pos: IVec3,
    direction: u8,
    size: Vec3,
    key: FaceKey,
    /// Corner light; all equal unless the rectangle is a single face.
    corners: [[u8; 4]; 4],
    /// Whole leaves are against all of it, and cover it.
    covered: bool,
    #[cfg(debug_assertions)]
    id: u8,
}

/// Finds the merged rectangles of `section`'s plain cubes in column `key`.
pub(super) fn append_section(
    rects: &mut Vec<Rect>,
    terrain: &Terrain,
    (cx, cz): crate::terrain::ChunkPos,
    section: usize,
    climate: &mut ColumnClimate,
    models: Option<&super::BlockModels>,
) -> GreedyStats {
    let mut stats = GreedyStats::default();
    let Some(chunk) = terrain.chunks.get(&(cx, cz)) else {
        return stats;
    };
    let opaque_table = opaque_table();
    let base_y = section * 16;
    let column = |x: usize, z: usize| (x * 16 + z) * CHUNK_HEIGHT;

    let mut opaque = Columns::new();
    let mut cubes = Columns::new();
    let mut any = false;
    for x in 0..16 {
        for z in 0..16 {
            let ids = &chunk.block[column(x, z) + base_y..][..16];
            for (y, &id) in ids.iter().enumerate() {
                if opaque_table[usize::from(id)] {
                    opaque.set(x + 1, y + 1, z + 1);
                    // A cube a mod draws its own way keeps to the block-by-block path.
                    if mergeable(id) && models.is_none_or(|models| models.get(id).is_none()) {
                        cubes.set(x + 1, y + 1, z + 1);
                        any = true;
                    }
                }
            }
        }
    }
    if !any {
        return stats;
    }
    // Neighbouring cells, only across faces: edges and corners hide nothing.
    for (dy, py) in [(-1_i32, 0_usize), (16, 17)] {
        let y = base_y as i32 + dy;
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            continue;
        }
        for x in 0..16 {
            for z in 0..16 {
                if opaque_table[usize::from(chunk.block[column(x, z) + y as usize])] {
                    opaque.set(x + 1, py, z + 1);
                }
            }
        }
    }
    for (side, (dx, dz)) in [(-1, 0), (1, 0), (0, -1), (0, 1)].into_iter().enumerate() {
        // An unloaded neighbour reads as air, as `Terrain::block` does.
        let Some(next) = terrain.chunks.get(&(cx + dx, cz + dz)) else {
            continue;
        };
        for i in 0..16 {
            // The neighbour's facing edge: x = 15 for the -X side, and so on.
            let (x, z, px, pz) = match side {
                0 => (15, i, 0, i + 1),
                1 => (0, i, 17, i + 1),
                2 => (i, 15, i + 1, 0),
                _ => (i, 0, i + 1, 17),
            };
            let ids = &next.block[column(x, z) + base_y..][..16];
            for (y, &id) in ids.iter().enumerate() {
                if opaque_table[usize::from(id)] {
                    opaque.set(px, y + 1, pz);
                }
            }
        }
    }

    let origin = IVec3::new(cx * 16, base_y as i32, cz * 16);
    let mut scratch = Slice::new();
    for (direction, face) in FACES.iter().enumerate() {
        // Collect this direction's visible faces as one 16×16 plane per slice.
        let mut planes = [[0_u16; 16]; 16];
        let (cubes, opaque) = match direction / 2 {
            0 => (&cubes.x, &opaque.x),
            1 => (&cubes.y, &opaque.y),
            _ => (&cubes.z, &opaque.z),
        };
        let positive = direction % 2 == 0;
        let mut found = false;
        // `b` indexes the column array and each plane's rows alike.
        #[allow(clippy::needless_range_loop)]
        for b in 0..16 {
            for c in 0..16 {
                let i = (b + 1) * PAD + c + 1;
                let blocked = if positive {
                    opaque[i] >> 1
                } else {
                    opaque[i] << 1
                };
                let mut bits = (cubes[i] & !blocked) >> 1;
                while bits != 0 {
                    let s = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    planes[s][b] |= 1 << c;
                    found = true;
                }
            }
        }
        if !found {
            continue;
        }
        for (s, plane) in planes.iter().enumerate() {
            if plane.iter().all(|&row| row == 0) {
                continue;
            }
            stats += scratch.mesh_plane(
                rects, terrain, chunk, climate, origin, direction, face, s, *plane,
            );
        }
    }
    stats
}

fn opaque_table() -> &'static [bool; 256] {
    static TABLE: crate::content::Table<[bool; 256]> = crate::content::Table::new();
    TABLE.get(|| std::array::from_fn(|id| block::material::is_opaque_cube(id as u8)))
}

/// Section-local cell of (slice, row, column) in a plane of `direction`.
fn cell(direction: usize, s: usize, b: usize, c: usize) -> IVec3 {
    let [s, b, c] = [s, b, c].map(|v| v as i32);
    match direction / 2 {
        0 => IVec3::new(s, b, c),
        1 => IVec3::new(b, s, c),
        _ => IVec3::new(c, b, s),
    }
}

/// Quad size for `rows` × `columns` faces of `direction`.
fn extent(direction: usize, rows: usize, columns: usize) -> Vec3 {
    let [r, c] = [rows, columns].map(|v| v as f32);
    match direction / 2 {
        0 => Vec3::new(1., r, c),
        1 => Vec3::new(r, 1., c),
        _ => Vec3::new(c, r, 1.),
    }
}

/// Per-plane face data, reused across planes to avoid allocation.
struct Slice {
    keys: [FaceKey; 256],
    corners: [[[u8; 4]; 4]; 256],
}
impl Slice {
    fn new() -> Self {
        Self {
            keys: [FaceKey::default(); 256],
            corners: [[[0; 4]; 4]; 256],
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_plane(
        &mut self,
        rects: &mut Vec<Rect>,
        terrain: &Terrain,
        chunk: &crate::chunk::Chunk,
        climate: &mut ColumnClimate,
        origin: IVec3,
        direction: usize,
        face: &Face,
        s: usize,
        mut plane: [u16; 16],
    ) -> GreedyStats {
        let mut stats = GreedyStats::default();
        // Resolve every visible face's material and light once. Rows are
        // indexed because skipped faces clear their bit as they go.
        #[allow(clippy::needless_range_loop)]
        for b in 0..16 {
            let mut bits = plane[b];
            while bits != 0 {
                let c = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let local = cell(direction, s, b, c);
                let pos = origin + local;
                let index =
                    (local.x as usize * 16 + local.z as usize) * CHUNK_HEIGHT + pos.y as usize;
                let id = chunk.block[index];
                let state = chunk.metadata.get(index);
                let slot = b * 16 + c;
                stats.faces += 1;
                // Only Fast leaves skip faces, and leaves are never mergeable.
                let Some((tile, tint, mode)) =
                    face_material(terrain, climate, pos, id, state, face)
                else {
                    plane[b] &= !(1 << c);
                    continue;
                };
                let light = terrain.face_light_corners(pos, id, face.normal, &face.corners, false);
                self.corners[slot] = light;
                self.keys[slot] = FaceKey {
                    tile,
                    mode: mode.to_bits(),
                    tint: tint.map(f32::to_bits),
                    flip: flipped_u(id, state, face.normal),
                    light: light[0],
                    uniform: light.iter().all(|corner| *corner == light[0]),
                };
            }
        }
        // Greedy rectangles: widen along the row with bit runs, then grow down
        // while the next row has the same run of equal faces.
        for b in 0..16 {
            while plane[b] != 0 {
                let c = plane[b].trailing_zeros() as usize;
                let key = self.keys[b * 16 + c];
                let (mut width, mut height) = (1, 1);
                if key.uniform {
                    while c + width < 16
                        && plane[b] & 1 << (c + width) != 0
                        && self.keys[b * 16 + c + width] == key
                    {
                        width += 1;
                    }
                    let run = (((1_u32 << width) - 1) << c) as u16;
                    while b + height < 16
                        && plane[b + height] & run == run
                        && self.keys[(b + height) * 16 + c..][..width]
                            .iter()
                            .all(|k| *k == key)
                    {
                        height += 1;
                    }
                    for row in &mut plane[b..b + height] {
                        *row &= !run;
                    }
                } else {
                    plane[b] &= !(1 << c);
                }
                let local = cell(direction, s, b, c);
                let covered = climate.2
                    && (b..b + height).all(|b| {
                        (c..c + width).all(|c| {
                            let pos = origin + cell(direction, s, b, c);
                            let next = pos + face.normal;
                            // Most are in this chunk: a look at the others takes a search.
                            let local = next - origin;
                            let id = if local.x & !15 == 0 && local.z & !15 == 0 && next.y & !127 == 0
                            {
                                chunk.block[(local.x as usize * 16 + local.z as usize)
                                    * CHUNK_HEIGHT
                                    + next.y as usize]
                            } else {
                                terrain.block(next)
                            };
                            id == block::LEAVES
                        })
                    });
                rects.push(Rect {
                    pos: origin + local,
                    direction: direction as u8,
                    size: extent(direction, height, width),
                    key,
                    corners: self.corners[b * 16 + c],
                    covered,
                    #[cfg(debug_assertions)]
                    id: chunk.block[(local.x as usize * 16 + local.z as usize) * CHUNK_HEIGHT
                        + (origin.y + local.y) as usize],
                });
                stats.quads += 1;
            }
        }
        stats
    }
}

#[cfg(test)]
thread_local! {
    /// Tests compare plain merged quads with per-block faces before edges are split.
    pub(super) static PLAIN_QUADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Integer vertex positions strictly inside a section, where an edge of a
/// merged rectangle may meet the corner of a neighbouring face.
struct Lattice([[u64; 53]; crate::terrain::SECTIONS]);
impl Lattice {
    /// Bit of a world position, when it is a whole-block point inside a
    /// section of column (cx, cz) rather than on a section or chunk face.
    fn bit(origin: IVec3, p: IVec3) -> Option<(usize, usize)> {
        let local = p - origin;
        let y = local.y.rem_euclid(16);
        let inside = |v: i32| (1..16).contains(&v);
        (inside(local.x) && inside(local.z) && inside(y) && (0..CHUNK_HEIGHT as i32).contains(&p.y))
            .then(|| {
                let index = ((local.x - 1) * 15 + (y - 1)) * 15 + (local.z - 1);
                ((p.y / 16) as usize, index as usize)
            })
    }
    fn mark(&mut self, origin: IVec3, p: IVec3) {
        if let Some((section, index)) = Self::bit(origin, p) {
            self.0[section][index / 64] |= 1 << (index % 64);
        }
    }
    fn has(&self, origin: IVec3, p: IVec3) -> bool {
        Self::bit(origin, p)
            .is_some_and(|(section, index)| self.0[section][index / 64] & 1 << (index % 64) != 0)
    }
}

/// Appends `rects` to `mesh`, which already holds the column's other geometry.
///
/// A long edge that passes another face's corner is a T-junction: the GPU
/// rasterizes the two sides of it differently and can leave pixel cracks. Each
/// edge therefore gets a vertex wherever another vertex lies on it, and at every
/// block step on a section or chunk face, whose neighbours are meshed apart.
pub(super) fn emit_rects(
    mesh: &mut Mesh,
    covered: &mut Mesh,
    terrain: &Terrain,
    (cx, cz): crate::terrain::ChunkPos,
    rects: &[Rect],
) {
    if rects.is_empty() {
        return;
    }
    #[cfg(not(debug_assertions))]
    let _ = terrain;
    #[cfg(test)]
    let plain = PLAIN_QUADS.get();
    #[cfg(not(test))]
    let plain = false;
    let origin = IVec3::new(cx * 16, 0, cz * 16);
    let mut lattice = Lattice([[0; 53]; crate::terrain::SECTIONS]);
    if !plain {
        for v in &mesh.vertices {
            let p = Vec3::from_array(v.position);
            if v.position_low == [0.; 3] && p == p.round() {
                lattice.mark(origin, p.as_ivec3());
            }
        }
        for rect in rects {
            let face = &FACES[usize::from(rect.direction)];
            for corner in face.corners {
                let p = rect.pos.as_vec3() + Vec3::from_array(corner) * rect.size;
                lattice.mark(origin, p.as_ivec3());
            }
        }
    }
    let mut outline: Vec<(Vec3, Option<usize>)> = Vec::new();
    for rect in rects {
        let face = &FACES[usize::from(rect.direction)];
        let corners = face.corners.map(|c| Vec3::from_array(c) * rect.size);
        // Walk the outline in corner order, splitting edges where needed.
        outline.clear();
        let mut split = [false; 4];
        for k in 0..4 {
            outline.push((corners[k], Some(k)));
            if plain {
                continue;
            }
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            let axis = (0..3).find(|&i| a[i] != b[i]).unwrap();
            let length = (b[axis] - a[axis]).abs() as i32;
            let step = (b[axis] - a[axis]).signum();
            let world = rect.pos + a.as_ivec3();
            // Section and chunk faces: the neighbour's vertices are unknown.
            let on_face = (0..3).filter(|&i| i != axis).any(|i| match i {
                1 => world.y.rem_euclid(16) == 0,
                0 => world.x.rem_euclid(16) == 0,
                _ => world.z.rem_euclid(16) == 0,
            });
            for t in 1..length {
                let mut q = a;
                q[axis] += step * t as f32;
                if on_face || lattice.has(origin, rect.pos + q.as_ivec3()) {
                    outline.push((q, None));
                    split[k] = true;
                }
            }
        }
        debug_assert!(rect.key.uniform || !split.contains(&true));
        let mesh = if rect.covered { &mut *covered } else { &mut *mesh };
        emit_polygon(mesh, terrain, rect, face, &outline, split);
    }
}

/// Appends a rectangle outline as triangles that use every outline vertex:
/// a fan from a corner whose two edges are whole, a strip between two split
/// opposite edges, or else a fan from the centre.
fn emit_polygon(
    mesh: &mut Mesh,
    terrain: &Terrain,
    rect: &Rect,
    face: &Face,
    outline: &[(Vec3, Option<usize>)],
    split: [bool; 4],
) {
    #[cfg(debug_assertions)]
    let start = (mesh.vertices.len(), mesh.indices.len());
    #[cfg(not(debug_assertions))]
    let _ = terrain;
    let key = rect.key;
    let uv_of = |p: Vec3| {
        let mut uv = face_uv(face.normal, p);
        if key.flip {
            uv[0] = -uv[0];
        }
        uv
    };
    // Shift by whole tiles so the quad starts at 0, as a unit face's 1 - u does.
    let low = face
        .corners
        .map(|c| uv_of(Vec3::from_array(c) * rect.size))
        .iter()
        .fold([f32::INFINITY; 2], |low, uv| {
            [low[0].min(uv[0]), low[1].min(uv[1])]
        })
        .map(f32::floor);
    let tint = key.tint.map(f32::from_bits);
    let mode = f32::from_bits(key.mode);
    let base = mesh.vertices.len() as u32;
    let mut push = |p: Vec3, samples: [u8; 4]| {
        let (shade, tile) = Vertex::gpu_lit(face.shade, samples, u32::from(key.tile));
        let uv = uv_of(p);
        mesh.vertices.push(Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: (rect.pos.as_vec3() + p).to_array(),
            uv: [uv[0] - low[0], uv[1] - low[1]],
            tint,
            shade,
            mode,
            tile,
        });
    };
    for &(p, corner) in outline {
        push(p, corner.map_or(key.light, |k| rect.corners[k]));
    }
    let n = outline.len() as u32;
    let at = |k: usize| outline.iter().position(|&(_, c)| c == Some(k % 4)).unwrap() as u32;
    // A corner whose own two edges carry no extra vertex can see all others.
    if let Some(k) = (0..4).find(|&k| !split[k] && !split[(k + 3) % 4]) {
        let apex = at(k);
        for i in 1..n - 1 {
            mesh.indices.extend([
                base + apex,
                base + (apex + i) % n,
                base + (apex + i + 1) % n,
            ]);
        }
    } else if let Some(k) = (0..2).find(|&k| split == [0, 1, 2, 3].map(|e| e % 2 == k)) {
        // Only two opposite edges are split: zig-zag between them. Their
        // points lie on two parallel lines, so no triangle is degenerate.
        let a: Vec<u32> = (at(k)..=at(k + 1)).collect();
        let b: Vec<u32> = (at(k + 2)..=at(k + 3) + if k == 1 { n } else { 0 })
            .rev()
            .map(|i| i % n)
            .collect();
        let along = |i: u32, from: u32| {
            let (p, q) = (outline[i as usize].0, outline[from as usize].0);
            (p - q).abs().element_sum()
        };
        let (mut i, mut j) = (0, 0);
        while i + 1 < a.len() || j + 1 < b.len() {
            let advance_a = j + 1 == b.len()
                || i + 1 < a.len() && along(a[i + 1], a[0]) <= along(b[j + 1], b[0]);
            let triangle = if advance_a {
                i += 1;
                [a[i - 1], a[i], b[j]]
            } else {
                j += 1;
                [a[i], b[j], b[j - 1]]
            };
            mesh.indices.extend(triangle.map(|v| base + v));
        }
    } else {
        // Three or four split edges: fan from the centre.
        let corner = |k: usize| Vec3::from_array(face.corners[k]) * rect.size;
        push((corner(0) + corner(2)) * 0.5, key.light);
        for i in 0..n {
            mesh.indices
                .extend([base + n, base + i, base + (i + 1) % n]);
        }
    }
    #[cfg(debug_assertions)]
    mesh.set_prism_attributes(
        terrain,
        rect.pos,
        rect.id,
        terrain.block_state(rect.pos).1,
        start,
    );
}

#[cfg(test)]
mod tests;
