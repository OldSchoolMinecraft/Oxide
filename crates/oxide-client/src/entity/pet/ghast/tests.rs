use super::*;
use image::Rgba;

/// A ghast's sheet of one color, as the atlas keeps a skin: square, the sheet in its upper
/// half, `scale` times ModelGhast's 64 by 32.
fn skin(scale: u32, shade: u8) -> RgbaImage {
    let mut skin = RgbaImage::new(64 * scale, 64 * scale);
    for y in 0..32 * scale {
        for x in 0..64 * scale {
            skin.put_pixel(x, y, Rgba([shade, shade, shade, 255]));
        }
    }
    skin
}

/// The happy face is painted over the ghast's own texture: its thirty-two pixels, each
/// where the painting has it, and nothing else of the texture is touched.
#[test]
fn the_face_is_painted_over_the_ghasts_own_texture() {
    let sheet = painted(&skin(1, 77)).expect("a ghast's sheet");
    assert_eq!(sheet.dimensions(), (64, 32));
    let mut changed = 0;
    for (x, y, pixel) in sheet.enumerate_pixels() {
        match FACE.iter().find(|(fx, fy, _)| (*fx, *fy) == (x, y)) {
            Some((_, _, color)) => {
                assert_eq!(pixel.0, *color, "{x}, {y}");
                changed += 1;
            }
            None => assert_eq!(pixel.0, [77, 77, 77, 255], "{x}, {y}"),
        }
    }
    assert_eq!(changed, FACE.len());
    // Every pixel of it is on the ghast's front, the sixteen pixels square from (16, 16),
    // and none is there twice.
    for (index, (x, y, _)) in FACE.iter().enumerate() {
        assert!((16..32).contains(x) && (16..32).contains(y), "{x}, {y}");
        assert!(!FACE[..index].iter().any(|(ox, oy, _)| (ox, oy) == (x, y)));
    }
    // The smile's corners are a grey of their own, under where the tears were.
    assert!(FACE.contains(&(21, 27, [200, 200, 200, 255])));
    assert!(FACE.contains(&(26, 27, [200, 200, 200, 255])));
}

/// A texture pack's larger ghast has the same face, each of its pixels as many pixels
/// square as the sheet is larger. What is no ghast's sheet has none.
#[test]
fn a_larger_sheet_has_the_face_as_much_larger() {
    let sheet = painted(&skin(4, 10)).expect("a ghast's sheet, four times the size");
    assert_eq!(sheet.dimensions(), (256, 128));
    for (x, y, color) in FACE {
        for (dx, dy) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
            assert_eq!(sheet.get_pixel(x * 4 + dx, y * 4 + dy).0, color);
        }
    }
    let painted_pixels = sheet.pixels().filter(|p| p.0 != [10, 10, 10, 255]).count();
    assert_eq!(painted_pixels, FACE.len() * 16);
    // A sheet that is not square is as good: 64 by 32 as the file has it.
    let wide = RgbaImage::from_pixel(64, 32, Rgba([9, 9, 9, 255]));
    assert_eq!(painted(&wide).unwrap().dimensions(), (64, 32));
    for (width, height) in [(32, 32), (100, 100), (64, 16), (0, 0)] {
        assert!(
            painted(&RgbaImage::new(width, height)).is_none(),
            "{width} by {height}"
        );
    }
}

/// HappyGhastModel's tentacles are nine, each shorter than the shortest of a ghast's eight
/// to fourteen but its two longest.
#[test]
fn a_happy_ghasts_tentacles_are_short() {
    assert_eq!(TENTACLES.len(), 9);
    assert!(TENTACLES.iter().all(|length| (4. ..=8.).contains(length)));
    assert_eq!(TENTACLES.iter().sum::<f32>(), 54.);
}

/// Beta's own ghast and the face painted for it, where `OXIDE_TEST_GHAST` names the two
/// files (Beta's `mob/ghast.png`, then the painted one, with a `;` between): painting the
/// face over the first makes the second, pixel for pixel.
#[test]
#[ignore = "needs Beta's ghast.png and the painted one: OXIDE_TEST_GHAST names both"]
fn painting_betas_ghast_makes_the_painted_one() {
    let files = std::env::var("OXIDE_TEST_GHAST").expect("OXIDE_TEST_GHAST");
    let (beta, happy) = files.split_once(';').expect("two files with a ; between");
    let open = |path: &str| image::open(path.trim()).unwrap().to_rgba8();
    let (beta, happy) = (open(beta), open(happy));
    assert_eq!(painted(&beta).expect("Beta's sheet"), happy);
    // And the atlas's square copy of it makes the same.
    let mut square = RgbaImage::new(64, 64);
    image::imageops::overlay(&mut square, &beta, 0, 0);
    assert_eq!(painted(&square).unwrap(), happy);
    set_skin(&square);
    assert!(texture().is_some());
}
