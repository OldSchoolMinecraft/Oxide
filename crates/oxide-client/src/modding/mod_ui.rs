//! What a mod draws. A draw callback fills a list of plain vertices, grouped into batches by
//! what they are drawn with; the renderer draws the batches with a pipeline of its own, so
//! nothing a mod draws reaches the game's meshes or changes state for anything else.
//!
//! A list keeps a transform (as OpenGL's matrix stack: translate, rotate, scale, push and
//! pop) and at most one mask, an image whose solid or clear parts hide what is drawn. Both
//! are applied here, on the CPU: a vertex carries its final place and its place in the mask.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};

use crate::{hud::Builder, mesh::Mesh};

/// The vertices one mod may draw in a frame, in each of its lists; more is left out.
pub const MAX_VERTICES: usize = 20_000;
/// One call draws at most this many characters.
pub const MAX_TEXT: usize = 256;
/// The batches (changes of image, filter or mask) one mod may draw in a frame.
pub const MAX_BATCHES: usize = 256;
/// How deep `push` may go, and clips one inside another.
pub const MAX_TRANSFORMS: usize = 32;
pub const MAX_CLIPS: usize = 16;
/// The game's own sheets are known by the host texture ids from here up: `GAME_SHEET` plus a
/// layer of its GUI sheets, or the terrain atlas, `TERRAIN_SHEET`.
pub const GAME_SHEET: u32 = u32::MAX - 63;
pub const TERRAIN_SHEET: u32 = u32::MAX;
/// The players' skins, by the layer the renderer holds each in, are the ids from here up; the
/// texture pack's own skin, for a player whose skin has not come, is the last.
pub const PLAYER_SHEET: u32 = GAME_SHEET - 1024;
pub const DEFAULT_SKIN: u32 = GAME_SHEET - 1;
/// The game's font is this layer of its GUI sheets.
const FONT_LAYER: u32 = 3;
/// Far enough off any screen is the same as off it.
const FAR: f32 = 65536.;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    /// GUI units from the window's top left.
    pub position: [f32; 2],
    pub uv: [f32; 2],
    /// Where the vertex is in the mask's image, 0 to 1 across it.
    pub mask: [f32; 2],
    /// Red, green, blue and alpha.
    pub color: [u8; 4],
    /// `MASK_CLEAR` or `MASK_SOLID` when the batch has a mask.
    pub flags: u32,
}

/// Drawn only where the mask's image is clear.
pub const MASK_CLEAR: u32 = 1;
/// Drawn only where the mask's image is solid.
pub const MASK_SOLID: u32 = 2;
/// Drawn with `Filter::Sharp`; beside either of the masks' flags.
pub const SHARP: u32 = 4;

/// How an image is drawn between its texels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// The nearest one alone.
    #[default]
    Nearest,
    /// Each runs into the next.
    Linear,
    /// Each is one flat colour, and only the pixel at its edge is a mix: smooth however the
    /// image is turned or moved, and no blur however large it is drawn.
    Sharp,
}

impl Filter {
    /// Whether the card's own smoothing is on for it.
    pub fn linear(self) -> bool {
        self != Self::Nearest
    }
}

/// What a batch's colour is multiplied with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Nothing: a plain colour.
    White,
    /// A layer of the game's GUI sheets: its font, or a page of the Unicode glyphs.
    Font(u32),
    /// One of the host's textures, by its id: a mod's image or map.
    Texture(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Material {
    pub source: Source,
    /// Smoothed between texels, rather than the nearest one.
    pub linear: bool,
    /// The host texture whose alpha masks the batch.
    pub mask: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub material: Material,
    pub indices: Range<u32>,
}

/// `x' = a x + c y + tx`, `y' = b x + d y + ty`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    tx: f32,
    ty: f32,
}

impl Affine {
    const IDENTITY: Self = Self {
        a: 1.,
        b: 0.,
        c: 0.,
        d: 1.,
        tx: 0.,
        ty: 0.,
    };

    fn apply(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        ]
    }

    /// `self` after `first`: what OpenGL does to its matrix when one more is applied.
    fn after(self, first: Self) -> Self {
        Self {
            a: self.a * first.a + self.c * first.b,
            b: self.b * first.a + self.d * first.b,
            c: self.a * first.c + self.c * first.d,
            d: self.b * first.c + self.d * first.d,
            tx: self.a * first.tx + self.c * first.ty + self.tx,
            ty: self.b * first.tx + self.d * first.ty + self.ty,
        }
    }

    fn inverse(self) -> Option<Self> {
        let determinant = self.a * self.d - self.b * self.c;
        if !determinant.is_finite() || determinant.abs() < 1e-12 {
            return None;
        }
        let (a, b, c, d) = (
            self.d / determinant,
            -self.b / determinant,
            -self.c / determinant,
            self.a / determinant,
        );
        Some(Self {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + c * self.ty),
            ty: -(b * self.tx + d * self.ty),
        })
    }

    fn finite(self) -> bool {
        [self.a, self.b, self.c, self.d, self.tx, self.ty]
            .iter()
            .all(|v| v.is_finite())
    }
}

#[derive(Clone, Copy, Debug)]
struct Mask {
    texture: u32,
    /// From GUI units to the mask image's 0 to 1.
    place: Affine,
    flag: u32,
}

/// A texture a mod draws with: one of the host's, and how it is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub texture: u32,
    pub filter: Filter,
}

/// A font of a mod's own: a sheet of letters in cells of one size, each as wide as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub image: Image,
    /// How high a line of it is, in GUI units.
    pub height: f32,
    /// Each letter's part of the sheet (left, top, right, bottom, from 0 to 1), how wide
    /// that is in GUI units, and how far on the next one begins.
    pub letters: std::collections::BTreeMap<char, ([f32; 4], f32, f32)>,
}

impl Font {
    /// The letters of `text` as they are drawn, and the colour a `§` code before each gave.
    /// A letter the font lacks is its `?`, or nothing.
    fn lay(&self, text: &str, mut each: impl FnMut(f32, [f32; 4], f32, Option<u32>)) -> f32 {
        let (mut x, mut color) = (0., None);
        let mut letters = text.chars().filter(|c| !c.is_control()).take(MAX_TEXT);
        while let Some(letter) = letters.next() {
            if letter == '§' {
                if let Some(code) = letters.next().and_then(|code| code.to_digit(16)) {
                    color = Some(code_color(code));
                }
                continue;
            }
            let Some((part, width, step)) =
                self.letters.get(&letter).or_else(|| self.letters.get(&'?'))
            else {
                continue;
            };
            each(x, *part, *width, color);
            x += step;
        }
        x
    }

    pub fn measure(&self, text: &str) -> f32 {
        self.lay(text, |_, _, _, _| {})
    }
}

/// FontRenderer's sixteen colours.
fn code_color(code: u32) -> u32 {
    let bright = (code >> 3 & 1) * 85;
    let channel = |bit: u32| (code >> bit & 1) * 170 + bright;
    let red = channel(2) + if code == 6 { 85 } else { 0 };
    red << 16 | channel(1) << 8 | channel(0)
}

#[derive(Debug)]
pub struct DrawList {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<Batch>,
    transform: Affine,
    stack: Vec<Affine>,
    mask: Option<Mask>,
    /// The sides of the areas drawing is held to: what lies where `a x + b y + c` is below 0
    /// for any of them is cut off. Four to an area, one area inside another.
    clips: Vec<[f32; 3]>,
    /// A call was left out this frame because the list was full.
    pub overflowed: bool,
}

impl Default for DrawList {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            batches: Vec::new(),
            transform: Affine::IDENTITY,
            stack: Vec::new(),
            mask: None,
            clips: Vec::new(),
            overflowed: false,
        }
    }
}

/// `0xRRGGBB` and an alpha from 0 to 1 as a vertex's bytes.
pub fn color(rgb: u32, alpha: f32) -> [u8; 4] {
    let alpha = if alpha.is_finite() {
        alpha.clamp(0., 1.)
    } else {
        1.
    };
    [
        (rgb >> 16) as u8,
        (rgb >> 8) as u8,
        rgb as u8,
        (alpha * 255.).round() as u8,
    ]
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
    /// Empties the list for a new frame: no drawing, no transform, no mask.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.transform = Affine::IDENTITY;
        self.stack.clear();
        self.mask = None;
        self.clips.clear();
        self.overflowed = false;
    }

    /// Holds what is drawn next to a rectangle, as the transform places it now, inside the
    /// area it is held to already. False if they are nested too deeply.
    pub fn clip(&mut self, [x, y, width, height]: [f32; 4]) -> bool {
        if self.clips.len() >= MAX_CLIPS * 4 {
            return false;
        }
        let corners = [
            [x, y],
            [x + width, y],
            [x + width, y + height],
            [x, y + height],
        ]
        .map(|corner| self.transform.apply(corner));
        // Round the shape one way or the other, by how the transform turns it.
        let area: f32 = (0..4)
            .map(|at| {
                let ([ax, ay], [bx, by]) = (corners[at], corners[(at + 1) % 4]);
                ax * by - bx * ay
            })
            .sum();
        if !area.is_finite() || area.abs() < 1e-6 {
            // Nothing is inside it.
            self.clips.extend([[0., 0., -1.]; 4]);
            return true;
        }
        let way = area.signum();
        for at in 0..4 {
            let ([ax, ay], [bx, by]) = (corners[at], corners[(at + 1) % 4]);
            let (nx, ny) = ((ay - by) * way, (bx - ax) * way);
            self.clips.push([nx, ny, -(nx * ax + ny * ay)]);
        }
        true
    }

    /// Ends the innermost area. False if there is none.
    pub fn unclip(&mut self) -> bool {
        let left = self.clips.len().saturating_sub(4);
        let had = !self.clips.is_empty();
        self.clips.truncate(left);
        had
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Remembers the transform, for `pop` to bring back. False if it is nested too deeply.
    pub fn push(&mut self) -> bool {
        if self.stack.len() >= MAX_TRANSFORMS {
            return false;
        }
        self.stack.push(self.transform);
        true
    }

    /// Brings back the transform the matching `push` remembered. False if there was none.
    pub fn pop(&mut self) -> bool {
        match self.stack.pop() {
            Some(transform) => {
                self.transform = transform;
                true
            }
            None => false,
        }
    }

    fn apply(&mut self, next: Affine) {
        let combined = self.transform.after(next);
        if combined.finite() {
            self.transform = combined;
        }
    }

    /// The transform as a new list has it, the mask left as it is.
    #[cfg(test)]
    fn clear_transform_for_test(&mut self) {
        self.transform = Affine::IDENTITY;
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        self.apply(Affine {
            tx: x,
            ty: y,
            ..Affine::IDENTITY
        });
    }

    /// Turns what is drawn next about the origin, as `glRotatef(degrees, 0, 0, 1)` does:
    /// clockwise on the screen for a positive angle.
    pub fn rotate(&mut self, degrees: f32) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.apply(Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            tx: 0.,
            ty: 0.,
        });
    }

    pub fn scale(&mut self, x: f32, y: f32) {
        self.apply(Affine {
            a: x,
            d: y,
            ..Affine::IDENTITY
        });
    }

    /// Hides what is drawn next by `texture`'s alpha over `rect` (as the transform places
    /// it now): shown only where the image is solid, or only where it is clear. Outside the
    /// rectangle counts as clear.
    pub fn set_mask(&mut self, texture: u32, rect: [f32; 4], solid: bool) {
        let [x, y, width, height] = rect;
        let to_gui = self.transform.after(Affine {
            a: width,
            b: 0.,
            c: 0.,
            d: height,
            tx: x,
            ty: y,
        });
        self.mask = to_gui
            .inverse()
            .filter(|place| place.finite())
            .map(|place| Mask {
                texture,
                place,
                flag: if solid { MASK_SOLID } else { MASK_CLEAR },
            });
    }

    pub fn clear_mask(&mut self) {
        self.mask = None;
    }

    /// Makes room for `quads` quads drawn with `source`, and returns the material's batch
    /// ready to take them. False if the list is full.
    fn room(&mut self, quads: usize, source: Source, linear: bool) -> bool {
        if self.vertices.len() + quads * 4 > MAX_VERTICES {
            self.overflowed = true;
            return false;
        }
        let material = Material {
            source,
            linear,
            mask: self.mask.map(|mask| mask.texture),
        };
        if self
            .batches
            .last()
            .is_none_or(|batch| batch.material != material)
        {
            if self.batches.len() >= MAX_BATCHES {
                self.overflowed = true;
                return false;
            }
            let start = self.indices.len() as u32;
            self.batches.push(Batch {
                material,
                indices: start..start,
            });
        }
        true
    }

    /// Adds a quad to the last batch. The corners go round the shape: place, then uv.
    /// `look` is what its vertices' flags say beside the mask's.
    fn emit(&mut self, corners: [([f32; 2], [f32; 2]); 4], color: [u8; 4], look: u32) {
        let base = self.vertices.len() as u32;
        let (place, flags) = self
            .mask
            .map_or((Affine::IDENTITY, 0), |mask| (mask.place, mask.flag));
        let placed = corners.map(|(position, uv)| {
            (
                self.transform.apply(position).map(|v| v.clamp(-FAR, FAR)),
                uv,
            )
        });
        if !self.clips.is_empty() {
            let shape = cut(&placed, &self.clips);
            if shape.len() < 3 {
                return;
            }
            if self.vertices.len() + shape.len() > MAX_VERTICES {
                self.overflowed = true;
                return;
            }
            for (position, uv) in &shape {
                self.vertices.push(Vertex {
                    position: *position,
                    uv: *uv,
                    mask: if flags == 0 {
                        [0.; 2]
                    } else {
                        place.apply(*position)
                    },
                    color,
                    flags: flags | look,
                });
            }
            for corner in 1..shape.len() as u32 - 1 {
                self.indices
                    .extend([base, base + corner, base + corner + 1]);
            }
            if let Some(batch) = self.batches.last_mut() {
                batch.indices.end = self.indices.len() as u32;
            }
            return;
        }
        for (position, uv) in placed {
            self.vertices.push(Vertex {
                position,
                uv,
                mask: if flags == 0 {
                    [0.; 2]
                } else {
                    place.apply(position)
                },
                color,
                flags: flags | look,
            });
        }
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        if let Some(batch) = self.batches.last_mut() {
            batch.indices.end = self.indices.len() as u32;
        }
    }

    /// A filled rectangle in GUI units. Numbers that are not finite draw nothing.
    pub fn rect(&mut self, rect: [f32; 4], rgb: u32, alpha: f32) {
        if rect.iter().any(|v| !v.is_finite()) || !alpha.is_finite() {
            return;
        }
        let [x, y, w, h] = rect.map(|v| v.clamp(-FAR, FAR));
        if !self.room(1, Source::White, false) {
            return;
        }
        self.emit(
            [
                ([x, y + h], [0.; 2]),
                ([x + w, y + h], [0.; 2]),
                ([x + w, y], [0.; 2]),
                ([x, y], [0.; 2]),
            ],
            color(rgb, alpha),
            0,
        );
    }

    /// An image over a rectangle. `uv` is the part of it shown: left, top, right, bottom.
    pub fn image(&mut self, image: Image, rect: [f32; 4], uv: [f32; 4], rgb: u32, alpha: f32) {
        let [x, y, w, h] = rect;
        let [u0, v0, u1, v1] = uv;
        self.quad(
            Some(image),
            [
                [x, y + h, u0, v1],
                [x + w, y + h, u1, v1],
                [x + w, y, u1, v0],
                [x, y, u0, v0],
            ],
            rgb,
            alpha,
        );
    }

    /// An item's icon over a `size` square from `x`, `y`, as a slot shows it: a block that is
    /// a whole cube turned to show its top and two sides, anything else flat; with its count
    /// in the corner when there are more than one.
    pub fn item(
        &mut self,
        stack: crate::inventory::ItemStack,
        [x, y, size]: [f32; 3],
        alpha: f32,
        glyph_widths: &[u8; 256],
    ) {
        if ![x, y, size].iter().all(|v| v.is_finite()) || stack.id == 0 {
            return;
        }
        let terrain = Image {
            texture: TERRAIN_SHEET,
            filter: Filter::Nearest,
        };
        let pack = |tint: [f32; 3], shade: f32| {
            let channel = |c: f32| ((c * shade).clamp(0., 1.) * 255.).round() as u32;
            channel(tint[0]) << 16 | channel(tint[1]) << 8 | channel(tint[2])
        };
        let s = size / 16.;
        let block = u8::try_from(stack.id).ok();
        if let Some(id) = block.filter(|&id| {
            crate::registry::block(id).is_some()
                && crate::special_blocks::item_in_3d(id)
                && crate::mesh::plant(id, stack.damage as u8).is_none()
        }) {
            // RenderItem.drawItemIntoGui's cube, seen from above at the corner: its top, its
            // south face on the left and its east face on the right, darker.
            let p = |px: f32, py: f32| [x + px * s, y + py * s];
            let faces: [(usize, [[f32; 2]; 4], f32); 3] = [
                (2, [p(8., 1.), p(15., 4.5), p(8., 8.), p(1., 4.5)], 1.),
                (5, [p(1., 4.5), p(8., 8.), p(8., 15.5), p(1., 12.)], 0.8),
                (0, [p(8., 8.), p(15., 4.5), p(15., 12.), p(8., 15.5)], 0.6),
            ];
            for (face, corners, shade) in faces {
                let (tile, tint, _) =
                    crate::mesh::material(id, stack.damage as u8, &crate::mesh::FACES[face]);
                let uv = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
                    .map(|[u, v]| crate::assets::atlas_uv(u32::from(tile), u, v));
                self.quad(
                    Some(terrain),
                    std::array::from_fn(|at| {
                        [corners[at][0], corners[at][1], uv[at][0], uv[at][1]]
                    }),
                    pack(tint, shade),
                    alpha,
                );
            }
        } else {
            let tinted = block.and_then(|id| crate::mesh::plant(id, stack.damage as u8));
            let picture = match tinted {
                Some((tile, tint)) => Some((tile, true, tint)),
                None => crate::hud::item_picture(stack).map(|(tile, on_terrain)| {
                    let tint = match (block, on_terrain) {
                        (Some(id), true) => {
                            crate::mesh::material(id, stack.damage as u8, &crate::mesh::FACES[5]).1
                        }
                        _ => [1.; 3],
                    };
                    (tile, on_terrain, tint)
                }),
            };
            let Some((tile, on_terrain, tint)) = picture else {
                return;
            };
            let (image, [u0, v0], [u1, v1]) = if on_terrain {
                (
                    terrain,
                    crate::assets::atlas_uv(tile, 0., 0.),
                    crate::assets::atlas_uv(tile, 1., 1.),
                )
            } else {
                let corner = |d: f32| {
                    [
                        ((tile % 16) as f32 + d) / 16.,
                        ((tile / 16) as f32 + d) / 16.,
                    ]
                };
                (
                    Image {
                        texture: GAME_SHEET + 2,
                        filter: Filter::Nearest,
                    },
                    corner(0.),
                    corner(1.),
                )
            };
            self.image(
                image,
                [x, y, size, size],
                [u0, v0, u1, v1],
                pack(tint, 1.),
                alpha,
            );
        }
        if stack.count > 1 {
            let count = stack.count.to_string();
            let width = measure(&count, glyph_widths);
            self.text(
                &count,
                [x + 17. * s - width, y + 9. * s],
                0xFFFFFF,
                alpha,
                true,
                glyph_widths,
            );
        }
    }

    /// Four corners, each a place and a place in the image, in order round the shape. With
    /// no image the shape is filled with the colour.
    pub fn quad(&mut self, image: Option<Image>, corners: [[f32; 4]; 4], rgb: u32, alpha: f32) {
        if corners.iter().flatten().any(|v| !v.is_finite()) || !alpha.is_finite() {
            return;
        }
        let (source, filter) = match image {
            Some(image) => (Source::Texture(image.texture), image.filter),
            None => (Source::White, Filter::Nearest),
        };
        if !self.room(1, source, filter.linear()) {
            return;
        }
        self.emit(
            corners.map(|[x, y, u, v]| ([x.clamp(-FAR, FAR), y.clamp(-FAR, FAR)], [u, v])),
            color(rgb, alpha),
            if filter == Filter::Sharp { SHARP } else { 0 },
        );
    }

    /// A player's head, `size` units a side about `x`, `y`: the face of the skin the renderer
    /// holds in `layer` (`DEFAULT_SKIN` for the pack's), with the hat over it.
    pub fn head(&mut self, skin: u32, [x, y, size]: [f32; 3], alpha: f32) {
        let image = Image {
            texture: skin,
            filter: Filter::Nearest,
        };
        let rect = [x - size / 2., y - size / 2., size, size];
        for left in [8., 40.] {
            let part = [left, 8., left + 8., 16.].map(|v| v / 64.);
            self.image(image, rect, part, 0xFFFFFF, alpha);
        }
    }

    /// A line of text in a font of the mod's own.
    pub fn text_in(
        &mut self,
        font: &Font,
        text: &str,
        [x, y]: [f32; 2],
        rgb: u32,
        alpha: f32,
        shadow: bool,
    ) {
        for (offset, dark) in [(1., true), (0., false)] {
            if dark && !shadow {
                continue;
            }
            font.lay(text, |at, part, width, color| {
                let color = color.unwrap_or(rgb);
                // FontRenderer's shadow: a quarter of each channel.
                let color = if dark { (color & 0xFCFCFC) >> 2 } else { color };
                self.image(
                    font.image,
                    [x + at + offset, y + offset, width, font.height],
                    part,
                    color,
                    alpha,
                );
            });
        }
    }

    /// A line of text in the game's font, `§` colour codes included.
    pub fn text(
        &mut self,
        text: &str,
        at: [f32; 2],
        rgb: u32,
        alpha: f32,
        shadow: bool,
        glyph_widths: &[u8; 256],
    ) {
        if at.iter().any(|v| !v.is_finite()) || !alpha.is_finite() {
            return;
        }
        let text: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TEXT)
            .collect();
        if text.is_empty() {
            return;
        }
        let [x, y] = at.map(|v| v.clamp(-FAR, FAR));
        // The game's own text builder lays the glyphs out, so a mod's text is the HUD's.
        let mut builder = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths,
        };
        let tint = [16, 8, 0].map(|shift| f32::from((rgb >> shift) as u8) / 255.);
        if shadow {
            builder.text(&text, x, y, tint);
        } else {
            builder.text_plain(&text, x, y, tint);
        }
        let alpha = (alpha.clamp(0., 1.) * 255.).round() as u8;
        for glyph in builder.mesh.vertices.chunks_exact(4) {
            let layer = if glyph[0].mode == 55. {
                glyph[0].tile
            } else {
                FONT_LAYER
            };
            if !self.room(1, Source::Font(layer), false) {
                return;
            }
            let [r, g, b] = glyph[0]
                .tint
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            let corner = |i: usize| ([glyph[i].position[0], glyph[i].position[1]], glyph[i].uv);
            self.emit(
                [corner(0), corner(1), corner(2), corner(3)],
                [r, g, b, alpha],
                0,
            );
        }
    }
}

/// What is left of a shape inside every one of `sides`, its places on the image with it.
fn cut(shape: &[([f32; 2], [f32; 2])], sides: &[[f32; 3]]) -> Vec<([f32; 2], [f32; 2])> {
    let mut shape = shape.to_vec();
    for [a, b, c] in sides {
        let inside = |[x, y]: [f32; 2]| a * x + b * y + c;
        let mut kept = Vec::with_capacity(shape.len() + 1);
        for at in 0..shape.len() {
            let (from, to) = (shape[at], shape[(at + 1) % shape.len()]);
            let (here, there) = (inside(from.0), inside(to.0));
            if here >= 0. {
                kept.push(from);
            }
            if (here >= 0.) != (there >= 0.) {
                let share = here / (here - there);
                let between = |from: [f32; 2], to: [f32; 2]| {
                    [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share)
                };
                kept.push((between(from.0, to.0), between(from.1, to.1)));
            }
        }
        shape = kept;
        if shape.len() < 3 {
            break;
        }
    }
    shape
}

/// The game's font as flat quads: each letter's corners in GUI units with their places on
/// its sheet, the sheet's layer, and its colour with the shadow's and the `§` codes' in it.
pub fn letters(
    text: &str,
    rgb: u32,
    shadow: bool,
    glyph_widths: &[u8; 256],
    mut each: impl FnMut([([f32; 2], [f32; 2]); 4], u32, [u8; 3]),
) {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    let mut builder = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths,
    };
    let tint = [16, 8, 0].map(|shift| f32::from((rgb >> shift) as u8) / 255.);
    if shadow {
        builder.text(&text, 0., 0., tint);
    } else {
        builder.text_plain(&text, 0., 0., tint);
    }
    for glyph in builder.mesh.vertices.chunks_exact(4) {
        let layer = if glyph[0].mode == 55. {
            glyph[0].tile
        } else {
            FONT_LAYER
        };
        let corner = |i: usize| ([glyph[i].position[0], glyph[i].position[1]], glyph[i].uv);
        each(
            [corner(0), corner(1), corner(2), corner(3)],
            layer,
            glyph[0]
                .tint
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
        );
    }
}

/// Several lists as one, in the order they were added: what the renderer is given.
#[derive(Debug, Default)]
pub struct Composite {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<Batch>,
}

impl Composite {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn append(&mut self, list: &DrawList) {
        let vertex_base = self.vertices.len() as u32;
        let index_base = self.indices.len() as u32;
        self.vertices.extend_from_slice(&list.vertices);
        self.indices
            .extend(list.indices.iter().map(|index| index + vertex_base));
        for batch in &list.batches {
            let indices = batch.indices.start + index_base..batch.indices.end + index_base;
            match self.batches.last_mut() {
                Some(last)
                    if last.material == batch.material && last.indices.end == indices.start =>
                {
                    last.indices.end = indices.end;
                }
                _ => self.batches.push(Batch {
                    material: batch.material,
                    indices,
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests;
