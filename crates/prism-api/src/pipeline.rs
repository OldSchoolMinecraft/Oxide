//! Portable preflight contracts. Validation runs without an adapter or device.
use crate::TargetFormat;
use prism_core::{Binding, Error, Result, ShaderStage};
use prism_ir::{Resource, ResourceKind, ResourceLayout, ShaderModule, ValueType};
use std::collections::BTreeMap;

/// Conservative application-selected limits, independent of device discovery.
/// Backends still validate actual adapter limits at pipeline creation.
#[derive(Clone, Debug)]
pub struct CapabilityProfile {
    pub max_bind_groups: u32,
    pub max_bindings_per_group: u32,
    pub max_uniform_bytes: u32,
    pub max_storage_bytes: u32,
    pub max_sampled_textures: u32,
    pub max_samplers: u32,
    pub max_uniform_buffers: u32,
    pub max_color_targets: u32,
    pub max_vertex_attributes: u32,
    pub max_workgroup_size: [u32; 3],
    pub max_workgroup_invocations: u32,
    pub storage_resources: bool,
    pub compute: bool,
}
impl Default for CapabilityProfile {
    fn default() -> Self {
        Self {
            max_bind_groups: 4,
            max_bindings_per_group: 16,
            max_uniform_bytes: 16384,
            max_storage_bytes: 128 * 1024 * 1024,
            max_sampled_textures: 16,
            max_samplers: 16,
            max_uniform_buffers: 12,
            max_color_targets: 4,
            max_vertex_attributes: 16,
            max_workgroup_size: [256, 256, 64],
            max_workgroup_invocations: 256,
            storage_resources: false,
            compute: true,
        }
    }
}
impl CapabilityProfile {
    pub fn validate(&self, module: &ShaderModule) -> Result<()> {
        let mut groups = BTreeMap::<u32, u32>::new();
        for resource in module.resources() {
            let count = groups.entry(resource.binding.group).or_default();
            *count += 1;
            if resource.binding.group >= self.max_bind_groups
                || *count > self.max_bindings_per_group
            {
                return Err(Error::new("capability", "binding exceeds target profile"));
            }
            if matches!(
                resource.kind,
                ResourceKind::StorageBuffer | ResourceKind::StorageTexture
            ) && !self.storage_resources
            {
                return Err(Error::new(
                    "capability",
                    "storage resources disabled by target profile",
                ));
            }
            if let ResourceLayout::Buffer { size, .. } = resource.layout {
                let limit = if resource.kind == ResourceKind::UniformBuffer {
                    self.max_uniform_bytes
                } else {
                    self.max_storage_bytes
                };
                if size > limit {
                    return Err(Error::new("capability", "buffer exceeds target profile"));
                }
            }
        }
        for (kind, limit) in [
            (ResourceKind::Texture, self.max_sampled_textures),
            (ResourceKind::Sampler, self.max_samplers),
            (ResourceKind::UniformBuffer, self.max_uniform_buffers),
        ] {
            if module.resources().iter().filter(|r| r.kind == kind).count() > limit as usize {
                return Err(Error::new(
                    "capability",
                    "per-stage resource count exceeds target profile",
                ));
            }
        }
        if module.stage() == ShaderStage::Compute {
            let workgroup = module.workgroup_size();
            if !self.compute
                || workgroup
                    .iter()
                    .zip(self.max_workgroup_size)
                    .any(|(n, max)| *n > max)
                || workgroup
                    .into_iter()
                    .try_fold(1u32, |a, b| a.checked_mul(b))
                    .is_none_or(|n| n > self.max_workgroup_invocations)
            {
                return Err(Error::new(
                    "capability",
                    "compute workgroup exceeds target profile",
                ));
            }
        }
        Ok(())
    }
}
/// Vertex locations describe shader-visible values after vertex-format conversion.
#[derive(Clone, Debug)]
pub struct GraphicsContract {
    pub vertex_attributes: BTreeMap<u32, ValueType>,
    pub color_targets: Vec<TargetFormat>,
    pub depth_target: Option<TargetFormat>,
    pub sample_count: u32,
}
#[derive(Clone, Debug)]
pub struct PipelineBinding {
    pub resource: Resource,
    pub stages: Vec<ShaderStage>,
}
/// Validate shared layouts, stage linkage, vertex fetch and fragment attachments.
/// Blend, rasterization and device-specific format support remain backend checks.
pub fn validate_graphics(
    vertex: &ShaderModule,
    fragment: Option<&ShaderModule>,
    contract: &GraphicsContract,
    profile: &CapabilityProfile,
) -> Result<BTreeMap<Binding, PipelineBinding>> {
    if vertex.stage() != ShaderStage::Vertex
        || fragment.is_some_and(|f| f.stage() != ShaderStage::Fragment)
    {
        return Err(Error::new("pipeline", "graphics stages do not match"));
    }
    if !matches!(contract.sample_count, 1 | 4)
        || contract.color_targets.len() > profile.max_color_targets as usize
        || contract
            .depth_target
            .is_some_and(|f| f != TargetFormat::Depth32Float)
        || contract.color_targets.contains(&TargetFormat::Depth32Float)
        || fragment.is_none() && !contract.color_targets.is_empty()
    {
        return Err(Error::new(
            "pipeline",
            "unsupported attachment or sample contract",
        ));
    }
    if contract.vertex_attributes.len() > profile.max_vertex_attributes as usize {
        return Err(Error::new("pipeline", "too many vertex attributes"));
    }
    for input in vertex.inputs() {
        if contract.vertex_attributes.get(&input.location) != Some(&input.ty) {
            return Err(Error::new(
                "pipeline",
                format!("vertex input {} has no matching attribute", input.location),
            ));
        }
    }
    if let Some(fragment) = fragment {
        for input in fragment.inputs() {
            if !vertex.outputs().iter().any(|output| output == input) {
                return Err(Error::new(
                    "pipeline",
                    format!(
                        "fragment input {} is incompatible with vertex output",
                        input.location
                    ),
                ));
            }
        }
        for output in fragment.outputs() {
            if output.location as usize >= contract.color_targets.len()
                || output.blend_source.is_some_and(|n| n != 0)
                || !matches!(
                    output.ty,
                    ValueType::Numeric {
                        scalar,
                        width: 4,
                        columns: 1,
                        rows: 1..=4
                    } if scalar == contract.color_targets[output.location as usize].scalar_type()
                )
            {
                return Err(Error::new(
                    "pipeline",
                    format!(
                        "fragment output {} has no compatible color attachment",
                        output.location
                    ),
                ));
            }
        }
    }
    let mut bindings: BTreeMap<Binding, PipelineBinding> = BTreeMap::new();
    for module in std::iter::once(vertex).chain(fragment) {
        profile.validate(module)?;
        for resource in module.resources() {
            if let Some(existing) = bindings.get_mut(&resource.binding) {
                if existing.resource.kind != resource.kind
                    || !existing.resource.layout.compatible(&resource.layout)
                {
                    return Err(Error::new(
                        "pipeline",
                        format!("incompatible resource layout at {:?}", resource.binding),
                    ));
                }
                existing.stages.push(module.stage());
            } else {
                bindings.insert(
                    resource.binding,
                    PipelineBinding {
                        resource: resource.clone(),
                        stages: vec![module.stage()],
                    },
                );
            }
        }
    }
    Ok(bindings)
}

/// Host resource metadata used for device-free binding preflight. Buffer sizes
/// describe the bound range, not the total allocation. Texture metadata must
/// describe the view (including its layer/dimension/sample interpretation).
#[derive(Clone, Debug)]
pub enum BindingDescriptor {
    Buffer {
        kind: ResourceKind,
        bytes: u64,
        read_only: bool,
    },
    Image {
        dimension: prism_ir::ImageDimension,
        arrayed: bool,
        class: prism_ir::ImageClass,
    },
    Sampler {
        comparison: bool,
    },
}
impl BindingDescriptor {
    pub fn validate(&self, resource: &Resource) -> Result<()> {
        let valid = match (self, &resource.layout) {
            (
                Self::Buffer {
                    kind,
                    bytes,
                    read_only,
                },
                ResourceLayout::Buffer { size, write, .. },
            ) => *kind == resource.kind && *bytes >= u64::from(*size) && (!write || !read_only),
            (
                Self::Image {
                    dimension,
                    arrayed,
                    class,
                },
                ResourceLayout::Image {
                    dimension: d,
                    arrayed: a,
                    class: c,
                },
            ) => dimension == d && arrayed == a && class == c,
            (Self::Sampler { comparison }, ResourceLayout::Sampler { comparison: c }) => {
                comparison == c
            }
            _ => false,
        };
        if !valid {
            return Err(Error::new(
                "binding",
                format!("incompatible resource at {:?}", resource.binding),
            ));
        }
        Ok(())
    }
}
