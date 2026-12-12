//! What a mod draws on the HUD. A draw callback fills a list of plain shapes; the game turns
//! the lists into its own UI mesh, so nothing a mod draws reaches the renderer directly.
//!
//! This is the stopgap of the design's first phase: text and rectangles through the HUD's
//! own builder. The mod 2D pipeline (clipping, textures, fonts) replaces it.

use crate::{hud::Builder, mesh::Mesh};

/// The vertices one mod may draw in a frame; more is left out.
pub const MAX_VERTICES: usize = 20_000;
/// One call draws at most this many characters.
pub const MAX_TEXT: usize = 256;

#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Rect {
        rect: [f32; 4],
        color: [f32; 3],
        alpha: f32,
    },
    Text {
        text: String,
        at: [f32; 2],
        color: [f32; 3],
        shadow: bool,
    },
}

#[derive(Debug, Default)]
pub struct DrawList {
    shapes: Vec<Shape>,
    vertices: usize,
    /// A call was left out this frame because the list was full.
    pub overflowed: bool,
}

/// `0xRRGGBB` as the builder's colour.
pub fn color(rgb: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| f32::from((rgb >> shift) as u8) / 255.)
}

/// The width of `text` in GUI units, as the HUD draws it.
pub fn measure(text: &str, glyph_widths: &[u8; 256]) -> f32 {
    Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths,
    }
    .width(text)
}

impl DrawList {
    pub fn clear(&mut self) {
        self.shapes.clear();
        self.vertices = 0;
        self.overflowed = false;
    }

    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    fn room(&mut self, vertices: usize) -> bool {
        if self.vertices + vertices > MAX_VERTICES {
            self.overflowed = true;
            return false;
        }
        self.vertices += vertices;
        true
    }

    /// A filled rectangle in GUI units. Numbers that are not finite draw nothing.
    pub fn rect(&mut self, rect: [f32; 4], rgb: u32, alpha: f32) {
        if rect.iter().any(|v| !v.is_finite()) || !alpha.is_finite() || !self.room(4) {
            return;
        }
        // Far enough off any screen is the same as off it.
        let rect = rect.map(|v| v.clamp(-65536., 65536.));
        self.shapes.push(Shape::Rect {
            rect,
            color: color(rgb),
            alpha: alpha.clamp(0., 1.),
        });
    }

    /// A line of text in the game's font, `§` colour codes included.
    pub fn text(&mut self, text: &str, at: [f32; 2], rgb: u32, shadow: bool) {
        if at.iter().any(|v| !v.is_finite()) {
            return;
        }
        let text: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TEXT)
            .collect();
        let quads = text.chars().count() * if shadow { 2 } else { 1 };
        if text.is_empty() || !self.room(quads * 4) {
            return;
        }
        self.shapes.push(Shape::Text {
            text,
            at: at.map(|v| v.clamp(-65536., 65536.)),
            color: color(rgb),
            shadow,
        });
    }

    /// Adds the list to the HUD's mesh.
    pub fn append_to(&self, builder: &mut Builder<'_>) {
        for shape in &self.shapes {
            match shape {
                &Shape::Rect { rect, color, alpha } if alpha >= 1. => builder.solid(rect, color),
                &Shape::Rect { rect, color, alpha } => builder.alpha(rect, color, alpha),
                Shape::Text {
                    text,
                    at,
                    color,
                    shadow,
                } => {
                    if *shadow {
                        builder.text(text, at[0], at[1], *color);
                    } else {
                        builder.text_plain(text, at[0], at[1], *color);
                    }
                }
            }
        }
    }
}
