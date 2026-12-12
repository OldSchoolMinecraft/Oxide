//! Validated, renderer-independent IR and portable binding reflection.
//! Naga is the current IR implementation; only compiler/backend integrations need
//! access to its types. Applications can use Prism reflection without Naga types.
mod reflection;
use prism_core::{Binding, Error, Result, ShaderStage};
pub use reflection::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResourceKind {
    UniformBuffer,
    StorageBuffer,
    Texture,
    Sampler,
    StorageTexture,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub name: String,
    pub binding: Binding,
    pub kind: ResourceKind,
    pub layout: ResourceLayout,
    /// Declared visibility, including unused declarations.
    pub stage: ShaderStage,
}

pub struct ShaderModule {
    module: naga::Module,
    info: naga::valid::ModuleInfo,
    stage: ShaderStage,
    resources: Vec<Resource>,
    inputs: Vec<InterfaceVariable>,
    outputs: Vec<InterfaceVariable>,
    workgroup_size: [u32; 3],
}
impl ShaderModule {
    /// Validation is mandatory: callers cannot construct an unchecked module.
    pub fn validate(module: naga::Module, stage: ShaderStage) -> Result<Self> {
        let expected = match stage {
            ShaderStage::Vertex => naga::ShaderStage::Vertex,
            ShaderStage::Fragment => naga::ShaderStage::Fragment,
            ShaderStage::Compute => naga::ShaderStage::Compute,
            _ => return Err(Error::new("validate", "unsupported shader stage")),
        };
        if module.entry_points.len() != 1
            || module.entry_points[0].stage != expected
            || module.entry_points[0].name != "main"
        {
            return Err(Error::new(
                "validate",
                "expected exactly one main entry point matching the requested stage",
            ));
        }
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|e| {
            // The cause is down the chain; the top names only the function.
            let mut message = e.to_string();
            let mut cause = std::error::Error::source(&e);
            while let Some(error) = cause {
                message.push_str(&format!(": {error}"));
                cause = error.source();
            }
            Error::new("validate", message)
        })?;
        let mut layouter = naga::proc::Layouter::default();
        layouter
            .update(module.to_ctx())
            .map_err(|e| Error::new("reflect", e))?;
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let entry = &module.entry_points[0];
        for argument in &entry.function.arguments {
            reflection::interface(&module, argument.ty, argument.binding.as_ref(), &mut inputs)?;
        }
        if let Some(result) = &entry.function.result {
            reflection::interface(&module, result.ty, result.binding.as_ref(), &mut outputs)?;
        }
        inputs.sort_by_key(|v| v.location);
        outputs.sort_by_key(|v| v.location);
        let workgroup_size = entry.workgroup_size;
        let mut resources = Vec::new();
        for (_, global) in module.global_variables.iter() {
            let Some(b) = global.binding else { continue };
            let kind = match global.space {
                naga::AddressSpace::Uniform => ResourceKind::UniformBuffer,
                naga::AddressSpace::Storage { .. } => ResourceKind::StorageBuffer,
                _ => match module.types[global.ty].inner {
                    naga::TypeInner::Image {
                        class: naga::ImageClass::Storage { .. },
                        ..
                    } => ResourceKind::StorageTexture,
                    naga::TypeInner::Image { .. } => ResourceKind::Texture,
                    naga::TypeInner::Sampler { .. } => ResourceKind::Sampler,
                    _ => return Err(Error::new("reflect", "unsupported bound resource type")),
                },
            };
            resources.push(Resource {
                name: global.name.clone().unwrap_or_default(),
                binding: Binding {
                    group: b.group,
                    binding: b.binding,
                },
                kind,
                layout: reflection::layout(&module, global, &layouter)?,
                stage,
            });
        }
        resources.sort_by_key(|r| r.binding);
        for pair in resources.windows(2) {
            if pair[0].binding == pair[1].binding {
                return Err(Error::new("reflect", "duplicate resource binding"));
            }
        }
        Ok(Self {
            module,
            info,
            stage,
            resources,
            inputs,
            outputs,
            workgroup_size,
        })
    }
    pub fn stage(&self) -> ShaderStage {
        self.stage
    }
    pub fn entry_point(&self) -> &str {
        "main"
    }
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }
    pub fn inputs(&self) -> &[InterfaceVariable] {
        &self.inputs
    }
    pub fn outputs(&self) -> &[InterfaceVariable] {
        &self.outputs
    }
    pub fn workgroup_size(&self) -> [u32; 3] {
        self.workgroup_size
    }
    /// Backend integration seam; Naga versions are pinned workspace-wide.
    pub fn naga(&self) -> (&naga::Module, &naga::valid::ModuleInfo) {
        (&self.module, &self.info)
    }
}
