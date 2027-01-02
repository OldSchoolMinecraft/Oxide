//! What a mod draws in the world: lines, boxes, pictures, text and models, as plain vertices
//! about the frame's own eye. The renderer draws them in the scene, behind what is nearer
//! and in its fog, with a pipeline of their own.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};

use super::{
    mod_events::CameraView,
    mod_ui::{self, Image, MAX_BATCHES, Material, Source},
};

/// How far from the eye a mod may draw: past the furthest land.
const REACH: f64 = 4096.;
/// The corners a mod may draw in the world in one frame: a herd of its creatures and more.
pub const MAX_WORLD_VERTICES: usize = 80_000;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WorldVertex {
    /// From the frame's eye.
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// Red, green, blue and alpha.
    pub color: [u8; 4],
}

/// When in the scene a batch is drawn, and what it heeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pass {
    /// With the solid things: it hides what is behind it.
    Solid,
    /// After the water and the clouds, seen through.
    Clear,
    /// Last, over whatever is before it.
    Through,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldBatch {
    pub material: Material,
    pub pass: Pass,
    pub indices: Range<u32>,
}

/// How a shape is drawn: its colour, how much of it, and whether walls hide it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub rgb: u32,
    pub alpha: f32,
    pub through: bool,
}

impl Look {
    pub fn pass(self) -> Pass {
        if self.through {
            Pass::Through
        } else if self.alpha >= 1. {
            Pass::Solid
        } else {
            Pass::Clear
        }
    }
}

/// One corner: a place in the world and on the image.
pub type Corner = (DVec3, [f32; 2]);

/// One face of a model: its corners in blocks from the model's foot, each with its place on
/// the texture, and its shade.
pub type Face = ([(Vec3, [f32; 2]); 4], f32);

/// A model of the mod's, as it stands by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct StillModel {
    pub image: Image,
    pub faces: Vec<Face>,
}

#[derive(Debug, Default)]
pub struct WorldList {
    pub vertices: Vec<WorldVertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<WorldBatch>,
    eye: DVec3,
    /// The way to the right of the screen and to its top, as pictures face the camera.
    right: Vec3,
    up: Vec3,
    /// A call was left out this frame because the list was full.
    pub overflowed: bool,
    /// What is pushed now is drawn with; `None` when there is no room for another batch.
    open: Option<(Material, Pass)>,
}

impl WorldList {
    /// Empties the list for a frame drawn from `camera`.
    pub fn begin(&mut self, camera: Option<CameraView>) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.overflowed = false;
        let Some(camera) = camera else {
            return;
        };
        self.eye = camera.eye;
        let back = camera.matrix.inverse();
        let at = |x: f32, y: f32| {
            let point = back * glam::Vec4::new(x, y, 1., 1.);
            point.truncate() / point.w
        };
        let middle = at(0., 0.);
        self.right = (at(1., 0.) - middle).try_normalize().unwrap_or(Vec3::X);
        self.up = (at(0., 1.) - middle).try_normalize().unwrap_or(Vec3::Y);
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Four corners, in order round the shape.
    pub fn quad(&mut self, source: Source, linear: bool, corners: [Corner; 4], look: Look) {
        let places = corners.map(|(place, uv)| (place - self.eye, uv));
        if !look.alpha.is_finite() || !Self::sound(&places) {
            return;
        }
        let material = Material {
            source,
            linear,
            mask: None,
        };
        self.open = self.batch(material, look.pass());
        self.push(places, mod_ui::color(look.rgb, look.alpha));
    }

    /// Whether corners, from the eye, are places and near enough to draw.
    fn sound(places: &[Corner; 4]) -> bool {
        places.iter().all(|(place, uv)| {
            // What is no number is not within reach either.
            place.length_squared() <= REACH * REACH && uv[0].is_finite() && uv[1].is_finite()
        })
    }

    /// The batch what is pushed next goes to: the last one, or one more unless there are too
    /// many. It is made only when something is pushed.
    fn batch(&mut self, material: Material, pass: Pass) -> Option<(Material, Pass)> {
        let fits = (self.batches.last())
            .is_some_and(|batch| batch.material == material && batch.pass == pass);
        (fits || self.batches.len() < MAX_BATCHES).then_some((material, pass))
    }

    fn push(&mut self, places: [Corner; 4], color: [u8; 4]) {
        let Some((material, pass)) = self
            .open
            .filter(|_| self.vertices.len() + 4 <= MAX_WORLD_VERTICES)
        else {
            self.overflowed = true;
            return;
        };
        if !(self.batches.last())
            .is_some_and(|batch| batch.material == material && batch.pass == pass)
        {
            let start = self.indices.len() as u32;
            self.batches.push(WorldBatch {
                material,
                pass,
                indices: start..start,
            });
        }
        let base = self.vertices.len() as u32;
        self.vertices.extend(places.map(|(place, uv)| WorldVertex {
            position: place.as_vec3().to_array(),
            uv,
            color,
        }));
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        if let Some(batch) = self.batches.last_mut() {
            batch.indices.end = self.indices.len() as u32;
        }
    }

    /// A line `width` blocks wide, its flat side to the eye.
    pub fn line(&mut self, from: DVec3, to: DVec3, width: f32, look: Look) {
        let along = (to - from).as_vec3();
        let sight = ((from + to) * 0.5 - self.eye).as_vec3();
        let side = along
            .cross(sight)
            .try_normalize()
            .unwrap_or(self.right)
            .as_dvec3()
            * f64::from(width * 0.5);
        self.quad(
            Source::White,
            false,
            [from - side, to - side, to + side, from + side].map(|place| (place, [0.; 2])),
            look,
        );
    }

    /// The box between two corners: its six faces, or its twelve edges `width` wide.
    pub fn cuboid(&mut self, low: DVec3, high: DVec3, edges: Option<f32>, look: Look) {
        let corner = |n: usize| {
            DVec3::new(
                if n & 1 == 0 { low.x } else { high.x },
                if n & 2 == 0 { low.y } else { high.y },
                if n & 4 == 0 { low.z } else { high.z },
            )
        };
        match edges {
            Some(width) => {
                for from in 0..8 {
                    for axis in [1, 2, 4] {
                        if from & axis == 0 {
                            self.line(corner(from), corner(from | axis), width, look);
                        }
                    }
                }
            }
            None => {
                for face in [
                    [0, 1, 3, 2],
                    [4, 5, 7, 6],
                    [0, 1, 5, 4],
                    [2, 3, 7, 6],
                    [0, 2, 6, 4],
                    [1, 3, 7, 5],
                ] {
                    self.quad(
                        Source::White,
                        false,
                        face.map(|n| (corner(n), [0.; 2])),
                        look,
                    );
                }
            }
        }
    }

    /// A box between two corners wearing `image` on its six faces, once a block along each.
    /// Along its longest side it is made of pieces a block long, the last cut short. A box
    /// with no inside is not drawn.
    pub fn tiled(&mut self, image: Image, low: DVec3, high: DVec3, look: Look) {
        let size = high - low;
        if !(size.min_element() > 0. && size.max_element() <= REACH) {
            return;
        }
        let axis = (0..3).fold(
            0,
            |long, axis| {
                if size[axis] > size[long] { axis } else { long }
            },
        );
        let mut from = low;
        while from[axis] < high[axis] - 1e-6 {
            let mut to = high;
            to[axis] = (from[axis] + 1.).min(high[axis]);
            self.wrapped(image, from, to, look);
            from[axis] = to[axis];
        }
    }

    fn wrapped(&mut self, image: Image, a: DVec3, b: DVec3, look: Look) {
        let size = (b - a).as_vec3();
        let corner = |n: usize| {
            DVec3::new(
                if n & 1 == 0 { a.x } else { b.x },
                if n & 2 == 0 { a.y } else { b.y },
                if n & 4 == 0 { a.z } else { b.z },
            )
        };
        for (face, wide, high) in [
            ([0, 1, 3, 2], size.x, size.y),
            ([5, 4, 6, 7], size.x, size.y),
            ([4, 0, 2, 6], size.z, size.y),
            ([1, 5, 7, 3], size.z, size.y),
            ([2, 3, 7, 6], size.x, size.z),
            ([4, 5, 1, 0], size.x, size.z),
        ] {
            let uvs = [[0., high], [wide, high], [wide, 0.], [0., 0.]];
            self.quad(
                Source::Texture(image.texture),
                image.filter.linear(),
                std::array::from_fn(|n| (corner(face[n]), uvs[n])),
                look,
            );
        }
    }

    /// Where the frame is seen from.
    pub fn eye(&self) -> DVec3 {
        self.eye
    }

    /// A place `x` to the right of `center` and `y` above it, as the camera sees them.
    fn facing(&self, center: DVec3, x: f32, y: f32) -> DVec3 {
        center + (self.right * x + self.up * y).as_dvec3()
    }

    /// An item as it lies in the world, its middle at `center`, `size` blocks across: a
    /// block that is a whole cube as a little cube of it, anything else as its flat icon
    /// facing the camera, as Beta's EntityItem draws them.
    pub fn item(
        &mut self,
        stack: crate::inventory::ItemStack,
        center: DVec3,
        size: f32,
        look: Look,
    ) {
        if stack.id == 0 || !size.is_finite() {
            return;
        }
        let shaded = |tint: [f32; 3], shade: f32| {
            let channel = |shift: u32, c: f32| {
                ((look.rgb >> shift & 255) as f32 * (c * shade).clamp(0., 1.)).round() as u32
            };
            Look {
                rgb: channel(16, tint[0]) << 16 | channel(8, tint[1]) << 8 | channel(0, tint[2]),
                ..look
            }
        };
        let block = u8::try_from(stack.id).ok();
        if let Some(id) = block.filter(|&id| {
            crate::registry::block(id).is_some()
                && crate::special_blocks::item_in_3d(id)
                && crate::mesh::plant(id, stack.damage as u8).is_none()
        }) {
            let uvs = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
            for face in &crate::mesh::FACES {
                let (tile, tint, _) = crate::mesh::material(id, stack.damage as u8, face);
                let corners: [Corner; 4] = std::array::from_fn(|at| {
                    let c = face.corners[at];
                    let place = center
                        + (DVec3::new(f64::from(c[0]), f64::from(c[1]), f64::from(c[2]))
                            - DVec3::splat(0.5))
                            * f64::from(size);
                    let [u, v] = uvs[at];
                    (place, crate::assets::atlas_uv(u32::from(tile), u, v))
                });
                self.quad(
                    Source::Texture(super::mod_ui::TERRAIN_SHEET),
                    false,
                    corners,
                    shaded(tint, face.shade),
                );
            }
            return;
        }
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
        let (texture, [u0, v0], [u1, v1]) = if on_terrain {
            (
                super::mod_ui::TERRAIN_SHEET,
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
            (super::mod_ui::GAME_SHEET + 2, corner(0.), corner(1.))
        };
        self.billboard(
            Image {
                texture,
                filter: super::mod_ui::Filter::Nearest,
            },
            center,
            [size, size],
            [u0, v0, u1, v1],
            shaded(tint, 1.),
        );
    }

    /// A picture that faces the camera, its middle at `center`; `part` is left, top, right
    /// and bottom on the image.
    pub fn billboard(
        &mut self,
        image: Image,
        center: DVec3,
        [width, height]: [f32; 2],
        [u0, v0, u1, v1]: [f32; 4],
        look: Look,
    ) {
        let (w, h) = (width * 0.5, height * 0.5);
        let corners = [
            (self.facing(center, -w, -h), [u0, v1]),
            (self.facing(center, w, -h), [u1, v1]),
            (self.facing(center, w, h), [u1, v0]),
            (self.facing(center, -w, h), [u0, v0]),
        ];
        self.quad(
            Source::Texture(image.texture),
            image.filter.linear(),
            corners,
            look,
        );
    }

    /// A line of text that faces the camera, its middle at `center` and its letters `scale`
    /// blocks to the GUI unit.
    pub fn text(
        &mut self,
        text: &str,
        center: DVec3,
        scale: f32,
        shadow: bool,
        look: Look,
        glyph_widths: &[u8; 256],
    ) {
        let half = mod_ui::measure(text, glyph_widths) * 0.5;
        let mut letters = Vec::new();
        mod_ui::letters(
            text,
            look.rgb,
            shadow,
            glyph_widths,
            |corners, layer, rgb| {
                letters.push((corners, layer, rgb));
            },
        );
        // The shadow is drawn first and lies behind: a hair further from the eye.
        let behind = self.right.cross(self.up).as_dvec3() * -f64::from(scale) * 0.1;
        let plain = letters.len() / if shadow { 2 } else { 1 };
        for (index, (corners, layer, [r, g, b])) in letters.into_iter().enumerate() {
            let back = if shadow && index < plain {
                behind
            } else {
                DVec3::ZERO
            };
            let corners = corners.map(|([x, y], uv)| {
                (
                    self.facing(center, (x - half) * scale, (4. - y) * scale) + back,
                    uv,
                )
            });
            let look = Look {
                rgb: u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
                ..look
            };
            self.quad(Source::Font(layer), false, corners, look);
        }
    }

    /// A model's faces wearing `image`, standing at `foot`, turned and sized by `place`.
    pub fn faces(
        &mut self,
        image: Image,
        faces: &[Face],
        foot: DVec3,
        place: glam::Mat3,
        look: Look,
    ) {
        self.begin_faces(image, look);
        for (corners, shade) in faces {
            self.face(corners, *shade, foot, place, look);
        }
    }

    /// Before the faces (`face`) of a model wearing `image`.
    pub fn begin_faces(&mut self, image: Image, look: Look) {
        self.open = self.batch(
            Material {
                source: Source::Texture(image.texture),
                linear: image.filter.linear(),
                mask: None,
            },
            look.pass(),
        );
    }

    /// A cube of a model that stands at `foot`, after `begin_faces`.
    pub fn cube(
        &mut self,
        (corners, faces): crate::entity_mesh::HeldCube<'_>,
        foot: DVec3,
        place: glam::Mat3,
        look: Look,
    ) {
        if !look.alpha.is_finite() {
            return;
        }
        let corners = corners.map(|at| foot + (place * at).as_dvec3() - self.eye);
        for (quad, uvs, shade) in faces {
            let places = std::array::from_fn(|at| (corners[quad[at]], uvs[at]));
            if Self::sound(&places) {
                self.push(places, Self::shaded(look, shade));
            }
        }
    }

    /// The colour of a model's face of this shade.
    fn shaded(look: Look, shade: f32) -> [u8; 4] {
        let dim = |shift: u32| ((look.rgb >> shift & 255) as f32 * shade).min(255.) as u32;
        mod_ui::color(dim(16) << 16 | dim(8) << 8 | dim(0), look.alpha)
    }

    /// One face of a model that stands at `foot`, as `quad` would draw it.
    pub fn face(
        &mut self,
        corners: &[(Vec3, [f32; 2]); 4],
        shade: f32,
        foot: DVec3,
        place: glam::Mat3,
        look: Look,
    ) {
        let places = corners.map(|(at, uv)| (foot + (place * at).as_dvec3() - self.eye, uv));
        if look.alpha.is_finite() && Self::sound(&places) {
            self.push(places, Self::shaded(look, shade));
        }
    }
}

/// Several mods' lists as one, the batches of each pass together: what the renderer is
/// given.
#[derive(Debug, Default)]
pub struct WorldComposite {
    pub vertices: Vec<WorldVertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<WorldBatch>,
    /// The shapes each mod has standing.
    pub standing: Vec<super::mod_placed::Seen>,
}

impl WorldComposite {
    pub fn clear(&mut self) {
        self.standing.clear();
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
    }

    pub fn append(&mut self, list: &WorldList) {
        let (vertex, index) = (self.vertices.len() as u32, self.indices.len() as u32);
        self.vertices.extend_from_slice(&list.vertices);
        self.indices
            .extend(list.indices.iter().map(|corner| corner + vertex));
        self.batches
            .extend(list.batches.iter().map(|batch| WorldBatch {
                indices: batch.indices.start + index..batch.indices.end + index,
                ..batch.clone()
            }));
        // What is drawn with the same things is drawn in the order it was added.
        self.batches.sort_by_key(|batch| batch.pass);
    }
}

#[cfg(test)]
mod tests;
