use super::*;
use image::Rgba;

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

#[test]
fn skin_is_a_players_square_or_twice_as_wide_as_high() {
    for (width, height, modern) in [
        (64, 64, true),
        (64, 32, false),
        (128, 128, true),
        (128, 64, false),
    ] {
        let image = RgbaImage::from_pixel(width, height, Rgba([0; 4]));
        assert_eq!(
            check_skin(&png(&image)).unwrap(),
            modern,
            "{width} by {height}"
        );
    }
    for (width, height) in [(32, 32), (64, 48), (100, 100), (64, 128), (2048, 2048)] {
        let image = RgbaImage::from_pixel(width, height, Rgba([0; 4]));
        assert!(check_skin(&png(&image)).is_err(), "{width} by {height}");
    }
    assert!(check_skin(b"not a png").is_err());
}

#[test]
fn skin_is_fitted_to_a_layer_as_a_players_is() {
    // A square skin fills the layer: its left arm, low on it, is where it was.
    let mut modern = RgbaImage::from_pixel(64, 64, Rgba([10, 20, 30, 255]));
    modern.put_pixel(36, 52, Rgba([200, 0, 0, 255]));
    let fitted = skin(&png(&modern)).unwrap();
    assert!(fitted.modern);
    assert_eq!(
        fitted.texture.pixels.dimensions(),
        (TEXTURE_SIDE, TEXTURE_SIDE)
    );
    assert_eq!(fitted.texture.pixels.get_pixel(36, 52).0, [200, 0, 0, 255]);
    // An older skin is the layer's top half, and nothing is under it.
    let mut older = RgbaImage::from_pixel(64, 32, Rgba([10, 20, 30, 255]));
    older.put_pixel(9, 12, Rgba([255, 255, 255, 255]));
    let fitted = skin(&png(&older)).unwrap();
    assert!(!fitted.modern);
    assert_eq!(fitted.texture.pixels.get_pixel(9, 12).0, [255; 4]);
    assert_eq!(fitted.texture.pixels.get_pixel(9, 31).0, [10, 20, 30, 255]);
    assert_eq!(fitted.texture.pixels.get_pixel(9, 32).0, [0; 4]);
    // A larger one is scaled to the layer: a pixel of it is where it was, by its share.
    let mut large = RgbaImage::from_pixel(128, 128, Rgba([10, 20, 30, 255]));
    for x in 72..74 {
        for y in 104..106 {
            large.put_pixel(x, y, Rgba([200, 0, 0, 255]));
        }
    }
    let fitted = skin(&png(&large)).unwrap();
    assert_eq!(fitted.texture.pixels.get_pixel(36, 52).0, [200, 0, 0, 255]);
}

#[test]
fn without_their_textures_herobrine_has_no_skin_and_the_enderman_is_plain() {
    assert!(herobrine().is_none());
    let texture = enderman();
    assert_eq!(texture.pixels.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
    // The enderman is dark in the upper half, and nothing of it glows in the lower.
    let [r, g, b, a] = texture.pixels.get_pixel(1, 0).0;
    assert!(r < 60 && g < 60 && b < 60 && a == 255);
    assert!(
        (TEXTURE_SIDE / 2..TEXTURE_SIDE)
            .all(|y| (0..TEXTURE_SIDE).all(|x| texture.pixels.get_pixel(x, y)[3] == 0))
    );
}

#[test]
fn baby_is_smaller_in_the_body_and_larger_in_the_head_than_a_child() {
    let (body, head) = BABY;
    // ModelBiped draws a child's body at a half and its head at three quarters.
    assert_eq!(body, 0.5);
    assert!(head > 0.75 && head <= 1.);
    assert!(ENDERMAN_SCALE.1 < ENDERMAN_SCALE.0 && HEROBRINE_SCALE < 1.);
}
