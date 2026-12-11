//! The pet parrots: release 1.12's EntityParrot, drawn by `entity_mesh` as its ModelParrot
//! draws it. A parrot flies beside its owner's shoulder, and while there is music to hear it
//! comes down beside them and dances, as a parrot by a jukebox does (`Body::fly`).
//!
//! There are five, one for each texture RenderParrot has. The textures are Minecraft's and are
//! not in the source tree: `pets/parrot/<file>` in the data folder, 32 pixels square as
//! ModelParrot's sheet is. Like the other pets' they are downloaded at start-up, or copied
//! out of a Minecraft jar (release 1.12 or later) by `import_textures`. A parrot with no
//! texture is drawn in one plain color.
//!
//! A parrot's sheet is a quarter of a texture layer, so four plumages share one, a corner
//! each (`texture`), and the five take two layers.
use super::folder;
use crate::emote::model::{TEXTURE_SIDE, Texture};
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};

/// ModelParrot's textureWidth and textureHeight: half a layer's side.
const SHEET: u32 = TEXTURE_SIDE / 2;

/// A parrot's plumage, in RenderParrot's order: its number is the entity's data 18, as
/// EntityParrot's variant is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plumage {
    Red,
    Blue,
    Green,
    /// Yellow and blue: `parrot_yellow_blue.png`.
    Cyan,
    Grey,
}

impl Plumage {
    pub const ALL: [Self; 5] = [Self::Red, Self::Blue, Self::Green, Self::Cyan, Self::Grey];

    pub fn from_index(index: u8) -> Self {
        Self::ALL[usize::from(index) % Self::ALL.len()]
    }

    /// The name the options file keeps.
    pub(super) fn key(self) -> &'static str {
        [
            "parrot_red",
            "parrot_blue",
            "parrot_green",
            "parrot_cyan",
            "parrot_grey",
        ][self as usize]
    }

    pub(super) fn label(self) -> &'static str {
        [
            "Red Parrot",
            "Blue Parrot",
            "Green Parrot",
            "Cyan Parrot",
            "Grey Parrot",
        ][self as usize]
    }

    /// The texture's file name, as RenderParrot names it.
    pub(super) fn file(self) -> &'static str {
        [
            "parrot_red_blue.png",
            "parrot_blue.png",
            "parrot_green.png",
            "parrot_yellow_blue.png",
            "parrot_grey.png",
        ][self as usize]
    }

    /// The color of the plain sheet drawn when Minecraft's own is not there.
    fn color(self) -> [u8; 3] {
        [
            [214, 44, 36],
            [40, 76, 200],
            [96, 190, 40],
            [40, 180, 210],
            [150, 150, 150],
        ][self as usize]
    }
}

/// Four plumages' sheets to a layer, a corner each, for each four of `Plumage::ALL`.
static TEXTURES: Mutex<Option<[Arc<Texture>; 2]>> = Mutex::new(None);

/// The texture a plumage is drawn from, read the first time one is asked for, and the corner
/// of it the plumage has, in the layer's pixels: Minecraft's own from `pets/parrot`, or a
/// plain sheet of the parrot's color.
pub fn texture(plumage: Plumage) -> (Arc<Texture>, [u8; 2]) {
    let mut textures = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    let layers = textures.get_or_insert_with(|| {
        // Tests draw the plain sheets: they do not read the player's data folder. A capture
        // test is shown the real ones by naming a pets folder in OXIDE_TEST_PETS.
        let pets = if cfg!(test) {
            std::env::var_os("OXIDE_TEST_PETS").map(std::path::PathBuf::from)
        } else {
            Some(folder())
        };
        let sheets = Plumage::ALL.map(|plumage| {
            let path = pets
                .as_ref()
                .map(|pets| pets.join("parrot").join(plumage.file()));
            let bytes = path.as_ref().and_then(|path| crate::fs::read(path).ok());
            match bytes.as_deref().map(sheet) {
                Some(Ok(sheet)) => sheet,
                Some(Err(error)) => {
                    eprintln!("Pet texture skipped ({}): {error:#}", plumage.file());
                    plain(plumage.color())
                }
                None => plain(plumage.color()),
            }
        });
        std::array::from_fn(|layer| {
            let mut image = RgbaImage::new(TEXTURE_SIDE, TEXTURE_SIDE);
            for (index, sheet) in sheets.iter().enumerate().skip(layer * 4).take(4) {
                let [x, y] = corner(index);
                image::imageops::replace(&mut image, sheet, i64::from(x), i64::from(y));
            }
            let mut png = Vec::new();
            image
                .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("a layer made here can be written");
            Texture::from_png(&png).expect("a layer made here can be read")
        })
    });
    let index = plumage as usize;
    (layers[index / 4].clone(), corner(index))
}

/// The corner of its layer the `index`th plumage has: four to a layer, row by row.
fn corner(index: usize) -> [u8; 2] {
    let side = SHEET as u8;
    [(index % 2) as u8 * side, (index / 2 % 2) as u8 * side]
}

/// Forgets the textures, so files added to the folder show.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn forget() {
    *TEXTURES.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The size of a parrot's sheet in a PNG: square, and ModelParrot's 32 pixels or a multiple.
pub(super) fn check(bytes: &[u8]) -> Result<u32> {
    let (width, height) =
        image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png)
            .into_dimensions()
            .context("not a PNG")?;
    ensure!(
        width == height && width >= SHEET && width % SHEET == 0 && width <= 1024,
        "a parrot's texture is {SHEET} pixels square, or a multiple; this is {width} by {height}"
    );
    Ok(width)
}

/// A parrot's sheet from a PNG, as a quarter of a layer: scaled down to ModelParrot's size.
fn sheet(bytes: &[u8]) -> Result<RgbaImage> {
    check(bytes)?;
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("not a PNG this client can read")?
        .to_rgba8();
    Ok(image::imageops::resize(
        &image,
        SHEET,
        SHEET,
        image::imageops::FilterType::Nearest,
    ))
}

/// A sheet of one color, a little darker in a scatter of its pixels.
fn plain([r, g, b]: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(SHEET, SHEET, |x, y| {
        let shade = if (x * 7 + y * 13) % 5 == 0 { 9 } else { 10 };
        let dim = |c: u8| (u16::from(c) * shade / 10) as u8;
        Rgba([dim(r), dim(g), dim(b), 255])
    })
}

#[cfg(test)]
mod tests;
