//! Portable shader contracts. No graphics API or game-specific conventions.
mod pipeline;
pub use pipeline::*;
use prism_core::{Binding, Error, Result, ShaderStage};
use prism_ir::{ResourceKind, ShaderModule};
use std::collections::{BTreeMap, BTreeSet};

/// GPU-compatible column-major storage; uniform block packing still follows std140.
pub type Vec2 = [f32; 2];
pub type Vec3 = [f32; 3];
pub type Vec4 = [f32; 4];
pub type Mat4 = [[f32; 4]; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArtifactFormat {
    SpirV,
    Wgsl,
    Hlsl,
    Dxil,
}
#[derive(Clone, Debug)]
pub struct Artifact {
    pub format: ArtifactFormat,
    pub bytes: Vec<u8>,
    pub entry_point: String,
}
/// Offline compilation only. Device/pipeline ownership belongs to GPU integrations.
pub trait ShaderBackend {
    fn compile(&self, module: &ShaderModule) -> Result<Artifact>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetFormat {
    R8Unorm,
    R8Uint,
    R16Float,
    R32Float,
    R32Uint,
    Rg16Float,
    Rg32Float,
    Rg32Uint,
    Rgba8Unorm,
    Rgba8Uint,
    Rgba8Sint,
    Rgba16Unorm,
    Rgba16Float,
    Rgba32Float,
    Rgba32Uint,
    Rgba32Sint,
    Rg11b10Ufloat,
    Depth32Float,
}
impl TargetFormat {
    /// Shader-visible component kind; normalized attachments accept floats.
    pub fn scalar_type(self) -> prism_ir::ScalarType {
        match self {
            Self::R8Uint | Self::R32Uint | Self::Rg32Uint | Self::Rgba8Uint | Self::Rgba32Uint => {
                prism_ir::ScalarType::Uint
            }
            Self::Rgba8Sint | Self::Rgba32Sint => prism_ir::ScalarType::Sint,
            _ => prism_ir::ScalarType::Float,
        }
    }
    pub fn bytes_per_texel(self) -> u32 {
        match self {
            Self::R8Unorm | Self::R8Uint => 1,
            Self::R16Float => 2,
            Self::R32Float
            | Self::R32Uint
            | Self::Rg16Float
            | Self::Rgba8Unorm
            | Self::Rgba8Uint
            | Self::Rgba8Sint
            | Self::Rg11b10Ufloat
            | Self::Depth32Float => 4,
            Self::Rg32Float | Self::Rg32Uint | Self::Rgba16Unorm | Self::Rgba16Float => 8,
            Self::Rgba32Float | Self::Rgba32Uint | Self::Rgba32Sint => 16,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct RenderTarget {
    pub width: u32,
    pub height: u32,
    pub format: TargetFormat,
}
impl RenderTarget {
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(Error::new("target", "dimensions must be nonzero"));
        }
        Ok(())
    }
}

/// Merge reflected resource contracts across graphics stages.
pub fn graphics_bindings(
    vertex: &ShaderModule,
    fragment: &ShaderModule,
) -> Result<BTreeMap<Binding, ResourceKind>> {
    if vertex.stage() != ShaderStage::Vertex || fragment.stage() != ShaderStage::Fragment {
        return Err(Error::new(
            "pipeline",
            "expected vertex and fragment modules",
        ));
    }
    let mut bindings = BTreeMap::new();
    for resource in vertex.resources().iter().chain(fragment.resources()) {
        if bindings
            .insert(resource.binding, resource.kind)
            .is_some_and(|old| old != resource.kind)
        {
            return Err(Error::new(
                "pipeline",
                "incompatible resource kinds across stages",
            ));
        }
    }
    for a in vertex.resources() {
        if fragment
            .resources()
            .iter()
            .any(|b| a.binding == b.binding && !a.layout.compatible(&b.layout))
        {
            return Err(Error::new(
                "pipeline",
                "incompatible resource layouts across stages",
            ));
        }
    }
    Ok(bindings)
}

/// Explicit pass dependencies, in a stable topological execution order.
/// Resource hazards must be expressed as dependencies by the caller.
#[derive(Clone, Debug)]
pub struct Pass {
    pub name: String,
    pub after: Vec<String>,
}
pub fn schedule(passes: &[Pass]) -> Result<Vec<usize>> {
    let names: BTreeMap<_, _> = passes
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.as_str(), i))
        .collect();
    if names.len() != passes.len() {
        return Err(Error::new("passes", "duplicate pass name"));
    }
    for pass in passes {
        for dep in &pass.after {
            if !names.contains_key(dep.as_str()) {
                return Err(Error::new("passes", format!("unknown dependency: {dep}")));
            }
        }
    }
    let mut done = BTreeSet::new();
    let mut order = Vec::new();
    while order.len() != passes.len() {
        let Some(i) = (0..passes.len()).find(|i| {
            !done.contains(i)
                && passes[*i]
                    .after
                    .iter()
                    .all(|d| done.contains(&names[d.as_str()]))
        }) else {
            return Err(Error::new("passes", "dependency cycle"));
        };
        done.insert(i);
        order.push(i);
    }
    Ok(order)
}
impl std::str::FromStr for TargetFormat {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        Ok(match value {
            "r8unorm" => Self::R8Unorm,
            "r8uint" => Self::R8Uint,
            "r16float" => Self::R16Float,
            "r32float" => Self::R32Float,
            "r32uint" => Self::R32Uint,
            "rg16float" => Self::Rg16Float,
            "rg32float" => Self::Rg32Float,
            "rg32uint" => Self::Rg32Uint,
            "rgba8unorm" => Self::Rgba8Unorm,
            "rgba8uint" => Self::Rgba8Uint,
            "rgba8sint" => Self::Rgba8Sint,
            "rgba16unorm" => Self::Rgba16Unorm,
            "rgba16float" => Self::Rgba16Float,
            "rgba32float" => Self::Rgba32Float,
            "rgba32uint" => Self::Rgba32Uint,
            "rgba32sint" => Self::Rgba32Sint,
            "rg11b10ufloat" => Self::Rg11b10Ufloat,
            "depth32float" => Self::Depth32Float,
            _ => {
                return Err(Error::new(
                    "format",
                    format!("unsupported target format {value}"),
                ));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependencies_are_ordered_and_checked() {
        let mut passes = vec![
            Pass {
                name: "lighting".into(),
                after: vec!["shadow".into()],
            },
            Pass {
                name: "shadow".into(),
                after: vec![],
            },
        ];
        assert_eq!(schedule(&passes).unwrap(), [1, 0]);
        passes[1].after.push("lighting".into());
        assert!(schedule(&passes).is_err());
        passes[1].after = vec!["missing".into()];
        assert!(schedule(&passes).is_err());
    }
}
