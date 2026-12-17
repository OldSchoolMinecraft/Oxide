//! Device-free WGSL output for consumers using another renderer/IR version.
use prism_api::{Artifact, ArtifactFormat, ShaderBackend};
use prism_core::{Error, Result};
use prism_ir::ShaderModule;
#[derive(Default)]
pub struct WgslCompiler;
impl ShaderBackend for WgslCompiler {
    fn compile(&self, shader: &ShaderModule) -> Result<Artifact> {
        let (module, info) = shader.naga();
        let source = naga::back::wgsl::write_string(
            module,
            info,
            naga::back::wgsl::WriterFlags::EXPLICIT_TYPES,
        )
        .map_err(|e| Error::new("wgsl", e))?;
        Ok(Artifact {
            format: ArtifactFormat::Wgsl,
            bytes: source.into_bytes(),
            entry_point: shader.entry_point().into(),
        })
    }
}
