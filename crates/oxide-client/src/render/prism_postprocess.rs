//! Experimental Prism final-pass artifact ABI v1. No shaderpack or Prism build dependency.
use anyhow::{Result, bail};
use wgpu::util::DeviceExt;

const VERTEX: &str = r#"
struct Output { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) index: u32) -> Output {
    let xy = array(vec2(-1.0,-1.0),vec2(3.0,-1.0),vec2(-1.0,3.0))[index];
    var output: Output;
    output.position = vec4(xy,0.0,1.0);
    output.uv = vec2(xy.x*0.5+0.5,0.5-xy.y*0.5);
    return output;
}
"#;

pub struct FinalPass {
    pub scene: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    bindings: wgpu::BindGroup,
    viewport: wgpu::Buffer,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
}
impl FinalPass {
    /// Construction is transactional: shader/layout validation errors never replace
    /// an existing pipeline. Only normalized, non-sRGB LDR scene targets are in v1.
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        source: &str,
    ) -> Result<Self> {
        Self::with_input(device, format, size, source, None)
    }
    #[cfg(debug_assertions)]
    pub fn with_scene(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        source: &str,
        scene: &wgpu::TextureView,
    ) -> Result<Self> {
        Self::with_input(device, format, size, source, Some(scene))
    }
    fn with_input(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        source: &str,
        input: Option<&wgpu::TextureView>,
    ) -> Result<Self> {
        if !source.starts_with(crate::debug_shaders::abi::FINAL_HEADER) {
            bail!("Expected a Prism final-pass v1 artifact");
        }
        if !matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        ) {
            bail!("Prism final-pass v1 requires a non-sRGB RGBA/BGRA8 target");
        }
        if source.len() > 2 * 1024 * 1024 {
            bail!("Prism artifact exceeds 2 MiB");
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Prism final ABI v1"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(16),
                    },
                    count: None,
                },
            ],
        });
        let vertex = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Prism fullscreen vertex"),
            source: wgpu::ShaderSource::Wgsl(VERTEX.into()),
        });
        let fragment = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Prism final fragment"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Prism final layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Experimental Prism final"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vertex,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fragment,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            bail!("Prism shader/pipeline validation: {error}");
        }
        let viewport = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Prism viewport"),
            contents: bytemuck::cast_slice(&[
                size.0 as f32,
                size.1 as f32,
                size.0 as f32 / size.1 as f32,
                0.,
            ]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let scene = input
            .cloned()
            .unwrap_or_else(|| scene_view(device, format, size));
        let bindings = bindings(device, &layout, &scene, &sampler, &viewport);
        Ok(Self {
            scene,
            pipeline,
            layout,
            bindings,
            viewport,
            sampler,
            format,
        })
    }
    pub fn resize(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, size: (u32, u32)) {
        let scene = scene_view(device, self.format, size);
        self.resize_with_scene(device, queue, size, &scene);
    }
    pub fn resize_with_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        scene: &wgpu::TextureView,
    ) {
        self.scene = scene.clone();
        self.bindings = bindings(
            device,
            &self.layout,
            &self.scene,
            &self.sampler,
            &self.viewport,
        );
        queue.write_buffer(
            &self.viewport,
            0,
            bytemuck::cast_slice(&[
                size.0 as f32,
                size.1 as f32,
                size.0 as f32 / size.1 as f32,
                0.,
            ]),
        );
    }
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let attachments = [Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Experimental Prism final"),
            color_attachments: &attachments,
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}
pub(crate) fn scene_view(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: (u32, u32),
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Prism scene input"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}
fn bindings(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    scene: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    viewport: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Prism scene bindings"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(scene),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: viewport.as_entire_binding(),
            },
        ],
    })
}
