use super::*;

/// A picture of `side` texels a tile, grey all over but for what `paint` puts in a tile.
fn atlas(side: u32, paint: &[(u8, (u32, u32), [u8; 4])]) -> image::RgbaImage {
    let mut atlas =
        image::RgbaImage::from_pixel(side * 16, side * 16, image::Rgba([90, 90, 90, 255]));
    for (tile, (x, y), color) in paint {
        let at = (
            u32::from(tile % 16) * side + x,
            u32::from(tile / 16) * side + y,
        );
        atlas.put_pixel(at.0, at.1, image::Rgba(*color));
    }
    atlas
}

#[test]
fn what_burns_in_a_tile_glows_and_the_rest_does_not() {
    let side = 16;
    let pictures = atlas(
        side,
        &[
            // A torch: its stick and its flame. Around them nothing.
            (80, (7, 12), [106, 83, 51, 255]),
            (80, (7, 6), [255, 255, 190, 255]),
            (80, (1, 1), [255, 255, 255, 0]),
            // A furnace's fire, where the cold one is dark.
            (61, (8, 10), [255, 150, 30, 255]),
            (44, (8, 10), [20, 20, 20, 255]),
            // Red in the stone of redstone ore.
            (51, (3, 3), [255, 0, 0, 255]),
        ],
    );
    let lamps = [
        crate::block::TORCH,
        crate::block::FURNACE_LIT,
        crate::block::REDSTONE_ORE_LIT,
        crate::block::LAVA_STILL,
    ];
    let mask = emission_mask(&pictures, &lamps);
    let at = |tile: u32, x: u32, y: u32| {
        mask[((tile / 16 * side + y) * side * 16 + tile % 16 * side + x) as usize]
    };
    assert_eq!((at(80, 7, 6), at(80, 7, 12), at(80, 1, 1)), (255, 0, 0));
    assert_eq!((at(61, 8, 10), at(61, 1, 1)), (255, 0));
    assert_eq!((at(51, 3, 3), at(51, 4, 4)), (255, 0));
    // The dull furnace and every tile of a block that gives no light.
    assert!((0..side).all(|x| at(44, x, 10) == 0 && at(1, x, 10) == 0));

    let kinds = tile_kinds(&lamps);
    assert_eq!(kinds[80], Kind::Mask as u32);
    assert_eq!(kinds[237], Kind::Moving as u32);
    assert_eq!(kinds[51], Kind::Marked as u32);
    assert_eq!(kinds.iter().filter(|kind| **kind != 0).count(), 5);
}
