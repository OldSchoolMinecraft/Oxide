//! Local ZIP inspection. No archive contents are extracted to the filesystem.
//! Supports a restricted final-v1 export and explicit multi-pass manifest import.
mod constants;
pub use constants::*;
mod directives;
mod samplers;
pub use directives::*;
mod configuration;
pub use configuration::*;
mod planning;
pub use planning::*;
mod resources;
pub use resources::*;
mod uniforms;
pub use uniforms::*;
mod portable;
pub use portable::*;
mod tonemap;
use prism_core::{Error, Result};
use prism_parser::{TokenKind, lex};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const MAX_SOURCE: usize = 2 * 1024 * 1024;
const MAX_EXPANDED: usize = 8 * 1024 * 1024;
/// Text resources indexed relative to the ZIP's unique `shaders/` directory.
pub struct Shaderpack {
    sources: BTreeMap<String, String>,
}
impl Shaderpack {
    /// The text of one file under `shaders/`, as loaded.
    pub fn file(&self, path: &str) -> Option<&str> {
        self.sources.get(path).map(String::as_str)
    }
    /// Adds host-supplied sources, such as the programs a loader runs when
    /// a pack ships none. A pack file of the same path wins.
    pub fn with_defaults(mut self, sources: BTreeMap<String, String>) -> Self {
        for (path, source) in sources {
            self.sources.entry(path).or_insert(source);
        }
        self
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut zip =
            zip::ZipArchive::new(std::fs::File::open(path)?).map_err(|e| Error::new("pack", e))?;
        if zip.len() > 8192 {
            return Err(Error::new("pack", "too many ZIP entries"));
        }
        let mut roots = BTreeSet::new();
        for name in zip.file_names() {
            let name = name.map_err(|e| Error::new("pack", e))?;
            if let Some((prefix, _)) = shader_path(&name) {
                roots.insert(prefix.to_owned());
            }
        }
        if roots.len() != 1 {
            return Err(Error::new("pack", "expected exactly one shaders/ root"));
        }
        let mut sources = BTreeMap::new();
        let mut bytes = 0;
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).map_err(|e| Error::new("pack", e))?;
            if file.is_dir() {
                continue;
            }
            let name = file.name().map_err(|e| Error::new("pack", e))?.into_owned();
            let Some((_, relative)) = shader_path(&name) else {
                continue;
            };
            let relative = normalize("", relative)?;
            // Programs, properties and the usual include suffixes must be
            // text. Any other file is kept only if it turns out to be text:
            // packs include `.h`, `.inc`, `.frag` and suffixless files too.
            let source_file = [
                "glsl",
                "fsh",
                "vsh",
                "csh",
                "gsh",
                "tcs",
                "tes",
                "properties",
            ]
            .iter()
            .any(|ext| relative.ends_with(&format!(".{ext}")));
            if file.size() > MAX_SOURCE as u64 {
                if source_file {
                    return Err(Error::new("pack", "source exceeds 2 MiB"));
                }
                continue;
            }
            let mut raw = Vec::new();
            file.by_ref()
                .take(MAX_SOURCE as u64 + 1)
                .read_to_end(&mut raw)?;
            let source = match String::from_utf8(raw) {
                Ok(source) => source,
                // Some packs carry Latin-1 comments in their sources.
                Err(error) if source_file => {
                    error.into_bytes().into_iter().map(char::from).collect()
                }
                Err(_) => continue,
            };
            // GLSL is ASCII. Other characters occur in comments, in text a
            // driver never sees, and in language files; none carries meaning.
            let source: String = source
                .chars()
                .map(|c| if c.is_ascii() { c } else { '?' })
                .collect();
            bytes += source.len();
            if source.len() > MAX_SOURCE || bytes > 64 * 1024 * 1024 {
                return Err(Error::new("pack", "ZIP text budget exceeded"));
            }
            if sources
                .insert(relative, source.trim_start_matches('\u{feff}').to_owned())
                .is_some()
            {
                return Err(Error::new("pack", "duplicate shader path"));
            }
        }
        Ok(Self { sources })
    }
    /// All text filenames, including library sources; no implicit program activation.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.sources.keys().map(String::as_str)
    }
    pub fn final_fragments(&self) -> impl Iterator<Item = &str> {
        self.files().filter(|p| {
            *p == "final.fsh"
                || p.ends_with("/final.fsh") && p.split('/').count() == 2 && p.starts_with("world")
        })
    }
    pub fn expand(&self, program: &str) -> Result<Expanded> {
        self.expand_with_defines(program, &BTreeMap::new())
    }
    pub fn expand_with_defines(
        &self,
        program: &str,
        defines: &BTreeMap<String, String>,
    ) -> Result<Expanded> {
        let mut expanded = Expanded {
            source: String::new(),
            dependencies: BTreeSet::new(),
            locations: Vec::new(),
        };
        self.expand_file(
            &normalize("", program)?,
            &mut Vec::new(),
            &mut expanded,
            defines,
            &mut prism_parser::IncludeState::default(),
        )?;
        Ok(expanded)
    }
    fn expand_file(
        &self,
        path: &str,
        stack: &mut Vec<String>,
        out: &mut Expanded,
        defines: &BTreeMap<String, String>,
        state: &mut prism_parser::IncludeState,
    ) -> Result<()> {
        if stack.len() >= 32 || stack.iter().any(|p| p == path) {
            return Err(Error::new(
                "include",
                format!("cycle or depth limit at {path}"),
            ));
        }
        let source = self
            .sources
            .get(path)
            .ok_or_else(|| Error::new("include", format!("missing {path}")))?;
        stack.push(path.into());
        out.dependencies.insert(path.into());
        // Tooling lexer removes comments, so commented-out directives never load files.
        let directives: BTreeMap<_, _> = lex(source)?
            .into_iter()
            .filter(|t| t.kind == TokenKind::Directive)
            .map(|t| (t.span.start, t.span.end))
            .collect();
        let mut offset = 0;
        for (line_index, line) in source.split_inclusive('\n').enumerate() {
            let first = offset + line.len() - line.trim_start_matches([' ', '\t', '\r']).len();
            let directive = directives
                .get(&first)
                .map(|end| source[first + 1..*end].trim());
            if let Some(rest) = directive
                .and_then(|s| s.strip_prefix("include"))
                .filter(|s| s.starts_with(char::is_whitespace))
            {
                if !state.active(&out.source, defines)? {
                    out.source.push('\n');
                    out.locations.push((path.into(), line_index + 1));
                    offset += line.len();
                    continue;
                }
                let rest = rest.trim();
                let end = rest
                    .strip_prefix('"')
                    .and_then(|s| s.find('"').map(|i| i + 1))
                    .ok_or_else(|| Error::new("include", "expected a quoted path"))?;
                let name = &rest[1..end];
                let tail = rest[end + 1..].trim();
                if !tail.is_empty() && !tail.starts_with("//") {
                    return Err(Error::new("include", "unsupported include suffix"));
                }
                let parent = path.rsplit_once('/').map_or("", |(p, _)| p);
                let include = normalize(parent, name)?;
                self.expand_file(&include, stack, out, defines, state)?;
            } else {
                out.locations.push((path.into(), line_index + 1));
                out.source.push_str(line);
                if !line.ends_with('\n') {
                    out.source.push('\n');
                }
            }
            if out.source.len() > MAX_EXPANDED {
                return Err(Error::new("include", "expanded source exceeds 8 MiB"));
            }
            offset += line.len();
        }
        stack.pop();
        Ok(())
    }
    /// Expand includes and evaluate macros without performing compatibility rewrites.
    pub fn preprocess(&self, program: &str, defines: &BTreeMap<String, String>) -> Result<String> {
        preprocess(&self.expand_with_defines(program, defines)?.source, defines)
    }
    /// Restricted fullscreen preview, retaining a single draw-buffer routing alias.
    /// Mipmap requirements are explicit; history, MRT and non-viewport data fail.
    pub fn convert_preview_fragment(
        &self,
        program: &str,
        defines: &BTreeMap<String, String>,
    ) -> Result<(ConvertedFinal, Option<String>, bool)> {
        let expanded = self.expand_with_defines(program, defines)?;
        let source = preprocess(&expanded.source, defines)?;
        let (glsl, scene_texture, output) = if program.rsplit('/').next() == Some("final.fsh") {
            let (glsl, scene_texture) = convert(&source)?;
            (glsl, scene_texture, None)
        } else {
            let routing = resolve_draw_buffers(&expanded, defines)?
                .ok_or_else(|| Error::new("preview", "missing draw-buffer directive"))?;
            if routing.targets.len() != 1 {
                return Err(Error::new(
                    "preview",
                    "multiple draw buffers require MRT support",
                ));
            }
            let output = format!("colortex{}", routing.targets[0]);
            let tokens = lex(&source)?;
            let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
            let mut rewritten = String::new();
            let mut i = 0;
            while i < words.len() {
                if words[i] == "gl_FragData" {
                    if words.get(i + 1..i + 4) != Some(&["[", "0", "]"][..]) {
                        return Err(Error::new("preview", "multiple/dynamic fragment output"));
                    }
                    rewritten.push_str("gl_FragColor ");
                    i += 4;
                } else {
                    rewritten.push_str(words[i]);
                    rewritten.push(' ');
                    i += 1;
                }
            }
            let (glsl, scene_texture) = convert(&rewritten)?;
            (glsl, scene_texture, Some(output))
        };
        let mipmaps = if let Some(texture) = &scene_texture {
            let name = format!("{texture}MipmapEnabled");
            let constants = constants::resolve_constants(&expanded, defines, true)?;
            match constants
                .iter()
                .rev()
                .find(|constant| constants::canonical_name(&constant.name) == name)
            {
                Some(constant) => match constant.value {
                    Some(ConstantValue::Bool(value)) => value,
                    _ => return Err(Error::new("preview", format!("unresolved boolean {name}"))),
                },
                None => glsl.contains("textureLod") || glsl.contains("textureGrad"),
            }
        } else {
            false
        };
        Ok((
            ConvertedFinal {
                glsl,
                scene_texture,
                dependencies: expanded.dependencies,
            },
            output,
            mipmaps,
        ))
    }
    pub fn convert_final(
        &self,
        program: &str,
        defines: &BTreeMap<String, String>,
    ) -> Result<ConvertedFinal> {
        if program != "final.fsh" && !program.ends_with("/final.fsh") {
            return Err(Error::new(
                "convert",
                "only final.fsh is supported by this adapter",
            ));
        }
        let expanded = self.expand_with_defines(program, defines)?;
        let source = preprocess(&expanded.source, defines)?;
        let (glsl, scene_texture) = convert(&source)?;
        Ok(ConvertedFinal {
            glsl,
            scene_texture,
            dependencies: expanded.dependencies,
        })
    }
}
fn shader_path(name: &str) -> Option<(&str, &str)> {
    if let Some(relative) = name.strip_prefix("shaders/") {
        return Some(("", relative));
    }
    name.split_once("/shaders/")
}
fn normalize(parent: &str, name: &str) -> Result<String> {
    if name.contains(['\\', ':', '\0']) || name.starts_with("//") {
        return Err(Error::new("pack", "non-portable path"));
    }
    let mut parts: Vec<_> = if name.starts_with('/') {
        Vec::new()
    } else {
        parent.split('/').filter(|p| !p.is_empty()).collect()
    };
    for p in name.trim_start_matches('/').split('/') {
        match p {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(Error::new("pack", "path escapes shaders root"));
                }
            }
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err(Error::new("pack", "empty source path"));
    }
    Ok(parts.join("/"))
}
#[derive(Debug)]
pub struct Expanded {
    /// Original path and one-based line for each expanded source line.
    pub locations: Vec<(String, usize)>,
    pub source: String,
    pub dependencies: BTreeSet<String>,
}
#[derive(Debug)]
pub struct ConvertedFinal {
    pub glsl: String,
    /// Host scene alias; preceding shaderpack passes are not replayed.
    pub scene_texture: Option<String>,
    pub dependencies: BTreeSet<String>,
}

fn color_alias(name: &str) -> Option<String> {
    if let Some(index) = constants::COLOR_ALIASES
        .iter()
        .position(|alias| *alias == name)
    {
        return Some(format!("colortex{index}"));
    }
    let index = name.strip_prefix("colortex")?.parse::<u8>().ok()?;
    (index <= 15 && name == format!("colortex{index}")).then(|| name.to_owned())
}

fn preprocess(source: &str, defines: &BTreeMap<String, String>) -> Result<String> {
    Ok(preprocess_tokens(source, defines, false)?.0)
}
fn preprocess_inspection(
    source: &str,
    defines: &BTreeMap<String, String>,
) -> Result<(String, BTreeSet<String>)> {
    preprocess_tokens(source, defines, true)
}
fn preprocess_tokens(
    source: &str,
    defines: &BTreeMap<String, String>,
    inspection: bool,
) -> Result<(String, BTreeSet<String>)> {
    let mut extensions = BTreeSet::new();
    let pp = shader_preprocessor(source, defines)?;
    let mut result = String::new();
    for token in pp {
        let token = token.map_err(|e| Error::new("preprocess", format!("{e:?}")))?;
        use pp_rs::token::TokenValue as V;
        let word = if let V::Extension(extension) = token.value {
            if inspection {
                extensions.insert(format!("{extension:?}"));
            }
            // What packs enable (texture LOD, integer and bit operations,
            // explicit locations) is core in the dialect they are converted
            // to. Anything else fails when the converted source compiles.
            continue;
        } else {
            let Some(word) = shader_word(token.value)? else {
                continue;
            };
            word
        };
        result.push_str(&word);
        result.push(' ');
        if result.len() > MAX_EXPANDED {
            return Err(Error::new("preprocess", "token output budget exceeded"));
        }
    }
    Ok((result, extensions))
}
fn shader_preprocessor<'a>(
    source: &'a str,
    defines: &BTreeMap<String, String>,
) -> Result<pp_rs::pp::Preprocessor<'a>> {
    let mut pp = pp_rs::pp::Preprocessor::new(source);
    // Evaluate the original dialect's version guards before emitting GLSL 450.
    if !defines.contains_key("__VERSION__") {
        pp.add_define("__VERSION__", prism_parser::glsl_version(source)?)
            .map_err(|e| Error::new("preprocess", format!("{e:?}")))?;
    }
    for (name, value) in defines {
        pp.add_define(name, value)
            .map_err(|e| Error::new("preprocess", format!("{e:?}")))?;
    }
    Ok(pp)
}
fn shader_word(value: pp_rs::token::TokenValue) -> Result<Option<String>> {
    use pp_rs::token::TokenValue as V;
    Ok(Some(match value {
        V::Ident(s) => s,
        V::Integer(n) if n.width <= 32 => {
            format!("{}{}", n.value, if n.signed { "" } else { "u" })
        }
        V::Float(f) if f.width <= 32 => format!("{:?}", f.value),
        V::Punct(p) => punct(p).into(),
        V::Version(_) | V::Pragma(_) | V::Extension(_) => return Ok(None),
        _ => return Err(Error::new("convert", "unsupported numeric width")),
    }))
}
fn punct(p: pp_rs::token::Punct) -> &'static str {
    use pp_rs::token::Punct::*;
    match p {
        AddAssign => "+=",
        SubAssign => "-=",
        MulAssign => "*=",
        DivAssign => "/=",
        ModAssign => "%=",
        LeftShiftAssign => "<<=",
        RightShiftAssign => ">>=",
        AndAssign => "&=",
        XorAssign => "^=",
        OrAssign => "|=",
        Increment => "++",
        Decrement => "--",
        LogicalAnd => "&&",
        LogicalOr => "||",
        LogicalXor => "^^",
        LessEqual => "<=",
        GreaterEqual => ">=",
        EqualEqual => "==",
        NotEqual => "!=",
        LeftShift => "<<",
        RightShift => ">>",
        LeftBrace => "{",
        RightBrace => "}",
        LeftParen => "(",
        RightParen => ")",
        LeftBracket => "[",
        RightBracket => "]",
        LeftAngle => "<",
        RightAngle => ">",
        Semicolon => ";",
        Comma => ",",
        Colon => ":",
        Dot => ".",
        Equal => "=",
        Bang => "!",
        Minus => "-",
        Tilde => "~",
        Plus => "+",
        Star => "*",
        Slash => "/",
        Percent => "%",
        Pipe => "|",
        Caret => "^",
        Ampersand => "&",
        Question => "?",
    }
}

fn convert(source: &str) -> Result<(String, Option<String>)> {
    let tokens = lex(source)?;
    let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
    let mut uses = BTreeMap::new();
    for (token, word) in tokens.iter().zip(&words) {
        if token.kind == TokenKind::Identifier {
            *uses.entry(*word).or_insert(0u32) += 1;
        }
    }
    let mut replacements = BTreeMap::<String, String>::new();
    let mut scene = None;
    let mut output = None;
    let mut uv = None;
    let mut body = Vec::new();
    let mut depth = 0i32;
    let mut parens = 0i32;
    let mut i = 0;
    while i < words.len() {
        let start = i;
        let mut declaration = i;
        if depth == 0 && parens == 0 && words[i] == "layout" {
            while declaration < words.len() && words[declaration] != ")" {
                declaration += 1;
            }
            declaration += 1;
        }
        if depth == 0
            && parens == 0
            && declaration < words.len()
            && matches!(words[declaration], "uniform" | "in" | "out" | "varying")
        {
            let qualifier = words[declaration];
            i = declaration + 1;
            let ty = *words
                .get(i)
                .ok_or_else(|| Error::new("convert", "incomplete declaration"))?;
            i += 1;
            let mut names = Vec::new();
            while i < words.len() && words[i] != ";" {
                if words[i] != "," {
                    names.push(words[i]);
                }
                i += 1;
            }
            if i == words.len()
                || names.is_empty()
                || names
                    .iter()
                    .any(|n| !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            {
                return Err(Error::new(
                    "convert",
                    "arrays/blocks/initializers require explicit porting",
                ));
            }
            i += 1;
            for name in names {
                if qualifier == "uniform" {
                    // Compatibility packs often declare resources for inactive
                    // features. Only referenced uniforms are host requirements.
                    if uses.get(name) == Some(&1) {
                        continue;
                    }
                    if ty == "sampler2D"
                        && let Some(alias) = color_alias(name)
                    {
                        if scene.as_ref().is_some_and(|texture| texture != &alias) {
                            return Err(Error::new(
                                "convert",
                                "multiple scene textures require upstream passes",
                            ));
                        }
                        scene = Some(alias);
                        replacements
                            .insert(name.into(), "sampler2D(prism_scene, prism_sampler)".into());
                    } else {
                        let value = match (ty, name) {
                            ("float", "viewWidth") => "prism_view.x",
                            ("float", "viewHeight") => "prism_view.y",
                            ("float", "aspectRatio") => "prism_view.z",
                            ("vec2", "viewSize") => "prism_view.xy",
                            ("vec2", "pixelSize") => "(vec2(1.0) / prism_view.xy)",
                            _ => {
                                return Err(Error::new(
                                    "convert",
                                    format!("unsupported host uniform {ty} {name}"),
                                ));
                            }
                        };
                        replacements.insert(name.into(), value.into());
                    }
                } else if qualifier == "out" {
                    if !matches!(ty, "vec3" | "vec4")
                        || output.replace((ty.to_owned(), name.to_owned())).is_some()
                    {
                        return Err(Error::new(
                            "convert",
                            "only one vec3/vec4 color output is supported",
                        ));
                    }
                    body.push(format!("{ty} {name};"));
                } else {
                    if ty != "vec2" || uv.is_some() {
                        return Err(Error::new(
                            "convert",
                            format!(
                                "unsupported final input {ty} {name}; previous {uv:?}; expected one vec2 varying"
                            ),
                        ));
                    }
                    uv = Some(name.to_owned());
                    body.push(format!("layout(location=0) in vec2 {name};"));
                }
            }
            continue;
        }
        i = start;
        match words[i] {
            "{" => depth += 1,
            "}" => depth -= 1,
            "(" => parens += 1,
            ")" => parens -= 1,
            _ => {}
        }
        body.push(words[i].to_owned());
        i += 1;
    }
    let mut glsl = String::from(
        "#version 450\nlayout(set=0,binding=0) uniform texture2D prism_scene;\nlayout(set=0,binding=1) uniform sampler prism_sampler;\nlayout(set=0,binding=2,std140) uniform PrismViewport { vec4 prism_view; };\nlayout(location=0) out vec4 prism_color;\n",
    );
    for word in body {
        let replacement = match word.as_str() {
            "main" => "prism_pack_main",
            "gl_FragColor" => {
                if output.is_some() {
                    return Err(Error::new(
                        "convert",
                        "mixed legacy and explicit color outputs",
                    ));
                }
                "prism_color"
            }
            "texture2D" => "texture",
            "texture2DLod" => "textureLod",
            "texture2DGrad" => "textureGrad",
            "gl_FragDepth" => {
                return Err(Error::new(
                    "convert",
                    "depth outputs are unsupported in final-pass v1",
                ));
            }
            "gl_FragData" => {
                return Err(Error::new(
                    "convert",
                    "draw-buffer arrays require explicit porting",
                ));
            }
            _ => replacements
                .get(&word)
                .map_or(word.as_str(), String::as_str),
        };
        glsl.push_str(replacement);
        glsl.push(' ');
    }
    glsl.push_str("\nvoid main() { prism_color=vec4(0,0,0,1); prism_pack_main(); ");
    if let Some((ty, name)) = output {
        glsl.push_str(&format!(
            "prism_color = {};",
            if ty == "vec3" {
                format!("vec4({name},1.0)")
            } else {
                name
            }
        ));
    }
    glsl.push_str("prism_color.a=1.0; }\n");
    Ok((samplers::lower(&glsl)?, scene))
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_core::ShaderStage;
    use prism_parser::{ParseOptions, Source};
    fn pack(entries: &[(&str, &str)]) -> Shaderpack {
        Shaderpack {
            sources: entries
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }
    #[test]
    fn converts_legacy_final_with_macros_and_root_includes() -> Result<()> {
        let pack = pack(&[
            (
                "world0/final.fsh",
                "#version 120\n#define FRAGMENT\n\n#include \"/lib/final.glsl\"",
            ),
            (
                "lib/final.glsl",
                "#ifdef FRAGMENT\nuniform sampler2D colortex1;\nuniform float viewWidth, viewHeight;\nvarying vec2 texcoord;\nvoid helper(inout vec3 c, in vec2 uv) { c += vec3(1.0 / viewWidth); }\nvoid main(){ vec3 c=texture2D(colortex1,texcoord).rgb; helper(c,texcoord);gl_FragColor.rgb=c; }\n#endif",
            ),
        ]);
        let converted = pack.convert_final("world0/final.fsh", &BTreeMap::new())?;
        assert_eq!(converted.scene_texture.as_deref(), Some("colortex1"));
        assert_eq!(converted.dependencies.len(), 2);
        assert_eq!(converted.glsl.matches("void prism_pack_main").count(), 1);
        assert!(!converted.glsl.contains("texture2D ("));
        let module = prism_compiler::compile(
            Source::inline(converted.glsl),
            ShaderStage::Fragment,
            &ParseOptions::default(),
        )?;
        assert!(
            module
                .resources()
                .iter()
                .all(|r| r.binding.group == 0 && r.binding.binding <= 2)
        );
        Ok(())
    }
    #[test]
    fn rejects_unsupported_resources_and_multiple_outputs() {
        for (body, value) in [
            (
                "uniform sampler2D colortex0,colortex1;",
                "texture2D(colortex0,vec2(0)) + texture2D(colortex1,vec2(0))",
            ),
            ("uniform float rainStrength;", "vec4(rainStrength)"),
            (
                "layout(location=0) out vec3 a; layout(location=1) out vec3 b;",
                "vec4(1.0)",
            ),
        ] {
            let source = format!("#version 130\n{body}\nvoid main(){{gl_FragColor={value};}}");
            assert!(
                pack(&[("final.fsh", &source)])
                    .convert_final("final.fsh", &BTreeMap::new())
                    .is_err(),
                "{body}"
            );
        }
    }
    #[test]
    fn conditional_code_is_preprocessed_before_conversion() -> Result<()> {
        let pack = pack(&[(
            "final.fsh",
            "#version 130\n#if __VERSION__ != 130\n#error wrong_original_version\n#endif\n#if TEST\nuniform float rainStrength;\n#endif\nvoid main(){\n#if TEST\ngl_FragColor=vec4(rainStrength);\n#else\ngl_FragColor=vec4(0.5);\n#endif\n}",
        )]);
        assert!(
            pack.convert_final("final.fsh", &BTreeMap::from([("TEST".into(), "1".into())]))
                .is_err()
        );
        let converted =
            pack.convert_final("final.fsh", &BTreeMap::from([("TEST".into(), "0".into())]))?;
        prism_compiler::compile(
            Source::inline(converted.glsl),
            ShaderStage::Fragment,
            &ParseOptions::default(),
        )?;
        Ok(())
    }
    #[test]
    fn final_preview_retains_explicit_lod_mipmap_requirement() -> Result<()> {
        let pack = pack(&[(
            "final.fsh",
            "uniform sampler2D colortex0;varying vec2 uv;void main(){gl_FragColor=texture2DLod(colortex0,uv,2.0);}",
        )]);
        let (converted, output, mipmaps) =
            pack.convert_preview_fragment("final.fsh", &BTreeMap::new())?;
        assert!(mipmaps);
        assert!(output.is_none());
        prism_compiler::compile(
            Source::inline(converted.glsl),
            ShaderStage::Fragment,
            &ParseOptions::default(),
        )?;
        Ok(())
    }

    #[test]
    fn final_ignores_an_unused_resource_but_rejects_when_a_variant_uses_it() -> Result<()> {
        let pack = pack(&[(
            "world-1/final.fsh",
            concat!(
                "#version 120\nuniform sampler2D gcolor, shadowtex0;varying vec2 uv;\n",
                "void main(){gl_FragColor=texture2D(gcolor,uv);\n",
                "#if VOXELS\ngl_FragColor += texture2D(shadowtex0,uv);\n#endif\n}",
            ),
        )]);
        let converted = pack.convert_final("world-1/final.fsh", &BTreeMap::new())?;
        assert_eq!(converted.scene_texture.as_deref(), Some("colortex0"));
        assert!(
            pack.convert_final(
                "world-1/final.fsh",
                &BTreeMap::from([("VOXELS".into(), "1".into())])
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn preview_applies_the_active_mipmap_directive_for_the_bound_legacy_alias() -> Result<()> {
        let pack = pack(&[(
            "final.fsh",
            "uniform sampler2D gcolor;varying vec2 uv;\n\
             #define MIPMAP(enabled) const bool gcolorMipmapEnabled=enabled;\n\
             #if USE_MIPS\nMIPMAP(true)\n#else\nMIPMAP(false)\n#endif\n\
             const bool colortex1MipmapEnabled=true;\n\
             void main(){gl_FragColor=texture2DLod(gcolor,uv,2.0);}",
        )]);
        for (value, expected) in [("1", true), ("0", false)] {
            let environment = BTreeMap::from([("USE_MIPS".into(), value.into())]);
            let (converted, _, mipmaps) =
                pack.convert_preview_fragment("final.fsh", &environment)?;
            assert_eq!(converted.scene_texture.as_deref(), Some("colortex0"));
            assert_eq!(mipmaps, expected);
        }
        Ok(())
    }
    #[test]
    fn include_cycles_and_escape_are_rejected() {
        let cyclic = pack(&[
            ("final.fsh", "#include \"/lib/a\""),
            ("lib/a", "#include \"../final.fsh\""),
        ]);
        assert!(
            cyclic
                .expand("final.fsh")
                .unwrap_err()
                .message
                .contains("cycle")
        );
        assert!(normalize("world0", "../../escape").is_err());
        assert_eq!(normalize("world0", "/lib/a").unwrap(), "lib/a");
    }
    #[test]
    fn zip_with_nested_root_is_loaded_without_extracting() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pack.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path)?);
        writer
            .start_file(
                "fixture/shaders/final.fsh",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        std::io::Write::write_all(
            &mut writer,
            b"#version 120\nvoid main(){gl_FragColor=vec4(1.0);}",
        )?;
        writer.finish().unwrap();
        let pack = Shaderpack::open(path)?;
        assert_eq!(pack.final_fragments().collect::<Vec<_>>(), ["final.fsh"]);
        assert!(!dir.path().join("fixture").exists());
        Ok(())
    }
}
