//! Coloured light on the GPU: the bricks of `crate::glow` in a 3D texture, the pipelines that
//! light the scene from them, and the halo about what glows (`halo`).
//!
//! None of this exists until a mod has light spread in colour (`set_glow`): until then the
//! renderer has the shaders, pipelines, passes and textures it always had, and draws with
//! them. With it, the same meshes are drawn by pipelines of their own (glow.wgsl).

use super::setup::ScenePipelines;
use super::*;
use crate::glow::{Brick, Halo, SIDE, SectionKey};

mod halo;
pub(super) use halo::HaloPass;

/// Bricks along X and Y of their texture, and how many layers of them there can be: the 256
/// texels a side every device can have hold 14 of 18.
const ACROSS: u32 = 14;
const LAYER: u32 = ACROSS * ACROSS;
const MOST: u32 = LAYER * ACROSS;
/// The index's side along X and Z, in sections. It comes round again past that: more than the
/// 65 chunks that are loaded across at the farthest render distance.
const ROUND: i32 = crate::mesh::GLOW_ROUND;
/// What the index holds for a section not worked out, and for one without light.
const UNKNOWN: u16 = 0;
const DARK: u16 = 1;

/// How the scene is lit from the light's bricks.
#[derive(Clone, Debug, PartialEq)]
pub struct GlowLook {
    /// The colour light has where it is not worked out yet.
    pub lamp: [f32; 3],
    /// The blocks whose light has a colour: they glow themselves where there is a halo.
    pub lamps: Vec<u8>,
    pub halo: Option<Halo>,
}

/// What of a tile glows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
enum Kind {
    /// What the mask says of each texel.
    Mask = 1,
    /// A picture that moves: its bright texels, whichever they are just now.
    Moving = 2,
    /// The mask, on faces the mesher marks alone: a dull block has the same picture.
    Marked = 3,
}

/// The tiles of a block that glow, and the tile of the same thing unlit, if there is one:
/// what differs between the two is what glows.
fn glowing_tiles(id: u8) -> &'static [(u8, Kind, Option<u8>)] {
    use crate::block;
    use Kind::{Marked, Mask, Moving};
    match id {
        block::LAVA_MOVING | block::LAVA_STILL => &[(237, Moving, None), (238, Moving, None)],
        block::TORCH => &[(80, Mask, None)],
        block::FIRE => &[(31, Moving, None), (47, Moving, None)],
        block::FURNACE_LIT => &[(61, Mask, Some(44))],
        block::REDSTONE_ORE_LIT => &[(51, Marked, None)],
        block::REDSTONE_TORCH_LIT => &[(99, Mask, Some(115))],
        block::GLOWSTONE => &[(105, Mask, None)],
        block::PORTAL => &[(14, Moving, None)],
        block::PUMPKIN_LIT => &[(120, Mask, Some(119))],
        block::REPEATER_LIT => &[(147, Mask, Some(131)), (99, Mask, Some(115))],
        _ => &[],
    }
}

fn tile_kinds(lamps: &[u8]) -> [u32; 256] {
    let mut kinds = [0; 256];
    for &id in lamps {
        for &(tile, kind, _) in glowing_tiles(id) {
            kinds[usize::from(tile)] = kind as u32;
        }
    }
    kinds
}

/// How much each texel of the atlas glows, for the tiles that have it from a mask.
fn emission_mask(atlas: &image::RgbaImage, lamps: &[u8]) -> Vec<u8> {
    let (width, height) = atlas.dimensions();
    let mut mask = vec![0; (width * height) as usize];
    // Square tiles, a 16th of the width: the atlas is `assets::ATLAS_ROWS` tall.
    let side = (width / 16, width / 16);
    let texel = |tile: u8, (x, y): (u32, u32)| {
        (
            u32::from(tile % 16) * side.0 + x,
            u32::from(tile / 16) * side.1 + y,
        )
    };
    let color = |tile: u8, at: (u32, u32)| {
        let (x, y) = texel(tile, at);
        atlas.get_pixel(x, y).0
    };
    let bright = |[r, g, b, _]: [u8; 4]| f32::from(r.max(g).max(b)) / 255.;
    let cells = || (0..side.1).flat_map(move |y| (0..side.0).map(move |x| (x, y)));
    for &(tile, kind, unlit) in lamps.iter().flat_map(|id| glowing_tiles(*id)) {
        if kind == Kind::Moving {
            continue;
        }
        let most = cells()
            .map(|at| color(tile, at))
            .filter(|color| color[3] > 25)
            .map(bright)
            .fold(0.01, f32::max);
        for at in cells() {
            let own = color(tile, at);
            if own[3] <= 25 {
                continue;
            }
            let share = bright(own) / most;
            let smooth = |low: f32, high: f32| {
                let t = ((share - low) / (high - low)).clamp(0., 1.);
                t * t * (3. - 2. * t)
            };
            let glows = match unlit.map(|unlit| color(unlit, at)) {
                // What the fire or the lamp within changed, as bright as it is.
                Some(dull) => {
                    let change = (0..3).map(|c| own[c].abs_diff(dull[c])).max().unwrap_or(0);
                    if change > 24 { smooth(0.2, 0.8) } else { 0. }
                }
                // Red ore in grey stone: how far it is from grey.
                None if kind == Kind::Marked => {
                    let grey = own[1].max(own[2]);
                    (f32::from(own[0].saturating_sub(grey)) / 120.).min(1.)
                }
                // The flame on its stick; the bright grains of glowstone.
                None if tile == 80 => smooth(0.62, 0.8),
                None => smooth(0.35, 1.),
            };
            let (x, y) = texel(tile, at);
            mask[(y * width + x) as usize] = (glows * 255.) as u8;
        }
    }
    mask
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlowUniform {
    eye: [f32; 4],
    lamp: [f32; 4],
    faces: [f32; 4],
    look: [f32; 4],
    sky: [f32; 4],
    tiles: [u32; 256],
}

/// The scene's pipelines that light from the bricks, beside the game's they stand in for.
pub(super) struct Pipelines {
    pub terrain: wgpu::RenderPipeline,
    pub chunk: wgpu::RenderPipeline,
    pub chunk_opaque: wgpu::RenderPipeline,
    pub entity: wgpu::RenderPipeline,
    pub particles: wgpu::RenderPipeline,
    pub water: wgpu::RenderPipeline,
    pub hand: wgpu::RenderPipeline,
    pub breaking: wgpu::RenderPipeline,
    /// What of a blended mesh glows, into the scene's alpha.
    pub terrain_glow: wgpu::RenderPipeline,
    pub entity_glow: wgpu::RenderPipeline,
    pub hand_glow: wgpu::RenderPipeline,
    /// The sky's lights, for how much they glow.
    pub sky: SkyGlow,
}

/// The sky's pieces drawn again into the scene's alpha alone, as they glow.
pub(super) struct SkyGlow {
    pub stars: wgpu::RenderPipeline,
    pub celestial: wgpu::RenderPipeline,
    pub sunrise: wgpu::RenderPipeline,
    pub mod_sky: wgpu::RenderPipeline,
}

pub(super) struct Glow {
    look: GlowLook,
    kinds: [u32; 256],
    layout: wgpu::BindGroupLayout,
    /// Made on a thread of their own: DirectX takes seconds to compile them. Until they are
    /// there the game draws its own light.
    pipelines: Option<Pipelines>,
    coming: Option<mpsc::Receiver<(Pipelines, HaloPass)>>,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    index: wgpu::Texture,
    bricks: wgpu::Texture,
    layers: u32,
    mask: wgpu::Texture,
    pub bindings: wgpu::BindGroup,
    /// Which brick a lit section's light is in, and the bricks nothing is in.
    slots: BTreeMap<SectionKey, u32>,
    free: Vec<u32>,
    /// Lit sections there was no room for, the farthest: asked for again when they are near.
    left_out: std::collections::BTreeSet<SectionKey>,
    halo: Option<HaloPass>,
    cleared: bool,
    /// What the uniform holds: only what changed is written again.
    written: Option<GlowUniform>,
    /// The bricks themselves, on OpenGL alone: wgpu copies only the first slice of a 3D
    /// texture there, so a larger one is written again.
    kept: Option<BTreeMap<SectionKey, Brick>>,
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        scene: &wgpu::BindGroupLayout,
        light: &wgpu::BindGroupLayout,
        sky: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Oxide scene in coloured light"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("terrain.wgsl"),
                    "\n",
                    include_str!("glow.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Oxide layout in coloured light"),
            bind_group_layouts: &[Some(scene), None, Some(light)],
            ..Default::default()
        });
        let make = ScenePipelines {
            device,
            module: &module,
            layout: &layout,
            sign_layout: &layout,
            format,
            glow: true,
        };
        Self {
            terrain: make.create(0),
            chunk: make.create(19),
            chunk_opaque: make.create(20),
            entity: make.create(7),
            particles: make.create(8),
            water: make.create(6),
            hand: make.create(2),
            breaking: make.create(14),
            terrain_glow: make.create(21),
            entity_glow: make.create(22),
            hand_glow: make.create(23),
            sky: SkyGlow::new(device, &module, [scene, sky, light], format),
        }
    }
}

impl SkyGlow {
    fn new(
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        layouts: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sky's glow"),
            bind_group_layouts: &layouts.map(Some),
            ..Default::default()
        });
        // The pieces drawn from a mesh take the sky's layout alone, as the game's own sky
        // pipelines do (`meshed_sky_glow` in glow.wgsl): with the light's group as well, such a
        // draw lost the device on DX12.
        let meshed_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sky's glow, meshed"),
            bind_group_layouts: &[Some(layouts[0]), Some(layouts[1])],
            ..Default::default()
        });
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &WORLD_VERTEX_ATTRIBUTES,
        })];
        // What they glow is taken from the alpha, which says how little of a pixel glows.
        let less = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::ReverseSubtract,
        };
        let pipeline = |vs: &str, fs: &str, meshed: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(if meshed { &meshed_layout } else { &layout }),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: if meshed { &buffers } else { &[] },
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent::REPLACE,
                            alpha: less,
                        }),
                        write_mask: wgpu::ColorWrites::ALPHA,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            stars: pipeline("vs_stars", "fs_glow_stars", true),
            celestial: pipeline("vs_celestial", "fs_glow_celestial", false),
            sunrise: pipeline("vs_sunrise", "fs_glow_sunrise", true),
            mod_sky: pipeline("vs_mod_sky", "fs_glow_mod_sky", true),
        }
    }
}

/// A texture that is written from the CPU and sampled.
fn sampled_texture(
    device: &wgpu::Device,
    label: &str,
    [width, height, depth]: [u32; 3],
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    more: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: depth,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | more,
        view_formats: &[],
    })
}

fn brick_texture(device: &wgpu::Device, layers: u32) -> wgpu::Texture {
    let side = SIDE as u32;
    sampled_texture(
        device,
        "Coloured light",
        [ACROSS * side, ACROSS * side, layers * side],
        wgpu::TextureDimension::D3,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::COPY_SRC,
    )
}

fn mask_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    atlas: &image::RgbaImage,
    lamps: &[u8],
) -> wgpu::Texture {
    let (width, height) = atlas.dimensions();
    let texture = sampled_texture(
        device,
        "What of the atlas glows",
        [width, height, 1],
        wgpu::TextureDimension::D2,
        wgpu::TextureFormat::R8Unorm,
        wgpu::TextureUsages::empty(),
    );
    queue.write_texture(
        texture.as_image_copy(),
        &emission_mask(atlas, lamps),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width),
            rows_per_image: Some(height),
        },
        texture.size(),
    );
    texture
}

fn write_brick(queue: &wgpu::Queue, bricks: &wgpu::Texture, slot: u32, brick: &Brick) {
    let side = SIDE as u32;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d {
                x: slot % ACROSS * side,
                y: slot / ACROSS % ACROSS * side,
                z: slot / LAYER * side,
            },
            ..bricks.as_image_copy()
        },
        &brick[..],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 4),
            rows_per_image: Some(side),
        },
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: side,
        },
    );
}

/// How far a section's column is from the eye's, squared.
fn away(((x, z), _): SectionKey, eye: ChunkPos) -> i64 {
    let (dx, dz) = (i64::from(x - eye.0), i64::from(z - eye.1));
    dx * dx + dz * dz
}

impl Glow {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        [scene, sky]: [&wgpu::BindGroupLayout; 2],
        format: wgpu::TextureFormat,
        atlas: &image::RgbaImage,
        look: GlowLook,
    ) -> Self {
        use wgpu::{TextureSampleType as Type, TextureViewDimension as View};
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let texture = |sample_type, view_dimension| wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Coloured light"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, texture(Type::Uint, View::D3)),
                entry(2, texture(Type::Float { filterable: true }, View::D3)),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(4, texture(Type::Float { filterable: true }, View::D2)),
            ],
        });
        let (made, coming) = mpsc::channel();
        let (owned, scene, light, sky) =
            (device.clone(), scene.clone(), layout.clone(), sky.clone());
        std::thread::spawn(move || {
            let pipelines = Pipelines::new(&owned, &scene, &light, &sky, format);
            let _ = made.send((pipelines, HaloPass::new(&owned, format)));
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Coloured light's eye"),
            size: size_of::<GlowUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Coloured light between its cells"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let index = sampled_texture(
            device,
            "Where coloured light is",
            [ROUND as u32, crate::terrain::SECTIONS as u32, ROUND as u32],
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::R16Uint,
            wgpu::TextureUsages::empty(),
        );
        let bricks = brick_texture(device, 1);
        let mask = mask_texture(device, queue, atlas, &look.lamps);
        let bindings = Self::bind(
            device,
            &layout,
            &uniform,
            &sampler,
            [&index, &bricks, &mask],
        );
        Self {
            kinds: tile_kinds(&look.lamps),
            halo: None,
            look,
            layout,
            pipelines: None,
            coming: Some(coming),
            uniform,
            sampler,
            index,
            bricks,
            layers: 1,
            mask,
            bindings,
            slots: BTreeMap::new(),
            free: (0..LAYER).rev().collect(),
            left_out: Default::default(),
            cleared: false,
            written: None,
            kept: (device.adapter_info().backend == wgpu::Backend::Gl).then(BTreeMap::new),
        }
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        textures: [&wgpu::Texture; 3],
    ) -> wgpu::BindGroup {
        let [index, bricks, mask] =
            textures.map(|texture| texture.create_view(&Default::default()));
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Coloured light"),
            layout,
            entries: &[
                entry(0, uniform.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&index)),
                entry(2, wgpu::BindingResource::TextureView(&bricks)),
                entry(3, wgpu::BindingResource::Sampler(sampler)),
                entry(4, wgpu::BindingResource::TextureView(&mask)),
            ],
        })
    }

    fn rebind(&mut self, device: &wgpu::Device) {
        self.bindings = Self::bind(
            device,
            &self.layout,
            &self.uniform,
            &self.sampler,
            [&self.index, &self.bricks, &self.mask],
        );
    }

    /// Another look with the same pipelines and the same light.
    fn restyle(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atlas: &image::RgbaImage,
        look: GlowLook,
    ) {
        if look.halo.is_none_or(|halo| halo.strength == 0.)
            && let Some(halo) = &mut self.halo
        {
            halo.rest();
        }
        self.kinds = tile_kinds(&look.lamps);
        self.look = look;
        self.remask(device, queue, atlas);
    }

    /// What glows of the atlas's tiles, after it changed.
    pub fn remask(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: &image::RgbaImage) {
        self.mask = mask_texture(device, queue, atlas, &self.look.lamps);
        self.rebind(device);
    }

    /// Forgets every section.
    fn clear(&mut self, queue: &wgpu::Queue) {
        let size = self.index.size();
        let bytes = (size.width * size.height * size.depth_or_array_layers * 2) as usize;
        queue.write_texture(
            self.index.as_image_copy(),
            &vec![0; bytes],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 2),
                rows_per_image: Some(size.height),
            },
            size,
        );
        self.free = (0..self.layers * LAYER).rev().collect();
        self.slots.clear();
        self.left_out.clear();
        if let Some(kept) = &mut self.kept {
            kept.clear();
        }
    }

    fn point(&self, queue: &wgpu::Queue, ((x, z), section): SectionKey, value: u16) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: x.rem_euclid(ROUND) as u32,
                    y: u32::from(section),
                    z: z.rem_euclid(ROUND) as u32,
                },
                ..self.index.as_image_copy()
            },
            &value.to_le_bytes(),
            wgpu::TexelCopyBufferLayout::default(),
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Frees a section's brick.
    fn release(&mut self, key: SectionKey) -> Option<u32> {
        if let Some(kept) = &mut self.kept {
            kept.remove(&key);
        }
        self.slots.remove(&key)
    }

    /// A column that is no longer there.
    fn forget(&mut self, queue: &wgpu::Queue, column: ChunkPos) {
        for section in 0..crate::terrain::SECTIONS as u8 {
            let key = (column, section);
            if let Some(slot) = self.release(key) {
                self.free.push(slot);
            }
            self.left_out.remove(&key);
            self.point(queue, key, UNKNOWN);
        }
    }

    /// Room for a brick: a free one, a larger texture, or that of a section farther away.
    fn room(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: SectionKey,
        eye: ChunkPos,
    ) -> Option<u32> {
        if let Some(slot) = self.free.pop() {
            return Some(slot);
        }
        if self.layers * LAYER < MOST {
            let layers = (self.layers * 2).min(ACROSS);
            let bricks = brick_texture(device, layers);
            if let Some(kept) = &self.kept {
                for (key, brick) in kept {
                    if let Some(slot) = self.slots.get(key) {
                        write_brick(queue, &bricks, *slot, brick);
                    }
                }
            } else {
                let mut encoder = device.create_command_encoder(&Default::default());
                encoder.copy_texture_to_texture(
                    self.bricks.as_image_copy(),
                    bricks.as_image_copy(),
                    self.bricks.size(),
                );
                queue.submit([encoder.finish()]);
            }
            self.free = (self.layers * LAYER..layers * LAYER).rev().collect();
            self.bricks = bricks;
            self.layers = layers;
            self.rebind(device);
            return self.free.pop();
        }
        let farthest = *self.slots.keys().max_by_key(|key| away(**key, eye))?;
        if away(farthest, eye) <= away(key, eye) {
            return None;
        }
        self.point(queue, farthest, UNKNOWN);
        self.left_out.insert(farthest);
        self.release(farthest)
    }

    /// The light of a section; `None` if it has none.
    fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: SectionKey,
        brick: Option<&Brick>,
        eye: ChunkPos,
    ) {
        let Some(brick) = brick else {
            if let Some(slot) = self.release(key) {
                self.free.push(slot);
            }
            self.left_out.remove(&key);
            self.point(queue, key, DARK);
            return;
        };
        let had = self.slots.get(&key).copied();
        let Some(slot) = had.or_else(|| self.room(device, queue, key, eye)) else {
            self.left_out.insert(key);
            self.point(queue, key, UNKNOWN);
            return;
        };
        write_brick(queue, &self.bricks, slot, brick);
        if let Some(kept) = &mut self.kept {
            kept.insert(key, brick.clone());
        }
        if had.is_none() {
            self.slots.insert(key, slot);
            self.left_out.remove(&key);
            self.point(queue, key, slot as u16 + 2);
        }
    }

    /// A section left out for want of room that is now nearer than one with a brick.
    fn wanted(&mut self, eye: ChunkPos) -> Option<SectionKey> {
        let near = *self.left_out.iter().min_by_key(|key| away(**key, eye))?;
        let far = self.slots.keys().map(|key| away(*key, eye)).max();
        (!self.free.is_empty() || far.is_some_and(|far| away(near, eye) < far)).then(|| {
            self.left_out.remove(&near);
            near
        })
    }

    /// Whether a block's light has a colour.
    pub fn lights(&self, block: u8) -> bool {
        self.look.lamps.contains(&block)
    }

    /// Whether anything may glow: a lamp is lit, or the sky's lights glow.
    fn glows(&self, halo: Halo) -> bool {
        halo.strength > 0. && (!self.slots.is_empty() || halo.sky > 0.)
    }

    /// The halo's pass, where something may glow. One without strength is none: what glows is
    /// then drawn bright and the scene goes straight to its target.
    pub fn halo(&self) -> Option<&HaloPass> {
        let glows = self.look.halo.is_some_and(|halo| self.glows(halo));
        self.halo.as_ref().filter(|halo| glows && halo.ready())
    }

    /// The sky's glow, while there is one.
    pub fn sky(&self) -> Option<&SkyGlow> {
        let sky = self.look.halo.is_some_and(|halo| halo.sky > 0.);
        (sky && self.halo().is_some())
            .then(|| self.pipelines.as_ref().map(|pipelines| &pipelines.sky))
            .flatten()
    }

    /// The pipelines, once they are made.
    pub fn pipelines(&self) -> Option<&Pipelines> {
        self.pipelines.as_ref()
    }

    /// Takes the pipelines from the thread that makes them, if it is done.
    fn collect(&mut self) {
        if let Some(made) = self.coming.as_ref().map(mpsc::Receiver::try_recv) {
            match made {
                Ok((pipelines, halo)) => {
                    (self.pipelines, self.halo) = (Some(pipelines), Some(halo));
                    self.coming = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    eprintln!("The shaders for light in colour did not compile: it stays off.");
                    self.coming = None;
                }
            }
        }
    }

    /// Before a frame: where the eye is, and targets of the scene's size.
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &GlowFrame) {
        let around = f64::from(ROUND * 16);
        let shading = crate::lighting::shading();
        let [red, green, blue] = self.look.lamp;
        let mut uniform = GlowUniform {
            eye: [
                frame.eye.x.rem_euclid(around) as f32,
                frame.eye.y as f32,
                frame.eye.z.rem_euclid(around) as f32,
                f32::from(u8::from(frame.flat)),
            ],
            lamp: [
                red,
                green,
                blue,
                shading.map_or(1., |shading| shading.corners),
            ],
            faces: shading.map_or(crate::lighting::FACE_FACTORS, |shading| shading.faces),
            look: [
                f32::from(u8::from(self.look.halo.is_some())),
                f32::from(crate::lighting::display_gamma()) / 100.,
                frame.hand,
                1. / (self.layers * SIDE as u32) as f32,
            ],
            sky: [self.look.halo.map_or(0., |halo| halo.sky), 0., 0., 0.],
            tiles: [0; 256],
        };
        let glows = self.look.halo.is_some_and(|halo| self.glows(halo));
        if let (Some(halo), Some(pass)) = (self.look.halo, &mut self.halo) {
            uniform.tiles = self.kinds;
            if glows {
                pass.prepare(device, queue, halo, frame.size, frame.exact);
            }
        }
        // The eye moves every frame; what glows of the tiles, 4 KB, nearly never.
        let head = std::mem::offset_of!(GlowUniform, tiles);
        let bytes = bytemuck::bytes_of(&uniform);
        match &self.written {
            Some(written) if written.tiles == uniform.tiles => {
                if bytemuck::bytes_of(written)[..head] != bytes[..head] {
                    queue.write_buffer(&self.uniform, 0, &bytes[..head]);
                }
            }
            _ => queue.write_buffer(&self.uniform, 0, bytes),
        }
        self.written = Some(uniform);
    }
}

/// What a frame is drawn from and to.
struct GlowFrame {
    eye: glam::DVec3,
    /// Each face takes the light of one cell: smooth lighting is off.
    flat: bool,
    /// The light at the eye, as the hand has it.
    hand: f32,
    /// The size the scene is drawn at, and whether that is the window's.
    size: (u32, u32),
    exact: bool,
}

impl Renderer {
    /// Has the scene lit from the light's bricks; `None` gives the game's own light back, and
    /// everything that was made for this is gone.
    pub fn set_glow(&mut self, look: Option<GlowLook>, atlas: &Atlas) {
        let Some(look) = look else {
            self.glow = None;
            return;
        };
        match &mut self.glow {
            Some(glow) if glow.look == look => {}
            Some(glow) => glow.restyle(&self.device, &self.queue, &atlas.pixels, look),
            None => {
                let scene = self.terrain_pipeline.get_bind_group_layout(0);
                let sky = self.atmosphere.sunrise_pipeline.get_bind_group_layout(1);
                self.glow = Some(Box::new(Glow::new(
                    &self.device,
                    &self.queue,
                    [&scene, &sky],
                    self.format,
                    &atlas.pixels,
                    look,
                )));
            }
        }
    }

    pub fn clear_glow(&mut self) {
        if let Some(glow) = &mut self.glow {
            glow.clear(&self.queue);
            glow.cleared = true;
        }
    }

    /// Whether the light was forgotten since this was last asked: all of it is to be given
    /// again.
    pub fn take_glow_cleared(&mut self) -> bool {
        (self.glow.as_mut()).is_some_and(|glow| std::mem::take(&mut glow.cleared))
    }

    fn eye_column(&self) -> ChunkPos {
        (
            (self.camera_position.x / 16.).floor() as i32,
            (self.camera_position.z / 16.).floor() as i32,
        )
    }

    /// The light of a section as `crate::glow` has worked it out.
    pub fn set_glow_section(&mut self, key: SectionKey, brick: Option<&Brick>) {
        let eye = self.eye_column();
        if let Some(glow) = &mut self.glow {
            glow.set(&self.device, &self.queue, key, brick, eye);
        }
    }

    pub fn forget_glow(&mut self, column: ChunkPos) {
        if let Some(glow) = &mut self.glow {
            glow.forget(&self.queue, column);
        }
    }

    /// A lit section that was left out and is now near enough to have a place.
    pub fn glow_wanted(&mut self) -> Option<SectionKey> {
        let eye = self.eye_column();
        self.glow.as_mut()?.wanted(eye)
    }

    /// The coloured light as this frame draws with it. A shader pack lights the world itself.
    pub(super) fn glow(&self) -> Option<&Glow> {
        #[cfg(debug_assertions)]
        if self.debug_shaders_active() {
            return None;
        }
        self.glow.as_deref().filter(|glow| glow.pipelines.is_some())
    }

    /// Waits until the light's pipelines are made.
    #[cfg(test)]
    pub fn wait_for_glow(&mut self) {
        if let Some(glow) = &mut self.glow
            && let Some(coming) = glow.coming.take()
        {
            let (pipelines, halo) = coming.recv().expect("the light's shaders compile");
            (glow.pipelines, glow.halo) = (Some(pipelines), Some(halo));
        }
    }

    pub(super) fn prepare_glow(&mut self) {
        let size = self
            .active_scaled_scene()
            .map_or(self.size, |scene| scene.size);
        let frame = GlowFrame {
            eye: self.camera_position,
            flat: self.flat_light,
            hand: self.hand_brightness,
            size,
            exact: size == self.size,
        };
        if let Some(glow) = &mut self.glow {
            glow.collect();
            glow.prepare(&self.device, &self.queue, &frame);
        }
        self.atmosphere.glow_sky = (self.glow.as_ref())
            .and_then(|glow| glow.look.halo)
            .map_or(0., |halo| halo.sky);
    }
}

#[cfg(test)]
mod tests;
