//! Optional shaderpack-facing vocabulary. This crate is never a core dependency.
//! Names describe import conventions, not automatic Iris/OptiFine compatibility.
mod host;
#[cfg(feature = "shaderpacks")]
pub mod shaderpack;
pub use host::*;
use prism_api::Mat4;
use prism_core::{Binding, Error, Result};
use prism_ir::{ResourceKind, ShaderModule};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderpackPass {
    Shadow,
    GbuffersTerrain,
    Composite,
    Final,
}
impl ShaderpackPass {
    pub fn from_file_stem(stem: &str) -> Option<Self> {
        match stem {
            "shadow" => Some(Self::Shadow),
            "gbuffers_terrain" => Some(Self::GbuffersTerrain),
            "composite" => Some(Self::Composite),
            "final" => Some(Self::Final),
            _ => None,
        }
    }
}
/// Explicit std140 block: three column-major matrices followed by one vec4.
#[derive(Clone, Debug)]
pub struct FrameUniforms {
    pub model_view: Mat4,
    pub projection: Mat4,
    pub shadow_matrix: Mat4,
    pub camera_and_time: [f32; 4],
}
impl FrameUniforms {
    pub const STD140_SIZE: usize = 208;
    /// Native-endian GPU upload bytes, with no dependency on a math library.
    pub fn to_std140_bytes(&self) -> Vec<u8> {
        self.model_view
            .iter()
            .flatten()
            .chain(self.projection.iter().flatten())
            .chain(self.shadow_matrix.iter().flatten())
            .chain(self.camera_and_time.iter())
            .flat_map(|f| f.to_ne_bytes())
            .collect()
    }
}
/// Named texture semantics remain adapter-owned; bindings are chosen by the app.
pub fn check_texture(shader: &ShaderModule, name: &str, binding: Binding) -> Result<()> {
    if shader
        .resources()
        .iter()
        .any(|r| r.name == name && r.binding == binding && r.kind == ResourceKind::Texture)
    {
        Ok(())
    } else {
        Err(Error::new(
            "minecraft-api",
            format!("missing texture convention {name} at {binding:?}"),
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_packing_and_pass_names() {
        let frame = FrameUniforms {
            model_view: [[1.; 4]; 4],
            projection: [[2.; 4]; 4],
            shadow_matrix: [[3.; 4]; 4],
            camera_and_time: [4.; 4],
        };
        assert_eq!(frame.to_std140_bytes().len(), FrameUniforms::STD140_SIZE);
        assert_eq!(
            ShaderpackPass::from_file_stem("gbuffers_terrain"),
            Some(ShaderpackPass::GbuffersTerrain)
        );
    }
}
