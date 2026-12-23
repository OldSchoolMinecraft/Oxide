//! Release 1.0's pictures, for worlds whose rules have what came after Beta 1.7.3.
//!
//! They are the player's own: read out of a Release 1.0 client jar on this machine, never
//! shipped. Its `terrain.png` and `gui/items.png` go on two pages of the terrain atlas of
//! their own (`TERRAIN_PAGE`, `ITEM_PAGE`), so that no tile of Beta's or of a mod's is
//! touched, and the parts of `gui/icons.png` Beta's leaves empty are filled in. A texture
//! pack made for 1.8 or later wins: what it draws in a place Beta has nothing is used.
//!
//! With no jar the pages are painted from the Beta textures there are (`STAND_INS`): plain,
//! but nothing is missing or unreadable.
use crate::potions;
use image::{GenericImageView, Rgba, RgbaImage, imageops};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The first tile of Release 1.0's `terrain.png`, and of its `gui/items.png`.
pub const TERRAIN_PAGE: u16 = 512;
pub const ITEM_PAGE: u16 = 768;

/// The file in the data folder's `assets` a player may put the jar at, and the one that may
/// hold the path of a jar that is somewhere else.
pub const JAR_NAME: &str = "release-1.0.jar";
pub const PATH_NAME: &str = "release-1.0.txt";

/// The tiles of 1.0's `terrain.png` drawn here that Beta 1.7.3's has nothing in.
const ADDED: [u16; 35] = [
    54, 76, 77, 78, 85, 100, 101, 111, 125, 126, 127, 136, 137, 138, 139, 141, 142, 143, 148, 154,
    155, 156, 157, 158, 159, 166, 167, 174, 175, 182, 183, 224, 226, 227, 228,
];
/// Those of `gui/items.png`.
const ADDED_ITEMS: [u16; 33] = [
    61, 62, 91, 105, 106, 107, 108, 109, 121, 122, 123, 124, 125, 137, 138, 139, 140, 141, 154,
    155, 156, 157, 172, 173, 242, 243, 244, 245, 246, 247, 248, 249, 250,
];

/// The bow being drawn, in three pictures, and the bow itself.
const DRAWN_BOW: [u16; 3] = [101, 117, 133];
const BOW: u16 = 21;

/// For each added tile of the terrain, the Beta tile it is painted from when there is no jar,
/// and the colour that is laid on it.
const STAND_INS: [(u16, u16, [u8; 3]); 34] = [
    (54, 1, [225, 225, 225]),
    (100, 36, [205, 220, 200]),
    (101, 16, [225, 225, 225]),
    (76, 53, [70, 140, 50]),
    (77, 3, [170, 150, 175]),
    (78, 19, [150, 125, 160]),
    (85, 83, [200, 200, 200]),
    (111, 88, [140, 170, 70]),
    (127, 88, [140, 170, 70]),
    (126, 113, [230, 200, 180]),
    (125, 113, [200, 150, 110]),
    (141, 113, [240, 240, 240]),
    (142, 113, [230, 215, 190]),
    (136, 118, [130, 190, 70]),
    (137, 102, [130, 190, 70]),
    (138, 22, [90, 90, 90]),
    (139, 22, [70, 70, 70]),
    (143, 53, [70, 140, 50]),
    (148, 49, [225, 235, 235]),
    (154, 22, [90, 90, 90]),
    (155, 22, [80, 80, 80]),
    (156, 22, [120, 120, 120]),
    (157, 80, [220, 190, 120]),
    (158, 176, [150, 190, 150]),
    (159, 176, [190, 210, 160]),
    (166, 37, [190, 60, 60]),
    (167, 37, [90, 60, 120]),
    (174, 37, [90, 150, 130]),
    (175, 176, [250, 250, 200]),
    (182, 37, [150, 90, 90]),
    (183, 37, [120, 60, 60]),
    (224, 7, [100, 50, 60]),
    (226, 89, [190, 60, 50]),
    (228, 91, [200, 50, 50]),
];

/// What was read from the jar.
pub struct Sheets {
    pub from: PathBuf,
    pub terrain: RgbaImage,
    pub items: RgbaImage,
    pub icons: RgbaImage,
}

fn read(jar: &Path) -> Option<Sheets> {
    let names = ["terrain.png", "gui/items.png", "gui/icons.png"];
    let mut found = super::pack_images(jar, &names).into_iter();
    let mut next = || {
        found
            .next()
            .flatten()
            .filter(|sheet| sheet.dimensions() == (256, 256))
    };
    let (terrain, items, icons) = (next()?, next()?, next()?);
    // A Beta 1.7.3 jar has the three files too, with nothing where the new tiles are.
    (!blank(&terrain, 54) && !blank(&items, 107)).then(|| Sheets {
        from: jar.to_path_buf(),
        terrain,
        items,
        icons,
    })
}

/// Where a Release 1.0 client jar may be, the likeliest first.
fn places() -> Vec<PathBuf> {
    let mut places = Vec::new();
    places.extend(std::env::var_os("OXIDE_RELEASE_JAR").map(PathBuf::from));
    let assets = crate::settings::root().join("assets");
    places.push(assets.join(JAR_NAME));
    if let Ok(path) = std::fs::read_to_string(assets.join(PATH_NAME)) {
        places.push(PathBuf::from(path.trim().trim_start_matches('\u{feff}')));
    }
    places.push(PathBuf::from(".local/minecraft/1.0.jar"));
    let library = Path::new("libraries/com/mojang/minecraft/1.0/minecraft-1.0-client.jar");
    let mut homes: Vec<PathBuf> = Vec::new();
    // A launcher the Beta textures are already read from can be on any drive.
    if let Some(beta) = super::configured_path(None) {
        homes.extend(beta.ancestors().take(8).map(Path::to_path_buf));
    }
    for (home, inside) in [
        ("APPDATA", ""),
        ("USERPROFILE", ""),
        ("HOME", ".local/share"),
    ] {
        if let Some(home) = std::env::var_os(home) {
            let home = PathBuf::from(home).join(inside);
            for launcher in [".minecraft", "PrismLauncher", "MultiMC", "UltimMC"] {
                homes.push(home.join(launcher));
            }
        }
    }
    for home in homes {
        places.push(home.join("versions/1.0/1.0.jar"));
        places.push(home.join(library));
    }
    places
}

/// Release 1.0's pictures, looked for once. `None` if the player has no such jar. The tests
/// use only a jar they are told of, so that they give the same on every machine.
pub fn sheets() -> Option<&'static Sheets> {
    static SHEETS: OnceLock<Option<Sheets>> = OnceLock::new();
    SHEETS
        .get_or_init(|| {
            let places = if cfg!(test) {
                (std::env::var_os("OXIDE_RELEASE_JAR").map(PathBuf::from))
                    .into_iter()
                    .collect()
            } else {
                places()
            };
            let found = (places.iter())
                .filter(|path| path.is_file())
                .find_map(|path| read(path));
            match &found {
                Some(sheets) => println!("Release 1.0 textures: {}", sheets.from.display()),
                None if !cfg!(test) => println!(
                    "No Release 1.0 jar was found, so newer blocks and items are drawn from Beta's \
                     textures. Put one at {}",
                    crate::settings::root()
                        .join("assets")
                        .join(JAR_NAME)
                        .display()
                ),
                None => {}
            }
            found
        })
        .as_ref()
}

/// Another picture of the jar (a mob's skin, a screen), if there is a jar and it has it.
pub fn picture(name: &str) -> Option<RgbaImage> {
    super::pack_images(&sheets()?.from, &[name]).pop().flatten()
}

/// A text of the jar, if there is a jar and it has it.
pub fn text(name: &str) -> Option<String> {
    let file = std::fs::File::open(&sheets()?.from).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut archive.by_name(name).ok()?, &mut text).ok()?;
    Some(text)
}

/// A "%blur%" picture is drawn smoothed, and the UI layers are not: the glint is smoothed as it
/// is read. Any other picture is left as it is.
pub fn softened(name: &str, own: RgbaImage) -> RgbaImage {
    if name == "misc/glint.png" && own.width() < 256 {
        imageops::resize(&own, 256, 256, imageops::FilterType::Triangle)
    } else {
        own
    }
}

/// The glint where there is no jar: slanted bands of light on black, which meet themselves at
/// the edges, as the picture is laid side by side.
fn plain_glint() -> RgbaImage {
    RgbaImage::from_fn(256, 256, |x, y| {
        let turn = std::f32::consts::TAU / 256.;
        let across = (x + y) as f32 * turn;
        let band = (across.sin() * 0.5 + 0.5).powi(3) + (across * 3.).sin().max(0.) * 0.25;
        let light = (band * 200.).min(255.) as u8;
        Rgba([light, light, light, 255])
    })
}

/// Whether nothing at all is drawn at a tile: a puff of one colour is a picture here, as it is
/// not to `blank`.
fn clear(sheet: &RgbaImage, tile: u16) -> bool {
    let side = sheet.width() / 16;
    let (x, y) = corner(tile, side);
    y + side <= sheet.height()
        && imageops::crop_imm(sheet, x, y, side, side)
            .pixels()
            .all(|(_, _, pixel)| pixel[3] < 26)
}

/// The first of the eight specks of a potion's effect, and of one that works at once
/// (EntitySpellParticleFX): each is drawn from its last to its first.
const SPECKS: [u16; 2] = [128, 144];

/// Fills in the cells of a `particles.png` that are clear in it with the jar's: Beta's has no
/// specks of potions, and no letters for the enchantment table. With no jar the specks are the
/// sheet's own puffs of smoke, and the letters the font's small ones.
pub fn fill_particles(particles: &mut RgbaImage, font: &RgbaImage) {
    let own = picture("particles.png");
    fill_particles_from(particles, own.as_ref());
    if own.is_some() || particles.width() < 128 || font.width() < 128 {
        return;
    }
    for letter in 0..26 {
        // EntityEnchantmentTableParticleFX: from the cell after 224.
        if clear(particles, 225 + letter) {
            copy(font, u16::from(b'a') + letter, particles, 225 + letter);
        }
    }
}

fn fill_particles_from(particles: &mut RgbaImage, from: Option<&RgbaImage>) {
    let side = particles.width() / 16;
    if side == 0 || particles.height() != particles.width() {
        return;
    }
    if let Some(from) = from.filter(|from| from.width() >= 16 && from.width() == from.height()) {
        for cell in 0..256 {
            if clear(particles, cell) {
                copy(from, cell, particles, cell);
            }
        }
        return;
    }
    let sheet = particles.clone();
    for (first, size) in SPECKS.into_iter().flat_map(|first| (0..8).map(move |i| (first, i))) {
        let cell = first + size;
        if !clear(&sheet, cell) {
            continue;
        }
        if !clear(&sheet, size) {
            copy(&sheet, size, particles, cell);
            continue;
        }
        // Not even smoke: plain dots that grow.
        let (x, y) = corner(cell, side);
        for (px, py) in (0..side).flat_map(|px| (0..side).map(move |py| (px, py))) {
            let away = |p: u32| (p * 2 + 1).abs_diff(side);
            if (away(px) + away(py)) * 8 <= side * (u32::from(size) + 1) {
                particles.put_pixel(x + px, y + py, Rgba([255; 4]));
            }
        }
    }
}

/// A plain grey window in place of a screen the jar would give: its panel and its slots.
pub fn plain_screen(name: &str) -> RgbaImage {
    if name == "misc/glint.png" {
        return plain_glint();
    }
    // The font takes its place once there is one (`Atlas::apply_images`).
    if name == "font/alternate.png" {
        return RgbaImage::new(256, 256);
    }
    let mut screen = RgbaImage::new(256, 256);
    let mut fill = |[x, y, w, h]: [u32; 4], color: [u8; 3]| {
        for (px, py) in (x..x + w).flat_map(|px| (y..y + h).map(move |py| (px, py))) {
            screen.put_pixel(px, py, Rgba([color[0], color[1], color[2], 255]));
        }
    };
    fill([0, 0, 176, 166], [198, 198, 198]);
    let mut slots: Vec<[u32; 2]> = Vec::new();
    for column in 0..9 {
        slots.extend((0..3).map(|row| [8 + column * 18, 84 + row * 18]));
        slots.push([8 + column * 18, 142]);
    }
    if name.ends_with("enchant.png") {
        slots.push([25, 47]);
        for row in 0..3 {
            fill([60, 14 + row * 19, 108, 19], [150, 150, 150]);
            // The three states of an offer, below the window: open, shut and pointed at.
            fill(
                [0, 166 + row * 19, 108, 19],
                [[170, 170, 170], [110, 100, 90], [150, 150, 210]][row as usize],
            );
        }
    } else {
        slots.extend([[56, 46], [79, 53], [102, 46], [79, 17]]);
        fill([97, 16, 9, 28], [170, 170, 170]);
        fill([176, 0, 9, 28], [250, 250, 250]);
        fill([185, 0, 12, 29], [220, 220, 250]);
    }
    for [x, y] in slots {
        fill([x - 1, y - 1, 18, 18], [55, 55, 55]);
        fill([x, y, 16, 16], [139, 139, 139]);
    }
    screen
}

fn corner(tile: u16, side: u32) -> (u32, u32) {
    (u32::from(tile % 16) * side, u32::from(tile / 16) * side)
}

/// Whether a sheet has no picture at a tile: clear, one flat colour, or the two pinks Beta's
/// sheet fills its unused places with, as the packs made for it do.
fn blank(sheet: &RgbaImage, tile: u16) -> bool {
    let side = sheet.width() / 16;
    let (x, y) = corner(tile, side);
    if side == 0 || y + side > sheet.height() {
        return true;
    }
    let mut seen: Vec<Rgba<u8>> = Vec::new();
    for (_, _, pixel) in imageops::crop_imm(sheet, x, y, side, side).pixels() {
        let pixel = if pixel[3] < 26 { Rgba([0; 4]) } else { pixel };
        if !seen.contains(&pixel) {
            seen.push(pixel);
            if seen.len() > 2 {
                return false;
            }
        }
    }
    true
}

fn copy(from: &RgbaImage, tile: u16, to: &mut RgbaImage, place: u16) {
    let (own, side) = (from.width() / 16, to.width() / 16);
    let (x, y) = corner(tile, own);
    let mut picture = imageops::crop_imm(from, x, y, own, own).to_image();
    if own != side {
        picture = imageops::resize(&picture, side, side, imageops::FilterType::Nearest);
    }
    let (x, y) = corner(place, side);
    imageops::replace(to, &picture, i64::from(x), i64::from(y));
}

/// Fills the terrain page of an atlas whose first 16 rows are a pack's `terrain.png`.
pub fn paint(atlas: &mut RgbaImage) {
    paint_from(
        atlas,
        sheets().map(|sheets| (&sheets.terrain, &sheets.items)),
    );
}

fn paint_from(atlas: &mut RgbaImage, sheets: Option<(&RgbaImage, &RgbaImage)>) {
    let side = atlas.width() / 16;
    if side == 0 || atlas.height() < side * super::ATLAS_ROWS {
        return;
    }
    let pack = imageops::crop_imm(atlas, 0, 0, side * 16, side * 16).to_image();
    for tile in 0..256 {
        // Tiles Beta has keep the pack's picture: a slab's side is the same in both.
        if !ADDED.contains(&tile) || !blank(&pack, tile) {
            copy(&pack, tile, atlas, TERRAIN_PAGE + tile);
        } else if let Some((terrain, _)) = sheets {
            copy(terrain, tile, atlas, TERRAIN_PAGE + tile);
        }
    }
    if let Some((_, items)) = sheets {
        for tile in 0..256 {
            copy(items, tile, atlas, ITEM_PAGE + tile);
        }
        paint_potions(atlas);
        return;
    }
    for (tile, from, color) in STAND_INS {
        if !blank(&pack, tile) {
            continue;
        }
        copy(&pack, from, atlas, TERRAIN_PAGE + tile);
        let (x, y) = corner(TERRAIN_PAGE + tile, side);
        for (px, py) in (0..side).flat_map(|px| (0..side).map(move |py| (px, py))) {
            let pixel = atlas.get_pixel_mut(x + px, y + py);
            for (channel, tint) in pixel.0.iter_mut().zip(color) {
                *channel = (u16::from(*channel) * u16::from(tint) / 255) as u8;
            }
        }
    }
    // An item with no picture is a plain gem, coloured by its number so that two differ.
    for tile in ADDED_ITEMS {
        let (x, y) = corner(ITEM_PAGE + tile, side);
        if matches!(
            tile,
            potions::BOTTLE_TILE | potions::LIQUID_TILE | potions::SPLASH_TILE
        ) {
            for (px, py) in (0..side).flat_map(|px| (0..side).map(move |py| (px, py))) {
                let pixel = plain_bottle(tile, px * 16 / side, py * 16 / side);
                atlas.put_pixel(x + px, y + py, pixel);
            }
            continue;
        }
        let hue = u32::from(tile).wrapping_mul(2_654_435_761);
        let color = [hue >> 24, hue >> 16, hue >> 8].map(|c| 90 + (c & 255) as u8 / 2);
        for (px, py) in (0..side).flat_map(|px| (0..side).map(move |py| (px, py))) {
            let away = |p: u32| (p * 2 + 1).abs_diff(side);
            let distance = away(px) + away(py);
            let shade = if distance * 8 < side * 5 { 255 } else { 130 };
            if distance * 4 < side * 3 {
                let [r, g, b] = color.map(|c| (u16::from(c) * shade / 255) as u8);
                atlas.put_pixel(x + px, y + py, Rgba([r, g, b, 255]));
            }
        }
    }
    paint_potions(atlas);
}

/// A pixel, of 16 each way, of the bottle potions are in and of what is in it, for want of a
/// jar's: a round flask, its neck narrower and brown on one that is thrown.
fn plain_bottle(tile: u16, x: u32, y: u32) -> Rgba<u8> {
    let (across, down) = ((x * 2).abs_diff(15), (y * 2).abs_diff(20));
    let away = across * across + down * down;
    let neck = (3..=6).contains(&y) && across <= 3;
    let inside = away <= 60;
    let color = match tile {
        potions::LIQUID_TILE if inside && y >= 9 => [230, 230, 230, 255],
        potions::LIQUID_TILE => [0; 4],
        potions::SPLASH_TILE if neck => [120, 80, 50, 255],
        _ if away <= 100 && !inside || neck && across == 3 => [200, 215, 225, 255],
        _ if y == 2 && across <= 5 => [150, 110, 70, 255],
        _ => [0; 4],
    };
    Rgba(color)
}

/// Paints each potion there is, from the pictures of the bottles and of the liquid in them as
/// they are now: the liquid in its colour, and the bottle over it.
fn paint_potions(atlas: &mut RgbaImage) {
    let side = atlas.width() / 16;
    let picture = |atlas: &RgbaImage, tile: u16| {
        let (x, y) = corner(ITEM_PAGE + tile, side);
        imageops::crop_imm(atlas, x, y, side, side).to_image()
    };
    let liquid = picture(atlas, potions::LIQUID_TILE);
    for (place, bottle, color) in potions::pictures() {
        let tint = [color >> 16, color >> 8, color].map(|channel| channel & 255);
        let mut filled = liquid.clone();
        for pixel in filled.pixels_mut() {
            for (channel, tint) in pixel.0.iter_mut().zip(tint) {
                *channel = (u32::from(*channel) * tint / 255) as u8;
            }
        }
        imageops::overlay(&mut filled, &picture(atlas, bottle), 0, 0);
        let (x, y) = corner(ITEM_PAGE + place, side);
        imageops::replace(atlas, &filled, i64::from(x), i64::from(y));
    }
}

/// Paints a pack's own `gui/items.png` over the page of items, where it draws something Beta
/// has no item for.
pub fn paint_items(atlas: &mut RgbaImage, items: &RgbaImage) {
    let side = atlas.width() / 16;
    if side == 0 || atlas.height() < side * super::ATLAS_ROWS || items.width() < 16 {
        return;
    }
    for tile in ADDED_ITEMS {
        if !blank(items, tile) {
            copy(items, tile, atlas, ITEM_PAGE + tile);
        }
    }
    // With no picture of its own a drawn bow is the bow as it always is.
    for tile in DRAWN_BOW {
        if !blank(items, tile) {
            copy(items, tile, atlas, ITEM_PAGE + tile);
        } else if sheets().is_none() && !blank(items, BOW) {
            copy(items, BOW, atlas, ITEM_PAGE + tile);
        }
    }
    paint_potions(atlas);
}

/// The rectangles of 1.0's `gui/icons.png` that Beta's has nothing in, of 256: the food bar,
/// the experience bar, the boss's, and the hearts and food of the poisoned.
const ICONS: [[u32; 4]; 5] = [
    [16, 27, 126, 9],
    [0, 64, 182, 10],
    // The boss's health (GuiIngame.func_41039_c).
    [0, 74, 182, 10],
    [88, 0, 36, 9],
    [88, 9, 36, 9],
];

/// Whether a pixel of `icons.png` is nothing: clear, or one of the two pinks Beta's sheet has
/// where it uses no picture, the food icons' place among them.
pub fn unused(pixel: Rgba<u8>) -> bool {
    let [r, g, b, a] = pixel.0;
    a < 26 || UNUSED.contains(&[r, g, b])
}

/// Fills in the places of an `icons.png` that are empty in it with the jar's. With no jar
/// they are cleared, of the pinks Beta's sheet has where the food would be.
pub fn fill_icons(icons: &mut RgbaImage) {
    match sheets() {
        Some(sheets) => fill_icons_from(icons, &sheets.icons),
        None => fill_icons_from(icons, &RgbaImage::new(256, 256)),
    }
}

/// The two pinks Beta 1.7.3's sheets fill unused places with.
const UNUSED: [[u8; 3]; 2] = [[214, 127, 255], [107, 63, 127]];

/// What 1.0's `gui/inventory.png` has under the window: the plate an effect is listed on, and
/// the pictures of the effects.
const EFFECTS: [[u32; 4]; 2] = [[0, 166, 120, 32], [0, 198, 144, 54]];

/// Fills in the effects' plate and pictures of an `inventory.png` that has none. With no jar
/// the plate is plain, and each effect a gem of its colour.
pub fn fill_effects(inventory: &mut RgbaImage) {
    let jar = picture("gui/inventory.png").filter(|own| own.dimensions() == (256, 256));
    fill_rects(inventory, &jar.unwrap_or_else(plain_effects), &EFFECTS);
}

fn plain_effects() -> RgbaImage {
    let mut sheet = RgbaImage::new(256, 256);
    for (x, y) in (0..120).flat_map(|x| (0..32).map(move |y| (x, y))) {
        let edge = x < 2 || y < 2 || x >= 118 || y >= 30;
        let shade = if edge { 85 } else { 33 };
        sheet.put_pixel(x, 166 + y, Rgba([shade, shade, shade, 255]));
    }
    for effect in crate::gameplay::effects::Effect::ALL {
        let Some(icon) = effect.icon().map(u32::from) else {
            continue;
        };
        let [_, r, g, b] = effect.color().to_be_bytes();
        for (x, y) in (0..18_u32).flat_map(|x| (0..18_u32).map(move |y| (x, y))) {
            if (x * 2 + 1).abs_diff(18) + (y * 2 + 1).abs_diff(18) < 16 {
                let at = (icon % 8 * 18 + x, 198 + icon / 8 * 18 + y);
                sheet.put_pixel(at.0, at.1, Rgba([r, g, b, 255]));
            }
        }
    }
    sheet
}

fn fill_icons_from(icons: &mut RgbaImage, from: &RgbaImage) {
    fill_rects(icons, from, &ICONS);
}

fn fill_rects(icons: &mut RgbaImage, from: &RgbaImage, rects: &[[u32; 4]]) {
    let scale = icons.width() / 256;
    if scale == 0 || icons.height() < icons.width() {
        return;
    }
    for &[x, y, width, height] in rects {
        let [left, top, wide, high] = [x, y, width, height].map(|v| v * scale);
        let empty = imageops::crop_imm(icons, left, top, wide, high)
            .pixels()
            .all(|(_, _, pixel)| unused(pixel));
        if empty {
            let part = imageops::crop_imm(from, x, y, width, height).to_image();
            let part = imageops::resize(&part, wide, high, imageops::FilterType::Nearest);
            imageops::replace(icons, &part, i64::from(left), i64::from(top));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_potions_are_painted_with_a_jar_and_without() {
        for jar in [false, true] {
            let mut atlas = RgbaImage::new(256, 16 * super::super::ATLAS_ROWS);
            let mut items = RgbaImage::new(256, 256);
            // A liquid of plain white in the middle, and a bottle about it.
            for (tile, from, to) in [(141, 4, 12), (140, 0, 2), (154, 13, 16)] {
                let (x, y) = corner(tile, 16);
                for (px, py) in (from..to).flat_map(|px| (0..16).map(move |py| (px, py))) {
                    items.put_pixel(x + px, y + py, Rgba([255; 4]));
                }
            }
            paint_from(&mut atlas, jar.then_some((&RgbaImage::new(256, 256), &items)));
            let water = tile(&atlas, potions::icon(0));
            let swiftness = tile(&atlas, potions::icon(8194));
            let splash = tile(&atlas, potions::icon(16386));
            assert!(water != swiftness && swiftness != splash);
            for picture in [&water, &swiftness, &splash] {
                assert!(picture.pixels().any(|pixel| pixel[3] == 255));
                assert!(picture.pixels().any(|pixel| pixel[3] == 0));
            }
            if jar {
                // Speed is 0x7CAFC6, water 0x385DC6; the bottle is over them as it is.
                assert_eq!(swiftness.get_pixel(8, 8).0, [0x7C, 0xAF, 0xC6, 255]);
                assert_eq!(water.get_pixel(8, 8).0, [0x38, 0x5D, 0xC6, 255]);
                assert_eq!(swiftness.get_pixel(1, 8).0, [255; 4]);
                assert_eq!(splash.get_pixel(1, 8)[3], 0);
            }
        }
    }

    #[test]
    fn late_particles_fill_only_what_is_clear() {
        let mut own = RgbaImage::new(256, 256);
        own.put_pixel(3, 3, Rgba([9, 9, 9, 255]));
        let before = tile(&own, 0);
        fill_particles_from(&mut own, Some(&noisy(128, 50)));
        assert_eq!(tile(&own, 0), before);
        assert!(tile(&own, 130).pixels().all(|pixel| pixel[0] == 50));
        let mut own = RgbaImage::new(256, 256);
        fill_particles_from(&mut own, None);
        let drawn = |at| tile(&own, at).pixels().filter(|p| p[3] == 255).count();
        assert!(drawn(135) > drawn(128) && drawn(128) > 0 && drawn(151) > 0);
        assert_eq!((drawn(127), drawn(136)), (0, 0));
    }

    fn noisy(side: u32, seed: u8) -> RgbaImage {
        RgbaImage::from_fn(side, side, |x, y| {
            Rgba([seed, (x * 7 + y * 3) as u8, (x ^ y) as u8, 255])
        })
    }

    fn tile(atlas: &RgbaImage, tile: u16) -> RgbaImage {
        let side = atlas.width() / 16;
        let (x, y) = corner(tile, side);
        imageops::crop_imm(atlas, x, y, side, side).to_image()
    }

    #[test]
    fn the_jars_tiles_fill_the_places_a_pack_leaves_and_no_others() {
        let mut pack = noisy(512, 10);
        let (x, y) = corner(54, 32);
        imageops::replace(
            &mut pack,
            &RgbaImage::from_pixel(32, 32, Rgba([1, 2, 3, 255])),
            i64::from(x),
            i64::from(y),
        );
        let mut atlas = RgbaImage::new(512, 32 * super::super::ATLAS_ROWS);
        imageops::replace(&mut atlas, &pack, 0, 0);
        let (terrain, items) = (noisy(256, 20), noisy(256, 30));
        paint_from(&mut atlas, Some((&terrain, &items)));
        // Beta's rows and the mods' are as they were.
        assert_eq!(imageops::crop_imm(&atlas, 0, 0, 512, 512).to_image(), pack);
        assert!((256..512).all(|t| tile(&atlas, t).pixels().all(|p| p[3] == 0)));
        // Stone brick is the jar's, the melon the pack's own.
        assert!(tile(&atlas, TERRAIN_PAGE + 54).pixels().all(|p| p[0] == 20));
        assert_eq!(tile(&atlas, TERRAIN_PAGE + 136), tile(&pack, 136));
        assert!(tile(&atlas, ITEM_PAGE + 107).pixels().all(|p| p[0] == 30));
    }

    #[test]
    fn every_added_tile_has_a_picture_without_a_jar() {
        let mut atlas = RgbaImage::new(256, 16 * super::super::ATLAS_ROWS);
        let mut pack = noisy(256, 10);
        for tile in ADDED {
            let (x, y) = corner(tile, 16);
            let flat = RgbaImage::from_pixel(16, 16, Rgba([0, 0, 0, 0]));
            imageops::replace(&mut pack, &flat, i64::from(x), i64::from(y));
        }
        imageops::replace(&mut atlas, &pack, 0, 0);
        paint_from(&mut atlas, None);
        for (tile, ..) in STAND_INS {
            assert!(drawn(&atlas, TERRAIN_PAGE + tile), "terrain {tile}");
        }
        for tile in ADDED_ITEMS {
            assert!(drawn(&atlas, ITEM_PAGE + tile), "item {tile}");
        }
    }

    fn drawn(atlas: &RgbaImage, at: u16) -> bool {
        tile(atlas, at).pixels().any(|pixel| pixel[3] == 255)
    }

    #[test]
    fn empty_icons_are_filled_and_a_packs_own_kept() {
        let from = noisy(256, 40);
        let mut icons = RgbaImage::new(512, 512);
        icons.put_pixel(20, 130, Rgba([9, 9, 9, 255]));
        // The pink of a place Beta's sheet does not use is nothing.
        icons.put_pixel(40, 60, Rgba([214, 127, 255, 255]));
        let before = icons.clone();
        fill_icons_from(&mut icons, &from);
        assert_eq!(icons.get_pixel(52 * 2, 27 * 2)[0], 40);
        // The experience bar is the pack's: something is drawn there.
        assert_eq!(icons.get_pixel(20, 130), before.get_pixel(20, 130));
        assert_eq!(icons.get_pixel(100, 130)[3], 0);
        // Beta's hearts are never touched.
        assert_eq!(icons.get_pixel(52 * 2, 0)[3], 0);
    }

    #[test]
    fn late_effects_have_pictures_with_and_without_a_jar() {
        let mut inventory = RgbaImage::new(512, 512);
        inventory.put_pixel(5, 5, Rgba([7, 7, 7, 255]));
        fill_effects(&mut inventory);
        assert_eq!(inventory.get_pixel(5, 5)[0], 7);
        for effect in crate::gameplay::effects::Effect::ALL {
            if let Some(icon) = effect.icon().map(u32::from) {
                let at = (icon % 8 * 18, 198 + icon / 8 * 18);
                let own = imageops::crop_imm(&inventory, at.0 * 2, at.1 * 2, 36, 36);
                assert!(own.pixels().any(|(.., p)| p[3] == 255), "{effect:?}");
            }
        }
        // The specks are the sheet's smoke with no jar, and nothing it draws is touched.
        let mut particles = noisy(128, 50);
        for (x, y) in (0..64).flat_map(|x| (64..80).map(move |y| (x, y))) {
            particles.put_pixel(x, y, Rgba([0; 4]));
        }
        let before = particles.clone();
        fill_particles_from(&mut particles, None);
        assert_eq!(particles.get_pixel(3, 66)[3], 255);
        let kept = |sheet: &RgbaImage| imageops::crop_imm(sheet, 0, 0, 128, 64).to_image();
        assert_eq!(kept(&particles), kept(&before));
        let own = particles.clone();
        fill_particles_from(&mut particles, None);
        assert_eq!(particles, own);
    }

    #[test]
    fn late_icons_take_the_place_of_betas_pinks() {
        let mut icons = RgbaImage::new(256, 256);
        for (i, (x, y)) in (0..81).map(|i| (i, (52 + i % 9, 27 + i / 9))) {
            let [r, g, b] = UNUSED[i as usize % 2];
            icons.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
        let mut bare = icons.clone();
        fill_icons_from(&mut icons, &noisy(256, 40));
        assert_eq!(icons.get_pixel(55, 30)[0], 40);
        fill_icons_from(&mut bare, &RgbaImage::new(256, 256));
        assert_eq!(bare.get_pixel(55, 30)[3], 0);
    }

    /// The player's own jar, where the test is told of one.
    #[test]
    #[ignore = "needs OXIDE_RELEASE_JAR"]
    fn a_release_jar_is_read() {
        let sheets = sheets().expect("OXIDE_RELEASE_JAR is a Release 1.0 client jar");
        for tile in ADDED {
            assert!(!blank(&sheets.terrain, tile), "terrain {tile}");
        }
        for tile in ADDED_ITEMS {
            assert!(!blank(&sheets.items, tile), "item {tile}");
        }
        assert!(picture("mob/enderman.png").is_some());
    }
}
