//! The sky of a mod's own (`oxide.sky`): stars and lines fixed among them, which the game
//! turns with the sky, and sprites placed anew each frame: a sun, a moon with its phase,
//! planets, meteors. The script says where everything is; the meshes are built here and the
//! renderer draws them (`vs_mod_sky`), behind the terrain and the clouds as the game's own
//! sky is.
//!
//! Two frames are used. The equatorial one is the stars': a right ascension and a
//! declination, in degrees. The horizon one is the world's own axes, `y` up. The game's sun
//! rises at -Z, stands overhead and sets at +Z, turning about the X axis; with a latitude
//! the stars' pole is raised that far above the horizon at -X.

use glam::{Mat3, Vec3};

use crate::mesh::{Mesh, Vertex};

/// The stars and the lines a mod may fix in the sky, and the sprites it may place in a
/// frame.
pub const MAX_STARS: usize = 8192;
pub const MAX_LINES: usize = 1024;
pub const MAX_HAZE: usize = 1024;
pub const MAX_SPRITES: usize = 256;

/// The sky's pieces are drawn this far from the eye, as RenderGlobal draws its own.
const DISTANCE: f32 = 100.;
/// How wide a line among the stars is, in degrees, and how far short of its ends it stops.
const LINE_WIDTH: f32 = 0.1;
const LINE_GAP: f32 = 0.7;

/// What a vertex's `tile` holds besides the kind in its low four bits.
const FIXED: u32 = 1 << 4;
const SOLID: u32 = 1 << 5;
const ROUND: u32 = 1 << 6;
const MASK_ROUND: u32 = 1 << 7;

/// A star: where it is, how many degrees across it is drawn, and its light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    pub ra: f32,
    pub dec: f32,
    pub size: f32,
    pub color: [f32; 3],
}

/// What a mod fixes in the sky (`oxide.sky.set`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkySpec {
    /// Stars in the game's place; `None` leaves the game's own.
    pub stars: Option<Vec<Star>>,
    /// Patches of faint light among the stars, each a plain square as a star is, and
    /// steady: the Milky Way.
    pub haze: Vec<Star>,
    /// Lines from one place among the stars to another: two right ascensions and
    /// declinations each.
    pub lines: Vec<[f32; 4]>,
}

/// A place in the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Among the stars: right ascension and declination, in degrees.
    Equatorial(f32, f32),
    /// By the world's axes.
    Horizon(Vec3),
}

/// What a sprite is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texture {
    /// A point of light with a soft edge.
    Dot,
    /// A plain square, as the game's own stars are.
    Square,
    /// A disc with a clean edge.
    Disc,
    /// Light that fades from its centre.
    Glow,
    /// A trail: bright at its head, fading behind it.
    Streak,
    /// One of the game's own pictures, by its layer: the sun or the moon.
    Game(u8),
    /// A tile of the terrain atlas.
    Tile(u16),
}

impl Texture {
    fn bits(self) -> u32 {
        match self {
            Self::Dot => 0,
            Self::Square => 7,
            Self::Disc => 1,
            Self::Glow => 2,
            Self::Streak => 3,
            Self::Game(layer) => 4 | u32::from(layer) << 8,
            // The eight bits hold a tile of Beta's rows; the kind says it is of those below.
            Self::Tile(tile) => {
                let kind = if tile < 256 { 5 } else { LOW_TILE };
                kind | u32::from(tile % 256) << 8
            }
        }
    }
}

/// The kind of a line among the stars.
const LINE: u32 = 6;
/// The kind of a tile from the atlas's rows below Beta's.
const LOW_TILE: u32 = 8;

/// A shape that hides part of a sprite: the moon before the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mask {
    pub place: Place,
    /// Degrees across.
    pub size: f32,
    pub round: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub place: Place,
    /// Degrees across and up.
    pub width: f32,
    pub height: f32,
    /// Degrees it is turned, anticlockwise as the eye sees it.
    pub rotation: f32,
    /// The place its right-hand side points at, in place of `rotation`.
    pub toward: Option<Place>,
    pub texture: Texture,
    /// Red, green, blue and how strongly it is drawn.
    pub color: [f32; 4],
    /// It covers what is behind it; otherwise its light is added to the sky's.
    pub solid: bool,
    /// How much of the body is lit, from 0 to 1 with the lit side to the right, and on
    /// from 1 to 2 as it wanes with the lit side to the left; and how much of the sprite
    /// the body fills, from its centre.
    pub phase: Option<(f32, f32)>,
    /// How strongly the unlit part of the body is drawn beside the lit, from 0 to 1.
    pub dark: f32,
    /// The body is a disc and not a square.
    pub round: bool,
    pub mask: Option<Mask>,
}

/// What a mod draws in the sky for the time being (`oxide.sky.draw`).
#[derive(Clone, Debug, PartialEq)]
pub struct SkyFrame {
    /// How far the stars' pole is above the horizon, in degrees.
    pub latitude: f32,
    /// The right ascension overhead's meridian has, in degrees; `None` for the game's own
    /// turn of the sky.
    pub sidereal: Option<f32>,
    /// How bright the fixed stars are, from 0 to 1; `None` for the game's own.
    pub stars: Option<f32>,
    /// How much of its light a star loses as it twinkles, from 0 to 1.
    pub twinkle: f32,
    /// How strongly the lines are drawn, from 0 to 1, and their colour.
    pub lines: f32,
    pub line_color: [f32; 3],
    /// The game draws its own sun and moon.
    pub sun: bool,
    pub moon: bool,
    /// How much of their light the sky, the fog and the land under the sky lose.
    pub darkness: f32,
    /// Degrees the glow of sunrise and sunset is turned about the vertical.
    pub glow: f32,
    pub sprites: Vec<Sprite>,
}

impl Default for SkyFrame {
    fn default() -> Self {
        Self {
            latitude: 0.,
            sidereal: None,
            stars: None,
            twinkle: 0.,
            lines: 0.,
            line_color: [0.45, 0.6, 1.],
            sun: true,
            moon: true,
            darkness: 0.,
            glow: 0.,
            sprites: Vec::new(),
        }
    }
}

/// The direction of a place among the stars, in their own frame: x toward right ascension
/// 0 on the equator, z toward the pole.
pub fn equatorial(ra: f32, dec: f32) -> Vec3 {
    let (sin_ra, cos_ra) = ra.to_radians().sin_cos();
    let (sin_dec, cos_dec) = dec.to_radians().sin_cos();
    Vec3::new(cos_dec * cos_ra, cos_dec * sin_ra, sin_dec)
}

/// From the stars' frame to the world's, for a pole `latitude` degrees above the horizon
/// at -X and `sidereal` degrees of right ascension on the meridian.
#[cfg(test)]
pub use crate::sky::star_rotation as rotation;

fn vertex(
    position: Vec3,
    uv: [f32; 2],
    color: [f32; 4],
    phase: f32,
    bits: u32,
    low: [f32; 3],
) -> Vertex {
    Vertex {
        #[cfg(debug_assertions)]
        prism: Default::default(),
        position: (position * DISTANCE).to_array(),
        uv,
        tint: [color[0], color[1], color[2]],
        shade: color[3],
        mode: phase,
        tile: bits,
        position_low: low,
    }
}

const CORNERS: [[f32; 2]; 4] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];

fn indices(mesh: &mut Mesh) {
    let base = mesh.vertices.len() as u32 - 4;
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// The right and the up of a sprite facing the eye from `direction`, with `up` as near
/// `pole` as it can be.
fn basis(direction: Vec3, pole: Vec3) -> (Vec3, Vec3) {
    let mut right = direction.cross(pole);
    if right.length_squared() < 1e-8 {
        right = direction.cross(Vec3::X);
        if right.length_squared() < 1e-8 {
            right = direction.cross(Vec3::Z);
        }
    }
    let right = right.normalize();
    (right, right.cross(direction))
}

/// Half of `degrees` as a length on the plane a sprite lies in, one from the eye.
fn half(degrees: f32) -> f32 {
    (degrees.clamp(0., 120.) * 0.5).to_radians().tan()
}

impl SkySpec {
    /// The stars and the lines in the stars' own frame, for the renderer to turn.
    pub fn mesh(&self) -> Mesh {
        let mut mesh = Mesh::default();
        for line in &self.lines {
            let (from, to) = (equatorial(line[0], line[1]), equatorial(line[2], line[3]));
            let normal = from.cross(to);
            let length = from.angle_between(to).to_degrees();
            if normal.length_squared() < 1e-10 || length <= 0. {
                continue;
            }
            // A line stops short of the stars it joins.
            let gap = (LINE_GAP / length).min(0.2);
            let (start, end) = (
                from.lerp(to, gap).normalize(),
                from.lerp(to, 1. - gap).normalize(),
            );
            let side = normal.normalize() * half(LINE_WIDTH);
            for (place, across) in [(start, -1.), (start, 1.), (end, 1.), (end, -1.)] {
                mesh.vertices.push(vertex(
                    place + side * across,
                    [0., across],
                    [1.; 4],
                    -1.,
                    LINE | FIXED,
                    [0.; 3],
                ));
            }
            indices(&mut mesh);
        }
        for (index, patch) in self.haze.iter().enumerate() {
            let direction = equatorial(patch.ra, patch.dec);
            let (right, up) = basis(direction, Vec3::Z);
            let reach = half(patch.size);
            // Squares turned each its own way, as the stars are.
            let turn = (index as f32 * 0.618_034).fract() * std::f32::consts::FRAC_PI_2;
            let (sin, cos) = turn.sin_cos();
            let (right, up) = (right * cos + up * sin, up * cos - right * sin);
            for [u, v] in CORNERS {
                mesh.vertices.push(vertex(
                    direction + (right * u + up * v) * reach,
                    [u, v],
                    [patch.color[0], patch.color[1], patch.color[2], 1.],
                    -1.,
                    Texture::Square.bits() | FIXED,
                    // No seed: haze does not twinkle.
                    [-1., 0., 0.],
                ));
            }
            indices(&mut mesh);
        }
        for (index, star) in self.stars.iter().flatten().enumerate() {
            let direction = equatorial(star.ra, star.dec);
            let (right, up) = basis(direction, Vec3::Z);
            let reach = half(star.size);
            // Each star twinkles to its own time, and is a square turned its own way, as
            // RenderGlobal turns each of the game's.
            let seed = (index as f32 * 0.618_034).fract();
            let (sin, cos) = (seed * std::f32::consts::FRAC_PI_2).sin_cos();
            let (right, up) = (right * cos + up * sin, up * cos - right * sin);
            for [u, v] in CORNERS {
                mesh.vertices.push(vertex(
                    direction + (right * u + up * v) * reach,
                    [u, v],
                    [star.color[0], star.color[1], star.color[2], 1.],
                    -1.,
                    Texture::Square.bits() | FIXED,
                    [seed, 0., 0.],
                ));
            }
            indices(&mut mesh);
        }
        mesh
    }
}

impl SkyFrame {
    /// From the stars' frame to the world's; `angle` is the game's celestial angle in
    /// degrees, which turns the stars when the mod names no sidereal time.
    #[cfg(test)]
    pub fn rotation(&self, angle: f32) -> Mat3 {
        rotation(self.latitude, self.sidereal.unwrap_or(angle))
    }

    /// The frame as the renderer takes it.
    pub fn for_renderer(self: &std::sync::Arc<Self>) -> crate::renderer::ModSky {
        let frame = self.clone();
        crate::renderer::ModSky {
            latitude: self.latitude,
            sidereal: self.sidereal,
            stars: self.stars,
            twinkle: self.twinkle,
            lines: self.lines,
            line_color: self.line_color,
            sun: self.sun,
            moon: self.moon,
            darkness: self.darkness,
            glow: self.glow,
            sprites: std::sync::Arc::new(move |rotation| frame.mesh(rotation)),
        }
    }

    /// The sprites in the world's frame, in the order they were given.
    pub fn mesh(&self, rotation: Mat3) -> Mesh {
        let mut mesh = Mesh::default();
        let pole = rotation * Vec3::Z;
        let world = |place: Place| match place {
            Place::Equatorial(ra, dec) => rotation * equatorial(ra, dec),
            Place::Horizon(direction) => direction.normalize_or(Vec3::Y),
        };
        for sprite in self.sprites.iter().take(MAX_SPRITES) {
            let direction = world(sprite.place);
            let reference = match sprite.place {
                Place::Equatorial(..) => pole,
                Place::Horizon(_) => Vec3::Y,
            };
            let (mut right, mut up) = basis(direction, reference);
            let toward = sprite
                .toward
                .map(&world)
                .map(|target| target - direction * target.dot(direction))
                .filter(|across| across.length_squared() > 1e-10);
            if let Some(across) = toward {
                right = across.normalize();
                up = right.cross(direction);
            } else if sprite.rotation != 0. {
                let (sin, cos) = sprite.rotation.to_radians().sin_cos();
                (right, up) = (right * cos + up * sin, up * cos - right * sin);
            }
            let (width, height) = (half(sprite.width), half(sprite.height));
            if width <= 0. || height <= 0. {
                continue;
            }
            // A trail's head is at its place; the rest of it lies behind.
            let centre = if sprite.texture == Texture::Streak {
                direction - right * width
            } else {
                direction
            };
            let mut bits = sprite.texture.bits();
            bits |= if sprite.solid { SOLID } else { 0 };
            bits |= if sprite.round { ROUND } else { 0 };
            let mut phase = -1.;
            if let Some((lit, body)) = sprite.phase {
                phase = lit.clamp(0., 2.);
                bits |= ((body.clamp(0.01, 1.) * 255.).round() as u32) << 16;
                bits |= ((sprite.dark.clamp(0., 1.) * 255.).round() as u32) << 24;
            }
            // The mask in the sprite's own measure: its centre, and half its width.
            let mut low = [0.; 3];
            if let Some(mask) = sprite.mask {
                let place = world(mask.place);
                let facing = place.dot(direction);
                if facing > 0.2 {
                    let across = place / facing - direction;
                    low = [
                        across.dot(right) / width,
                        across.dot(up) / height,
                        half(mask.size) / width,
                    ];
                    bits |= if mask.round { MASK_ROUND } else { 0 };
                }
            }
            for [u, v] in CORNERS {
                mesh.vertices.push(vertex(
                    centre + right * (u * width) + up * (v * height),
                    [u, v],
                    sprite.color,
                    phase,
                    bits,
                    low,
                ));
            }
            indices(&mut mesh);
        }
        mesh
    }
}

#[cfg(test)]
pub mod tests;
