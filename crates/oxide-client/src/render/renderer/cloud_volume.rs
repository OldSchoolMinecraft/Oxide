//! Clouds with depth, for a mod's weather (`modding::mod_weather`): thousands of cells,
//! each the same six leaning quads drawn from one tile of the terrain atlas, so a cell is
//! one instance of 16 bytes. They take the place of the game's own clouds while a mod's
//! weather is set.

use std::collections::BTreeMap;

use super::*;
use crate::modding::mod_weather::{CloudCell, CloudChanges, cell_shape};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Corner {
    position: [f32; 3],
    uv: [f32; 2],
}

struct VolumeChunk {
    cells: wgpu::Buffer,
    count: u32,
    /// The chunk's middle, in cells from the volume's anchor.
    center: [f32; 2],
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
    pub(super) tile: u8,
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

    /// Draws the chunks within `reach` blocks of the camera. The atmosphere's bind group
    /// is already set.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, reach: f32) {
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.corners.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        for chunk in self.chunks.values() {
            // A cell is two blocks; a chunk reaches 23 blocks from its middle.
            let x = self.origin[0] + chunk.center[0] * 2.;
            let z = self.origin[2] + chunk.center[1] * 2.;
            if x * x + z * z > (reach + 23.) * (reach + 23.) {
                continue;
            }
            pass.set_vertex_buffer(1, chunk.cells.slice(..));
            pass.draw_indexed(0..36, 0, 0..chunk.count);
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
    pub fn set_cloud_volume(&mut self, tile: Option<u8>) {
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
            let buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Cloud cells"),
                    contents: bytemuck::cast_slice(&cells),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            volume.chunks.insert(
                key,
                VolumeChunk {
                    cells: buffer,
                    count: cells.len() as u32,
                    center,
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
