//! The pet dragons: the mini ender dragon and the red dragon.
//!
//! Both are release 1.6.4's EntityDragon at `SCALE`, drawn by `entity_mesh` as ModelDragon and
//! RenderDragon draw it. Their textures are Minecraft's own and are not in the source tree:
//! `pets/dragon/dragon.png` and `dragon_eyes.png` in the data folder, 256 pixels square as
//! ModelDragon's sheet is (or a multiple). Like the other pets' they are downloaded at
//! start-up, or copied out of a Minecraft jar (release 1.0 or later) by `import_textures`.
//!
//! Minecraft never had its red dragon, so it has no texture of its own: it wears the ender
//! dragon's, painted red here (`redden`), unless the folder has a `red.png` (and a
//! `red_eyes.png`) drawn for it. A dragon with no texture is drawn in one plain color.
//!
//! A model's texture is drawn from a layer `TEXTURE_SIDE` pixels square, a quarter of the
//! sheet's side. A dragon an eighth of the size needs no more than half of its sheet's
//! pixels, so the sheet is halved and kept as `TILES` by `TILES` layers (`Tiles`), and
//! `entity_mesh` cuts the model's faces along their edges.
use crate::emote::model::{TEXTURE_SIDE, Texture};
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};

/// The dragons' size against EntityDragon's, grown and young.
pub const SCALE: (f32, f32) = (0.125, 0.085);
/// ModelDragon's textureWidth and textureHeight.
pub const SHEET: u32 = 256;
/// How many layers the sheet is kept in along each side.
pub const TILES: usize = 2;
/// The largest texture file read.
const MAX_SIDE: u32 = 1024;

/// The files in `pets/dragon` that are Minecraft's: the dragon and the glow of its eyes.
pub(super) const FILES: [&str; 2] = ["dragon.png", "dragon_eyes.png"];

/// A sheet's layers, row by row. A tile with nothing drawn on it has none.
pub type Tiles = [Option<Arc<Texture>>; TILES * TILES];

/// A dragon's textures: its skin, and what of it glows.
pub struct Sheets {
    pub skin: Tiles,
    pub eyes: Tiles,
}

static SHEETS: Mutex<Option<[Arc<Sheets>; 2]>> = Mutex::new(None);

/// The ender dragon's textures or the red dragon's, read the first time one is asked for.
pub fn sheets(red: bool) -> Arc<Sheets> {
    let mut sheets = SHEETS.lock().unwrap_or_else(|e| e.into_inner());
    sheets.get_or_insert_with(load)[usize::from(red)].clone()
}

/// Forgets the textures, so files added to the folder show.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn forget() {
    *SHEETS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn load() -> [Arc<Sheets>; 2] {
    // Tests draw the plain dragons: they do not read the player's data folder. A capture test
    // is shown the real ones by naming a pets folder in OXIDE_TEST_PETS.
    let folder = if cfg!(test) {
        std::env::var_os("OXIDE_TEST_PETS").map(std::path::PathBuf::from)
    } else {
        Some(super::folder())
    };
    let read = |name: &str| {
        let path = folder.as_ref()?.join("dragon").join(name);
        let bytes = crate::fs::read(&path).ok()?;
        sheet(&bytes)
            .inspect_err(|error| eprintln!("Pet texture skipped ({}): {error:#}", path.display()))
            .ok()
    };
    let (skin, eyes) = (read(FILES[0]), read(FILES[1]));
    let red_skin = read("red.png")
        .or_else(|| skin.as_ref().map(redden))
        .unwrap_or_else(|| plain([156, 30, 24]));
    let red_eyes = read("red_eyes.png").or_else(|| eyes.as_ref().map(redden));
    let skin = skin.unwrap_or_else(|| plain([38, 34, 46]));
    let both = |skin: &RgbaImage, eyes: Option<&RgbaImage>| {
        Arc::new(Sheets {
            skin: tiles(skin, 0.5),
            // The glow is a few pixels: half a pixel of it is still drawn.
            eyes: eyes.map_or_else(|| [const { None }; TILES * TILES], |eyes| tiles(eyes, 0.25)),
        })
    };
    [
        both(&skin, eyes.as_ref()),
        both(&red_skin, red_eyes.as_ref()),
    ]
}

/// The size of a dragon's sheet in a PNG: square, and ModelDragon's 256 pixels or a multiple.
pub(super) fn check(bytes: &[u8]) -> Result<u32> {
    let (width, height) =
        image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png)
            .into_dimensions()
            .context("not a PNG")?;
    ensure!(
        width == height && width >= SHEET && width % SHEET == 0 && width <= MAX_SIDE,
        "a dragon's texture is {SHEET} pixels square, or a multiple up to {MAX_SIDE}; this is \
         {width} by {height}"
    );
    Ok(width)
}

fn sheet(bytes: &[u8]) -> Result<RgbaImage> {
    check(bytes)?;
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("not a PNG this client can read")?;
    Ok(image.to_rgba8())
}

/// A sheet as its layers: scaled to `TILES` layers a side, each pixel the mean of the opaque
/// part of what it covers and drawn where at least `cover` of that is opaque, then cut up.
fn tiles(sheet: &RgbaImage, cover: f32) -> Tiles {
    let side = TEXTURE_SIDE * TILES as u32;
    let step = sheet.width() / side;
    let fitted = RgbaImage::from_fn(side, side, |x, y| {
        let (mut sum, mut opaque) = ([0_u32; 3], 0_u32);
        for dy in 0..step {
            for dx in 0..step {
                let Rgba([r, g, b, a]) = *sheet.get_pixel(x * step + dx, y * step + dy);
                for (sum, c) in sum.iter_mut().zip([r, g, b]) {
                    *sum += u32::from(c) * u32::from(a);
                }
                opaque += u32::from(a);
            }
        }
        if opaque == 0 || (opaque as f32) < cover * (255 * step * step) as f32 {
            return Rgba([0; 4]);
        }
        let [r, g, b] = sum.map(|sum| (sum / opaque) as u8);
        Rgba([r, g, b, 255])
    });
    std::array::from_fn(|index| {
        let x = (index % TILES) as u32 * TEXTURE_SIDE;
        let y = (index / TILES) as u32 * TEXTURE_SIDE;
        let tile = image::imageops::crop_imm(&fitted, x, y, TEXTURE_SIDE, TEXTURE_SIDE).to_image();
        if tile.pixels().all(|pixel| pixel[3] == 0) {
            return None;
        }
        let mut png = Vec::new();
        tile.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .ok()?;
        Texture::from_png(&png).ok()
    })
}

/// A sheet of one color, a little darker in a scatter of its pixels.
fn plain([r, g, b]: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(SHEET, SHEET, |x, y| {
        let shade = if (x / 2 * 7 + y / 2 * 13) % 5 == 0 {
            8
        } else {
            10
        };
        let dim = |c: u8| (u16::from(c) * shade / 10) as u8;
        Rgba([dim(r), dim(g), dim(b), 255])
    })
}

/// The ender dragon's sheet as the red dragon's. Its black hide turns red, deep in the dark
/// and scarlet where the hide is lit; the grey of its bones, claws and scales turns to the
/// warm color of horn; and the purple of its eyes and mouth, which glows, turns amber.
fn redden(sheet: &RgbaImage) -> RgbaImage {
    let mut red = sheet.clone();
    for pixel in red.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        if a == 0 {
            continue;
        }
        let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let saturation = if most > 0. { (most - least) / most } else { 0. };
        let color = if saturation > 0.35 {
            [most, most * 0.66, most * 0.1]
        } else {
            let hide = [0.34 + most * 2.2, 0.03 + most * 0.3, 0.02 + most * 0.22];
            let horn = [most * 1.4, most * 1.14, most * 0.74];
            // Where grey stops being hide and starts being horn.
            let t = ((most - 0.3) / 0.2).clamp(0., 1.);
            let t = t * t * (3. - 2. * t);
            [0, 1, 2].map(|i| hide[i] + (horn[i] - hide[i]) * t)
        };
        let [r, g, b] = color.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
        pixel.0 = [r, g, b, a];
    }
    red
}

#[cfg(test)]
mod tests;
