//! Explicit manifest import; output is published only after every pass compiles.
use prism_api::{ShaderBackend, TargetFormat};
use prism_core::{Binding, Error, Result};
use prism_minecraft::{
    HostLayout, UniformType,
    shaderpack::{
        ClipSpace, Derive, ImportedPass, InterfaceField, PackManifest, PackPass, ProgramInterface,
        Shaderpack,
    },
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value> {
    value
        .get(name)
        .ok_or_else(|| Error::new("manifest", format!("missing {name}")))
}
fn string(value: &Value) -> Result<String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::new("manifest", "expected string"))
}
fn object(value: &Value) -> Result<&serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| Error::new("manifest", "expected object"))
}
fn strings(value: &Value) -> Result<Vec<String>> {
    value
        .as_array()
        .ok_or_else(|| Error::new("manifest", "expected array"))?
        .iter()
        .map(string)
        .collect()
}
fn ty(value: &Value) -> Result<UniformType> {
    Ok(match value.as_str() {
        Some("float") => UniformType::Float,
        Some("int") => UniformType::Int,
        Some("bool") => UniformType::Bool,
        Some("vec2") => UniformType::Vec2,
        Some("ivec2") => UniformType::IVec2,
        Some("ivec3") => UniformType::IVec3,
        Some("ivec4") => UniformType::IVec4,
        Some("vec3") => UniformType::Vec3,
        Some("vec4") => UniformType::Vec4,
        Some("mat3") => UniformType::Mat3,
        Some("mat4") => UniformType::Mat4,
        _ => return Err(Error::new("manifest", "unsupported uniform type")),
    })
}
fn fields(value: &Value) -> Result<BTreeMap<String, InterfaceField>> {
    object(value)?
        .iter()
        .map(|(name, v)| {
            Ok((
                name.clone(),
                InterfaceField {
                    location: u32::try_from(
                        field(v, "location")?
                            .as_u64()
                            .ok_or_else(|| Error::new("manifest", "expected location integer"))?,
                    )
                    .map_err(|e| Error::new("manifest", e))?,
                    ty: ty(field(v, "type")?)?,
                },
            ))
        })
        .collect()
}
pub fn parse(value: &Value) -> Result<PackManifest> {
    let attachments = object(field(value, "attachments")?)?
        .iter()
        .map(|(name, format)| Ok((name.clone(), string(format)?.parse::<TargetFormat>()?)))
        .collect::<Result<_>>()?;
    let mut passes = Vec::new();
    for p in field(value, "passes")?
        .as_array()
        .ok_or_else(|| Error::new("manifest", "expected passes array"))?
    {
        let host = object(field(p, "uniforms")?)?
            .iter()
            .map(|(name, v)| Ok((name.clone(), ty(v)?)))
            .collect::<Result<_>>()?;
        passes.push(PackPass {
            name: string(field(p, "name")?)?,
            vertex: string(field(p, "vertex")?)?,
            fragment: string(field(p, "fragment")?)?,
            after: strings(field(p, "after")?)?,
            reads: object(field(p, "reads")?)?
                .iter()
                .map(|(k, v)| Ok((k.clone(), string(v)?)))
                .collect::<Result<_>>()?,
            writes: strings(field(p, "writes")?)?,
            interface: ProgramInterface {
                host: HostLayout { fields: host },
                attributes: fields(field(p, "attributes")?)?,
                varyings: fields(field(p, "varyings")?)?,
                clip_space: match p.get("clip_space").map(Value::as_str) {
                    None | Some(Some("native")) => ClipSpace::Native,
                    Some(Some("opengl")) => ClipSpace::OpenGl,
                    Some(Some("opengl_offscreen")) => ClipSpace::OpenGlOffscreen,
                    _ => return Err(Error::new("manifest", "invalid clip_space")),
                },
                alpha_cutoff: p
                    .get("alpha_cutoff")
                    .map(|v| {
                        v.as_f64()
                            .filter(|v| (0.0..=1.0).contains(v))
                            .map(|v| v as f32)
                            .ok_or_else(|| Error::new("manifest", "alpha_cutoff must be in 0..=1"))
                    })
                    .transpose()?,
                compat: Default::default(),
                flat: Default::default(),
                prelude: p
                    .get("prelude")
                    .map(string)
                    .transpose()?
                    .unwrap_or_default(),
                legacy: match p.get("legacy") {
                    Some(legacy) => object(legacy)?
                        .iter()
                        .map(|(k, v)| Ok((k.clone(), string(v)?)))
                        .collect::<Result<_>>()?,
                    None => Default::default(),
                },
            },
            derive: match p.get("derive") {
                None | Some(Value::Null) => None,
                Some(derive) => Some(Derive {
                    shadow_reads: match derive.get("shadow_reads") {
                        Some(reads) => object(reads)?
                            .iter()
                            .map(|(k, v)| Ok((k.clone(), string(v)?)))
                            .collect::<Result<_>>()?,
                        None => Default::default(),
                    },
                    fallback_read: derive.get("fallback_read").map(string).transpose()?,
                }),
            },
        });
    }
    Ok(PackManifest {
        attachments,
        external: strings(field(value, "external")?)?.into_iter().collect(),
        passes,
    })
}
fn gpu_bindings(pass: &ImportedPass, attachments: &BTreeMap<String, TargetFormat>) -> Vec<Value> {
    let mut bindings = Vec::new();
    let mut push = |slot: Binding, mut value: Value| {
        let stages: Vec<_> = [("vertex", &pass.vertex), ("fragment", &pass.fragment)]
            .into_iter()
            .filter_map(|(stage, module)| {
                module
                    .resources()
                    .iter()
                    .any(|r| r.binding == slot)
                    .then_some(stage)
            })
            .collect();
        if !stages.is_empty() {
            value["group"] = json!(slot.group);
            value["binding"] = json!(slot.binding);
            value["stages"] = json!(stages);
            bindings.push(value);
        }
    };
    push(
        Binding {
            group: 0,
            binding: 0,
        },
        json!({"kind":"uniform"}),
    );
    for (sampler, attachment, slot) in pass.specification.read_bindings() {
        let comparison = attachments[attachment] == TargetFormat::Depth32Float;
        push(
            slot,
            json!({"kind":"texture","sampler":sampler,"attachment":attachment}),
        );
        push(
            Binding {
                binding: slot.binding + 1,
                ..slot
            },
            json!({"kind":"sampler","sampler":sampler,"attachment":attachment,"comparison":comparison}),
        );
    }
    for mip in &pass.shadow_mips {
        push(
            mip.binding,
            json!({
                "kind":"texture",
                "sampler":mip.sampler,
                "attachment":pass.specification.reads[&mip.sampler],
                "mip_level":mip.level,
            }),
        );
    }
    bindings
}

pub fn run(args: Vec<String>, stdout: &mut dyn std::io::Write) -> Result<()> {
    if args.len() != 3 {
        return Err(Error::new(
            "cli",
            "usage: prism-cli pack-import PACK.zip MANIFEST.json OUTPUT_DIRECTORY",
        ));
    }
    let manifest_path = Path::new(&args[1]);
    if manifest_path.metadata()?.len() > 1024 * 1024 {
        return Err(Error::new("manifest", "manifest exceeds 1 MiB"));
    }
    let json: Value = serde_json::from_slice(&std::fs::read(manifest_path)?)
        .map_err(|e| Error::new("manifest", e))?;
    let manifest = parse(&json)?;
    let defines = match json.get("defines") {
        Some(v) => object(v)?
            .iter()
            .map(|(k, v)| Ok((k.clone(), string(v)?)))
            .collect::<Result<_>>()?,
        None => BTreeMap::new(),
    };
    let pack = Shaderpack::open(&args[0])?;
    let pack = match json.get("sources") {
        Some(sources) => pack.with_defaults(
            object(sources)?
                .iter()
                .map(|(path, source)| Ok((path.clone(), string(source)?)))
                .collect::<Result<_>>()?,
        ),
        None => pack,
    };
    let pack = if json.get("profile").is_some() || json.get("options").is_some() {
        let profile = json.get("profile").map(string).transpose()?;
        let options = match json.get("options") {
            Some(options) => object(options)?
                .iter()
                .map(|(name, value)| {
                    let setting = match value {
                        Value::Bool(false) => None,
                        Value::Bool(true) => Some(String::new()),
                        _ => Some(string(value)?),
                    };
                    Ok((name.clone(), setting))
                })
                .collect::<Result<_>>()?,
            None => BTreeMap::new(),
        };
        let settings = pack.resolve_settings(defines, profile.as_deref(), options)?;
        pack.configured(&settings)?
            .import(&manifest, &settings.shader_environment())?
    } else {
        pack.import(&manifest, &defines)?
    };
    let target = PathBuf::from(&args[2]);
    if target.exists() {
        return Err(Error::new("import", "output directory already exists"));
    }
    // Sibling staging directory keeps rename within one filesystem.
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let staging = parent.join(format!(".prism-import-{}", std::process::id()));
    std::fs::create_dir(&staging)?;
    let result = (|| -> Result<()> {
        let mut report = Vec::new();
        for (index, pass) in pack.passes.iter().enumerate() {
            let vertex = prism_backend_wgsl::WgslCompiler.compile(&pass.vertex)?;
            let fragment = prism_backend_wgsl::WgslCompiler.compile(&pass.fragment)?;
            let vertex_name = format!("pass-{index}.vert.wgsl");
            let fragment_name = format!("pass-{index}.frag.wgsl");
            std::fs::write(staging.join(&vertex_name), vertex.bytes)?;
            std::fs::write(staging.join(&fragment_name), fragment.bytes)?;
            let mut offset = 0;
            let uniforms: Vec<_> = pass.specification.interface.host.fields.iter().map(|(name, ty)| {
                let value = json!({"name":name,"type":ty.glsl(),"offset":offset,"slot_bytes":ty.size()});
                offset += ty.size();
                value
            }).collect();
            let attributes: Vec<_> = pass.specification.interface.attributes.iter()
                .map(|(name, field)| json!({"name":name,"type":field.ty.glsl(),"location":field.location}))
                .collect();
            report.push(json!({
                "name":pass.specification.name,
                "vertex":vertex_name,
                "fragment":fragment_name,
                "reads":pass.specification.reads,
                "writes":pass.specification.writes,
                "attributes":attributes,
                "uniforms":uniforms,
                "uniform_bytes":offset,
                "dependencies":pass.dependencies,
                "gpu_bindings":gpu_bindings(pass, &pack.attachments),
                "resource_bindings":pass.fragment.resources().iter().map(|r|
                    json!({"name":r.name,"group":r.binding.group,"binding":r.binding.binding,"layout":format!("{:?}",r.layout)})
                ).collect::<Vec<_>>(),
            }));
        }
        let report = json!({"abi":crate::abi::EXPLICIT_PACK,"attachments":json["attachments"],"external":manifest.external,"passes":report,"scope":"Host supplies typed uniforms, terrain data, attachments and execution; not an Oxide final-v1 artifact."});
        std::fs::write(
            staging.join("manifest.json"),
            serde_json::to_vec_pretty(&report).map_err(|e| Error::new("import", e))?,
        )?;
        std::fs::rename(&staging, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result?;
    writeln!(
        stdout,
        "Imported {} passes into {}",
        pack.passes.len(),
        target.display()
    )?;
    Ok(())
}
