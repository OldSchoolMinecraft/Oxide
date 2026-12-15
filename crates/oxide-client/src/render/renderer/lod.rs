//! The land beyond the chunks, for a mod (`modding::mod_lod`): square tiles of plain
//! coloured faces, drawn after the chunks and before the sky. A tile is not drawn where
//! the renderer has a chunk of its own to draw: a small texture, one texel a chunk, says
//! where that is, and the shader leaves those fragments out. Faces are textured from the
//! terrain atlas as a chunk's are; too far off for its texels to be told apart, a face
//! takes its tile's average colour instead, from a second small texture.
//!
//! The tiles' corners are kept in a few large buffers that many tiles share (`Page`), and
//! their origins in one table, as the chunks' sections are (`chunk_pages`): a tile with
//! buffers of its own costs the frame far more to bind than its triangles cost to draw.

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

/// Corners a shared page holds: some fifteen tiles' worth, 6 MiB.
const PAGE: u32 = 1 << 19;
const CORNER: u64 = size_of::<LodVertex>() as u64;
/// A tile's origin in the table: its corner of least x and z, and its cells' width.
const ORIGIN: u64 = 16;

/// A buffer of corners that tiles share, and which stretches of it are free: each one's
/// first corner and how many, in order.
struct Page {
    vertices: wgpu::Buffer,
    capacity: u32,
    free: Vec<(u32, u32)>,
}

impl Page {
    /// A stretch of `count` corners, if the page has one: where it starts.
    fn take(&mut self, count: u32) -> Option<u32> {
        let at = self.free.iter().position(|&(_, room)| room >= count)?;
        let (start, room) = self.free[at];
        if room == count {
            self.free.remove(at);
        } else {
            self.free[at] = (start + count, room - count);
        }
        Some(start)
    }
    /// Gives a stretch back, joining it to the free ones beside it.
    fn give(&mut self, start: u32, count: u32) {
        let at = self.free.partition_point(|&(other, _)| other < start);
        self.free.insert(at, (start, count));
        if at + 1 < self.free.len() && start + count == self.free[at + 1].0 {
            self.free[at].1 += self.free.remove(at + 1).1;
        }
        if at > 0 && self.free[at - 1].0 + self.free[at - 1].1 == start {
            self.free[at - 1].1 += self.free.remove(at).1;
        }
    }
    fn empty(&self) -> bool {
        self.free == [(0, self.capacity)]
    }
}

struct Tile {
    /// The page its corners are in, and the first of them; no page if it has none.
    page: usize,
    first: u32,
    corners: u32,
    /// Its place in the table of origins.
    slot: u32,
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
    /// Base-vertex draws are available, so tiles share pages.
    shared: bool,
    /// Each tile's origin is bound for its draw: choosing it by instance would have wgpu's
    /// OpenGL backend bind the vertex attributes again for each draw.
    origin_per_draw: bool,
    pages: Vec<Option<Page>>,
    /// The table of the tiles' origins, what it holds, and its free places.
    origins: wgpu::Buffer,
    origin_values: Vec<[f32; 4]>,
    origin_free: Vec<u32>,
    tiles: HashMap<TileKey, Tile>,
    shown: Vec<TileKey>,
    /// Of `shown`, the tiles in view this frame.
    visible: Vec<TileKey>,
    /// How far a mod has the land drawn, in blocks, while one does.
    pub(super) distance: Option<f32>,
}

impl Tiles {
    pub(super) fn new(
        adapter: &wgpu::Adapter,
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
                        attributes: &wgpu::vertex_attr_array![0 => Uint8x4, 1 => Unorm8x4, 2 => Uint8x4],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: ORIGIN,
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
            shared: adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::BASE_VERTEX),
            origin_per_draw: adapter.get_info().backend == wgpu::Backend::Gl,
            pages: Vec::new(),
            origins: origin_table(device, 256),
            origin_values: Vec::new(),
            origin_free: Vec::new(),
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
        if !self.origin_per_draw {
            pass.set_vertex_buffer(1, self.origins.slice(..));
        }
        // The tiles in view are in the order of their pages, so each page is bound once.
        let mut bound = usize::MAX;
        for key in &self.visible {
            let tile = &self.tiles[key];
            let Some(page) = self.pages.get(tile.page).and_then(Option::as_ref) else {
                continue;
            };
            if tile.page != bound {
                pass.set_vertex_buffer(0, page.vertices.slice(..));
                bound = tile.page;
            }
            if self.origin_per_draw {
                let at = u64::from(tile.slot) * ORIGIN;
                pass.set_vertex_buffer(1, self.origins.slice(at..at + ORIGIN));
                pass.draw_indexed(0..tile.indices, tile.first as i32, 0..1);
            } else {
                pass.draw_indexed(0..tile.indices, tile.first as i32, tile.slot..tile.slot + 1);
            }
        }
    }

    /// Forgets every tile, and gives their pages up.
    fn clear(&mut self) {
        self.tiles.clear();
        self.pages.clear();
        self.origin_values.clear();
        self.origin_free.clear();
        self.shown.clear();
        self.visible.clear();
    }

    /// Lets a tile's corners and its place among the origins go.
    fn release(&mut self, tile: Tile) {
        if tile.slot != u32::MAX {
            self.origin_free.push(tile.slot);
        }
        if let Some(Some(page)) = self.pages.get_mut(tile.page) {
            page.give(tile.first, tile.corners);
            if page.empty() {
                self.pages[tile.page] = None;
            }
        }
    }

    /// Finds room for `count` corners: in a page that has it, or in a new one. Without
    /// base-vertex draws every tile has a page to itself.
    fn room(&mut self, device: &wgpu::Device, count: u32) -> (usize, u32) {
        if self.shared {
            for (index, page) in self.pages.iter_mut().enumerate() {
                if let Some(first) = page.as_mut().and_then(|page| page.take(count)) {
                    return (index, first);
                }
            }
        }
        let capacity = if self.shared { count.max(PAGE) } else { count };
        let mut page = Page {
            vertices: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Far land tiles"),
                size: u64::from(capacity) * CORNER,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            capacity,
            free: vec![(0, capacity)],
        };
        let first = page.take(count).expect("a new page has room");
        let index = match self.pages.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                self.pages.push(None);
                self.pages.len() - 1
            }
        };
        self.pages[index] = Some(page);
        (index, first)
    }

    /// Puts an origin in the table, which grows when it is full.
    fn place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, origin: [f32; 4]) -> u32 {
        let slot = self.origin_free.pop().unwrap_or_else(|| {
            self.origin_values.push([0.; 4]);
            self.origin_values.len() as u32 - 1
        });
        self.origin_values[slot as usize] = origin;
        if u64::from(slot + 1) * ORIGIN > self.origins.size() {
            self.origins = origin_table(device, self.origin_values.len() as u64 * 2);
            queue.write_buffer(&self.origins, 0, bytemuck::cast_slice(&self.origin_values));
        } else {
            let at = u64::from(slot) * ORIGIN;
            queue.write_buffer(&self.origins, at, bytemuck::bytes_of(&origin));
        }
        slot
    }
}

fn origin_table(device: &wgpu::Device, origins: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Far land tile origins"),
        size: origins * ORIGIN,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Renderer {
    /// How far a mod has the land drawn beyond the chunks, in blocks, or `None` for no
    /// further than the game draws it: the tiles are then forgotten.
    pub fn set_lod(&mut self, distance: Option<f32>) {
        self.lod.distance = distance;
        if distance.is_none() {
            self.lod.clear();
        }
    }

    /// Takes what the land's builder has done since the last frame.
    pub fn update_lod(&mut self, changes: LodChanges) {
        let lod = &mut self.lod;
        if changes.reset {
            lod.clear();
        }
        for key in changes.dropped {
            if let Some(tile) = lod.tiles.remove(&key) {
                lod.release(tile);
            }
        }
        for mesh in changes.built {
            if let Some(old) = lod.tiles.remove(&mesh.key) {
                lod.release(old);
            }
            // A tile with nothing in it (the void) still counts as built.
            let corners = mesh.vertices.len() as u32;
            let (mut page, mut first, mut slot) = (usize::MAX, 0, u32::MAX);
            if corners > 0 {
                (page, first) = lod.room(&self.device, corners);
                let held = lod.pages[page].as_ref().expect("the page was just found");
                self.queue.write_buffer(
                    &held.vertices,
                    u64::from(first) * CORNER,
                    bytemuck::cast_slice(&mesh.vertices),
                );
                let (x, z) = mesh.key.origin();
                let origin = [x as f32, 0., z as f32, mesh.key.cell() as f32];
                slot = lod.place(&self.device, &self.queue, origin);
            }
            lod.tiles.insert(
                mesh.key,
                Tile {
                    page,
                    first,
                    corners,
                    slot,
                    indices: corners / 4 * 6,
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

    /// How many pages the tiles' corners are in.
    #[cfg(test)]
    pub fn lod_pages(&self) -> usize {
        self.lod.pages.iter().flatten().count()
    }

    /// Whether the tiles held are drawn, without forgetting them: for timing a frame with
    /// and without them.
    #[cfg(test)]
    pub fn set_lod_distance_for_test(&mut self, distance: Option<f32>) {
        self.lod.distance = distance;
    }

    /// How many corners the tiles in view have between them, by the triangles drawn.
    #[cfg(test)]
    pub fn lod_indices(&self) -> u64 {
        let lod = &self.lod;
        lod.visible
            .iter()
            .map(|key| u64::from(lod.tiles[key].indices))
            .sum()
    }

    /// How far the fog reaches while a mod has the land drawn further than the game does.
    /// The player's render distance then moves only the fog, by the shares Beta's four
    /// settings have of each other: Far is all of the land, Normal half, Short a quarter
    /// and Tiny an eighth. The chunks are drawn as at Far (`chunk_distance`), and the far
    /// land is as detailed as ever.
    pub(super) fn lod_reach(&self) -> Option<f32> {
        self.lod
            .distance
            .filter(|_| !self.nether)
            .map(|distance| distance.max(256.) * self.render_distance.min(256.) / 256.)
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
        let reach = f64::from(self.chunk_distance());
        // Past where the fog is whole nothing shows.
        let fogged = f64::from(
            self.lod_reach().unwrap_or(f32::MAX)
                * self.weather_fog
                * self.mod_fog.map_or(1., |(_, far)| far),
        );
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
            let beside = |min: f64, max: f64| min.max(-max).max(0.);
            if beside(min.x, max.x).hypot(beside(min.z, max.z)) > fogged {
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
        let mut visible = std::mem::take(&mut self.lod.visible);
        visible.sort_unstable_by_key(|key| self.lod.tiles[key].page);
        self.lod.visible = visible;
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
        // The light of the sky on open ground, as the chunks have it: Beta's table at 15
        // less what the hour takes, lifted by the Brightness setting.
        let light = crate::lighting::display_brightness(15 - self.sky_subtracted.min(15), 0);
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
