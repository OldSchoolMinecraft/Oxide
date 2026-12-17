//! Fallback for legacy finals with a self-contained tone mapping section.
use super::{Shaderpack, convert};
use prism_core::Result;
use prism_parser::lex;
use std::collections::BTreeMap;

impl Shaderpack {
    /// Run a recognized color-only tail over the host's native scene. The
    /// shader's preceding scene reads and vertex work do not enter this stage.
    pub fn convert_tonemap_preview(
        &self,
        fragment: &str,
        defines: &BTreeMap<String, String>,
    ) -> Result<Option<String>> {
        if fragment.rsplit('/').next() != Some("final.fsh") {
            return Ok(None);
        }
        let source = self.preprocess(fragment, defines)?;
        let tokens = lex(&source)?;
        let words: Vec<_> = tokens
            .iter()
            .map(|token| &source[token.span.clone()])
            .collect();
        let Some((scale, gain, tail)) = tone_mapping_tail(&words) else {
            return Ok(None);
        };
        // The renderer supplies display-encoded LDR. Approximate a linear HDR
        // input with a fixed exposure and preserve the pack's brightness multiplier.
        let native_scale = 0.85 / scale;
        let preview = format!(
            "uniform sampler2D colortex0; varying vec2 uv;\n\
             float avoid_unit(float value) {{\n\
                 return abs(value - 1.0) < 0.001 ? 0.999 : value;\n\
             }}\n\
             void main() {{\n\
                 vec3 color = pow(texture2D(colortex0, uv).rgb, vec3(2.2)) * {native_scale:?};\n\
                 {gain};\n\
                 color = vec3(avoid_unit(color.r), avoid_unit(color.g), avoid_unit(color.b));\n\
                 {tail}\n\
             }}"
        );
        Ok(Some(convert(&preview)?.0))
    }
}

fn number(word: &str) -> Option<f32> {
    word.trim_end_matches(['f', 'F'])
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
}

fn tone_mapping_tail(words: &[&str]) -> Option<(f32, String, String)> {
    let start = words
        .windows(5)
        .rposition(|words| words == ["void", "main", "(", ")", "{"])?
        + 5;
    let body = words[start..].strip_suffix(&["}"])?;
    let output_at = body.iter().rposition(|word| *word == "gl_FragColor")?;
    let (color_output, output) = body.split_at(output_at);
    let [
        "gl_FragColor",
        "=",
        "vec4",
        "(",
        "color",
        ".",
        "rgb",
        ",",
        alpha,
        ")",
        ";",
    ] = output
    else {
        return None;
    };
    if number(alpha) != Some(1.0) {
        return None;
    }
    let constant_at = color_output
        .windows(2)
        .rposition(|words| words == ["const", "float"])?;
    let before = color_output.get(..constant_at)?.strip_suffix(&[";"])?;
    let gain_at = before
        .windows(2)
        .rposition(|words| words == ["color", "*="])?;
    if gain_at > 0 && !matches!(before[gain_at - 1], ";" | "}") {
        return None;
    }
    let gain = &before[gain_at..];
    let scale = match gain {
        ["color", "*=", scale] => number(scale)?,
        ["color", "*=", scale, "*", brightness] if (0.0..=8.0).contains(&number(brightness)?) => {
            number(scale)?
        }
        _ => return None,
    };
    if !(1.0..=10000.0).contains(&scale) {
        return None;
    }
    let ["const", "float", exponent, "=", value, ";", statements @ ..] =
        &color_output[constant_at..]
    else {
        return None;
    };
    if !crate::host::identifier(exponent) || !(1.01..=16.0).contains(&number(value)?) {
        return None;
    }
    // Restrict the tail to local color arithmetic. Unknown identifiers and
    // calls indicate a dependence on pack state that the preview cannot supply.
    let mut has_curve = false;
    for statement in statements.split_inclusive(|word| *word == ";") {
        let ["color", op @ ("=" | "*="), expression @ .., ";"] = statement else {
            return None;
        };
        if expression.is_empty()
            || !expression.iter().all(|word| {
                word == exponent
                    || number(word).is_some()
                    || matches!(
                        *word,
                        "color"
                            | "vec3"
                            | "pow"
                            | "clamp"
                            | "min"
                            | "max"
                            | "mix"
                            | "("
                            | ")"
                            | ","
                            | "+"
                            | "-"
                            | "*"
                            | "/"
                    )
            })
        {
            return None;
        }
        has_curve |= *op == "=" && expression.contains(&"pow") && expression.contains(exponent);
    }
    has_curve.then(|| (scale, gain.join(" "), body[constant_at..].join(" ")))
}
