//! The land beyond the full-detail chunks (`far_land`): square tiles of plain faces, drawn
//! after the chunks and before the sky. Each column of chunks is drawn either in full or by
//! a tile, never both and never neither: one mask (`Near`) says which, and the chunks, their
//! water and the tiles all go by it. The shader has it as a small texture, one texel a chunk,
//! and leaves a tile's fragments out where a chunk is drawn. Faces are textured from the
//! terrain atlas as a chunk's are; too far off for its texels to be told apart, a face
//! takes its tile's average colour instead, from a second small texture.
//!
//! Every tile's faces are in one buffer (`Faces`), 12 bytes each. The card goes through those
//! of the tiles in view before they are drawn and lists the ones that can show (`cull`,
//! `lod_cull.wgsl`): far off, most are smaller than a pixel and lie between the pixels'
//! centres. What it lists is in the order it was in, so nothing of the picture changes. A
//! card that cannot do that is given the faces as they are, a draw for each run of them.

use std::collections::HashMap;

use super::*;
use crate::far_land::{
    CURTAINS, DOWN, EAST, FACINGS, LodChanges, LodFace, NORTH, PLANTS, SOUTH, TileKey, UP, WEST,
};

mod cull;
pub(super) use cull::suits;
use cull::{Cull, Run};

/// The mask is this many chunks a side, wrapped: it tells of the chunks within `REACH` of
/// the camera's own.
const MASK: i32 = 64;
const REACH: i32 = 31;

/// How many pixels high a block is where the gaps in its leaves can last be seen through,
/// and where a plant can last be told from the ground.
const LEAFY: f64 = 5.;
const PLANTED: f64 = 3.;

/// Which columns the renderer draws in full while there is land beyond them.
pub(super) struct Near {
    center: ChunkPos,
    /// How many chunks from the camera's they reach.
    radius: i32,
    /// `Renderer::columns_changed` when it was worked out.
    revision: u64,
    mask: Vec<u8>,
}

impl Near {
    fn texel((cx, cz): ChunkPos) -> usize {
        (cz.rem_euclid(MASK) * MASK + cx.rem_euclid(MASK)) as usize
    }
    pub(super) fn holds(&self, key: ChunkPos) -> bool {
        (key.0 - self.center.0).abs() <= self.radius
            && (key.1 - self.center.1).abs() <= self.radius
            && self.mask[Self::texel(key)] != 0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LodUniform {
    /// The corner of the camera's chunk, less the camera's rounded place: x and z. Then
    /// that chunk's place in the mask.
    chunk: [f32; 4],
    /// How bright each level of light is, from 0 to 15; then the level of open daylight, and
    /// how far the chunks drawn in full reach, in blocks.
    light: [[f32; 4]; 4],
    day: [f32; 4],
    /// `far_land::shades`.
    shades: [u8; 128],
}

/// Faces there is first room for, and the bytes of one.
const ROOM: u32 = 1 << 18;
const FACE: u64 = size_of::<LodFace>() as u64;
/// Tiles nearer than this are drawn before the rest is held against what they hide.
const HIDING: f32 = 384.;
/// The rest is held against it when there are more faces than this, from over all the land
/// and from among it.
const OVER: u32 = 1 << 21;
/// The highest the land can be.
const WORLD_TOP: f64 = 128.;
const AMONG: u32 = 1 << 18;
/// Faces to an instance of a draw of what `cull` lists (`BATCH` in `lod_face.wgsl`).
const BATCH: u32 = 4096;

/// The buffer every tile's faces are in, and which stretches of it are free: each one's first
/// face and how many, in order.
struct Faces {
    buffer: wgpu::Buffer,
    capacity: u32,
    /// The most it may grow to.
    most: u32,
    /// The shaders read it (`Draws::Culled`); or else it is drawn as vertices.
    read: bool,
    free: Vec<(u32, u32)>,
}

impl Faces {
    fn new(device: &wgpu::Device, most: u32, read: bool) -> Self {
        let capacity = ROOM.min(most);
        Self {
            buffer: Self::buffer(device, capacity, read),
            capacity,
            most,
            read,
            free: vec![(0, capacity)],
        }
    }
    fn buffer(device: &wgpu::Device, faces: u32, read: bool) -> wgpu::Buffer {
        let culled = if read {
            wgpu::BufferUsages::STORAGE
        } else {
            wgpu::BufferUsages::VERTEX
        };
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Far land's faces"),
            size: u64::from(faces) * FACE,
            usage: culled | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }
    /// A stretch of `count` faces, if there is one: where it starts.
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
    /// Makes room for `count` more faces: a buffer half as large again, with what this one
    /// holds. Whether it could: not past what the card allows.
    fn grow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, count: u32) -> bool {
        let wanted = (self.capacity + self.capacity / 4).max(self.capacity + count);
        let capacity = wanted.min(self.most);
        if capacity < self.capacity + count {
            return false;
        }
        let buffer = Self::buffer(device, capacity, self.read);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &buffer, 0, u64::from(self.capacity) * FACE);
        queue.submit([encoder.finish()]);
        self.buffer = buffer;
        self.give(self.capacity, capacity - self.capacity);
        self.capacity = capacity;
        true
    }
}

#[derive(Clone, Copy)]
struct Tile {
    /// The first of its faces, and how many.
    first: u32,
    faces: u32,
    /// Where the faces that look each way begin (`far_land::FACINGS`).
    starts: [u32; FACINGS + 1],
    /// The lowest and the highest its faces reach.
    heights: (f32, f32),
}

pub(super) struct Tiles {
    /// What finds the faces that show, or else what draws them all.
    draws: Draws,
    uniform: wgpu::Buffer,
    mask: wgpu::Texture,
    /// Each atlas tile's average colour, and its average alpha.
    averages: wgpu::Texture,
    /// Their views, for the bind groups made again when a buffer is.
    views: [wgpu::TextureView; 2],
    /// Two triangles for each of `BATCH` faces.
    indices: wgpu::Buffer,
    faces: Faces,
    tiles: HashMap<TileKey, Tile>,
    shown: Vec<TileKey>,
    /// Those of `shown` with anything in them, side by side to be gone through each frame,
    /// the nearest to `listed_from` first; or what there is to draw has changed since.
    listed: Vec<(TileKey, Tile)>,
    listed_from: Option<glam::DVec3>,
    /// Of `shown`, what to draw this frame: whole tiles' faces less those turned away.
    visible: Vec<Draw>,
    pub(super) triangles: usize,
    /// How far the land is drawn, in blocks, and how many chunks from the camera's own are
    /// drawn in full, while there is land beyond them.
    pub(super) distance: Option<f32>,
    radius: i32,
    pub(super) near: Option<Near>,
    /// Every face in view is drawn, to compare.
    keep_all: bool,
    /// What the mask's texture holds is out of date.
    unsent: bool,
}

/// How the faces are drawn.
enum Draws {
    /// Those that show, as the card lists them.
    Culled(Box<Cull>),
    /// All of them, a draw a run: the pipelines for the tiles some of which is left out and
    /// for those drawn whole, and the origin of each run's tile.
    Direct {
        cut: wgpu::RenderPipeline,
        whole: wgpu::RenderPipeline,
        layout: wgpu::BindGroupLayout,
        bindings: Option<wgpu::BindGroup>,
        origins: Option<wgpu::Buffer>,
    },
}

/// What of a tile may be left out (`fs_lod`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// What chunks drawn in full are over, or gaps in leaves: those tiles are the nearest.
    Near,
    /// Nothing.
    Whole,
    /// What the fog hides.
    Far,
}

/// A run of a tile's faces to draw.
#[derive(Clone, Copy)]
struct Draw {
    first: u32,
    faces: u32,
    origin: [f32; 4],
    part: Part,
    /// How far off the tile is, for the nearest to be drawn first.
    distance: f32,
}

impl Tiles {
    pub(super) fn new(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &wgpu::BindGroupLayout,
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
        let views = [&mask, &averages].map(|texture| texture.create_view(&Default::default()));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Far land"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("terrain.wgsl"),
                    include_str!("lod_face.wgsl"),
                    include_str!("lod.wgsl"),
                )
                .into(),
            ),
        });
        let culled = cull::able(device) && cull::suits(adapter);
        let layout = layout(device, culled);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Far land"),
            bind_group_layouts: &[Some(scene), Some(&layout)],
            ..Default::default()
        });
        let pipeline = |vertex, fragment| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Far land"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: if culled {
                        &[]
                    } else {
                        &[Some(wgpu::VertexBufferLayout {
                            array_stride: FACE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &wgpu::vertex_attr_array![0 => Uint32x3],
                        })]
                    },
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
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let draws = if culled {
            let pipelines = cull::Pipelines {
                listed: [
                    pipeline("vs_lod_near", "fs_lod"),
                    pipeline("vs_lod_whole", "fs_lod_whole"),
                    pipeline("vs_lod_far", "fs_lod"),
                ],
                cut: pipeline("vs_lod_run", "fs_lod"),
                whole: pipeline("vs_lod_run", "fs_lod_whole"),
            };
            Draws::Culled(Box::new(Cull::new(device, pipelines, layout)))
        } else {
            Draws::Direct {
                cut: pipeline("vs_lod_direct", "fs_lod"),
                whole: pipeline("vs_lod_direct", "fs_lod_whole"),
                layout,
                bindings: None,
                origins: None,
            }
        };
        let order: Vec<u16> = (0..BATCH as u16)
            .flat_map(|face| [0, 1, 2, 0, 2, 3].map(|corner| face * 4 + corner))
            .collect();
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Far land's corners"),
            contents: bytemuck::cast_slice(&order),
            usage: wgpu::BufferUsages::INDEX,
        });
        // As many faces as one buffer may hold, and be read from by the shaders.
        let limits = device.limits();
        let mut most = limits.max_buffer_size;
        if culled {
            most = most.min(limits.max_storage_buffer_binding_size);
        }
        let most = (most / FACE).min(u64::from(u32::MAX >> 3)) as u32;
        let tiles = Self {
            draws,
            uniform,
            mask,
            averages,
            views,
            indices,
            faces: Faces::new(device, most, culled),
            tiles: HashMap::new(),
            shown: Vec::new(),
            listed: Vec::new(),
            listed_from: None,
            visible: Vec::new(),
            triangles: 0,
            distance: None,
            radius: 0,
            near: None,
            keep_all: false,
            unsent: true,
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

    /// Whether some of the land is to be found and drawn in a pass after the chunks'.
    pub(super) fn waits(&self) -> bool {
        self.distance.is_some()
            && !self.visible.is_empty()
            && matches!(&self.draws, Draws::Culled(cull) if !cull.idle())
    }

    /// Has the card find which of the faces that wait show past what is drawn already, whose
    /// depth this is.
    pub(super) fn cull(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
    ) {
        if let Draws::Culled(cull) = &self.draws {
            cull.encode(device, encoder, depth);
        }
    }

    /// Draws those found.
    pub(super) fn draw_found(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Draws::Culled(cull) = &self.draws {
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
            cull.draw(pass);
        }
    }

    #[cfg(test)]
    pub(super) fn read_draws(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Option<wgpu::Buffer> {
        match &self.draws {
            Draws::Culled(cull) => Some(cull.read_draws(device, encoder)),
            Draws::Direct { .. } => None,
        }
    }

    /// Draws the tiles in view but for those that wait. The scene's bind group is already set.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.distance.is_none() || self.visible.is_empty() {
            return;
        }
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        let (cut, whole, bindings) = match &self.draws {
            Draws::Culled(cull) => return cull.draw_plain(pass),
            Draws::Direct {
                cut,
                whole,
                bindings: Some(bindings),
                ..
            } => (cut, whole, bindings),
            Draws::Direct { .. } => return,
        };
        let mut last = None;
        for (at, run) in self.visible.iter().enumerate() {
            let left_out = run.part != Part::Whole;
            if last != Some(left_out) {
                last = Some(left_out);
                pass.set_pipeline(if left_out { cut } else { whole });
            }
            pass.set_bind_group(1, bindings, &[at as u32 * ORIGIN]);
            let from = u64::from(run.first) * FACE;
            let to = from + u64::from(run.faces) * FACE;
            pass.set_vertex_buffer(0, self.faces.buffer.slice(from..to));
            pass.draw_indexed(0..6, 0, 0..run.faces);
        }
    }

    /// Hands the card what is in view: what `cull` is to go through, or each run's origin.
    /// `find` says whether it may be asked which faces show, and `over` that the eye is over
    /// all the land.
    fn send_runs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &cull::View,
        (find, over): (bool, bool),
    ) {
        match &mut self.draws {
            Draws::Culled(cull) => {
                let shared = [
                    self.uniform.as_entire_binding(),
                    wgpu::BindingResource::TextureView(&self.views[0]),
                    wgpu::BindingResource::TextureView(&self.views[1]),
                ];
                // The nearest tiles hide most of what is behind them, and are drawn before it.
                // From over the land they hide little, and to find what does not show takes
                // as long as a million faces do to draw.
                let waiting = |run: &&Draw| run.part != Part::Near && run.distance >= HIDING;
                let waits = find && {
                    let faces = self.visible.iter().filter(waiting).map(|run| run.faces);
                    faces.sum::<u32>() > if over { OVER } else { AMONG }
                };
                let found = self.visible.iter().filter(|run| waits && waiting(run));
                let plain = self.visible.iter().filter(|run| !(waits && waiting(run)));
                let runs = |run: &Draw| (run.part, run_of(run));
                let (found, plain) = (found.map(runs), plain.map(runs));
                cull.prepare(
                    device,
                    queue,
                    view,
                    found,
                    plain,
                    &self.faces.buffer,
                    shared,
                );
            }
            Draws::Direct {
                layout,
                bindings,
                origins,
                ..
            } => {
                let bytes = self.visible.len().max(1) as u64 * u64::from(ORIGIN);
                if origins.as_ref().is_none_or(|held| held.size() < bytes) {
                    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("Far land's origins"),
                        size: bytes * 2,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    *bindings = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Far land"),
                        layout,
                        entries: &[
                            entry(2, self.uniform.as_entire_binding()),
                            entry(3, wgpu::BindingResource::TextureView(&self.views[0])),
                            entry(4, wgpu::BindingResource::TextureView(&self.views[1])),
                            entry(
                                9,
                                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &buffer,
                                    offset: 0,
                                    size: std::num::NonZeroU64::new(16),
                                }),
                            ),
                        ],
                    }));
                    *origins = Some(buffer);
                }
                let mut values = vec![[0_f32; 4]; self.visible.len() * ORIGIN as usize / 16];
                for (value, run) in values
                    .iter_mut()
                    .step_by(ORIGIN as usize / 16)
                    .zip(&self.visible)
                {
                    *value = run.origin;
                }
                let buffer = origins.as_ref().expect("the buffer was just made");
                queue.write_buffer(buffer, 0, bytemuck::cast_slice(&values));
            }
        }
    }

    /// The triangles of what was last found in view, and the draws they take.
    pub(super) fn drawn(&self) -> (usize, usize) {
        (self.triangles, self.visible.len())
    }

    /// Lists the tiles to go through, if they or the eye are elsewhere than they were. A
    /// frame's own order is found in no time from one that is nearly so.
    fn list(&mut self, eye: glam::DVec3) {
        const STILL_NEAR: f64 = 16.;
        if (self.listed_from).is_some_and(|last| last.distance(eye) < STILL_NEAR) {
            return;
        }
        self.listed_from = Some(eye);
        self.listed.clear();
        let shown = self.shown.iter().map(|&key| (key, self.tiles[&key]));
        self.listed.extend(shown.filter(|(_, tile)| tile.faces > 0));
        self.listed.sort_by_cached_key(|(key, _)| {
            let ((x, z), side) = (key.origin(), f64::from(key.side()));
            let beside = |least: i32, at: f64| {
                let least = f64::from(least) - at;
                least.max(-least - side).max(0.)
            };
            (beside(x, eye.x).hypot(beside(z, eye.z)) * 16.) as u64
        });
    }

    /// Where the tiles in view are.
    #[cfg(test)]
    fn tiles_in_view(&self) -> std::collections::HashSet<[u32; 4]> {
        let origins = self.visible.iter().map(|run| run.origin);
        origins.map(|origin| origin.map(f32::to_bits)).collect()
    }

    /// Forgets every tile, and gives their room up.
    fn clear(&mut self, device: &wgpu::Device) {
        self.tiles.clear();
        self.shown.clear();
        self.listed_from = None;
        self.visible.clear();
        if self.faces.capacity > ROOM {
            self.faces = Faces::new(device, self.faces.most, self.faces.read);
            self.forget_bindings();
        } else {
            self.faces.free = vec![(0, self.faces.capacity)];
        }
    }

    /// The faces are in another buffer: what was bound to the last is to be made again.
    fn forget_bindings(&mut self) {
        if let Draws::Culled(cull) = &mut self.draws {
            cull.forget_bindings();
        }
    }

    /// Lets a tile's faces go.
    fn release(&mut self, tile: Tile) {
        if tile.faces > 0 {
            self.faces.give(tile.first, tile.faces);
        }
    }

    /// Finds room for `count` faces, and makes some if there is none; or none can be made.
    fn room(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, count: u32) -> Option<u32> {
        if let Some(first) = self.faces.take(count) {
            return Some(first);
        }
        if !self.faces.grow(device, queue, count) {
            return None;
        }
        self.forget_bindings();
        self.faces.take(count)
    }
}

/// How far apart the origins of the runs drawn one by one are, as a uniform's offsets must be.
const ORIGIN: u32 = 256;

fn run_of(draw: &Draw) -> Run {
    Run {
        origin: draw.origin,
        first: draw.first,
        count: draw.faces,
        group: 0,
        unused: 0,
    }
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

/// What the land is drawn with: its light, the mask and the averages, and then the faces the
/// card lists or the origin of the tile drawn.
fn layout(device: &wgpu::Device, culled: bool) -> wgpu::BindGroupLayout {
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let buffer = |ty, dynamic, size| wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: dynamic,
        min_binding_size: std::num::NonZeroU64::new(size),
    };
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    use wgpu::{BufferBindingType as Kind, ShaderStages as Stages};
    let mut entries = vec![
        entry(2, Stages::VERTEX_FRAGMENT, buffer(Kind::Uniform, false, 0)),
        entry(3, Stages::FRAGMENT, texture),
        entry(4, Stages::FRAGMENT, texture),
    ];
    if culled {
        let read = buffer(Kind::Storage { read_only: true }, false, 0);
        entries.extend((5..=8).map(|binding| entry(binding, Stages::VERTEX, read)));
    } else {
        entries.push(entry(9, Stages::VERTEX, buffer(Kind::Uniform, true, 16)));
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Far land"),
        entries: &entries,
    })
}

impl Renderer {
    /// How far the land is drawn beyond the chunks, in blocks, and how many chunks from the
    /// camera's are drawn in full; or `None` for the chunks alone: the tiles are forgotten.
    pub fn set_lod(&mut self, land: Option<(f32, i32)>) {
        let before = (self.lod.distance, self.lod.radius);
        self.lod.distance = land.map(|(distance, _)| distance);
        self.lod.radius = land.map_or(0, |(_, radius)| radius.clamp(1, REACH + 1));
        if land.is_none() {
            self.lod.clear(&self.device);
        }
        if before != (self.lod.distance, self.lod.radius) {
            self.lod.near = None;
            self.visibility_settings = None;
            self.water.touch();
        }
    }

    /// The columns drawn in full, if there is land beyond them.
    pub(super) fn near(&self) -> Option<&Near> {
        self.lod.near.as_ref()
    }

    /// Works out which columns are drawn in full, if the camera's chunk or the columns
    /// there are have changed: those that have their meshes and lie wholly within reach.
    pub(super) fn update_near(&mut self, eye: glam::DVec3) {
        if self.lod_reach().is_none() {
            if self.lod.near.take().is_some() {
                self.visibility_settings = None;
                self.water.touch();
            }
            return;
        }
        let center = ((eye.x / 16.).floor() as i32, (eye.z / 16.).floor() as i32);
        let revision = self.columns_changed;
        if self
            .lod
            .near
            .as_ref()
            .is_some_and(|near| near.center == center && near.revision == revision)
        {
            return;
        }
        let radius = self.lod.radius - 1;
        let mut mask = vec![0_u8; (MASK * MASK) as usize];
        for cx in center.0 - radius..=center.0 + radius {
            for (&key, _) in self
                .section_graphs
                .range((cx, center.1 - radius)..=(cx, center.1 + radius))
            {
                mask[Near::texel(key)] = 255;
            }
        }
        let moved = self
            .lod
            .near
            .as_ref()
            .is_none_or(|near| near.center != center || near.mask != mask);
        self.lod.near = Some(Near {
            center,
            radius,
            revision,
            mask,
        });
        if moved {
            self.lod.unsent = true;
            self.visibility_settings = None;
            self.water.touch();
        }
    }

    /// Takes what the land's builder has done since the last frame.
    pub fn update_lod(&mut self, changes: LodChanges) {
        let lod = &mut self.lod;
        if !(changes.shown.is_some()
            || changes.reset
            || !changes.built.is_empty()
            || !changes.dropped.is_empty())
        {
            return;
        }
        lod.listed_from = None;
        if changes.reset {
            lod.clear(&self.device);
        }
        for mesh in changes.built {
            if let Some(old) = lod.tiles.remove(&mesh.key) {
                lod.release(old);
            }
            // A tile with nothing in it (the void) still counts as built.
            let mut faces = mesh.faces.len() as u32;
            let mut first = 0;
            if faces > 0 {
                match lod.room(&self.device, &self.queue, faces) {
                    Some(place) => {
                        first = place;
                        self.queue.write_buffer(
                            &lod.faces.buffer,
                            u64::from(first) * FACE,
                            bytemuck::cast_slice(&mesh.faces),
                        );
                    }
                    // The card has no room for more of the land: it goes without this tile.
                    None => faces = 0,
                }
            }
            lod.tiles.insert(
                mesh.key,
                Tile {
                    first,
                    faces,
                    starts: mesh.starts,
                    heights: mesh.heights,
                },
            );
        }
        // After those built: a tile that came once the camera had left it is in both, and
        // would otherwise be held for good.
        for key in changes.dropped {
            if let Some(tile) = lod.tiles.remove(&key) {
                lod.release(tile);
            }
        }
        if let Some(shown) = changes.shown {
            lod.shown = shown;
        }
        lod.shown.retain(|key| lod.tiles.contains_key(key));
    }

    /// How many of the land's tiles are held, and how many are in view.
    #[cfg(test)]
    pub fn lod_tiles(&self) -> (usize, usize) {
        let slots = self.lod.tiles_in_view();
        (self.lod.tiles.len(), slots.len())
    }

    /// How many bytes the tiles' faces take on the card, and how many of them are held.
    #[cfg(test)]
    pub fn lod_bytes(&self) -> (u64, u64) {
        let held: u32 = self.lod.tiles.values().map(|tile| tile.faces).sum();
        (self.lod.faces.buffer.size(), u64::from(held) * FACE)
    }

    /// Whether the tiles held are drawn, without forgetting them: for timing a frame with
    /// and without them.
    #[cfg(test)]
    pub fn set_lod_distance_for_test(&mut self, distance: Option<f32>) {
        self.lod.distance = distance;
        self.visibility_settings = None;
    }

    /// Whether every face in view is drawn, with none left out for not showing.
    #[cfg(test)]
    pub fn lod_keep_all(&mut self, all: bool) {
        self.lod.keep_all = all;
    }

    /// Three for each triangle of the tiles in view.
    #[cfg(test)]
    pub fn lod_indices(&self) -> u64 {
        self.lod.triangles as u64 * 3
    }

    /// How far the land and its fog reach, while there is land beyond the chunks.
    pub(super) fn lod_reach(&self) -> Option<f32> {
        self.lod.distance.filter(|_| !self.nether)
    }

    /// How far the chunks drawn in full can reach then.
    pub(super) fn near_reach(&self) -> Option<f32> {
        self.lod_reach().map(|_| (self.lod.radius * 16) as f32)
    }

    /// Before a frame, after `update_near`: which tiles are in view, which of their faces,
    /// and the light on them.
    pub(super) fn prepare_lod(&mut self, camera: &Camera) {
        self.lod.visible.clear();
        self.lod.triangles = 0;
        let Some(near) = self.lod.near.take() else {
            return;
        };
        let eye = self.camera_position;
        let center = near.center;
        // Past where the fog is whole nothing shows.
        let fogged = f64::from(
            self.lod_reach().unwrap_or(f32::MAX)
                * self.weather_fog
                * self.mod_fog.map_or(1., |(_, far)| far),
        );
        let mut visible = std::mem::take(&mut self.lod.visible);
        // How many pixels high a block is one block off, zoomed in or not.
        let pixels_at_one = camera.magnification() * self.size.1 as f32 / 2.;
        self.lod.list(eye);
        let frustum = self.frustum.as_ref().filter(|_| self.frustum_culling);
        for (key, tile) in &self.lod.listed {
            let key = *key;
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
            let distance = beside(min.x, max.x).hypot(beside(min.z, max.z));
            if distance > fogged {
                continue;
            }
            // The furthest of it from the eye, whichever way that is.
            let furthest = min.abs().max(max.abs()).length();
            let square = beside(min.x, max.x).max(beside(min.z, max.z));
            let borders = square <= f64::from(near.radius * 16 + 16);
            // How far off a block is still so many pixels high.
            let blocks = |pixels: f64| f64::from(pixels_at_one) / pixels;
            // Near enough for the gaps in leaves to be seen through, and for plants.
            let leafy = distance < blocks(LEAFY);
            let part = match borders || leafy {
                true => Part::Near,
                false if furthest >= fogged => Part::Far,
                false => Part::Whole,
            };
            // A small tile wholly under the chunks drawn in full has nothing to show.
            if key.level <= 2
                && beside(min.x, max.x).max(beside(min.z, max.z)) < f64::from(near.radius * 16)
                && (x >> 4..(x + side) >> 4)
                    .all(|cx| (z >> 4..(z + side) >> 4).all(|cz| near.holds((cx, cz))))
            {
                continue;
            }
            // The faces that can look at the camera: each way's lie in planes within the
            // tile, so one it is behind all of shows none. `min` and `max` are from the eye.
            let mut run: Option<(u32, u32)> = None;
            let mut draw = |(from, to): (u32, u32)| {
                visible.push(Draw {
                    first: tile.first + from,
                    faces: to - from,
                    origin: [x as f32, 0., z as f32, key.cell() as f32],
                    part,
                    distance: distance as f32,
                });
            };
            for (way, seen) in [
                (NORTH, max.z > 0.),
                (WEST, max.x > 0.),
                (UP, min.y < 0.),
                (EAST, min.x < 0.),
                (SOUTH, min.z < 0.),
                (DOWN, max.y > 0.),
                (PLANTS, distance < blocks(PLANTED)),
                (CURTAINS, borders),
            ] {
                let way = usize::from(way);
                let (from, to) = (tile.starts[way], tile.starts[way + 1]);
                if !seen || from == to {
                    continue;
                }
                run = match run {
                    Some((start, end)) if end == from => Some((start, to)),
                    Some(done) => {
                        draw(done);
                        Some((from, to))
                    }
                    None => Some((from, to)),
                };
            }
            if let Some(last) = run {
                draw(last);
            }
        }
        // The nearest first, so that what they hide is not shaded.
        visible.sort_by(|a, b| (a.part.cmp(&b.part)).then(a.distance.total_cmp(&b.distance)));
        self.lod.triangles = visible.iter().map(|run| run.faces as usize * 2).sum();
        self.lod.visible = visible;
        if std::mem::take(&mut self.lod.unsent) {
            self.send_mask(&near.mask);
        }
        // The light of the sky on open ground, as the chunks have it: Beta's table at 15
        // less what the hour takes, lifted by the Brightness setting.
        let day = 15 - self.sky_subtracted.min(15);
        let mut light = [[0.; 4]; 4];
        for level in 0..16_u8 {
            light[usize::from(level / 4)][usize::from(level % 4)] =
                crate::lighting::display_brightness(level, 0);
        }
        // The shader's `camera.position` is the camera's place rounded to a float.
        let rounded = camera.position.as_dvec3();
        let value = LodUniform {
            chunk: [
                (f64::from(center.0) * 16. - rounded.x) as f32,
                (f64::from(center.1) * 16. - rounded.z) as f32,
                center.0.rem_euclid(MASK) as f32,
                center.1.rem_euclid(MASK) as f32,
            ],
            light,
            day: [f32::from(day), (near.radius * 16) as f32, 0., 0.],
            shades: *crate::far_land::shades(),
        };
        self.queue
            .write_buffer(&self.lod.uniform, 0, bytemuck::bytes_of(&value));
        self.lod.near = Some(near);
        if !self.lod.visible.is_empty() {
            let view = cull::View {
                matrix: camera.relative_matrix(self.size.0 as f32 / self.size.1 as f32),
                position: camera.position,
                position_low: camera.position_low(),
            };
            // Two pictures are drawn of an anaglyph, each from its own place.
            let find = !self.anaglyph && !self.lod.keep_all;
            let over = eye.y > WORLD_TOP;
            self.lod
                .send_runs(&self.device, &self.queue, &view, (find, over));
        }
    }

    fn send_mask(&self, mask: &[u8]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.lod.mask,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            mask,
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
    }
}
