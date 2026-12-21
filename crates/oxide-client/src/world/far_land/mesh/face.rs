//! A face of the land in 12 bytes, as it is held on the GPU. Every corner of it is had again
//! from these, to the bit (`LodFace::corners`, and `lod_face.wgsl` for the shaders): where it
//! lies follows from which way it looks, and its shades are few enough to be numbered.

use bytemuck::{Pod, Zeroable};

use super::{
    EAST, EAST_WEST, IS_CURTAIN, IS_PLANT, IS_SKIRT, NORTH_SOUTH, SHADED, TIERED, TOP,
    UNDERSIDE, WEST, byte, corner, drowned,
};
#[cfg(test)]
use super::{LodVertex, NORTH, SOUTH};

/// What a face is, beside which way it looks.
const PLAIN: u32 = 0;
const SKIRT: u32 = 1;
const PLANT: u32 = 2;
const CURTAIN: u32 = 3;
/// Of a level one, that it is water's: its tint is then its bed's tile and its depth.
const WATER: u32 = 1;

/// The steps a tint has (`columns::bytes`).
const TINTS: u32 = 63;

/// Three words. The first is which way it looks (3 bits), what it is (2), the plane a side
/// lies in or a level one's least x (7), the least place along the plane or its least z (6),
/// how far it goes from there less one (6), and for a level one how far along x (6). The
/// second is its least height and its greatest (14 each) and its light (4). The third is its
/// tile (8) and its tint (18). The shades have what is left: a level one's, four of the first
/// sixteen, are where its greatest height would be and in the first word's top bits; another's
/// bottom and top are in the first word's top eight bits and the third's top six.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct LodFace(pub [u32; 3]);

/// Every shade a face can have, numbered: those of level faces are the first sixteen.
pub fn shades() -> &'static [u8; 128] {
    static SHADES: std::sync::OnceLock<[u8; 128]> = std::sync::OnceLock::new();
    SHADES.get_or_init(|| {
        let mut all: Vec<u8> = Vec::new();
        let mut add = |shade: f32| {
            if !all.contains(&byte(shade)) {
                all.push(byte(shade));
            }
        };
        let lights = [TOP, TIERED, SHADED];
        for lit in lights {
            for opaque in 0..=3 {
                add(lit * corner(opaque));
            }
        }
        add(UNDERSIDE);
        for way in [EAST_WEST, NORTH_SOUTH] {
            for lit in lights {
                let shade = way * lit;
                add(shade);
                add(shade * corner(2));
                add(shade * drowned(1));
            }
            for depth in 0..=5 {
                add(way * drowned(depth));
            }
        }
        for depth in 0..=5 {
            add(drowned(depth));
        }
        let mut table = [0; 128];
        table[..all.len()].copy_from_slice(&all);
        table
    })
}

/// A shade's number; the nearest one's if it is none of them, which no face of the mesher's
/// is (`every_face_is_had_again_to_the_bit`).
fn number(shade: u8) -> u32 {
    static NUMBERS: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let numbers = NUMBERS.get_or_init(|| {
        std::array::from_fn(|shade| {
            let off = |&at: &usize| usize::from(shades()[at]).abs_diff(shade);
            (0..128).min_by_key(off).expect("there are shades") as u8
        })
    });
    u32::from(numbers[usize::from(shade)])
}

impl LodFace {
    /// From its corners as `tile_mesh` has them, each along x, up in `STEPS` and along z.
    pub(super) fn pack(
        corners: [[i32; 3]; 4],
        tile: u8,
        [red, green, blue, light]: [u8; 4],
        shade: [u8; 4],
        way: u8,
        last: u8,
    ) -> Self {
        let word = |value: i32| value as u32;
        let [a, _, c, _] = corners;
        let level = matches!(way, super::UP | super::DOWN);
        let steps = |value: u8| (u32::from(value) * TINTS + 127) / 255;
        let mut tint = steps(red) | steps(green) << 6 | steps(blue) << 12;
        let mut kind = match last {
            IS_SKIRT => SKIRT,
            IS_PLANT => PLANT,
            IS_CURTAIN => CURTAIN,
            _ => PLAIN,
        };
        // The plane it lies in, the least along it, and how far it goes.
        let (plane, least, far);
        let shades = shade.map(number);
        let (mut first, mut second, mut third) = (0, 0, 0);
        if level {
            (plane, least, far) = (a[0], a[2], c[2] - a[2] - 1);
            if last > 0 {
                kind = WATER;
                tint = u32::from(red) | u32::from(last) << 8;
            }
            let [a, b, c, d] = shades.map(|shade| shade & 15);
            let both = a | b << 4 | c << 8 | d << 12;
            first |= word(corners[2][0] - corners[0][0] - 1) << 24 | (both >> 14) << 30;
            second |= (both & 0x3FFF) << 14;
        } else {
            if kind == PLANT {
                // From one corner of its cell to the other, one way or the other.
                (plane, least) = (a[0].min(c[0]), a[2]);
                far = i32::from(a[0] > c[0]);
            } else if matches!(way, WEST | EAST) {
                (plane, least) = (a[0], a[2].min(c[2]));
                far = (a[2] - c[2]).abs() - 1;
            } else {
                (plane, least) = (a[2], a[0].min(c[0]));
                far = (a[0] - c[0]).abs() - 1;
            }
            let both = shades[0] | shades[2] << 7;
            first |= (both & 255) << 24;
            second |= word(c[1]) << 14;
            third |= (both >> 8) << 26;
        }
        first |= u32::from(way) | kind << 3 | word(plane) << 5 | word(least) << 12;
        first |= word(far) << 18;
        second |= word(a[1]) | u32::from(light) << 28;
        third |= u32::from(tile) | tint << 8;
        Self([first, second, third])
    }

    /// Its corners again: what the shader does (`lod_face.wgsl`).
    #[cfg(test)]
    pub fn corners(self) -> [LodVertex; 4] {
        let [first, second, third] = self.0;
        let bits = |word: u32, from: u32, count: u32| word >> from & ((1 << count) - 1);
        let (way, kind) = (bits(first, 0, 3) as u8, bits(first, 3, 2));
        let (plane, least) = (bits(first, 5, 7), bits(first, 12, 6));
        let far = bits(first, 18, 6);
        let low = bits(second, 0, 14);
        let light = bits(second, 28, 4) as u8;
        let tile = bits(third, 0, 8) as u8;
        let tint = bits(third, 8, 18);
        let step = |from| (bits(tint, from, 6) * 255 / TINTS) as u8;
        let mut tints = [step(0), step(6), step(12), light];
        let (places, shade, last): ([[u32; 3]; 4], [u32; 4], u8);
        if matches!(way, super::UP | super::DOWN) {
            let (x1, z1) = (plane + bits(first, 24, 6) + 1, least + far + 1);
            places = [
                [plane, low, least],
                [plane, low, z1],
                [x1, low, z1],
                [x1, low, least],
            ];
            let both = bits(second, 14, 14) | first >> 30 << 14;
            shade = [0, 4, 8, 12].map(|from| bits(both, from, 4));
            last = if kind == WATER {
                tints = [bits(tint, 0, 8) as u8, 0, 0, light];
                bits(tint, 8, 4) as u8
            } else {
                0
            };
        } else {
            let high = bits(second, 14, 14);
            let both = first >> 24 | third >> 26 << 8;
            let (dark, bright) = (bits(both, 0, 7), bits(both, 7, 7));
            shade = [dark, dark, bright, bright];
            last = [0, IS_SKIRT, IS_PLANT, IS_CURTAIN][kind as usize];
            let end = least + far + 1;
            // Where its first two corners are along x and z; the others are over them.
            let ([x0, z0], [x1, z1]) = match way {
                _ if kind == PLANT => ([plane + far, least], [plane + 1 - far, least + 1]),
                WEST => ([plane, least], [plane, end]),
                EAST => ([plane, end], [plane, least]),
                NORTH => ([end, plane], [least, plane]),
                _ => ([least, plane], [end, plane]),
            };
            places = [[x0, low, z0], [x1, low, z1], [x1, high, z1], [x0, high, z0]];
        }
        debug_assert!(way <= SOUTH || way == super::DOWN);
        std::array::from_fn(|at| {
            let [x, y, z] = places[at];
            let [low, high] = (y as u16).to_le_bytes();
            LodVertex {
                position: [x as u8, z as u8, low, high],
                tint: tints,
                info: [tile, shades()[shade[at] as usize], way, last],
            }
        })
    }
}

/// That a face's corners are had again from it to the bit: asked of every face a test makes.
#[cfg(test)]
pub(super) fn check(
    face: LodFace,
    corners: [[i32; 3]; 4],
    tile: u8,
    tint: [u8; 4],
    shade: [u8; 4],
    way: u8,
    last: u8,
) {
    let wanted = std::array::from_fn(|at| {
        let [x, y, z] = corners[at];
        let [low, high] = (y as u16).to_le_bytes();
        LodVertex {
            position: [x as u8, z as u8, low, high],
            tint,
            info: [tile, shade[at], way, last],
        }
    });
    assert_eq!(face.corners(), wanted, "{face:x?}");
}
