//! The pet rabbits: release 1.8.9's EntityRabbit, drawn by `entity_mesh` as its ModelRabbit
//! draws it. It goes in hops, as a rabbit does (`Body::tick`).
//!
//! There are eight, one for each texture RenderRabbit has: the six a rabbit is born with, Toast,
//! which the game gives a rabbit named so, and the Killer Bunny. The textures are Minecraft's
//! and are not in the source tree: `pets/rabbit/<file>` in the data folder, 64 by 32 as
//! ModelRabbit's sheet is. Like the other pets' they are downloaded at start-up, or copied
//! out of a Minecraft jar (release 1.8 or later) by `import_textures`. A rabbit with no
//! texture is drawn in one plain color.
//!
//! A model's texture is drawn from a square layer, and there are few of those. A rabbit's
//! sheet is half as high as it is wide, so two furs share a layer, one over the other
//! (`texture`), and the eight take four layers rather than eight.
use super::folder;
use crate::emote::model::{TEXTURE_SIDE, Texture};
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};

/// A rabbit's fur, in RenderRabbit's order: its number is the entity's data 18.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fur {
    Brown,
    White,
    Black,
    /// Black and white: `white_splotched.png`.
    Splotched,
    Gold,
    /// Salt and pepper.
    Salt,
    Toast,
    /// The Killer Bunny: `caerbannog.png`. A pet's is as gentle as the rest.
    Killer,
}

impl Fur {
    pub const ALL: [Self; 8] = [
        Self::Brown,
        Self::White,
        Self::Black,
        Self::Splotched,
        Self::Gold,
        Self::Salt,
        Self::Toast,
        Self::Killer,
    ];

    pub fn from_index(index: u8) -> Self {
        Self::ALL[usize::from(index) % Self::ALL.len()]
    }

    /// The name the options file keeps.
    pub(super) fn key(self) -> &'static str {
        [
            "rabbit_brown",
            "rabbit_white",
            "rabbit_black",
            "rabbit_splotched",
            "rabbit_gold",
            "rabbit_salt",
            "rabbit_toast",
            "rabbit_killer",
        ][self as usize]
    }

    pub(super) fn label(self) -> &'static str {
        [
            "Brown Rabbit",
            "White Rabbit",
            "Black Rabbit",
            "Black & White Rabbit",
            "Gold Rabbit",
            "Salt & Pepper Rabbit",
            "Toast",
            "Killer Bunny",
        ][self as usize]
    }

    /// The texture's file name, as RenderRabbit names it.
    pub(super) fn file(self) -> &'static str {
        [
            "brown.png",
            "white.png",
            "black.png",
            "white_splotched.png",
            "gold.png",
            "salt.png",
            "toast.png",
            "caerbannog.png",
        ][self as usize]
    }

    /// The color of the plain sheet drawn when Minecraft's own is not there.
    fn color(self) -> [u8; 3] {
        [
            [134, 100, 70],
            [240, 240, 236],
            [42, 40, 44],
            [200, 200, 198],
            [226, 196, 120],
            [150, 142, 132],
            [176, 132, 92],
            [250, 244, 244],
        ][self as usize]
    }
}

/// A pair of furs' sheets, one over the other, for each two of `Fur::ALL`.
static TEXTURES: Mutex<Option<[Arc<Texture>; 4]>> = Mutex::new(None);

/// The texture a fur is drawn from, read the first time one is asked for, and whether the fur
/// is the lower half of it: Minecraft's own from `pets/rabbit`, or a plain sheet of the
/// rabbit's color.
pub fn texture(fur: Fur) -> (Arc<Texture>, bool) {
    let mut textures = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    let pairs = textures.get_or_insert_with(|| {
        // Tests draw the plain sheets: they do not read the player's data folder. A capture
        // test is shown the real ones by naming a pets folder in OXIDE_TEST_PETS.
        let pets = if cfg!(test) {
            std::env::var_os("OXIDE_TEST_PETS").map(std::path::PathBuf::from)
        } else {
            Some(folder())
        };
        let sheets = Fur::ALL.map(|fur| {
            let path = pets
                .as_ref()
                .map(|pets| pets.join("rabbit").join(fur.file()));
            let bytes = path.as_ref().and_then(|path| crate::fs::read(path).ok());
            match bytes.as_deref().map(sheet) {
                Some(Ok(sheet)) => sheet,
                Some(Err(error)) => {
                    eprintln!("Pet texture skipped ({}): {error:#}", fur.file());
                    plain(fur.color())
                }
                None => plain(fur.color()),
            }
        });
        std::array::from_fn(|pair| stack(&sheets[pair * 2], &sheets[pair * 2 + 1]))
    });
    (pairs[fur as usize / 2].clone(), fur as usize % 2 == 1)
}

/// Forgets the textures, so files added to the folder show.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn forget() {
    *TEXTURES.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A sheet from a PNG, as half a layer: one 64 by 32 or a multiple of it, as ModelRabbit's
/// and ModelEnderman's are, scaled down to that.
pub(super) fn sheet(bytes: &[u8]) -> Result<RgbaImage> {
    super::wide_texture(bytes)?;
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("not a PNG this client can read")?
        .to_rgba8();
    ensure!(image.width() > 0, "the texture is empty");
    Ok(image::imageops::resize(
        &image,
        TEXTURE_SIDE,
        TEXTURE_SIDE / 2,
        image::imageops::FilterType::Nearest,
    ))
}

/// A sheet of one color, a little darker in a scatter of its pixels.
pub(super) fn plain([r, g, b]: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(TEXTURE_SIDE, TEXTURE_SIDE / 2, |x, y| {
        let shade = if (x * 7 + y * 13) % 5 == 0 { 9 } else { 10 };
        let dim = |c: u8| (u16::from(c) * shade / 10) as u8;
        Rgba([dim(r), dim(g), dim(b), 255])
    })
}

/// Two sheets as one layer's texture: `upper` in its top half, `lower` in its bottom half.
pub(super) fn stack(upper: &RgbaImage, lower: &RgbaImage) -> Arc<Texture> {
    let mut layer = RgbaImage::new(TEXTURE_SIDE, TEXTURE_SIDE);
    image::imageops::replace(&mut layer, upper, 0, 0);
    image::imageops::replace(&mut layer, lower, 0, i64::from(TEXTURE_SIDE / 2));
    let mut png = Vec::new();
    layer
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a layer made here can be written");
    Texture::from_png(&png).expect("a layer made here can be read")
}

#[cfg(test)]
mod tests;
