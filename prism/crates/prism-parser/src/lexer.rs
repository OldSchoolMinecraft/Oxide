use prism_core::{Error, Result};
use std::ops::Range;
/// Tooling tokens. Full GLSL preprocessing and grammar are owned by Naga.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Identifier,
    Number,
    Symbol,
    Directive,
    LineComment,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Range<usize>,
}
/// Byte spans refer to the input; whitespace and comments are omitted.
pub fn lex(source: &str) -> Result<Vec<Token>> {
    lex_source(source, false)
}

/// Like [lex], retaining line comments for loaders that use comment annotations.
pub fn lex_with_line_comments(source: &str) -> Result<Vec<Token>> {
    lex_source(source, true)
}

fn lex_source(source: &str, line_comments: bool) -> Result<Vec<Token>> {
    let b = source.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"//") {
            let start = i;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            if line_comments {
                tokens.push(Token {
                    kind: TokenKind::LineComment,
                    span: start..i,
                });
            }
            continue;
        }
        if b[i..].starts_with(b"/*") {
            i += 2;
            while i + 1 < b.len() && !b[i..].starts_with(b"*/") {
                i += 1;
            }
            if i + 1 >= b.len() {
                return Err(Error::new("lex", "unterminated comment"));
            }
            i += 2;
            continue;
        }
        let start = i;
        let kind = if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            TokenKind::Identifier
        } else if b[i].is_ascii_digit()
            || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            i += 1;
            while i < b.len() {
                if b[i].is_ascii_alphanumeric()
                    || b[i] == b'.'
                    || ((b[i] == b'+' || b[i] == b'-') && matches!(b[i - 1], b'e' | b'E'))
                {
                    i += 1;
                } else {
                    break;
                }
            }
            TokenKind::Number
        } else if b[i] == b'#' {
            while i < b.len() {
                if b[i] == b'\n' {
                    let previous = b[..i].strip_suffix(b"\r").unwrap_or(&b[..i]);
                    if !previous.ends_with(b"\\") {
                        break;
                    }
                }
                i += 1;
            }
            TokenKind::Directive
        } else {
            if !b[i].is_ascii() {
                return Err(Error::new("lex", format!("non-ASCII token at byte {i}")));
            }
            i += 1;
            if i < b.len()
                && matches!(
                    &b[start..=i],
                    b"++"
                        | b"--"
                        | b"=="
                        | b"!="
                        | b"<="
                        | b">="
                        | b"&&"
                        | b"||"
                        | b"<<"
                        | b">>"
                        | b"+="
                        | b"-="
                        | b"*="
                        | b"/="
                )
            {
                i += 1;
            }
            TokenKind::Symbol
        };
        tokens.push(Token {
            kind,
            span: start..i,
        });
    }
    Ok(tokens)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_boundaries() {
        let s = "/* x */ vec4 x=1.0+2e-3; // y";
        let tokens = lex(s).unwrap();
        let words: Vec<_> = tokens.iter().map(|t| &s[t.span.clone()]).collect();
        assert_eq!(words, ["vec4", "x", "=", "1.0", "+", "2e-3", ";"]);
        assert!(lex("/*").is_err());
    }
}
