//! CPU render preparation, independent of GPU buffers. Water vertices keep
//! stable arena addresses; walking changes only the visible triangle indices.
use crate::{mesh::Mesh, terrain::ChunkPos};
use glam::{Mat4, Vec3, Vec4};
use std::{collections::BTreeMap, ops::Range};

mod octree;
pub use octree::{CullStats, SectionOctree, View};

#[derive(Clone, Copy)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}
impl Bounds {
    pub fn of(mesh: &Mesh) -> Option<Self> {
        let first = mesh.vertices.first()?;
        let mut bounds = Self {
            min: Vec3::from_array(first.position),
            max: Vec3::from_array(first.position),
        };
        for v in &mesh.vertices {
            let p = Vec3::from_array(v.position);
            let mut lo = p;
            let mut hi = p;
            if v.position_low != [0.; 3] {
                let exact = p.as_dvec3() + Vec3::from_array(v.position_low).as_dvec3();
                let rounded = exact.as_vec3();
                for axis in 0..3 {
                    lo[axis] = if f64::from(rounded[axis]) > exact[axis] {
                        rounded[axis].next_down()
                    } else {
                        rounded[axis]
                    };
                    hi[axis] = if f64::from(rounded[axis]) < exact[axis] {
                        rounded[axis].next_up()
                    } else {
                        rounded[axis]
                    };
                }
            }
            bounds.min = bounds.min.min(lo);
            bounds.max = bounds.max.max(hi);
        }
        Some(bounds)
    }
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// Section faces, in `FACE_STEPS` order: -X, +X, -Y, +Y, -Z, +Z.
pub const FACE_STEPS: [glam::IVec3; 6] = [
    glam::IVec3::NEG_X,
    glam::IVec3::X,
    glam::IVec3::NEG_Y,
    glam::IVec3::Y,
    glam::IVec3::NEG_Z,
    glam::IVec3::Z,
];
fn opposite(face: usize) -> usize {
    face ^ 1
}

/// Which pairs of a 16-block section's faces are joined by blocks that are not
/// opaque cubes (VisGraph). Bit `a * 6 + b` is set when faces `a` and `b` connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visibility(u64);
impl Visibility {
    pub const OPEN: Self = Self((1 << 36) - 1);
    #[cfg(test)]
    pub const CLOSED: Self = Self(0);
    #[cfg(test)]
    pub fn connects(self, a: usize, b: usize) -> bool {
        self.0 & 1 << (a * 6 + b) != 0
    }
    /// The faces that `entered` is joined to, a bit each; all of them for no face.
    fn beyond(self, entered: u8) -> u8 {
        if entered == NO_FACE {
            return 0b11_1111;
        }
        (self.0 >> (entered * 6)) as u8 & 0b11_1111
    }
    /// Flood-fills the section's see-through cells from every unvisited cell,
    /// joining all faces each region touches. Leaves are seen through unless they are
    /// `whole_leaves`.
    pub fn of_section(chunk: &crate::chunk::Chunk, section: usize, whole_leaves: bool) -> Self {
        use crate::chunk::CHUNK_HEIGHT;
        let base = section * 16;
        let cell = |x: usize, y: usize, z: usize| x | z << 4 | y << 8;
        let mut blocked = [false; 4096];
        let mut opaque = 0;
        for x in 0..16 {
            for z in 0..16 {
                let column = &chunk.block[(x * 16 + z) * CHUNK_HEIGHT + base..][..16];
                for (y, &id) in column.iter().enumerate() {
                    if crate::block::material::is_opaque_cube(id)
                        || whole_leaves && id == crate::block::LEAVES
                    {
                        blocked[cell(x, y, z)] = true;
                        opaque += 1;
                    }
                }
            }
        }
        // Fewer cubes than one full wall cannot separate any two faces.
        if opaque < 256 {
            return Self::OPEN;
        }
        let mut result = 0_u64;
        let mut stack = Vec::new();
        for start in 0..4096 {
            if blocked[start] {
                continue;
            }
            blocked[start] = true;
            stack.push(start);
            let mut faces = 0_u8;
            while let Some(index) = stack.pop() {
                let (x, z, y) = (index & 15, index >> 4 & 15, index >> 8);
                for (face, edge) in [x == 0, x == 15, y == 0, y == 15, z == 0, z == 15]
                    .into_iter()
                    .enumerate()
                {
                    if edge {
                        faces |= 1 << face;
                        continue;
                    }
                    let next = match face {
                        0 => index - 1,
                        1 => index + 1,
                        2 => index - 256,
                        3 => index + 256,
                        4 => index - 16,
                        _ => index + 16,
                    };
                    if !blocked[next] {
                        blocked[next] = true;
                        stack.push(next);
                    }
                }
            }
            for a in 0..6 {
                for b in 0..6 {
                    if faces & 1 << a != 0 && faces & 1 << b != 0 {
                        result |= 1 << (a * 6 + b);
                    }
                }
            }
        }
        Self(result)
    }
}

/// A 16-block section: column, then section index from the bottom.
pub type SectionPos = (ChunkPos, u8);

/// Reusable breadth-first walk over sections from the camera (RenderGlobal's
/// chunk occlusion graph). A section is entered through one face and left
/// through another only when its graph joins them, never back towards the
/// camera, and only when it is in view.
#[derive(Default)]
pub struct SectionWalk {
    /// What is known of each section within the radius: `UNSEEN`, `REACHED` or `HIDDEN`.
    reached: Vec<u8>,
    /// Those reached, the first `walked` of which have been left again: where each is, the
    /// face it was entered by (`NO_FACE` for the first), and the ways gone to get there.
    queue: Vec<(u32, u8, u8)>,
    graphs: Vec<[Visibility; crate::terrain::SECTIONS]>,
    centre: ChunkPos,
    radius: i32,
    /// The count of changes `graphs` was copied at: they are copied again only after one, or
    /// from another place.
    copied: Option<u64>,
}
const UNSEEN: u8 = 0;
const REACHED: u8 = 1;
/// It is out of view, and need not be asked again.
const HIDDEN: u8 = 2;
const NO_FACE: u8 = 6;
impl SectionWalk {
    fn index(&self, (cx, cz): ChunkPos, section: i32) -> Option<usize> {
        let side = 2 * self.radius + 1;
        let x = cx - self.centre.0 + self.radius;
        let z = cz - self.centre.1 + self.radius;
        ((0..side).contains(&x)
            && (0..side).contains(&z)
            && (0..crate::terrain::SECTIONS as i32).contains(&section))
        .then(|| ((x * side + z) * crate::terrain::SECTIONS as i32 + section) as usize)
    }
    /// Walks from `camera`'s section. Columns without a graph are open. `changes` counts those
    /// made to the graphs. Returns false, leaving every section reachable, when the camera is
    /// outside the world's height, where the graph has no start.
    pub fn run(
        &mut self,
        camera: glam::DVec3,
        radius: i32,
        graphs: &BTreeMap<ChunkPos, [Visibility; crate::terrain::SECTIONS]>,
        changes: u64,
        in_view: impl Fn(SectionPos) -> bool,
    ) -> bool {
        let start = camera.floor().as_ivec3();
        if !(0..crate::chunk::CHUNK_HEIGHT as i32).contains(&start.y) {
            return false;
        }
        let place = (
            (start.x.div_euclid(16), start.z.div_euclid(16)),
            radius.max(0),
        );
        let moved = place != (self.centre, self.radius);
        (self.centre, self.radius) = place;
        let side = (2 * self.radius + 1) as usize;
        let sections = crate::terrain::SECTIONS;
        self.reached.clear();
        self.reached.resize(side * side * sections, UNSEEN);
        if moved || self.copied != Some(changes) {
            self.copied = Some(changes);
            self.graphs.clear();
            self.graphs
                .resize(side * side, [Visibility::OPEN; crate::terrain::SECTIONS]);
            // Keys sort by x then z, so each row of columns is one range.
            let z = self.centre.1 - self.radius;
            for x in 0..side as i32 {
                let cx = self.centre.0 + x - self.radius;
                for (&(_, cz), graph) in graphs.range((cx, z)..=(cx, z + side as i32 - 1)) {
                    self.graphs[x as usize * side + (cz - z) as usize] = *graph;
                }
            }
        }
        // How far apart the sections beyond each face are, in `FACE_STEPS`' order.
        let strides = [
            -((side * sections) as i32),
            (side * sections) as i32,
            -1,
            1,
            -(sections as i32),
            sections as i32,
        ];
        let first = self.index(self.centre, start.y / 16).unwrap();
        self.reached[first] = REACHED;
        self.queue.clear();
        self.queue.push((first as u32, NO_FACE, 0));
        let mut walked = 0;
        while let Some(&(at, entered, travelled)) = self.queue.get(walked) {
            walked += 1;
            let at = at as usize;
            let (column, section) = (at / sections, at % sections);
            let (x, z) = (column / side, column % side);
            let graph = self.graphs[column][section];
            // Not over the edge of what is walked, nor back toward the camera.
            let edges = u8::from(x == 0)
                | u8::from(x == side - 1) << 1
                | u8::from(section == 0) << 2
                | u8::from(section == sections - 1) << 3
                | u8::from(z == 0) << 4
                | u8::from(z == side - 1) << 5;
            let back = (travelled & 0b01_0101) << 1 | (travelled & 0b10_1010) >> 1;
            let mut ways = graph.beyond(entered) & !edges & !back;
            while ways != 0 {
                let face = ways.trailing_zeros() as usize;
                ways &= ways - 1;
                let next = (at as i32 + strides[face]) as usize;
                if self.reached[next] != UNSEEN {
                    continue;
                }
                let step = FACE_STEPS[face];
                let key = (
                    (
                        self.centre.0 - self.radius + x as i32 + step.x,
                        self.centre.1 - self.radius + z as i32 + step.z,
                    ),
                    (section as i32 + step.y) as u8,
                );
                if !in_view(key) {
                    self.reached[next] = HIDDEN;
                    continue;
                }
                self.reached[next] = REACHED;
                let entered = opposite(face) as u8;
                self.queue
                    .push((next as u32, entered, travelled | 1 << face));
            }
        }
        true
    }
    /// Whether the last walk reached `section`. Sections outside its radius
    /// are reported reachable.
    pub fn reached(&self, (key, section): SectionPos) -> bool {
        self.index(key, i32::from(section))
            .is_none_or(|index| self.reached[index] == REACHED)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Frustum([Vec4; 6]);
impl Frustum {
    pub fn new(matrix: Mat4) -> Self {
        let rows = matrix.transpose();
        let [x, y, z, w] = [rows.x_axis, rows.y_axis, rows.z_axis, rows.w_axis];
        // WGPU clip space is -w <= x,y <= w and 0 <= z <= w.
        Self([w + x, w - x, w + y, w - y, z, w - z])
    }
    /// Extend the four side planes to 1.25 times the view width and height,
    /// leaving the near and far planes alone.
    fn padded(&self) -> Self {
        let [left, right, bottom, top, near, far] = self.0;
        let margin = (left + right) * 0.125;
        Self([
            left + margin,
            right + margin,
            bottom + margin,
            top + margin,
            near,
            far,
        ])
    }
    /// `contains` for cubes `side` wide: each plane, with its distance from a cube's furthest
    /// corner along it in place of its own, eight to a row to be gone through at once.
    pub fn cubes(&self, side: f32) -> Cubes {
        let mut planes = Cubes {
            x: [0.; 8],
            y: [0.; 8],
            z: [0.; 8],
            w: [1.; 8],
        };
        for (at, plane) in self.0.iter().enumerate() {
            let most = plane.truncate().max(Vec3::ZERO) * side;
            (planes.x[at], planes.y[at], planes.z[at]) = (plane.x, plane.y, plane.z);
            planes.w[at] = plane.w + most.x + most.y + most.z;
        }
        planes
    }
    pub fn contains(&self, bounds: Bounds) -> bool {
        self.0.iter().all(|plane| {
            let p = Vec3::new(
                if plane.x >= 0. {
                    bounds.max.x
                } else {
                    bounds.min.x
                },
                if plane.y >= 0. {
                    bounds.max.y
                } else {
                    bounds.min.y
                },
                if plane.z >= 0. {
                    bounds.max.z
                } else {
                    bounds.min.z
                },
            );
            plane.truncate().dot(p) + plane.w >= -0.001
        })
    }
}

/// See `Frustum::cubes`.
pub struct Cubes {
    x: [f32; 8],
    y: [f32; 8],
    z: [f32; 8],
    w: [f32; 8],
}
impl Cubes {
    /// Whether the cube whose least corner this is is in view.
    pub fn contain(&self, least: Vec3) -> bool {
        let mut out = false;
        for at in 0..8 {
            let distance =
                self.x[at] * least.x + self.y[at] * least.y + self.z[at] * least.z + self.w[at];
            // A little wider than `Frustum::contains`, for what this rounds otherwise.
            out |= distance < -0.002;
        }
        !out
    }
}

pub struct Triangle {
    pub indices: [u32; 3],
    pub center: Vec3,
}
#[derive(Default)]
pub struct WaterSource {
    pub mesh: Mesh,
    pub triangles: Vec<Triangle>,
    pub bounds: Option<Bounds>,
}
impl WaterSource {
    pub fn new(mesh: Mesh) -> Self {
        let bounds = Bounds::of(&mesh);
        let triangles = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|indices| Triangle {
                indices: *indices,
                center: indices
                    .iter()
                    .map(|&i| Vec3::from_array(mesh.vertices[i as usize].position))
                    .sum::<Vec3>()
                    / 3.,
            })
            .collect();
        Self {
            mesh,
            triangles,
            bounds,
        }
    }
}
pub struct WaterEntry {
    pub base: u32,
    capacity: u32,
    pub source: WaterSource,
}
#[derive(Default)]
pub struct WaterBatch {
    pub entries: BTreeMap<Option<SectionPos>, WaterEntry>,
    pub end: u32,
    /// The most vertices the GPU buffer may hold, when the device limits it. A section whose
    /// water does not fit is left out until it is meshed again.
    pub limit: Option<u32>,
    free: Vec<Range<u32>>,
    dirty: bool,
    /// Distance sorting tolerates a quarter block of movement. The view used
    /// to select visible sections can be newer than the last sort.
    sort_position: Option<Vec3>,
    last_view: Option<(Vec3, Frustum, f32)>,
    visible: Vec<Option<SectionPos>>,
    visible_scratch: Vec<Option<SectionPos>>,
    sort_keys: Vec<u64>,
    sort_scratch: Vec<u64>,
    triangles: Vec<[u32; 3]>,
    pub indices: Vec<u32>,
    /// The sections in view as draws of indices that lie on the GPU beside their vertices,
    /// each at three times its base: what is prepared in place of `indices` when `stored`.
    pub draws: Vec<[u32; 5]>,
    /// The GPU draws from a buffer of `draws` (`set_stored`).
    can_store: bool,
    /// How many indices are in view.
    pub count: u32,
    /// Whether the colour draw keeps only the nearest surface at each pixel, as it does after
    /// Fancy's depth prepass (`set_nearest_only`). Then the order of the triangles does not
    /// change the picture, and they are not sorted.
    nearest_only: bool,
}

/// Sorts `keys` by their high 32 bits, keeping equal ones in their current
/// order: a stable LSD radix sort, skipping bytes every key shares. Keys whose
/// low bits already rise in input order end up exactly as `sort_unstable`
/// would leave them.
fn sort_by_high_bits(keys: &mut Vec<u64>, scratch: &mut Vec<u64>) {
    let mut counts = [[0_u32; 256]; 4];
    for &key in keys.iter() {
        let high = (key >> 32) as u32;
        for (digit, count) in counts.iter_mut().enumerate() {
            count[(high >> (8 * digit) & 0xff) as usize] += 1;
        }
    }
    scratch.clear();
    scratch.resize(keys.len(), 0);
    for (digit, count) in counts.iter().enumerate() {
        if count.iter().any(|&c| c as usize == keys.len()) {
            continue;
        }
        let mut next = [0_u32; 256];
        let mut sum = 0;
        for (next, &count) in next.iter_mut().zip(count) {
            *next = sum;
            sum += count;
        }
        for &key in keys.iter() {
            let byte = ((key >> 32) as u32 >> (8 * digit) & 0xff) as usize;
            scratch[next[byte] as usize] = key;
            next[byte] += 1;
        }
        std::mem::swap(keys, scratch);
    }
}

impl WaterBatch {
    pub fn remove(&mut self, key: Option<SectionPos>) {
        if let Some(entry) = self.entries.remove(&key) {
            self.give_back(entry.base, entry.capacity);
            self.dirty = true;
        }
    }
    /// Frees room `reserve` gave.
    pub fn give_back(&mut self, base: u32, capacity: u32) {
        // `free` is in order, and no two of it touch.
        let mut range = base..base + capacity;
        let at = self.free.partition_point(|free| free.start < range.start);
        if self
            .free
            .get(at)
            .is_some_and(|next| next.start == range.end)
        {
            range.end = self.free.remove(at).end;
        }
        if at > 0 && self.free[at - 1].end == range.start {
            range.start = self.free.remove(at - 1).start;
        }
        if range.end == self.end {
            self.end = range.start;
        } else {
            let at = self.free.partition_point(|free| free.start < range.start);
            self.free.insert(at, range);
        }
    }
    /// How many vertices a section's water takes room for: its indices have theirs too, three
    /// to a vertex.
    fn room(source: &WaterSource) -> u32 {
        let vertices = source.mesh.vertices.len();
        vertices.max(source.mesh.indices.len().div_ceil(3)) as u32
    }
    /// Room for a section's water: its first vertex and how many. `None` at the limit.
    pub fn reserve(&mut self, source: &WaterSource) -> Option<(u32, u32)> {
        let capacity = Self::room(source).next_multiple_of(Self::SLOT);
        if let Some(index) = (self.free.iter()).position(|r| r.end - r.start >= capacity) {
            let base = self.free[index].start;
            self.free[index].start += capacity;
            if self.free[index].is_empty() {
                self.free.remove(index);
            }
            return Some((base, capacity));
        }
        let base = self.end;
        if (self.limit)
            .is_some_and(|limit| u64::from(base) + u64::from(capacity) > u64::from(limit))
        {
            return None;
        }
        self.end += capacity;
        Some((base, capacity))
    }
    /// Puts a section's water, which is at `base` in the room `reserve` gave, in place of what
    /// it had.
    pub fn install(
        &mut self,
        key: Option<SectionPos>,
        base: u32,
        capacity: u32,
        source: WaterSource,
    ) {
        self.remove(key);
        let entry = WaterEntry {
            base,
            capacity,
            source,
        };
        self.entries.insert(key, entry);
        self.dirty = true;
    }
    /// Slots are whole multiples of this many vertices (16 faces), so a section whose water
    /// changes a little keeps its slot. Rounding to a power of two instead wasted 40% of the
    /// buffer, which the Far Lands' flooded chunks pushed past the largest buffer allowed.
    const SLOT: u32 = 64;

    /// Returns false when the water was left out because the buffer is at its limit.
    pub fn insert(&mut self, key: Option<SectionPos>, source: WaterSource) -> bool {
        let size = Self::room(&source);
        if size == 0 {
            self.remove(key);
            return true;
        }
        if let Some(entry) = self.entries.get_mut(&key)
            && entry.capacity >= size
        {
            entry.source = source;
            self.dirty = true;
            return true;
        }
        self.remove(key);
        let Some((base, capacity)) = self.reserve(&source) else {
            return false;
        };
        self.install(key, base, capacity, source);
        true
    }
    /// The sections drawn have changed though the view may not have.
    pub fn touch(&mut self) {
        self.last_view = None;
        self.dirty = true;
    }

    fn select_sections(
        &mut self,
        position: Vec3,
        frustum: &Frustum,
        distance: f32,
        pad: bool,
        drawn: &impl Fn(ChunkPos) -> bool,
    ) {
        let fringe = pad.then(|| frustum.padded());
        self.visible_scratch.clear();
        self.visible_scratch
            .extend(self.entries.iter().filter_map(|(&key, entry)| {
                let b = entry.source.bounds?;
                // Match the horizontal terrain cutoff. Keep a section if any part
                // of its water intersects the range, even at an exact boundary.
                let in_range = b.min.x <= position.x + distance
                    && b.max.x >= position.x - distance
                    && b.min.z <= position.z + distance
                    && b.max.z >= position.z - distance;
                (in_range
                    && key.is_none_or(|(column, _)| drawn(column))
                    && (frustum.contains(b) || fringe.as_ref().is_some_and(|f| f.contains(b))))
                .then_some(key)
            }));
    }

    /// Sorting farthest first is needed only where several water surfaces blend at a pixel.
    /// Fancy's depth prepass leaves the colour draw only the nearest, so with it the
    /// triangles are drawn in section order and rebuilt only when the visible sections change:
    /// a re-sort cost about 1 ms on one frame in seven while the view turned.
    pub fn set_nearest_only(&mut self, nearest_only: bool) {
        if self.nearest_only != nearest_only {
            self.nearest_only = nearest_only;
            self.dirty = true;
        }
    }

    /// Whether `draws` can stand in for `indices` where the order within them is no matter.
    pub fn set_stored(&mut self, can_store: bool) {
        if self.can_store != can_store {
            self.can_store = can_store;
            self.dirty = true;
        }
    }

    /// Whether what is in view is in `draws` and not in `indices`.
    pub fn stored(&self) -> bool {
        self.can_store && self.nearest_only
    }

    #[cfg(test)]
    pub fn prepare(&mut self, position: Vec3, frustum: &Frustum, distance: f32) -> bool {
        self.prepare_where(position, frustum, distance, |_| true)
    }

    /// Takes the water in view into `indices`, or `draws`; `drawn` says which columns are drawn at all.
    pub fn prepare_where(
        &mut self,
        position: Vec3,
        frustum: &Frustum,
        distance: f32,
        drawn: impl Fn(ChunkPos) -> bool,
    ) -> bool {
        let view = (position, *frustum, distance);
        if !self.dirty && self.last_view == Some(view) {
            return false;
        }
        let same_distance = self.last_view.is_some_and(|(_, _, d)| d == distance);
        self.last_view = Some(view);
        self.select_sections(position, frustum, distance, false, &drawn);
        if !self.dirty
            && self.visible == self.visible_scratch
            && (self.nearest_only
                || self
                    .sort_position
                    .is_some_and(|last| last.distance_squared(position) < 0.0625))
        {
            return false;
        }
        if !self.dirty
            && same_distance
            && (self.nearest_only || self.sort_position == Some(position))
            && !self.visible_scratch.is_empty()
        {
            // Turning in place does not change triangle depth order. Keep a
            // small fringe ready for the next turn. Both lists are in map
            // order, so one forward scan proves every visible section is in
            // the uploaded batch. Trim it again when zooming or looking away.
            let mut uploaded = self.visible.iter();
            if self
                .visible_scratch
                .iter()
                .all(|key| uploaded.any(|old| old == key))
            {
                if self.visible_scratch.len() * 4 >= self.visible.len() * 3 {
                    return false;
                }
            } else {
                self.select_sections(position, frustum, distance, true, &drawn);
            }
        }
        std::mem::swap(&mut self.visible, &mut self.visible_scratch);
        self.sort_position = Some(position);
        self.dirty = false;
        if self.stored() {
            self.draws.clear();
            self.draws.extend(self.visible.iter().map(|key| {
                let entry = &self.entries[key];
                let count = entry.source.mesh.indices.len() as u32;
                [count, 1, entry.base * 3, entry.base, 0]
            }));
            self.count = self.draws.iter().map(|draw| draw[0]).sum();
            return true;
        }
        if self.nearest_only {
            self.indices.clear();
            for key in &self.visible {
                let entry = &self.entries[key];
                self.indices.extend(
                    entry
                        .source
                        .triangles
                        .iter()
                        .flat_map(|triangle| triangle.indices.map(|i| i + entry.base)),
                );
            }
            self.count = self.indices.len() as u32;
            return true;
        }
        self.sort_keys.clear();
        self.triangles.clear();
        for key in &self.visible {
            let entry = &self.entries[key];
            for triangle in &entry.source.triangles {
                // Squared distances sort farthest first. The low bits keep equal
                // distances in the original chunk and triangle order.
                let distance = triangle.center.distance_squared(position).to_bits();
                let ordinal = self.triangles.len() as u32;
                self.sort_keys
                    .push((u64::from(!distance) << 32) | u64::from(ordinal));
                self.triangles
                    .push(triangle.indices.map(|i| i + entry.base));
            }
        }
        sort_by_high_bits(&mut self.sort_keys, &mut self.sort_scratch);
        self.indices.clear();
        self.indices.extend(
            self.sort_keys
                .iter()
                .flat_map(|&key| self.triangles[key as u32 as usize]),
        );
        self.count = self.indices.len() as u32;
        true
    }
}

#[cfg(test)]
mod tests;
