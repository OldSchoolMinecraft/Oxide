use super::*;

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

#[test]
fn every_fur_has_a_name_a_key_and_a_file_of_its_own() {
    for names in [
        Fur::ALL.map(Fur::key),
        Fur::ALL.map(Fur::label),
        Fur::ALL.map(Fur::file),
    ] {
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), Fur::ALL.len(), "{names:?}");
    }
    for (index, fur) in Fur::ALL.into_iter().enumerate() {
        assert_eq!(Fur::from_index(index as u8), fur);
        assert!(fur.key().starts_with("rabbit_"));
        assert!(fur.file().ends_with(".png"));
    }
    // RenderRabbit's own names for the two that are not named for their color.
    assert_eq!(Fur::Splotched.file(), "white_splotched.png");
    assert_eq!(Fur::Killer.file(), "caerbannog.png");
}

#[test]
fn two_furs_share_a_layer_one_over_the_other() {
    for pair in Fur::ALL.chunks(2) {
        let ((upper, first), (lower, second)) = (texture(pair[0]), texture(pair[1]));
        assert_eq!(upper.key, lower.key, "{pair:?}");
        assert!(!first && second);
        assert_eq!(upper.pixels.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
        // Without Minecraft's own, each half is its fur's plain color.
        for (fur, row) in [(pair[0], 0), (pair[1], TEXTURE_SIDE / 2)] {
            let [r, g, b, a] = upper.pixels.get_pixel(1, row).0;
            assert_eq!(
                [r, g, b, a],
                [fur.color()[0], fur.color()[1], fur.color()[2], 255]
            );
        }
    }
    // Eight furs, four layers.
    let keys: std::collections::HashSet<_> = Fur::ALL.map(|fur| texture(fur).0.key).into();
    assert_eq!(keys.len(), 4);
}

#[test]
fn sheet_is_twice_as_wide_as_high_and_scaled_to_half_a_layer() {
    let small = RgbaImage::from_pixel(64, 32, Rgba([10, 20, 30, 255]));
    assert_eq!(sheet(&png(&small)).unwrap(), small);
    // A larger one keeps its picture, at ModelRabbit's size.
    let mut large = RgbaImage::from_pixel(128, 64, Rgba([10, 20, 30, 255]));
    for (x, y, pixel) in large.enumerate_pixels_mut() {
        if x >= 64 && y >= 32 {
            *pixel = Rgba([200, 0, 0, 255]);
        }
    }
    let scaled = sheet(&png(&large)).unwrap();
    assert_eq!(scaled.dimensions(), (64, 32));
    assert_eq!(scaled.get_pixel(10, 10).0, [10, 20, 30, 255]);
    assert_eq!(scaled.get_pixel(40, 20).0, [200, 0, 0, 255]);
    for (width, height) in [(64, 64), (32, 16), (256, 256)] {
        let image = RgbaImage::from_pixel(width, height, Rgba([0; 4]));
        assert!(sheet(&png(&image)).is_err(), "{width} by {height}");
    }
    assert!(sheet(b"not a png").is_err());
    // Stacked, the upper sheet is the top half and the lower the bottom half.
    let other = RgbaImage::from_pixel(64, 32, Rgba([1, 2, 3, 255]));
    let layer = stack(&small, &other);
    assert_eq!(layer.pixels.get_pixel(63, 31).0, [10, 20, 30, 255]);
    assert_eq!(layer.pixels.get_pixel(0, 32).0, [1, 2, 3, 255]);
}
