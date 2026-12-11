use super::*;

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

#[test]
fn every_plumage_has_a_name_a_key_and_a_file_of_its_own() {
    for names in [
        Plumage::ALL.map(Plumage::key),
        Plumage::ALL.map(Plumage::label),
        Plumage::ALL.map(Plumage::file),
    ] {
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), Plumage::ALL.len(), "{names:?}");
    }
    for (index, plumage) in Plumage::ALL.into_iter().enumerate() {
        assert_eq!(Plumage::from_index(index as u8), plumage);
        assert!(plumage.key().starts_with("parrot_"));
        assert!(plumage.file().starts_with("parrot_") && plumage.file().ends_with(".png"));
    }
    // RenderParrot's own names for the two that have two colors.
    assert_eq!(Plumage::Red.file(), "parrot_red_blue.png");
    assert_eq!(Plumage::Cyan.file(), "parrot_yellow_blue.png");
}

#[test]
fn four_plumages_share_a_layer_a_corner_each() {
    let corners = [[0, 0], [32, 0], [0, 32], [32, 32], [0, 0]];
    let textures: Vec<_> = Plumage::ALL.map(texture).into();
    for (index, (layer, corner)) in textures.iter().enumerate() {
        assert_eq!(*corner, corners[index]);
        assert_eq!(layer.pixels.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
        // Without Minecraft's own, its corner is its plain color.
        let plumage = Plumage::ALL[index];
        let [x, y] = corner.map(u32::from);
        let [r, g, b, a] = layer.pixels.get_pixel(x + 1, y).0;
        assert_eq!(
            [r, g, b, a],
            [
                plumage.color()[0],
                plumage.color()[1],
                plumage.color()[2],
                255
            ]
        );
    }
    // The first four are one layer and the fifth another, with nothing in its other corners.
    assert!(
        textures[..4]
            .iter()
            .all(|(layer, _)| layer.key == textures[0].0.key)
    );
    assert_ne!(textures[4].0.key, textures[0].0.key);
    assert_eq!(textures[4].0.pixels.get_pixel(40, 40).0, [0; 4]);
}

#[test]
fn sheet_is_square_and_scaled_to_a_quarter_of_a_layer() {
    let small = RgbaImage::from_pixel(32, 32, Rgba([10, 20, 30, 255]));
    assert_eq!(check(&png(&small)).unwrap(), 32);
    assert_eq!(sheet(&png(&small)).unwrap(), small);
    // A larger one keeps its picture, at ModelParrot's size.
    let mut large = RgbaImage::from_pixel(64, 64, Rgba([10, 20, 30, 255]));
    for (x, y, pixel) in large.enumerate_pixels_mut() {
        if x >= 32 && y >= 32 {
            *pixel = Rgba([200, 0, 0, 255]);
        }
    }
    let scaled = sheet(&png(&large)).unwrap();
    assert_eq!(scaled.dimensions(), (32, 32));
    assert_eq!(scaled.get_pixel(5, 5).0, [10, 20, 30, 255]);
    assert_eq!(scaled.get_pixel(20, 20).0, [200, 0, 0, 255]);
    for (width, height) in [(64, 32), (16, 16), (48, 48), (2048, 2048)] {
        let image = RgbaImage::from_pixel(width, height, Rgba([0; 4]));
        assert!(check(&png(&image)).is_err(), "{width} by {height}");
    }
    assert!(check(b"not a png").is_err());
}
