//! Clouds with depth, for a mod's weather (`modding::mod_weather`): thousands of cells,
//! each the same six leaning quads drawn from one tile of the terrain atlas, so a cell is
//! one instance of 16 bytes. They take the place of the game's own clouds while a mod's
//! weather is set.

use std::collections::BTreeMap;

use super::*;
use crate::modding::mod_weather::{CloudCell, CloudChanges, cell_shape, side};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Corner {
    position: [f32; 3],
    uv: [f32; 2],
}

/// How far past its own place a cell's leaning quads reach, in cells, with its jitter.
const SPILL: f32 = 1.6;
/// How far, in blocks, the eye may be from where the volume is placed: the walk's bob, and
/// an eye of the red and cyan pair.
const SWAY: f32 = 2.;

struct VolumeChunk {
    /// The chunk's lists of cells, one after another.
    cells: wgpu::Buffer,
    lists: [CellList; 5],
    /// The cells the chunk was built with, drawn or not.
    #[cfg(test)]
    count: u32,
    /// The chunk's middle, in cells from the volume's anchor.
    center: [f32; 2],
    /// What its cells' quads reach, in cells from the volume's anchor.
    min: [f32; 3],
    max: [f32; 3],
}

/// The cells of a chunk that can be seen from one quarter about it: from the west or the
/// east of it and the north or the south (bits 0 and 1 of the list's number), or the fifth
/// list, from anywhere. A cell whose open sides all face away is behind cloud. In a list
/// those open only below come first and those open only above last, so that what is seen
/// from under the chunk is one run of it and what is seen from over it another.
#[derive(Clone, Copy, Default)]
struct CellList {
    start: u32,
    above: u32,
    below: u32,
    end: u32,
}

/// A chunk's cells in its five lists.
fn cell_lists(cells: &[CloudCell]) -> (Vec<CloudCell>, [CellList; 5]) {
    let mut sorted = Vec::new();
    let lists = std::array::from_fn(|list| {
        let sides = match list {
            4 => side::WEST | side::EAST | side::NORTH | side::SOUTH,
            _ => {
                (if list & 1 == 0 {
                    side::WEST
                } else {
                    side::EAST
                }) | (if list & 2 == 0 {
                    side::NORTH
                } else {
                    side::SOUTH
                })
            }
        };
        let upright = side::DOWN | side::UP;
        let mut gather = |wanted: &dyn Fn(u8) -> bool| {
            sorted.extend(cells.iter().filter(|cell| wanted(cell.open)));
            sorted.len() as u32
        };
        let start = gather(&|_| false);
        let above = gather(&|open| open & sides == 0 && open & upright == side::DOWN);
        let below = gather(&|open| open & sides != 0 || open & upright == upright);
        let end = gather(&|open| open & sides == 0 && open & upright == side::UP);
        CellList {
            start,
            above,
            below,
            end,
        }
    });
    (sorted, lists)
}

impl VolumeChunk {
    /// The run of cells to draw for a volume whose anchor is at `origin` from the camera,
    /// and how far off the chunk is, squared; `None` if it is out of sight.
    fn seen(
        &self,
        origin: [f32; 3],
        reach: f32,
        frustum: Option<&Frustum>,
    ) -> Option<(f32, std::ops::Range<u32>)> {
        // A cell is two blocks; a chunk reaches 23 blocks from its middle.
        let x = origin[0] + self.center[0] * 2.;
        let z = origin[2] + self.center[1] * 2.;
        let away = x * x + z * z;
        if away > (reach + 23.) * (reach + 23.) {
            return None;
        }
        // The camera is at zero.
        let min: [f32; 3] = std::array::from_fn(|i| origin[i] + self.min[i] * 2. - SWAY);
        let max: [f32; 3] = std::array::from_fn(|i| origin[i] + self.max[i] * 2. + SWAY);
        let bounds = Bounds {
            min: min.into(),
            max: max.into(),
        };
        if frustum.is_some_and(|frustum| !frustum.contains(bounds)) {
            return None;
        }
        // Beside the chunk along both axes, it is seen from one quarter.
        let beside = |i: usize| min[i] > 0. || max[i] < 0.;
        let list = if beside(0) && beside(2) {
            usize::from(max[0] < 0.) | usize::from(max[2] < 0.) << 1
        } else {
            4
        };
        let list = self.lists[list];
        let cells = if min[1] > 0. {
            list.start..list.below
        } else if max[1] < 0. {
            list.above..list.end
        } else {
            list.start..list.end
        };
        (!cells.is_empty()).then_some((away, cells))
    }
}

pub(super) struct Volume {
    pipeline: wgpu::RenderPipeline,
    corners: wgpu::Buffer,
    indices: wgpu::Buffer,
    chunks: BTreeMap<(i32, i32), VolumeChunk>,
    /// A mod's weather is set: these clouds are drawn, not the game's.
    pub(super) active: bool,
    /// Where the anchor is from the camera, in blocks.
    pub(super) origin: [f32; 3],
    /// The atlas tile a cell is drawn from.
    pub(super) tile: u16,
}

impl Volume {
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shape = cell_shape().map(|(position, uv)| Corner { position, uv });
        let corners = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cloud cell corners"),
            contents: bytemuck::cast_slice(&shape),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let order: Vec<u16> = (0..6_u16)
            .flat_map(|quad| [0, 1, 2, 0, 2, 3].map(|corner| quad * 4 + corner))
            .collect();
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cloud cell indices"),
            contents: bytemuck::cast_slice(&order),
            usage: wgpu::BufferUsages::INDEX,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cloud volume"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_cloud_volume"),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Corner>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<CloudCell>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![2 => Float32x3, 3 => Unorm8x4],
                    }),
                ],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            // As the game's clouds: tested against the world and written, so that what is
            // drawn after them goes behind.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_cloud_volume"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            corners,
            indices,
            chunks: BTreeMap::new(),
            active: false,
            origin: [0.; 3],
            tile: 0,
        }
    }

    /// Whether there is anything of the volume to draw.
    pub(super) fn shows(&self) -> bool {
        self.active && !self.chunks.is_empty()
    }

    /// Draws the chunks within `reach` blocks of the camera and in its view, the nearest
    /// first so that they hide the others' pixels before those are worked out. The
    /// atmosphere's bind group is already set.
    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        reach: f32,
        frustum: Option<&Frustum>,
    ) {
        let mut seen: Vec<_> = self
            .chunks
            .values()
            .filter_map(|chunk| {
                let (away, cells) = chunk.seen(self.origin, reach, frustum)?;
                Some((away, cells, chunk))
            })
            .collect();
        seen.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.corners.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        for (_, cells, chunk) in seen {
            pass.set_vertex_buffer(1, chunk.cells.slice(..));
            pass.draw_indexed(0..36, 0, cells);
        }
    }

    /// The cells the volume holds.
    #[cfg(test)]
    pub(super) fn cells(&self) -> u32 {
        self.chunks.values().map(|chunk| chunk.count).sum()
    }
}

impl Renderer {
    /// Switches the clouds of a mod's weather on, drawn from this atlas tile, or off with
    /// `None`: the game's own clouds are back and the volume's chunks are forgotten.
    pub fn set_cloud_volume(&mut self, tile: Option<u16>) {
        let volume = &mut self.atmosphere.volume;
        volume.active = tile.is_some();
        match tile {
            Some(tile) => volume.tile = tile,
            None => volume.chunks.clear(),
        }
    }

    /// Takes what the clouds' builder has done since the last frame.
    pub fn update_cloud_volume(&mut self, changes: CloudChanges) {
        let volume = &mut self.atmosphere.volume;
        if changes.reset {
            volume.chunks.clear();
        }
        for key in changes.dropped {
            volume.chunks.remove(&key);
        }
        for (key, center, cells) in changes.built {
            if cells.is_empty() {
                // Clear sky: nothing to hold, but nothing stale either.
                volume.chunks.remove(&key);
                continue;
            }
            let reach = |pick: fn(f32, f32) -> f32, from: f32| {
                std::array::from_fn(|axis| {
                    cells
                        .iter()
                        .fold(from, |held, cell| pick(held, cell.position[axis]))
                })
            };
            let min: [f32; 3] = reach(f32::min, f32::INFINITY);
            let max: [f32; 3] = reach(f32::max, f32::NEG_INFINITY);
            let (sorted, lists) = cell_lists(&cells);
            if sorted.is_empty() {
                volume.chunks.remove(&key);
                continue;
            }
            let buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Cloud cells"),
                    contents: bytemuck::cast_slice(&sorted),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            volume.chunks.insert(
                key,
                VolumeChunk {
                    cells: buffer,
                    lists,
                    #[cfg(test)]
                    count: cells.len() as u32,
                    center,
                    min: min.map(|at| at - SPILL),
                    max: max.map(|at| at + SPILL),
                },
            );
        }
        volume.origin = changes.origin;
    }

    /// How many cloud cells the volume holds.
    #[cfg(test)]
    pub fn cloud_volume_cells(&self) -> u32 {
        self.atmosphere.volume.cells()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From anywhere about a chunk, the run drawn has each cell with a side open toward the
    /// camera, once.
    #[test]
    fn a_chunk_draws_every_cell_that_can_be_seen() {
        let cells: Vec<_> = (0..64)
            .map(|open| CloudCell {
                position: [open as f32, 0., 0.],
                color: [0; 3],
                open,
            })
            .collect();
        let (sorted, lists) = cell_lists(&cells);
        for list in 0..5 {
            for height in -1..=1 {
                let run = lists[list];
                let run = match height {
                    -1 => run.start..run.below,
                    1 => run.above..run.end,
                    _ => run.start..run.end,
                };
                let mut drawn: Vec<_> = sorted[run.start as usize..run.end as usize]
                    .iter()
                    .map(|cell| cell.open)
                    .collect();
                drawn.sort_unstable();
                let facing = match list {
                    4 => side::WEST | side::EAST | side::NORTH | side::SOUTH,
                    0 => side::WEST | side::NORTH,
                    1 => side::EAST | side::NORTH,
                    2 => side::WEST | side::SOUTH,
                    _ => side::EAST | side::SOUTH,
                } | match height {
                    -1 => side::DOWN,
                    1 => side::UP,
                    _ => side::DOWN | side::UP,
                };
                let expected: Vec<_> = (0..64).filter(|open| open & facing != 0).collect();
                assert_eq!(drawn, expected, "list {list}, height {height}");
            }
        }
    }
}
