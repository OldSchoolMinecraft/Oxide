//! Opt-in manifest import. The host explicitly supplies world semantics and pass
//! attachments; this API never guesses the meaning of an arbitrary shaderpack.
use super::{Shaderpack, preprocess, samplers};
use crate::{HostLayout, UniformType};
use prism_api::{Pass, TargetFormat};
use prism_core::{Binding, Error, Result, ShaderStage};
use prism_ir::ShaderModule;
use prism_parser::{ParseOptions, Source, lex};
use std::collections::{BTreeMap, BTreeSet};

/// A `vec3` host uniform with a meaning of its own: when a program's host
/// block declares it, `gl_Vertex` and `ftransform()` read the `position`
/// attribute plus this offset. Iris gives packs the same name.
pub const CHUNK_OFFSET: &str = "chunkOffset";
/// The call that stands for `gl_Vertex` in converted vertex stages.
const LEGACY_VERTEX: &str = "prism_gl_Vertex()";

#[derive(Clone, Debug)]
pub struct InterfaceField {
    pub location: u32,
    pub ty: UniformType,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipSpace {
    #[default]
    Native,
    /// OpenGL clip depth; preserve screen orientation.
    OpenGl,
    /// OpenGL clip depth and lower-left texture coordinates. Rasterize the
    /// bottom of the GL image at the first texture row for subsequent passes.
    OpenGlOffscreen,
}

#[derive(Clone, Debug, Default)]
pub struct ProgramInterface {
    pub host: HostLayout,
    /// Names are shared between stages; locations must be unique.
    pub varyings: BTreeMap<String, InterfaceField>,
    /// Vertex inputs, including explicit names such as mc_Entity and at_tangent.
    pub attributes: BTreeMap<String, InterfaceField>,
    pub clip_space: ClipSpace,
    /// Optional legacy GL_GREATER test of the first float output's alpha.
    pub alpha_cutoff: Option<f32>,
}
#[derive(Clone, Debug)]
pub struct PackPass {
    pub name: String,
    pub vertex: String,
    pub fragment: String,
    pub after: Vec<String>,
    /// Shader sampler name -> attachment. Separate texture/sampler pairs are
    /// allocated in lexical sampler-name order, eight pairs per group starting at 1.
    pub reads: BTreeMap<String, String>,
    /// Attachment names in fragment output-location order.
    pub writes: Vec<String>,
    pub interface: ProgramInterface,
}
impl PackPass {
    /// Resource slots are stable even if a stage does not use every declared read.
    pub fn read_bindings(&self) -> impl Iterator<Item = (&str, &str, Binding)> {
        self.reads
            .iter()
            .enumerate()
            .map(|(index, (sampler, attachment))| {
                (sampler.as_str(), attachment.as_str(), read_binding(index))
            })
    }
}

#[derive(Clone, Debug)]
pub struct PackManifest {
    pub attachments: BTreeMap<String, TargetFormat>,
    pub external: BTreeSet<String>,
    pub passes: Vec<PackPass>,
}
/// An additional texture view of the read attachment, paired with the original
/// comparison sampler. The view must expose just the requested mip level.
pub struct ShadowMipBinding {
    pub sampler: String,
    pub level: u32,
    pub binding: Binding,
}
pub struct ImportedPass {
    pub specification: PackPass,
    pub vertex: ShaderModule,
    pub fragment: ShaderModule,
    pub dependencies: BTreeSet<String>,
    pub shadow_mips: Vec<ShadowMipBinding>,
}
pub struct ImportedPack {
    pub passes: Vec<ImportedPass>,
    pub attachments: BTreeMap<String, TargetFormat>,
}
impl Shaderpack {
    /// Compile the entire manifest offline before returning any runnable pass.
    /// Single-writer attachment names make producer dependencies unambiguous;
    /// ping-pong/temporal buffers must use distinct names and explicit host state.
    pub fn import(
        &self,
        manifest: &PackManifest,
        defines: &BTreeMap<String, String>,
    ) -> Result<ImportedPack> {
        let order = prism_api::schedule(
            &manifest
                .passes
                .iter()
                .map(|p| Pass {
                    name: p.name.clone(),
                    after: p.after.clone(),
                })
                .collect::<Vec<_>>(),
        )?;
        if manifest
            .external
            .iter()
            .any(|name| !manifest.attachments.contains_key(name))
        {
            return Err(Error::new("pack-contract", "unknown external attachment"));
        }
        let mut writers = BTreeMap::new();
        for p in &manifest.passes {
            if p.writes.is_empty() {
                return Err(Error::new(
                    "pack-contract",
                    "fragment pass needs color attachments",
                ));
            }
            for output in &p.writes {
                if !manifest.attachments.contains_key(output)
                    || manifest.external.contains(output)
                    || writers.insert(output, p.name.as_str()).is_some()
                {
                    return Err(Error::new(
                        "pack-contract",
                        "unknown, external or multiply written attachment",
                    ));
                }
                if manifest.attachments[output] == TargetFormat::Depth32Float {
                    return Err(Error::new(
                        "pack-contract",
                        "depth format used as color output",
                    ));
                }
            }
        }
        let mut ancestors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut imported = Vec::new();
        for index in order {
            let pass = &manifest.passes[index];
            let mut dependencies = BTreeSet::new();
            for after in &pass.after {
                dependencies.insert(after.clone());
                dependencies.extend(ancestors[after].clone());
            }
            for read in pass.reads.values() {
                if !manifest.attachments.contains_key(read) {
                    return Err(Error::new(
                        "pack-contract",
                        format!("unknown attachment {read}"),
                    ));
                }
                if !manifest.external.contains(read)
                    && writers
                        .get(read)
                        .is_none_or(|writer| !dependencies.contains(*writer))
                {
                    return Err(Error::new(
                        "pack-contract",
                        format!("{} reads {read} without a producer dependency", pass.name),
                    ));
                }
            }
            ancestors.insert(pass.name.clone(), dependencies);
            let reads: BTreeMap<_, _> = pass
                .reads
                .iter()
                .map(|(sampler, attachment)| (sampler.as_str(), manifest.attachments[attachment]))
                .collect();
            let mut source_dependencies = BTreeSet::new();
            let mut load_stage = |file: &str| {
                let expanded = self.expand_with_defines(file, defines)?;
                source_dependencies.extend(expanded.dependencies);
                preprocess(&expanded.source, defines)
            };
            let vertex_source = load_stage(&pass.vertex)?;
            let fragment_source = load_stage(&pass.fragment)?;
            let is_shadow = |name: &str| reads.get(name) == Some(&TargetFormat::Depth32Float);
            let vertex_mips = samplers::shadow_mips(&vertex_source, is_shadow)?;
            let fragment_mips = samplers::shadow_mips(&fragment_source, is_shadow)?;
            let shadow_mips: Vec<_> = vertex_mips
                .union(&fragment_mips)
                .enumerate()
                .map(|(index, (sampler, level))| ShadowMipBinding {
                    sampler: sampler.clone(),
                    level: *level,
                    binding: read_binding(reads.len() + index),
                })
                .collect();
            let targets: Vec<_> = pass
                .writes
                .iter()
                .map(|name| manifest.attachments[name])
                .collect();
            let compile_stage = |source: &str, stage, stage_mips: &BTreeSet<_>| {
                let glsl = convert_typed_program(
                    source,
                    stage,
                    &pass.interface,
                    &reads,
                    &targets,
                    &shadow_mips,
                    stage_mips,
                )?;
                prism_compiler::compile(Source::inline(glsl), stage, &ParseOptions::default())
            };
            let vertex = compile_stage(&vertex_source, ShaderStage::Vertex, &vertex_mips)?;
            let fragment = compile_stage(&fragment_source, ShaderStage::Fragment, &fragment_mips)?;
            let vertex_attributes = pass
                .interface
                .attributes
                .values()
                .map(|field| {
                    let rows = match field.ty {
                        UniformType::Float => 1,
                        UniformType::Vec2 => 2,
                        UniformType::Vec3 => 3,
                        UniformType::Vec4 => 4,
                        _ => 0,
                    };
                    (
                        field.location,
                        prism_ir::ValueType::Numeric {
                            scalar: prism_ir::ScalarType::Float,
                            width: 4,
                            columns: 1,
                            rows,
                        },
                    )
                })
                .collect();
            prism_api::validate_graphics(
                &vertex,
                Some(&fragment),
                &prism_api::GraphicsContract {
                    vertex_attributes,
                    color_targets: targets,
                    depth_target: None,
                    sample_count: 1,
                },
                &prism_api::CapabilityProfile {
                    max_color_targets: 8,
                    ..Default::default()
                },
            )?;
            imported.push(ImportedPass {
                specification: pass.clone(),
                vertex,
                fragment,
                dependencies: source_dependencies,
                shadow_mips,
            });
        }
        Ok(ImportedPack {
            passes: imported,
            attachments: manifest.attachments.clone(),
        })
    }
}

/// Convert explicitly declared terrain/composite/final interfaces.
/// Implicit resource aliases and dynamic gl_FragData indices
/// require manual porting and produce errors. The final-v1 ABI remains separate.
pub fn convert_program(
    source: &str,
    stage: ShaderStage,
    interface: &ProgramInterface,
    reads: &BTreeMap<String, String>,
    outputs: usize,
) -> Result<String> {
    if outputs > 8 {
        return Err(Error::new("convert", "expected at most 8 color outputs"));
    }
    convert_program_targets(
        source,
        stage,
        interface,
        reads,
        &vec![TargetFormat::Rgba8Unorm; outputs],
    )
}
/// Convert a graphics stage with typed MRT outputs. Integer attachments require
/// matching integer GLSL outputs; normalized/float attachments use float vectors.
pub fn convert_program_targets(
    source: &str,
    stage: ShaderStage,
    interface: &ProgramInterface,
    reads: &BTreeMap<String, String>,
    targets: &[TargetFormat],
) -> Result<String> {
    let reads = reads
        .keys()
        .map(|name| (name.as_str(), TargetFormat::Rgba8Unorm))
        .collect();
    convert_typed_program(
        source,
        stage,
        interface,
        &reads,
        targets,
        &[],
        &BTreeSet::new(),
    )
}

fn varying_width(ty: UniformType) -> u32 {
    match ty {
        UniformType::Mat3 => 3,
        UniformType::Mat4 => 4,
        _ => 1,
    }
}

fn read_binding(index: usize) -> Binding {
    Binding {
        group: 1 + (index / 8) as u32,
        binding: 2 * (index % 8) as u32,
    }
}

fn convert_typed_program(
    source: &str,
    stage: ShaderStage,
    interface: &ProgramInterface,
    reads: &BTreeMap<&str, TargetFormat>,
    targets: &[TargetFormat],
    shadow_mips: &[ShadowMipBinding],
    stage_mips: &BTreeSet<(String, u32)>,
) -> Result<String> {
    let outputs = targets.len();
    if targets.contains(&TargetFormat::Depth32Float) {
        return Err(Error::new("convert", "depth format used as color output"));
    }
    if !matches!(stage, ShaderStage::Vertex | ShaderStage::Fragment) {
        return Err(Error::new("convert", "graphics stage required"));
    }
    let mut names = BTreeSet::new();
    for name in interface
        .host
        .fields
        .keys()
        .chain(interface.attributes.keys())
        .chain(interface.varyings.keys())
        .map(String::as_str)
        .chain(reads.keys().copied())
    {
        if !names.insert(name) {
            return Err(Error::new(
                "convert",
                "host, resource and stage-interface names must be distinct",
            ));
        }
    }
    let mut glsl = String::from("#version 450\n");
    // Anonymous block members keep GLSL's lexical scoping. A function may
    // declare a parameter or local with the same name as a pack uniform.
    glsl.push_str(&interface.host.glsl_block("")?);
    let mut replacements = BTreeMap::<String, String>::new();
    let tokens = lex(source)?;
    let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
    let varying_locations: BTreeSet<_> = interface
        .varyings
        .values()
        .flat_map(|field| field.location..field.location.saturating_add(varying_width(field.ty)))
        .collect();
    let packed_vertex_outputs = stage == ShaderStage::Vertex
        && interface
            .varyings
            .values()
            .any(|field| varying_width(field.ty) > 1);
    let adapt_clip = stage == ShaderStage::Vertex && interface.clip_space != ClipSpace::Native;
    let alpha_cutoff = interface
        .alpha_cutoff
        .filter(|_| stage == ShaderStage::Fragment);
    if alpha_cutoff.is_some_and(|value| {
        !(0.0..=1.0).contains(&value)
            || targets
                .first()
                .is_none_or(|target| target.scalar_type() != prism_ir::ScalarType::Float)
    }) {
        return Err(Error::new(
            "convert",
            "alpha cutoff needs a value in 0..=1 and a floating first color output",
        ));
    }
    let wrap_entry = packed_vertex_outputs || adapt_clip || alpha_cutoff.is_some();
    let entry = if wrap_entry {
        "prism_pack_main"
    } else {
        "main"
    };
    if wrap_entry {
        replacements.insert("main".into(), entry.into());
    }
    let mut legacy_locations = (0..32).filter(|location| !varying_locations.contains(location));
    for (legacy, ty, name) in [
        ("gl_FogFragCoord", "float", "prism_fog_coord"),
        (
            if stage == ShaderStage::Vertex {
                "gl_FrontColor"
            } else {
                "gl_Color"
            },
            "vec4",
            "prism_front_color",
        ),
    ] {
        let location = legacy_locations.next();
        if words.contains(&legacy) {
            let location = location
                .ok_or_else(|| Error::new("convert", "no location for compatibility varying"))?;
            let direction = if stage == ShaderStage::Vertex {
                "out"
            } else {
                "in"
            };
            glsl.push_str(&format!(
                "layout(location={location}) {direction} {ty} {name};\n"
            ));
            replacements.insert(legacy.into(), name.into());
        }
    }
    for (legacy, name) in [
        ("gl_ModelViewMatrix", "modelViewMatrix"),
        ("gl_ProjectionMatrix", "projectionMatrix"),
        ("gl_NormalMatrix", "normalMatrix"),
    ] {
        if let Some(ty) = interface.host.fields.get(name) {
            let expression = if legacy == "gl_NormalMatrix" && *ty == UniformType::Mat4 {
                format!("mat3({name})")
            } else {
                name.to_owned()
            };
            replacements.insert(legacy.into(), expression);
        }
    }
    // `gl_Vertex` is read through a function declared ahead of the pack's
    // code. A pack may name a local `position` (SEUS V11 does), and the bare
    // attribute name would then read that local from there on.
    //
    // Iris's `chunkOffset`: a host that declares it keeps its own vertex
    // origin, and the legacy vertex is the attribute plus that offset. The
    // sum is formed before any matrix sees it, so a host may store world
    // positions and subtract the camera exactly.
    let legacy_vertex = (stage == ShaderStage::Vertex
        && interface
            .attributes
            .get("position")
            .is_some_and(|field| field.ty == UniformType::Vec4))
    .then(|| {
        if interface.host.fields.get(CHUNK_OFFSET) == Some(&UniformType::Vec3) {
            format!("vec4 {LEGACY_VERTEX} {{ return position + vec4({CHUNK_OFFSET}, 0.0); }}\n")
        } else {
            format!("vec4 {LEGACY_VERTEX} {{ return position; }}\n")
        }
    });
    if stage == ShaderStage::Vertex {
        for (legacy, name) in [
            ("gl_Vertex", "position"),
            ("gl_Normal", "normal"),
            ("gl_Color", "color"),
            ("gl_MultiTexCoord0", "texcoord0"),
            ("gl_MultiTexCoord1", "lightcoord"),
        ] {
            let explicit = match legacy {
                "gl_Color" => "vertexColor",
                "gl_Normal" => "vertexNormal",
                _ => name,
            };
            if let Some((name, _)) = interface
                .attributes
                .get_key_value(explicit)
                .or_else(|| interface.attributes.get_key_value(name))
            {
                let expression = if legacy == "gl_Vertex" && legacy_vertex.is_some() {
                    LEGACY_VERTEX.to_owned()
                } else {
                    name.clone()
                };
                replacements.insert(legacy.into(), expression);
            }
        }
    } else {
        if outputs == 0 || outputs > 8 {
            return Err(Error::new("convert", "expected 1..8 color outputs"));
        }
        for (location, target) in targets.iter().enumerate() {
            glsl.push_str(&format!(
                "layout(location={location}) out {} prism_output_{location};\n",
                match target.scalar_type() {
                    prism_ir::ScalarType::Uint => "uvec4",
                    prism_ir::ScalarType::Sint => "ivec4",
                    _ => "vec4",
                }
            ));
        }
        replacements.insert("gl_FragColor".into(), "prism_output_0".into());
    }
    let mut sampler_declarations = BTreeMap::new();
    let mut samplers = BTreeMap::new();
    for (i, (&name, format)) in reads.iter().enumerate() {
        if !crate::host::identifier(name) {
            return Err(Error::new("convert", "invalid sampler name"));
        }
        let Binding { group, binding } = read_binding(i);
        let comparison = *format == TargetFormat::Depth32Float;
        let sampler_type = if comparison {
            "samplerShadow"
        } else {
            "sampler"
        };
        sampler_declarations.insert(
            format!("prism_texture_{i}"),
            format!("layout(set={group},binding={binding}) uniform texture2D prism_texture_{i};\n"),
        );
        sampler_declarations.insert(
            format!("prism_sampler_{i}"),
            format!(
                "layout(set={group},binding={}) uniform {sampler_type} prism_sampler_{i};\n",
                binding + 1
            ),
        );
        samplers.insert(
            name,
            samplers::ReadSampler {
                texture: format!("prism_texture_{i}"),
                sampler: format!("prism_sampler_{i}"),
                comparison,
                mips: BTreeMap::new(),
            },
        );
    }
    for mip in shadow_mips {
        if stage_mips.contains(&(mip.sampler.clone(), mip.level)) {
            let sampler = samplers
                .get_mut(mip.sampler.as_str())
                .filter(|sampler| sampler.comparison)
                .ok_or_else(|| {
                    Error::new(
                        "convert",
                        "shadow2DLod requires a depth comparison attachment",
                    )
                })?;
            let texture = format!("{}_mip_{}", sampler.texture, mip.level);
            sampler_declarations.insert(
                texture.clone(),
                format!(
                    "layout(set={},binding={}) uniform texture2D {texture};\n",
                    mip.binding.group, mip.binding.binding
                ),
            );
            sampler.mips.insert(mip.level, texture);
        }
    }
    let mut explicit_outputs = BTreeSet::new();
    let mut ignored_outputs = BTreeSet::new();
    let mut flat_varyings = BTreeSet::new();
    let mut body = String::new();
    let mut i = 0;
    let mut braces = 0i32;
    let mut parens = 0i32;
    let mut local_array_lengths = Vec::<BTreeMap<&str, &str>>::new();
    while i < words.len() {
        let mut declaration = i;
        if braces == 0 && parens == 0 && words[i] == "layout" {
            while declaration < words.len() && words[declaration] != ")" {
                declaration += 1;
            }
            declaration += 1;
        }
        let flat = words.get(declaration) == Some(&"flat");
        declaration += usize::from(flat);
        if braces == 0
            && parens == 0
            && words
                .get(declaration)
                .is_some_and(|w| matches!(*w, "uniform" | "varying" | "in" | "out" | "attribute"))
        {
            let qualifier = words[declaration];
            let ty = *words
                .get(declaration + 1)
                .ok_or_else(|| Error::new("convert", "missing declaration type"))?;
            if flat
                && !matches!(
                    (stage, qualifier),
                    (ShaderStage::Vertex, "out") | (ShaderStage::Fragment, "in")
                )
            {
                return Err(Error::new("convert", "flat requires a stage varying"));
            }
            let declared_location = words[i..declaration]
                .windows(3)
                .find(|w| w[0] == "location" && w[1] == "=")
                .and_then(|w| w[2].parse::<usize>().ok());
            i = declaration + 2;
            loop {
                let name = *words
                    .get(i)
                    .ok_or_else(|| Error::new("convert", "incomplete declaration"))?;
                let expected = match qualifier {
                    "uniform" if reads.contains_key(name) => {
                        if reads[name] == TargetFormat::Depth32Float {
                            if ty == "sampler2D" {
                                return Err(Error::new(
                                    "convert",
                                    format!(
                                        "raw depth reads require a float attachment for {name}; depth32float expects sampler2DShadow"
                                    ),
                                ));
                            }
                            Some("sampler2DShadow")
                        } else {
                            Some("sampler2D")
                        }
                    }
                    "uniform" => interface.host.fields.get(name).map(|t| t.glsl()),
                    "attribute" => interface.attributes.get(name).map(|f| f.ty.glsl()),
                    "in" if stage == ShaderStage::Vertex => {
                        interface.attributes.get(name).map(|f| f.ty.glsl())
                    }
                    "out" if stage == ShaderStage::Fragment => {
                        if let Some(location) =
                            declared_location.filter(|location| *location < targets.len())
                        {
                            if !explicit_outputs.insert(location) {
                                return Err(Error::new(
                                    "convert",
                                    "duplicate explicit fragment output location",
                                ));
                            }
                            let ty = match targets[location].scalar_type() {
                                prism_ir::ScalarType::Uint => "uvec4",
                                prism_ir::ScalarType::Sint => "ivec4",
                                _ => "vec4",
                            };
                            replacements.insert(name.into(), format!("prism_output_{location}"));
                            Some(ty)
                        } else {
                            None
                        }
                    }
                    _ => interface.varyings.get(name).map(|f| f.ty.glsl()),
                };
                if expected != Some(ty) {
                    return Err(Error::new(
                        "convert",
                        format!("undeclared host/interface requirement {qualifier} {ty} {name}"),
                    ));
                }
                if flat {
                    flat_varyings.insert(name);
                }
                i += 1;
                match words.get(i) {
                    Some(&";") => {
                        i += 1;
                        break;
                    }
                    Some(&",") => i += 1,
                    _ => {
                        return Err(Error::new(
                            "convert",
                            "arrays, blocks and initializers require explicit porting",
                        ));
                    }
                }
            }
            continue;
        }
        if words[i] == "gl_FragData" {
            if stage != ShaderStage::Fragment
                || words.get(i + 1) != Some(&"[")
                || words.get(i + 3) != Some(&"]")
            {
                return Err(Error::new("convert", "invalid fragment output"));
            }
            let location = words[i + 2]
                .parse::<usize>()
                .map_err(|_| Error::new("convert", "dynamic draw-buffer index unsupported"))?;
            if location >= 8 {
                return Err(Error::new(
                    "convert",
                    "draw-buffer index exceeds attachments",
                ));
            }
            if location < outputs {
                body.push_str(&format!("prism_output_{location} "));
            } else {
                // GL discards writes for output locations without a draw buffer.
                // Keep private values because the shader can read/write swizzles.
                if ignored_outputs.insert(location) {
                    glsl.push_str(&format!("vec4 prism_ignored_output_{location};\n"));
                }
                body.push_str(&format!("prism_ignored_output_{location} "));
            }
            i += 4;
            continue;
        }
        let word = words[i];
        if word == "gl_TextureMatrix" {
            let unit = match words.get(i + 1..i + 4) {
                Some(["[", unit, "]"]) => unit.parse::<u8>().ok().filter(|&unit| unit < 8),
                _ => None,
            }
            .ok_or_else(|| {
                Error::new(
                    "convert",
                    "gl_TextureMatrix requires a constant unit in 0..8",
                )
            })?;
            let uniform = format!("textureMatrix{unit}");
            if interface.host.fields.get(&uniform) != Some(&UniformType::Mat4) {
                return Err(Error::new(
                    "convert",
                    format!("gl_TextureMatrix[{unit}] requires mat4 {uniform}"),
                ));
            }
            body.push_str(&format!("{uniform} "));
            i += 4;
            continue;
        }
        if word == "gl_Fog" {
            let (uniform, ty) = match words.get(i + 1..i + 3) {
                Some([".", "start"]) => ("fogStart", UniformType::Float),
                Some([".", "end"]) => ("fogEnd", UniformType::Float),
                Some([".", "color"]) => ("fixedFogColor", UniformType::Vec4),
                Some([".", "density"]) => ("fogDensity", UniformType::Float),
                Some([".", "scale"]) => ("fogScale", UniformType::Float),
                _ => return Err(Error::new("convert", "unsupported gl_Fog field")),
            };
            if interface.host.fields.get(uniform) != Some(&ty) {
                return Err(Error::new(
                    "convert",
                    format!("gl_Fog requires {} {uniform}", ty.glsl()),
                ));
            }
            body.push_str(uniform);
            body.push(' ');
            i += 3;
            continue;
        }
        if word == "ftransform" {
            if stage != ShaderStage::Vertex
                || words.get(i + 1..i + 3) != Some(&["(", ")"])
                || interface
                    .attributes
                    .get("position")
                    .is_none_or(|field| field.ty != UniformType::Vec4)
                || ["modelViewMatrix", "projectionMatrix"]
                    .iter()
                    .any(|name| interface.host.fields.get(*name) != Some(&UniformType::Mat4))
            {
                return Err(Error::new(
                    "convert",
                    "ftransform() requires vec4 position and explicit model-view/projection matrices",
                ));
            }
            body.push_str(&format!(
                "(projectionMatrix * (modelViewMatrix * {LEGACY_VERTEX})) "
            ));
            i += 3;
            continue;
        }
        // The GLSL frontend resolves array type lengths outside the function's
        // symbol table. Substitute an in-scope literal integer in type syntax.
        if word == "const"
            && let Some(["int", name, "=", value, ";"]) = words.get(i + 1..i + 6)
            && value.parse::<u32>().is_ok_and(|length| length > 0)
            && let Some(scope) = local_array_lengths.last_mut()
        {
            scope.insert(name, value);
        }
        if word == "["
            && i > 0
            && matches!(
                words[i - 1],
                "float" | "int" | "uint" | "bool" | "vec2" | "vec3" | "vec4" | "mat3" | "mat4"
            )
            && let Some([name, "]"]) = words.get(i + 1..i + 3)
            && let Some(length) = local_array_lengths
                .iter()
                .rev()
                .find_map(|scope| scope.get(name))
        {
            body.push_str(&format!("[ {length} ] "));
            i += 3;
            continue;
        }
        match word {
            "{" => {
                braces += 1;
                local_array_lengths.push(BTreeMap::new());
            }
            "}" => {
                braces -= 1;
                local_array_lengths.pop();
            }
            "(" => parens += 1,
            ")" => parens -= 1,
            _ => (),
        }
        let mapped = match word {
            "texture2D" => "texture",
            "texture2DLod" => "textureLod",
            "texture2DGrad" => "textureGrad",
            "texture2DProj" => "textureProj",
            "const" if words.get(i + 1) == Some(&"in") => {
                i += 1;
                "const"
            }
            _ => replacements.get(word).map_or(word, String::as_str),
        };
        if mapped.starts_with("gl_")
            && !matches!(
                mapped,
                "gl_Position"
                    | "gl_FragCoord"
                    | "gl_FrontFacing"
                    | "gl_FragDepth"
                    | "gl_VertexID"
                    | "gl_InstanceID"
                    | "gl_PointSize"
            )
        {
            return Err(Error::new(
                "convert",
                format!("unsupported built-in {mapped}"),
            ));
        }
        body.push_str(mapped);
        body.push(' ');
        i += 1;
    }
    let mut initialization = String::new();
    let mut matrix_outputs = String::new();
    for (fields, qualifier) in [
        (&interface.attributes, "in"),
        (
            &interface.varyings,
            if stage == ShaderStage::Vertex {
                "out"
            } else {
                "in"
            },
        ),
    ] {
        if std::ptr::eq(fields, &interface.attributes) && stage != ShaderStage::Vertex {
            continue;
        }
        let mut locations = BTreeSet::new();
        for (name, field) in fields {
            let width = varying_width(field.ty);
            let end = field
                .location
                .checked_add(width)
                .ok_or_else(|| Error::new("convert", "invalid interface location"))?;
            if !crate::host::identifier(name)
                || !(field.location..end).all(|location| locations.insert(location))
            {
                return Err(Error::new(
                    "convert",
                    "invalid or duplicate interface location",
                ));
            }
            let attribute = std::ptr::eq(fields, &interface.attributes);
            if field.ty == UniformType::IVec2
                || attribute && (field.ty == UniformType::Int || width > 1)
            {
                return Err(Error::new("convert", "unsupported stage interface type"));
            }
            let interpolation = if !attribute
                && (field.ty == UniformType::Int || flat_varyings.contains(name.as_str()))
            {
                "flat "
            } else {
                ""
            };
            let ty = field.ty.glsl();
            if width == 1 {
                glsl.push_str(&format!(
                    "layout(location={}) {interpolation}{qualifier} {ty} {name};\n",
                    field.location
                ));
            } else {
                glsl.push_str(&format!("{ty} {name};\n"));
                let mut columns = Vec::new();
                for (column, location) in (field.location..end).enumerate() {
                    let component = format!("prism_matrix_column_{location}");
                    glsl.push_str(&format!("layout(location={location}) {interpolation}{qualifier} vec{width} {component};\n"));
                    if stage == ShaderStage::Vertex {
                        matrix_outputs.push_str(&format!("{component} = {name}[{column}];\n"));
                    }
                    columns.push(component);
                }
                if stage == ShaderStage::Fragment {
                    initialization.push_str(&format!("{name} = {ty}({});\n", columns.join(", ")));
                }
            }
        }
    }
    for (name, ty) in &interface.host.fields {
        if *ty == UniformType::Bool {
            glsl.push_str(&format!("bool {name};\n"));
            initialization.push_str(&format!("{name} = prism_bool_{name} != 0u;\n"));
        }
    }
    if let Some(function) = &legacy_vertex {
        glsl.push_str(function);
    }
    glsl.push_str(&move_global_initializers(&body, initialization, entry)?);
    if wrap_entry {
        glsl.push_str(&format!("\nvoid main() {{ {entry}(); {matrix_outputs}"));
        if adapt_clip {
            glsl.push_str("gl_Position.z = (gl_Position.z + gl_Position.w) * 0.5;\n");
            if interface.clip_space == ClipSpace::OpenGlOffscreen {
                glsl.push_str("gl_Position.y = -gl_Position.y;\n");
            }
        }
        if let Some(cutoff) = alpha_cutoff {
            glsl.push_str(&format!("if (prism_output_0.a <= {cutoff:?}) discard;\n"));
        }
        glsl.push_str("}\n");
    }
    let mut glsl = samplers::lower_reads(&glsl, &samplers, stage == ShaderStage::Vertex)?;
    let mut resource_declarations = String::new();
    for token in lex(&glsl)? {
        if let Some(declaration) = sampler_declarations.remove(&glsl[token.span]) {
            resource_declarations.push_str(&declaration);
        }
    }
    glsl.insert_str("#version 450\n".len(), &resource_declarations);
    if words.contains(&"shadow2D") {
        // Legacy luminance-mode comparison replicates the result into RGB.
        glsl.insert_str(
            "#version 450\n".len(),
            "#define shadow2D(s, uv) vec4(vec3(texture(s, uv)), 1.0)\n",
        );
    }
    Ok(glsl)
}

// GLSL compatibility packs initialize mutable globals from uniforms and helper
// functions. Run these assignments in declaration order in the original main,
// where the GLSL frontend can keep call temporaries in the correct function.
fn move_global_initializers(
    source: &str,
    mut initialization: String,
    entry: &str,
) -> Result<String> {
    let tokens = lex(source)?;
    let word = |index: usize| tokens.get(index).map(|token| &source[token.span.clone()]);
    let mut depth = 0usize;
    let mut statement = 0;
    let mut main = None;
    let mut edits = Vec::new();
    let is_value_type = |value: &str| {
        matches!(
            value,
            "float"
                | "int"
                | "uint"
                | "bool"
                | "vec2"
                | "vec3"
                | "vec4"
                | "ivec2"
                | "ivec3"
                | "ivec4"
                | "uvec2"
                | "uvec3"
                | "uvec4"
                | "bvec2"
                | "bvec3"
                | "bvec4"
                | "mat2"
                | "mat3"
                | "mat4"
        )
    };
    for i in 0..tokens.len() {
        match word(i) {
            Some("{") => {
                if depth == 0
                    && word(statement) == Some("void")
                    && word(statement + 1) == Some(entry)
                {
                    main = Some(tokens[i].span.end);
                }
                depth += 1;
            }
            Some("}") => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    statement = i + 1;
                }
            }
            Some(";") if depth == 0 => {
                if word(statement).is_some_and(is_value_type) && word(statement + 2) == Some("=") {
                    // Split only at commas outside parentheses and array
                    // indexing. A constructor or function call may use commas.
                    let mut nesting = 0usize;
                    let mut separator = false;
                    for index in statement + 3..i {
                        match word(index) {
                            Some("(" | "[") => nesting += 1,
                            Some(")" | "]") => nesting = nesting.saturating_sub(1),
                            Some(",") if nesting == 0 => separator = true,
                            _ => (),
                        }
                    }
                    if !separator {
                        let start = tokens[statement + 2].span.start;
                        let end = tokens[i].span.start;
                        let name = word(statement + 1).unwrap();
                        initialization.push_str(name);
                        initialization.push(' ');
                        initialization.push_str(&source[start..end]);
                        initialization.push_str(";\n");
                        edits.push((start, end, ""));
                    }
                }
                statement = i + 1;
            }
            _ => (),
        }
    }
    if initialization.is_empty() {
        return Ok(source.to_owned());
    }
    let main = main.ok_or_else(|| Error::new("convert", "missing main for global initializers"))?;
    edits.push((main, main, &initialization));
    edits.sort_by_key(|&(start, _, _)| start);
    let mut output = String::with_capacity(source.len());
    let mut offset = 0;
    for (start, end, replacement) in edits {
        output.push_str(&source[offset..start]);
        output.push_str(replacement);
        offset = end;
    }
    output.push_str(&source[offset..]);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_pack_links_matrix_fog_and_explicit_depth_mips() -> Result<()> {
        let pack = Shaderpack {
            sources: [
                (
                    "legacy.vsh".into(),
                    concat!(
                        "#version 120\nvarying mat3 basis;\n",
                        "void main(){gl_Position=vec4(0,0,0,1); gl_FogFragCoord=0.25; ",
                        "gl_FrontColor=vec4(1); basis=mat3(1);}",
                    )
                    .into(),
                ),
                (
                    "legacy.fsh".into(),
                    concat!(
                        "#version 120\nvarying mat3 basis; uniform sampler2DShadow shadow;\n",
                        "struct Surface { float shadow; }; Surface surface;\n",
                        "void main(){const int length=2; float[length] kernel; ",
                        "kernel[0]=shadow2D(shadow,vec3(0.5)).x + ",
                        "shadow2DLod(shadow, vec3(0.5), 0).x + ",
                        "shadow2DLod(shadow, vec3(0.5), (4.0f)).x + ",
                        "textureLod(shadow, vec3(0.5), 4); ",
                        "float shadow=gl_FogFragCoord; surface.shadow=shadow; ",
                        "gl_FragData[6]=vec4(surface.shadow); ",
                        "gl_FragData[0]=gl_Fog.color * gl_Color * basis[0][0] * kernel[0];}",
                    )
                    .into(),
                ),
            ]
            .into(),
        };
        let mut manifest = PackManifest {
            attachments: [
                ("depth".into(), TargetFormat::Depth32Float),
                ("scene".into(), TargetFormat::Rgba8Unorm),
            ]
            .into(),
            external: ["depth".into()].into(),
            passes: vec![PackPass {
                name: "legacy".into(),
                vertex: "legacy.vsh".into(),
                fragment: "legacy.fsh".into(),
                after: vec![],
                reads: [("shadow".into(), "depth".into())].into(),
                writes: vec!["scene".into()],
                interface: ProgramInterface {
                    host: HostLayout {
                        fields: [("fixedFogColor".into(), UniformType::Vec4)].into(),
                    },
                    attributes: BTreeMap::new(),
                    varyings: [(
                        "basis".into(),
                        InterfaceField {
                            location: 0,
                            ty: UniformType::Mat3,
                        },
                    )]
                    .into(),
                    ..Default::default()
                },
            }],
        };
        let imported = pack.import(&manifest, &BTreeMap::new())?;
        let pass = &imported.passes[0];
        assert_eq!(pass.shadow_mips.len(), 1);
        let mip = &pass.shadow_mips[0];
        assert_eq!((mip.sampler.as_str(), mip.level), ("shadow", 4));
        assert_eq!(
            mip.binding,
            Binding {
                group: 1,
                binding: 2
            }
        );
        let fragment = &pass.fragment;
        assert!(
            fragment
                .resources()
                .iter()
                .any(|resource| resource.binding == mip.binding
                    && matches!(
                        resource.layout,
                        prism_ir::ResourceLayout::Image {
                            class: prism_ir::ImageClass::Depth { .. },
                            ..
                        }
                    ))
        );
        assert_eq!(fragment.outputs().len(), 1);
        assert_eq!(fragment.inputs().len(), 5);
        assert!(fragment.resources().iter().any(|resource| matches!(
            resource.layout,
            prism_ir::ResourceLayout::Image {
                class: prism_ir::ImageClass::Depth { .. },
                ..
            }
        )));
        assert!(fragment.resources().iter().any(|resource| matches!(
            resource.layout,
            prism_ir::ResourceLayout::Sampler { comparison: true }
        )));
        manifest
            .attachments
            .insert("depth".into(), TargetFormat::Rgba16Float);
        assert!(pack.import(&manifest, &BTreeMap::new()).is_err());
        Ok(())
    }
    use crate::{HostLayout, UniformType, UniformValue};
    fn fixture() -> (Shaderpack, PackManifest) {
        let sources=[
            ("gbuffers_terrain.vsh","#version 120\nuniform mat4 modelViewMatrix; varying vec2 uv; void main(){uv=gl_MultiTexCoord0.xy;gl_Position=modelViewMatrix*gl_Vertex;}"),
            ("gbuffers_terrain.fsh","#version 120\nuniform sampler2D texture;varying vec2 uv;uniform int hideGUI;void main(){gl_FragData[0]=texture2D(texture,uv);gl_FragData[1]=vec4(float(hideGUI));}"),
            ("composite.vsh","#version 120\nvarying vec2 uv;void main(){uv=gl_MultiTexCoord0.xy;gl_Position=gl_Vertex;}"),
            ("composite.fsh","#version 120\nuniform sampler2D colortex0,colortex1;varying vec2 uv;void main(){gl_FragColor=texture2D(colortex0,uv)+texture2D(colortex1,uv)*0.1;}"),
        ].into_iter().map(|(p,s)|(p.into(),s.into())).collect();
        let interface = ProgramInterfaceBuilder::make();
        let manifest = PackManifest {
            attachments: [
                ("texture".into(), TargetFormat::Rgba8Unorm),
                ("albedo".into(), TargetFormat::Rgba8Unorm),
                ("normal".into(), TargetFormat::Rgba16Float),
                ("scene".into(), TargetFormat::Rgba16Float),
            ]
            .into(),
            external: ["texture".into()].into(),
            passes: vec![
                PackPass {
                    name: "terrain".into(),
                    after: vec![],
                    vertex: "gbuffers_terrain.vsh".into(),
                    fragment: "gbuffers_terrain.fsh".into(),
                    reads: [("texture".into(), "texture".into())].into(),
                    writes: vec!["albedo".into(), "normal".into()],
                    interface: interface.clone(),
                },
                PackPass {
                    name: "composite".into(),
                    after: vec!["terrain".into()],
                    vertex: "composite.vsh".into(),
                    fragment: "composite.fsh".into(),
                    reads: [
                        ("colortex0".into(), "albedo".into()),
                        ("colortex1".into(), "normal".into()),
                    ]
                    .into(),
                    writes: vec!["scene".into()],
                    interface,
                },
            ],
        };
        (Shaderpack { sources }, manifest)
    }
    struct ProgramInterfaceBuilder;
    impl ProgramInterfaceBuilder {
        fn make() -> ProgramInterface {
            ProgramInterface {
                host: HostLayout {
                    fields: [
                        ("hideGUI".into(), UniformType::Int),
                        ("modelViewMatrix".into(), UniformType::Mat4),
                    ]
                    .into(),
                },
                attributes: [
                    (
                        "position".into(),
                        InterfaceField {
                            location: 0,
                            ty: UniformType::Vec4,
                        },
                    ),
                    (
                        "texcoord0".into(),
                        InterfaceField {
                            location: 1,
                            ty: UniformType::Vec4,
                        },
                    ),
                ]
                .into(),
                varyings: [(
                    "uv".into(),
                    InterfaceField {
                        location: 0,
                        ty: UniformType::Vec2,
                    },
                )]
                .into(),
                ..Default::default()
            }
        }
    }
    #[test]
    fn chunk_offset_moves_the_legacy_vertex() -> Result<()> {
        let source = "#version 120\nvoid main(){vec4 p=gl_ModelViewMatrix*gl_Vertex;gl_Position=ftransform()+p;}";
        let mut interface = ProgramInterfaceBuilder::make();
        let convert = |interface: &ProgramInterface| {
            convert_program(source, ShaderStage::Vertex, interface, &BTreeMap::new(), 1)
        };
        interface
            .host
            .fields
            .insert("projectionMatrix".into(), UniformType::Mat4);
        let plain = convert(&interface)?;
        assert!(plain.contains("{ return position; }"), "{plain}");
        assert!(!plain.contains(CHUNK_OFFSET), "{plain}");
        interface
            .host
            .fields
            .insert(CHUNK_OFFSET.into(), UniformType::Vec3);
        let offset = convert(&interface)?;
        assert!(
            offset.contains("{ return position + vec4(chunkOffset, 0.0); }"),
            "{offset}"
        );
        // The definition, gl_Vertex and ftransform(). Nothing reads the bare attribute.
        assert_eq!(offset.matches(LEGACY_VERTEX).count(), 3, "{offset}");
        assert_eq!(offset.matches("position").count(), 2, "{offset}");
        // Any other type is an ordinary uniform, not the offset.
        interface
            .host
            .fields
            .insert(CHUNK_OFFSET.into(), UniformType::Vec4);
        assert!(convert(&interface)?.contains("{ return position; }"));
        Ok(())
    }
    /// SEUS V11's terrain stage declares `vec4 position` in `main` and reads
    /// `gl_Vertex` after it. That read is still the vertex attribute.
    #[test]
    fn pack_local_named_position_does_not_capture_the_vertex() -> Result<()> {
        let (mut pack, manifest) = fixture();
        let source = concat!(
            "#version 120\nuniform mat4 modelViewMatrix; varying vec2 uv;\n",
            "void main(){ vec4 position = vec4(2.0); uv = gl_MultiTexCoord0.xy + position.xy;\n",
            "gl_Position = modelViewMatrix * gl_Vertex; }"
        );
        pack.sources
            .insert("gbuffers_terrain.vsh".into(), source.into());
        let converted = convert_program(
            source,
            ShaderStage::Vertex,
            &manifest.passes[0].interface,
            &BTreeMap::new(),
            1,
        )?;
        let main = &converted[converted.find("void main").expect("converted entry")..];
        assert!(
            main.contains(&format!("modelViewMatrix * {LEGACY_VERTEX}")),
            "{main}"
        );
        // The whole program still links with the shadowing local in place.
        pack.import(&manifest, &BTreeMap::new())?;
        Ok(())
    }
    #[test]
    fn terrain_mrt_composite_and_typed_host_contract() -> Result<()> {
        let (pack, mut manifest) = fixture();
        let imported = pack.import(&manifest, &BTreeMap::new())?;
        assert_eq!(imported.passes.len(), 2);
        assert_eq!(imported.passes[0].fragment.outputs().len(), 2);
        assert_eq!(
            imported.passes[1]
                .fragment
                .resources()
                .iter()
                .filter(|r| r.binding.group == 1)
                .count(),
            4
        );
        let host = &manifest.passes[0].interface.host;
        let values = [
            ("hideGUI".into(), UniformValue::Int(1)),
            ("modelViewMatrix".into(), UniformValue::Mat4([[1.; 4]; 4])),
        ]
        .into();
        assert_eq!(host.pack(&values)?.len(), 80);
        assert!(host.pack(&BTreeMap::new()).is_err());
        manifest.passes[1].after.clear();
        assert!(pack.import(&manifest, &BTreeMap::new()).is_err());
        Ok(())
    }
    #[test]
    fn legacy_transforms_and_flat_varyings_link_with_explicit_host_fields() -> Result<()> {
        let (mut pack, mut manifest) = fixture();
        manifest.passes.truncate(1);
        let interface = &mut manifest.passes[0].interface;
        interface.host.fields.extend([
            ("atlasSize".into(), UniformType::IVec2),
            ("fogEnd".into(), UniformType::Float),
            ("fogStart".into(), UniformType::Float),
            ("heavyFog".into(), UniformType::Bool),
            ("normalMatrix".into(), UniformType::Mat3),
            ("projectionMatrix".into(), UniformType::Mat4),
            ("textureMatrix0".into(), UniformType::Mat4),
        ]);
        interface.attributes.extend([
            (
                "vertexNormal".into(),
                InterfaceField {
                    location: 2,
                    ty: UniformType::Vec3,
                },
            ),
            (
                "vertexColor".into(),
                InterfaceField {
                    location: 3,
                    ty: UniformType::Vec4,
                },
            ),
        ]);
        interface.varyings.extend([
            (
                "color".into(),
                InterfaceField {
                    location: 1,
                    ty: UniformType::Vec4,
                },
            ),
            (
                "mat".into(),
                InterfaceField {
                    location: 2,
                    ty: UniformType::Int,
                },
            ),
        ]);
        pack.sources.insert(
            "gbuffers_terrain.vsh".into(),
            concat!(
                "#version 130\nflat out vec2 uv; out vec4 color; flat out int mat;\n",
                "void main() { uv=(gl_TextureMatrix[0]*gl_MultiTexCoord0).xy; ",
                "color=gl_Color; mat=int((gl_NormalMatrix*gl_Normal).z); gl_Position=ftransform(); }"
            ).into(),
        );
        pack.sources.insert(
            "gbuffers_terrain.fsh".into(),
            concat!(
                "#version 130\nflat in vec2 uv; in vec4 color; flat in int mat;\n",
                "uniform sampler2D texture; uniform ivec2 atlasSize; uniform bool heavyFog; ",
                "int width(ivec2 atlasSize) { return atlasSize.x; } ",
                "int atlasWidth = heavyFog ? width(atlasSize) : 0; ",
                "void main() { gl_FragData[0]=texture2D(texture,uv)*color; ",
                "gl_FragData[1]=vec4(float(mat + atlasWidth) + gl_Fog.end - gl_Fog.start); }"
            )
            .into(),
        );
        let imported = pack.import(&manifest, &BTreeMap::new())?;
        let fragment = &imported.passes[0].fragment;
        assert_eq!(fragment.inputs()[0].interpolation.as_deref(), Some("Flat"));
        assert_eq!(fragment.inputs()[2].interpolation.as_deref(), Some("Flat"));
        let layout = HostLayout {
            fields: [
                ("normalMatrix".into(), UniformType::Mat3),
                ("next".into(), UniformType::Float),
            ]
            .into(),
        };
        let packed = layout.pack(
            &[
                (
                    "normalMatrix".into(),
                    UniformValue::Mat3([[1., 2., 3.], [4., 5., 6.], [7., 8., 9.]]),
                ),
                ("next".into(), UniformValue::Float(10.)),
            ]
            .into(),
        )?;
        let words: Vec<_> = packed
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&bytes| f32::from_ne_bytes(bytes))
            .collect();
        // Fields are sorted by name; every matrix column has a padding word.
        assert_eq!(
            words,
            [
                10., 0., 0., 0., 1., 2., 3., 0., 4., 5., 6., 0., 7., 8., 9., 0.
            ]
        );
        let source = pack.sources.get_mut("gbuffers_terrain.fsh").unwrap();
        *source = source.replace("flat in vec2", "in vec2");
        assert!(
            pack.import(&manifest, &BTreeMap::new())
                .err()
                .unwrap()
                .message
                .contains("incompatible with vertex output")
        );
        Ok(())
    }

    #[test]
    fn inactive_pack_include_is_not_loaded() -> Result<()> {
        let pack=Shaderpack {sources:[("final.fsh".into(),"#version 120\n#if 0\n#include \"missing.glsl\"\n#endif\nvoid main(){gl_FragColor=vec4(1);}".into())].into()};
        assert_eq!(
            pack.convert_final("final.fsh", &BTreeMap::new())?
                .dependencies
                .len(),
            1
        );
        Ok(())
    }
}

#[cfg(test)]
mod integer_tests {
    use super::*;
    #[test]
    fn typed_mrt_output_survives_import_and_rejects_scalar_mismatch() -> Result<()> {
        let vertex = "#version 450\nvoid main(){gl_Position=vec4(0,0,0,1);}";
        let fragment =
            "#version 450\nlayout(location=0) out uvec4 packed;void main(){packed=uvec4(1,2,3,4);}";
        let pack = Shaderpack {
            sources: [
                ("terrain.vsh".into(), vertex.into()),
                ("terrain.fsh".into(), fragment.into()),
            ]
            .into(),
        };
        let mut manifest = PackManifest {
            attachments: [("data".into(), TargetFormat::Rgba32Uint)].into(),
            external: Default::default(),
            passes: vec![PackPass {
                name: "terrain".into(),
                vertex: "terrain.vsh".into(),
                fragment: "terrain.fsh".into(),
                after: vec![],
                reads: Default::default(),
                writes: vec!["data".into()],
                interface: Default::default(),
            }],
        };
        let imported = pack.import(&manifest, &BTreeMap::new())?;
        assert!(matches!(
            imported.passes[0].fragment.outputs()[0].ty,
            prism_ir::ValueType::Numeric {
                scalar: prism_ir::ScalarType::Uint,
                ..
            }
        ));
        manifest
            .attachments
            .insert("data".into(), TargetFormat::Rgba8Unorm);
        assert!(pack.import(&manifest, &BTreeMap::new()).is_err());
        Ok(())
    }
}
