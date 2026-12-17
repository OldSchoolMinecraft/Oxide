//! Include activity is evaluated by the same GLSL macro engine as Naga.
//! Prefix replay avoids implementing a second expression/macro language. Work is
//! bounded independently of output size; very include-heavy inputs fail explicitly.
use pp_rs::{pp::Preprocessor, token::TokenValue};
use prism_core::{Error, Result};
use std::collections::BTreeMap;
#[derive(Default)]
pub struct IncludeState {
    work: usize,
}
impl IncludeState {
    pub fn active(&mut self, prefix: &str, defines: &BTreeMap<String, String>) -> Result<bool> {
        self.work = self.work.saturating_add(prefix.len().saturating_add(256));
        if self.work > 256 * 1024 * 1024 {
            return Err(Error::new(
                "include",
                "conditional evaluation budget exceeded",
            ));
        }
        let probe = format!("{prefix}\n#pragma prism_include_probe\n");
        let mut pp = Preprocessor::new(&probe);
        if !defines.contains_key("__VERSION__") {
            pp.add_define("__VERSION__", glsl_version(prefix)?)
                .map_err(|e| Error::new("preprocess", format!("{e:?}")))?;
        }
        for (name, value) in defines {
            pp.add_define(name, value)
                .map_err(|e| Error::new("preprocess", format!("{e:?}")))?;
        }
        for token in pp {
            match token {
                Ok(token)
                    if token.location.start as usize >= prefix.len()
                        && matches!(token.value, TokenValue::Pragma(_)) =>
                {
                    return Ok(true);
                }
                Ok(_) => (),
                // Prefix may end inside a conditional. The actual complete source
                // is checked by the compiler; no earlier errors are suppressed.
                Err((pp_rs::token::PreprocessorError::UnfinishedBlock, _)) => return Ok(false),
                Err(e) => return Err(Error::new("preprocess", format!("{e:?}"))),
            }
        }
        Ok(false)
    }
}

/// Original GLSL dialect for host-side preprocessing before any source rewrite.
pub fn glsl_version(source: &str) -> Result<&str> {
    fn version(directive: &str) -> Option<&str> {
        let mut words = directive.strip_prefix('#')?.split_whitespace();
        (words.next()? == "version").then(|| words.next()).flatten()
    }
    if let Some(value) = source.trim_start().lines().next().and_then(version) {
        return Ok(value);
    }
    Ok(super::lex(source)?
        .into_iter()
        .filter(|token| token.kind == super::TokenKind::Directive)
        .find_map(|token| version(&source[token.span]))
        .unwrap_or("110"))
}
