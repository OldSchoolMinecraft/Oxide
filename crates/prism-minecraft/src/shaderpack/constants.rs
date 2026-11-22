//! Active scalar loader constants. This resolves declarations, not GPU resources.
use super::{
    DirectiveCandidate, Expanded, MAX_EXPANDED, Shaderpack, shader_preprocessor, shader_word,
};
use prism_core::{Error, Result};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum ConstantValue {
    Bool(bool),
    Int(i32),
    Float(f32),
    Vec2([f32; 2]),
    Vec4([f32; 4]),
    IVec3([i32; 3]),
    /// Format names are loader symbols, not GLSL integer values.
    Format(String),
}
#[derive(Clone, Debug)]
pub struct LoaderConstant {
    pub name: String,
    pub kind: String,
    /// Legacy block-comment spelling, when this declaration came from one.
    pub legacy_key: Option<String>,
    /// Macro-expanded expression, retained even if it needs further evaluation.
    pub expression: String,
    pub value: Option<ConstantValue>,
    pub origin: DirectiveCandidate,
}
/// Select the fragment declarations that can contribute to pack-wide settings.
pub fn fragment_pack_constants(constants: &[LoaderConstant]) -> BTreeMap<String, &LoaderConstant> {
    let mut settings = BTreeMap::new();
    for constant in constants {
        let name = canonical_name(&constant.name);
        if !matches!(name.as_ref(), "workGroups" | "workGroupsRender")
            && !name.ends_with("MipmapEnabled")
        {
            // The legacy comments are collected before constant declarations.
            settings.insert(name.into_owned(), constant);
        }
    }
    settings
}

impl Shaderpack {
    pub fn loader_constants(
        &self,
        program: &str,
        environment: &BTreeMap<String, String>,
    ) -> Result<Vec<LoaderConstant>> {
        resolve_constants(
            &self.expand_with_defines(program, environment)?,
            environment,
            program.ends_with(".fsh"),
        )
    }
}
fn loader_name(name: &str) -> bool {
    if let Some(index) = name.strip_prefix("colortex") {
        return buffer_suffix(index, 15).is_some_and(|(_, suffix)| {
            matches!(suffix, "Format" | "Clear" | "ClearColor" | "MipmapEnabled")
        });
    }
    if let Some(index) = name.strip_prefix("shadowcolor") {
        return buffer_suffix(index, 7).is_some_and(|(_, suffix)| {
            matches!(
                suffix,
                "Format" | "Clear" | "ClearColor" | "Mipmap" | "Nearest"
            )
        });
    }
    matches!(
        name,
        "shadowMapResolution"
            | "shadowDistance"
            | "shadowDistanceRenderMul"
            | "entityShadowDistanceMul"
            | "shadowMapFov"
            | "shadowIntervalSize"
            | "shadowNearPlane"
            | "shadowFarPlane"
            | "voxelDistance"
            | "generateShadowMipmap"
            | "generateShadowColorMipmap"
            | "workGroups"
            | "workGroupsRender"
            | "shadowMapBias"
            | "shadowHardwareFiltering"
            | "shadowHardwareFiltering0"
            | "shadowHardwareFiltering1"
            | "shadowtex0Mipmap"
            | "shadowtex1Mipmap"
            | "shadowtex0Nearest"
            | "shadowtex1Nearest"
            | "noiseTextureResolution"
            | "wetnessHalflife"
            | "drynessHalflife"
            | "eyeBrightnessHalflife"
            | "centerDepthHalflife"
            | "sunPathRotation"
            | "ambientOcclusionLevel"
            | "superSamplingLevel"
    )
}
fn buffer_suffix(text: &str, max: u8) -> Option<(u8, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let index: u8 = text[..digits].parse().ok()?;
    (index <= max).then_some((index, &text[digits..]))
}
pub(super) const COLOR_ALIASES: [&str; 8] = [
    "gcolor",
    "gdepth",
    "gnormal",
    "composite",
    "gaux1",
    "gaux2",
    "gaux3",
    "gaux4",
];

pub(super) fn canonical_name(name: &str) -> std::borrow::Cow<'_, str> {
    for (index, alias) in COLOR_ALIASES.into_iter().enumerate() {
        if let Some(suffix @ ("Format" | "Clear" | "ClearColor" | "MipmapEnabled")) =
            name.strip_prefix(alias)
        {
            return format!("colortex{index}{suffix}").into();
        }
    }
    if let Some((index, suffix)) = name
        .strip_prefix("shadowColor")
        .and_then(|text| buffer_suffix(text, 7))
    {
        return format!(
            "shadowcolor{index}{}",
            if suffix == "MinMagNearest" {
                "Nearest"
            } else {
                suffix
            }
        )
        .into();
    }
    match name {
        "shadowtexMipmap" => "shadowtex0Mipmap",
        "shadowtexNearest" | "shadow0MinMagNearest" => "shadowtex0Nearest",
        "shadow1MinMagNearest" => "shadowtex1Nearest",
        _ => name,
    }
    .into()
}

fn as_float(value: &ConstantValue) -> Option<f32> {
    match value {
        ConstantValue::Int(v) => Some(*v as f32),
        ConstantValue::Float(v) => Some(*v),
        _ => None,
    }
}
fn call(name: &str, args: &[ConstantValue]) -> Option<ConstantValue> {
    use ConstantValue::*;
    if let ("ivec3", [Int(a), Int(b), Int(c)]) = (name, args) {
        return Some(IVec3([*a, *b, *c]));
    }
    if let ("ivec3", [Int(a)]) = (name, args) {
        return Some(IVec3([*a; 3]));
    }
    match (name, args) {
        ("abs", [Int(a)]) => return a.checked_abs().map(Int),
        ("int", [Int(a)]) => return Some(Int(*a)),
        ("min", [Int(a), Int(b)]) => return Some(Int(*a.min(b))),
        ("max", [Int(a), Int(b)]) => return Some(Int(*a.max(b))),
        ("clamp", [Int(value), Int(lo), Int(hi)]) if lo <= hi => {
            return Some(Int((*value).clamp(*lo, *hi)));
        }
        _ => (),
    }
    let floats: Vec<_> = args.iter().map(as_float).collect::<Option<_>>()?;
    let float = match (name, floats.as_slice()) {
        ("vec2", [a, b]) => return Some(Vec2([*a, *b])),
        ("vec2", [a]) => return Some(Vec2([*a; 2])),
        ("vec4", [a, b, c, d]) => return Some(Vec4([*a, *b, *c, *d])),
        ("vec4", [a]) => return Some(Vec4([*a; 4])),
        ("float", [a]) => *a,
        ("int", [a]) if (-2147483648.0..2147483648.0).contains(a) => return Some(Int(*a as i32)),
        ("abs", [a]) => a.abs(),
        ("floor", [a]) => a.floor(),
        ("ceil", [a]) => a.ceil(),
        ("fract", [a]) => *a - a.floor(),
        ("sqrt", [a]) => a.sqrt(),
        ("exp2", [a]) => a.exp2(),
        ("log2", [a]) => a.log2(),
        ("pow", [a, b]) => a.powf(*b),
        ("min", [a, b]) => a.min(*b),
        ("max", [a, b]) => a.max(*b),
        ("clamp", [value, lo, hi]) if lo <= hi => value.clamp(*lo, *hi),
        _ => return None,
    };
    float.is_finite().then_some(Float(float))
}
fn literal(kind: &str, name: &str, words: &[&str]) -> Option<ConstantValue> {
    if !(words.len() == 1 || words.len() == 2 && matches!(words[0], "+" | "-")) {
        return None;
    }
    let expression = words.join("");
    match kind {
        "bool" => match expression.as_str() {
            "true" => Some(ConstantValue::Bool(true)),
            "false" => Some(ConstantValue::Bool(false)),
            _ => None,
        },
        "int" if name.ends_with("Format") && crate::host::identifier(&expression) => {
            Some(ConstantValue::Format(expression))
        }
        "int" => expression.parse().ok().map(ConstantValue::Int),
        "float" => expression
            .trim_end_matches(['f', 'F'])
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .map(ConstantValue::Float),
        _ => None,
    }
}
// Constant arithmetic and a bounded set of constructors/functions are separate from
// the much larger, frame-dependent custom-uniform expression language.
fn arithmetic(words: &[&str], values: &BTreeMap<String, ConstantValue>) -> Option<ConstantValue> {
    struct Expression<'a> {
        words: &'a [&'a str],
        cursor: usize,
        values: &'a BTreeMap<String, ConstantValue>,
    }
    impl Expression<'_> {
        fn expression(&mut self, minimum: u8, depth: usize) -> Option<ConstantValue> {
            if depth > 32 {
                return None;
            }
            let word = *self.words.get(self.cursor)?;
            self.cursor += 1;
            let mut left = match word {
                "(" => {
                    let value = self.expression(0, depth + 1)?;
                    if self.words.get(self.cursor) != Some(&")") {
                        return None;
                    }
                    self.cursor += 1;
                    value
                }
                "+" => self.expression(7, depth + 1)?,
                "-" => match self.expression(7, depth + 1)? {
                    ConstantValue::Int(v) => ConstantValue::Int(v.checked_neg()?),
                    ConstantValue::Float(v) => ConstantValue::Float(-v),
                    _ => return None,
                },
                _ if self.words.get(self.cursor) == Some(&"(") => {
                    self.cursor += 1;
                    let mut args = Vec::new();
                    loop {
                        args.push(self.expression(0, depth + 1)?);
                        let separator = *self.words.get(self.cursor)?;
                        self.cursor += 1;
                        match separator {
                            ")" => break,
                            "," if args.len() < 4 => (),
                            _ => return None,
                        }
                    }
                    call(word, &args)?
                }
                "true" | "false" => ConstantValue::Bool(word == "true"),
                _ => self.values.get(word).cloned().or_else(|| {
                    if word.contains(['.', 'e', 'E']) {
                        literal("float", "", &[word])
                    } else {
                        literal("int", "", &[word])
                    }
                })?,
            };
            while let Some(&operator) = self.words.get(self.cursor) {
                let precedence = match operator {
                    "|" => 1,
                    "^" => 2,
                    "&" => 3,
                    "<<" | ">>" => 4,
                    "+" | "-" => 5,
                    "*" | "/" | "%" => 6,
                    _ => break,
                };
                if precedence < minimum {
                    break;
                }
                self.cursor += 1;
                let right = self.expression(precedence + 1, depth + 1)?;
                left = match (left, right) {
                    (ConstantValue::Int(a), ConstantValue::Int(b)) => {
                        ConstantValue::Int(match operator {
                            "+" => a.checked_add(b)?,
                            "-" => a.checked_sub(b)?,
                            "*" => a.checked_mul(b)?,
                            "/" => a.checked_div(b)?,
                            "%" => a.checked_rem(b)?,
                            "<<" => a.checked_shl(b.try_into().ok()?)?,
                            ">>" => a.checked_shr(b.try_into().ok()?)?,
                            "&" => a & b,
                            "^" => a ^ b,
                            "|" => a | b,
                            _ => return None,
                        })
                    }
                    (a, b) => {
                        let (a, b) = (as_float(&a)?, as_float(&b)?);
                        let result = match operator {
                            "+" => a + b,
                            "-" => a - b,
                            "*" => a * b,
                            "/" if b != 0. => a / b,
                            _ => return None,
                        };
                        if !result.is_finite() {
                            return None;
                        }
                        ConstantValue::Float(result)
                    }
                };
            }
            Some(left)
        }
    }
    if words.len() > 256 {
        return None;
    }
    let mut parser = Expression {
        words,
        cursor: 0,
        values,
    };
    let value = parser.expression(0, 0)?;
    (parser.cursor == words.len()).then_some(value)
}
fn legacy_setting(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "SHADOWRES" => ("shadowMapResolution", "int"),
        "SHADOWFOV" => ("shadowMapFov", "float"),
        "SHADOWHPL" => ("shadowDistance", "float"),
        "WETNESSHL" => ("wetnessHalflife", "float"),
        "DRYNESSHL" => ("drynessHalflife", "float"),
        "GAUX4FORMAT" => ("colortex7Format", "int"),
        _ => return None,
    })
}

fn legacy_constants(
    expanded: &Expanded,
    environment: &BTreeMap<String, String>,
) -> Result<Vec<LoaderConstant>> {
    let comments =
        super::directives::active_loader_comments(expanded, environment, true, |text| {
            text.split_once(':')
                .is_some_and(|(key, _)| legacy_setting(key).is_some())
        })?;
    let mut by_name = BTreeMap::new();
    for origin in comments {
        let (key, expression) = origin
            .text
            .split_once(':')
            .expect("recognized legacy directive");
        let (name, kind) = legacy_setting(key).expect("recognized legacy directive");
        let expression = expression.trim();
        let value = match key {
            "GAUX4FORMAT" => matches!(expression, "RGBA32F" | "RGB32F" | "RGB16")
                .then(|| ConstantValue::Format(expression.into())),
            _ => literal(kind, name, &[expression]),
        };
        by_name.insert(
            name,
            LoaderConstant {
                name: name.into(),
                kind: kind.into(),
                legacy_key: Some(key.into()),
                expression: expression.into(),
                value,
                origin,
            },
        );
    }
    Ok(by_name.into_values().collect())
}

pub(super) fn resolve_constants(
    expanded: &Expanded,
    environment: &BTreeMap<String, String>,
    fragment: bool,
) -> Result<Vec<LoaderConstant>> {
    // The loader also consumes /* const ...; */ declarations. Expose only these
    // comments to an inspection preprocessing pass; shader compilation is unchanged.
    // Removing delimiters preserves bytes/newlines and therefore source locations.
    let mut source = expanded.source.clone().into_bytes();
    let mut i = 0;
    while i + 1 < source.len() {
        if source[i..].starts_with(b"//") {
            i = source[i..]
                .iter()
                .position(|b| *b == b'\n')
                .map_or(source.len(), |n| i + n);
        } else if source[i..].starts_with(b"/*") {
            let start = i;
            let end = expanded.source[i + 2..]
                .find("*/")
                .ok_or_else(|| Error::new("pack-constant", "unterminated comment"))?
                + i
                + 2;
            let text = expanded.source[i + 2..end].trim();
            let declaration = if text.starts_with("const") {
                prism_parser::lex(text).ok()
            } else {
                None
            };
            if declaration.as_ref().is_some_and(|tokens| {
                tokens.len() >= 3
                    && &text[tokens[0].span.clone()] == "const"
                    && loader_name(&canonical_name(&text[tokens[2].span.clone()]))
            }) {
                source[start..start + 2].fill(b' ');
                source[end..end + 2].fill(b' ');
            }
            i = end + 2;
        } else {
            i += 1;
        }
    }
    let source = String::from_utf8(source).expect("only ASCII comment delimiters changed");
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
    let mut tokens = Vec::new();
    let mut bytes = 0;
    for token in shader_preprocessor(&source, environment)? {
        let token = token.map_err(|e| Error::new("preprocess", format!("{e:?}")))?;
        if let Some(word) = shader_word(token.value)? {
            bytes += word.len() + 1;
            if bytes > MAX_EXPANDED {
                return Err(Error::new("pack-constant", "token output budget exceeded"));
            }
            tokens.push((word, token.location.start as usize));
        }
    }
    let words: Vec<_> = tokens.iter().map(|(word, _)| word.as_str()).collect();
    let mut constants = if fragment {
        legacy_constants(expanded, environment)?
    } else {
        Vec::new()
    };
    let mut values = BTreeMap::new();
    let mut declarations = BTreeMap::new();
    let mut braces = 0i32;
    let mut parens = 0i32;
    for (i, word) in words.iter().enumerate() {
        match *word {
            "{" => braces += 1,
            "}" => braces -= 1,
            "(" => parens += 1,
            ")" => parens -= 1,
            _ => (),
        }
        if braces != 0 || parens != 0 || *word != "const" {
            continue;
        }
        let rest = &words[i..];
        if rest.len() < 5 || rest[3] != "=" {
            continue;
        }
        let canonical = canonical_name(rest[2]);
        if !loader_name(&canonical) {
            continue;
        }
        let position = starts.partition_point(|&offset| offset <= tokens[i].1) - 1;
        let (path, line) = expanded
            .locations
            .get(position)
            .cloned()
            .ok_or_else(|| Error::new("pack-constant", "missing constant source location"))?;
        let origin = DirectiveCandidate {
            path,
            line,
            text: format!("const {} {}", rest[1], rest[2]),
        };
        let invalid = || {
            Error::new(
                "pack-constant",
                format!("{}:{}: invalid loader constant", origin.path, origin.line),
            )
        };
        let end = rest[4..]
            .iter()
            .position(|w| matches!(*w, ";" | "{" | "}" | "const"))
            .map(|end| end + 4)
            .filter(|&end| end > 4 && rest[end] == ";")
            .ok_or_else(invalid)?;
        let value = literal(rest[1], rest[2], &rest[4..end]).or_else(|| {
            match (rest[1], arithmetic(&rest[4..end], &values)?) {
                ("float", ConstantValue::Int(v)) => Some(ConstantValue::Float(v as f32)),
                ("float", v @ ConstantValue::Float(_))
                | ("int", v @ ConstantValue::Int(_))
                | ("bool", v @ ConstantValue::Bool(_))
                | ("vec2", v @ ConstantValue::Vec2(_))
                | ("ivec3", v @ ConstantValue::IVec3(_))
                | ("vec4", v @ ConstantValue::Vec4(_)) => Some(v),
                _ => None,
            }
        });
        let expression = rest[4..end].join(" ");
        let name = rest[2];
        if let Some(&index) = declarations.get(canonical.as_ref()) {
            let previous: &LoaderConstant = &constants[index];
            if previous.kind != rest[1]
                || match (&previous.value, &value) {
                    (Some(a), Some(b)) => a != b,
                    (None, None) => previous.expression != expression,
                    _ => true,
                }
            {
                return Err(Error::new(
                    "pack-constant",
                    format!(
                        "{}:{}: conflicting {name} declaration (previous {}:{})",
                        origin.path, origin.line, previous.origin.path, previous.origin.line
                    ),
                ));
            }
        } else {
            declarations.insert(canonical.into_owned(), constants.len());
        }
        if let Some(value) = &value {
            values.insert(name.to_owned(), value.clone());
        }
        constants.push(LoaderConstant {
            name: rest[2].into(),
            kind: rest[1].into(),
            legacy_key: None,
            expression,
            value,
            origin,
        });
    }
    Ok(constants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_fragment_directives_follow_conditions_and_keep_their_origins() -> Result<()> {
        let mut sources = BTreeMap::from([
            (
                "final.fsh".into(),
                concat!(
                    "/* SHADOWRES:512 */\n",
                    "#if 0\n/* SHADOWRES:BAD */\n#endif\n",
                    "#include \"/lib/settings.glsl\"\n",
                    "// DRYNESSHL:1\n",
                    "/* SHADOWFOV:90.0 */\n",
                    "/* SHADOWHPL:120.0 */\n",
                    "/* DRYNESSHL:200.0 */\n",
                    "/* GAUX4FORMAT:RGB16 */\n",
                    "const int shadowMapResolution = 2048;\n",
                )
                .into(),
            ),
            (
                "lib/settings.glsl".into(),
                "/* WETNESSHL:600.0 */\n/* SHADOWRES:1024 */\n".into(),
            ),
        ]);
        sources.insert("final.vsh".into(), "/* SHADOWRES:8192 */\n".into());
        let pack = Shaderpack { sources };
        let constants = pack.loader_constants("final.fsh", &BTreeMap::new())?;
        assert_eq!(constants.len(), 7);
        let legacy = constants
            .iter()
            .find(|c| c.legacy_key.as_deref() == Some("SHADOWRES"))
            .unwrap();
        assert_eq!(legacy.value, Some(ConstantValue::Int(1024)));
        assert_eq!(legacy.origin.path, "lib/settings.glsl");
        assert_eq!(legacy.origin.line, 2);
        assert_eq!(
            constants.last().unwrap().value,
            Some(ConstantValue::Int(2048))
        );
        assert_eq!(
            constants[0].value,
            Some(ConstantValue::Format("RGB16".into()))
        );
        assert!(
            pack.loader_constants("final.vsh", &BTreeMap::new())?
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn macro_generated_vectors_and_equivalent_aliases_keep_origins() -> Result<()> {
        let mut pack = Shaderpack {
            sources: [
                (
                    "setup.csh".into(),
                    concat!(
                        "#include \"/lib/settings.glsl\"\n",
                        "DECLARE(ivec3, workGroups, ivec3(8, 4, 2))\n",
                        "DECLARE(vec2, workGroupsRender, vec2(0.5))\n",
                        "const vec4 colortex0ClearColor = vec4(1.0, 0.5, 0.0, 1.0);\n",
                        "void unused(const int shadowMapResolution) {}\n",
                    )
                    .into(),
                ),
                (
                    "lib/settings.glsl".into(),
                    concat!(
                        "#define DECLARE(type, name, expr) const type name = expr;\n",
                        "/* const vec4 gcolorClearColor = vec4(1, clamp(2.0, 0.0, .5), 0, 1); */\n",
                        "const bool shadowtexMipmap = true;\n",
                        "const bool shadowtex0Mipmap = shadowtexMipmap;\n",
                    )
                    .into(),
                ),
            ]
            .into(),
        };
        let constants = pack.loader_constants("setup.csh", &BTreeMap::new())?;
        assert_eq!(constants.len(), 6);
        assert_eq!(
            constants[0].value,
            Some(ConstantValue::Vec4([1.0, 0.5, 0.0, 1.0]))
        );
        assert_eq!(constants[3].value, Some(ConstantValue::IVec3([8, 4, 2])));
        assert_eq!(constants[4].value, Some(ConstantValue::Vec2([0.5; 2])));
        assert_eq!(constants[3].origin.path, "lib/settings.glsl");
        assert_eq!(constants[3].origin.line, 1);
        pack.sources
            .get_mut("setup.csh")
            .unwrap()
            .push_str("const bool shadowtex0Mipmap = false;\n");
        let error = pack
            .loader_constants("setup.csh", &BTreeMap::new())
            .unwrap_err();
        assert!(
            error
                .message
                .contains("setup.csh:6: conflicting shadowtex0Mipmap")
        );
        assert!(error.message.contains("lib/settings.glsl:3"));
        Ok(())
    }

    #[test]
    fn active_constants_resolve_macros_comments_and_include_locations() -> Result<()> {
        let pack = Shaderpack { sources: [
            ("final.fsh".into(), "#version 120\n#define SIZE 1024\n#include \"/lib/settings.glsl\"\n#if 0\nconst int shadowMapResolution = 3;\n#endif\nvoid main(){const float shadowDistance=7.;}\n".into()),
            ("lib/settings.glsl".into(), "/* const int colortex0Format=RGBA16F; */\nconst int shadowMapResolution = SIZE;\nconst float shadowDistance = -96.0;\nconst bool colortex0MipmapEnabled = true;\nconst float drynessHalflife = 2. * unknownValue;\n".into()),
        ].into() };
        let constants = pack.loader_constants("final.fsh", &BTreeMap::new())?;
        assert_eq!(constants.len(), 5);
        assert_eq!(
            constants[0].value,
            Some(ConstantValue::Format("RGBA16F".into()))
        );
        assert_eq!(constants[1].value, Some(ConstantValue::Int(1024)));
        assert_eq!(constants[1].origin.path, "lib/settings.glsl");
        assert_eq!(constants[1].origin.line, 2);
        assert_eq!(constants[2].value, Some(ConstantValue::Float(-96.)));
        assert_eq!(constants[3].value, Some(ConstantValue::Bool(true)));
        assert_eq!(constants[4].value, None);
        assert_eq!(constants[4].expression, "2.0 * unknownValue");
        Ok(())
    }
    #[test]
    fn arithmetic_uses_declared_loader_values_and_checks_invalid_operations() -> Result<()> {
        let pack = Shaderpack { sources: [("final.fsh".into(), "const float shadowDistance = 160.0;\nconst float shadowMapBias = 1.0 - 25.6 / shadowDistance;\nconst int shadowMapResolution = (512 + 512) * 2;\n".into())].into() };
        let constants = pack.loader_constants("final.fsh", &BTreeMap::new())?;
        let Some(ConstantValue::Float(bias)) = constants[1].value else {
            panic!("unresolved bias");
        };
        assert!((bias - 0.84).abs() < 0.00001);
        assert_eq!(constants[2].value, Some(ConstantValue::Int(2048)));
        assert_eq!(
            arithmetic(&["1", "<<", "6", "+", "4", "|", "2"], &BTreeMap::new()),
            Some(ConstantValue::Int(1026))
        );
        assert_eq!(
            arithmetic(&["fract", "(", "-", "1.25", ")"], &BTreeMap::new()),
            Some(ConstantValue::Float(0.75))
        );
        for words in [
            vec!["1", "/", "0"],
            vec!["1", "<<", "32"],
            vec!["sqrt", "(", "-", "1.0", ")"],
            vec!["1.0", "/", "0.0"],
            vec!["2147483647", "+", "1"],
            vec!["2", "2"],
            vec!["unknown"],
        ] {
            assert_eq!(arithmetic(&words, &BTreeMap::new()), None);
        }
        Ok(())
    }
    #[test]
    fn inactive_braces_do_not_hide_active_globals_and_literals_are_not_concatenated() -> Result<()>
    {
        let pack = Shaderpack { sources: [("final.fsh".into(), "#if 0\n{\n#endif\nconst float shadowDistance = 64.;\nvoid main(){const float shadowDistance=7.;}\n".into())].into() };
        let constants = pack.loader_constants("final.fsh", &BTreeMap::new())?;
        assert_eq!(constants.len(), 1);
        assert_eq!(constants[0].value, Some(ConstantValue::Float(64.)));
        assert_eq!(literal("int", "shadowMapResolution", &["1", "2"]), None);
        assert_eq!(literal("float", "shadowDistance", &["1", ".", "0"]), None);
        Ok(())
    }
    #[test]
    fn inactive_comments_and_ordinary_mentions_are_not_settings() -> Result<()> {
        let pack = Shaderpack { sources: [("final.fsh".into(), "#if 0\n{\n/* const int colortex0Format = BAD; */\n#endif\n// const float shadowDistance = 5.;\n/* documentation: const int shadowMapResolution = 10; */\nconst float localValue = 3.;\n".into())].into() };
        assert!(
            pack.loader_constants("final.fsh", &BTreeMap::new())?
                .is_empty()
        );
        Ok(())
    }
}
