//! Loader comment routing, evaluated in the same macro environment as GLSL.
//! This resolves routing only; it makes no allocation or execution claim.
use super::{DirectiveCandidate, Expanded, Shaderpack, preprocess_inspection};
use prism_core::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct DrawBuffers {
    /// Fragment output-location order, never sorted by attachment index.
    pub targets: Vec<u32>,
    pub origin: DirectiveCandidate,
}
impl Shaderpack {
    pub fn draw_buffers(
        &self,
        program: &str,
        environment: &BTreeMap<String, String>,
    ) -> Result<Option<DrawBuffers>> {
        resolve_draw_buffers(
            &self.expand_with_defines(program, environment)?,
            environment,
        )
    }
}

pub(super) fn resolve_draw_buffers(
    expanded: &Expanded,
    environment: &BTreeMap<String, String>,
) -> Result<Option<DrawBuffers>> {
    let comments = active_loader_comments(expanded, environment, false, |text| {
        text.starts_with("DRAWBUFFERS:") || text.starts_with("RENDERTARGETS:")
    })?;
    comments
        .into_iter()
        .last()
        .map(parse_draw_buffers)
        .transpose()
}

pub(super) fn active_loader_comments(
    expanded: &Expanded,
    environment: &BTreeMap<String, String>,
    block_only: bool,
    recognized: impl Fn(&str) -> bool,
) -> Result<Vec<DirectiveCandidate>> {
    // Preprocessing discards comments. Replace only recognized comment directives
    // with unique tokens in a second, inspection-only preprocessing invocation.
    // Markers in inactive branches disappear; no marker reaches shader compilation.
    const PREFIX: &str = "prism_loader_marker_";
    if expanded.source.contains(PREFIX) || environment.keys().any(|k| k.starts_with(PREFIX)) {
        return Err(Error::new(
            "pack-directive",
            "reserved loader marker identifier",
        ));
    }
    let source = &expanded.source;
    let bytes = source.as_bytes();
    let mut instrumented = String::new();
    let mut candidates = Vec::new();
    let mut cursor = 0;
    let mut i = 0;
    let mut line = 0;
    while i + 1 < bytes.len() {
        let block = bytes[i..].starts_with(b"/*");
        if !block && !bytes[i..].starts_with(b"//") {
            line += usize::from(bytes[i] == b'\n');
            i += 1;
            continue;
        }
        let start = i;
        let content_start = i + 2;
        let end = if block {
            let close = source[content_start..]
                .find("*/")
                .ok_or_else(|| Error::new("pack-directive", "unterminated loader comment"))?
                + content_start;
            i = close + 2;
            close
        } else {
            let end = source[content_start..]
                .find('\n')
                .map_or(bytes.len(), |n| content_start + n);
            i = end;
            end
        };
        let text = source[content_start..end].trim();
        let next_line = line + source[start..i].bytes().filter(|b| *b == b'\n').count();
        let expanded_line = line;
        line = next_line;
        if (block_only && !block) || !recognized(text) {
            continue;
        }
        let (path, line) = expanded
            .locations
            .get(expanded_line)
            .cloned()
            .ok_or_else(|| Error::new("pack-directive", "missing directive source location"))?;
        instrumented.push_str(&source[cursor..start]);
        instrumented.push_str(&format!(" {PREFIX}{} ", candidates.len()));
        // Keep logical lines intact, including comments crossing physical lines.
        for _ in expanded_line..next_line {
            instrumented.push('\n');
        }
        candidates.push(DirectiveCandidate {
            path,
            line,
            text: text.into(),
        });
        cursor = i;
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    instrumented.push_str(&source[cursor..]);
    let (active, _) = preprocess_inspection(&instrumented, environment)?;
    let mut result = Vec::new();
    for token in prism_parser::lex(&active)? {
        let Some(index) = active[token.span]
            .strip_prefix(PREFIX)
            .and_then(|n| n.parse::<usize>().ok())
        else {
            continue;
        };
        result.push(
            candidates
                .get(index)
                .ok_or_else(|| Error::new("pack-directive", "invalid loader marker"))?
                .clone(),
        );
    }
    Ok(result)
}

fn parse_draw_buffers(origin: DirectiveCandidate) -> Result<DrawBuffers> {
    let invalid = || {
        Error::new(
            "pack-directive",
            format!("{}:{}: invalid {}", origin.path, origin.line, origin.text),
        )
    };
    let targets: Vec<u32> = if let Some(value) = origin.text.strip_prefix("DRAWBUFFERS:") {
        let value = value.trim();
        if value.is_empty() || !value.bytes().all(|c| c.is_ascii_digit()) {
            return Err(invalid());
        }
        value.bytes().map(|c| u32::from(c - b'0')).collect()
    } else {
        origin
            .text
            .strip_prefix("RENDERTARGETS:")
            .ok_or_else(invalid)?
            .split(',')
            .map(|value| {
                let value = value.trim();
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid());
                }
                value.parse::<u32>().map_err(|_| invalid())
            })
            .collect::<Result<_>>()?
    };
    if targets.is_empty()
        || targets.len() > 8
        || targets.iter().any(|n| *n > 15)
        || targets.iter().collect::<BTreeSet<_>>().len() != targets.len()
    {
        return Err(invalid());
    }
    Ok(DrawBuffers { targets, origin })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pack(source: &str) -> Shaderpack {
        Shaderpack { sources: [("composite.fsh".into(), source.into()),
            ("lib/targets.glsl".into(), "#if MODE\n/* RENDERTARGETS: 12, 0, 15 */\n#else\n/* DRAWBUFFERS:031 */\n#endif\n".into())].into() }
    }
    #[test]
    fn active_comments_follow_macros_includes_and_original_locations() -> Result<()> {
        let pack = pack(
            "#version 120\n#define MODE 1\n#include \"/lib/targets.glsl\"\n#if 0\n/* DRAWBUFFERS:BAD */\n#endif\nvoid main(){}\n",
        );
        let routing = pack
            .draw_buffers("composite.fsh", &BTreeMap::new())?
            .unwrap();
        assert_eq!(routing.targets, [12, 0, 15]);
        assert_eq!(routing.origin.path, "lib/targets.glsl");
        assert_eq!(routing.origin.line, 2);
        let pack = pack_without_include();
        assert_eq!(
            pack.draw_buffers("composite.fsh", &[("MODE".into(), "0".into())].into())?
                .unwrap()
                .targets,
            [0, 3, 1]
        );
        Ok(())
    }
    fn pack_without_include() -> Shaderpack {
        pack("#version 120\n#include \"/lib/targets.glsl\"\n")
    }
    #[test]
    fn malformed_and_duplicate_attachments_fail_closed() {
        for text in [
            "DRAWBUFFERS:A",
            "DRAWBUFFERS:00",
            "DRAWBUFFERS:012345678",
            "RENDERTARGETS:16",
            "RENDERTARGETS:0,",
            "RENDERTARGETS:1,1",
        ] {
            let source = format!("/* {text} */\n");
            assert!(
                pack(&source)
                    .draw_buffers("composite.fsh", &BTreeMap::new())
                    .is_err(),
                "{text}"
            );
        }
    }
    #[test]
    fn last_active_routing_wins_across_formats_and_includes() -> Result<()> {
        let pack = pack(concat!(
            "/* DRAWBUFFERS:1 */\n",
            "#define MODE 1\n#include \"/lib/targets.glsl\"\n",
            "#if 0\n/* DRAWBUFFERS:BAD */\n#endif\n",
        ));
        let routing = pack
            .draw_buffers("composite.fsh", &BTreeMap::new())?
            .unwrap();
        assert_eq!(routing.targets, [12, 0, 15]);
        assert_eq!(routing.origin.path, "lib/targets.glsl");
        Ok(())
    }

    #[test]
    fn ordinary_comment_mentions_do_not_change_routing() -> Result<()> {
        let pack = pack(
            "// documentation: DRAWBUFFERS:123\n#if 0\n/* RENDERTARGETS:15 */\n#endif\nvoid main(){}\n",
        );
        assert!(
            pack.draw_buffers("composite.fsh", &BTreeMap::new())?
                .is_none()
        );
        Ok(())
    }
}
