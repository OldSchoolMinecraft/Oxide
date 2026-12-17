//! Shared safe wgpu device machinery. Vulkan/DX12 selection is explicit; shader
//! compilation crates do not depend on this crate unless their `gpu` feature is on.
use prism_core::{Error, Result, ShaderStage};
use prism_ir::ShaderModule;
use std::time::Duration;
pub use wgpu;
#[derive(Clone, Copy, Debug)]
pub enum Backend {
    Vulkan,
    Dx12,
}
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_info: wgpu::AdapterInfo,
}
impl Gpu {
    pub fn request(backend: Backend) -> Result<Self> {
        pollster::block_on(async {
            let backends = match backend {
                Backend::Vulkan => wgpu::Backends::VULKAN,
                Backend::Dx12 => wgpu::Backends::DX12,
            };
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .map_err(|e| Error::new("adapter", e))?;
            let adapter_info = adapter.get_info();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .map_err(|e| Error::new("device", e))?;
            Ok(Self {
                device,
                queue,
                adapter_info,
            })
        })
    }
    /// Automatic layouts come from validated IR; callers bind through the resulting
    /// pipeline's bind group layouts. Incompatible stage IO is a returned error.
    pub fn graphics_pipeline(
        &self,
        vertex: &ShaderModule,
        fragment: Option<&ShaderModule>,
        target: Option<wgpu::TextureFormat>,
        depth: bool,
        buffers: &[wgpu::VertexBufferLayout<'_>],
    ) -> Result<wgpu::RenderPipeline> {
        let targets: Vec<_> = target.into_iter().collect();
        self.graphics_pipeline_targets(vertex, fragment, &targets, depth, buffers)
    }
    /// Multiple color attachments in shader output-location order. A depth-only
    /// pass uses no fragment stage and an empty target slice.
    pub fn graphics_pipeline_targets(
        &self,
        vertex: &ShaderModule,
        fragment: Option<&ShaderModule>,
        targets: &[wgpu::TextureFormat],
        depth: bool,
        buffers: &[wgpu::VertexBufferLayout<'_>],
    ) -> Result<wgpu::RenderPipeline> {
        if vertex.stage() != ShaderStage::Vertex {
            return Err(Error::new("pipeline", "vertex module required"));
        }
        if let Some(fragment) = fragment {
            prism_api::graphics_bindings(vertex, fragment)?;
        }
        if fragment.is_some() == targets.is_empty() {
            return Err(Error::new(
                "pipeline",
                "fragment and color target must be supplied together",
            ));
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let vs = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Prism vertex"),
                source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(vertex.naga().0.clone())),
            });
        let fs = fragment.map(|f| {
            self.device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Prism fragment"),
                    source: wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(f.naga().0.clone())),
                })
        });
        let targets: Vec<_> = targets
            .iter()
            .map(|&format| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            })
            .collect();
        let buffers: Vec<_> = buffers.iter().cloned().map(Some).collect();
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Prism graphics pipeline"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &vs,
                    entry_point: Some(vertex.entry_point()),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                fragment: fs.as_ref().map(|module| wgpu::FragmentState {
                    module,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth.then_some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(Error::new("pipeline", error));
        }
        Ok(pipeline)
    }
    /// Copy a single-sample RGBA8 texture into tightly packed CPU pixels.
    pub fn read_rgba8(&self, texture: &wgpu::Texture) -> Result<Vec<u8>> {
        if texture.format() != wgpu::TextureFormat::Rgba8Unorm
            || texture.sample_count() != 1
            || texture.depth_or_array_layers() != 1
            || texture.dimension() != wgpu::TextureDimension::D2
            || !texture.usage().contains(wgpu::TextureUsages::COPY_SRC)
        {
            return Err(Error::new(
                "readback",
                "expected single-layer, single-sample RGBA8Unorm",
            ));
        }
        let width = texture.width();
        let height = texture.height();
        let row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Prism readback"),
            size: u64::from(row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(30)),
            })
            .map_err(|e| Error::new("readback", e))?;
        rx.recv_timeout(Duration::from_secs(30))
            .map_err(|e| Error::new("readback", e))?
            .map_err(|e| Error::new("readback", e))?;
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| Error::new("readback", e))?;
        let pixels = mapped
            .chunks(row as usize)
            .flat_map(|r| r[..width as usize * 4].iter().copied())
            .collect();
        drop(mapped);
        buffer.unmap();
        Ok(pixels)
    }
}

/// Exact portable format translation. Adapter support/usages still require device
/// validation; in particular normalized 16-bit formats are not universally enabled.
pub fn target_format(format: prism_api::TargetFormat) -> wgpu::TextureFormat {
    use prism_api::TargetFormat as P;
    match format {
        P::R8Unorm => wgpu::TextureFormat::R8Unorm,
        P::R8Uint => wgpu::TextureFormat::R8Uint,
        P::R16Float => wgpu::TextureFormat::R16Float,
        P::R32Float => wgpu::TextureFormat::R32Float,
        P::R32Uint => wgpu::TextureFormat::R32Uint,
        P::Rg16Float => wgpu::TextureFormat::Rg16Float,
        P::Rg32Float => wgpu::TextureFormat::Rg32Float,
        P::Rg32Uint => wgpu::TextureFormat::Rg32Uint,
        P::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        P::Rgba8Uint => wgpu::TextureFormat::Rgba8Uint,
        P::Rgba8Sint => wgpu::TextureFormat::Rgba8Sint,
        P::Rgba16Unorm => wgpu::TextureFormat::Rgba16Unorm,
        P::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
        P::Rgba32Float => wgpu::TextureFormat::Rgba32Float,
        P::Rgba32Uint => wgpu::TextureFormat::Rgba32Uint,
        P::Rgba32Sint => wgpu::TextureFormat::Rgba32Sint,
        P::Rg11b10Ufloat => wgpu::TextureFormat::Rg11b10Ufloat,
        P::Depth32Float => wgpu::TextureFormat::Depth32Float,
    }
}
