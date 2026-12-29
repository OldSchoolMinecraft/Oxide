//! What shaders.properties changes about how a pack's programs draw: `blend.`,
//! `scale.`, `flip.` and `size.buffer.`. Parsed once for the whole pack; the
//! contract asks for each pass as it plans it.
use super::terrain_pack::color_slot;
use serde_json::Value;
use std::collections::BTreeMap;

/// One side of a `size.buffer` entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Length {
    Pixels(u32),
    /// A share of the screen. Iris reads a value with a decimal point so.
    Screen(f32),
}

impl Length {
    pub fn pixels(self, screen: u32) -> u32 {
        match self {
            Self::Pixels(pixels) => pixels,
            Self::Screen(share) => ((screen as f32 * share) as u32).max(1),
        }
    }
}

pub(crate) type BufferSize = [Length; 2];

/// The part of its targets a fullscreen program draws to, as shares of their
/// size measured from OpenGL's bottom left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Viewport {
    pub scale: f32,
    pub offset: [f32; 2],
}

/// `None` is `off`.
pub(crate) type Blend = Option<wgpu::BlendState>;

#[derive(Debug, Default)]
pub(super) struct Overrides {
    /// By program, and by buffer for `blend.<program>.<buffer>`.
    blends: BTreeMap<(String, Option<String>), Blend>,
    scales: BTreeMap<String, Viewport>,
    flips: BTreeMap<(String, usize), bool>,
    pub sizes: BTreeMap<usize, BufferSize>,
    /// Entries that say nothing usable, for the menu.
    pub notes: Vec<String>,
}

/// One name for each buffer a program may draw to, whichever alias is used.
fn target(name: &str) -> Option<String> {
    match name {
        "shadowcolor" | "shadowcolor0" => Some("shadowcolor0".into()),
        "shadowcolor1" => Some(name.into()),
        _ => color_slot(name).map(|index| format!("colortex{index}")),
    }
}

fn factor(name: &str) -> Option<wgpu::BlendFactor> {
    use wgpu::BlendFactor::*;
    Some(match name {
        "ZERO" => Zero,
        "ONE" => One,
        "SRC_COLOR" => Src,
        "ONE_MINUS_SRC_COLOR" => OneMinusSrc,
        "DST_COLOR" => Dst,
        "ONE_MINUS_DST_COLOR" => OneMinusDst,
        "SRC_ALPHA" => SrcAlpha,
        "ONE_MINUS_SRC_ALPHA" => OneMinusSrcAlpha,
        "DST_ALPHA" => DstAlpha,
        "ONE_MINUS_DST_ALPHA" => OneMinusDstAlpha,
        "SRC_ALPHA_SATURATE" => SrcAlphaSaturated,
        _ => return None,
    })
}

/// `off`, or `src dst srcA dstA`. The outer `None` is a malformed value.
fn blend(value: &str) -> Option<Blend> {
    if value == "off" {
        return Some(None);
    }
    let factors = value
        .split_whitespace()
        .map(factor)
        .collect::<Option<Vec<_>>>()?;
    let &[src, dst, src_alpha, dst_alpha] = factors.as_slice() else {
        return None;
    };
    let component = |src_factor, dst_factor| wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation: wgpu::BlendOperation::Add,
    };
    Some(Some(wgpu::BlendState {
        color: component(src, dst),
        alpha: component(src_alpha, dst_alpha),
    }))
}

/// `scale`, or `scale offsetX offsetY`.
fn viewport(value: &str) -> Option<Viewport> {
    let numbers = value
        .split_whitespace()
        .map(|word| word.parse::<f32>().ok())
        .collect::<Option<Vec<_>>>()?;
    let (scale, offset) = match numbers.as_slice() {
        &[scale] => (scale, [0.; 2]),
        &[scale, x, y] => (scale, [x, y]),
        _ => return None,
    };
    (scale > 0. && scale <= 1. && offset.iter().all(|side| (0. ..1.).contains(side)))
        .then_some(Viewport { scale, offset })
}

fn length(value: &str) -> Option<Length> {
    if value.contains('.') {
        let share = value.parse::<f32>().ok()?;
        (share.is_finite() && share > 0.).then_some(Length::Screen(share))
    } else {
        let pixels = value.parse().ok()?;
        (pixels > 0).then_some(Length::Pixels(pixels))
    }
}

fn size(value: &str) -> Option<BufferSize> {
    let mut words = value.split_whitespace();
    let size = [length(words.next()?)?, length(words.next()?)?];
    words.next().is_none().then_some(size)
}

fn flip(value: &str) -> Option<bool> {
    match value {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

impl Overrides {
    /// Reads the plan's `properties`: conditions are resolved already.
    pub fn parse(properties: &Value) -> Self {
        let mut result = Self::default();
        for (key, value) in properties.as_object().into_iter().flatten() {
            let Some(value) = value.as_str() else {
                continue;
            };
            let known = if let Some(rest) = key.strip_prefix("blend.") {
                let place = match rest.split_once('.') {
                    None => Some((rest.to_owned(), None)),
                    Some((program, buffer)) => {
                        target(buffer).map(|buffer| (program.to_owned(), Some(buffer)))
                    }
                };
                place
                    .zip(blend(value))
                    .map(|(place, blend)| _ = result.blends.insert(place, blend))
            } else if let Some(program) = key.strip_prefix("scale.") {
                viewport(value).map(|view| _ = result.scales.insert(program.to_owned(), view))
            } else if let Some(rest) = key.strip_prefix("flip.") {
                rest.split_once('.')
                    .and_then(|(program, buffer)| Some((program.to_owned(), color_slot(buffer)?)))
                    .zip(flip(value))
                    .map(|(place, flip)| _ = result.flips.insert(place, flip))
            } else if let Some(buffer) = key.strip_prefix("size.buffer.") {
                color_slot(buffer)
                    .zip(size(value))
                    .map(|(index, size)| _ = result.sizes.insert(index, size))
            } else {
                continue;
            };
            if known.is_none() {
                result
                    .notes
                    .push(format!("{key}={value} is not understood"));
            }
        }
        result
    }

    /// What `blend.` says of one buffer a program draws to. `directory` is the
    /// dimension's folder, which an entry may name: `world-1/composite`.
    pub fn blend(&self, directory: &str, program: &str, buffer: &str) -> Option<Blend> {
        let buffer = target(buffer);
        named(directory, program).into_iter().find_map(|name| {
            self.blends
                .get(&(name.clone(), buffer.clone()))
                .or_else(|| self.blends.get(&(name, None)))
                .copied()
        })
    }

    pub fn viewport(&self, directory: &str, program: &str) -> Option<Viewport> {
        named(directory, program)
            .iter()
            .find_map(|name| self.scales.get(name))
            .copied()
    }

    pub fn flip(&self, directory: &str, program: &str, buffer: usize) -> Option<bool> {
        named(directory, program)
            .into_iter()
            .find_map(|name| self.flips.get(&(name, buffer)))
            .copied()
    }
}

/// The names an entry may give a program, the narrower first.
fn named(directory: &str, program: &str) -> [String; 2] {
    [format!("{directory}/{program}"), program.to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wgpu::BlendFactor::*;

    #[test]
    fn entries_follow_the_loaders_syntax() {
        let overrides = Overrides::parse(&json!({
            "clouds": "off",
            "blend.gbuffers_water": "off",
            "blend.gbuffers_water.gaux1": "ONE ONE ZERO ONE",
            "blend.world-1/gbuffers_water": "DST_COLOR ZERO ONE ZERO",
            "blend.shadow.shadowcolor1": "off",
            "scale.composite": "0.5",
            "scale.composite1": "0.25 0.5 0.25",
            "flip.composite.composite": "false",
            "flip.composite_pre.colortex9": "true",
            "size.buffer.colortex4": "256 128",
            "size.buffer.gaux2": "0.5 1.0",
        }));
        assert_eq!(overrides.notes, Vec::<String>::new());
        let factors = |blend: Option<Blend>| {
            blend.unwrap().map(|state| {
                [
                    state.color.src_factor,
                    state.color.dst_factor,
                    state.alpha.src_factor,
                    state.alpha.dst_factor,
                ]
            })
        };
        let water = |directory, buffer| overrides.blend(directory, "gbuffers_water", buffer);
        assert_eq!(factors(water("", "colortex0")), None);
        assert_eq!(factors(water("", "colortex4")), Some([One, One, Zero, One]));
        assert_eq!(
            factors(water("world-1", "colortex4")),
            Some([Dst, Zero, One, Zero])
        );
        assert!(
            overrides
                .blend("", "gbuffers_terrain", "colortex0")
                .is_none()
        );
        assert!(overrides.blend("", "shadow", "shadowcolor0").is_none());
        assert_eq!(factors(overrides.blend("", "shadow", "shadowcolor1")), None);
        assert_eq!(
            overrides.viewport("", "composite"),
            Some(Viewport {
                scale: 0.5,
                offset: [0.; 2]
            })
        );
        assert_eq!(
            overrides.viewport("world0", "composite1"),
            Some(Viewport {
                scale: 0.25,
                offset: [0.5, 0.25]
            })
        );
        assert_eq!(overrides.flip("", "composite", 3), Some(false));
        assert_eq!(overrides.flip("", "composite_pre", 9), Some(true));
        assert_eq!(overrides.flip("", "composite", 0), None);
        assert_eq!(
            overrides.sizes[&4].map(|side| side.pixels(1000)),
            [256, 128]
        );
        assert_eq!(
            overrides.sizes[&5].map(|side| side.pixels(1001)),
            [500, 1001]
        );
    }

    #[test]
    fn malformed_entries_are_named_and_change_nothing() {
        let entries = json!({
            "blend.composite": "ONE",
            "blend.composite.nowhere": "off",
            "scale.composite": "2.0",
            "scale.composite1": "0.5 0.5",
            "flip.composite": "true",
            "flip.composite.colortex0": "maybe",
            "size.buffer.colortex0": "0 64",
            "size.buffer.colortex99": "64 64",
        });
        let overrides = Overrides::parse(&entries);
        assert_eq!(overrides.notes.len(), entries.as_object().unwrap().len());
        assert!(overrides.blends.is_empty() && overrides.scales.is_empty());
        assert!(overrides.flips.is_empty() && overrides.sizes.is_empty());
    }
}
