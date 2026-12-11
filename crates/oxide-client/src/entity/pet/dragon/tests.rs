use super::*;

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

fn blank(side: u32) -> RgbaImage {
    RgbaImage::from_pixel(side, side, Rgba([0; 4]))
}

#[test]
fn sheet_is_square_and_a_multiple_of_the_models() {
    for side in [256, 512, 1024] {
        assert_eq!(check(&png(&blank(side))).unwrap(), side);
    }
    for (width, height) in [(64, 32), (128, 128), (300, 300), (256, 128), (512, 256)] {
        let image = RgbaImage::from_pixel(width, height, Rgba([0; 4]));
        assert!(check(&png(&image)).is_err(), "{width} by {height}");
    }
    assert!(check(b"not a png").is_err());
    assert!(sheet(&png(&blank(256))).is_ok());
}

#[test]
fn sheet_is_halved_and_cut_into_its_layers() {
    // A quarter of each color, and the last one empty.
    let colors = [[200, 0, 0], [0, 200, 0], [0, 0, 200]];
    let mut image = blank(SHEET);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let quarter = (y / 128 * 2 + x / 128) as usize;
        if let Some([r, g, b]) = colors.get(quarter) {
            *pixel = Rgba([*r, *g, *b, 255]);
        }
    }
    let tiles = tiles(&image, 0.5);
    for (tile, [r, g, b]) in tiles.iter().zip(colors) {
        let tile = tile.as_ref().expect("a quarter with something on it");
        assert_eq!(tile.pixels.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
        assert!(tile.pixels.pixels().all(|p| p.0 == [r, g, b, 255]));
    }
    assert!(tiles[3].is_none());
    // A sheet twice the size comes to the same layers.
    let double = image::imageops::resize(&image, 512, 512, image::imageops::FilterType::Nearest);
    let doubled = super::tiles(&double, 0.5);
    for (a, b) in tiles.iter().zip(&doubled) {
        assert_eq!(a.as_ref().map(|t| t.key), b.as_ref().map(|t| t.key));
    }
}

#[test]
fn pixel_is_the_mean_of_what_is_opaque_and_drawn_where_enough_is() {
    let mut image = blank(SHEET);
    // One pixel of four: the eyes' glow keeps it, the skin does not.
    image.put_pixel(10, 10, Rgba([204, 0, 250, 255]));
    // Two of four, of two colors: both keep it, in their mean.
    image.put_pixel(20, 20, Rgba([100, 100, 100, 255]));
    image.put_pixel(21, 21, Rgba([200, 200, 200, 255]));
    let glow = tiles(&image, 0.25);
    let skin = tiles(&image, 0.5);
    let at = |tiles: &Tiles, x, y| tiles[0].as_ref().unwrap().pixels.get_pixel(x, y).0;
    assert_eq!(at(&glow, 5, 5), [204, 0, 250, 255]);
    assert_eq!(at(&skin, 5, 5), [0; 4]);
    assert_eq!(at(&glow, 10, 10), [150, 150, 150, 255]);
    assert_eq!(at(&skin, 10, 10), [150, 150, 150, 255]);
    assert_eq!(at(&skin, 11, 10), [0; 4]);
}

#[test]
fn red_dragon_is_the_ender_dragon_painted() {
    let mut image = blank(SHEET);
    let hide = [[0, 0, 0], [20, 20, 20], [48, 48, 48]];
    for (i, [r, g, b]) in hide.into_iter().enumerate() {
        image.put_pixel(i as u32, 0, Rgba([r, g, b, 255]));
    }
    image.put_pixel(0, 1, Rgba([128, 128, 128, 255]));
    image.put_pixel(1, 1, Rgba([190, 190, 190, 255]));
    image.put_pixel(0, 2, Rgba([204, 0, 250, 255]));
    image.put_pixel(1, 2, Rgba([224, 121, 250, 255]));
    image.put_pixel(0, 3, Rgba([20, 20, 20, 90]));
    let red = redden(&image);
    // The hide is red from its darkest, and redder the lighter it was.
    let mut last = 0;
    for x in 0..3 {
        let [r, g, b, a] = red.get_pixel(x, 0).0;
        assert!(r > 80 && r > g * 3 && r > b * 3, "{r} {g} {b}");
        assert!(r > last);
        assert_eq!(a, 255);
        last = r;
    }
    // Bone and scale are horn: warm, and no darker than they were.
    for (x, was) in [(0, 128), (1, 190)] {
        let [r, g, b, _] = red.get_pixel(x, 1).0;
        assert!(r > g && g > b && r >= was && b > 60, "{r} {g} {b}");
    }
    // What glowed purple glows amber.
    for x in 0..2 {
        let [r, g, b, _] = red.get_pixel(x, 2).0;
        assert!(r == 250 && g > 120 && g < 200 && b < 60, "{r} {g} {b}");
    }
    // What can be seen through still can, and nothing is drawn where nothing was.
    assert_eq!(red.get_pixel(0, 3).0[3], 90);
    assert_eq!(red.get_pixel(5, 5).0, [0; 4]);
}

#[test]
fn dragons_without_textures_are_plain_and_of_their_own_colors() {
    let [ender, red] = [sheets(false), sheets(true)];
    for sheets in [&ender, &red] {
        assert!(sheets.skin.iter().all(Option::is_some));
        assert!(sheets.eyes.iter().all(Option::is_none));
    }
    let color = |sheets: &Sheets| sheets.skin[0].as_ref().unwrap().pixels.get_pixel(1, 1).0;
    let [r, g, b, _] = color(&red);
    assert!(r > g * 3 && r > b * 3);
    let [r, g, b, _] = color(&ender);
    assert!(r < 60 && g < 60 && b < 60);
}
