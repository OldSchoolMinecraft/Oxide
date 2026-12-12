//! The happy ghast: what a patted mini ghast is for a while (`Body::patted`), grown or young.
//!
//! Its body and tentacles are release 1.21.6's HappyGhastModel's (`TENTACLES`). Its face is
//! Oxide's own: Beta's ghast with its tears gone, its brows up and a smile, painted by hand
//! over Beta's `mob/ghast.png`. Beta's texture is the game's and is not in the source tree,
//! so the face is kept here as what the painting changed (`FACE`): thirty-two pixels of the
//! ghast's front. They are painted over the ghast's own texture as the textures are read
//! (`set_skin`, from `assets::Atlas`), which makes of Beta's texture exactly the painted one,
//! and of a texture pack's ghast that pack's ghast with the same face. Nothing is downloaded
//! for it, and every client has it.

use crate::emote::model::Texture;
use image::RgbaImage;
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};

/// The pixels across ModelGhast's sheet, and down it: the face is counted in these.
const SHEET: (u32, u32) = (64, 32);

/// The happy face: each pixel the painting changed, as its place on ModelGhast's sheet and
/// its color there (red, green, blue, opacity). The ghast's front is the sixteen pixels
/// square from (16, 16): the brows are on rows 16 to 19, the tears that are gone ran down
/// rows 22 to 26, and the corners of the smile are on row 27.
pub const FACE: [(u32, u32, [u8; 4]); 32] = [
    (21, 16, [239, 239, 239, 255]),
    (26, 16, [238, 238, 238, 255]),
    (27, 16, [239, 239, 239, 255]),
    (19, 17, [240, 240, 240, 251]),
    (20, 17, [188, 188, 188, 254]),
    (21, 17, [188, 188, 188, 252]),
    (26, 17, [189, 189, 189, 248]),
    (27, 17, [187, 187, 187, 252]),
    (28, 17, [240, 240, 240, 244]),
    (19, 18, [188, 188, 188, 252]),
    (20, 18, [240, 240, 240, 254]),
    (21, 18, [240, 240, 240, 251]),
    (26, 18, [241, 241, 241, 244]),
    (27, 18, [239, 239, 239, 252]),
    (28, 18, [189, 189, 189, 248]),
    (19, 19, [239, 239, 239, 255]),
    (28, 19, [238, 238, 238, 255]),
    (20, 22, [239, 239, 239, 255]),
    (21, 22, [240, 240, 240, 255]),
    (22, 22, [240, 240, 240, 255]),
    (25, 22, [240, 240, 240, 255]),
    (26, 22, [240, 240, 240, 255]),
    (27, 22, [240, 240, 240, 255]),
    (20, 23, [240, 240, 240, 255]),
    (22, 23, [240, 240, 240, 255]),
    (25, 23, [240, 240, 240, 255]),
    (27, 23, [240, 240, 240, 255]),
    (20, 24, [240, 240, 240, 255]),
    (27, 25, [239, 239, 239, 255]),
    (20, 26, [240, 240, 240, 255]),
    (21, 27, [200, 200, 200, 255]),
    (26, 27, [200, 200, 200, 255]),
];

/// HappyGhastModel's nine tentacles: how long each is, in the order ModelGhast has its own
/// (three rows of three from the front, the middle row half a place to the left).
pub const TENTACLES: [f32; 9] = [5., 7., 4., 5., 5., 7., 8., 8., 5.];

/// The happy ghast's sheet from a ghast's: `skin` is ModelGhast's sheet, its upper half if
/// it is square (as the atlas keeps a skin), 64 pixels across or a multiple of that. The
/// face is painted over it, each of its pixels as many pixels square as the sheet is larger.
/// None for what is no such sheet.
pub fn painted(skin: &RgbaImage) -> Option<RgbaImage> {
    let (width, height) = skin.dimensions();
    let scale = width / SHEET.0;
    if scale == 0 || width % SHEET.0 != 0 || height < SHEET.1 * scale {
        return None;
    }
    let mut sheet = image::imageops::crop_imm(skin, 0, 0, width, SHEET.1 * scale).to_image();
    for (x, y, color) in FACE {
        for dy in 0..scale {
            for dx in 0..scale {
                sheet.put_pixel(x * scale + dx, y * scale + dy, image::Rgba(color));
            }
        }
    }
    Some(sheet)
}

/// The happy ghast's texture, made of the ghast's own.
static HAPPY: Mutex<Option<Arc<Texture>>> = Mutex::new(None);

/// The ghast's texture has been read, from the game's own or a texture pack's: the happy
/// ghast's is made of it (`painted`).
pub fn set_skin(skin: &RgbaImage) {
    let texture = painted(skin).and_then(|sheet| {
        let mut png = Vec::new();
        sheet
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .ok()?;
        // A sheet twice as wide as it is high, fitted to a layer as a cat's is.
        Texture::from_png(&png).ok()
    });
    *HAPPY.lock().unwrap_or_else(|e| e.into_inner()) = texture;
}

/// The happy ghast's texture; none before the ghast's own has been read.
pub fn texture() -> Option<Arc<Texture>> {
    HAPPY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests;
