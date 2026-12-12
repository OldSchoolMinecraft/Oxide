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
    /// Compatibility varyings (`gl_FogFragCoord`, `gl_Color`, `gl_TexCoord[n]`)
    /// that either stage of the program uses, so both stages declare them.
    pub compat: BTreeSet<String>,
    /// Host expressions for legacy vertex built-ins, replacing the default
    /// attribute mapping. They apply when the program has the
    /// `lightcoord` attribute these expressions are written over.
    pub legacy: BTreeMap<String, String>,
    /// Host GLSL declared ahead of the vertex stage, for what the `legacy`
    /// expressions call.
    pub prelude: String,
    /// Varyings either stage declares `flat`. A stage that does not declare
    /// one still has to agree with the other about it.
    pub flat: BTreeSet<String>,
}
/// Lets the importer complete a pass's interface from its two stages: the
/// uniforms and varyings they declare, and only the samplers they declare.
#[derive(Clone, Debug, Default)]
pub struct Derive {
    /// Attachments for samplers declared `sampler2DShadow`. `reads` holds
    /// the candidates for plain `sampler2D` declarations.
    pub shadow_reads: BTreeMap<String, String>,
    /// The attachment for a `sampler2D` the host has no resource for.
    pub fallback_read: Option<String>,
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
    /// `Some` treats `reads` and the interface as what the host can supply,
    /// and takes what the program needs from its declarations.
    pub derive: Option<Derive>,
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
            let declared = &manifest.passes[index];
            let context = |stage: &str, error: Error| {
                Error::new(
                    error.phase,
                    format!("{} ({stage}): {}", declared.name, error.message),
                )
            };
            let mut source_dependencies = BTreeSet::new();
            let mut load_stage = |file: &str| {
                let expanded = self.expand_with_defines(file, defines)?;
                source_dependencies.extend(expanded.dependencies);
                preprocess(&expanded.source, defines)
            };
            let vertex_source = load_stage(&declared.vertex).map_err(|e| context("vertex", e))?;
            let fragment_source =
                load_stage(&declared.fragment).map_err(|e| context("fragment", e))?;
            let derived;
            let pass = match &declared.derive {
                Some(derive) => {
                    derived = derive_pass(declared, derive, &vertex_source, &fragment_source)
                        .map_err(|e| context("interface", e))?;
                    &derived
                }
                None => declared,
            };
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
                // PRISM_DUMP_GLSL names a directory that receives what the
                // GLSL frontend is given, one file per pass and stage.
                if let Some(directory) = std::env::var_os("PRISM_DUMP_GLSL") {
                    let _ = std::fs::write(
                        std::path::Path::new(&directory)
                            .join(format!("{}.{stage:?}.glsl", pass.name)),
                        &glsl,
                    );
                }
                prism_compiler::compile(Source::inline(glsl), stage, &ParseOptions::default())
            };
            let vertex = compile_stage(&vertex_source, ShaderStage::Vertex, &vertex_mips)
                .map_err(|e| context("vertex", e))?;
            let fragment = compile_stage(&fragment_source, ShaderStage::Fragment, &fragment_mips)
                .map_err(|e| context("fragment", e))?;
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
            )
            .map_err(|e| context("link", e))?;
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

/// One `uniform`, `attribute`, `varying`, `in` or `out` statement at global
/// scope, as far as the importer reads it.
struct Declaration<'a> {
    qualifier: &'a str,
    flat: bool,
    location: Option<usize>,
    ty: &'a str,
    /// Each declared name, and whether it is an array.
    names: Vec<(&'a str, bool)>,
    /// The index after the closing `;`.
    end: usize,
}

/// Reads the declaration that starts at `words[start]`, which must be at
/// brace and parenthesis depth zero. `Ok(None)` is any other statement.
fn global_declaration<'a>(words: &[&'a str], start: usize) -> Result<Option<Declaration<'a>>> {
    let mut i = start;
    let mut location = None;
    let mut flat = false;
    let mut qualifier = None;
    loop {
        match words.get(i).copied() {
            Some("layout") if words.get(i + 1) == Some(&"(") => {
                let close = words[i..]
                    .iter()
                    .position(|w| *w == ")")
                    .ok_or_else(|| Error::new("convert", "unterminated layout qualifier"))?;
                location = location.or(words[i..i + close]
                    .windows(3)
                    .find(|w| w[0] == "location" && w[1] == "=")
                    .and_then(|w| w[2].parse::<usize>().ok()));
                i += close + 1;
            }
            Some("flat") => {
                flat = true;
                i += 1;
            }
            Some(
                "smooth" | "noperspective" | "centroid" | "invariant" | "highp" | "mediump"
                | "lowp" | "precise",
            ) => i += 1,
            Some(word @ ("uniform" | "varying" | "in" | "out" | "attribute"))
                if qualifier.is_none() =>
            {
                qualifier = Some(word);
                i += 1;
            }
            _ => break,
        }
    }
    let Some(qualifier) = qualifier else {
        return Ok(None);
    };
    let ty = *words
        .get(i)
        .ok_or_else(|| Error::new("convert", "missing declaration type"))?;
    i += 1;
    if words.get(i) == Some(&"{") {
        return Err(Error::new(
            "convert",
            format!("interface block {qualifier} {ty} requires explicit porting"),
        ));
    }
    let mut names = Vec::new();
    loop {
        let name = *words
            .get(i)
            .ok_or_else(|| Error::new("convert", "incomplete declaration"))?;
        i += 1;
        let mut array = false;
        if words.get(i) == Some(&"[") {
            array = true;
            while words.get(i).is_some_and(|w| *w != "]") {
                i += 1;
            }
            i += 1;
        }
        if words.get(i) == Some(&"=") {
            // An initializer on an interface variable has no effect on what
            // the host supplies. Skip to the end of this declarator.
            let mut nesting = 0usize;
            while let Some(word) = words.get(i) {
                match *word {
                    "(" | "[" | "{" => nesting += 1,
                    ")" | "]" | "}" => nesting = nesting.saturating_sub(1),
                    "," | ";" if nesting == 0 => break,
                    _ => (),
                }
                i += 1;
            }
        }
        names.push((name, array));
        match words.get(i).copied() {
            Some(";") => {
                i += 1;
                break;
            }
            Some(",") => i += 1,
            _ => {
                return Err(Error::new(
                    "convert",
                    format!("unreadable declaration of {qualifier} {ty} {name}"),
                ));
            }
        }
    }
    Ok(Some(Declaration {
        qualifier,
        flat,
        location,
        ty,
        names,
        end: i,
    }))
}

/// Every interface declaration at global scope, in source order.
fn global_declarations<'a>(words: &[&'a str]) -> Result<Vec<Declaration<'a>>> {
    let mut found = Vec::new();
    let (mut braces, mut parens) = (0i32, 0i32);
    let mut i = 0;
    while i < words.len() {
        if braces == 0
            && parens == 0
            && let Some(declaration) = global_declaration(words, i)?
        {
            i = declaration.end;
            found.push(declaration);
            continue;
        }
        match words[i] {
            "{" => braces += 1,
            "}" => braces -= 1,
            "(" => parens += 1,
            ")" => parens -= 1,
            _ => (),
        }
        i += 1;
    }
    Ok(found)
}

fn uniform_type(name: &str) -> Option<UniformType> {
    Some(match name {
        "float" => UniformType::Float,
        "int" => UniformType::Int,
        "bool" => UniformType::Bool,
        "vec2" => UniformType::Vec2,
        "ivec2" => UniformType::IVec2,
        "ivec3" => UniformType::IVec3,
        "ivec4" => UniformType::IVec4,
        "vec3" => UniformType::Vec3,
        "vec4" => UniformType::Vec4,
        "mat3" | "mat3x3" => UniformType::Mat3,
        "mat4" | "mat4x4" => UniformType::Mat4,
        "mat2" | "mat2x2" => UniformType::Mat2,
        "mat2x3" => UniformType::Mat2x3,
        "mat2x4" => UniformType::Mat2x4,
        "mat3x2" => UniformType::Mat3x2,
        "mat3x4" => UniformType::Mat3x4,
        "mat4x2" => UniformType::Mat4x2,
        "mat4x3" => UniformType::Mat4x3,
        _ => return None,
    })
}

/// The compatibility varyings a stage uses, by the names `ProgramInterface`
/// records them under.
fn compat_uses(words: &[&str], stage: ShaderStage) -> BTreeSet<String> {
    let mut used = BTreeSet::new();
    for (i, word) in words.iter().enumerate() {
        match *word {
            "gl_FogFragCoord" => {
                used.insert("gl_FogFragCoord".to_owned());
            }
            "gl_FrontColor" => {
                used.insert("gl_Color".to_owned());
            }
            "gl_Color" if stage == ShaderStage::Fragment => {
                used.insert("gl_Color".to_owned());
            }
            "gl_TexCoord" => {
                if let Some(["[", unit, "]"]) = words.get(i + 1..i + 4)
                    && unit.parse::<u8>().is_ok_and(|unit| unit < 4)
                {
                    used.insert(format!("gl_TexCoord{unit}"));
                }
            }
            _ => (),
        }
    }
    used
}

/// Completes `pass` from its preprocessed stages: see [Derive].
fn derive_pass(pass: &PackPass, derive: &Derive, vertex: &str, fragment: &str) -> Result<PackPass> {
    let mut derived = pass.clone();
    derived.derive = None;
    let mut reads = BTreeMap::new();
    let mut varyings = BTreeMap::<String, (UniformType, bool)>::new();
    for (source, stage) in [
        (vertex, ShaderStage::Vertex),
        (fragment, ShaderStage::Fragment),
    ] {
        let tokens = lex(source)?;
        let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
        derived.interface.compat.extend(compat_uses(&words, stage));
        for declaration in global_declarations(&words)? {
            let Declaration {
                qualifier,
                flat,
                ty,
                ref names,
                ..
            } = declaration;
            for &(name, array) in names {
                let unsupported = |what: &str| {
                    Error::new(
                        "convert",
                        format!("{what} {qualifier} {ty} {name} requires explicit porting"),
                    )
                };
                match (qualifier, stage) {
                    ("uniform", _) if ty.contains("sampler") => {
                        if array {
                            return Err(unsupported("sampler array"));
                        }
                        let attachment = match ty {
                            "sampler2D" => pass.reads.get(name).or(derive.fallback_read.as_ref()),
                            "sampler2DShadow" => derive.shadow_reads.get(name),
                            _ => return Err(unsupported("sampler type")),
                        }
                        .ok_or_else(|| unsupported("unknown resource"))?;
                        reads.insert(name.to_owned(), attachment.clone());
                    }
                    ("uniform", _) => {
                        let ty = uniform_type(ty)
                            .filter(|ty| !array && ty.uniform())
                            .ok_or_else(|| unsupported("uniform type"))?;
                        if derived
                            .interface
                            .host
                            .fields
                            .insert(name.to_owned(), ty)
                            .is_some_and(|previous| previous != ty)
                        {
                            return Err(unsupported("conflicting"));
                        }
                    }
                    ("attribute", _) | ("in", ShaderStage::Vertex) => {
                        let ty = uniform_type(ty)
                            .filter(|_| !array)
                            .ok_or_else(|| unsupported("attribute type"))?;
                        // The host offers its vertex data by name; the stage
                        // chooses how many components it reads.
                        derived
                            .interface
                            .attributes
                            .get_mut(name)
                            .ok_or_else(|| unsupported("unknown vertex data"))?
                            .ty = ty;
                    }
                    // A fragment output is an attachment, not a varying.
                    ("out", ShaderStage::Fragment) => (),
                    _ => {
                        let ty = uniform_type(ty)
                            .filter(|_| !array)
                            .ok_or_else(|| unsupported("varying type"))?;
                        let entry = varyings.entry(name.to_owned()).or_insert((ty, flat));
                        if entry.0 != ty {
                            return Err(unsupported("conflicting"));
                        }
                        entry.1 |= flat;
                    }
                }
            }
        }
    }
    derived.reads = reads;
    let mut location = 0;
    derived.interface.varyings.clear();
    for (name, (ty, flat)) in varyings {
        if flat {
            derived.interface.flat.insert(name.clone());
        }
        derived
            .interface
            .varyings
            .insert(name, InterfaceField { location, ty });
        location += varying_width(ty);
    }
    Ok(derived)
}

fn varying_width(ty: UniformType) -> u32 {
    ty.matrix().map_or(1, |(columns, _)| columns)
}

fn read_binding(index: usize) -> Binding {
    Binding {
        group: 1 + (index / 8) as u32,
        binding: 2 * (index % 8) as u32,
    }
}

/// Gives `T[] name = T[](a, b, c)` its length. GLSL takes the size of an
/// unsized array from its initializer; the frontend reads `T[]` as an array
/// sized at run time, which no variable may be.
fn size_array_initializers(source: &str) -> Result<String> {
    let tokens = lex(source)?;
    let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
    // Byte offsets just after an empty `[`, and the length to write there.
    let mut sizes = Vec::new();
    let mut statement = 0;
    let mut i = 0;
    while i < words.len() {
        match words[i] {
            ";" | "{" | "}" => statement = i + 1,
            // The constructor: `] (` straight after its brackets.
            "(" if i > 0 && words[i - 1] == "]" => {
                let mut depth = 0usize;
                let mut arguments = 0usize;
                let mut any = false;
                let mut end = i;
                for (j, word) in words.iter().enumerate().skip(i) {
                    match *word {
                        "(" | "[" => depth += 1,
                        ")" | "]" => {
                            depth -= 1;
                            if depth == 0 {
                                end = j;
                                break;
                            }
                        }
                        "," if depth == 1 => arguments += 1,
                        _ => any = true,
                    }
                }
                if any {
                    for j in statement..i {
                        if words[j] == "[" && words.get(j + 1) == Some(&"]") {
                            sizes.push((tokens[j].span.end, arguments + 1));
                        }
                    }
                }
                i = end;
            }
            _ => (),
        }
        i += 1;
    }
    let mut out = source.to_owned();
    for (offset, size) in sizes.into_iter().rev() {
        out.insert_str(offset, &size.to_string());
    }
    Ok(out)
}

const TEXTURE_GATHER: &str = "\
vec4 prism_textureGather(sampler2D s, vec2 uv, int c) {
vec2 size = vec2(textureSize(s, 0)); vec2 t = 1.0 / size;
vec2 p = (floor(uv * size - 0.5) + 0.5) * t;
return vec4(textureLod(s, p + vec2(0.0, t.y), 0.0)[c], textureLod(s, p + t, 0.0)[c],
textureLod(s, p + vec2(t.x, 0.0), 0.0)[c], textureLod(s, p, 0.0)[c]); }
vec4 prism_textureGather(sampler2D s, vec2 uv) { return prism_textureGather(s, uv, 0); }
vec4 prism_textureGather(sampler2DShadow s, vec2 uv, float r) {
vec2 size = vec2(textureSize(s, 0)); vec2 t = 1.0 / size;
vec2 p = (floor(uv * size - 0.5) + 0.5) * t;
return vec4(texture(s, vec3(p + vec2(0.0, t.y), r)), texture(s, vec3(p + t, r)),
texture(s, vec3(p + vec2(t.x, 0.0), r)), texture(s, vec3(p, r))); }
";

/// Rewrites `m[i].x = e;` on a matrix through a temporary column: the
/// frontend cannot assign to a component of a matrix column.
fn split_column_writes(source: &str) -> Result<String> {
    let tokens = lex(source)?;
    let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
    // Every name the program declares as a matrix, and its column height.
    let mut matrices = BTreeMap::new();
    for pair in words.windows(2) {
        if let Some((_, rows)) = uniform_type(pair[0]).and_then(UniformType::matrix) {
            matrices.insert(pair[1], rows);
        }
    }
    let mut edits = Vec::new();
    for i in 0..words.len() {
        let Some(rows) = matrices.get(words[i]) else {
            continue;
        };
        if words.get(i + 1) != Some(&"[") || !(i == 0 || matches!(words[i - 1], ";" | "{" | "}")) {
            continue;
        }
        let Some(close) = (i + 2..words.len()).find(|&j| words[j] == "]") else {
            continue;
        };
        if words.get(close + 1) != Some(&".") || close + 3 >= words.len() {
            continue;
        }
        let Some(end) = (close + 3..words.len()).find(|&j| words[j] == ";") else {
            continue;
        };
        let rest = source[tokens[close + 2].span.end..tokens[end].span.start].trim();
        let assigns = ["=", "+=", "-=", "*=", "/="]
            .iter()
            .any(|op| rest.starts_with(op))
            && !rest.starts_with("==");
        if !assigns {
            continue;
        }
        let column = &source[tokens[i].span.start..tokens[close].span.end];
        let field = words[close + 2];
        edits.push((
            tokens[i].span.start..tokens[end].span.end,
            format!(
                "{{ vec{rows} prism_column = {column}; prism_column.{field} {rest}; {column} = prism_column; }}"
            ),
        ));
    }
    let mut out = source.to_owned();
    for (span, text) in edits.into_iter().rev() {
        out.replace_range(span, &text);
    }
    Ok(out)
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
    let mut source = size_array_initializers(source)?;
    let gathers: Vec<_> = lex(&source)?
        .into_iter()
        .filter(|token| &source[token.span.clone()] == "textureGather")
        .map(|token| token.span.start)
        .collect();
    if !gathers.is_empty() {
        // The frontend has no `textureGather`. With linear filtering a
        // sample at a texel's centre is that texel, so four samples stand in.
        for at in gathers.into_iter().rev() {
            source.insert_str(at, "prism_");
        }
        let at = if source.starts_with("#version") {
            source.find('\n').map_or(source.len(), |at| at + 1)
        } else {
            0
        };
        source.insert_str(at, TEXTURE_GATHER);
    }
    source = split_column_writes(&source)?;
    // `modf(x, v.y)`: an `out` argument cannot be a vector component in
    // WGSL, so the whole part is assigned where the call stands.
    let modfs: Vec<_> = {
        let tokens = lex(&source)?;
        let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
        let mut found = Vec::new();
        for i in 0..words.len() {
            if words[i] != "modf" || words.get(i + 1) != Some(&"(") {
                continue;
            }
            let (mut depth, mut comma, mut close) = (0usize, None, None);
            for j in i + 1..words.len() {
                match words[j] {
                    "(" | "[" => depth += 1,
                    ")" | "]" => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(j);
                            break;
                        }
                    }
                    "," if depth == 1 && comma.is_none() => comma = Some(j),
                    _ => (),
                }
            }
            if let (Some(comma), Some(close)) = (comma, close)
                && close > comma + 2
            {
                let value = &source[tokens[i + 1].span.end..tokens[comma].span.start];
                let whole = &source[tokens[comma].span.end..tokens[close].span.start];
                found.push((
                    tokens[i].span.start..tokens[close].span.end,
                    format!("(({value}) - (({whole}) = trunc({value})))"),
                ));
            }
        }
        found
    };
    // From the end, so spans stay valid. A call around one already
    // rewritten keeps the `out` overload.
    let mut rewritten = usize::MAX;
    for (span, text) in modfs.into_iter().rev() {
        if span.end <= rewritten {
            rewritten = span.start;
            source.replace_range(span, &text);
        }
    }
    // The frontend drops what follows a `discard` in its block and then
    // misses the expressions later statements share with it.
    let discards: Vec<_> = {
        let tokens = lex(&source)?;
        let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
        (0..words.len())
            .filter(|&i| {
                words[i] == "discard"
                    && words.get(i + 1) == Some(&";")
                    && words.get(i + 2).is_some_and(|next| *next != "}")
            })
            .map(|i| tokens[i].span.start)
            .collect()
    };
    for at in discards.into_iter().rev() {
        source.insert_str(at, "if (true) ");
    }
    let source = &source;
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
        // A pack may name a varying as the host names an attribute
        // (`position`); the attribute is then declared under another name.
        .chain(
            interface
                .varyings
                .keys()
                .filter(|name| !interface.attributes.contains_key(*name)),
        )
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
    let attribute_name = |name: &str| {
        if interface.varyings.contains_key(name) {
            format!("prism_attribute_{name}")
        } else {
            name.to_owned()
        }
    };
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
    // The pack's `main` always runs inside a wrapper, which is where matrix
    // varyings, clip space, narrow outputs and the alpha test are finished.
    let wrap_entry = true;
    let _ = packed_vertex_outputs;
    let entry = "prism_pack_main";
    replacements.insert("main".into(), entry.into());
    let mut legacy_locations = (0..32).filter(|location| !varying_locations.contains(location));
    let color_word = if stage == ShaderStage::Vertex {
        "gl_FrontColor"
    } else {
        "gl_Color"
    };
    let own_compat = compat_uses(&words, stage);
    for (key, legacy, ty, name) in [
        (
            "gl_FogFragCoord",
            "gl_FogFragCoord",
            "float",
            "prism_fog_coord",
        ),
        ("gl_Color", color_word, "vec4", "prism_front_color"),
        ("gl_TexCoord0", "", "vec4", "prism_texcoord_0"),
        ("gl_TexCoord1", "", "vec4", "prism_texcoord_1"),
        ("gl_TexCoord2", "", "vec4", "prism_texcoord_2"),
        ("gl_TexCoord3", "", "vec4", "prism_texcoord_3"),
    ] {
        // Every candidate takes its location whether or not it is used, so
        // the two stages of a program agree.
        let location = legacy_locations.next();
        if own_compat.contains(key) || interface.compat.contains(key) {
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
            if !legacy.is_empty() {
                replacements.insert(legacy.into(), name.into());
            }
        }
    }
    if interface.host.fields.get("modelViewMatrix") == Some(&UniformType::Mat4)
        && interface.host.fields.get("projectionMatrix") == Some(&UniformType::Mat4)
    {
        replacements.insert(
            "gl_ModelViewProjectionMatrix".into(),
            "(projectionMatrix * modelViewMatrix)".into(),
        );
    }
    for (legacy, name) in [
        ("gl_ModelViewMatrixInverse", "modelViewMatrixInverse"),
        ("gl_ProjectionMatrixInverse", "projectionMatrixInverse"),
    ] {
        if interface.host.fields.get(name) == Some(&UniformType::Mat4) {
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
            format!(
                "vec4 {LEGACY_VERTEX} {{ return {} + vec4({CHUNK_OFFSET}, 0.0); }}\n",
                attribute_name("position")
            )
        } else {
            format!(
                "vec4 {LEGACY_VERTEX} {{ return {}; }}\n",
                attribute_name("position")
            )
        }
    });
    if stage == ShaderStage::Vertex {
        for (legacy, name) in [
            ("gl_Vertex", "position"),
            ("gl_Normal", "normal"),
            ("gl_Color", "color"),
            ("gl_MultiTexCoord0", "texcoord0"),
            ("gl_MultiTexCoord1", "lightcoord"),
            ("gl_MultiTexCoord2", "lightcoord"),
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
                    attribute_name(name)
                };
                replacements.insert(legacy.into(), expression);
            }
        }
        // The core-profile names Iris gives the same attributes. A pack built
        // for every version reads them in programs older versions never ran.
        for (core, legacy, swizzle) in [
            ("vaPosition", "gl_Vertex", "xyz"),
            ("vaNormal", "gl_Normal", "xyz"),
            ("vaColor", "gl_Color", "rgba"),
            ("vaUV0", "gl_MultiTexCoord0", "xy"),
        ] {
            if !interface.attributes.contains_key(core)
                && let Some(expression) = replacements.get(legacy).cloned()
            {
                replacements.insert(core.into(), format!("({expression}.{swizzle})"));
            }
        }
        if interface.attributes.contains_key("lightcoord") {
            for (legacy, expression) in &interface.legacy {
                // An attribute's replacement needs the attribute.
                if legacy.starts_with("gl_") || interface.attributes.contains_key(legacy) {
                    replacements.insert(legacy.clone(), format!("({expression})"));
                }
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
    let mut fragment_outputs = 0usize;
    let mut narrow_outputs = String::new();
    let mut ignored_outputs = BTreeSet::new();
    let mut flat_varyings = BTreeSet::new();
    let mut body = String::new();
    let mut i = 0;
    let mut braces = 0i32;
    let mut parens = 0i32;
    let mut local_array_lengths = Vec::<BTreeMap<&str, &str>>::new();
    while i < words.len() {
        if braces == 0
            && parens == 0
            && let Some(declaration) = global_declaration(&words, i)?
        {
            let Declaration {
                qualifier,
                flat,
                location: declared_location,
                ty,
                ref names,
                end,
            } = declaration;
            for &(name, array) in names {
                let undeclared = || {
                    Error::new(
                        "convert",
                        format!("undeclared host/interface requirement {qualifier} {ty} {name}"),
                    )
                };
                if qualifier == "out" && stage == ShaderStage::Fragment {
                    // Without a layout qualifier the outputs take the draw
                    // buffers in declaration order.
                    let location = declared_location.unwrap_or(fragment_outputs);
                    fragment_outputs += 1;
                    let target = targets
                        .get(location)
                        .map(|target| match target.scalar_type() {
                            prism_ir::ScalarType::Uint => "uvec4",
                            prism_ir::ScalarType::Sint => "ivec4",
                            _ => "vec4",
                        });
                    if array {
                        return Err(undeclared());
                    }
                    if target.is_some() && !explicit_outputs.insert(location) {
                        return Err(Error::new(
                            "convert",
                            "duplicate explicit fragment output location",
                        ));
                    }
                    match target {
                        Some(target) if target == ty => {
                            replacements.insert(name.into(), format!("prism_output_{location}"));
                        }
                        // A narrower output keeps its own global; the wrapper
                        // widens it into the attachment.
                        Some("vec4") if matches!(ty, "float" | "vec2" | "vec3") => {
                            glsl.push_str(&format!("{ty} {name};\n"));
                            let fill = match ty {
                                "float" => "0.0, 0.0, 1.0",
                                "vec2" => "0.0, 1.0",
                                _ => "1.0",
                            };
                            narrow_outputs.push_str(&format!(
                                "prism_output_{location} = vec4({name}, {fill});\n"
                            ));
                        }
                        Some(_) => return Err(undeclared()),
                        // No draw buffer: GL discards what is written here.
                        None => glsl.push_str(&format!("{ty} {name};\n")),
                    }
                    continue;
                }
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
                    _ => interface.varyings.get(name).map(|f| f.ty.glsl()),
                };
                // `mat2x2` and `mat2` are one type.
                let ty = match ty {
                    "mat2x2" => "mat2",
                    "mat3x3" => "mat3",
                    "mat4x4" => "mat4",
                    ty => ty,
                };
                if expected != Some(ty) || array {
                    return Err(undeclared());
                }
                if flat {
                    flat_varyings.insert(name);
                }
            }
            i = end;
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
        if word == "gl_TexCoord" {
            let unit = match words.get(i + 1..i + 4) {
                Some(["[", unit, "]"]) => unit.parse::<u8>().ok().filter(|&unit| unit < 4),
                _ => None,
            }
            .ok_or_else(|| Error::new("convert", "gl_TexCoord requires a constant unit in 0..4"))?;
            body.push_str(&format!("prism_texcoord_{unit} "));
            i += 4;
            continue;
        }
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
            "texture2DGrad" | "texture2DGradARB" => "textureGrad",
            "texture2DProj" => "textureProj",
            "texture2DLodARB" => "textureLod",
            "texture2DProjLod" => "textureProjLod",
            "texture2DOffset" => "textureOffset",
            "texture2DLodOffset" => "textureLodOffset",
            "texelFetch2D" => "texelFetch",
            "texelFetch2DOffset" => "texelFetchOffset",
            "textureSize2D" => "textureSize",
            // WGSL has neither; the overloads are added below.
            "isnan" if words.get(i + 1) == Some(&"(") => "prism_isnan",
            "isinf" if words.get(i + 1) == Some(&"(") => "prism_isinf",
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
            if matches!(
                field.ty,
                UniformType::IVec2 | UniformType::IVec3 | UniformType::IVec4
            ) || attribute && (field.ty == UniformType::Int || width > 1)
            {
                return Err(Error::new("convert", "unsupported stage interface type"));
            }
            let interpolation = if !attribute
                && (field.ty == UniformType::Int
                    || flat_varyings.contains(name.as_str())
                    || interface.flat.contains(name))
            {
                "flat "
            } else {
                ""
            };
            let ty = field.ty.glsl();
            if width == 1 {
                let name = if attribute {
                    attribute_name(name)
                } else {
                    name.clone()
                };
                glsl.push_str(&format!(
                    "layout(location={}) {interpolation}{qualifier} {ty} {name};\n",
                    field.location
                ));
            } else {
                glsl.push_str(&format!("{ty} {name};\n"));
                let mut columns = Vec::new();
                for (column, location) in (field.location..end).enumerate() {
                    let component = format!("prism_matrix_column_{location}");
                    let rows = field.ty.matrix().map_or(width, |(_, rows)| rows);
                    glsl.push_str(&format!("layout(location={location}) {interpolation}{qualifier} vec{rows} {component};\n"));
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
        glsl.push_str(&narrow_outputs);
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
    // GLSL built-ins the frontend lacks, as overloads beside its own:
    // `modf`, and the scalar forms of the geometric functions.
    let mut builtins = String::new();
    if words.contains(&"modf") {
        for ty in ["float", "vec2", "vec3", "vec4"] {
            builtins.push_str(&format!(
                "{ty} modf({ty} x, out {ty} whole) {{ whole = trunc(x); return x - whole; }}\n"
            ));
        }
    }
    for (name, definition) in [
        ("dot", "float dot(float a, float b) { return a * b; }\n"),
        ("length", "float length(float a) { return abs(a); }\n"),
        (
            "distance",
            "float distance(float a, float b) { return abs(a - b); }\n",
        ),
        (
            "normalize",
            "float normalize(float a) { return sign(a); }\n",
        ),
    ] {
        if words.contains(&name) {
            builtins.push_str(definition);
        }
    }
    // GLSL converts the int; the frontend finds two candidates instead.
    if words.contains(&"uint") {
        for name in ["min", "max"] {
            if words.contains(&name) {
                builtins.push_str(&format!(
                    "uint {name}(uint a, int b) {{ return {name}(a, uint(b)); }}\nuint {name}(int a, uint b) {{ return {name}(uint(a), b); }}\n"
                ));
            }
        }
    }
    for (name, test) in [("isnan", ">"), ("isinf", "==")] {
        if words.contains(&name) {
            builtins.push_str(&format!(
                "bool prism_{name}(float x) {{ return (floatBitsToUint(x) & 0x7fffffffu) {test} 0x7f800000u; }}\n"
            ));
            for (n, parts) in [
                (2, "x.x, x.y"),
                (3, "x.x, x.y, x.z"),
                (4, "x.x, x.y, x.z, x.w"),
            ] {
                let calls: Vec<_> = parts
                    .split(", ")
                    .map(|part| format!("prism_{name}({part})"))
                    .collect();
                builtins.push_str(&format!(
                    "bvec{n} prism_{name}(vec{n} x) {{ return bvec{n}({}); }}\n",
                    calls.join(", ")
                ));
            }
        }
    }
    if stage == ShaderStage::Vertex {
        builtins.push_str(&interface.prelude);
    }
    glsl.insert_str("#version 450\n".len(), &builtins);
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
                derive: None,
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
                    derive: None,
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
                    derive: None,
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
        let main = &converted[converted
            .find("void prism_pack_main")
            .expect("converted entry")..];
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
                derive: None,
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
