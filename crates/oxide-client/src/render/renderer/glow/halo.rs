//! The soft halo about what glows: the scene is drawn aside, the light of its glowing pixels
//! gathered into three rings at once, each four times as wide as the last, and the rings laid
//! over the scene (bloom.wgsl). Two passes, as each has a cost of its own on the CPU however
//! little it draws.

use super::*;

const RINGS: usize = 3;
const RING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Texels of the nearest ring one group of `gather` makes, each way.
const GROUP: u32 = 16;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HaloUniform {
    strength: f32,
    spread: f32,
    exact: f32,
    unused: f32,
}

/// The scene drawn aside and the rings of its halo.
struct Targets {
    size: (u32, u32),
    /// Groups of `gather` across and down.
    groups: (u32, u32),
    scene: wgpu::TextureView,
    /// The scene, its sampler and the uniform.
    common: wgpu::BindGroup,
    /// The rings as `gather` writes them, and as `compose` reads them.
    written: wgpu::BindGroup,
    read: wgpu::BindGroup,
}

pub(in crate::render::renderer) struct HaloPass {
    format: wgpu::TextureFormat,
    common: wgpu::BindGroupLayout,
    written: wgpu::BindGroupLayout,
    read: wgpu::BindGroupLayout,
    gather: wgpu::ComputePipeline,
    compose: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    targets: Option<Targets>,
    uploaded: Option<[f32; 3]>,
}

impl HaloPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Halo"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../bloom.wgsl").into()),
        });
        let both = wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::FRAGMENT;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let common = layout(
            "Halo: the scene",
            &[
                entry(0, both, picture),
                entry(
                    1,
                    both,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    both,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        );
        let written: [_; RINGS] = std::array::from_fn(|ring| {
            entry(
                ring as u32,
                wgpu::ShaderStages::COMPUTE,
                wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: RING_FORMAT,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
            )
        });
        let written = layout("Halo: the rings written", &written);
        let read: [_; RINGS] = std::array::from_fn(|ring| {
            entry(3 + ring as u32, wgpu::ShaderStages::FRAGMENT, picture)
        });
        let read = layout("Halo: the rings read", &read);
        let pipeline_layout = |label, second: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&common), Some(second)],
                ..Default::default()
            })
        };
        let gather = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Halo gathered"),
            layout: Some(&pipeline_layout("Halo gathered", &written)),
            module: &module,
            entry_point: Some("gather"),
            compilation_options: Default::default(),
            cache: None,
        });
        let compose = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Halo over the scene"),
            layout: Some(&pipeline_layout("Halo over the scene", &read)),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("compose"),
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
        Self {
            format,
            common,
            written,
            read,
            gather,
            compose,
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Halo"),
                size: size_of::<HaloUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Halo"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            targets: None,
            uploaded: None,
        }
    }

    /// Gives its targets back while no halo is asked for.
    pub fn rest(&mut self) {
        self.targets = None;
    }

    pub fn ready(&self) -> bool {
        self.targets.is_some()
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        halo: Halo,
        size: (u32, u32),
        exact: bool,
    ) {
        let wanted = [halo.strength, halo.spread, f32::from(u8::from(exact))];
        if self.uploaded.replace(wanted) != Some(wanted) {
            queue.write_buffer(
                &self.uniform,
                0,
                bytemuck::bytes_of(&HaloUniform {
                    strength: halo.strength,
                    spread: halo.spread,
                    exact: wanted[2],
                    unused: 0.,
                }),
            );
        }
        if self.targets.as_ref().is_some_and(|have| have.size == size) {
            return;
        }
        let target = |label, (width, height), format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let scene = target(
            "Scene with its glow",
            size,
            self.format,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let mut ring = size;
        let rings: [_; RINGS] = std::array::from_fn(|_| {
            ring = (ring.0.div_ceil(4), ring.1.div_ceil(4));
            target(
                "Halo ring",
                ring,
                RING_FORMAT,
                wgpu::TextureUsages::STORAGE_BINDING,
            )
        });
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let common = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Halo: the scene"),
            layout: &self.common,
            entries: &[
                view(0, &scene),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });
        let rings_from = |label, layout, first: u32| {
            let entries: [_; RINGS] =
                std::array::from_fn(|ring| view(first + ring as u32, &rings[ring]));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &entries,
            })
        };
        let near = (size.0.div_ceil(4), size.1.div_ceil(4));
        self.targets = Some(Targets {
            size,
            groups: (near.0.div_ceil(GROUP), near.1.div_ceil(GROUP)),
            written: rings_from("Halo: the rings written", &self.written, 0),
            read: rings_from("Halo: the rings read", &self.read, 3),
            common,
            scene,
        });
    }

    /// Where the scene is to be drawn, for `encode` to lay it on its target with its halo.
    pub fn scene(&self) -> &wgpu::TextureView {
        &self.targets.as_ref().expect("prepared").scene
    }

    /// Gathers the rings from the scene drawn aside.
    pub fn gather(&self, encoder: &mut wgpu::CommandEncoder) {
        let targets = self.targets.as_ref().expect("prepared");
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Halo gathered"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.gather);
        pass.set_bind_group(0, &targets.common, &[]);
        pass.set_bind_group(1, &targets.written, &[]);
        pass.dispatch_workgroups(targets.groups.0, targets.groups.1, 1);
    }

    /// Lays the scene with its halo over all of a pass's target, as its first draw: the pass
    /// that draws the HUD over it, so that this takes no pass of its own.
    pub fn compose(&self, pass: &mut wgpu::RenderPass<'_>) {
        let targets = self.targets.as_ref().expect("prepared");
        pass.set_pipeline(&self.compose);
        pass.set_bind_group(0, &targets.common, &[]);
        pass.set_bind_group(1, &targets.read, &[]);
        pass.draw(0..3, 0..1);
    }

    /// `gather` and `compose`, in a pass of its own.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        self.gather(encoder);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Halo over the scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        self.compose(&mut pass);
    }
}
