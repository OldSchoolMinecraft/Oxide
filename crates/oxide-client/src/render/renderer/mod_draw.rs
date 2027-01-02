//! What mods draw: their HUD layers and screens, as batches of flat shapes with a pipeline
//! of their own. The batches are drawn inside the HUD pass, the HUD layers between the
//! game's HUD and its menus and a screen over everything, so screenshots hold them too.
//!
//! A mod's images and maps are textures held here by the id the mod host gave them.

use std::{collections::HashMap, ops::Range};

use super::*;
use crate::frame_metrics::mod_time::{Stage, stage};
use crate::modding::{
    mod_host::Drawn,
    mod_placed::{Geometry, Instance, Seen, ShapeVertex},
    mod_ui::{self, Material, Source, Vertex},
    mod_world::{Pass, WorldComposite, WorldVertex},
};

struct Texture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
}

#[derive(Default)]
struct Layer {
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    batches: Vec<(wgpu::BindGroup, Range<u32>)>,
}

pub(super) struct ModDraw {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    screen: wgpu::Buffer,
    screen_bindings: wgpu::BindGroup,
    nearest: wgpu::Sampler,
    linear: wgpu::Sampler,
    /// One white texel, for plain colours; one clear texel, for no mask.
    white: wgpu::TextureView,
    clear: wgpu::TextureView,
    textures: HashMap<u32, Texture>,
    /// Layers of the game's GUI sheets, as textures of their own: the font's pages.
    fonts: HashMap<u32, wgpu::TextureView>,
    groups: HashMap<Material, wgpu::BindGroup>,
    /// Goes up when groups are let go of: batches holding them show what is no longer so.
    regrouped: u64,
    /// What the layers were last filled from: the versions of the HUD's and the screen's
    /// drawing, and `regrouped` then.
    filled: [Option<(u64, u64)>; 2],
    /// The size of the window `screen` holds.
    sized: Option<(u32, u32)>,
    /// The HUD layers, then the open screen.
    layers: [Layer; 2],
    /// What they draw in the world, and the pipeline of each `Pass`.
    world: WorldLayer,
    world_pipelines: [wgpu::RenderPipeline; 3],
    /// The shapes they have standing there: their pipelines, the layout of `StandingFrame`,
    /// the shapes on the card by their ids, and each mod's things.
    standing_pipelines: [wgpu::RenderPipeline; 3],
    standing_layout: wgpu::BindGroupLayout,
    shapes: HashMap<u64, CardShape>,
    standing: Vec<StandingLayer>,
}

struct CardShape {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    shape: std::sync::Weak<Geometry>,
}

/// What of the things standing changes with every frame: their anchor from the eye, and the
/// time.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct StandingFrame {
    anchor: [f32; 3],
    clock: f32,
}

/// One mod's things: their instances as they were last sent, and what draws them.
struct StandingLayer {
    version: u64,
    instances: Option<wgpu::Buffer>,
    frame: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    draws: Vec<StandingDraw>,
}

struct StandingDraw {
    pass: Pass,
    shape: u64,
    group: wgpu::BindGroup,
    indices: Range<u32>,
    instances: Range<u32>,
}

#[derive(Default)]
struct WorldLayer {
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    batches: Vec<(Pass, wgpu::BindGroup, Range<u32>)>,
}

/// The pipelines of what mods draw in the world, and of what they have standing there.
/// `scene` is the layout of the scene's own bindings, which hold the camera.
fn world_pipelines(
    device: &wgpu::Device,
    scene: &wgpu::BindGroupLayout,
    batch: &wgpu::BindGroupLayout,
    standing: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> [[wgpu::RenderPipeline; 3]; 2] {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Mod world"),
        source: wgpu::ShaderSource::Wgsl(include_str!("mod_world.wgsl").into()),
    });
    let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Mod world"),
            bind_group_layouts: groups,
            ..Default::default()
        })
    };
    let drawn = [Some(wgpu::VertexBufferLayout {
        array_stride: size_of::<WorldVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4],
    })];
    let stood = [
        Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<ShapeVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Float32x2, 2 => Float32x2,
                3 => Float32x2, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
            ],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Unorm8x4, 12 => Uint32
            ],
        }),
    ];
    let (plain, standing) = (
        layout(&[Some(scene), Some(batch)]),
        layout(&[Some(scene), Some(batch), Some(standing)]),
    );
    [
        (&plain, "vs_world", &drawn[..]),
        (&standing, "vs_standing", &stood[..]),
    ]
    .map(|(layout, entry, buffers)| {
        [Pass::Solid, Pass::Clear, Pass::Through].map(|pass| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Mod world"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(pass == Pass::Solid),
                    // The depth runs from 1 near to 0 far.
                    depth_compare: Some(if pass == Pass::Through {
                        wgpu::CompareFunction::Always
                    } else {
                        wgpu::CompareFunction::GreaterEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if pass == Pass::Through {
                        "fs_through"
                    } else {
                        "fs_world"
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    })
}

fn texel(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> wgpu::TextureView {
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Mod draw texel"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &rgba,
        )
        .create_view(&Default::default())
}

impl ModDraw {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Mod draw"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mod_draw.wgsl").into()),
        });
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Mod draw screen"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Mod draw batch"),
            entries: &[picture(0), sampler(1), picture(2), sampler(3)],
        });
        let standing_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Mod standing"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let [world_pipelines, standing_pipelines] =
            world_pipelines(device, scene, &layout, &standing_layout, format);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Mod draw"),
            bind_group_layouts: &[Some(&screen_layout), Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Mod draw"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mod"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x2,
                        2 => Float32x2,
                        3 => Unorm8x4,
                        4 => Uint32
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mod"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let screen = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mod draw screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let screen_bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Mod draw screen"),
            layout: &screen_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: screen.as_entire_binding(),
            }],
        });
        let make_sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Mod draw"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        Self {
            world_pipelines,
            standing_pipelines,
            standing_layout,
            shapes: HashMap::new(),
            standing: Vec::new(),
            world: WorldLayer::default(),
            pipeline,
            layout,
            screen,
            screen_bindings,
            nearest: make_sampler(wgpu::FilterMode::Nearest),
            linear: make_sampler(wgpu::FilterMode::Linear),
            white: texel(device, queue, [255; 4]),
            clear: texel(device, queue, [0; 4]),
            textures: HashMap::new(),
            fonts: HashMap::new(),
            groups: HashMap::new(),
            regrouped: 0,
            filled: [None; 2],
            sized: None,
            layers: Default::default(),
        }
    }

    fn draws_world(&self) -> bool {
        !self.world.batches.is_empty() || !self.standing.is_empty()
    }

    fn has_batches(&self) -> bool {
        self.layers.iter().any(|layer| !layer.batches.is_empty())
    }

    /// Draws what the mods have in the world that belongs to `pass`. The scene's bindings
    /// are in place.
    pub(super) fn draw_world(&self, pass: &mut wgpu::RenderPass<'_>, part: Pass) {
        self.draw_listed(pass, part);
        for layer in &self.standing {
            let Some(instances) = &layer.instances else {
                continue;
            };
            let mut last = None;
            for draw in layer.draws.iter().filter(|draw| draw.pass == part) {
                let Some(shape) = self.shapes.get(&draw.shape) else {
                    continue;
                };
                if last.is_none() {
                    pass.set_pipeline(&self.standing_pipelines[part as usize]);
                    pass.set_bind_group(2, &layer.bindings, &[]);
                }
                if last != Some(draw.shape) {
                    last = Some(draw.shape);
                    // The stretch of the instances is bound, not named in the draw: OpenGL
                    // knows no first instance.
                    let stride = size_of::<Instance>() as u64;
                    pass.set_vertex_buffer(0, shape.vertices.slice(..));
                    pass.set_vertex_buffer(
                        1,
                        instances.slice(
                            u64::from(draw.instances.start) * stride
                                ..u64::from(draw.instances.end) * stride,
                        ),
                    );
                    pass.set_index_buffer(shape.indices.slice(..), wgpu::IndexFormat::Uint32);
                }
                pass.set_bind_group(1, &draw.group, &[]);
                pass.draw_indexed(
                    draw.indices.clone(),
                    0,
                    0..draw.instances.end - draw.instances.start,
                );
            }
        }
    }

    fn draw_listed(&self, pass: &mut wgpu::RenderPass<'_>, part: Pass) {
        let world = &self.world;
        let (Some(vertices), Some(indices)) = (&world.vertices, &world.indices) else {
            return;
        };
        let mut batches = world
            .batches
            .iter()
            .filter(|batch| batch.0 == part)
            .peekable();
        if batches.peek().is_none() {
            return;
        }
        pass.set_pipeline(&self.world_pipelines[part as usize]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        for (_, group, range) in batches {
            pass.set_bind_group(1, group, &[]);
            pass.draw_indexed(range.clone(), 0, 0..1);
        }
    }

    /// Draws one of the two layers' batches.
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, layer: usize) {
        let layer = &self.layers[layer];
        let (Some(vertices), Some(indices)) = (&layer.vertices, &layer.indices) else {
            return;
        };
        if layer.batches.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.screen_bindings, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        for (group, range) in &layer.batches {
            pass.set_bind_group(1, group, &[]);
            pass.draw_indexed(range.clone(), 0, 0..1);
        }
    }
}

impl Renderer {
    /// Gives a mod's texture its pixels: a new texture, or new pixels for one the same size.
    pub fn upload_mod_texture(&mut self, id: u32, width: u32, height: u32, rgba: &[u8]) {
        if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
            return;
        }
        let draw = &mut self.mod_draw;
        if draw
            .textures
            .get(&id)
            .is_none_or(|held| held.size != (width, height))
        {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Mod image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            draw.textures.insert(
                id,
                Texture {
                    texture,
                    view,
                    size: (width, height),
                },
            );
            // Groups made for the texture this one replaces show the old one.
            for layer in &mut draw.standing {
                layer.version = 0;
            }
            draw.regrouped += 1;
            draw.groups.retain(|material, _| {
                material.source != Source::Texture(id) && material.mask != Some(id)
            });
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &draw.textures[&id].texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Forgets a mod's texture: the mod that held it stopped.
    pub fn drop_mod_texture(&mut self, id: u32) {
        self.forget_standing();
        let draw = &mut self.mod_draw;
        if draw.textures.remove(&id).is_some() {
            draw.regrouped += 1;
            draw.groups.retain(|material, _| {
                material.source != Source::Texture(id) && material.mask != Some(id)
            });
        }
    }

    /// The game's GUI sheets were loaded again: the font's pages are new textures.
    pub(super) fn reset_mod_fonts(&mut self) {
        self.forget_standing();
        let draw = &mut self.mod_draw;
        draw.fonts.clear();
        draw.regrouped += 1;
        draw.groups.retain(|material, _| match material.source {
            Source::Font(_) => false,
            Source::Texture(id) => id < mod_ui::PLAYER_SHEET,
            Source::White => true,
        });
    }

    fn mod_group(&mut self, material: Material) -> Option<wgpu::BindGroup> {
        let draw = &mut self.mod_draw;
        if let Some(group) = draw.groups.get(&material) {
            return Some(group.clone());
        }
        // The game's own sheets: a layer of the GUI's, as its font is, or the terrain's.
        let sheet = match material.source {
            Source::Font(layer) => Some(layer),
            Source::Texture(id) if (mod_ui::GAME_SHEET..mod_ui::TERRAIN_SHEET).contains(&id) => {
                Some(id - mod_ui::GAME_SHEET)
            }
            _ => None,
        };
        if let Some(layer) = sheet
            && !draw.fonts.contains_key(&layer)
        {
            if layer >= self.ui_texture.depth_or_array_layers() {
                return None;
            }
            let view = self.ui_texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("Mod draw font page"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            draw.fonts.insert(layer, view);
        }
        let picture = match material.source {
            Source::White => &draw.white,
            Source::Texture(mod_ui::TERRAIN_SHEET) => {
                &self.atlas_texture.create_view(&Default::default())
            }
            Source::Texture(id @ mod_ui::PLAYER_SHEET..mod_ui::GAME_SHEET) => {
                let (texture, layer) = if id == mod_ui::DEFAULT_SKIN {
                    (&self.skin_texture, crate::assets::Skin::Player as u32)
                } else {
                    (&self.player_textures, id - mod_ui::PLAYER_SHEET)
                };
                if layer >= texture.depth_or_array_layers() {
                    return None;
                }
                &texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("Mod draw skin"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            }
            Source::Font(_) | Source::Texture(_) if sheet.is_some() => draw.fonts.get(&sheet?)?,
            Source::Font(_) => return None,
            Source::Texture(id) => &draw.textures.get(&id)?.view,
        };
        let mask = match material.mask {
            Some(id) => &draw.textures.get(&id)?.view,
            None => &draw.clear,
        };
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Mod draw batch"),
            layout: &draw.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(picture),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(if material.linear {
                        &draw.linear
                    } else {
                        &draw.nearest
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(mask),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&draw.nearest),
                },
            ],
        });
        draw.groups.insert(material, group.clone());
        Some(group)
    }

    /// This frame's drawing by the mods: their HUD layers, and the open screen. `split` is
    /// how many of the UI mesh's indices come before the HUD layers: the game's own HUD and
    /// chat. The rest of the mesh, its menus, is drawn over them. What is the same drawing as
    /// the last frame's is on the card already.
    pub fn replace_mod_draw(&mut self, drawn: &Drawn, split: u32) {
        self.ui_split = split;
        if self.mod_draw.sized != Some(self.size) {
            self.mod_draw.sized = Some(self.size);
            let (scale, _) = crate::hud::gui_size(self.size);
            self.queue.write_buffer(
                &self.mod_draw.screen,
                0,
                bytemuck::cast_slice(&[self.size.0 as f32, self.size.1 as f32, scale, 0.]),
            );
        }
        let layers = [
            (&drawn.hud, drawn.hud_version),
            (&drawn.screen, drawn.screen_version),
        ];
        for (layer, (composite, version)) in layers.into_iter().enumerate() {
            let filled = Some((version, self.mod_draw.regrouped));
            if self.mod_draw.filled[layer] == filled {
                continue;
            }
            self.mod_draw.filled[layer] = filled;
            let mut batches = Vec::with_capacity(composite.batches.len());
            for batch in &composite.batches {
                // A batch whose image is gone is left out.
                if let Some(group) = self.mod_group(batch.material) {
                    batches.push((group, batch.indices.clone()));
                }
            }
            // One whose image is still to come is looked for again.
            if batches.len() < composite.batches.len() {
                self.mod_draw.filled[layer] = None;
            }
            let target = &mut self.mod_draw.layers[layer];
            target.batches = batches;
            if composite.is_empty() {
                continue;
            }
            upload_dynamic(
                &self.device,
                &self.queue,
                &mut target.vertices,
                bytemuck::cast_slice(&composite.vertices),
                wgpu::BufferUsages::VERTEX,
            );
            upload_dynamic(
                &self.device,
                &self.queue,
                &mut target.indices,
                bytemuck::cast_slice(&composite.indices),
                wgpu::BufferUsages::INDEX,
            );
        }
    }

    /// This frame's drawing by the mods in the world, about the frame's eye.
    pub fn replace_mod_world(&mut self, world: &WorldComposite) {
        if world.batches.is_empty() && world.standing.is_empty() && !self.mod_draw.draws_world() {
            return;
        }
        self.replace_standing(&world.standing);
        let mut batches = Vec::with_capacity(world.batches.len());
        for batch in &world.batches {
            if let Some(group) = self.mod_group(batch.material) {
                batches.push((batch.pass, group, batch.indices.clone()));
            }
        }
        let target = &mut self.mod_draw.world;
        target.batches = batches;
        if world.indices.is_empty() {
            return;
        }
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut target.vertices,
            bytemuck::cast_slice(&world.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut target.indices,
            bytemuck::cast_slice(&world.indices),
            wgpu::BufferUsages::INDEX,
        );
    }

    /// One part of what mods draw in the world.
    pub(super) fn draw_mod_world(&self, pass: &mut wgpu::RenderPass<'_>, part: Pass) {
        let _counting = stage(Stage::Encode);
        self.mod_draw.draw_world(pass, part);
        // What stands has its own bindings where the coloured lights' are, which what is
        // drawn after it in the pass is lit by.
        if let Some(glow) = self.glow() {
            pass.set_bind_group(2, &glow.bindings, &[]);
        }
    }

    /// The shapes the mods have standing: sent where they are not those sent last, so that a
    /// frame in which none changed writes sixteen bytes a mod.
    fn replace_standing(&mut self, seen: &[Seen]) {
        self.mod_draw.standing.truncate(seen.len());
        for (at, seen) in seen.iter().enumerate() {
            if at == self.mod_draw.standing.len() {
                let frame = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Mod standing"),
                    size: size_of::<StandingFrame>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Mod standing"),
                    layout: &self.mod_draw.standing_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.as_entire_binding(),
                    }],
                });
                self.mod_draw.standing.push(StandingLayer {
                    version: 0,
                    instances: None,
                    frame,
                    bindings,
                    draws: Vec::new(),
                });
            }
            let frame = StandingFrame {
                anchor: seen.anchor,
                clock: seen.clock,
            };
            self.queue.write_buffer(
                &self.mod_draw.standing[at].frame,
                0,
                bytemuck::bytes_of(&frame),
            );
            if self.mod_draw.standing[at].version != seen.standing.version {
                self.send_standing(at, seen);
            }
        }
    }

    fn send_standing(&mut self, at: usize, seen: &Seen) {
        let mut draws = Vec::new();
        for group in &seen.standing.groups {
            let shape = &group.shape;
            self.mod_draw.shapes.entry(shape.id).or_insert_with(|| {
                let buffer = |contents: &[u8], usage| {
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Mod shape"),
                            contents,
                            usage,
                        })
                };
                CardShape {
                    vertices: buffer(
                        bytemuck::cast_slice(&shape.vertices),
                        wgpu::BufferUsages::VERTEX,
                    ),
                    indices: buffer(
                        bytemuck::cast_slice(&shape.indices),
                        wgpu::BufferUsages::INDEX,
                    ),
                    shape: std::sync::Arc::downgrade(shape),
                }
            });
            for (material, indices) in &shape.parts {
                // A part whose image is gone is left out.
                if let Some(material) = self.mod_group(*material) {
                    draws.push(StandingDraw {
                        pass: group.pass,
                        shape: shape.id,
                        group: material,
                        indices: indices.clone(),
                        instances: group.instances.clone(),
                    });
                }
            }
        }
        // Shapes nobody holds any more leave the card.
        self.mod_draw
            .shapes
            .retain(|_, held| held.shape.strong_count() > 0);
        let layer = &mut self.mod_draw.standing[at];
        layer.draws = draws;
        layer.version = seen.standing.version;
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut layer.instances,
            bytemuck::cast_slice(&seen.standing.instances),
            wgpu::BufferUsages::VERTEX,
        );
    }

    /// Has the things standing look their images up again: one of them is another texture.
    fn forget_standing(&mut self) {
        for layer in &mut self.mod_draw.standing {
            layer.version = 0;
        }
    }

    pub(super) fn mods_drawn(&self) -> bool {
        self.mod_draw.has_batches()
    }

    /// The HUD pass with the mods in it: the game's HUD and its crosshair, the mods' HUD
    /// layers, the game's menus, then the mods' screen. With nothing of the mods' to draw it
    /// is the pass as it always was, the crosshair last.
    pub(super) fn draw_ui_with_mods(&self, pass: &mut wgpu::RenderPass<'_>) {
        let split = if self.mod_draw.has_batches() {
            self.ui_split.min(self.hud.count)
        } else {
            self.hud.count
        };
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_pipeline(&self.hud_pipeline);
        draw_dynamic_range(pass, &self.hud, 0..split);
        // The crosshair belongs to the game's HUD: a mod's map covers it, as a menu would.
        pass.set_pipeline(&self.crosshair_pipeline);
        draw_dynamic(pass, &self.crosshair);
        let counting = stage(Stage::Encode);
        self.mod_draw.draw(pass, 0);
        drop(counting);
        if split < self.hud.count {
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.set_pipeline(&self.hud_pipeline);
            draw_dynamic_range(pass, &self.hud, split..self.hud.count);
        }
        let _counting = stage(Stage::Encode);
        self.mod_draw.draw(pass, 1);
    }
}
