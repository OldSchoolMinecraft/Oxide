//! A shader pack's terrain sections in full vertices, sub-allocated from shared pages as
//! `chunk_pages` keeps the native terrain. A pack draws the terrain in several passes (the
//! shadow map, the G-buffers): with a buffer pair per section, each of its draws bound two
//! buffers, and wgpu's per-binding work at `CommandEncoder::finish` cost more than the
//! frame's GPU time. Sections in one page draw with base vertex and first index offsets,
//! binding buffers only when the page changes. Pages never grow (`chunk_pages` says why).
use super::chunk_pages::Space;
use crate::mesh::Vertex;
use std::ops::Range;

const VERTEX_BYTES: u64 = size_of::<Vertex>() as u64;
/// About 380,000 full vertices: the per-block faces of a few hundred sections.
const PAGE_VERTEX_BYTES: u64 = 32 << 20;
const PAGE_VERTICES: u32 = (PAGE_VERTEX_BYTES / VERTEX_BYTES) as u32;
const PAGE_INDICES: u32 = 2 << 20;

struct Page {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// `None` for a page holding one section too large to share one.
    shared: Option<(Space, Space, u32)>,
}

/// Where one section's full mesh lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Allocation {
    page: u32,
    /// The draws' base vertex.
    vertex: u32,
    vertices: u32,
    first_index: u32,
    indices: u32,
}

impl Allocation {
    pub fn indices(&self) -> u32 {
        self.indices
    }
    #[cfg(test)]
    pub fn bytes(&self) -> u64 {
        u64::from(self.vertices) * VERTEX_BYTES + u64::from(self.indices) * 4
    }
}

/// The page the pass last bound.
pub(super) type Bound = Option<u32>;

pub(super) struct PrismPages {
    /// Base-vertex draws are available, so sections share pages.
    shared: bool,
    pages: Vec<Option<Page>>,
}

impl PrismPages {
    pub fn new(shared: bool) -> Self {
        Self {
            shared,
            pages: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// Stores a section's full mesh, replacing `previous`. Returns `None` for no triangles.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        previous: Option<Allocation>,
        vertices: &[Vertex],
        indices: &[u32],
    ) -> Option<Allocation> {
        if let Some(previous) = previous {
            self.release(previous);
        }
        if vertices.is_empty() || indices.is_empty() {
            return None;
        }
        let (vertex_count, index_count) = (vertices.len() as u32, indices.len() as u32);
        let fits = self.shared && vertex_count <= PAGE_VERTICES && index_count <= PAGE_INDICES;
        let allocation = if fits {
            (0..self.pages.len() as u32)
                .rev()
                .find_map(|page| self.allocate_in(page, vertex_count, index_count))
                .unwrap_or_else(|| {
                    let page = self.insert(Page {
                        vertices: buffer(device, PAGE_VERTEX_BYTES, wgpu::BufferUsages::VERTEX),
                        indices: buffer(
                            device,
                            u64::from(PAGE_INDICES) * 4,
                            wgpu::BufferUsages::INDEX,
                        ),
                        shared: Some((Space::new(PAGE_VERTICES), Space::new(PAGE_INDICES), 0)),
                    });
                    self.allocate_in(page, vertex_count, index_count).unwrap()
                })
        } else {
            let page = self.insert(Page {
                vertices: buffer(
                    device,
                    u64::from(vertex_count) * VERTEX_BYTES,
                    wgpu::BufferUsages::VERTEX,
                ),
                indices: buffer(
                    device,
                    u64::from(index_count) * 4,
                    wgpu::BufferUsages::INDEX,
                ),
                shared: None,
            });
            Allocation {
                page,
                vertex: 0,
                vertices: vertex_count,
                first_index: 0,
                indices: index_count,
            }
        };
        let page = self.pages[allocation.page as usize].as_ref().unwrap();
        queue.write_buffer(
            &page.vertices,
            u64::from(allocation.vertex) * VERTEX_BYTES,
            bytemuck::cast_slice(vertices),
        );
        queue.write_buffer(
            &page.indices,
            u64::from(allocation.first_index) * 4,
            bytemuck::cast_slice(indices),
        );
        Some(allocation)
    }

    pub fn release(&mut self, allocation: Allocation) {
        let Some(page) = self.pages[allocation.page as usize].as_mut() else {
            return;
        };
        let empty = match &mut page.shared {
            Some((vertices, indices, sections)) => {
                vertices.release(allocation.vertex..allocation.vertex + allocation.vertices);
                indices
                    .release(allocation.first_index..allocation.first_index + allocation.indices);
                *sections -= 1;
                *sections == 0
            }
            None => true,
        };
        if empty {
            self.pages[allocation.page as usize] = None;
        }
    }

    /// Draws `indices` of a section's mesh, first binding its page's buffers when they
    /// are not the ones in `bound`.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bound: &mut Bound,
        allocation: &Allocation,
        indices: Range<u32>,
    ) {
        if indices.is_empty() {
            return;
        }
        let Some(page) = self.pages[allocation.page as usize].as_ref() else {
            return;
        };
        if *bound != Some(allocation.page) {
            pass.set_vertex_buffer(0, page.vertices.slice(..));
            pass.set_index_buffer(page.indices.slice(..), wgpu::IndexFormat::Uint32);
            *bound = Some(allocation.page);
        }
        let first = allocation.first_index;
        pass.draw_indexed(
            first + indices.start..first + indices.end,
            allocation.vertex as i32,
            0..1,
        );
    }

    fn allocate_in(
        &mut self,
        page: u32,
        vertex_count: u32,
        index_count: u32,
    ) -> Option<Allocation> {
        let (vertices, indices, sections) = self.pages[page as usize].as_mut()?.shared.as_mut()?;
        let vertex = vertices.allocate(vertex_count)?;
        let Some(first_index) = indices.allocate(index_count) else {
            vertices.release(vertex..vertex + vertex_count);
            return None;
        };
        *sections += 1;
        Some(Allocation {
            page,
            vertex,
            vertices: vertex_count,
            first_index,
            indices: index_count,
        })
    }

    fn insert(&mut self, page: Page) -> u32 {
        match self.pages.iter().position(Option::is_none) {
            Some(free) => {
                self.pages[free] = Some(page);
                free as u32
            }
            None => {
                self.pages.push(Some(page));
                self.pages.len() as u32 - 1
            }
        }
    }
}

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Shader pack terrain page"),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
