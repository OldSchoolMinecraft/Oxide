//! Lower scalar combined sampler function parameters to separate opaque values.
//! Runs after interface/resource lowering; ambiguous overloads fail explicitly.
use prism_core::{Error, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
type Pair = (String, String);
/// Prefix of the sampler half of a `sampler2DShadow` parameter.
const SHADOW_ARGUMENT: &str = "prism_arg_shadow_";
type Signatures = BTreeMap<(String, usize), Vec<bool>>;
pub(super) struct ReadSampler {
    pub texture: String,
    pub sampler: String,
    pub comparison: bool,
    pub mips: BTreeMap<u32, String>,
}

#[derive(Clone, Copy)]
struct Calls<'a> {
    globals: &'a BTreeMap<&'a str, ReadSampler>,
    signatures: &'a Signatures,
    scope: &'a BTreeMap<String, Pair>,
    vertex: bool,
}

struct Function {
    open: usize,
    close: usize,
    params: Vec<Range<usize>>,
    samplers: BTreeMap<String, Pair>,
    body: Option<Range<usize>>,
}
fn unsupported() -> Error {
    Error::new(
        "convert",
        "sampler parameters require scalar, named, read-only sampler2D values and unambiguous overloads",
    )
}
fn close(words: &[&str], start: usize, left: &str, right: &str) -> Result<usize> {
    let mut depth = 0;
    for (i, word) in words.iter().enumerate().skip(start) {
        if *word == left {
            depth += 1;
        }
        if *word == right {
            depth -= 1;
            if depth == 0 {
                return Ok(i);
            }
        }
    }
    Err(unsupported())
}
fn arguments(words: &[&str], open: usize, end: usize) -> Vec<Range<usize>> {
    if end == open + 1 || words.get(open + 1..end) == Some(&["void"][..]) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = open + 1;
    let mut depth = 0;
    for (i, word) in words.iter().enumerate().take(end).skip(open + 1) {
        match *word {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "," if depth == 0 => {
                out.push(start..i);
                start = i + 1;
            }
            _ => (),
        }
    }
    out.push(start..end);
    out
}
fn bare<'a>(words: &[&'a str]) -> Result<Option<&'a str>> {
    let mut words = words;
    for _ in 0..64 {
        if words.first() != Some(&"(") || close(words, 0, "(", ")")? + 1 != words.len() {
            break;
        }
        words = &words[1..words.len() - 1];
    }
    Ok((words.len() == 1).then(|| words[0]))
}
fn shadow_lod_error() -> Error {
    Error::new(
        "convert",
        "explicit shadow LOD requires a named depth sampler and literal whole-number mip level (0..31)",
    )
}

fn shadow_lod<'a>(words: &[&'a str], args: &[Range<usize>]) -> Result<(&'a str, u32)> {
    let [sampler, _, level] = args else {
        return Err(shadow_lod_error());
    };
    let sampler = bare(&words[sampler.clone()])?
        .filter(|name| crate::host::identifier(name))
        .ok_or_else(shadow_lod_error)?;
    let level = bare(&words[level.clone()])?
        .and_then(|literal| literal.trim_end_matches(['f', 'F']).parse::<f64>().ok())
        .filter(|value| (0.0..=31.0).contains(value) && value.fract() == 0.0)
        .ok_or_else(shadow_lod_error)?;
    Ok((sampler, level as u32))
}

fn uses_shadow_lod(
    function: &str,
    words: &[&str],
    args: &[Range<usize>],
    is_shadow: impl Fn(&str) -> bool,
) -> Result<bool> {
    Ok(function == "shadow2DLod"
        || matches!(function, "textureLod" | "texture2DLod")
            && match args.first() {
                Some(sampler) => bare(&words[sampler.clone()])?.is_some_and(is_shadow),
                None => false,
            })
}

pub(super) fn shadow_mips(
    source: &str,
    is_shadow: impl Fn(&str) -> bool,
) -> Result<BTreeSet<(String, u32)>> {
    let tokens = prism_parser::lex(source)?;
    let words: Vec<_> = tokens
        .iter()
        .map(|token| &source[token.span.clone()])
        .collect();
    let mut mips = BTreeSet::new();
    for (i, pair) in words.windows(2).enumerate() {
        if pair[1] != "(" || !matches!(pair[0], "shadow2DLod" | "textureLod" | "texture2DLod") {
            continue;
        }
        let end = close(&words, i + 1, "(", ")")?;
        let args = arguments(&words, i + 1, end);
        if uses_shadow_lod(pair[0], &words, &args, &is_shadow)? {
            let (sampler, level) = shadow_lod(&words, &args)?;
            if level != 0 {
                mips.insert((sampler.to_owned(), level));
            }
        }
    }
    Ok(mips)
}

fn pair(words: &[&str], calls: Calls<'_>) -> Result<Pair> {
    if let Some(name) = bare(words)? {
        if let Some(pair) = calls.scope.get(name) {
            return Ok(pair.clone());
        }
        if let Some(sampler) = calls.globals.get(name) {
            return Ok((sampler.texture.clone(), sampler.sampler.clone()));
        }
    }
    if words.first() == Some(&"sampler2D") && words.get(1) == Some(&"(") {
        let end = close(words, 1, "(", ")")?;
        let args = arguments(words, 1, end);
        if end + 1 == words.len() && args.len() == 2 {
            return Ok((
                words[args[0].clone()].join(" "),
                words[args[1].clone()].join(" "),
            ));
        }
    }
    Err(unsupported())
}
fn rewrite(words: &[&str], calls: Calls<'_>, depth: usize) -> Result<String> {
    if depth > 64 {
        return Err(Error::new("convert", "sampler call nesting exceeds 64"));
    }
    let mut out = String::new();
    let mut i = 0;
    while i < words.len() {
        let name = words[i];
        let user_function = calls
            .signatures
            .keys()
            .any(|(function, _)| function == name);
        let builtin = matches!(
            name,
            "texture"
                | "textureLod"
                | "textureProj"
                | "textureGrad"
                | "textureOffset"
                | "textureLodOffset"
                | "textureGradOffset"
                | "textureProjOffset"
                | "textureProjLod"
                | "textureProjLodOffset"
                | "textureProjGrad"
                | "textureProjGradOffset"
                | "textureGather"
                | "textureGatherOffset"
                | "textureGatherOffsets"
                | "texelFetch"
                | "texelFetchOffset"
                | "textureSize"
                | "textureQueryLod"
                | "textureQueryLevels"
                | "shadow2D"
                | "shadow2DLod"
        );
        if words.get(i + 1) == Some(&"(") && (user_function || builtin) {
            let end = close(words, i + 1, "(", ")")?;
            let args = arguments(words, i + 1, end);
            if !user_function
                && uses_shadow_lod(name, words, &args, |sampler| {
                    calls
                        .globals
                        .get(sampler)
                        .is_some_and(|sampler| sampler.comparison)
                })?
            {
                let (sampler, level) = shadow_lod(words, &args)?;
                let sampler = calls
                    .globals
                    .get(sampler)
                    .filter(|sampler| sampler.comparison)
                    .ok_or_else(shadow_lod_error)?;
                let texture = if level == 0 {
                    &sampler.texture
                } else {
                    sampler.mips.get(&level).ok_or_else(|| {
                        Error::new("convert", "explicit shadow LOD requires a bound mip view")
                    })?
                };
                let coordinate = rewrite(&words[args[1].clone()], calls, depth + 1)?;
                // The requested mip is level zero of its bound view.
                let compare = format!(
                    "textureLod(sampler2DShadow({texture}, {}), {coordinate}, 0.0)",
                    sampler.sampler,
                );
                if name == "shadow2DLod" {
                    out.push_str(&format!("vec4(vec3({compare}), 1.0) "));
                } else {
                    out.push_str(&compare);
                    out.push(' ');
                }
                i = end + 1;
                continue;
            }
            let slots = if user_function {
                Some(
                    calls
                        .signatures
                        .get(&(name.into(), args.len()))
                        .ok_or_else(unsupported)?,
                )
            } else {
                None
            };
            let mut lowered = Vec::new();
            for (index, arg) in args.into_iter().enumerate() {
                let tokens = &words[arg];
                if slots.is_some_and(|slots| slots[index]) {
                    let (texture, sampler) = pair(tokens, calls)?;
                    lowered.push(texture);
                    lowered.push(sampler);
                } else if builtin
                    && !user_function
                    && index == 0
                    && let Some(global) = bare(tokens)?
                        .filter(|name| !calls.scope.contains_key(*name))
                        .and_then(|name| calls.globals.get(name))
                {
                    let ty = if global.comparison {
                        "sampler2DShadow"
                    } else {
                        "sampler2D"
                    };
                    lowered.push(format!("{ty}({}, {})", global.texture, global.sampler));
                } else {
                    lowered.push(rewrite(tokens, calls, depth + 1)?);
                }
            }
            let name = if calls.vertex && !user_function && name == "texture" && lowered.len() == 2
            {
                lowered.push("0.0".into());
                "textureLod"
            } else {
                name
            };
            out.push_str(&format!("{name} ( {} ) ", lowered.join(" , ")));
            i = end + 1;
        } else {
            if let Some((texture, sampler)) = calls.scope.get(name) {
                let ty = if sampler.starts_with(SHADOW_ARGUMENT) {
                    "sampler2DShadow"
                } else {
                    "sampler2D"
                };
                out.push_str(&format!("{ty} ( {texture} , {sampler} ) "));
            } else {
                out.push_str(words[i]);
                out.push(' ');
            }
            i += 1;
        }
    }
    Ok(out)
}
pub(super) fn lower(source: &str) -> Result<String> {
    lower_reads(source, &BTreeMap::new(), false)
}

pub(super) fn lower_reads(
    source: &str,
    globals: &BTreeMap<&str, ReadSampler>,
    vertex: bool,
) -> Result<String> {
    if globals.is_empty() && !source.contains("sampler2D") {
        return Ok(source.into());
    }
    let tokens = prism_parser::lex(source)?;
    let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
    if words.iter().any(|w| w.starts_with("prism_arg_")) {
        return Err(unsupported());
    }
    let mut functions = Vec::new();
    let mut signatures = Signatures::new();
    let mut i = 1;
    let mut braces = 0;
    while i + 1 < words.len() {
        match words[i] {
            "{" => braces += 1,
            "}" => braces -= 1,
            _ => (),
        }
        if braces != 0
            || words[i + 1] != "("
            || tokens[i].kind != prism_parser::TokenKind::Identifier
            || !words[i - 1]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            i += 1;
            continue;
        }
        let open = i + 1;
        let end = close(&words, open, "(", ")")?;
        if !matches!(words.get(end + 1), Some(&"{" | &";")) {
            i += 1;
            continue;
        }
        let params = arguments(&words, i + 1, end);
        let mut samplers = BTreeMap::new();
        let mut slots = Vec::new();
        for param in &params {
            let p = &words[param.clone()];
            let sampler = p.contains(&"sampler2D") || p.contains(&"sampler2DShadow");
            slots.push(sampler);
            if sampler {
                let p = p.strip_prefix(&["const"]).unwrap_or(p);
                let p = p.strip_prefix(&["in"]).unwrap_or(p);
                if p.len() != 2
                    || !matches!(p[0], "sampler2D" | "sampler2DShadow")
                    || !crate::host::identifier(p[1])
                {
                    return Err(unsupported());
                }
                // The name of the sampler half says which kind it is.
                let kind = if p[0] == "sampler2DShadow" {
                    SHADOW_ARGUMENT
                } else {
                    "prism_arg_sampler_"
                };
                if samplers
                    .insert(
                        p[1].into(),
                        (
                            format!("prism_arg_texture_{}", p[1]),
                            format!("{kind}{}", p[1]),
                        ),
                    )
                    .is_some()
                {
                    return Err(unsupported());
                }
            }
        }
        let key = (words[i].into(), params.len());
        if let Some(previous) = signatures.insert(key, slots.clone())
            && previous != slots
        {
            return Err(unsupported());
        }
        let body = if words.get(end + 1) == Some(&"{") {
            Some(end + 2..close(&words, end + 1, "{", "}")?)
        } else {
            None
        };
        i = body.as_ref().map_or(end + 2, |body| body.end + 1);
        functions.push(Function {
            open,
            close: end,
            params,
            samplers,
            body,
        });
    }
    // Leave ordinary function signatures intact, but rewrite calls inside every
    // definition, including main and helpers with no sampler parameters.
    let mut out = String::new();
    let mut cursor = 0;
    for function in functions {
        out.push_str(&words[cursor..=function.open].join(" "));
        out.push(' ');
        let mut params = Vec::new();
        for param in function.params {
            let p = &words[param];
            if p.contains(&"sampler2D") || p.contains(&"sampler2DShadow") {
                let (texture, sampler) = &function.samplers[*p.last().ok_or_else(unsupported)?];
                let ty = if sampler.starts_with(SHADOW_ARGUMENT) {
                    "samplerShadow"
                } else {
                    "sampler"
                };
                params.push(format!("texture2D {texture}, {ty} {sampler}"));
            } else {
                params.push(p.join(" "));
            }
        }
        out.push_str(&params.join(" , "));
        out.push_str(" ) ");
        cursor = function.close + 1;
        if let Some(body) = function.body {
            out.push_str("{ ");
            out.push_str(&rewrite(
                &words[body.clone()],
                Calls {
                    globals,
                    signatures: &signatures,
                    scope: &function.samplers,
                    vertex,
                },
                0,
            )?);
            out.push_str("} ");
            cursor = body.end + 1;
        }
    }
    out.push_str(&words[cursor..].join(" "));
    // The tooling lexer treats version lines as single tokens. Keep their newline.
    Ok(out.replace("#version 450 ", "#version 450\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaderpack::{ProgramInterface, convert_program};
    use prism_core::ShaderStage;
    use prism_parser::{ParseOptions, Source};
    fn compile(body: &str) -> Result<()> {
        let source = format!("uniform sampler2D colortex0;{body}");
        let converted = convert_program(
            &source,
            ShaderStage::Fragment,
            &ProgramInterface::default(),
            &[("colortex0".into(), "scene".into())].into(),
            1,
        )?;
        prism_compiler::compile(
            Source::inline(converted),
            ShaderStage::Fragment,
            &ParseOptions::default(),
        )?;
        Ok(())
    }
    #[test]
    fn shadow_mips_reject_dynamic_or_fractional_levels() {
        for level in ["frameTime", "2.5", "-1", "32"] {
            assert!(
                shadow_mips(&format!("shadow2DLod(s, vec3(0.5), {level});"), |_| true).is_err()
            );
        }
    }

    #[test]
    fn nested_forwarded_samplers_prototypes_and_multiple_parameters_compile() -> Result<()> {
        compile(
            "vec4 sampleAt(sampler2D t,vec2 uv);\nvec4 forwardSample(in sampler2D other,vec2 p){return sampleAt(other,p);}\nvec4 sampleAt(sampler2D t,vec2 uv){return texture2D(t,uv);}\nvec4 both(sampler2D a,sampler2D b,vec2 uv){return forwardSample(a,uv)+sampleAt(b,uv);}\nvoid main(){gl_FragColor=both(colortex0,colortex0,vec2(0.5))*0.5;}",
        )
    }
    #[test]
    fn sampler_and_ordinary_overloads_with_different_arities_compile() -> Result<()> {
        compile(
            "vec4 readColor(sampler2D t,vec2 uv){return texture2D(t,uv);}\nvec4 readColor(vec2 uv){return readColor(colortex0,uv);}\nvoid main(){gl_FragColor=readColor(vec2(0.5));}",
        )
    }
    #[test]
    fn final_adapter_accepts_sampler_helpers() -> Result<()> {
        let source = "uniform sampler2D colortex0;varying vec2 uv;\nvec3 readColor(sampler2D t,vec2 p){return texture2D(t,p).rgb;}\nvoid main(){gl_FragColor=vec4(readColor(colortex0,uv),1);}";
        let (converted, _) = super::super::convert(source)?;
        prism_compiler::compile(
            Source::inline(converted),
            ShaderStage::Fragment,
            &ParseOptions::default(),
        )?;
        Ok(())
    }
    #[test]
    fn unsupported_sampler_shapes_and_ambiguous_overloads_fail() {
        for body in [
            "vec4 f(inout sampler2D t){return vec4(1);}",
            "vec4 f(sampler2D t[2]){return vec4(1);}",
            "vec4 f(sampler2D t){return vec4(1);}\nvec4 f(vec2 t){return vec4(1);}",
        ] {
            assert!(
                compile(&format!("{body}\nvoid main(){{gl_FragColor=vec4(1);}}")).is_err(),
                "{body}"
            );
        }
    }
}
