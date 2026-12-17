//! Shaderpack settings are source edits, not compiler defines: an option may be
//! a commented boolean define or an OptiFine constant. No engine dependency.
use super::{MAX_EXPANDED, Shaderpack};
use prism_core::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct PackSettings {
    /// Host/version/capability macros, never implicitly advertised by Prism.
    pub environment: BTreeMap<String, String>,
    /// None disables a boolean; Some("") enables it; other values set an option.
    pub options: BTreeMap<String, Option<String>>,
    /// Conflicting source declarations keep their individual shipped values.
    pub stage_local_options: BTreeSet<String>,
    pub disabled_programs: BTreeSet<String>,
}
#[derive(Clone, Debug, Default)]
pub struct PackProperties {
    /// Active properties, with continuations joined and last declaration winning.
    /// Expressions remain expressions; parsing does not provide host values.
    pub values: BTreeMap<String, String>,
    pub(super) directives: String,
    pub(super) condition_offsets: BTreeMap<String, usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowCulling {
    Default,
    Distance,
    Advanced,
    Reversed,
}
impl ShadowCulling {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Distance => "distance",
            Self::Advanced => "advanced",
            Self::Reversed => "reversed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShadowProperties {
    /// None leaves enablement to program and sampler availability.
    pub enabled: Option<bool>,
    pub culling: ShadowCulling,
    pub terrain: bool,
    pub translucent: bool,
    pub entities: bool,
    pub player: bool,
    pub block_entities: bool,
    pub light_block_entities: bool,
}

impl PackProperties {
    pub fn parse(source: &str, macros: &BTreeMap<String, String>) -> Result<Self> {
        let mut prefix = String::new();
        let mut state = prism_parser::IncludeState::default();
        let mut values = BTreeMap::new();
        let mut condition_offsets = BTreeMap::new();
        for line in logical_lines(source)? {
            let line = line.trim();
            if let Some(directive) = line.strip_prefix('#') {
                let directive = directive.split_whitespace().next().unwrap_or("");
                if matches!(
                    directive,
                    "if" | "ifdef"
                        | "ifndef"
                        | "elif"
                        | "else"
                        | "endif"
                        | "define"
                        | "undef"
                        | "error"
                ) {
                    prefix.push_str(line);
                    prefix.push('\n');
                }
            } else if !line.is_empty() && !line.starts_with('!') && state.active(&prefix, macros)? {
                let (key, value) = line.split_once('=').ok_or_else(|| {
                    Error::new("properties", format!("expected key=value: {line}"))
                })?;
                let key = key.trim();
                let condition = key
                    .strip_prefix("program.")
                    .and_then(|key| key.strip_suffix(".enabled"))
                    .map(|program| format!("program.{}.enabled", program.trim_end_matches('.')));
                if let Some(key) = &condition {
                    condition_offsets.insert(key.clone(), prefix.len());
                }
                values.insert(condition.unwrap_or_else(|| key.into()), value.trim().into());
            }
        }
        // Finish the directive stream to diagnose unmatched #if/#endif as well.
        super::preprocess(&prefix, macros)?;
        Ok(Self {
            values,
            directives: prefix,
            condition_offsets,
        })
    }
    pub fn shadow_properties(&self) -> Result<ShadowProperties> {
        let boolean = |key: &str| match self.values.get(key).map(String::as_str) {
            None => Ok(None),
            Some("true" | "1") => Ok(Some(true)),
            Some("false" | "0") => Ok(Some(false)),
            Some(value) => Err(Error::new("properties", format!("invalid {key}={value}"))),
        };
        let culling = match self.values.get("shadow.culling").map(String::as_str) {
            None => ShadowCulling::Default,
            Some("false") => ShadowCulling::Distance,
            Some("true") => ShadowCulling::Advanced,
            Some("reversed") => ShadowCulling::Reversed,
            Some(value) => {
                return Err(Error::new(
                    "properties",
                    format!("invalid shadow.culling={value}"),
                ));
            }
        };
        Ok(ShadowProperties {
            enabled: boolean("shadow.enabled")?,
            culling,
            terrain: boolean("shadowTerrain")?.unwrap_or(true),
            translucent: boolean("shadowTranslucent")?.unwrap_or(true),
            entities: boolean("shadowEntities")?.unwrap_or(true),
            player: boolean("shadowPlayer")?.unwrap_or(false),
            block_entities: boolean("shadowBlockEntities")?.unwrap_or(true),
            light_block_entities: boolean("shadowLightBlockEntities")?.unwrap_or(false),
        })
    }
    pub fn profiles(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values
            .iter()
            .filter_map(|(k, v)| k.strip_prefix("profile.").map(|k| (k, v.as_str())))
    }
    pub fn apply_profile(&self, name: &str, settings: &mut PackSettings) -> Result<()> {
        let mut candidate = settings.clone();
        if let Some(missing) = self.expand_profile(name, &mut candidate)? {
            return Err(Error::new("profile", format!("unknown profile {missing}")));
        }
        *settings = candidate;
        Ok(())
    }

    // Known selections can activate definitions of currently missing parents.
    // Only the resolver may use an incomplete expansion before convergence.
    fn expand_profile(&self, name: &str, settings: &mut PackSettings) -> Result<Option<String>> {
        fn visit(
            props: &PackProperties,
            name: &str,
            settings: &mut PackSettings,
            stack: &mut BTreeSet<String>,
            count: &mut usize,
            missing: &mut Option<String>,
        ) -> Result<()> {
            *count += 1;
            if stack.len() >= 32 || *count > 1024 || !stack.insert(name.into()) {
                return Err(Error::new(
                    "profile",
                    "profile cycle or expansion budget exceeded",
                ));
            }
            let Some(body) = props.values.get(&format!("profile.{name}")) else {
                missing.get_or_insert_with(|| name.into());
                stack.remove(name);
                return Ok(());
            };
            let mut tokens = body.split_whitespace().peekable();
            while let Some(token) = tokens.next() {
                if let Some(parent) = token.strip_prefix("profile.") {
                    visit(props, parent, settings, stack, count, missing)?;
                } else if let Some(program) = token.strip_prefix("!program.") {
                    settings.disabled_programs.insert(program.into());
                } else if let Some(program) = token.strip_prefix("program.") {
                    settings.disabled_programs.remove(program);
                } else {
                    let (key, value) = if let Some(key) = token.strip_prefix('!') {
                        (key, None)
                    } else if let Some((key, value)) = token.split_once(['=', ':']) {
                        (key, Some(value.to_owned()))
                    } else if tokens
                        .peek()
                        .is_some_and(|value| value.parse::<f32>().is_ok_and(f32::is_finite))
                    {
                        (token, tokens.next().map(str::to_owned))
                    } else {
                        (token, Some(String::new()))
                    };
                    if !crate::host::identifier(key) {
                        return Err(Error::new("profile", format!("invalid option {key}")));
                    }
                    settings.options.insert(key.into(), value);
                }
            }
            stack.remove(name);
            Ok(())
        }
        let mut missing = None;
        visit(
            self,
            name,
            settings,
            &mut BTreeSet::new(),
            &mut 0,
            &mut missing,
        )?;
        Ok(missing)
    }
    pub fn enabled(
        &self,
        program: &str,
        settings: &PackSettings,
        macros: &BTreeMap<String, String>,
    ) -> Result<bool> {
        if settings.disabled_programs.contains(program)
            || program
                .rsplit_once('/')
                .is_some_and(|(_, name)| settings.disabled_programs.contains(name))
        {
            return Ok(false);
        }
        let key = format!("program.{program}.enabled");
        let Some(expression) = self.values.get(&key) else {
            return Ok(true);
        };
        if expression.contains(['\n', '\r', '#']) {
            return Err(Error::new("properties", "invalid program condition"));
        }
        let expression = prism_parser::lex(expression)?
            .into_iter()
            .map(|token| {
                match &expression[token.span] {
                    "true" => "1",
                    "false" => "0",
                    value => value,
                }
                .to_owned()
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mut state = prism_parser::IncludeState::default();
        let scope = self
            .condition_offsets
            .get(&key)
            .map_or("", |&offset| &self.directives[..offset]);
        state.active(&format!("{scope}#if {expression}\n"), macros)
    }
}
fn logical_lines(source: &str) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for line in source.lines() {
        let line = line.trim_end();
        let slashes = line.bytes().rev().take_while(|b| *b == b'\\').count();
        if slashes % 2 == 1 {
            current.push_str(&line[..line.len() - 1]);
            current.push(' ');
        } else {
            current.push_str(line);
            lines.push(std::mem::take(&mut current));
        }
        if current.len() > MAX_EXPANDED {
            return Err(Error::new("properties", "continuation budget exceeded"));
        }
    }
    if !current.is_empty() {
        return Err(Error::new("properties", "unfinished continuation"));
    }
    Ok(lines)
}

// Only recognized option declarations are edited. Arbitrary macro substitution
// would also change include guards, buffer aliases and function-like macros.
fn declaration(line: &str) -> Option<(String, Option<String>, Option<&str>)> {
    let mut s = line.trim();
    let commented = s.starts_with("//");
    if commented {
        s = s[2..].trim_start();
    }
    if let Some(rest) = s
        .strip_prefix("#define")
        .filter(|r| r.starts_with(char::is_whitespace))
    {
        let rest = rest.split("//").next()?.trim();
        let mut parts = rest.split_whitespace();
        let name = parts.next()?;
        if !crate::host::identifier(name) {
            return None;
        }
        let value = parts.collect::<Vec<_>>().join(" ");
        if !value.is_empty() && allowed_values(line).is_none() {
            return None;
        }
        Some((
            name.into(),
            if commented { None } else { Some(value) },
            None,
        ))
    } else if !commented && s.starts_with("const ") && allowed_values(line).is_some() {
        let (lhs, rhs) = s.split_once('=')?;
        let mut words = lhs.split_whitespace();
        if words.next()? != "const" {
            return None;
        }
        let kind = words.next()?;
        if !matches!(kind, "int" | "float" | "bool") {
            return None;
        }
        let name = words.next()?;
        if words.next().is_some() || !crate::host::identifier(name) {
            return None;
        }
        Some((
            name.into(),
            Some(rhs.split(';').next()?.trim().into()),
            Some(kind),
        ))
    } else {
        None
    }
}
#[derive(Clone)]
struct OptionSource {
    text: String,
    line_count: usize,
}

fn option_sources(source: &str) -> Result<BTreeMap<usize, OptionSource>> {
    let mut offsets = vec![0];
    offsets.extend(source.match_indices('\n').map(|(i, _)| i + 1));
    let lines: Vec<_> = source.lines().collect();
    let tokens = prism_parser::lex_with_line_comments(source)?;
    let mut declarations = BTreeMap::new();
    for (i, token) in tokens.iter().enumerate() {
        let start = token.span.start;
        use prism_parser::TokenKind;
        let annotation = matches!(token.kind, TokenKind::Directive | TokenKind::LineComment);
        if !annotation && &source[token.span.clone()] != "const" {
            continue;
        }
        let line = offsets.partition_point(|offset| *offset <= start) - 1;
        if !source[offsets[line]..start].trim().is_empty() {
            continue;
        }
        if annotation {
            let physical = &source[token.span.clone()];
            let text = physical.replace("\\\r\n", "").replace("\\\n", "");
            if declaration(&text).is_some() {
                let line_count = physical.bytes().filter(|b| *b == b'\n').count() + 1;
                declarations.insert(line, OptionSource { text, line_count });
            }
            continue;
        }
        let Some(stop) = tokens[i + 1..].iter().take(32).position(|next| {
            matches!(&source[next.span.clone()], ";" | "{" | "}")
                || next.kind == TokenKind::Directive
        }) else {
            continue;
        };
        let stop = i + 1 + stop;
        let semicolon = &tokens[stop];
        if &source[semicolon.span.clone()] != ";" {
            continue;
        }
        let end = offsets.partition_point(|offset| *offset <= semicolon.span.start) - 1;
        let tail = &lines[end][semicolon.span.end - offsets[end]..];
        if !tail.trim_start().starts_with("//") {
            continue;
        }
        let words: Vec<_> = tokens[i..stop]
            .iter()
            .filter(|token| token.kind != TokenKind::LineComment)
            .map(|token| &source[token.span.clone()])
            .collect();
        let declaration_text = match words.as_slice() {
            ["const", kind, name, "=", sign @ ("-" | "+"), number] => {
                format!("const {kind} {name} = {sign}{number}")
            }
            _ => words.join(" "),
        };
        let text = format!("{declaration_text}; {tail}");
        if declaration(&text).is_some() {
            declarations.insert(
                line,
                OptionSource {
                    text,
                    line_count: end - line + 1,
                },
            );
        }
    }
    Ok(declarations)
}

// Value lists belong to the trailing comment, never to GLSL array syntax.
fn allowed_values(line: &str) -> Option<Vec<&str>> {
    let comment = line.split_once("//")?.1;
    let (_, list) = comment.split_once('[')?;
    let (list, _) = list.split_once(']')?;
    Some(list.split_whitespace().collect())
}

fn validate_option(
    line: &str,
    name: &str,
    kind: Option<&str>,
    value: &Option<String>,
) -> Result<()> {
    let (_, default, _) = declaration(line).expect("option declaration");
    let boolean = kind == Some("bool")
        || (kind.is_none() && matches!(default.as_deref(), None | Some("" | "true" | "false")));
    let value = if boolean {
        match value.as_deref() {
            None | Some("false") => "false",
            Some("" | "true") => "true",
            _ => {
                return Err(Error::new(
                    "settings",
                    format!("invalid boolean option {name}"),
                ));
            }
        }
    } else {
        value
            .as_deref()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| Error::new("settings", format!("missing value for option {name}")))?
    };
    let valid_type = match kind {
        Some("int") => {
            let (negative, digits) = value
                .strip_prefix('-')
                .map_or((false, value.trim_start_matches('+')), |v| (true, v));
            let (radix, digits) = if let Some(hex) = digits
                .strip_prefix("0x")
                .or_else(|| digits.strip_prefix("0X"))
            {
                (16, hex)
            } else if digits.len() > 1 && digits.starts_with('0') {
                (8, &digits[1..])
            } else {
                (10, digits)
            };
            (!digits.starts_with(['+', '-']))
                .then(|| i64::from_str_radix(digits, radix).ok())
                .flatten()
                .and_then(|v| i32::try_from(if negative { -v } else { v }).ok())
                .is_some()
        }
        Some("float") => value
            .strip_suffix(['f', 'F'])
            .unwrap_or(value)
            .parse::<f32>()
            .is_ok_and(f32::is_finite),
        _ => true,
    };
    if !valid_type {
        return Err(Error::new(
            "settings",
            format!(
                "invalid {} option {name}: {value}",
                kind.unwrap_or("scalar")
            ),
        ));
    }
    // Packs may omit their shipped default from the menu (Solas does this).
    // It remains a valid selection alongside the advertised alternatives.
    let source_default = match default.as_deref() {
        None => "false",
        Some("") => "true",
        Some(value) => value,
    };
    if let Some(allowed) = allowed_values(line)
        && source_default != value
        && !allowed.contains(&value)
    {
        return Err(Error::new(
            "settings",
            format!(
                "value {value} for {name} is outside [{}]",
                allowed.join(" ")
            ),
        ));
    }
    Ok(())
}

// Keep option probes inside the pack's original conditionals and include graph.
// This uses the same macro engine as shader inspection, with unsupported conditions reported as errors.
const OPTION_MARKER: &str = "prism_option_probe_";
const GENERATED_MARKER: &str = "prism_generated_option_probe_";
const GENERATED_END: &str = "prism_generated_option_probe_end";
fn option_source(line: &str, value: &Option<String>) -> String {
    let (name, default, kind) = declaration(line).expect("option declaration");
    let boolean = match value.as_deref() {
        None | Some("false") => "false",
        _ => "true",
    };
    if let Some(kind) = kind {
        let value = if kind == "bool" {
            boolean
        } else {
            value.as_deref().unwrap_or("")
        };
        let lhs = line.split_once('=').expect("constant declaration").0;
        format!("{lhs}= {value};")
    } else if matches!(default.as_deref(), Some("true" | "false")) {
        format!("#define {name} {boolean}")
    } else {
        match value.as_deref() {
            None | Some("false") => String::new(),
            Some("" | "true") => format!("#define {name}"),
            Some(value) => format!("#define {name} {value}"),
        }
    }
}

// Shader expressions cannot affect preprocessor branch activity. Retain only
// directives and probes so include-prefix replay does not repeatedly expand the
// whole rendering implementation during option discovery.
fn option_directives(source: &str) -> Result<String> {
    let mut out = String::new();
    for token in prism_parser::lex(source)? {
        let text = &source[token.span];
        if token.kind == prism_parser::TokenKind::Directive
            || token.kind == prism_parser::TokenKind::Identifier && text.starts_with(OPTION_MARKER)
        {
            out.push_str(text);
            out.push('\n');
        }
    }
    Ok(out)
}

fn discovery_error_directive(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("#error")
        .is_some_and(|s| s.is_empty() || s.starts_with(char::is_whitespace))
}

// The menu follows the final line of the invocation. Find the opening
// identifier from tokens so nested arguments and line breaks are handled.
fn generated_invocation_start(source: &str, prior: &[prism_parser::Token]) -> Option<usize> {
    let text = |token: &prism_parser::Token| &source[token.span.clone()];
    let mut tokens = prior.iter().rev().take(256).peekable();
    if tokens.peek().is_some_and(|token| text(token) == ";") {
        tokens.next();
    }
    let tail = tokens.next()?;
    if tail.kind == prism_parser::TokenKind::Identifier {
        return Some(tail.span.start);
    }
    if text(tail) != ")" {
        return None;
    }
    let mut depth = 1;
    while let Some(token) = tokens.next() {
        match text(token) {
            ")" => depth += 1,
            "(" => {
                depth -= 1;
                if depth == 0 {
                    let name = tokens.next()?;
                    return (name.kind == prism_parser::TokenKind::Identifier)
                        .then_some(name.span.start);
                }
            }
            _ if matches!(
                token.kind,
                prism_parser::TokenKind::Directive | prism_parser::TokenKind::LineComment
            ) =>
            {
                return None;
            }
            _ => (),
        }
    }
    None
}

type PackOptionSources = BTreeMap<String, BTreeMap<usize, OptionSource>>;

impl Shaderpack {
    fn option_sources(&self) -> Result<PackOptionSources> {
        self.sources
            .iter()
            .filter(|(path, _)| !path.ends_with(".properties"))
            .map(|(path, source)| Ok((path.clone(), option_sources(source)?)))
            .collect()
    }

    // A trailing value menu can annotate a macro invocation that expands to a
    // single scalar declaration. Inspect it with the active includes and macros
    // before using the ordinary option validation and source edit path.
    fn generated_option_sources(
        &self,
        settings: &PackSettings,
        records: &mut PackOptionSources,
        candidates: &BTreeMap<(String, usize), String>,
        advertised: &BTreeSet<String>,
    ) -> Result<()> {
        let mut probes = BTreeMap::new();
        let mut origins = Vec::new();
        for (path, source) in &self.sources {
            if path.ends_with(".properties") {
                continue;
            }
            let mut line_start = 0;
            let mut lines = source.split_inclusive('\n').enumerate().peekable();
            let tokens = prism_parser::lex_with_line_comments(source)?;
            for (token_index, token) in tokens.iter().enumerate() {
                if token.kind != prism_parser::TokenKind::LineComment {
                    continue;
                }
                while let Some(&(_, line)) = lines.peek() {
                    if line_start + line.len() > token.span.start {
                        break;
                    }
                    line_start += line.len();
                    lines.next();
                }
                let Some(&(index, line)) = lines.peek() else {
                    continue;
                };
                if source[line_start..token.span.start].trim().is_empty()
                    || allowed_values(line).is_none()
                {
                    continue;
                }
                let Some(start) = generated_invocation_start(source, &tokens[..token_index]) else {
                    continue;
                };
                let start_of_line = source[..start].rfind('\n').map_or(0, |offset| offset + 1);
                if !source[start_of_line..start].trim().is_empty() {
                    continue;
                }
                let code = source[start..token.span.start].trim();
                let line_count = 1 + source[start_of_line..token.span.start]
                    .bytes()
                    .filter(|&byte| byte == b'\n')
                    .count();
                let first_line = index + 1 - line_count;
                if records[path].range(first_line..=index).next().is_some() {
                    continue;
                }
                probes.insert(
                    (path.clone(), first_line),
                    (origins.len(), code, line_count),
                );
                origins.push((
                    path.clone(),
                    first_line,
                    source[token.span.clone()].to_owned(),
                    line_count,
                ));
            }
        }
        if probes.is_empty() {
            return Ok(());
        }
        if self.sources.values().any(|s| s.contains(GENERATED_MARKER))
            || settings
                .environment
                .keys()
                .any(|s| s.starts_with(GENERATED_MARKER))
        {
            return Err(Error::new(
                "settings",
                "reserved generated option probe identifier",
            ));
        }
        // A host macro named like an explicit menu choice would replace the
        // generated declaration's identifier before we could recognize it.
        let mut environment = settings.shader_environment();
        environment.retain(|name, _| !advertised.contains(name));
        let mut sources = BTreeMap::new();
        for (path, source) in &self.sources {
            if path.ends_with(".properties") {
                continue;
            }
            let mut out = String::new();
            let mut lines = source.lines().enumerate();
            while let Some((index, line)) = lines.next() {
                if let Some((probe, code, line_count)) = probes.get(&(path.clone(), index)) {
                    out.push_str(&format!("{GENERATED_MARKER}{probe} {code} {GENERATED_END}"));
                    for _ in 1..*line_count {
                        lines.next();
                    }
                } else if let Some(record) = records[path].get(&index)
                    && let Some(name) = candidates.get(&(path.clone(), index))
                    && let Some(value) = settings.options.get(name)
                {
                    out.push_str(&option_source(&record.text, value));
                    for _ in 1..record.line_count {
                        lines.next();
                        out.push('\n');
                    }
                } else if !discovery_error_directive(line) {
                    out.push_str(line);
                }
                out.push('\n');
            }
            sources.insert(path.clone(), out);
        }
        let instrumented = Shaderpack { sources };
        let mut resolved = vec![BTreeSet::new(); origins.len()];
        instrumented.inspect_options(&environment, |source| {
            let mut words = source.split_whitespace();
            let mut braces = 0i32;
            while let Some(word) = words.next() {
                match word {
                    "{" => braces += 1,
                    "}" => braces -= 1,
                    _ => (),
                }
                let Some(index) = word
                    .strip_prefix(GENERATED_MARKER)
                    .and_then(|index| index.parse::<usize>().ok())
                else {
                    continue;
                };
                let mut body = Vec::new();
                let top_level = braces == 0;
                for word in words.by_ref().take_while(|&word| word != GENERATED_END) {
                    match word {
                        "{" => braces += 1,
                        "}" => braces -= 1,
                        _ => (),
                    }
                    if body.len() <= 7 {
                        body.push(word);
                    }
                }
                let (_, _, annotation, _) = origins
                    .get(index)
                    .ok_or_else(|| Error::new("settings", "invalid generated option probe"))?;
                let text = match (top_level, body.as_slice()) {
                    (true, ["const", kind, name, "=", value, ";"]) => {
                        Some(format!("const {kind} {name} = {value}; {annotation}"))
                    }
                    (true, ["const", kind, name, "=", sign @ ("+" | "-"), value, ";"]) => {
                        Some(format!("const {kind} {name} = {sign}{value}; {annotation}"))
                    }
                    _ => None,
                };
                resolved[index].insert(text.filter(|text| declaration(text).is_some()));
            }
            Ok(())
        })?;
        for ((path, line, _, line_count), mut expansions) in origins.into_iter().zip(resolved) {
            if let Some(Some(text)) = expansions.pop_last() {
                if !expansions.is_empty() {
                    return Err(Error::new(
                        "settings",
                        format!(
                            "conflicting generated option expansions at {path}:{}",
                            line + 1
                        ),
                    ));
                }
                records
                    .get_mut(&path)
                    .expect("indexed source")
                    .insert(line, OptionSource { text, line_count });
            }
        }
        Ok(())
    }

    fn inspect_options(
        &self,
        environment: &BTreeMap<String, String>,
        mut inspect: impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let mut entries: Vec<_> = self.stage_files().collect();
        if entries.is_empty() {
            entries.extend(self.files());
        }
        let mut work = 0usize;
        for entry in entries {
            let expanded = self.expand_with_defines(entry, environment)?;
            work = work.saturating_add(expanded.source.len());
            let (source, _) = super::preprocess_inspection(&expanded.source, environment)?;
            work = work.saturating_add(source.len());
            if work > 256 * 1024 * 1024 {
                return Err(Error::new("settings", "option discovery budget exceeded"));
            }
            inspect(&source)?;
        }
        Ok(())
    }

    fn active_option_lines(
        &self,
        settings: &PackSettings,
        records: &PackOptionSources,
        candidates: &BTreeMap<(String, usize), String>,
    ) -> Result<BTreeSet<(String, usize)>> {
        if candidates.is_empty() {
            return Ok(BTreeSet::new());
        }
        if self.sources.values().any(|s| s.contains(OPTION_MARKER))
            || settings
                .environment
                .keys()
                .any(|s| s.starts_with(OPTION_MARKER))
        {
            return Err(Error::new("settings", "reserved option probe identifier"));
        }
        let mut origins = Vec::new();
        let names: BTreeSet<_> = candidates.values().collect();
        let mut sources = BTreeMap::new();
        for (path, source) in &self.sources {
            if path.ends_with(".properties") {
                continue;
            }
            let mut out = String::new();
            let mut lines = source.lines().enumerate();
            while let Some((index, line)) = lines.next() {
                if let Some(record) = records[path].get(&index)
                    && let Some(name) = candidates.get(&(path.clone(), index))
                {
                    out.push_str(&format!("{OPTION_MARKER}{}\n", origins.len()));
                    origins.push((path.clone(), index));
                    if let Some(value) = settings.options.get(name) {
                        out.push_str(&option_source(&record.text, value));
                    } else {
                        out.push_str(&record.text);
                    }
                    for _ in 1..record.line_count {
                        lines.next();
                        out.push('\n');
                    }
                // A pack may require a non-default setting to compile. Discovery
                // must still find that option; real stage inspection keeps errors.
                } else if !discovery_error_directive(line) {
                    out.push_str(line);
                }
                out.push('\n');
            }
            sources.insert(path.clone(), option_directives(&out)?);
        }
        let environment = settings
            .environment
            .iter()
            .filter(|(name, _)| !names.contains(*name))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let instrumented = Shaderpack { sources };
        let mut active = BTreeSet::new();
        instrumented.inspect_options(&environment, |source| {
            for token in prism_parser::lex(source)? {
                if let Some(index) = source[token.span]
                    .strip_prefix(OPTION_MARKER)
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    active.insert(
                        origins
                            .get(index)
                            .ok_or_else(|| Error::new("settings", "invalid option probe"))?
                            .clone(),
                    );
                }
            }
            Ok(())
        })?;
        Ok(active)
    }

    fn advertised_options(&self) -> Result<BTreeSet<String>> {
        // Settings advertised by screens/profiles are distinct from derived library
        // macros (VX_SUPPORT, include guards, stage selectors, etc.).
        let property_lines = logical_lines(
            self.sources
                .get("shaders.properties")
                .map_or("", String::as_str),
        )?;
        Ok(property_lines
            .iter()
            .filter(|l| {
                let l = l.trim_start();
                l.split_once('=').is_some_and(|(key, _)| {
                    let key = key.trim();
                    key == "screen"
                        || key.starts_with("screen.")
                        || key == "sliders"
                        || key.starts_with("profile.")
                })
            })
            .filter_map(|l| l.split_once('=').map(|(_, v)| v))
            .flat_map(|v| v.split_whitespace())
            .map(|v| {
                v.trim_start_matches('!')
                    .split(['=', ':'])
                    .next()
                    .unwrap_or(v)
                    .to_owned()
            })
            .collect())
    }

    fn advertised_option_lines(
        &self,
        records: &PackOptionSources,
        advertised: &BTreeSet<String>,
    ) -> BTreeMap<(String, usize), String> {
        let wildcard = advertised.contains("*");
        // Boolean wildcard candidates must be used in conditions. Exclude the
        // usual #ifndef/#define include guard pair, even when a screen uses '*'.
        let mut conditional_names = BTreeSet::new();
        let mut guards = BTreeSet::new();
        for source in self.sources.values() {
            let mut previous = "";
            for line in source
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with("//"))
            {
                if let Some((name, _, None)) = declaration(line)
                    && previous.strip_prefix("#ifndef").map(str::trim) == Some(name.as_str())
                {
                    guards.insert(name);
                }
                if line.starts_with("#if") || line.starts_with("#elif") {
                    conditional_names.extend(
                        line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .filter(|s| crate::host::identifier(s))
                            .map(str::to_owned),
                    );
                }
                previous = line;
            }
        }
        let mut candidates = BTreeMap::new();
        for (path, records) in records {
            for (&index, record) in records {
                let (name, value, _) = declaration(&record.text).expect("option declaration");
                let wildcard_candidate = wildcard
                    && !guards.contains(&name)
                    && (value.as_deref().is_some_and(|v| !v.is_empty())
                        || conditional_names.contains(&name));
                if advertised.contains(&name)
                    || wildcard_candidate
                    || !self.sources.contains_key("shaders.properties")
                {
                    candidates.insert((path.clone(), index), name);
                }
            }
        }
        candidates
    }

    /// Resolve option defaults without importing library macros as user settings.
    pub fn default_settings(&self, environment: BTreeMap<String, String>) -> Result<PackSettings> {
        self.resolve_settings(environment, None, BTreeMap::new())
    }

    /// Resolve defaults under the selected profile and explicit options.
    /// Explicit options take precedence over profile choices in every iteration.
    pub fn resolve_settings(
        &self,
        mut environment: BTreeMap<String, String>,
        profile: Option<&str>,
        overrides: BTreeMap<String, Option<String>>,
    ) -> Result<PackSettings> {
        let ordinary = self.option_sources()?;
        let advertised = self.advertised_options()?;
        let ordinary_candidates = self.advertised_option_lines(&ordinary, &advertised);
        let names = ordinary_candidates.values().collect::<BTreeSet<_>>();
        // Strip collisions even if every declaration of an option is inactive.
        environment.retain(|name, _| !names.contains(name));
        let mut selected = PackSettings {
            environment,
            options: overrides.clone(),
            ..Default::default()
        };
        let mut seen = BTreeSet::new();
        for _ in 0..16 {
            validate_option_values(&selected)?;
            let mut records = ordinary.clone();
            self.generated_option_sources(
                &selected,
                &mut records,
                &ordinary_candidates,
                &advertised,
            )?;
            let candidates = self.advertised_option_lines(&records, &advertised);
            let names = candidates.values().collect::<BTreeSet<_>>();
            let mut settings = self.defaults_for(&selected, &records, &candidates)?;
            settings.options.extend(
                selected
                    .options
                    .iter()
                    .filter(|(name, _)| !settings.stage_local_options.contains(*name))
                    .map(|(name, value)| (name.clone(), value.clone())),
            );
            if let Some(profile) = profile {
                let mut next = PackSettings {
                    environment: selected.environment.clone(),
                    ..Default::default()
                };
                let missing = self
                    .properties(&settings)?
                    .expand_profile(profile, &mut next)?;
                next.options
                    .retain(|name, _| !settings.stage_local_options.contains(name));
                next.options.extend(overrides.clone());
                let state = (next.options.clone(), next.disabled_programs.clone());
                if next.options != selected.options
                    || next.disabled_programs != selected.disabled_programs
                {
                    if !seen.insert(state) {
                        break;
                    }
                    selected = next;
                    continue;
                }
                if let Some(missing) = missing {
                    return Err(Error::new("profile", format!("unknown profile {missing}")));
                }
            }
            if let Some(name) = overrides
                .keys()
                .find(|name| settings.stage_local_options.contains(*name))
            {
                return Err(Error::new(
                    "settings",
                    format!("option {name} has conflicting declarations and cannot be overridden"),
                ));
            }
            validate_selections(&selected, &names)?;
            settings.environment.retain(|name, _| !names.contains(name));
            return Ok(settings);
        }
        Err(Error::new(
            "profile",
            "conditional profile settings did not converge",
        ))
    }

    fn defaults_for(
        &self,
        selected: &PackSettings,
        records: &PackOptionSources,
        candidates: &BTreeMap<(String, usize), String>,
    ) -> Result<PackSettings> {
        let active = self.active_option_lines(selected, records, candidates)?;
        let mut settings = PackSettings {
            options: BTreeMap::new(),
            stage_local_options: BTreeSet::new(),
            ..selected.clone()
        };
        let mut contracts = BTreeMap::new();
        for (path, index) in active {
            let line = records[&path][&index].text.as_str();
            let (name, value, kind) = declaration(line).expect("option declaration");
            let contract = (
                kind.map(str::to_owned),
                allowed_values(line).map(|values| {
                    values
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<BTreeSet<_>>()
                }),
                value.clone(),
            );
            validate_option(line, &name, kind, &value)?;
            if let Some(previous) = contracts.insert(name.clone(), contract.clone())
                && previous != contract
            {
                settings.stage_local_options.insert(name.clone());
            }
            settings.options.insert(name, value);
        }
        settings
            .options
            .retain(|name, _| !settings.stage_local_options.contains(name));
        Ok(settings)
    }
    pub fn properties(&self, settings: &PackSettings) -> Result<PackProperties> {
        let macros = settings.macros();
        PackProperties::parse(
            self.sources
                .get("shaders.properties")
                .map_or("", String::as_str),
            &macros,
        )
    }
    /// Return an owned configured source index; the archive and original stay intact.
    pub fn configured(&self, settings: &PackSettings) -> Result<Self> {
        validate_option_values(settings)?;
        let mut records = self.option_sources()?;
        let advertised = self.advertised_options()?;
        let candidates = self.advertised_option_lines(&records, &advertised);
        self.generated_option_sources(settings, &mut records, &candidates, &advertised)?;
        let candidates = self.advertised_option_lines(&records, &advertised);
        let names: BTreeSet<_> = candidates.values().collect();
        validate_selections(settings, &names)?;
        let active = self.active_option_lines(settings, &records, &candidates)?;
        let mut validated = BTreeSet::new();
        let mut sources = BTreeMap::new();
        for (path, source) in &self.sources {
            if path.ends_with(".properties") {
                sources.insert(path.clone(), source.clone());
                continue;
            }
            let mut out = String::new();
            let mut lines = source.lines().enumerate();
            while let Some((index, line)) = lines.next() {
                if let Some(record) = records[path].get(&index)
                    && let Some(name) = candidates.get(&(path.clone(), index))
                    && let Some(value) = settings.options.get(name)
                {
                    if active.contains(&(path.clone(), index)) {
                        let (_, _, kind) = declaration(&record.text).expect("option declaration");
                        validate_option(&record.text, name, kind, value)?;
                        validated.insert(name.clone());
                    }
                    out.push_str(&option_source(&record.text, value));
                    for _ in 1..record.line_count {
                        lines.next();
                        out.push('\n');
                    }
                } else {
                    out.push_str(line);
                }
                out.push('\n');
            }
            sources.insert(path.clone(), out);
        }
        // Inactive menu choices are still settings: require a valid declaration
        // in at least one branch, without imposing an inactive branch on an active one.
        for (name, value) in &settings.options {
            if validated.contains(name) {
                continue;
            }
            let valid = candidates
                .iter()
                .filter(|(_, candidate)| *candidate == name)
                .any(|((path, index), _)| {
                    let line = records[path][index].text.as_str();
                    let (_, _, kind) = declaration(line).expect("option declaration");
                    validate_option(line, name, kind, value).is_ok()
                });
            if !valid {
                return Err(Error::new(
                    "settings",
                    format!("invalid inactive option {name}"),
                ));
            }
        }
        Ok(Self { sources })
    }
}
fn validate_selections(settings: &PackSettings, names: &BTreeSet<&String>) -> Result<()> {
    if let Some(name) = settings
        .options
        .keys()
        .find(|name| settings.stage_local_options.contains(*name))
    {
        return Err(Error::new(
            "settings",
            format!("option {name} has conflicting declarations and cannot be overridden"),
        ));
    }
    if let Some(unknown) = settings.options.keys().find(|name| !names.contains(name)) {
        return Err(Error::new(
            "settings",
            format!("unknown or unadvertised option {unknown}"),
        ));
    }
    validate_option_values(settings)
}

fn validate_option_values(settings: &PackSettings) -> Result<()> {
    for (name, value) in &settings.options {
        if !crate::host::identifier(name)
            || value.as_ref().is_some_and(|v| {
                v.contains(['\n', '\r', '#', ';', '\\']) || v.contains("//") || v.contains("/*")
            })
        {
            return Err(Error::new(
                "settings",
                format!("invalid option value for {name}"),
            ));
        }
    }
    Ok(())
}

impl PackSettings {
    /// Source options are edited in place, so their host definitions must not
    /// override commented booleans or redefine the configured source declarations.
    pub fn shader_environment(&self) -> BTreeMap<String, String> {
        self.environment
            .iter()
            .filter(|(name, _)| !self.options.contains_key(*name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    }
    pub fn macros(&self) -> BTreeMap<String, String> {
        let mut macros = self.environment.clone();
        for (name, value) in &self.options {
            if let Some(value) = value {
                macros.insert(
                    name.clone(),
                    match value.as_str() {
                        "" | "true" => "1".into(),
                        "false" => "0".into(),
                        _ => value.clone(),
                    },
                );
            } else {
                macros.remove(name);
            }
        }
        macros
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn option_pack(source: &str) -> Shaderpack {
        Shaderpack {
            sources: [("final.fsh".into(), source.into())].into(),
        }
    }

    #[test]
    fn macro_generated_scalar_menus_follow_active_includes_and_profiles() -> Result<()> {
        let mut pack = option_pack(concat!(
            "#define MODE 1 // [0 1]\n",
            "#if MODE == 0\n",
            "#define SETTING(name, value) const int name = value;\n",
            "#include \"/lib/options.glsl\"\n",
            "#endif\n",
        ));
        pack.sources.insert(
            "lib/options.glsl".into(),
            "SETTING(QUALITY, -2) // [-2 4]\n".into(),
        );
        pack.sources.insert(
            "shaders.properties".into(),
            "screen=MODE QUALITY\nprofile.HIGH=MODE:0 QUALITY:4\n".into(),
        );
        let default = pack.default_settings(BTreeMap::new())?;
        assert!(!default.options.contains_key("QUALITY"));
        let high = pack.resolve_settings(BTreeMap::new(), Some("HIGH"), BTreeMap::new())?;
        assert_eq!(high.options["QUALITY"].as_deref(), Some("4"));
        let configured = pack.configured(&high)?;
        let expanded = configured.expand_with_defines("final.fsh", &high.shader_environment())?;
        assert!(
            expanded
                .source
                .lines()
                .zip(expanded.locations)
                .any(|(line, location)| {
                    line == "const int QUALITY = 4;" && location == ("lib/options.glsl".into(), 1)
                })
        );
        let invalid = pack.resolve_settings(
            BTreeMap::new(),
            Some("HIGH"),
            [("QUALITY".into(), Some("8".into()))].into(),
        )?;
        assert!(pack.configured(&invalid).is_err());
        Ok(())
    }

    #[test]
    fn multiline_generated_menu_preserves_invocation_and_following_locations() -> Result<()> {
        let mut pack = option_pack(concat!(
            "#define PASS(value) value\n",
            "#define DECLARE(name, value) const int name = value;\n",
            "DECLARE(\n",
            "    QUALITY,\n",
            "    PASS(2)\n",
            ") // [2 4]\n",
            "const int shadowMapResolution = 1024;\n",
        ));
        pack.sources
            .insert("shaders.properties".into(), "screen=QUALITY\n".into());
        let settings = pack.resolve_settings(
            BTreeMap::new(),
            None,
            [("QUALITY".into(), Some("4".into()))].into(),
        )?;
        let configured = pack.configured(&settings)?;
        let expanded =
            configured.expand_with_defines("final.fsh", &settings.shader_environment())?;
        let located: Vec<_> = expanded.source.lines().zip(expanded.locations).collect();
        assert!(
            located
                .iter()
                .any(|(line, (_, number))| *line == "const int QUALITY = 4;" && *number == 3)
        );
        assert!(
            located
                .iter()
                .any(|(line, (_, number))| line.contains("shadowMapResolution") && *number == 7)
        );
        Ok(())
    }

    #[test]
    fn advertised_generated_option_shadows_the_host_macro() -> Result<()> {
        let mut pack = option_pack(concat!(
            "#define DECLARE(name, value) const int name = value;\n",
            "DECLARE(QUALITY, 2) // [2 4]\n",
        ));
        pack.sources
            .insert("shaders.properties".into(), "screen=QUALITY\n".into());
        let settings = pack.default_settings([("QUALITY".into(), "99".into())].into())?;
        assert_eq!(settings.options["QUALITY"].as_deref(), Some("2"));
        assert!(!settings.environment.contains_key("QUALITY"));
        let configured = pack.configured(&settings)?;
        assert!(
            configured
                .preprocess("final.fsh", &settings.shader_environment())?
                .contains("const int QUALITY = 2")
        );
        Ok(())
    }

    #[test]
    fn shared_generated_option_requires_a_consistent_expansion() {
        let mut pack = option_pack(concat!(
            "#define SETTING const int QUALITY = 2;\n",
            "#include \"/lib/options.glsl\"\n",
        ));
        pack.sources.insert(
            "final.vsh".into(),
            "#include \"/lib/options.glsl\"\n".into(),
        );
        pack.sources
            .insert("lib/options.glsl".into(), "SETTING // [2 4]\n".into());
        let error = pack.default_settings(BTreeMap::new()).unwrap_err();
        assert!(
            error
                .message
                .contains("conflicting generated option expansions")
        );
    }

    #[test]
    fn conditional_profiles_recompute_branch_defaults_and_program_properties() -> Result<()> {
        let mut pack = option_pack(concat!(
            "#version 120\n#define AT_LEAST(v) ((MC_VERSION) >= (v))\n",
            "#define MODE 1 // [0 1]\n#if AT_LEAST(10703) && MODE == 1\n",
            "#define COUNT 2 // [1 2]\n#else\n#include \"/lib/options.glsl\"\n#endif\n",
        ));
        pack.sources.insert(
            "lib/options.glsl".into(),
            concat!(
                "#define COUNT \\\n 4 // [4 8]\n",
                "const float EXTRA =\n 8.0; // [8.0 16.0]\n",
                "/*\n//#define FAKE\n*/\n",
            )
            .into(),
        );
        pack.sources.insert(
            "shaders.properties".into(),
            concat!(
                "screen=MODE COUNT EXTRA FAKE\n",
                "#if COUNT == 4\nprofile.EXTRA=EXTRA:16.0\n",
                "#define BETA_MODE(x) ((x) == 10703)\n",
                "program.final..enabled=!BETA_MODE(MC_VERSION)\n",
                "#undef BETA_MODE\n",
                "#endif\n",
                "profile.HIGH=MODE:0 profile.EXTRA\n",
            )
            .into(),
        );
        let environment = BTreeMap::from([("MC_VERSION".into(), "10703".into())]);
        let settings = pack.resolve_settings(environment.clone(), Some("HIGH"), BTreeMap::new())?;
        assert_eq!(settings.options["COUNT"].as_deref(), Some("4"));
        assert_eq!(settings.options["EXTRA"].as_deref(), Some("16.0"));
        assert!(!settings.options.contains_key("FAKE"));
        let source = pack
            .configured(&settings)?
            .preprocess("final.fsh", &settings.shader_environment())?;
        assert!(source.contains("const float EXTRA = 16.0"));
        assert!(
            !pack
                .properties(&settings)?
                .enabled("final", &settings, &settings.macros())?
        );

        let overrides = BTreeMap::from([("MODE".into(), Some("1".into()))]);
        assert!(
            pack.resolve_settings(environment.clone(), Some("HIGH"), overrides.clone())
                .is_err()
        );
        let settings = pack.resolve_settings(environment, None, overrides)?;
        assert_eq!(settings.options["COUNT"].as_deref(), Some("2"));
        assert!(!settings.options.contains_key("EXTRA"));
        Ok(())
    }

    #[test]
    fn conditional_profile_oscillation_is_reported() {
        let mut pack = option_pack("#define MODE 1 // [0 1]\n");
        pack.sources.insert(
            "shaders.properties".into(),
            "#if MODE == 1\nprofile.LOOP=MODE:0\n#else\nprofile.LOOP=MODE:1\n#endif\n".into(),
        );
        let error = pack
            .resolve_settings(BTreeMap::new(), Some("LOOP"), BTreeMap::new())
            .unwrap_err();
        assert!(error.message.contains("did not converge"));
    }

    #[test]
    fn options_validate_types_ranges_and_boolean_spelling() -> Result<()> {
        let pack = option_pack(
            "#define COUNT 2 // [1 2 4]\nconst int SIZE = 2; // [1 2]\nconst float SCALE = 1.0; // [1.0 2.0]\n//#define FOG\n#define FILTER false // [false true]",
        );
        let settings = pack.default_settings(BTreeMap::new())?;
        for (name, value) in [
            ("COUNT", "3"),
            ("COUNT", "1 + 1"),
            ("SIZE", "1.0"),
            ("SIZE", "2147483648"),
            ("SCALE", "NaN"),
            ("FOG", "2"),
        ] {
            let mut invalid = settings.clone();
            invalid.options.insert(name.into(), Some(value.into()));
            assert!(
                pack.configured(&invalid).is_err(),
                "accepted {name}={value}"
            );
        }
        for name in ["COUNT", "SIZE", "SCALE"] {
            let mut invalid = settings.clone();
            invalid.options.insert(name.into(), None);
            assert!(
                pack.configured(&invalid).is_err(),
                "accepted missing {name}"
            );
        }
        let mut enabled = settings;
        enabled.options.insert("FOG".into(), Some("true".into()));
        enabled.options.insert("FILTER".into(), Some(String::new()));
        let source = &pack.configured(&enabled)?.sources["final.fsh"];
        assert!(source.contains("#define FOG\n"));
        assert!(source.contains("#define FILTER true\n"));
        enabled.options.insert("FILTER".into(), None);
        assert!(pack.configured(&enabled)?.sources["final.fsh"].contains("#define FILTER false\n"));
        Ok(())
    }

    #[test]
    fn conditional_defaults_follow_includes_host_macros_and_override_activity() -> Result<()> {
        let mut pack = option_pack("#version 120\n#include \"/lib/options.glsl\"\n");
        pack.sources.insert(
            "shaders.properties".into(),
            "screen=MODE COUNT EXTRA".into(),
        );
        pack.sources.insert("lib/options.glsl".into(), "#ifndef OPTIONS_INCLUDED\n#define OPTIONS_INCLUDED\n#define MODE 1 // [0 1]\n#if MC_VERSION == 10703 && MODE == 1\n#define COUNT 2 // [1 2]\n#else\n#define COUNT 4 // [4 8]\n#define EXTRA 8 // [8 16]\n#endif\n#if 0\nconst int COUNT = 99; // [99]\n#endif\n#endif".into());
        let mut settings = pack.default_settings([("MC_VERSION".into(), "10703".into())].into())?;
        assert_eq!(settings.options["COUNT"], Some("2".into()));
        assert!(!settings.options.contains_key("EXTRA"));
        pack.configured(&settings)?;
        settings.options.insert("EXTRA".into(), Some("BAD".into()));
        assert!(pack.configured(&settings).is_err());
        settings.options.remove("EXTRA");
        settings.options.insert("MODE".into(), Some("0".into()));
        assert!(pack.configured(&settings).is_err());
        settings.options.insert("COUNT".into(), Some("4".into()));
        settings.options.insert("EXTRA".into(), Some("16".into()));
        let configured = pack.configured(&settings)?;
        let source = configured.preprocess("final.fsh", &settings.shader_environment())?;
        assert!(!source.contains("prism_option_probe_"));
        let modern = pack.default_settings([("MC_VERSION".into(), "12000".into())].into())?;
        assert_eq!(modern.options["COUNT"], Some("4".into()));
        assert_eq!(modern.options["EXTRA"], Some("8".into()));
        Ok(())
    }

    #[test]
    fn glsl_numeric_literals_and_unadvertised_overrides() -> Result<()> {
        let pack = option_pack(
            "const int HEX = 0x10; // [0x10 020 -2147483648]\nconst float SCALE = 1.0f; // [1.0f 2.0F]",
        );
        let mut settings = pack.default_settings(BTreeMap::new())?;
        settings
            .options
            .insert("HEX".into(), Some("-2147483648".into()));
        settings.options.insert("SCALE".into(), Some("2.0F".into()));
        pack.configured(&settings)?;
        for source in [
            "const int BAD = -+1; // [-+1]",
            "const int BAD = 08; // [08]",
            "const float BAD = 1.0ff; // [1.0ff]",
        ] {
            assert!(
                option_pack(source)
                    .default_settings(BTreeMap::new())
                    .is_err()
            );
        }
        let mut private = option_pack("#define COUNT 2 // [1 2]\n#define LIB_GUARD");
        private
            .sources
            .insert("shaders.properties".into(), "screen=COUNT".into());
        let mut settings = private.default_settings(BTreeMap::new())?;
        settings.options.insert("LIB_GUARD".into(), None);
        assert!(private.configured(&settings).is_err());
        Ok(())
    }

    #[test]
    fn wildcard_screens_discover_options_without_importing_guards() -> Result<()> {
        let mut pack = option_pack(
            "#ifndef LIB_GUARD\n#define LIB_GUARD\n#define COUNT 2 // [1 2]\n//#define FOG\n#ifdef FOG\n#endif\n#define INTERNAL_SELECTOR\n#endif",
        );
        pack.sources.insert(
            "shaders.properties".into(),
            "screen=[DETAIL]\nscreen.DETAIL=*".into(),
        );
        let settings = pack.default_settings(BTreeMap::new())?;
        assert_eq!(
            settings
                .options
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["COUNT", "FOG"]
        );
        assert_eq!(settings.options["FOG"], None);
        pack.configured(&settings)?;
        Ok(())
    }

    #[test]
    fn conflicting_options_preserve_shipped_stage_defaults_and_reject_overrides() -> Result<()> {
        let mut pack = option_pack("#define COUNT 2 // [1 2]");
        pack.sources
            .insert("other.fsh".into(), "#define COUNT 2 // [2 1]".into());
        pack.default_settings(BTreeMap::new())?;
        for source in [
            "#define COUNT 1 // [1 2]",
            "const int COUNT = 2; // [1 2]",
            "#define COUNT 2 // [2 4]",
        ] {
            pack.sources.insert("other.fsh".into(), source.into());
            let settings = pack.default_settings(BTreeMap::new())?;
            assert!(!settings.options.contains_key("COUNT"));
            assert!(settings.stage_local_options.contains("COUNT"));
            assert!(pack.configured(&settings)?.sources["other.fsh"].starts_with(source));
            let error = pack
                .resolve_settings(
                    BTreeMap::new(),
                    None,
                    BTreeMap::from([("COUNT".into(), Some("2".into()))]),
                )
                .unwrap_err();
            assert!(
                error.message.contains("conflicting declarations"),
                "{error}"
            );
        }
        pack.sources.insert(
            "shaders.properties".into(),
            "screen=COUNT QUALITY\nprofile.HIGH=COUNT=2 QUALITY 4\n".into(),
        );
        pack.sources
            .insert("quality.fsh".into(), "#define QUALITY 2 // [2 4]".into());
        let settings = pack.resolve_settings(BTreeMap::new(), Some("HIGH"), BTreeMap::new())?;
        assert!(!settings.options.contains_key("COUNT"));
        assert_eq!(settings.options["QUALITY"].as_deref(), Some("4"));
        let outside_menu = option_pack("const int SIZE = 3; // [1 2]");
        outside_menu.configured(&outside_menu.default_settings(BTreeMap::new())?)?;
        assert!(
            option_pack("const int SIZE = 1.5; // [1 2]")
                .default_settings(BTreeMap::new())
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn option_probes_keep_multiline_macros_and_ignore_commented_declarations() -> Result<()> {
        let pack = option_pack(
            "#define CHOOSE \\\n 10703\n#if MC_VERSION == CHOOSE\n#define COUNT 2 // [2 4]\n#endif\n/*\n#define COUNT 99 // [99]\n*/\nvoid main() {}\n",
        );
        let env = [("MC_VERSION".into(), "10703".into())].into();
        pack.preprocess("final.fsh", &env)?;
        let settings = pack.default_settings(env)?;
        assert_eq!(settings.options["COUNT"], Some("2".into()));
        pack.configured(&settings)?;
        Ok(())
    }

    #[test]
    fn conditional_properties_and_continuations() -> Result<()> {
        let props = PackProperties::parse(
            "#define A 2\n#if A == 2\nimage.a=chosen \\\n  1 2 3\n#else\nimage.a=wrong\n#endif\n",
            &BTreeMap::new(),
        )?;
        assert_eq!(props.values["image.a"], "chosen    1 2 3");
        assert!(PackProperties::parse("#if 1\nx=y", &BTreeMap::new()).is_err());
        Ok(())
    }
    #[test]
    fn inherited_profiles_are_transactional_and_ordered() -> Result<()> {
        let props = PackProperties::parse(
            "profile.LOW=!FOG COUNT=2 !program.composite1\nprofile.HIGH=profile.LOW FOG COUNT:4\nprofile.BAD=FOG profile.BAD",
            &BTreeMap::new(),
        )?;
        let mut settings = PackSettings::default();
        props.apply_profile("HIGH", &mut settings)?;
        assert_eq!(settings.options["FOG"], Some("".into()));
        assert_eq!(settings.options["COUNT"], Some("4".into()));
        assert!(!props.enabled("composite1", &settings, &settings.macros())?);
        assert!(!props.enabled("world1/composite1", &settings, &settings.macros())?);
        let before = settings.options.clone();
        assert!(props.apply_profile("BAD", &mut settings).is_err());
        assert_eq!(before, settings.options);
        Ok(())
    }
    #[test]
    fn boolean_constants_use_cli_values_and_drive_program_conditions() -> Result<()> {
        let pack = Shaderpack {
            sources: [
                (
                    "shaders.properties".into(),
                    "screen=FILTER\nprogram.world0/composite.enabled=FILTER".into(),
                ),
                (
                    "final.fsh".into(),
                    "const bool FILTER = false; // [false true]\n".into(),
                ),
            ]
            .into(),
        };
        let mut settings = pack.default_settings(BTreeMap::new())?;
        assert!(!pack.properties(&settings)?.enabled(
            "world0/composite",
            &settings,
            &settings.macros()
        )?);
        settings
            .options
            .insert("FILTER".into(), Some(String::new()));
        assert!(pack.configured(&settings)?.sources["final.fsh"].contains("= true;"));
        assert!(pack.properties(&settings)?.enabled(
            "world0/composite",
            &settings,
            &settings.macros()
        )?);
        settings.options.insert("FILTER".into(), None);
        assert!(pack.configured(&settings)?.sources["final.fsh"].contains("= false;"));
        assert!(!pack.properties(&settings)?.enabled(
            "world0/composite",
            &settings,
            &settings.macros()
        )?);
        settings.options.insert("FILTER".into(), Some("7".into()));
        assert!(pack.configured(&settings).is_err());
        Ok(())
    }
    #[test]
    fn continued_screens_advertise_options_and_disabled_options_override_environment() -> Result<()>
    {
        let pack = Shaderpack {
            sources: [
                (
                    "shaders.properties".into(),
                    "screen=COUNT \\\n FOG\n".into(),
                ),
                (
                    "final.fsh".into(),
                    "#define COUNT 2 // [1 2]\n//#define FOG\n#define INTERNAL_GUARD\n#ifdef FOG\nfloat enabled=1.;\n#else\nfloat disabled=1.;\n#endif\n".into(),
                ),
            ]
            .into(),
        };
        let settings = pack.default_settings([("FOG".into(), "1".into())].into())?;
        assert_eq!(settings.options.len(), 2);
        assert_eq!(settings.options["FOG"], None);
        assert!(!settings.macros().contains_key("FOG"));
        let configured = pack.configured(&settings)?;
        assert!(!settings.shader_environment().contains_key("FOG"));
        let source = configured.preprocess("final.fsh", &settings.shader_environment())?;
        assert!(source.contains("disabled"));
        assert!(!source.contains("enabled"));
        assert!(
            !configured
                .preprocess("final.fsh", &settings.shader_environment())?
                .contains("FOG")
        );
        Ok(())
    }
    #[test]
    fn settings_edit_definitions_and_constants_without_redefinition() -> Result<()> {
        let pack=Shaderpack {sources:[("final.fsh".into(),"//#define FOG\n#define COUNT 2 // [1 2 4]\nconst int shadowMapResolution = 2048; // [1024 2048]\nvoid main(){}".into())].into()};
        let mut settings = pack.default_settings(BTreeMap::new())?;
        settings.options.insert("FOG".into(), Some("".into()));
        settings.options.insert("COUNT".into(), Some("4".into()));
        settings
            .options
            .insert("shadowMapResolution".into(), Some("1024".into()));
        let configured = pack.configured(&settings)?;
        let source = configured.preprocess("final.fsh", &settings.environment)?;
        assert!(source.contains("1024"));
        assert!(!source.contains("2048"));
        assert_eq!(
            configured.sources["final.fsh"]
                .matches("#define FOG")
                .count(),
            1
        );
        Ok(())
    }
}
