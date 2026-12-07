//! The pets that walk upright: the mini player, Herobrine and the enderman, all mini.
//!
//! The mini player is the player's own model (ModelBiped) half the size, in its owner's skin,
//! which the game hands over each frame (`set_owner_look`): the layer their own skin is drawn
//! from. Until it has one it is drawn in the default skin.
//!
//! Herobrine is the same model in a skin of its own:
//! `pets/herobrine/herobrine.png` in the data folder, a player's skin 64 pixels square or 64
//! by 32. A young one is the baby: its body half the size again under a head nearly as large
//! as before, as ModelBiped draws a child but more so. Without the skin it is drawn in the
//! default one.
//!
//! The enderman is release 1.6.4's EntityEnderman half the size, drawn by `entity_mesh` as
//! ModelEnderman and RenderEnderman draw it, its eyes unlit so that they glow. Its textures
//! are Minecraft's: `pets/enderman/enderman.png` and `enderman_eyes.png`, 64 by 32 each, which
//! share a layer one over the other as the rabbits' do. Without them it is drawn plain.
//!
//! None of these is in the source tree. Like the other pets' they are downloaded at
//! start-up; the enderman's also come out of a Minecraft jar (release 1.0 or later) by
//! `import_textures`.
use super::rabbit::{plain, sheet, stack};
use crate::emote::model::{TEXTURE_SIDE, Texture};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    io::Cursor,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// How large a mini player and a mini Herobrine are against a player.
pub const HEROBRINE_SCALE: f32 = 0.5;
/// The baby's body against the mini's, and its head against the mini's: a child's are a half
/// and three quarters in ModelBiped.
pub const BABY: (f32, f32) = (0.5, 0.9);
/// How large the enderman is against EntityEnderman, grown and young.
pub const ENDERMAN_SCALE: (f32, f32) = (0.5, 0.3);

/// Herobrine's skin, in `pets/herobrine`.
pub(super) const HEROBRINE_FILE: &str = "herobrine.png";
/// The enderman and the glow of its eyes, in `pets/enderman`.
pub(super) const ENDERMAN_FILES: [&str; 2] = ["enderman.png", "enderman_eyes.png"];

/// Herobrine's skin as a layer, and whether it is laid out as release 1.8's skins are: 64
/// pixels square, with a left arm and leg of their own.
pub struct Skin {
    pub texture: Arc<Texture>,
    pub modern: bool,
}

struct Textures {
    herobrine: Option<Arc<Skin>>,
    enderman: Arc<Texture>,
}

static TEXTURES: Mutex<Option<Textures>> = Mutex::new(None);

/// The look of the pet's owner: the layer their skin is drawn from, and how it is laid out.
/// The game has one owner; each test has its own, on its own thread.
#[cfg(not(test))]
static OWNER: Mutex<Option<crate::player_appearance::Look>> = Mutex::new(None);
#[cfg(test)]
thread_local! {
    static OWNER: std::cell::Cell<Option<crate::player_appearance::Look>> =
        const { std::cell::Cell::new(None) };
}

/// Tells the mini player whose skin to wear: its owner's, as the game has it this frame.
pub fn set_owner_look(look: Option<crate::player_appearance::Look>) {
    #[cfg(not(test))]
    {
        *OWNER.lock().unwrap_or_else(|e| e.into_inner()) = look;
    }
    #[cfg(test)]
    OWNER.with(|owner| owner.set(look));
}

/// The owner's look, for the mini player to be drawn in; `None` before the game has one.
pub fn owner_look() -> Option<crate::player_appearance::Look> {
    #[cfg(not(test))]
    {
        *OWNER.lock().unwrap_or_else(|e| e.into_inner())
    }
    #[cfg(test)]
    OWNER.with(|owner| owner.get())
}

fn with<R>(read: impl FnOnce(&Textures) -> R) -> R {
    let mut textures = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    read(textures.get_or_insert_with(load))
}

/// Herobrine's skin, read the first time it is asked for; `None` when the folder has none.
pub fn herobrine() -> Option<Arc<Skin>> {
    with(|textures| textures.herobrine.clone())
}

/// The enderman's texture, read the first time it is asked for: itself in the upper half and
/// the glow of its eyes in the lower.
pub fn enderman() -> Arc<Texture> {
    with(|textures| textures.enderman.clone())
}

/// Forgets the textures, so files added to the folder show.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn forget() {
    *TEXTURES.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn load() -> Textures {
    // Tests draw the plain ones: they do not read the player's data folder. A capture test is
    // shown the real ones by naming a pets folder in OXIDE_TEST_PETS.
    let pets: Option<PathBuf> = if cfg!(test) {
        std::env::var_os("OXIDE_TEST_PETS").map(PathBuf::from)
    } else {
        Some(super::folder())
    };
    let read = |folder: &str, file: &str| {
        let path = pets.as_ref()?.join(folder).join(file);
        Some((crate::fs::read(&path).ok()?, path))
    };
    let herobrine = read("herobrine", HEROBRINE_FILE).and_then(|(bytes, path)| {
        skin(&bytes)
            .inspect_err(|error| eprintln!("Pet texture skipped ({}): {error:#}", path.display()))
            .ok()
            .map(Arc::new)
    });
    let half = |file: &str| {
        let (bytes, path) = read("enderman", file)?;
        sheet(&bytes)
            .inspect_err(|error| eprintln!("Pet texture skipped ({}): {error:#}", path.display()))
            .ok()
    };
    let body = half(ENDERMAN_FILES[0]).unwrap_or_else(|| plain([24, 22, 30]));
    // Without its eyes' texture nothing of it glows.
    let eyes =
        half(ENDERMAN_FILES[1]).unwrap_or_else(|| RgbaImage::new(TEXTURE_SIDE, TEXTURE_SIDE / 2));
    Textures {
        herobrine,
        enderman: stack(&body, &eyes),
    }
}

/// Whether a PNG is a player's skin, and one laid out as release 1.8's are: 64 pixels square
/// or a multiple, where one twice as wide as it is high is the older kind.
pub(super) fn check_skin(bytes: &[u8]) -> Result<bool> {
    let (width, height) =
        image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png)
            .into_dimensions()
            .context("not a PNG")?;
    ensure!(
        width >= 64 && width % 64 == 0 && width <= 1024 && (height == width || height * 2 == width),
        "a skin is 64 pixels square or 64 by 32, or a multiple; this is {width} by {height}"
    );
    Ok(height == width)
}

/// A skin from a PNG, fitted to a layer: a square one fills it, and an older one is its top
/// half, as the players' own skins are kept.
fn skin(bytes: &[u8]) -> Result<Skin> {
    let modern = check_skin(bytes)?;
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("not a PNG this client can read")?
        .to_rgba8();
    let height = if modern {
        TEXTURE_SIDE
    } else {
        TEXTURE_SIDE / 2
    };
    let fitted = image::imageops::resize(
        &image,
        TEXTURE_SIDE,
        height,
        image::imageops::FilterType::Nearest,
    );
    let mut layer = RgbaImage::new(TEXTURE_SIDE, TEXTURE_SIDE);
    image::imageops::replace(&mut layer, &fitted, 0, 0);
    let mut png = Vec::new();
    layer
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .context("the skin could not be written")?;
    Ok(Skin {
        texture: Texture::from_png(&png)?,
        modern,
    })
}

#[cfg(test)]
mod tests;
