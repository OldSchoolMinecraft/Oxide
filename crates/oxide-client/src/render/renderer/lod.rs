//! The land beyond the chunks, for a mod (`modding::mod_lod`): square tiles of plain
//! coloured faces, drawn after the chunks and before the sky. A tile is not drawn where
//! the renderer has a chunk of its own to draw: a small texture, one texel a chunk, says
//! where that is, and the shader leaves those fragments out. Faces are textured from the
//! terrain atlas as a chunk's are; too far off for its texels to be told apart, a face
//! takes its tile's average colour instead, from a second small texture.

use std::collections::HashMap;

use super::*;
use crate::modding::mod_lod::{LodChanges, LodVertex, MAX_FACES, TileKey};

/// The mask is this many chunks a side, wrapped: it tells of the chunks within `REACH` of
/// the camera's own.
const MASK: i32 = 64;
const REACH: i32 = 30;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LodUniform {
    /// The corner of the camera's chunk, less the camera's rounded place: x and z. Then
    /// that chunk's place in the mask.
    chunk: [f32; 4],
    /// The light of day on the land; the rest is unused.
    light: [f32; 4],
}

struct Tile {
    vertices: wgpu::Buffer,
    /// The tile's corner of least x and z, for the instance step.
    origin: wgpu::Buffer,
    indices: u32,
    /// The lowest and the highest its faces reach.
    heights: (f32, f32),
}

pub(super) struct Tiles {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    mask: wgpu::Texture,
    /// Each atlas tile's average colour, and its average alpha.
    averages: wgpu::Texture,
    /// Two triangles for each face a tile can have.
    indices: wgpu::Buffer,
    tiles: HashMap<TileKey, Tile>,
    shown: Vec<TileKey>,
    /// Of `shown`, the tiles in view this frame.
    visible: Vec<TileKey>,
    /// How far a mod has the land drawn, in blocks, while one does.
    pub(super) distance: Option<f32>,
}

impl Tiles {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &wgpu::BindGroupLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        atlas: &Atlas,
    ) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Far land"),
            size: size_of::<LodUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mask = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Far land's chunk mask"),
            size: wgpu::Extent3d {
                width: MASK as u32,
                height: MASK as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let averages = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Far land's tile colours"),
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Far land"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(3),
                texture(4),
            ],
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Far land"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &mask.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &averages.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Far land"),
            bind_group_layouts: &[Some(scene), Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Far land"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_lod"),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<LodVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4, 2 => Uint8x4],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![3 => Float32x4],
                    }),
                ],
                compilation_options: Default::default(),
            },
            // Both sides of a face: a side is seen from whichever of its cells is lower.
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_lod"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let order: Vec<u32> = (0..MAX_FACES as u32)
            .flat_map(|face| [0, 1, 2, 0, 2, 3].map(|corner| face * 4 + corner))
            .collect();
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Far land's faces"),
            contents: bytemuck::cast_slice(&order),
            usage: wgpu::BufferUsages::INDEX,
        });
        let tiles = Self {
            pipeline,
            bindings,
            uniform,
            mask,
            averages,
            indices,
            tiles: HashMap::new(),
            shown: Vec::new(),
            visible: Vec::new(),
            distance: None,
        };
        tiles.set_atlas(queue, atlas);
        tiles
    }

    /// Works out each tile's average colour from the atlas, as it is loaded or changed:
    /// its texels' colour and alpha, the colour weighed by the alpha.
    pub(super) fn set_atlas(&self, queue: &wgpu::Queue, atlas: &Atlas) {
        let side = (atlas.pixels.width() / 16).max(1);
        let mut colors = vec![0_u8; 16 * 16 * 4];
        for (tile, color) in colors.chunks_exact_mut(4).enumerate() {
            let (left, top) = ((tile as u32 % 16) * side, (tile as u32 / 16) * side);
            let (mut sum, mut solid) = ([0_u64; 3], 0_u64);
            for y in top..(top + side).min(atlas.pixels.height()) {
                for x in left..(left + side).min(atlas.pixels.width()) {
                    // Weighed by how much of each texel is there: water is all half there.
                    let texel = atlas.pixels.get_pixel(x, y).0;
                    let alpha = u64::from(texel[3]);
                    solid += alpha;
                    for (sum, value) in sum.iter_mut().zip(texel) {
                        *sum += u64::from(value) * alpha;
                    }
                }
            }
            let average = sum.map(|sum| (sum / solid.max(1)) as u8);
            let share = (solid / u64::from(side * side)).min(255) as u8;
            color.copy_from_slice(&[average[0], average[1], average[2], share]);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.averages,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &colors,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(64),
                rows_per_image: Some(16),
            },
            wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Draws the tiles in view. The scene's bind group is already set.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.distance.is_none() || self.visible.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.bindings, &[]);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for key in &self.visible {
            let tile = &self.tiles[key];
            pass.set_vertex_buffer(0, tile.vertices.slice(..));
            pass.set_vertex_buffer(1, tile.origin.slice(..));
            pass.draw_indexed(0..tile.indices, 0, 0..1);
        }
    }
}

impl Renderer {
    /// How far a mod has the land drawn beyond the chunks, in blocks, or `None` for no
    /// further than the game draws it: the tiles are then forgotten.
    pub fn set_lod(&mut self, distance: Option<f32>) {
        self.lod.distance = distance;
        if distance.is_none() {
            self.lod.tiles.clear();
            self.lod.shown.clear();
            self.lod.visible.clear();
        }
    }

    /// Takes what the land's builder has done since the last frame.
    pub fn update_lod(&mut self, changes: LodChanges) {
        let lod = &mut self.lod;
        if changes.reset {
            lod.tiles.clear();
            lod.shown.clear();
        }
        for key in changes.dropped {
            lod.tiles.remove(&key);
        }
        for mesh in changes.built {
            let (x, z) = mesh.key.origin();
            let buffer = |label, contents, usage| {
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(label),
                        contents,
                        usage,
                    })
            };
            // A tile with nothing in it (the void) still counts as built.
            let corners: &[LodVertex] = if mesh.vertices.is_empty() {
                &[LodVertex {
                    position: [0.; 3],
                    tint: [0; 4],
                    info: [0; 4],
                }]
            } else {
                &mesh.vertices
            };
            lod.tiles.insert(
                mesh.key,
                Tile {
                    vertices: buffer(
                        "Far land tile",
                        bytemuck::cast_slice(corners),
                        wgpu::BufferUsages::VERTEX,
                    ),
                    origin: buffer(
                        "Far land tile origin",
                        bytemuck::cast_slice(&[x as f32, 0., z as f32, 0.]),
                        wgpu::BufferUsages::VERTEX,
                    ),
                    indices: (mesh.vertices.len() / 4 * 6) as u32,
                    heights: mesh.heights,
                },
            );
        }
        if let Some(shown) = changes.shown {
            lod.shown = shown;
        }
        lod.shown.retain(|key| lod.tiles.contains_key(key));
    }

    /// How many of the land's tiles are held, and how many are in view.
    #[cfg(test)]
    pub fn lod_tiles(&self) -> (usize, usize) {
        (self.lod.tiles.len(), self.lod.visible.len())
    }

    /// How far the fog reaches while a mod has the land drawn further than the game does.
    pub(super) fn lod_reach(&self) -> Option<f32> {
        self.lod
            .distance
            .filter(|_| !self.nether)
            .map(|distance| distance.max(self.render_distance))
    }

    /// Before a frame: which chunks the renderer draws itself, which tiles are in view,
    /// and the light on them.
    pub(super) fn prepare_lod(&mut self, camera: &Camera) {
        self.lod.visible.clear();
        if self.lod.distance.is_none() || self.nether {
            return;
        }
        let eye = self.camera_position;
        let center = ((eye.x / 16.).floor() as i32, (eye.z / 16.).floor() as i32);
        // A chunk is the renderer's own to draw when it has a mesh for it and all of it is
        // within the render distance; nearer the edge the octree may leave it out.
        let reach = f64::from(self.render_distance);
        let mut mask = vec![0_u8; (MASK * MASK) as usize];
        let mut last = None;
        for &((cx, cz), _) in self.chunks.keys() {
            if last == Some((cx, cz)) {
                continue;
            }
            last = Some((cx, cz));
            if (cx - center.0).abs() > REACH || (cz - center.1).abs() > REACH {
                continue;
            }
            let far = |chunk: i32, eye: f64| {
                let min = f64::from(chunk) * 16.;
                (eye - min).abs().max((min + 16. - eye).abs())
            };
            if far(cx, eye.x).max(far(cz, eye.z)) <= reach {
                mask[(cz.rem_euclid(MASK) * MASK + cx.rem_euclid(MASK)) as usize] = 255;
            }
        }
        let masked = |cx: i32, cz: i32| {
            (cx - center.0).abs() <= REACH
                && (cz - center.1).abs() <= REACH
                && mask[(cz.rem_euclid(MASK) * MASK + cx.rem_euclid(MASK)) as usize] != 0
        };
        let frustum = self.frustum.as_ref().filter(|_| self.frustum_culling);
        for &key in &self.lod.shown {
            let tile = &self.lod.tiles[&key];
            if tile.indices == 0 {
                continue;
            }
            let (x, z) = key.origin();
            let side = key.side();
            let min = glam::DVec3::new(f64::from(x), f64::from(tile.heights.0), f64::from(z)) - eye;
            let max = glam::DVec3::new(
                f64::from(x + side),
                f64::from(tile.heights.1),
                f64::from(z + side),
            ) - eye;
            let bounds = Bounds {
                min: min.as_vec3(),
                max: max.as_vec3(),
            };
            if frustum.is_some_and(|frustum| !frustum.contains(bounds)) {
                continue;
            }
            // A small tile wholly under the renderer's own chunks has nothing to show.
            if key.level <= 2
                && (x >> 4..(x + side) >> 4)
                    .all(|cx| (z >> 4..(z + side) >> 4).all(|cz| masked(cx, cz)))
            {
                continue;
            }
            self.lod.visible.push(key);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.lod.mask,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &mask,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(MASK as u32),
                rows_per_image: Some(MASK as u32),
            },
            wgpu::Extent3d {
                width: MASK as u32,
                height: MASK as u32,
                depth_or_array_layers: 1,
            },
        );
        // Beta's light of the sky on open ground: its table at 15 less what the hour takes.
        let dark = f32::from(self.sky_subtracted.min(15)) / 15.;
        let light = (1. - dark) / (dark * 3. + 1.) * 0.95 + 0.05;
        // The shader's `camera.position` is the camera's place rounded to a float.
        let rounded = camera.position.as_dvec3();
        let value = LodUniform {
            chunk: [
                (f64::from(center.0) * 16. - rounded.x) as f32,
                (f64::from(center.1) * 16. - rounded.z) as f32,
                center.0.rem_euclid(MASK) as f32,
                center.1.rem_euclid(MASK) as f32,
            ],
            light: [light, 0., 0., 0.],
        };
        self.queue
            .write_buffer(&self.lod.uniform, 0, bytemuck::bytes_of(&value));
    }
}
