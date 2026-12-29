//! Terrain section geometry sub-allocated from fixed-size shared pages, so the
//! section loop binds buffers only when the page or index format changes and
//! draws with base vertex and first index offsets. Pages never grow: large
//! buffer allocations stalled Vulkan (DocOps docs/PERFORMANCE.md, "Vulkan chunk-buffer
//! allocation"). Without base-vertex draws every section keeps its own buffers.
use crate::mesh::{COATS, ChunkIndices, ChunkVertex, Faces, PackedChunk, Ways};
use std::ops::Range;

/// Vertex buffer bytes of a shared page; its origin table fills the end.
const PAGE_VERTEX_BYTES: u64 = 16 << 20;
/// Index buffer bytes of a shared page: u16 indices of quads take under a
/// tenth of their vertices' bytes.
const PAGE_INDEX_BYTES: u64 = 2 << 20;
/// Sections one shared page can hold, one 16-byte chunk origin each.
const PAGE_ORIGINS: u32 = 4096;
const ORIGIN_BYTES: u64 = 16;
const ORIGIN_TABLE: u64 = PAGE_ORIGINS as u64 * ORIGIN_BYTES;
const VERTEX_BYTES: u64 = size_of::<ChunkVertex>() as u64;
const PAGE_VERTICES: u32 = ((PAGE_VERTEX_BYTES - ORIGIN_TABLE) / VERTEX_BYTES) as u32;
/// Index space is allocated in 4-byte words, the buffer copy alignment.
const INDEX_WORD: u64 = 4;
const PAGE_INDEX_WORDS: u32 = (PAGE_INDEX_BYTES / INDEX_WORD) as u32;

/// Free ranges of one page resource, sorted and coalesced.
#[derive(Debug)]
pub(super) struct Space(Vec<Range<u32>>);
impl Space {
    pub(super) fn new(size: u32) -> Self {
        Self(std::iter::once(0..size).collect())
    }
    /// The first free range that fits `size` units, which must be non-zero.
    pub(super) fn allocate(&mut self, size: u32) -> Option<u32> {
        let index = self.0.iter().position(|r| r.end - r.start >= size)?;
        let start = self.0[index].start;
        self.0[index].start += size;
        if self.0[index].is_empty() {
            self.0.remove(index);
        }
        Some(start)
    }
    fn free(&self) -> u32 {
        self.0.iter().map(|range| range.end - range.start).sum()
    }
    pub(super) fn release(&mut self, range: Range<u32>) {
        if range.is_empty() {
            return;
        }
        let index = self.0.partition_point(|r| r.start < range.start);
        let joins_previous = index > 0 && self.0[index - 1].end == range.start;
        let joins_next = self.0.get(index).is_some_and(|r| r.start == range.end);
        match (joins_previous, joins_next) {
            (true, true) => {
                self.0[index - 1].end = self.0[index].end;
                self.0.remove(index);
            }
            (true, false) => self.0[index - 1].end = range.end,
            (false, true) => self.0[index].start = range.start,
            (false, false) => self.0.insert(index, range),
        }
    }
}

/// Free space of a page that many sections share.
struct Shared {
    vertices: Space,
    index_words: Space,
    /// Free origin slots, lowest last.
    origins: Vec<u32>,
    sections: u32,
}

struct Page {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Byte offset of the origin table in `vertices`.
    origins: u64,
    /// `None` for a page holding one section, which is bound like the
    /// per-section buffers it replaces.
    shared: Option<Shared>,
}

/// A shared page made ahead of its need: making one takes a millisecond or more.
pub(super) struct NewPage(Page);
impl NewPage {
    pub fn new(device: &wgpu::Device) -> Self {
        Self(new_shared_page(device))
    }
}

/// Where one section's geometry lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Allocation {
    page: u32,
    /// The draws' base vertex.
    vertex: u32,
    vertices: u32,
    index_word: u32,
    index_words: u32,
    /// Origin slot, and the draws' instance on backends that select it so.
    origin: u32,
    wide: bool,
}
impl Allocation {
    pub fn page(&self) -> u32 {
        self.page
    }
    fn first_index(&self) -> u32 {
        if self.wide {
            self.index_word
        } else {
            self.index_word * 2
        }
    }
}

/// Draws of sections on one page, one after another in a buffer of their arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Batch {
    page: u32,
    wide: bool,
    /// The first of them in the buffer, and how many.
    first: u32,
    count: u32,
}

/// Which of a section's draws are among `Batches`' arguments: the first of them, and how many
/// above `PLACE_BITS`. `NO_DRAWS` for none.
pub(super) type Place = u32;
pub(super) const NO_DRAWS: Place = u32::MAX;
const PLACE_BITS: u32 = 28;

/// The arguments of every draw of the sections in view, in the order they are drawn: those of
/// a page that follow one another take one call, however many they are.
#[derive(Default)]
pub(super) struct Batches {
    buffer: Option<wgpu::Buffer>,
    arguments: Vec<[u32; 5]>,
    batches: Vec<Batch>,
    /// The draws of each coat with the pages they are on, of the nearest sections and then of
    /// the rest, before they are put one after another.
    parts: [Vec<([u32; 5], u32, bool)>; 2 * COATS],
    /// Where in `batches` those of each coat end, of the nearest sections and then of the rest.
    ends: [usize; 2 * COATS],
    /// Where the draws of the sections after the nearest are among `arguments`, by coat.
    places: Vec<[Place; COATS]>,
}

impl Batches {
    /// Where the draws of each section after the nearest are, in the sections' order.
    pub fn places(&self) -> &[[Place; COATS]] {
        &self.places
    }
    /// The draws a place names.
    #[cfg(test)]
    pub fn draws_at(place: Place) -> Range<usize> {
        if place == NO_DRAWS {
            return 0..0;
        }
        let first = (place & ((1 << PLACE_BITS) - 1)) as usize;
        first..first + (place >> PLACE_BITS) as usize
    }
    pub fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }

    /// Takes the sections in view, each one's allocation, its faces and the ways of them that
    /// can be seen. The first `near` of them are to be drawn before the rest.
    pub fn prepare<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sections: impl Iterator<Item = (Allocation, (&'a Faces, &'a Ways), u8)>,
        near: usize,
        gap: u32,
    ) {
        self.arguments.clear();
        self.batches.clear();
        self.places.clear();
        for part in &mut self.parts {
            part.clear();
        }
        // One time through the sections: what is kept of each is far apart in memory.
        for (at, (allocation, (faces, ways), seen)) in sections.enumerate() {
            let far = at >= near;
            if far {
                self.places.push([NO_DRAWS; COATS]);
            }
            let mut coats = faces.coats(seen);
            while coats != 0 {
                let coat = coats.trailing_zeros() as usize;
                coats &= coats - 1;
                let part = &mut self.parts[usize::from(far) * COATS + coat];
                let start = part.len() as u32;
                faces.runs(ways, coat, seen, gap, |run| {
                    let arguments = [
                        run.end - run.start,
                        1,
                        allocation.first_index() + run.start,
                        allocation.vertex,
                        allocation.origin,
                    ];
                    part.push((arguments, allocation.page, allocation.wide));
                });
                let count = part.len() as u32 - start;
                if far && count > 0 {
                    self.places[at - near][coat] = start | count << PLACE_BITS;
                }
            }
        }
        let mut starts = [0; COATS];
        for (at, part) in self.parts.iter().enumerate() {
            if at >= COATS {
                starts[at - COATS] = self.arguments.len() as u32;
            }
            let from = self.batches.len();
            for &(arguments, page, wide) in part {
                let first = self.arguments.len() as u32;
                self.arguments.push(arguments);
                match self.batches[from..].last_mut() {
                    Some(last) if (last.page, last.wide) == (page, wide) => last.count += 1,
                    _ => self.batches.push(Batch {
                        page,
                        wide,
                        first,
                        count: 1,
                    }),
                }
            }
            self.ends[at] = self.batches.len();
        }
        for places in &mut self.places {
            for (place, start) in places.iter_mut().zip(starts) {
                if *place != NO_DRAWS {
                    *place += start;
                }
            }
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.arguments);
        if bytes.is_empty() {
            return;
        }
        let size = bytes.len() as u64;
        if self.buffer.as_ref().is_none_or(|held| held.size() < size) {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Draws of the chunks in view"),
                size: size + size / 2 / 4 * 4,
                usage: wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        queue.write_buffer(self.buffer.as_ref().expect("just made"), 0, bytes);
    }
}

/// The page and index format the section loop last bound.
pub(super) type Bound = Option<(u32, bool)>;

pub(super) struct ChunkPages {
    /// Base-vertex draws are available, so sections share pages.
    shared: bool,
    /// Bind each shared-page origin per draw. Selecting it with
    /// `first_instance` would make wgpu's OpenGL backend rebind vertex
    /// attributes for each draw.
    origin_per_draw: bool,
    pages: Vec<Option<Page>>,
    /// The page the last section went to, tried after its neighbours' pages.
    recent: Option<u32>,
}

impl ChunkPages {
    pub fn new(adapter: &wgpu::Adapter) -> Self {
        let shared = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::BASE_VERTEX);
        Self::with_sharing(shared, adapter.get_info().backend == wgpu::Backend::Gl)
    }
    pub fn with_sharing(shared: bool, origin_per_draw: bool) -> Self {
        Self {
            shared,
            origin_per_draw,
            pages: Vec::new(),
            recent: None,
        }
    }
    pub fn shared(&self) -> bool {
        self.shared
    }
    /// Whether sections can be drawn by `Batches`: their origins are found by the instance,
    /// and the device takes that from a buffer.
    pub fn batched(&self, device: &wgpu::Device) -> bool {
        let features = device.features();
        self.shared
            && !self.origin_per_draw
            && features.contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
    }

    /// Draws the faces of one coat of what was prepared: of the nearest sections, or of the
    /// `far` ones.
    pub fn draw_batches(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bound: &mut Bound,
        batches: &Batches,
        far: bool,
        coat: usize,
    ) {
        let part = usize::from(far) * COATS + coat;
        let start = part.checked_sub(1).map_or(0, |before| batches.ends[before]);
        let range = start..batches.ends[part];
        let Some(buffer) = &batches.buffer else {
            return;
        };
        for batch in &batches.batches[range] {
            self.bind(pass, bound, batch.page, batch.wide);
            let offset = u64::from(batch.first) * size_of::<[u32; 5]>() as u64;
            pass.multi_draw_indexed_indirect(buffer, offset, batch.count);
        }
    }

    /// Binds a page's buffers, when they are not the ones in `bound`.
    fn bind(&self, pass: &mut wgpu::RenderPass<'_>, bound: &mut Bound, number: u32, wide: bool) {
        let page = self.pages[number as usize].as_ref().unwrap();
        let origin_per_draw = self.origin_per_draw && page.shared.is_some();
        if bound.is_none_or(|(page, _)| page != number) {
            pass.set_vertex_buffer(0, page.vertices.slice(..page.origins));
            if !origin_per_draw {
                let table = if page.shared.is_some() {
                    ORIGIN_TABLE
                } else {
                    ORIGIN_BYTES
                };
                pass.set_vertex_buffer(1, page.vertices.slice(page.origins..page.origins + table));
            }
        }
        if *bound != Some((number, wide)) {
            let format = if wide {
                wgpu::IndexFormat::Uint32
            } else {
                wgpu::IndexFormat::Uint16
            };
            pass.set_index_buffer(page.indices.slice(..), format);
            *bound = Some((number, wide));
        }
    }

    #[cfg(test)]
    pub fn pages(&self) -> usize {
        self.pages.iter().flatten().count()
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.recent = None;
    }

    /// Stores a section's geometry, replacing `previous`. `nearby` lists the
    /// pages of sections around it, tried first so that sections drawn one
    /// after another tend to share a page. Returns `None` for no triangles.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        previous: Option<Allocation>,
        nearby: impl IntoIterator<Item = u32>,
        packed: &PackedChunk,
    ) -> Option<Allocation> {
        let index_bytes = packed.indices.bytes();
        if index_bytes.is_empty() || packed.vertices.is_empty() {
            if let Some(previous) = previous {
                self.release(previous);
            }
            return None;
        }
        let wide = matches!(packed.indices, ChunkIndices::U32(_));
        let vertices = packed.vertices.len() as u32;
        let index_words = index_bytes.len().div_ceil(INDEX_WORD as usize) as u32;
        let fits = self.shared && vertices <= PAGE_VERTICES && index_words <= PAGE_INDEX_WORDS;
        let allocation = if fits {
            // Released first, so the section can move within its own page.
            let previous_page = previous.map(|previous| {
                self.release_space(previous);
                previous.page
            });
            let allocation = previous_page
                .into_iter()
                .chain(nearby)
                .chain(self.recent)
                .find_map(|page| self.allocate_in(page, vertices, index_words, wide))
                .or_else(|| {
                    (0..self.pages.len() as u32)
                        .find_map(|page| self.allocate_in(page, vertices, index_words, wide))
                })
                .unwrap_or_else(|| {
                    let page = self.insert(new_shared_page(device));
                    self.allocate_in(page, vertices, index_words, wide).unwrap()
                });
            if let Some(page) = previous_page.filter(|&page| page != allocation.page) {
                self.drop_if_empty(page);
            }
            self.recent = Some(allocation.page);
            allocation
        } else {
            let previous = previous.and_then(|previous| {
                if self.is_shared(previous.page) {
                    self.release(previous);
                    None
                } else {
                    self.pages[previous.page as usize].take()
                }
            });
            let page = dedicated_page(device, previous, packed);
            Allocation {
                page: self.insert(page),
                vertex: 0,
                vertices,
                index_word: 0,
                index_words,
                origin: 0,
                wide,
            }
        };
        let page = self.pages[allocation.page as usize].as_ref().unwrap();
        queue.write_buffer(
            &page.vertices,
            u64::from(allocation.vertex) * VERTEX_BYTES,
            bytemuck::cast_slice(&packed.vertices),
        );
        queue.write_buffer(
            &page.vertices,
            page.origins + u64::from(allocation.origin) * ORIGIN_BYTES,
            bytemuck::cast_slice(&packed.origin),
        );
        let index_offset = u64::from(allocation.index_word) * INDEX_WORD;
        let (whole, rest) = index_bytes.split_at(index_bytes.len() & !3);
        if !whole.is_empty() {
            queue.write_buffer(&page.indices, index_offset, whole);
        }
        if !rest.is_empty() {
            let mut word = [0; 4];
            word[..rest.len()].copy_from_slice(rest);
            queue.write_buffer(&page.indices, index_offset + whole.len() as u64, &word);
        }
        Some(allocation)
    }

    /// A place for a section's geometry, `near` some pages if it can be. `None` when it takes
    /// a page more and there is no `spare` one.
    pub fn place(
        &mut self,
        device: &wgpu::Device,
        near: impl IntoIterator<Item = u32>,
        packed: &PackedChunk,
        spare: &mut Option<NewPage>,
    ) -> Option<Allocation> {
        let wide = matches!(packed.indices, ChunkIndices::U32(_));
        let vertices = packed.vertices.len() as u32;
        let index_words = packed.indices.bytes().len().div_ceil(INDEX_WORD as usize) as u32;
        if !self.shared || vertices > PAGE_VERTICES || index_words > PAGE_INDEX_WORDS {
            let page = dedicated_page(device, None, packed);
            return Some(Allocation {
                page: self.insert(page),
                vertex: 0,
                vertices,
                index_word: 0,
                index_words,
                origin: 0,
                wide,
            });
        }
        let mut pages = near.into_iter().chain(self.recent);
        let found = pages.find_map(|page| self.allocate_in(page, vertices, index_words, wide));
        let found = found.or_else(|| {
            (0..self.pages.len() as u32)
                .find_map(|page| self.allocate_in(page, vertices, index_words, wide))
        });
        let allocation = found.or_else(|| {
            let page = self.insert(spare.take()?.0);
            self.allocate_in(page, vertices, index_words, wide)
        })?;
        self.recent = Some(allocation.page);
        Some(allocation)
    }

    /// Where the vertices, the origin and the indices of a section placed by `place` go.
    pub fn targets(&self, allocation: &Allocation) -> [(wgpu::Buffer, u64); 3] {
        let page = self.pages[allocation.page as usize]
            .as_ref()
            .expect("it has a place");
        [
            (
                page.vertices.clone(),
                u64::from(allocation.vertex) * VERTEX_BYTES,
            ),
            (
                page.vertices.clone(),
                page.origins + u64::from(allocation.origin) * ORIGIN_BYTES,
            ),
            (
                page.indices.clone(),
                u64::from(allocation.index_word) * INDEX_WORD,
            ),
        ]
    }

    /// Whether little room is left in the page the last section went to, so that another will
    /// soon be wanted.
    pub fn nearly_full(&self) -> bool {
        let page = self
            .recent
            .and_then(|page| self.pages[page as usize].as_ref());
        page.and_then(|page| page.shared.as_ref())
            .is_none_or(|shared| {
                shared.vertices.free() < PAGE_VERTICES / 4
                    || shared.index_words.free() < PAGE_INDEX_WORDS / 4
            })
    }

    pub fn release(&mut self, allocation: Allocation) {
        self.release_space(allocation);
        self.drop_if_empty(allocation.page);
    }

    /// Draws `indices` of a section, first binding its page's buffers when
    /// they are not the ones in `bound`.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bound: &mut Bound,
        allocation: &Allocation,
        indices: Range<u32>,
    ) {
        let page = self.pages[allocation.page as usize].as_ref().unwrap();
        let origin_per_draw = self.origin_per_draw && page.shared.is_some();
        self.bind(pass, bound, allocation.page, allocation.wide);
        let first = allocation.first_index();
        let indices = first + indices.start..first + indices.end;
        let base_vertex = allocation.vertex as i32;
        if origin_per_draw {
            let origin = page.origins + u64::from(allocation.origin) * ORIGIN_BYTES;
            pass.set_vertex_buffer(1, page.vertices.slice(origin..origin + ORIGIN_BYTES));
            pass.draw_indexed(indices, base_vertex, 0..1);
        } else {
            pass.draw_indexed(
                indices,
                base_vertex,
                allocation.origin..allocation.origin + 1,
            );
        }
    }

    fn is_shared(&self, page: u32) -> bool {
        self.pages[page as usize]
            .as_ref()
            .is_some_and(|page| page.shared.is_some())
    }

    fn insert(&mut self, page: Page) -> u32 {
        if let Some(index) = self.pages.iter().position(Option::is_none) {
            self.pages[index] = Some(page);
            index as u32
        } else {
            self.pages.push(Some(page));
            self.pages.len() as u32 - 1
        }
    }

    fn allocate_in(
        &mut self,
        page: u32,
        vertices: u32,
        index_words: u32,
        wide: bool,
    ) -> Option<Allocation> {
        let shared = self
            .pages
            .get_mut(page as usize)?
            .as_mut()?
            .shared
            .as_mut()?;
        let &origin = shared.origins.last()?;
        let vertex = shared.vertices.allocate(vertices)?;
        let Some(index_word) = shared.index_words.allocate(index_words) else {
            shared.vertices.release(vertex..vertex + vertices);
            return None;
        };
        shared.origins.pop();
        shared.sections += 1;
        Some(Allocation {
            page,
            vertex,
            vertices,
            index_word,
            index_words,
            origin,
            wide,
        })
    }

    fn release_space(&mut self, allocation: Allocation) {
        let Some(Some(page)) = self.pages.get_mut(allocation.page as usize) else {
            return;
        };
        if let Some(shared) = &mut page.shared {
            let Allocation {
                vertex,
                vertices,
                index_word,
                index_words,
                origin,
                ..
            } = allocation;
            shared.vertices.release(vertex..vertex + vertices);
            shared
                .index_words
                .release(index_word..index_word + index_words);
            shared.origins.push(origin);
            shared.sections -= 1;
        }
    }

    /// Frees a page holding no sections. A one-section page always goes.
    fn drop_if_empty(&mut self, page: u32) {
        let Some(slot) = self.pages.get_mut(page as usize) else {
            return;
        };
        if slot
            .as_ref()
            .is_some_and(|p| p.shared.as_ref().is_none_or(|shared| shared.sections == 0))
        {
            *slot = None;
            if self.recent == Some(page) {
                self.recent = None;
            }
            while self.pages.last().is_some_and(Option::is_none) {
                self.pages.pop();
            }
        }
    }
}

fn new_shared_page(device: &wgpu::Device) -> Page {
    let buffer = |label, size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    Page {
        vertices: buffer(
            "Terrain page vertices",
            PAGE_VERTEX_BYTES,
            wgpu::BufferUsages::VERTEX,
        ),
        indices: buffer(
            "Terrain page indices",
            PAGE_INDEX_BYTES,
            wgpu::BufferUsages::INDEX,
        ),
        origins: PAGE_VERTEX_BYTES - ORIGIN_TABLE,
        shared: Some(Shared {
            vertices: Space::new(PAGE_VERTICES),
            index_words: Space::new(PAGE_INDEX_WORDS),
            origins: (0..PAGE_ORIGINS).rev().collect(),
            sections: 0,
        }),
    }
}

/// One section's own buffers: its vertices with the origin after them, reused
/// while the new geometry fits, as per-section buffers always were.
fn dedicated_page(device: &wgpu::Device, previous: Option<Page>, packed: &PackedChunk) -> Page {
    let vertex_bytes = size_of_val(packed.vertices.as_slice()) as u64;
    let index_bytes = (packed.indices.bytes().len() as u64).next_multiple_of(INDEX_WORD);
    let (vertices, indices) = previous.map_or((None, None), |page| {
        (Some(page.vertices), Some(page.indices))
    });
    let buffer = |existing: Option<wgpu::Buffer>, size: u64, usage| {
        existing
            .filter(|buffer| buffer.size() >= size)
            .unwrap_or_else(|| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Dynamic mesh"),
                    size: size.next_power_of_two().max(4),
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
    };
    Page {
        vertices: buffer(
            vertices,
            vertex_bytes + ORIGIN_BYTES,
            wgpu::BufferUsages::VERTEX,
        ),
        indices: buffer(indices, index_bytes, wgpu::BufferUsages::INDEX),
        origins: vertex_bytes,
        shared: None,
    }
}

#[cfg(test)]
mod tests;
