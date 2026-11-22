//! HLSL generation and optional DXC compilation to genuine DXIL, without a device.
use prism_api::{Artifact, ArtifactFormat, ShaderBackend};
use prism_core::{Error, Result, ShaderStage};
use prism_ir::{ResourceKind, ShaderModule};
use std::{
    path::{Path, PathBuf},
    process::Command,
};
#[derive(Default)]
pub struct Dx12Compiler;
impl ShaderBackend for Dx12Compiler {
    fn compile(&self, shader: &ShaderModule) -> Result<Artifact> {
        let (module, info) = shader.naga();
        let mut options = naga::back::hlsl::Options {
            shader_model: naga::back::hlsl::ShaderModel::V6_0,
            fake_missing_bindings: false,
            ..Default::default()
        };
        // Spaces 254/255 are reserved for Naga's sampler heaps and index buffers.
        options.sampler_heap_target.standard_samplers.space = 254;
        options.sampler_heap_target.comparison_samplers.space = 255;
        for r in shader.resources() {
            let space = u8::try_from(r.binding.group)
                .ok()
                .filter(|s| *s < 254)
                .ok_or_else(|| Error::new("hlsl", "binding group must be below 254"))?;
            options.binding_map.insert(
                naga::ResourceBinding {
                    group: r.binding.group,
                    binding: r.binding.binding,
                },
                naga::back::hlsl::BindTarget {
                    space,
                    register: r.binding.binding,
                    ..Default::default()
                },
            );
            if r.kind == ResourceKind::Sampler {
                options.sampler_buffer_binding_map.insert(
                    naga::back::hlsl::SamplerIndexBufferKey {
                        group: r.binding.group,
                    },
                    naga::back::hlsl::BindTarget {
                        space: 254,
                        register: r.binding.group,
                        ..Default::default()
                    },
                );
            }
        }
        let pipeline = naga::back::hlsl::PipelineOptions {
            entry_point: Some((module.entry_points[0].stage, shader.entry_point().into())),
        };
        let mut text = String::new();
        let reflection = naga::back::hlsl::Writer::new(&mut text, &options, &pipeline)
            .write(module, info, None)
            .map_err(|e| Error::new("hlsl", e))?;
        let entry = reflection
            .entry_point_names
            .into_iter()
            .next()
            .ok_or_else(|| Error::new("hlsl", "no entry point"))?
            .map_err(|e| Error::new("hlsl", e))?;
        Ok(Artifact {
            format: ArtifactFormat::Hlsl,
            bytes: text.into_bytes(),
            entry_point: entry,
        })
    }
}

/// DXC is a toolchain dependency only for DXIL. Temporary files are isolated and
/// arguments are passed directly (never through a shell).
pub struct Dxc {
    executable: PathBuf,
}
impl Dxc {
    pub fn new(executable: impl AsRef<Path>) -> Self {
        Self {
            executable: executable.as_ref().into(),
        }
    }
    pub fn compile(&self, shader: &ShaderModule) -> Result<Artifact> {
        let hlsl = Dx12Compiler.compile(shader)?;
        let temp = tempfile::tempdir()?;
        let input = temp.path().join("shader.hlsl");
        let output = temp.path().join("shader.dxil");
        std::fs::write(&input, &hlsl.bytes)?;
        let profile = match shader.stage() {
            ShaderStage::Vertex => "vs_6_0",
            ShaderStage::Fragment => "ps_6_0",
            ShaderStage::Compute => "cs_6_0",
            _ => return Err(Error::new("dxil", "unsupported stage")),
        };
        let result = Command::new(&self.executable)
            .arg(&input)
            .args(["-T", profile, "-E", &hlsl.entry_point, "-Fo"])
            .arg(&output)
            .output()
            .map_err(|e| Error::new("dxc", format!("{}: {e}", self.executable.display())))?;
        if !result.status.success() {
            return Err(Error::new(
                "dxc",
                format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                ),
            ));
        }
        let bytes = std::fs::read(output)?;
        if !bytes.starts_with(b"DXBC") {
            return Err(Error::new(
                "dxil",
                "DXC output lacks a DXIL container header",
            ));
        }
        Ok(Artifact {
            format: ArtifactFormat::Dxil,
            bytes,
            entry_point: hlsl.entry_point,
        })
    }
}
#[cfg(feature = "gpu")]
pub fn request_device() -> Result<prism_gpu::Gpu> {
    prism_gpu::Gpu::request(prism_gpu::Backend::Dx12)
}
#[cfg(feature = "gpu")]
pub use prism_gpu;
