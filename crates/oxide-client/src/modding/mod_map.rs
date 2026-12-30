//! Maps of the terrain for mods: a picture from above, one texel a block, drawn on a worker
//! thread into one of a mod's textures. The mod says where and how; it never reads the
//! blocks itself.
//!
//! The picture is Rei's Minimap's (v1.8 for Beta 1.7.3), block for block: its table of block
//! colours, its compositing of see-through blocks, its light table, its slope and height
//! shading, its biome tint and its cave view. `surface` and `cave` below follow
//! `ReiMinimap.surfaceCalc` and `caveCalc`. In the `pack` style the surface is drawn in the
//! texture pack's colours instead (`pack.rs`).

mod pack;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

pub use pack::TileColors;

use super::mod_events::MapRequest;
use crate::{biome::rgb, chunk::Chunk, terrain::Terrain};

/// What a block's colour is mixed with, or how it treats the block under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tint {
    None,
    Grass,
    Foliage,
    Pine,
    Birch,
    Redstone,
    Glass,
    Water,
}

#[derive(Clone, Copy, Debug)]
struct BlockColor {
    tint: Tint,
    alpha: f32,
    rgb: [f32; 3],
}

/// `BlockColor`'s table: block, metadata, 0xAARRGGBB and tint. A block with no entry for its
/// metadata takes metadata 0's, and one with none at all is not drawn.
const BLOCK_COLORS: &[(u8, u8, u32, Tint)] = &[
    (0, 0, 0x00FF00FF, Tint::None),
    (1, 0, 0xFF686868, Tint::None),
    (2, 0, 0xFF74B44A, Tint::Grass),
    (3, 0, 0xFF79553A, Tint::None),
    (4, 0, 0xFF959595, Tint::None),
    (5, 0, 0xFFBC9862, Tint::None),
    (6, 0, 0x6C436D12, Tint::None),
    (6, 1, 0x54323921, Tint::None),
    (6, 2, 0x6C759553, Tint::None),
    (7, 0, 0xFF333333, Tint::None),
    (8, 0, 0x8B2A5EFF, Tint::Water),
    (9, 0, 0x8B2A5EFF, Tint::Water),
    (10, 0, 0xFFD96514, Tint::None),
    (11, 0, 0xFFD96514, Tint::None),
    (12, 0, 0xFFDDD7A0, Tint::None),
    (13, 0, 0xFF897F7E, Tint::None),
    (14, 0, 0xFF908B7C, Tint::None),
    (15, 0, 0xFF88827F, Tint::None),
    (16, 0, 0xFF747373, Tint::None),
    (17, 0, 0xFF675132, Tint::None),
    (17, 1, 0xFF342919, Tint::None),
    (17, 2, 0xFFC8C29F, Tint::None),
    (18, 0, 0x9B164D0C, Tint::Foliage),
    (18, 1, 0x9B164D0C, Tint::Pine),
    (18, 2, 0x9B164D0C, Tint::Birch),
    (19, 0, 0xFFE5E54E, Tint::None),
    (20, 0, 0x40FFFFFF, Tint::Glass),
    (21, 0, 0xFF677087, Tint::None),
    (22, 0, 0xFF1D47A6, Tint::None),
    (23, 0, 0xFF585858, Tint::None),
    (24, 0, 0xFFDBD29F, Tint::None),
    (25, 0, 0xFF644432, Tint::None),
    (26, 0, 0xFF9F4545, Tint::None),
    (26, 1, 0xFF9F4545, Tint::None),
    (26, 2, 0xFF9F4545, Tint::None),
    (26, 3, 0xFF9F4545, Tint::None),
    (26, 4, 0xFF9F4545, Tint::None),
    (26, 5, 0xFF9F4545, Tint::None),
    (26, 6, 0xFF9F4545, Tint::None),
    (26, 7, 0xFF9F4545, Tint::None),
    (26, 8, 0xFF9E6161, Tint::None),
    (26, 9, 0xFF9E6161, Tint::None),
    (26, 10, 0xFF9E6161, Tint::None),
    (26, 11, 0xFF9E6161, Tint::None),
    (26, 12, 0xFF9E6161, Tint::None),
    (26, 13, 0xFF9E6161, Tint::None),
    (26, 14, 0xFF9E6161, Tint::None),
    (26, 15, 0xFF9E6161, Tint::None),
    (27, 0, 0xE0806060, Tint::None),
    (27, 1, 0xE0806060, Tint::None),
    (27, 2, 0xE0806060, Tint::None),
    (27, 3, 0xE0806060, Tint::None),
    (27, 4, 0xE0806060, Tint::None),
    (27, 5, 0xE0806060, Tint::None),
    (27, 6, 0xE0806060, Tint::None),
    (27, 7, 0xE0806060, Tint::None),
    (27, 8, 0xE0D06060, Tint::None),
    (27, 9, 0xE0D06060, Tint::None),
    (27, 10, 0xE0D06060, Tint::None),
    (27, 11, 0xE0D06060, Tint::None),
    (27, 12, 0xE0D06060, Tint::None),
    (27, 13, 0xE0D06060, Tint::None),
    (27, 14, 0xE0D06060, Tint::None),
    (27, 15, 0xE0D06060, Tint::None),
    (28, 0, 0xFF776458, Tint::None),
    (29, 0, 0xFF6D6D6D, Tint::None),
    (29, 1, 0xFF8D9163, Tint::None),
    (29, 2, 0xFF6A665E, Tint::None),
    (29, 3, 0xFF6A665E, Tint::None),
    (29, 4, 0xFF6A665E, Tint::None),
    (29, 5, 0xFF6A665E, Tint::None),
    (29, 8, 0xFF6D6D6D, Tint::None),
    (29, 9, 0xFF8D9163, Tint::None),
    (29, 10, 0xFF6A665E, Tint::None),
    (29, 11, 0xFF6A665E, Tint::None),
    (29, 12, 0xFF6A665E, Tint::None),
    (29, 13, 0xFF6A665E, Tint::None),
    (30, 0, 0x69D9D9D9, Tint::None),
    (31, 0, 0x527A4E19, Tint::None),
    (31, 1, 0xA2508032, Tint::Grass),
    (31, 2, 0x4F508032, Tint::Grass),
    (32, 0, 0x527A4E19, Tint::None),
    (33, 0, 0xFF6D6D6D, Tint::None),
    (33, 1, 0xFF99815A, Tint::None),
    (33, 2, 0xFF6A665E, Tint::None),
    (33, 3, 0xFF6A665E, Tint::None),
    (33, 4, 0xFF6A665E, Tint::None),
    (33, 5, 0xFF6A665E, Tint::None),
    (33, 8, 0xFF6D6D6D, Tint::None),
    (33, 9, 0xFF99815A, Tint::None),
    (33, 10, 0xFF6A665E, Tint::None),
    (33, 11, 0xFF6A665E, Tint::None),
    (33, 12, 0xFF6A665E, Tint::None),
    (33, 13, 0xFF6A665E, Tint::None),
    (34, 0, 0xFF99815A, Tint::None),
    (34, 1, 0xFF99815A, Tint::None),
    (34, 2, 0x8099815A, Tint::None),
    (34, 3, 0x8099815A, Tint::None),
    (34, 4, 0x8099815A, Tint::None),
    (34, 5, 0x8099815A, Tint::None),
    (34, 8, 0xFF99815A, Tint::None),
    (34, 9, 0xFF8D9163, Tint::None),
    (34, 10, 0x8099815A, Tint::None),
    (34, 11, 0x8099815A, Tint::None),
    (34, 12, 0x8099815A, Tint::None),
    (34, 13, 0x8099815A, Tint::None),
    (35, 0, 0xFFDDDDDD, Tint::None),
    (35, 1, 0xFFE97E36, Tint::None),
    (35, 2, 0xFFBD4EC8, Tint::None),
    (35, 3, 0xFF678AD3, Tint::None),
    (35, 4, 0xFFC1B41C, Tint::None),
    (35, 5, 0xFF3ABB2F, Tint::None),
    (35, 6, 0xFFD8829A, Tint::None),
    (35, 7, 0xFF424242, Tint::None),
    (35, 8, 0xFF9DA4A4, Tint::None),
    (35, 9, 0xFF277494, Tint::None),
    (35, 10, 0xFF8035C2, Tint::None),
    (35, 11, 0xFF263299, Tint::None),
    (35, 12, 0xFF55331B, Tint::None),
    (35, 13, 0xFF374C18, Tint::None),
    (35, 14, 0xFFA32C28, Tint::None),
    (35, 15, 0xFF1A1717, Tint::None),
    (37, 0, 0xC0F1F902, Tint::None),
    (38, 0, 0xC0F7070F, Tint::None),
    (39, 0, 0xC0916D55, Tint::None),
    (40, 0, 0xC09A171C, Tint::None),
    (41, 0, 0xFFFEFB5D, Tint::None),
    (42, 0, 0xFFE9E9E9, Tint::None),
    (43, 0, 0xFFA8A8A8, Tint::None),
    (43, 1, 0xFFE5DDAF, Tint::None),
    (43, 2, 0xFF94794A, Tint::None),
    (43, 3, 0xFF828282, Tint::None),
    (44, 0, 0xFFA8A8A8, Tint::None),
    (44, 1, 0xFFE5DDAF, Tint::None),
    (44, 2, 0xFF94794A, Tint::None),
    (44, 3, 0xFF828282, Tint::None),
    (45, 0, 0xFF9B6D61, Tint::None),
    (46, 0, 0xFFDB441A, Tint::None),
    (47, 0, 0xFFB4905A, Tint::None),
    (48, 0, 0xFF1F471F, Tint::None),
    (49, 0, 0xFF13121D, Tint::None),
    (50, 0, 0x60FFD800, Tint::None),
    (51, 0, 0xFFC05A01, Tint::None),
    (52, 0, 0xFF265F87, Tint::None),
    (53, 0, 0xFFBC9862, Tint::None),
    (54, 0, 0xFF8F691D, Tint::None),
    (55, 0, 0x6CECECEC, Tint::Redstone),
    (56, 0, 0xFF818C8F, Tint::None),
    (57, 0, 0xFF60E0E0, Tint::None),
    (58, 0, 0xFF855935, Tint::None),
    (59, 0, 0x1200990F, Tint::None),
    (59, 1, 0x3912AB0F, Tint::None),
    (59, 2, 0x561C890B, Tint::None),
    (59, 3, 0x9A258B08, Tint::None),
    (59, 4, 0xCE2E8007, Tint::None),
    (59, 5, 0xE0417A07, Tint::None),
    (59, 6, 0xE04F7607, Tint::None),
    (59, 7, 0xE0566507, Tint::None),
    (60, 0, 0xFF734B2D, Tint::None),
    (60, 1, 0xFF6E4629, Tint::None),
    (60, 2, 0xFF694225, Tint::None),
    (60, 3, 0xFF643D21, Tint::None),
    (60, 4, 0xFF5F391D, Tint::None),
    (60, 5, 0xFF5A3519, Tint::None),
    (60, 6, 0xFF553015, Tint::None),
    (60, 7, 0xFF502C11, Tint::None),
    (60, 8, 0xFF4C280E, Tint::None),
    (61, 0, 0xFF747474, Tint::None),
    (62, 0, 0xFF808080, Tint::None),
    (63, 0, 0xA0B49055, Tint::None),
    (64, 0, 0xC0866532, Tint::None),
    (65, 0, 0x80785E34, Tint::None),
    (66, 0, 0xFF776A55, Tint::None),
    (67, 0, 0xFF9E9E9E, Tint::None),
    (68, 0, 0xA0B49055, Tint::None),
    (69, 0, 0xA0695433, Tint::None),
    (70, 0, 0xFF8F8F8F, Tint::None),
    (71, 0, 0xC0C1C1C1, Tint::None),
    (72, 0, 0xFFBC9862, Tint::None),
    (73, 0, 0xFF957861, Tint::None),
    (74, 0, 0xFF957861, Tint::None),
    (75, 0, 0x80581D12, Tint::None),
    (76, 0, 0x80A12413, Tint::None),
    (77, 0, 0x80747474, Tint::None),
    (78, 0, 0xFFEBEFEF, Tint::None),
    (79, 0, 0x9F7CACFD, Tint::Water),
    (80, 0, 0xFFF0F0F0, Tint::None),
    (81, 0, 0xFF108020, Tint::None),
    (82, 0, 0xFF9EA3B0, Tint::None),
    (83, 0, 0xFF93BF64, Tint::None),
    (84, 0, 0xFF6A4936, Tint::None),
    (85, 0, 0xFFBC9862, Tint::None),
    (86, 0, 0xFFBF7515, Tint::None),
    (87, 0, 0xFF6B3433, Tint::None),
    (88, 0, 0xFF544033, Tint::None),
    (89, 0, 0xFFC08F46, Tint::None),
    (90, 0, 0xFF732486, Tint::None),
    (91, 0, 0xFFC4971E, Tint::None),
    (92, 0, 0xFFE3CCCD, Tint::None),
    (93, 0, 0xFF979393, Tint::None),
    (94, 0, 0xFFC09393, Tint::None),
    (95, 0, 0xFF8F691D, Tint::None),
    (96, 0, 0xFF7E5D2D, Tint::None),
    (96, 1, 0xFF7E5D2D, Tint::None),
    (96, 2, 0xFF7E5D2D, Tint::None),
    (96, 3, 0xFF7E5D2D, Tint::None),
    (96, 4, 0x207E5D2D, Tint::None),
    (96, 5, 0x207E5D2D, Tint::None),
    (96, 6, 0x207E5D2D, Tint::None),
    (96, 7, 0x207E5D2D, Tint::None),
];

struct Palette {
    colors: Vec<Option<BlockColor>>,
    /// `BlockColor.useMetadata`.
    metadata: [bool; 256],
}

fn palette() -> &'static Palette {
    static PALETTE: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    PALETTE.get_or_init(|| {
        let mut colors = vec![None; 256 * 16];
        let mut metadata = [false; 256];
        for &(id, meta, argb, tint) in BLOCK_COLORS {
            colors[usize::from(id) << 4 | usize::from(meta)] = Some(BlockColor {
                tint,
                alpha: (argb >> 24) as f32 / 255.,
                rgb: rgb(argb),
            });
            if meta != 0 || tint == Tint::Redstone {
                metadata[usize::from(id)] = true;
            }
        }
        Palette { colors, metadata }
    })
}

fn block_color(id: u8, metadata: u8) -> BlockColor {
    let palette = palette();
    let at = usize::from(id) << 4;
    palette.colors[at | usize::from(metadata)]
        .or(palette.colors[at])
        .or(palette.colors[0])
        .expect("air has a colour")
}

/// `PixelColor`: a texel as the blocks of its column are laid over each other, lowest first.
#[derive(Clone, Copy, Default)]
struct Pixel {
    rgb: [f32; 3],
    alpha: f32,
}

impl Pixel {
    fn composite(&mut self, blend: bool, alpha: f32, rgb: [f32; 3], light: f32) {
        if blend {
            for (channel, value) in self.rgb.iter_mut().zip(rgb) {
                *channel += (value * light - *channel) * alpha;
            }
            self.alpha += (1. - self.alpha) * alpha;
        } else {
            self.rgb = rgb.map(|value| value * light);
            self.alpha = alpha;
        }
    }
}

/// `generateLightBrightnessTable(2 / 16)`.
fn light_table() -> [f32; 16] {
    let floor = 2. / 16.;
    std::array::from_fn(|level| {
        let dark = 1. - level as f32 / 15.;
        (1. - dark) / (dark * 3. + 1.) * (1. - floor) + floor
    })
}

/// `ftob`.
fn byte(value: f32) -> u8 {
    ((value * 255.) as i32).clamp(0, 255) as u8
}

fn index(x: i32, y: i32, z: i32) -> usize {
    ((x * 16 + z) * 128 + y) as usize
}

/// `Chunk.getBlockLightValue`: the sky's light less what the hour takes, or the blocks' own.
fn light_value(chunk: &Chunk, x: i32, y: i32, z: i32, subtracted: i32) -> usize {
    let at = index(x, y, z);
    let sky = i32::from(chunk.sky_light.get(at)) - subtracted;
    sky.max(i32::from(chunk.block_light.get(at))).clamp(0, 15) as usize
}

/// `Chunk.getHeightValue`: one above the highest block that stops light.
fn height(chunk: &Chunk, x: i32, z: i32) -> i32 {
    let column = &chunk.block[index(x, 0, z)..][..127];
    column
        .iter()
        .rposition(|&id| crate::lighting::properties(id).opacity != 0)
        .map_or(0, |top| top as i32 + 1)
}

/// The biome's grass and leaf colours for the columns lately drawn: the climate's noise is
/// costly, and a map asks for the same columns again and again.
#[derive(Default)]
pub struct Biomes {
    climate: Option<Arc<crate::biome::Climate>>,
    colors: Option<Arc<crate::biome::ColorMaps>>,
    cells: Vec<(i32, i32, [f32; 3], [f32; 3])>,
}

const BIOME_CELLS: usize = 512;

impl Biomes {
    /// The grass and the leaf colour of the column at `x`, `z`.
    fn at(&mut self, terrain: &Terrain, x: i32, z: i32) -> ([f32; 3], [f32; 3]) {
        let lighting = &terrain.lighting;
        let same = self
            .climate
            .as_ref()
            .is_some_and(|climate| Arc::ptr_eq(climate, &lighting.climate))
            && self
                .colors
                .as_ref()
                .is_some_and(|colors| Arc::ptr_eq(colors, &lighting.colors));
        if !same || self.cells.is_empty() {
            self.climate = Some(lighting.climate.clone());
            self.colors = Some(lighting.colors.clone());
            self.cells = vec![(i32::MIN, i32::MIN, [0.; 3], [0.; 3]); BIOME_CELLS * BIOME_CELLS];
        }
        let cell = &mut self.cells[(x.rem_euclid(BIOME_CELLS as i32) as usize) * BIOME_CELLS
            + z.rem_euclid(BIOME_CELLS as i32) as usize];
        if (cell.0, cell.1) != (x, z) {
            let (temperature, humidity) = lighting.climate.at(x, z);
            *cell = (
                x,
                z,
                lighting.colors.color(false, temperature, humidity),
                lighting.colors.color(true, temperature, humidity),
            );
        }
        (cell.2, cell.3)
    }
}

struct Surface<'a> {
    terrain: &'a Terrain,
    request: &'a MapRequest,
    lights: [f32; 16],
    biomes: &'a mut Biomes,
}

impl Surface<'_> {
    /// `surfaceCalc(chunk, x, y, z, pixel, tintType)`: the block at `y`, over whatever shows
    /// through it. `above` is the tint of the block this one is seen through.
    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        chunk: &Chunk,
        origin: (i32, i32),
        x: i32,
        mut y: i32,
        z: i32,
        pixel: &mut Pixel,
        mut above: Tint,
    ) {
        let request = self.request;
        // Air, and snow when it is hidden, are looked through without a turn of their own.
        let (color, metadata) = loop {
            let at = index(x, y, z);
            let id = chunk.block[at];
            if id == 0 || request.hide_snow && id == crate::block::SNOW {
                if y == 0 {
                    return;
                }
                y -= 1;
                above = Tint::None;
                continue;
            }
            let metadata = if palette().metadata[usize::from(id)] {
                chunk.metadata.get(at)
            } else {
                0
            };
            break (block_color(id, metadata), metadata);
        };
        if request.transparency {
            if color.alpha < 1. && y > 0 {
                self.block(chunk, origin, x, y - 1, z, pixel, color.tint);
                if color.alpha == 0. {
                    return;
                }
            }
        } else if color.alpha == 0. && y > 0 {
            self.block(chunk, origin, x, y - 1, z, pixel, color.tint);
            return;
        }
        let darkness = i32::from(self.terrain.lighting.sky_subtracted);
        let level = match request.lighting {
            1 if y < 127 => light_value(chunk, x, y + 1, z, 0),
            1 => 15,
            2 if y < 127 => light_value(chunk, x, y + 1, z, 11),
            2 => 4,
            3 => 15,
            _ if y < 127 => light_value(chunk, x, y + 1, z, darkness),
            _ => (15 - darkness).clamp(0, 15) as usize,
        };
        let light = self.lights[level];
        let blend = request.transparency;
        if request.environment {
            let biome =
                |biomes: &mut Biomes| biomes.at(self.terrain, origin.0 * 16 + x, origin.1 * 16 + z);
            match color.tint {
                Tint::Grass => {
                    let (grass, _) = biome(self.biomes);
                    return pixel.composite(blend, color.alpha, grass, light * 0.6);
                }
                Tint::Foliage => {
                    let (_, foliage) = biome(self.biomes);
                    return pixel.composite(blend, color.alpha, foliage, light * 0.5);
                }
                // ColorizerFoliage's pine and birch.
                Tint::Pine => {
                    return pixel.composite(blend, color.alpha, rgb(0x619961), light * 0.5);
                }
                Tint::Birch => {
                    return pixel.composite(blend, color.alpha, rgb(0x80A755), light * 0.5);
                }
                _ => {}
            }
        }
        // Water under water and glass under glass add nothing.
        if color.tint == Tint::Water && above == Tint::Water
            || color.tint == Tint::Glass && above == Tint::Glass
        {
            return;
        }
        if color.tint == Tint::Redstone {
            let level = f32::from(metadata) * 0.06666667;
            let red = if metadata == 0 {
                0.3
            } else {
                level * 0.6 + 0.4
            };
            let green = (level * level * 0.7 - 0.5).max(0.);
            pixel.composite(blend, color.alpha, [red, green, 0.], light);
        } else {
            pixel.composite(blend, color.alpha, color.rgb, light);
        }
    }
}

/// `caveCalc`'s weights: nearer levels count for more, and all of them for 0.3.
fn cave_weights() -> [f32; 10] {
    let mut weights: [f32; 10] = std::array::from_fn(|i| (1. / ((i + 1) as f64).sqrt()) as f32);
    let total: f32 = weights.iter().sum();
    for weight in &mut weights {
        *weight *= 0.3 / total;
    }
    weights
}

fn cave(chunk: &Chunk, x: i32, z: i32, level: i32, dimension: i8, weights: &[f32; 10]) -> f32 {
    let lit = |y: i32| {
        (0..128).contains(&y)
            && chunk.block[index(x, y, z)] == 0
            && light_value(chunk, x, y, z, 12) != 0
    };
    let mut open = 0.;
    for (depth, weight) in weights.iter().enumerate() {
        for y in [level - depth as i32, level + depth as i32 + 1] {
            let counts = match dimension {
                -1 => lit(y),
                0 => y >= 128 || lit(y),
                _ => false,
            };
            if counts {
                open += weight;
            }
        }
    }
    0.8 - open
}

/// Draws the picture `request` asks for: `side` by `side` texels of red, green, blue and
/// alpha, the texel at the centre being the block at `request.center`. `None` if `cancelled`
/// was set meanwhile.
pub fn draw(
    terrain: &Terrain,
    seed: Option<i64>,
    request: &MapRequest,
    biomes: &mut Biomes,
    tiles: Option<&TileColors>,
    cancelled: &AtomicBool,
) -> Option<Vec<u8>> {
    let mut rgba = if request.pack && !request.cave {
        pack::draw(terrain, seed, request, tiles, cancelled)?
    } else {
        draw_rei(terrain, seed, request, biomes, cancelled)?
    };
    if let Some(background) = request.background {
        let background = rgb(background).map(|channel| channel * 255.);
        for texel in rgba.chunks_exact_mut(4).filter(|texel| texel[3] != 255) {
            let alpha = f32::from(texel[3]) / 255.;
            for (channel, under) in texel.iter_mut().zip(background) {
                *channel = (f32::from(*channel) * alpha + under * (1. - alpha)).round() as u8;
            }
            texel[3] = 255;
        }
    }
    Some(rgba)
}

fn draw_rei(
    terrain: &Terrain,
    seed: Option<i64>,
    request: &MapRequest,
    biomes: &mut Biomes,
    cancelled: &AtomicBool,
) -> Option<Vec<u8>> {
    let side = request.side as i32;
    let half = side / 2;
    let [center_x, level, center_z] = request.center;
    let mut rgba = vec![0_u8; (side * side * 4) as usize];
    let (chunk_x, chunk_z) = (center_x >> 4, center_z >> 4);
    let radius = request.radius.min(16) as i32;
    let (sin, cos) = request.light_angle.to_radians().sin_cos();
    let dimension = terrain.lighting.dimension;
    let weights = cave_weights();
    let mut surface = Surface {
        terrain,
        request,
        lights: light_table(),
        biomes,
    };
    for cz in chunk_z - radius..=chunk_z + radius {
        for cx in chunk_x - radius..=chunk_x + radius {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let Some(chunk) = terrain.chunks.get(&(cx, cz)) else {
                continue;
            };
            let offset_x = half + cx * 16 - center_x;
            let offset_z = half + cz * 16 - center_z;
            if offset_x <= -16 || offset_z <= -16 || offset_x >= side || offset_z >= side {
                continue;
            }
            let slime = request.slime
                && !request.cave
                && dimension == 0
                && seed.is_some_and(|seed| crate::world_mobs::slime_chunk(seed, cx, cz));
            // A neighbour that is not loaded, or too far off, is as flat as an empty chunk.
            let neighbour = |dx: i32, dz: i32| {
                let (nx, nz): (i32, i32) = (cx + dx, cz + dz);
                ((chunk_x - nx).abs() <= 8 && (chunk_z - nz).abs() <= 8)
                    .then(|| terrain.chunks.get(&(nx, nz)))
                    .flatten()
            };
            let (west, east, north, south) = if request.undulate && !request.cave {
                (
                    neighbour(-1, 0),
                    neighbour(1, 0),
                    neighbour(0, -1),
                    neighbour(0, 1),
                )
            } else {
                (None, None, None, None)
            };
            let height_in = |other: Option<&Arc<Chunk>>, x: i32, z: i32| {
                other.map_or(0, |other| height(other, x & 15, z & 15))
            };
            for z in 0..16 {
                let texel_z = offset_z + z;
                if !(0..side).contains(&texel_z) {
                    continue;
                }
                for x in 0..16 {
                    let texel_x = offset_x + x;
                    if !(0..side).contains(&texel_x) {
                        continue;
                    }
                    let texel = &mut rgba[((texel_z * side + texel_x) * 4) as usize..][..4];
                    if request.cave {
                        let green = cave(chunk, x, z, level, dimension, &weights);
                        texel.copy_from_slice(&[0, byte(green), 0, 255]);
                        continue;
                    }
                    let top = if !request.omit_height && !request.depth && !request.undulate {
                        127
                    } else {
                        height(chunk, x, z).min(127)
                    };
                    let start = if request.omit_height { top } else { 127 };
                    let mut pixel = Pixel::default();
                    surface.block(chunk, (cx, cz), x, start, z, &mut pixel, Tint::None);
                    if request.depth {
                        let scale = if request.undulate { 0.25 } else { 0.6 };
                        let rise = f64::from(top - level);
                        let amount = ((rise.abs() * 0.125 + 1.).log10() as f32) * scale;
                        for channel in &mut pixel.rgb {
                            if rise >= 0. {
                                *channel += amount * (1. - *channel);
                            } else {
                                *channel -= amount.abs() * *channel;
                            }
                        }
                    }
                    let mut factor = 1.;
                    if request.undulate {
                        let here = Some(chunk);
                        let west = height_in(if x == 0 { west } else { here }, x - 1, z);
                        let east = height_in(if x == 15 { east } else { here }, x + 1, z);
                        let north = height_in(if z == 0 { north } else { here }, x, z - 1);
                        let south = height_in(if z == 15 { south } else { here }, x, z + 1);
                        factor += ((west - east) as f32 * sin + (north - south) as f32 * cos)
                            .clamp(-4., 3.)
                            * 0.14142136
                            * 0.8;
                    }
                    if slime {
                        pixel.rgb[0] = (f64::from(pixel.rgb[0]) * 1.2) as f32;
                        pixel.rgb[1] = (f64::from(pixel.rgb[1]) * 0.5) as f32;
                        pixel.rgb[2] = (f64::from(pixel.rgb[2]) * 0.5) as f32;
                    }
                    let [red, green, blue] = pixel.rgb.map(|channel| byte(channel * factor));
                    let alpha = if request.transparency {
                        byte(pixel.alpha)
                    } else {
                        255
                    };
                    texel.copy_from_slice(&[red, green, blue, alpha]);
                }
            }
        }
    }
    Some(rgba)
}

/// A finished picture, for the texture it was asked into.
#[derive(Debug)]
pub struct Picture {
    pub texture: u32,
    pub side: u32,
    /// The block at the picture's centre: x and z.
    pub center: [i32; 2],
    pub rgba: Vec<u8>,
}

struct Job {
    texture: u32,
    done: mpsc::Receiver<Picture>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// The pictures being drawn: at most one for each texture.
#[derive(Default)]
pub struct Maps {
    jobs: Vec<Job>,
    biomes: Arc<Mutex<Biomes>>,
}

impl Maps {
    /// Starts drawing `request` from the chunks `terrain` has now, in the colours of `tiles` if
    /// it is in the pack's. Nothing happens if a picture for the same texture is still being
    /// drawn.
    pub fn start(
        &mut self,
        terrain: &Terrain,
        seed: Option<i64>,
        tiles: Option<Arc<TileColors>>,
        request: MapRequest,
    ) {
        if self.jobs.iter().any(|job| job.texture == request.texture) {
            return;
        }
        // The worker draws from the chunks as they are now: they are shared, not copied.
        let mut snapshot = Terrain::empty();
        snapshot.lighting = terrain.lighting.clone();
        // Rei's style asks for day and night by its own table of light.
        match request.lighting {
            1 if request.pack => snapshot.lighting.sky_subtracted = 0,
            2 if request.pack => snapshot.lighting.sky_subtracted = 11,
            _ => {}
        }
        let (chunk_x, chunk_z) = (request.center[0] >> 4, request.center[2] >> 4);
        let reach = request.radius.min(16) as i32 + 1;
        for x in chunk_x - reach..=chunk_x + reach {
            for z in chunk_z - reach..=chunk_z + reach {
                if let Some(chunk) = terrain.chunks.get(&(x, z)) {
                    snapshot.chunks.insert((x, z), Arc::clone(chunk));
                }
            }
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let biomes = Arc::clone(&self.biomes);
        let (send, done) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("mod-map".into())
            .spawn(move || {
                let mut biomes = biomes
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let drawn = draw(
                    &snapshot,
                    seed,
                    &request,
                    &mut biomes,
                    tiles.as_deref(),
                    &stop,
                );
                if let Some(rgba) = drawn {
                    let _ = send.send(Picture {
                        texture: request.texture,
                        side: request.side,
                        center: [request.center[0], request.center[2]],
                        rgba,
                    });
                }
            });
        if spawned.is_ok() {
            self.jobs.push(Job {
                texture: request.texture,
                done,
                cancelled,
            });
        }
    }

    /// The pictures finished since the last call. A texture whose picture could not be
    /// drawn is given back with no pixels, so that it is not waited for.
    pub fn finished(&mut self) -> Vec<Picture> {
        let mut pictures = Vec::new();
        self.jobs.retain(|job| match job.done.try_recv() {
            Ok(picture) => {
                pictures.push(picture);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                pictures.push(Picture {
                    texture: job.texture,
                    side: 0,
                    center: [0; 2],
                    rgba: Vec::new(),
                });
                false
            }
        });
        pictures
    }

    /// Gives up the pictures being drawn, as when the world is left, and says which
    /// textures they were for.
    pub fn cancel(&mut self) -> Vec<u32> {
        self.jobs.drain(..).map(|job| job.texture).collect()
    }
}

#[cfg(test)]
mod tests;
