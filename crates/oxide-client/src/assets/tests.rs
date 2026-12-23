#[test]
fn extrusion_sizes_survive_overrides() -> Result<()> {
    let mut atlas = Atlas::preview();
    atlas.apply_images(|name| {
        Ok(match name {
            "gui/items.png" => Some(RgbaImage::new(512, 1024)),
            "environment/clouds.png" => Some(RgbaImage::new(1024, 512)),
            _ => None,
        })
    })?;
    atlas.ui.normalize();
    assert_eq!(atlas.ui.item_size, [512, 1024]);
    assert_eq!(atlas.ui.cloud_size, [1024, 512]);
    assert_eq!(atlas.ui.layers[2].dimensions(), (1024, 1024));
    atlas.apply_images(|name| Ok((name == "gui/gui.png").then(|| RgbaImage::new(2048, 2048))))?;
    atlas.ui.normalize();
    assert_eq!(atlas.ui.item_size, [512, 1024]);
    assert_eq!(atlas.ui.cloud_size, [1024, 512]);
    Ok(())
}

use super::*;
use std::io::Cursor;
fn synthetic_zip(path: &Path, files: &[(&str, Vec<u8>)]) -> Result<()> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(File::create(path)?);
    for (name, bytes) in files {
        writer.start_file(*name, zip::write::SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    writer.finish()?;
    Ok(())
}
fn png(pixels: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    pixels.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}
fn test_root(name: &str) -> Result<PathBuf> {
    let root = std::env::temp_dir().join(format!("oxide-texture-{name}-{}", std::process::id()));
    fs::create_dir_all(&root)?;
    Ok(root)
}

#[test]
fn hd_sheets_keep_mob_layer_size() -> Result<()> {
    let mut atlas = Atlas::preview();
    atlas.apply_images(|name| {
        Ok(match name {
            "art/kz.png" => Some(RgbaImage::new(4096, 4096)),
            "particles.png" => Some(RgbaImage::new(2048, 2048)),
            "mob/pig.png" => Some(RgbaImage::new(1024, 512)),
            _ => None,
        })
    })?;
    atlas.normalize_skins();
    assert_eq!(atlas.skins[33].dimensions(), (4096, 4096));
    assert_eq!(atlas.skins[34].dimensions(), (2048, 2048));
    assert_eq!(atlas.skins[0].dimensions(), (1024, 1024));
    assert_eq!(atlas.skins[1].dimensions(), (1024, 1024));
    Ok(())
}

#[test]
fn pack_discovery_matches_java() -> Result<()> {
    let oracle: Value =
        serde_json::from_str(include_str!("../../../../data/vanilla-texture-packs.json"))?;
    let root = test_root("metadata")?;
    let path = root.join("parity.ZIP");
    synthetic_zip(
        &path,
        &[
            (
                "pack.txt",
                b"0123456789012345678901234567890123456789\r\nSecond line\r\nIgnored".to_vec(),
            ),
            (
                "pack.png",
                png(&RgbaImage::from_pixel(32, 32, Rgba([11, 22, 33, 255])))?,
            ),
        ],
    )?;
    synthetic_zip(&root.join("empty.zip"), &[])?;
    fs::write(root.join("broken.zip"), "invalid zip")?;
    fs::write(root.join("ignored.jar"), "ignored")?;
    fs::create_dir_all(root.join("folder.zip"))?;
    let base = Atlas::preview();
    let packs = scan_texture_packs(vec![root.clone()], &base, &[]);
    assert_eq!(packs.len() == 4, oracle["zip_files_only"]);
    assert_eq!(packs[0].name == "Default", oracle["default_first"]);
    let custom = packs.iter().find(|p| p.name == "parity.ZIP").unwrap();
    assert_eq!(serde_json::json!(custom.description), oracle["description"]);
    assert_eq!(
        serde_json::json!(custom.thumbnail.get_pixel(0, 0).0),
        oracle["thumbnail_rgba"]
    );
    let empty = packs.iter().find(|p| p.name == "empty.zip").unwrap();
    assert_eq!(
        serde_json::json!(empty.description),
        oracle["empty_description"]
    );
    let same = scan_texture_packs(vec![root.clone()], &base, &packs);
    assert_eq!(
        custom.same_file(same.iter().find(|p| p.name == custom.name).unwrap()),
        oracle["unchanged_identity"]
    );
    // A changed file length forces a new identity even on filesystems with coarse timestamps.
    synthetic_zip(&path, &[("pack.txt", b"Replaced".to_vec())])?;
    let updated = scan_texture_packs(vec![root.clone()], &base, &packs);
    let changed = updated.iter().find(|p| p.name == custom.name).unwrap();
    assert_eq!(!custom.same_file(changed), oracle["changed_identity"]);
    assert_eq!(changed.description[0], "Replaced");
    fs::remove_file(path)?;
    let removed = scan_texture_packs(vec![root.clone()], &base, &updated);
    assert!(!removed.iter().any(|p| p.name == custom.name));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn font_metrics_use_blue_channel() -> Result<()> {
    let mut font = RgbaImage::from_pixel(128, 128, Rgba([255, 0, 0, 255]));
    font.put_pixel(15, 32, Rgba([0, 0, 255, 0]));
    let mut ui = UiAssets::default();
    ui.replace(3, font)?;
    assert_eq!(ui.glyph_widths[65], 9);
    assert_eq!(ui.glyph_widths[66], 1);
    assert_eq!(ui.glyph_widths[32], 4);
    Ok(())
}

#[test]
fn pack_font_cell_padding_is_not_spacing() {
    // Legacypack's cells: glyphs start 5 of 48 texels in, with these spans of ink. Advances
    // match the pack in a client that renders it as intended (GUI scale 3 screenshots).
    let mut font = RgbaImage::new(768, 768);
    let mut ink = |code: u32, columns: std::ops::Range<u32>| {
        for x in columns {
            font.put_pixel(code % 16 * 48 + x, code / 16 * 48 + 20, Rgba([255; 4]));
        }
    };
    ink(u32::from(b'G'), 5..41); // 6 pixels
    ink(u32::from(b'W'), 5..42); // 6.17
    ink(u32::from(b'd'), 5..38); // 5.5
    ink(u32::from(b'_'), 5..27); // 3.67
    ink(u32::from(b'l'), 5..18); // 2.17
    // Set one texel further in than the rest, as in the pack; that offset is kept.
    ink(u32::from(b'O'), 6..42);
    // Centered in its cell: it loses the shared margin and no more.
    ink(179, 20..28);
    let mut ui = UiAssets::default();
    ui.layers[3] = font;
    ui.measure_pack_font();
    // Whole pixels of ink plus Beta's one-pixel gap, and a 2-pixel space for padded cells.
    let width = |c: u8| ui.glyph_widths[usize::from(c)];
    assert_eq!(
        [b'G', b'W', b'd', b'_', b'l', b'O', b' '].map(width),
        [7, 7, 6, 4, 3, 7, 2]
    );
    let font = &ui.layers[3];
    let row = |code: u32| {
        (0..48)
            .filter(|&x| font.get_pixel(code % 16 * 48 + x, code / 16 * 48 + 20)[3] > 0)
            .collect::<Vec<_>>()
    };
    assert_eq!(row(u32::from(b'G')), (0..36).collect::<Vec<_>>());
    assert_eq!(row(u32::from(b'O')), (1..37).collect::<Vec<_>>());
    assert_eq!(row(179), (15..23).collect::<Vec<_>>());
}

#[test]
fn packs_overlay_and_restore_default() -> Result<()> {
    let root = test_root("resources")?;
    let path = root.join("partial.zip");
    let base = Atlas::preview();
    let blue = RgbaImage::from_pixel(512, 512, Rgba([0, 0, 255, 255]));
    let mut pack_font = RgbaImage::new(512, 512);
    // A black, opaque HD glyph must contribute to the advance width; it spans columns 1..=30
    // of its 32-texel cell, so it moves one texel left before it is measured. A quarter-pixel
    // margin is not padding, so the space stays Beta's.
    pack_font.put_pixel(33, 128, Rgba([0, 0, 0, 255]));
    pack_font.put_pixel(62, 128, Rgba([0, 0, 0, 255]));
    // A near-invisible fringe the shader discards must not.
    pack_font.put_pixel(95, 128, Rgba([0, 0, 0, 2]));
    synthetic_zip(
        &path,
        &[
            ("gui/items.png", png(&blue)?),
            ("font/default.png", png(&pack_font)?),
            (
                "misc/grasscolor.png",
                png(&RgbaImage::from_pixel(256, 256, Rgba([4, 5, 6, 255])))?,
            ),
            (
                "mob/pig.png",
                png(&RgbaImage::from_pixel(64, 32, Rgba([7, 8, 9, 255])))?,
            ),
            // The archive prefix is literal, not an unpacked-folder search.
            ("nested/terrain.png", png(&blue)?),
        ],
    )?;
    let selected = base.clone().with_pack(&path)?;
    assert_eq!(selected.pixels, base.pixels);
    assert_eq!(selected.ui.layers[2], blue);
    assert!(
        selected
            .ui
            .layers
            .iter()
            .all(|image| image.dimensions() == (512, 512))
    );
    let mut aligned = RgbaImage::new(512, 512);
    aligned.put_pixel(32, 128, Rgba([0, 0, 0, 255]));
    aligned.put_pixel(61, 128, Rgba([0, 0, 0, 255]));
    aligned.put_pixel(95, 128, Rgba([0, 0, 0, 2]));
    assert_eq!(selected.ui.layers[3], aligned);
    // 30 of 32 texels: 7.5 pixels of ink, so 7 plus the gap.
    assert_eq!(selected.ui.glyph_widths[65], 8);
    assert_eq!(selected.ui.glyph_widths[66], 1);
    assert_eq!(selected.ui.glyph_widths[32], 4);
    assert_ne!(selected.ui.glyph_widths, base.ui.glyph_widths);
    assert_eq!(
        selected.colors.grass.as_ref().unwrap().get_pixel(0, 0),
        &Rgba([4, 5, 6, 255])
    );
    assert_eq!(
        selected.skins[Skin::Pig as usize].get_pixel(0, 0),
        &Rgba([7, 8, 9, 255])
    );
    assert_eq!(
        selected.skins[Skin::Cow as usize],
        base.skins[Skin::Cow as usize]
    );
    // The compass and clock are drawn over the pack's own sprites, at its item resolution.
    let mut pack_instruments = crate::item_animation::Instruments::new(&selected.ui);
    assert_eq!(pack_instruments.tile_size(), 32);
    let frames = pack_instruments
        .advance(0.05, glam::DVec3::ZERO, 0., glam::IVec3::ZERO, 6000, 0)
        .unwrap();
    for (_, pixels) in &frames {
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert!(pixels.chunks(4).any(|p| p == [0, 0, 255, 255]));
    }
    synthetic_zip(&path, &[])?;
    let empty = base.clone().with_pack(&path)?;
    assert_eq!(empty.pixels, base.pixels);
    assert_eq!(empty.ui.layers[2], base.ui.layers[2]);
    assert_eq!(empty.ui.layers[3], base.ui.layers[3]);
    assert_eq!(empty.ui.glyph_widths, base.ui.glyph_widths);
    fs::write(&path, "not a zip")?;
    assert_eq!(base.clone().with_pack(&path)?.pixels, base.pixels);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn config_found_from_any_launch_dir() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-exe-config-{}", std::process::id()));
    fs::create_dir_all(root.join(".local"))?;
    fs::write(root.join(".local/assets-path.txt"), "user-game\n")?;
    assert_eq!(
        assets_config_near_executable(&root.join("target/release/Minecraft.exe")),
        Some(root.join("user-game"))
    );
    fs::remove_file(root.join(".local/assets-path.txt"))?;
    assert_eq!(
        assets_config_near_executable(&root.join("target/release/Minecraft.exe")),
        None
    );
    fs::remove_dir(root.join(".local"))?;
    fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn default_textures_are_complete() -> Result<()> {
    // The default pack is downloaded on first launch, not kept in the repository.
    if !default_textures::ready() {
        eprintln!("Skipped: the default textures have not been downloaded yet");
        return Ok(());
    }
    let mut archive = zip::ZipArchive::new(File::open(default_textures::zip_path())?)?;
    for name in [
        "terrain.png",
        "misc/grasscolor.png",
        "misc/foliagecolor.png",
    ]
    .iter()
    .chain(UI_FILES.iter())
    .chain(SKIN_FILES[..FIRST_LATE_SKIN].iter())
    {
        assert!(
            read_archive_image(&mut archive, name)?.is_some(),
            "Missing {name}"
        );
    }
    let atlas = Atlas::default_pack()?;
    assert!(!atlas.missing_textures);
    // Beta's 16 rows of tiles over 16 for the mods and Release 1.0's two pages.
    assert_eq!(atlas.pixels.dimensions(), (256, 1024));
    assert!(atlas.source.starts_with("default"));
    assert!(atlas.colors.grass.is_some() && atlas.colors.foliage.is_some());
    assert_ne!(atlas.pixels, Atlas::preview().pixels);
    assert!(
        atlas
            .skins
            .iter()
            .enumerate()
            .filter(|(i, _)| !matches!(SKIN_FILES[*i], "art/kz.png" | "particles.png"))
            .all(|(_, s)| s.dimensions() == atlas.skins[0].dimensions())
    );
    assert_ne!(atlas.ui.glyph_widths, Atlas::preview().ui.glyph_widths);
    Ok(())
}

#[test]
fn fallback_font_and_buttons_are_drawn() {
    let ui = UiAssets::default();
    let ink = |code: u32| {
        (0..16).any(|y| {
            (0..16).any(|x| ui.layers[3].get_pixel(code % 16 * 16 + x, code / 16 * 16 + y)[3] > 0)
        })
    };
    assert!((33..127).all(ink), "every printable ASCII glyph has ink");
    assert!(!ink(32));
    assert_eq!(ui.glyph_widths[b'A' as usize], 6);
    assert_eq!(ui.glyph_widths[b'i' as usize], 2);
    assert_eq!(ui.glyph_widths[b' ' as usize], 4);
    for top in [46, 66, 86] {
        assert_eq!(ui.layers[0].get_pixel(100, top + 10)[3], 255);
    }
}

#[test]
fn missing_default_pack_is_not_listed() -> Result<()> {
    let root = test_root("missing-default")?;
    synthetic_zip(
        &root.join("full.zip"),
        &[("terrain.png", png(&RgbaImage::new(256, 256))?)],
    )?;
    synthetic_zip(&root.join("partial.zip"), &[])?;
    let mut missing = Atlas::preview();
    missing.missing_textures = true;
    let packs = scan_texture_packs(vec![root.clone()], &missing, &[]);
    assert_eq!(
        packs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["full.zip", "partial.zip"]
    );
    assert!(pack_has_terrain(&root.join("full.zip")));
    assert!(!pack_has_terrain(&root.join("partial.zip")));
    let restored = missing.clone().with_pack(&root.join("full.zip"))?;
    assert!(!restored.missing_textures);
    assert!(
        missing
            .with_pack(&root.join("partial.zip"))?
            .missing_textures
    );
    let packs = scan_texture_packs(vec![root.clone()], &Atlas::preview(), &[]);
    assert_eq!(packs[0].name, "Default");
    assert_eq!(packs[0].description[0], "The default look of Minecraft");
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn terrain_override_keeps_font_and_skins() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-terrain-{}.png", std::process::id()));
    RgbaImage::from_pixel(256, 256, Rgba([9, 8, 7, 255])).save(&path)?;
    let result = Atlas::from_path(&path);
    fs::remove_file(&path)?;
    let atlas = result?;
    let base = Atlas::base();
    assert_eq!(atlas.pixels.get_pixel(0, 0), &Rgba([9, 8, 7, 255]));
    assert!(!atlas.missing_textures);
    assert_eq!(atlas.ui.layers[3], base.ui.layers[3]);
    assert_eq!(atlas.skins[0], base.skins[0]);
    Ok(())
}

#[test]
fn multimc_mod_order_skips_disabled() {
    let pack = serde_json::json!({"components":[
        {"uid":"net.minecraft","version":"b1.7.3"},
        {"uid":"org.multimc.jarmod.old","disabled":true},
        {"uid":"org.multimc.jarmod.base"},
        {"uid":"org.multimc.jarmod.hydra","disabled":false}
    ]});
    assert_eq!(
        enabled_jar_mods(&pack, Path::new("instance")).unwrap(),
        vec![
            PathBuf::from("instance/jarmods/base.jar"),
            PathBuf::from("instance/jarmods/hydra.jar")
        ]
    );
}

#[test]
fn pack_text_reads_windows_section_signs() {
    assert_eq!(pack_text(b"\xa73Blue \xa7rplain"), "§3Blue §rplain");
    assert_eq!(pack_text("§eUTF-8 é".as_bytes()), "§eUTF-8 é");
}

/// A mod's picture finer than the atlas's tiles keeps its pixels: the atlas grows, with every
/// other tile looking as it did, and is as it was when the mod's tiles are gone.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_atlas_grows_for_a_mods_finer_picture_and_shrinks_back() -> Result<()> {
    use crate::modding::mod_events::TileSlot;
    let root = test_root("mod-fine-tiles")?;
    let pack = root.join("pack.zip");
    let strip = RgbaImage::from_fn(16, 32, |x, y| Rgba([x as u8, y as u8, 7, 255]));
    synthetic_zip(&pack, &[("custom_terrain_3.png", png(&strip)?)])?;
    let checks = |side: u32| TileSlot {
        frames: None,
        tile: 136,
        width: side,
        height: side,
        rgba: std::sync::Arc::new(
            (0..side * side)
                .flat_map(|i| [(i % side) as u8, (i / side) as u8, 0, 255])
                .collect(),
        ),
        pack: None,
    };
    let native = Atlas::preview().with_pack(&pack)?;
    assert_eq!((native.pixels.width(), native.animations.len()), (256, 1));
    // As fine as its picture, and no finer than 64 pixels a tile.
    for (picture, side) in [(8, 16), (16, 16), (32, 32), (64, 64), (256, 64)] {
        let mut atlas = native.clone();
        let mut drawing = crate::app::mods::Drawing::default();
        drawing.set_tiles(vec![checks(picture)]);
        drawing.paint(&mut atlas, None);
        assert_eq!(atlas.pixels.dimensions(), (side * 16, side * ATLAS_ROWS));
        let scale = side / 16;
        for (x, y, pixel) in atlas.pixels.enumerate_pixels() {
            if (x / side, y / side) == (136 % 16, 136 / 16) {
                if picture == side {
                    assert_eq!(pixel.0, [(x % side) as u8, (y % side) as u8, 0, 255]);
                }
            } else {
                assert_eq!(pixel, native.pixels.get_pixel(x / scale, y / scale));
            }
        }
        // The pack's animations are written over the atlas: they have its tiles' size.
        assert_eq!(atlas.animations[0].size(), side);
        assert_eq!(
            atlas.animations[0].frame(1).len() as u32,
            side * side * 4,
            "two frames still"
        );
        assert_eq!(atlas.animations[0].frame(1)[..4], [0, 16, 7, 255]);
        drawing.unpaint(&mut atlas);
        assert_eq!(atlas.pixels, native.pixels);
        assert_eq!(atlas.animations[0].size(), 16);
    }
    let _ = fs::remove_dir_all(root);
    Ok(())
}

/// A mod's atlas tiles take the texture pack's own pictures where the tile names a file of
/// the pack and the pack has it, as ModLoader read a mod's textures through the pack.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn mods_tiles_are_painted_from_the_pack_where_it_has_them() -> Result<()> {
    use crate::modding::mod_events::{PackPicture, TileSlot};
    let root = test_root("mod-tiles")?;
    let pack = root.join("pack.zip");
    let blue = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 255, 255]));
    // A sheet twice the size of the mod's own: its right half is green.
    let sheet = RgbaImage::from_fn(32, 16, |x, _| {
        if x < 16 {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 255, 0, 255])
        }
    });
    synthetic_zip(
        &pack,
        &[
            ("leafmod/blocks/oak.png", png(&blue)?),
            ("leafmod/sheet.png", png(&sheet)?),
        ],
    )?;
    let red = std::sync::Arc::new([255, 0, 0, 255].repeat(8 * 8));
    let slot = |tile: u16, path: &str, part: [u32; 4], of: [u32; 2]| TileSlot {
        frames: None,
        tile,
        width: 8,
        height: 8,
        rgba: red.clone(),
        pack: (!path.is_empty()).then(|| PackPicture {
            path: path.into(),
            part,
            of,
        }),
    };
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(vec![
        slot(136, "leafmod/blocks/oak.png", [0, 0, 8, 8], [8, 8]),
        slot(137, "leafmod/blocks/missing.png", [0, 0, 8, 8], [8, 8]),
        slot(138, "leafmod/sheet.png", [8, 0, 8, 8], [16, 8]),
        slot(139, "", [0, 0, 8, 8], [8, 8]),
    ]);
    let tile = |atlas: &Atlas, tile: u32| -> Vec<[u8; 4]> {
        let side = atlas.pixels.width() / 16;
        let mut colours: Vec<_> = image::imageops::crop_imm(
            &atlas.pixels,
            tile % 16 * side,
            tile / 16 * side,
            side,
            side,
        )
        .to_image()
        .enumerate_pixels()
        // One for each of the sixteen by sixteen, however fine the atlas has become.
        .filter(|(x, y, _)| x % (side / 16) == 0 && y % (side / 16) == 0)
        .map(|(_, _, pixel)| pixel.0)
        .collect();
        colours.dedup();
        colours
    };
    let mut atlas = Atlas::preview();
    let untouched = tile(&atlas, 140);
    drawing.paint(&mut atlas, Some(&pack));
    assert_eq!(tile(&atlas, 136), [[0, 0, 255, 255]], "the pack's picture");
    assert_eq!(tile(&atlas, 137), [[255, 0, 0, 255]], "the pack lacks it");
    assert_eq!(
        tile(&atlas, 138),
        [[0, 255, 0, 255]],
        "the same part of a larger sheet"
    );
    assert_eq!(
        tile(&atlas, 139),
        [[255, 0, 0, 255]],
        "no file of the pack named"
    );
    assert_eq!(tile(&atlas, 140), untouched);
    // Without a pack, or with one that is not there, every tile is the mod's own.
    for pack in [None, Some(root.join("gone.zip"))] {
        let mut atlas = Atlas::preview();
        drawing.paint(&mut atlas, pack.as_deref());
        for index in 136..140 {
            assert_eq!(tile(&atlas, index), [[255, 0, 0, 255]]);
        }
    }
    let _ = fs::remove_dir_all(root);
    Ok(())
}

/// A mod's moving tile steps through its frames on the atlas, in its own order and time, and
/// goes when the mods' pictures do.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_mods_moving_tile_is_animated_on_the_atlas() {
    use crate::modding::mod_events::{TileFrames, TileSlot};
    // Three 2-pixel frames, each one colour: 0, 1, 2.
    let strip: Vec<u8> = (0..2 * 6)
        .flat_map(|i| [(i / 4) as u8, 0, 0, 255])
        .collect();
    let slot = TileSlot {
        tile: 300,
        width: 2,
        height: 2,
        rgba: std::sync::Arc::new(strip[..16].to_vec()),
        pack: None,
        frames: Some(std::sync::Arc::new(TileFrames {
            rgba: strip,
            side: 2,
            count: 3,
            order: vec![0, 1, 2, 1],
            time: 2,
        })),
    };
    let mut atlas = Atlas::preview();
    let before = atlas.animations.len();
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(vec![slot]);
    drawing.paint(&mut atlas, None);
    assert_eq!(atlas.animations.len(), before + 1);
    let moving = atlas.animations.last().unwrap();
    assert!(moving.own && moving.tiles == [300]);
    let side = atlas.pixels.width() / 16;
    assert_eq!(moving.size(), side);
    // Two ticks a frame, in the order 0, 1, 2, 1.
    let shown: Vec<u8> = (0..10).map(|tick| moving.frame(tick)[0]).collect();
    assert_eq!(shown, [0, 0, 1, 1, 2, 2, 1, 1, 0, 0]);
    drawing.unpaint(&mut atlas);
    assert_eq!(atlas.animations.len(), before);
}
