use std::{
    fs,
    fs::File,
    io::{Read, Seek},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use image::{Rgba, RgbaImage};
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
pub mod bundled_packs;
#[cfg(not(target_arch = "wasm32"))]
pub mod default_textures;
pub mod late_textures;

#[derive(Clone)]
pub struct Atlas {
    pub colors: crate::biome::ColorMaps,
    pub pixels: RgbaImage,
    pub source: String,
    pub skins: Vec<RgbaImage>,
    pub ui: UiAssets,
    pub pack_icons: [RgbaImage; 2],
    pub animations: Vec<crate::texture_animation::PackAnimation>,
    /// Nothing supplied a terrain atlas: the default pack is missing and no pack or
    /// installation replaced it, so only the built-in fallbacks are showing.
    pub missing_textures: bool,
    /// `terrain_n.png` and `terrain_s.png` of the source `pixels` came from:
    /// the normal and specular atlases a shader pack samples beside it.
    #[cfg(debug_assertions)]
    pub material_maps: [Option<RgbaImage>; 2],
}

pub(crate) const UI_FILES: [&str; 23] = [
    "gui/gui.png",
    "gui/icons.png",
    "gui/items.png",
    "font/default.png",
    "gui/background.png",
    "title/mclogo.png",
    "gui/inventory.png",
    "gui/container.png",
    "gui/crafting.png",
    "gui/furnace.png",
    "gui/trap.png",
    "environment/clouds.png",
    "environment/rain.png",
    "misc/dial.png",
    "misc/shadow.png",
    "misc/water.png",
    "environment/snow.png",
    "terrain/sun.png",
    "terrain/moon.png",
    "achievement/bg.png",
    "gui/slot.png",
    "misc/vignette.png",
    "misc/pumpkinblur.png",
];

/// The screens Release 1.0 added, on the UI layers after the title's (`UI_FILES.len()`).
pub(crate) const LATE_UI_FILES: [&str; 4] = [
    "gui/enchant.png",
    "gui/alchemy.png",
    "font/alternate.png",
    "misc/glint.png",
];
/// The UI layers of the enchantment table's and the brewing stand's screens.
pub const ENCHANT_LAYER: u32 = UI_FILES.len() as u32 + 1;
pub const BREWING_LAYER: u32 = ENCHANT_LAYER + 1;
/// The UI layers of the letters the table's offers are written in, and of the glint of what is
/// enchanted, which terrain.wgsl knows by its number.
pub const ALTERNATE_LAYER: u32 = BREWING_LAYER + 1;
#[cfg(test)]
pub const GLINT_LAYER: u32 = ALTERNATE_LAYER + 1;

#[derive(Clone)]
pub struct UiAssets {
    /// Native sizes before array layers are resized to a common square.
    pub item_size: [u32; 2],
    pub cloud_size: [u32; 2],
    pub layers: Vec<RgbaImage>,
    pub glyph_widths: [u8; 256],
    /// The clock as the textures under a texture pack have it, kept when a pack is laid over
    /// them: its magenta face says where the dial shows, which a pack's own clock may not
    /// (`item_animation`).
    pub default_clock: Option<RgbaImage>,
}

impl Default for UiAssets {
    fn default() -> Self {
        // Original fallback sprites keep the HUD usable without game resources.
        let mut layers = vec![RgbaImage::new(256, 256); UI_FILES.len()];
        // Custom title art has its own layer; resource packs still replace mclogo independently.
        let oxide = image::load_from_memory(include_bytes!("../../../assets/oxide-logo.png"))
            .expect("built-in Oxide logo must be a valid PNG")
            .to_rgba8();
        layers.push(image::imageops::resize(
            &oxide,
            256,
            256,
            image::imageops::FilterType::Nearest,
        ));
        // The screens of Release 1.0's own blocks, from the player's jar of it.
        for name in LATE_UI_FILES {
            layers.push(
                late_textures::picture(name)
                    .map(|own| late_textures::softened(name, own))
                    .unwrap_or_else(|| late_textures::plain_screen(name)),
            );
        }
        late_textures::fill_icons(&mut layers[1]);
        late_textures::fill_effects(&mut layers[6]);
        for slot in 0..9 {
            for y in 0..22 {
                for x in 0..20 {
                    let edge = x < 2 || y < 2 || x >= 18 || y >= 20;
                    layers[0].put_pixel(
                        slot * 20 + x,
                        y,
                        Rgba(if edge {
                            [100, 100, 100, 255]
                        } else {
                            [20, 20, 20, 200]
                        }),
                    );
                }
            }
        }
        for y in 0..22 {
            for x in 0..24 {
                if x < 2 || y < 2 || x >= 22 || y >= 20 {
                    layers[0].put_pixel(x, y + 22, Rgba([235, 235, 235, 255]));
                }
            }
        }
        let heart = [
            ".##.##..", "#######.", "#######.", ".#####..", "..###...", "...#....",
        ];
        for (u, color, half) in [
            (16, [45, 20, 20, 255], false),
            (25, [255, 230, 230, 255], false),
            (52, [230, 30, 45, 255], false),
            (61, [230, 30, 45, 255], true),
            (70, [255, 200, 200, 255], false),
            (79, [255, 200, 200, 255], true),
        ] {
            for (y, row) in heart.iter().enumerate() {
                for (x, pixel) in row.bytes().enumerate() {
                    if pixel == b'#' && (!half || x < 4) {
                        layers[1].put_pixel(u + x as u32, y as u32 + 1, Rgba(color));
                    }
                }
            }
        }
        for i in 3..12 {
            layers[1].put_pixel(7, i, Rgba([255; 4]));
            layers[1].put_pixel(i, 7, Rgba([255; 4]));
        }
        // Buttons (GuiButton's three 200x20 states) and an ASCII font, so menus such as the
        // missing-textures screen stay readable when no texture pack is available.
        for (top, fill) in [
            (46, [44, 44, 44]),
            (66, [104, 104, 104]),
            (86, [112, 124, 186]),
        ] {
            for y in 0..20 {
                for x in 0..200 {
                    let shade =
                        |c: [u8; 3], d: i16| c.map(|v| (i16::from(v) + d).clamp(0, 255) as u8);
                    let [r, g, b] = if x == 0 || y == 0 || x == 199 || y == 19 {
                        [0; 3]
                    } else if x == 1 || y == 1 {
                        shade(fill, 60)
                    } else if x == 198 || y == 18 {
                        shade(fill, -45)
                    } else {
                        fill
                    };
                    layers[0].put_pixel(x, top + y, Rgba([r, g, b, 255]));
                }
            }
        }
        let mut glyph_widths = [6; 256];
        for &(c, rows) in FALLBACK_FONT {
            let code = u32::from(c);
            let mut right = 0;
            for (y, row) in rows.iter().enumerate() {
                for x in 0..5 {
                    if row & (1 << (4 - x)) != 0 {
                        right = right.max(x);
                        for dy in 0..2 {
                            for dx in 0..2 {
                                layers[3].put_pixel(
                                    code % 16 * 16 + x * 2 + dx,
                                    code / 16 * 16 + y as u32 * 2 + dy,
                                    Rgba([255; 4]),
                                );
                            }
                        }
                    }
                }
            }
            glyph_widths[usize::from(c)] = right as u8 + 2;
        }
        glyph_widths[32] = 4;
        // Preview fallback; user-owned misc/shadow.png replaces this in game.
        for y in 0..256 {
            for x in 0..256 {
                let r = (((x as f32 + 0.5) / 128. - 1.).powi(2)
                    + ((y as f32 + 0.5) / 128. - 1.).powi(2))
                .sqrt();
                layers[14].put_pixel(
                    x,
                    y,
                    Rgba([0, 0, 0, ((1. - r).max(0.).powi(2) * 255.) as u8]),
                );
            }
        }
        Self {
            layers,
            item_size: [256; 2],
            cloud_size: [256; 2],
            glyph_widths,
            default_clock: None,
        }
    }
}

/// The fallback font: 5 by 8 cells, one byte per row with the leftmost pixel in bit 4.
/// Row 7 is for descenders. Narrow glyphs are left-aligned so their width follows their ink.
const FALLBACK_FONT: &[(u8, [u8; 8])] = &[
    (b'!', [16, 16, 16, 16, 16, 0, 16, 0]),
    (b'"', [20, 20, 0, 0, 0, 0, 0, 0]),
    (b'#', [10, 10, 31, 10, 31, 10, 10, 0]),
    (b'$', [4, 15, 20, 14, 5, 30, 4, 0]),
    (b'%', [25, 26, 2, 4, 8, 11, 19, 0]),
    (b'&', [12, 18, 20, 8, 21, 18, 13, 0]),
    (b'\'', [16, 16, 0, 0, 0, 0, 0, 0]),
    (b'(', [4, 8, 16, 16, 16, 8, 4, 0]),
    (b')', [16, 8, 4, 4, 4, 8, 16, 0]),
    (b'*', [0, 10, 4, 31, 4, 10, 0, 0]),
    (b'+', [0, 4, 4, 31, 4, 4, 0, 0]),
    (b',', [0, 0, 0, 0, 0, 0, 16, 16]),
    (b'-', [0, 0, 0, 31, 0, 0, 0, 0]),
    (b'.', [0, 0, 0, 0, 0, 0, 16, 0]),
    (b'/', [1, 1, 2, 4, 8, 16, 16, 0]),
    (b'0', [14, 17, 19, 21, 25, 17, 14, 0]),
    (b'1', [4, 12, 4, 4, 4, 4, 14, 0]),
    (b'2', [14, 17, 1, 2, 4, 8, 31, 0]),
    (b'3', [30, 1, 1, 14, 1, 1, 30, 0]),
    (b'4', [2, 6, 10, 18, 31, 2, 2, 0]),
    (b'5', [31, 16, 16, 30, 1, 1, 30, 0]),
    (b'6', [14, 16, 16, 30, 17, 17, 14, 0]),
    (b'7', [31, 1, 2, 4, 8, 8, 8, 0]),
    (b'8', [14, 17, 17, 14, 17, 17, 14, 0]),
    (b'9', [14, 17, 17, 15, 1, 1, 14, 0]),
    (b':', [0, 0, 16, 0, 0, 0, 16, 0]),
    (b';', [0, 0, 16, 0, 0, 0, 16, 16]),
    (b'<', [2, 4, 8, 16, 8, 4, 2, 0]),
    (b'=', [0, 0, 31, 0, 0, 31, 0, 0]),
    (b'>', [16, 8, 4, 2, 4, 8, 16, 0]),
    (b'?', [14, 17, 1, 2, 4, 0, 4, 0]),
    (b'@', [14, 17, 23, 21, 23, 16, 15, 0]),
    (b'A', [14, 17, 17, 31, 17, 17, 17, 0]),
    (b'B', [30, 17, 17, 30, 17, 17, 30, 0]),
    (b'C', [14, 17, 16, 16, 16, 17, 14, 0]),
    (b'D', [30, 17, 17, 17, 17, 17, 30, 0]),
    (b'E', [31, 16, 16, 30, 16, 16, 31, 0]),
    (b'F', [31, 16, 16, 30, 16, 16, 16, 0]),
    (b'G', [14, 17, 16, 23, 17, 17, 15, 0]),
    (b'H', [17, 17, 17, 31, 17, 17, 17, 0]),
    (b'I', [28, 8, 8, 8, 8, 8, 28, 0]),
    (b'J', [1, 1, 1, 1, 17, 17, 14, 0]),
    (b'K', [17, 18, 20, 24, 20, 18, 17, 0]),
    (b'L', [16, 16, 16, 16, 16, 16, 31, 0]),
    (b'M', [17, 27, 21, 21, 17, 17, 17, 0]),
    (b'N', [17, 17, 25, 21, 19, 17, 17, 0]),
    (b'O', [14, 17, 17, 17, 17, 17, 14, 0]),
    (b'P', [30, 17, 17, 30, 16, 16, 16, 0]),
    (b'Q', [14, 17, 17, 17, 21, 18, 13, 0]),
    (b'R', [30, 17, 17, 30, 20, 18, 17, 0]),
    (b'S', [15, 16, 16, 14, 1, 1, 30, 0]),
    (b'T', [31, 4, 4, 4, 4, 4, 4, 0]),
    (b'U', [17, 17, 17, 17, 17, 17, 14, 0]),
    (b'V', [17, 17, 17, 17, 17, 10, 4, 0]),
    (b'W', [17, 17, 17, 21, 21, 21, 10, 0]),
    (b'X', [17, 17, 10, 4, 10, 17, 17, 0]),
    (b'Y', [17, 17, 10, 4, 4, 4, 4, 0]),
    (b'Z', [31, 1, 2, 4, 8, 16, 31, 0]),
    (b'[', [24, 16, 16, 16, 16, 16, 24, 0]),
    (b'\\', [16, 16, 8, 4, 2, 1, 1, 0]),
    (b']', [24, 8, 8, 8, 8, 8, 24, 0]),
    (b'^', [4, 10, 17, 0, 0, 0, 0, 0]),
    (b'_', [0, 0, 0, 0, 0, 0, 0, 31]),
    (b'`', [16, 8, 0, 0, 0, 0, 0, 0]),
    (b'a', [0, 0, 14, 1, 15, 17, 15, 0]),
    (b'b', [16, 16, 22, 25, 17, 17, 30, 0]),
    (b'c', [0, 0, 14, 16, 16, 17, 14, 0]),
    (b'd', [1, 1, 13, 19, 17, 17, 15, 0]),
    (b'e', [0, 0, 14, 17, 31, 16, 14, 0]),
    (b'f', [6, 8, 30, 8, 8, 8, 8, 0]),
    (b'g', [0, 0, 15, 17, 17, 15, 1, 30]),
    (b'h', [16, 16, 22, 25, 17, 17, 17, 0]),
    (b'i', [16, 0, 16, 16, 16, 16, 16, 0]),
    (b'j', [2, 0, 2, 2, 2, 2, 18, 12]),
    (b'k', [16, 16, 18, 20, 24, 20, 18, 0]),
    (b'l', [16, 16, 16, 16, 16, 16, 8, 0]),
    (b'm', [0, 0, 26, 21, 21, 17, 17, 0]),
    (b'n', [0, 0, 22, 25, 17, 17, 17, 0]),
    (b'o', [0, 0, 14, 17, 17, 17, 14, 0]),
    (b'p', [0, 0, 22, 25, 17, 30, 16, 16]),
    (b'q', [0, 0, 13, 19, 17, 15, 1, 1]),
    (b'r', [0, 0, 22, 25, 16, 16, 16, 0]),
    (b's', [0, 0, 15, 16, 14, 1, 30, 0]),
    (b't', [8, 8, 28, 8, 8, 8, 4, 0]),
    (b'u', [0, 0, 17, 17, 17, 19, 13, 0]),
    (b'v', [0, 0, 17, 17, 17, 10, 4, 0]),
    (b'w', [0, 0, 17, 17, 21, 21, 10, 0]),
    (b'x', [0, 0, 17, 10, 4, 10, 17, 0]),
    (b'y', [0, 0, 17, 17, 17, 15, 1, 30]),
    (b'z', [0, 0, 31, 2, 4, 8, 31, 0]),
    (b'{', [6, 8, 8, 16, 8, 8, 6, 0]),
    (b'|', [16, 16, 16, 16, 16, 16, 16, 0]),
    (b'}', [24, 4, 4, 2, 4, 4, 24, 0]),
    (b'~', [0, 0, 0, 13, 22, 0, 0, 0]),
];

impl UiAssets {
    /// One item's sprite at the items sheet's own resolution. The array layer has been
    /// upscaled to the largest UI image, so it is brought back to the native size first.
    pub fn item_sprite(&self, tile: u32) -> RgbaImage {
        use image::imageops::{FilterType, crop_imm, resize};
        let side = (self.item_size[0] / 16).max(16);
        let items = &self.layers[2];
        let resized;
        let items = if items.dimensions() == (side * 16, side * 16) {
            items
        } else {
            resized = resize(items, side * 16, side * 16, FilterType::Nearest);
            &resized
        };
        crop_imm(items, tile % 16 * side, tile / 16 * side, side, side).to_image()
    }

    fn normalize(&mut self) {
        let side = self
            .layers
            .iter()
            .map(|p| p.width().max(p.height()))
            .max()
            .unwrap_or(256)
            .max(256);
        for pixels in &mut self.layers {
            if pixels.dimensions() != (side, side) {
                *pixels = image::imageops::resize(
                    pixels,
                    side,
                    side,
                    image::imageops::FilterType::Nearest,
                );
            }
        }
    }
    /// Widths for a texture pack's own font, after removing the left margin its cells share.
    ///
    /// FontRenderer measures only a glyph's right edge and draws it from the left of its cell,
    /// so empty columns left of the ink become extra spacing. Vanilla's printable glyphs all
    /// start in column 0; packs that pad their cells (Legacypack's are 5/48 of a cell in) would
    /// otherwise get roughly twice Beta's one-pixel gap. Only the margin every printable glyph
    /// has is removed, so offsets within the font (a glyph set further in, box drawing) stay.
    ///
    /// An advance is the whole pixels of ink plus one: a partial last pixel of an HD glyph
    /// sits in the gap rather than widening it, which is how such packs are meant to look.
    /// Padded fonts also get a narrower space (see the end).
    fn measure_pack_font(&mut self) {
        const PRINTABLE: std::ops::Range<u32> = 33..127;
        let font = &mut self.layers[3];
        let (cell_width, cell_height) = (font.width() / 16, font.height() / 16);
        let origin = |code: u32| (code % 16 * cell_width, code / 16 * cell_height);
        // Only texels the font shader keeps (unorm 26/255 and up) count as ink,
        // so faint pack fringes neither widen nor offset glyphs.
        let ink = |font: &RgbaImage, code: u32, x: u32| {
            let (ox, oy) = origin(code);
            (0..cell_height).any(|y| font.get_pixel(ox + x, oy + y)[3] >= 26)
        };
        let left_edge = |font: &RgbaImage, code| (0..cell_width).find(|&x| ink(font, code, x));
        let margin = PRINTABLE
            .filter_map(|code| left_edge(font, code))
            .min()
            .unwrap_or(0);
        for code in 0..256 {
            // Never past a glyph's own ink, for ones outside ASCII drawn further left.
            let shift = left_edge(font, code).unwrap_or(0).min(margin);
            if shift > 0 {
                let (ox, oy) = origin(code);
                for y in oy..oy + cell_height {
                    for x in 0..cell_width {
                        let moved = if x + shift < cell_width {
                            *font.get_pixel(ox + x + shift, y)
                        } else {
                            Rgba([0; 4])
                        };
                        font.put_pixel(ox + x, y, moved);
                    }
                }
            }
            let right = (0..cell_width).rev().find(|&x| ink(font, code, x));
            self.glyph_widths[code as usize] =
                right.map_or(1, |x| ((x + 1) * 8 / cell_width) as u8 + 1);
        }
        // Fonts drawn into padded cells (half a pixel or more) are built for a 2-pixel space,
        // which is how they are spaced in the clients they are made for; others keep Beta's 4.
        let padded = margin * 16 >= cell_width;
        self.glyph_widths[32] = if padded { 2 } else { 4 };
    }

    fn replace(&mut self, index: usize, pixels: RgbaImage) -> Result<()> {
        ensure!(
            (16..=4096).contains(&pixels.width()) && (16..=4096).contains(&pixels.height()),
            "Invalid UI texture dimensions"
        );
        match index {
            2 => self.item_size = [pixels.width(), pixels.height()],
            11 => self.cloud_size = [pixels.width(), pixels.height()],
            _ => {}
        }
        self.layers[index] = pixels;
        if index == 3 {
            let image = image::imageops::resize(
                &self.layers[3],
                128,
                128,
                image::imageops::FilterType::Nearest,
            );
            for code in 0..256 {
                // FontRenderer: widths come from the classpath font's blue channel.
                let right = (0..8).rev().find(|&x| {
                    (0..8).any(|y| image.get_pixel(code % 16 * 8 + x, code / 16 * 8 + y)[2] > 0)
                });
                self.glyph_widths[code as usize] = right.map_or(1, |x| (x + 2) as u8);
            }
            self.glyph_widths[32] = 4;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Skin {
    Player,
    Pig,
    Cow,
    Sheep,
    Chicken,
    Creeper,
    Zombie,
    Skeleton,
    Spider,
    Wolf,
    Slime,
    Ghast,
    Squid,
    SheepFur,
    PigZombie,
    WolfAngry,
    WolfTame,
    GhastFire,
    SpiderEyes,
    LeatherArmor,
    LeatherLegs,
    ChainArmor,
    ChainLegs,
    IronArmor,
    IronLegs,
    DiamondArmor,
    DiamondLegs,
    GoldArmor,
    GoldLegs,
    Boat,
    Cart,
    Sign,
    Arrow,
    Art,
    Particles,
    Power,
    // What came with Beta 1.8 and Release 1.0, from the player's own jar of it.
    Enderman,
    EndermanEyes,
    Silverfish,
    CaveSpider,
    Blaze,
    MagmaCube,
    Mooshroom,
    SnowGolem,
    Villager,
    Farmer,
    Librarian,
    Priest,
    Smith,
    Butcher,
    EnderCrystal,
    Dragon,
    DragonEyes,
    DragonDeath,
    DragonBeam,
    ExperienceOrb,
    Book,
    /// The End's sky.
    Tunnel,
    /// The burst of a dying dragon.
    Explosion,
}

impl Skin {
    pub fn armor(id: u16, legs: bool) -> Self {
        let materials = [
            [Self::LeatherArmor, Self::LeatherLegs],
            [Self::ChainArmor, Self::ChainLegs],
            [Self::IronArmor, Self::IronLegs],
            [Self::DiamondArmor, Self::DiamondLegs],
            [Self::GoldArmor, Self::GoldLegs],
        ];
        materials[usize::from(id.saturating_sub(298) / 4).min(4)][usize::from(legs)]
    }
}
/// The game's pictures of mobs, armour and the rest, in the order of `Skin` and
/// `Atlas::skins`. A mod's model may take one of them for its own (`game:mob/cow.png`).
pub(crate) const SKIN_FILES: [&str; 59] = [
    "mob/char.png",
    "mob/pig.png",
    "mob/cow.png",
    "mob/sheep.png",
    "mob/chicken.png",
    "mob/creeper.png",
    "mob/zombie.png",
    "mob/skeleton.png",
    "mob/spider.png",
    "mob/wolf.png",
    "mob/slime.png",
    "mob/ghast.png",
    "mob/squid.png",
    "mob/sheep_fur.png",
    "mob/pigzombie.png",
    "mob/wolf_angry.png",
    "mob/wolf_tame.png",
    "mob/ghast_fire.png",
    "mob/spider_eyes.png",
    "armor/cloth_1.png",
    "armor/cloth_2.png",
    "armor/chain_1.png",
    "armor/chain_2.png",
    "armor/iron_1.png",
    "armor/iron_2.png",
    "armor/diamond_1.png",
    "armor/diamond_2.png",
    "armor/gold_1.png",
    "armor/gold_2.png",
    "item/boat.png",
    "item/cart.png",
    "item/sign.png",
    "item/arrows.png",
    "art/kz.png",
    "particles.png",
    "armor/power.png",
    "mob/enderman.png",
    "mob/enderman_eyes.png",
    "mob/silverfish.png",
    "mob/cavespider.png",
    "mob/fire.png",
    "mob/lava.png",
    "mob/redcow.png",
    "mob/snowman.png",
    "mob/villager/villager.png",
    "mob/villager/farmer.png",
    "mob/villager/librarian.png",
    "mob/villager/priest.png",
    "mob/villager/smith.png",
    "mob/villager/butcher.png",
    "mob/enderdragon/crystal.png",
    "mob/enderdragon/ender.png",
    "mob/enderdragon/ender_eyes.png",
    "mob/enderdragon/shuffle.png",
    "mob/enderdragon/beam.png",
    "item/xporb.png",
    "item/book.png",
    "misc/tunnel.png",
    "misc/explosion.png",
];
/// The first of `SKIN_FILES` that Beta 1.7.3 does not have.
const FIRST_LATE_SKIN: usize = Skin::Enderman as usize;

fn preview_skins() -> Vec<RgbaImage> {
    (0..SKIN_FILES.len())
        .map(|i| {
            if i >= FIRST_LATE_SKIN
                && let Some(own) = late_textures::picture(SKIN_FILES[i])
            {
                let side = own.width().max(own.height());
                let mut square = RgbaImage::new(side, side);
                image::imageops::replace(&mut square, &own, 0, 0);
                return square;
            }
            // A stand-in for the End's sky: a fine grain with nothing in it to repeat.
            if i == Skin::Tunnel as usize {
                return RgbaImage::from_fn(64, 64, |x, y| {
                    let mixed = (x.wrapping_mul(374_761_393))
                        .wrapping_add(y.wrapping_mul(668_265_263))
                        ^ (x * y).wrapping_mul(1_274_126_177);
                    let grey = 40 + ((mixed ^ mixed >> 13) & 63) as u8;
                    Rgba([grey, grey, grey, 255])
                });
            }
            // And for the burst: sixteen discs of smoke, each larger and thinner than the last.
            if i == Skin::Explosion as usize {
                return RgbaImage::from_fn(64, 64, |x, y| {
                    let picture = y / 16 * 4 + x / 16;
                    let away = |p: u32| (p % 16 * 2 + 1).abs_diff(16).pow(2);
                    let inside = away(x) + away(y) < (picture + 3).pow(2).min(200);
                    let grain = (x * 7 + y * 13 + x * y) % 16;
                    let shown = inside && grain + 2 > picture;
                    Rgba([225, 225, 225, if shown { 255 } else { 0 }])
                });
            }
            RgbaImage::from_fn(64, 64, |x, y| {
                let colors = [
                    [150, 180, 220],
                    [220, 155, 155],
                    [130, 100, 75],
                    [220, 220, 210],
                    [220, 210, 160],
                    [80, 170, 70],
                    [70, 150, 100],
                    [190, 190, 180],
                    [90, 65, 55],
                    [160, 155, 145],
                ];
                let color = colors[i % colors.len()];
                let f = if (x / 4 + y / 4) % 2 == 0 { 1. } else { 0.8 };
                Rgba([
                    (color[0] as f32 * f) as u8,
                    (color[1] as f32 * f) as u8,
                    (color[2] as f32 * f) as u8,
                    255,
                ])
            })
        })
        .collect()
}

// Relative configuration belongs to a runtime directory, never to an absolute
// source path on the machine that compiled the executable.
fn local_assets_config(root: &Path) -> Option<PathBuf> {
    let value = fs::read_to_string(root.join(".local/assets-path.txt")).ok()?;
    let value = value.trim().trim_start_matches('\u{feff}');
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    Some(if path.is_absolute() {
        path
    } else {
        root.join(path)
    })
}

pub fn configured_path(explicit: Option<&Path>) -> Option<PathBuf> {
    explicit
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("OXIDE_ASSETS").map(PathBuf::from))
        .or_else(|| local_assets_config(Path::new(".")))
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| assets_config_near_executable(&exe))
        })
}
fn assets_config_near_executable(exe: &Path) -> Option<PathBuf> {
    // Explorer/shortcuts may launch from target/release or an unrelated CWD.
    // Resolve runtime-relative configuration without baking in the build machine.
    exe.parent()?
        .ancestors()
        .take(4)
        .find_map(local_assets_config)
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static JAR_SPLASHES: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The title screen's splashes from the player's jar (`title/splashes.txt`).
#[cfg(target_arch = "wasm32")]
pub fn jar_splashes() -> String {
    JAR_SPLASHES.with(|splashes| splashes.borrow().clone())
}

/// Terrain tiles rewritten at runtime: portal, fire, and the liquid sprites.
const ANIMATED_TILES: [u32; 13] = [14, 31, 47, 205, 206, 207, 222, 223, 237, 238, 239, 254, 255];

/// Rows of tiles in the terrain atlas: Beta's 16, and 16 more below them for the mods' own
/// tiles. A pack's terrain.png is 16 by 16 tiles and is put on top of an atlas twice as tall;
/// a tile is as tall as it is wide, a 16th of the atlas's width.
///
/// Beta's 16 rows, 16 for the mods' tiles, and the two pages of Release 1.0's pictures that a
/// world with its blocks and items is drawn from (`late_textures`).
pub const ATLAS_ROWS: u32 = 64;
/// Tiles in the terrain atlas.
pub const ATLAS_TILES: u32 = 16 * ATLAS_ROWS;
/// The tiles a mod may name: Beta's rows and the mods'.
pub const MOD_TILES: u32 = 512;
/// A bit for each tile of the atlas.
pub type OpaqueTiles = [u64; ATLAS_TILES as usize / 64];

/// Where in the terrain atlas, from 0 to 1 each way, a place on a tile is.
pub fn atlas_uv(tile: u32, u: f32, v: f32) -> [f32; 2] {
    [
        ((tile % 16) as f32 + u) / 16.,
        ((tile / 16) as f32 + v) / ATLAS_ROWS as f32,
    ]
}

/// A pack's terrain.png on top of an atlas of `ATLAS_ROWS` rows, the rest clear.
pub fn tall_atlas(pixels: RgbaImage) -> RgbaImage {
    let side = pixels.width() / 16;
    if pixels.height() == side * ATLAS_ROWS {
        return pixels;
    }
    let mut tall = RgbaImage::new(pixels.width(), side * ATLAS_ROWS);
    image::imageops::replace(&mut tall, &pixels, 0, 0);
    late_textures::paint(&mut tall);
    tall
}

impl Atlas {
    /// Terrain tiles whose texels all pass the alpha test (alpha >= 0.1) and
    /// that no animation rewrites, one bit each, for `mesh::set_opaque_tiles`.
    pub fn opaque_tiles(&self) -> OpaqueTiles {
        let side = self.pixels.width() / 16;
        let (width, height) = (side, side);
        let mut tiles = [0; ATLAS_TILES as usize / 64];
        if width == 0 {
            return tiles;
        }
        let rows = (self.pixels.height() / side).min(ATLAS_ROWS);
        for tile in 0..16 * rows {
            let animated = ANIMATED_TILES.contains(&tile)
                || self
                    .animations
                    .iter()
                    .any(|a| !a.items && a.tiles.contains(&tile));
            let (x, y) = (tile % 16 * width, tile / 16 * height);
            // Unorm 26/255 is the smallest alpha the shader keeps.
            let opaque = !animated
                && (y..y + height)
                    .all(|y| (x..x + width).all(|x| self.pixels.get_pixel(x, y)[3] >= 26));
            if opaque {
                tiles[tile as usize / 64] |= 1 << (tile % 64);
            }
        }
        tiles
    }

    /// The web build's textures: the player's own jar over the generated fallbacks. Nothing
    /// is embedded there, so the jar must hold terrain.png.
    #[cfg(target_arch = "wasm32")]
    pub fn from_jar(jar: Vec<u8>) -> Result<Self> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(jar))
            .context("The chosen file is not a jar or ZIP")?;
        let mut atlas = Self::preview();
        let (terrain, _) = atlas.apply_images(|name| read_archive_image(&mut archive, name))?;
        ensure!(
            terrain,
            "The chosen file has no terrain.png; choose a Minecraft Beta 1.7.3 client jar"
        );
        if let Ok(mut file) = archive.by_name("title/splashes.txt") {
            let mut text = String::new();
            if file.read_to_string(&mut text).is_ok() {
                JAR_SPLASHES.with(|splashes| *splashes.borrow_mut() = text);
            }
        }
        atlas.source = "the player's Beta 1.7.3 jar".into();
        atlas.normalize_skins();
        atlas.ui.normalize();
        Ok(atlas)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(explicit: Option<&Path>, preview_colors: bool) -> Result<Self> {
        if preview_colors {
            return Ok(Self::preview());
        }
        let configured = configured_path(explicit);
        if let Some(path) = configured {
            return Self::from_path(&path)
                .with_context(|| format!("Could not load Beta textures from {}", path.display()));
        }
        for path in [
            PathBuf::from(".local/assets/vanilla-b1.7.3.zip"),
            PathBuf::from(".local/assets/terrain.png"),
            PathBuf::from(".local/minecraft/b1.7.3.jar"),
            PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
                .join(".minecraft/versions/b1.7.3/b1.7.3.jar"),
        ] {
            if path.is_file() {
                return Self::from_path(&path);
            }
        }
        Ok(Self::base())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn from_path(path: &Path) -> Result<Self> {
        Self::base().overlay(path, true)
    }

    /// The downloaded default pack, or the built-in fallbacks marked as missing textures.
    #[cfg(not(target_arch = "wasm32"))]
    fn base() -> Self {
        Self::default_pack().unwrap_or_else(|error| {
            eprintln!("Default textures unavailable: {error:#}");
            let mut atlas = Self::preview();
            atlas.source = "no textures (the default pack is missing)".into();
            atlas.missing_textures = true;
            atlas
        })
    }

    // Never part of the web build, which reads the player's own jar.
    #[cfg(not(target_arch = "wasm32"))]
    fn default_pack() -> Result<Self> {
        ensure!(
            default_textures::ready(),
            "the default pack has not been downloaded"
        );
        let path = default_textures::zip_path();
        let mut archive = zip::ZipArchive::new(File::open(&path)?)
            .with_context(|| format!("Invalid archive: {}", path.display()))?;
        let mut atlas = Self::preview();
        let (terrain, _) = atlas.apply_images(|name| read_archive_image(&mut archive, name))?;
        ensure!(terrain, "The default textures must include terrain.png");
        atlas.source = format!("default textures ({})", path.display());
        atlas.normalize_skins();
        atlas.ui.normalize();
        Ok(atlas)
    }
    pub fn with_pack(mut self, path: &Path) -> Result<Self> {
        // TexturePackCustom.getResourceAsStream: exact ZIP entries, then classpath resources.
        let mut archive = match zip::ZipArchive::new(File::open(path)?) {
            Ok(archive) => archive,
            Err(_) => return Ok(self),
        };
        // The clock under the pack, whose face the pack's own may leave out.
        if self.ui.default_clock.is_none() {
            self.ui.default_clock = Some(self.ui.item_sprite(70));
        }
        let mut pack_font = false;
        let (terrain, _) = self.apply_images(|name| {
            let pixels = read_archive_image(&mut archive, name)?;
            pack_font |= name == "font/default.png" && pixels.is_some();
            Ok(pixels)
        })?;
        self.missing_textures &= !terrain;
        if pack_font {
            self.ui.measure_pack_font();
        }
        self.source = path.display().to_string();
        self.normalize_skins();
        self.ui.normalize();
        self.animations = crate::texture_animation::load_pack(
            &mut archive,
            self.pixels.width() / 16,
            self.ui.layers[2].width() / 16,
        )?;
        Ok(self)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn overlay(self, path: &Path, require_terrain: bool) -> Result<Self> {
        ensure!(path.exists(), "Asset path does not exist");
        let sources = if path.is_file() {
            vec![path.to_path_buf()]
        } else {
            directory_sources(path)?
        };
        let mut atlas = self;
        let mut found = false;
        let mut changed = false;
        for source in sources.into_iter().filter(|p| p.is_file()) {
            let (terrain, images) = atlas.apply_images(|name| read_image(&source, name))?;
            if terrain {
                atlas.source = source.display().to_string();
                atlas.missing_textures = false;
            }
            found |= terrain;
            changed |= images;
        }
        ensure!(
            found || (!require_terrain && changed),
            "No compatible images (terrain.png, font, GUI, or mob textures) was found in the selected installation or its enabled jar mods"
        );
        atlas.normalize_skins();
        atlas.ui.normalize();
        Ok(atlas)
    }

    fn apply_images(
        &mut self,
        mut read: impl FnMut(&str) -> Result<Option<RgbaImage>>,
    ) -> Result<(bool, bool)> {
        let mut found = false;
        let mut changed = false;
        let mut late_items = false;
        for (index, name) in ["pack.png", "gui/unknown_pack.png"].iter().enumerate() {
            if let Ok(Some(pixels)) = read(name) {
                self.pack_icons[index] = pixels;
            }
        }
        for (name, target) in [
            ("misc/grasscolor.png", &mut self.colors.grass),
            ("misc/foliagecolor.png", &mut self.colors.foliage),
        ] {
            if let Some(pixels) = read(name)? {
                ensure!(
                    pixels.dimensions() == (256, 256),
                    "Expected a 256 by 256 Beta colour map: {name}"
                );
                *target = Some(pixels);
                changed = true;
            }
        }
        for (index, name) in UI_FILES.iter().enumerate() {
            if let Some(pixels) = read(name)? {
                self.ui.replace(index, pixels)?;
                changed = true;
                match index {
                    // What a sheet of Beta's leaves empty is the Release 1.0 jar's.
                    1 => late_textures::fill_icons(&mut self.ui.layers[1]),
                    2 => late_items = true,
                    6 => late_textures::fill_effects(&mut self.ui.layers[6]),
                    // With no jar the table's letters are the font's own.
                    3 if late_textures::sheets().is_none() => {
                        self.ui.layers[ALTERNATE_LAYER as usize] = self.ui.layers[3].clone();
                    }
                    _ => {}
                }
            }
        }
        for (index, name) in LATE_UI_FILES.iter().enumerate() {
            if let Some(pixels) = read(name)? {
                let pixels = late_textures::softened(name, pixels);
                self.ui.replace(ENCHANT_LAYER as usize + index, pixels)?;
            }
        }
        if let Some(pixels) = read("terrain.png")? {
            let (width, height) = pixels.dimensions();
            ensure!(
                width == height && width >= 256 && width % 16 == 0 && width <= 4096,
                "Expected a square 16 by 16 terrain atlas, 256 to 4096 pixels; got {width} by {height}"
            );
            self.pixels = tall_atlas(pixels);
            found = true;
            // The maps belong to one terrain atlas: another source's are
            // for other pixels.
            #[cfg(debug_assertions)]
            for (index, name) in ["terrain_n.png", "terrain_s.png"].iter().enumerate() {
                self.material_maps[index] = read(name)
                    .ok()
                    .flatten()
                    .filter(|map| map.dimensions() == (width, height))
                    .map(tall_atlas);
            }
        }
        if late_items {
            late_textures::paint_items(&mut self.pixels, &self.ui.layers[2]);
        }
        for (index, name) in SKIN_FILES.iter().enumerate() {
            if let Some(pixels) = read(name)? {
                let (width, height) = pixels.dimensions();
                // Release 1.0's are of every shape: a crystal's beam is 16 by 256.
                if index >= FIRST_LATE_SKIN {
                    let side = width.max(height);
                    if side.is_power_of_two() && (32..=4096).contains(&side) {
                        let mut square = RgbaImage::new(side, side);
                        image::imageops::replace(&mut square, &pixels, 0, 0);
                        self.skins[index] = square;
                        changed = true;
                    }
                    continue;
                }
                ensure!(
                    (32..=4096).contains(&width)
                        && width % 32 == 0
                        && (height == width || height * 2 == width),
                    "Invalid classic skin dimensions for {name}: {width}x{height}"
                );
                let mut square = RgbaImage::new(width, width);
                image::imageops::overlay(&mut square, &pixels, 0, 0);
                self.skins[index] = square;
                changed = true;
            }
        }
        Ok((found, changed))
    }

    fn normalize_skins(&mut self) {
        // Paintings and particles have independent GPU sheets: a 4K painting atlas
        // must not enlarge every mob/armor layer to 4K.
        let side = self
            .skins
            .iter()
            .enumerate()
            .filter(|(i, _)| !matches!(SKIN_FILES[*i], "art/kz.png" | "particles.png"))
            .map(|(_, p)| p.width())
            .max()
            .unwrap_or(64);
        for (i, skin) in self.skins.iter_mut().enumerate() {
            if SKIN_FILES[i] == "particles.png" {
                late_textures::fill_particles(skin, &self.ui.layers[3]);
            }
            if matches!(SKIN_FILES[i], "art/kz.png" | "particles.png") {
                continue;
            }
            if skin.width() != side {
                *skin =
                    image::imageops::resize(skin, side, side, image::imageops::FilterType::Nearest);
            }
        }
        // A patted pet ghast is a happy one, whose face is painted over this ghast's own.
        crate::pet::ghast::set_skin(&self.skins[Skin::Ghast as usize]);
    }

    pub(crate) fn preview() -> Self {
        // Original development colors, generated in memory for --preview-colors.
        let mut pixels = RgbaImage::new(256, 256);
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            let tile = (y / 16) * 16 + x / 16;
            let color = match tile {
                0 => [195, 220, 170],
                2 | 3 => [127, 92, 59],
                18 => [218, 207, 153],
                19 => [139, 132, 124],
                66 => [238, 243, 247],
                67 => [140, 187, 221],
                17 => [65, 66, 69],
                _ => [150, 151, 148],
            };
            let variation = if (x % 4 == 0) || (y % 4 == 0) {
                0.88
            } else {
                1.0
            };
            *pixel = Rgba([
                (color[0] as f32 * variation) as u8,
                (color[1] as f32 * variation) as u8,
                (color[2] as f32 * variation) as u8,
                255,
            ]);
        }
        Self {
            pixels: tall_atlas(pixels),
            animations: Vec::new(),
            missing_textures: false,
            #[cfg(debug_assertions)]
            material_maps: Default::default(),
            colors: crate::biome::ColorMaps::default(),
            source: "built-in preview colors".into(),
            skins: preview_skins(),
            ui: UiAssets::default(),
            pack_icons: std::array::from_fn(|_| {
                RgbaImage::from_pixel(32, 32, Rgba([128, 128, 128, 255]))
            }),
        }
    }
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn enabled_jar_mods(pack: &Value, instance: &Path) -> Result<Vec<PathBuf>> {
    let components = pack["components"]
        .as_array()
        .context("Invalid MultiMC component list")?;
    let mut paths = Vec::new();
    for component in components {
        if component["disabled"].as_bool().unwrap_or(false) {
            continue;
        }
        if let Some(uid) = component["uid"]
            .as_str()
            .and_then(|s| s.strip_prefix("org.multimc.jarmod."))
        {
            ensure!(
                !uid.is_empty() && uid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "Invalid MultiMC jar-mod identifier"
            );
            paths.push(instance.join("jarmods").join(format!("{uid}.jar")));
        }
    }
    Ok(paths)
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn directory_sources(game: &Path) -> Result<Vec<PathBuf>> {
    let mut sources = Vec::new();
    if let Some(instance) = game.parent() {
        let pack_path = instance.join("mmc-pack.json");
        if pack_path.is_file() {
            let pack: Value = serde_json::from_slice(&fs::read(pack_path)?)?;
            let version = pack["components"]
                .as_array()
                .and_then(|c| c.iter().find(|c| c["uid"] == "net.minecraft"))
                .and_then(|c| c["version"].as_str());
            ensure!(
                version == Some("b1.7.3"),
                "This viewer expects a MultiMC Beta 1.7.3 instance"
            );
            let launcher = instance
                .parent()
                .and_then(Path::parent)
                .context("Invalid MultiMC instance path")?;
            sources.push(
                launcher.join("libraries/com/mojang/minecraft/b1.7.3/minecraft-b1.7.3-client.jar"),
            );
            sources.push(game.join("bin/minecraft.jar"));
            sources.extend(enabled_jar_mods(&pack, instance)?);
        } else {
            sources.extend([
                game.join("versions/b1.7.3/b1.7.3.jar"),
                game.join("bin/minecraft.jar"),
                game.join("minecraft.jar"),
            ]);
        }
    }
    sources.push(game.join("terrain.png"));
    Ok(sources)
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn read_image(path: &Path, name: &str) -> Result<Option<RgbaImage>> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        if name != "terrain.png" {
            return Ok(None);
        }
        return decode_image(&fs::read(path)?).map(Some);
    }
    let mut archive = zip::ZipArchive::new(File::open(path)?)
        .with_context(|| format!("Invalid archive: {}", path.display()))?;
    read_archive_image(&mut archive, name)
}

fn read_archive_image<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Option<RgbaImage>> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if entry.size() > 64 * 1024 * 1024 {
        bail!("{name} is too large");
    }
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    decode_image(&bytes).map(Some)
}

/// The images a texture pack holds under these paths; `None` for each it lacks or that
/// cannot be read. Mods' pictures that a pack replaces are read with it.
#[cfg(not(target_arch = "wasm32"))]
pub fn pack_images(pack: &Path, names: &[&str]) -> Vec<Option<RgbaImage>> {
    let mut archive = File::open(pack)
        .ok()
        .and_then(|file| zip::ZipArchive::new(file).ok());
    names
        .iter()
        .map(|name| {
            let image = read_archive_image(archive.as_mut()?, name).ok()??;
            (image.width() > 0 && image.height() > 0 && image.width().max(image.height()) <= 4096)
                .then_some(image)
        })
        .collect()
}

fn decode_image(bytes: &[u8]) -> Result<RgbaImage> {
    Ok(image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.into_rgba8())
}

#[cfg(test)]
mod tests;

fn pack_text(bytes: &[u8]) -> String {
    // A pack saved as UTF-8 reads the same on every platform. Beta would garble it on
    // Windows, where a legacy code page shows each of its multi-byte characters as two.
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    // TexturePackCustom.func_6485_a: InputStreamReader uses the platform default charset.
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MultiByteToWideChar(
                code_page: u32,
                flags: u32,
                input: *const u8,
                length: i32,
                output: *mut u16,
                capacity: i32,
            ) -> i32;
        }
        let length = bytes.len().min(i32::MAX as usize) as i32;
        let count =
            unsafe { MultiByteToWideChar(0, 0, bytes.as_ptr(), length, std::ptr::null_mut(), 0) };
        if count > 0 {
            let mut wide = vec![0; count as usize];
            if unsafe {
                MultiByteToWideChar(0, 0, bytes.as_ptr(), length, wide.as_mut_ptr(), count)
            } > 0
            {
                return String::from_utf16_lossy(&wide);
            }
        }
    }
    // Elsewhere the default charset is UTF-8, but packs were written on Windows: a single
    // 0xA7 byte is § in cp1252, and Java's lossy decoding would leave its code letter showing.
    // Text that is not UTF-8 is read as Latin-1, which agrees with cp1252 on §.
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

/// Metadata is cached by the same filename/length/modification-time identity as Beta.
#[derive(Clone)]
pub struct TexturePack {
    pub path: Option<PathBuf>,
    pub name: String,
    pub description: [String; 2],
    pub thumbnail: RgbaImage,
    stamp: Option<(u64, std::time::SystemTime)>,
}
impl TexturePack {
    pub fn default_pack(atlas: &Atlas) -> Self {
        Self {
            path: None,
            name: "Default".into(),
            description: ["The default look of Minecraft".into(), String::new()],
            thumbnail: thumbnail(&atlas.pack_icons[0]),
            stamp: None,
        }
    }
    pub fn same_file(&self, other: &Self) -> bool {
        self.path == other.path && self.stamp == other.stamp
    }
    fn custom(
        path: PathBuf,
        stamp: Option<(u64, std::time::SystemTime)>,
        fallback: &RgbaImage,
    ) -> Self {
        let file = File::open(&path).ok();
        Self::from_archive(path, stamp, fallback, file)
    }
    /// A pack named after `path` whose pack.txt and pack.png come from `archive`, which
    /// need not be the file at `path` (bundled packs are read from memory).
    fn from_archive(
        path: PathBuf,
        stamp: Option<(u64, std::time::SystemTime)>,
        fallback: &RgbaImage,
        archive: Option<impl Read + Seek>,
    ) -> Self {
        let mut pack = Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: Some(path.clone()),
            description: Default::default(),
            thumbnail: fallback.clone(),
            stamp,
        };
        if let Some(reader) = archive
            && let Ok(mut archive) = zip::ZipArchive::new(reader)
        {
            if let Ok(mut entry) = archive.by_name("pack.txt") {
                let mut bytes = Vec::new();
                if entry
                    .by_ref()
                    .take(64 * 1024)
                    .read_to_end(&mut bytes)
                    .is_ok()
                {
                    // BufferedReader.readLine accepts CR, LF and CRLF; Java truncates to 34 UTF-16 units.
                    let text = pack_text(&bytes).replace("\r\n", "\n").replace('\r', "\n");
                    for (target, line) in pack.description.iter_mut().zip(text.split('\n')) {
                        let units: Vec<_> = line.encode_utf16().take(34).collect();
                        *target = String::from_utf16_lossy(&units);
                    }
                }
            }
            if let Ok(Some(image)) = read_archive_image(&mut archive, "pack.png") {
                pack.thumbnail = image;
            }
        }
        pack.thumbnail = thumbnail(&pack.thumbnail);
        pack
    }
}

/// Largest thumbnail side kept in memory; enough for a 32-pixel slot at GUI scale 16.
const MAX_THUMBNAIL: u32 = 512;

/// A pack icon kept at its own resolution so the slot can draw it at full detail, squared
/// up (Beta stretches pack.png over the 32x32 slot) and capped so a huge image stays cheap.
fn thumbnail(image: &RgbaImage) -> RgbaImage {
    let side = image.width().max(image.height()).clamp(32, MAX_THUMBNAIL);
    if image.dimensions() == (side, side) {
        return image.clone();
    }
    image::imageops::resize(image, side, side, image::imageops::FilterType::Nearest)
}

pub fn texture_pack_folder() -> PathBuf {
    crate::settings::root().join("texturepacks")
}

/// Whether a pack ZIP brings its own terrain atlas, so it can stand in for the default pack.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn pack_has_terrain(path: &Path) -> bool {
    File::open(path)
        .ok()
        .and_then(|file| zip::ZipArchive::new(file).ok())
        .is_some_and(|mut archive| archive.by_name("terrain.png").is_ok())
}

pub fn texture_packs(
    base: Option<&Path>,
    atlas: &Atlas,
    previous: &[TexturePack],
) -> Result<Vec<TexturePack>> {
    let local = texture_pack_folder();
    fs::create_dir_all(&local)?;
    let mut roots = vec![local];
    if let Some(base) = configured_path(base) {
        let dir = if base.is_dir() {
            Some(base.as_path())
        } else {
            base.parent()
        };
        if let Some(dir) = dir {
            roots.push(dir.join("texturepacks"));
        }
    }
    #[allow(unused_mut)]
    let mut packs = scan_texture_packs(roots, atlas, previous);
    #[cfg(not(target_arch = "wasm32"))]
    bundled_packs::pin(&mut packs, atlas, previous);
    Ok(packs)
}

fn scan_texture_packs(
    roots: Vec<PathBuf>,
    atlas: &Atlas,
    previous: &[TexturePack],
) -> Vec<TexturePack> {
    let mut paths = Vec::new();
    for root in roots {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
                {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    // Default is always first, unless it never arrived and only the fallbacks would show.
    let mut packs = if atlas.missing_textures {
        Vec::new()
    } else {
        vec![TexturePack::default_pack(atlas)]
    };
    for path in paths {
        let stamp = fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.len(), m.modified().ok()?)));
        packs.push(
            previous
                .iter()
                .find(|p| p.path.as_ref() == Some(&path) && p.stamp == stamp)
                .cloned()
                .unwrap_or_else(|| TexturePack::custom(path, stamp, &atlas.pack_icons[1])),
        );
    }
    packs
}
