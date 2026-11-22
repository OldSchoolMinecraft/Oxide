//! Device-free SPIR-V generation; optional Vulkan device integration.
use prism_api::{Artifact, ArtifactFormat, ShaderBackend};
use prism_core::{Error, Result};
use prism_ir::ShaderModule;
#[derive(Default)]
pub struct VulkanCompiler;
impl ShaderBackend for VulkanCompiler {
    fn compile(&self, shader: &ShaderModule) -> Result<Artifact> {
        let (module, info) = shader.naga();
        let pipeline = naga::back::spv::PipelineOptions {
            shader_stage: module.entry_points[0].stage,
            entry_point: shader.entry_point().into(),
        };
        let options = naga::back::spv::Options::default();
        let words = naga::back::spv::write_vec(module, info, &options, Some(&pipeline))
            .map_err(|e| Error::new("spirv", e))?;
        Ok(Artifact {
            format: ArtifactFormat::SpirV,
            bytes: words.into_iter().flat_map(u32::to_le_bytes).collect(),
            entry_point: shader.entry_point().into(),
        })
    }
}
/// Requests only Vulkan: failure never silently falls back to another graphics API.
#[cfg(feature = "gpu")]
pub fn request_device() -> Result<prism_gpu::Gpu> {
    prism_gpu::Gpu::request(prism_gpu::Backend::Vulkan)
}
#[cfg(feature = "gpu")]
pub use prism_gpu;
