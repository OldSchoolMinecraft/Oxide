use super::*;
use std::io::Write;

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

const HASH: &str = "770572e819335b6c0a053f8378ad88eda189fc14";

#[test]
fn sha1_is_the_launchers() {
    assert_eq!(sha1(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert!(valid_hash(HASH));
    for hash in [
        "",
        "770572e8",
        "../../../../../../../../../../../../etc/pwd",
        &HASH.replace('7', "g"),
    ] {
        assert!(!valid_hash(hash), "{hash}");
    }
}

#[test]
fn only_mojang_is_asked() {
    for url in [
        "https://piston-meta.mojang.com/v1/packages/abc/1.6.4.json",
        "https://launchermeta.mojang.com/v1/packages/abc/legacy.json",
        "https://launcher.mojang.com/v1/objects/abc/client.jar",
    ] {
        assert!(mojang(url), "{url}");
    }
    for url in [
        "http://launcher.mojang.com/v1/objects/abc/client.jar",
        "https://mojang.com.example.net/client.jar",
        "https://example.net/?mojang.com",
        "https://notmojang.com/client.jar",
        "file:///etc/passwd",
        "not a url",
    ] {
        assert!(!mojang(url), "{url}");
    }
}

#[test]
fn version_file_is_found_in_the_manifest() {
    let manifest = serde_json::json!({ "versions": [
        { "id": "1.7.2", "url": "https://piston-meta.mojang.com/a/1.7.2.json", "sha1": HASH },
        { "id": "1.6.4", "url": "https://piston-meta.mojang.com/b/1.6.4.json", "sha1": HASH },
    ]});
    let (url, hash) = version_entry(&manifest, VERSION).unwrap();
    assert_eq!(url, "https://piston-meta.mojang.com/b/1.6.4.json");
    assert_eq!(hash, HASH);
    // A manifest without it, or one that points elsewhere, is refused.
    assert!(version_entry(&serde_json::json!({ "versions": [] }), VERSION).is_err());
    let elsewhere = serde_json::json!({ "versions": [
        { "id": "1.6.4", "url": "https://example.net/1.6.4.json", "sha1": HASH },
    ]});
    assert!(version_entry(&elsewhere, VERSION).is_err());
    let unhashed = serde_json::json!({ "versions": [
        { "id": "1.6.4", "url": "https://piston-meta.mojang.com/b/1.6.4.json", "sha1": "x" },
    ]});
    assert!(version_entry(&unhashed, VERSION).is_err());
    let entry =
        serde_json::json!({ "url": "https://launcher.mojang.com/c/client.jar", "sha1": HASH });
    assert!(download_entry(&entry).is_ok());
    assert!(
        download_entry(&serde_json::json!({ "url": "https://example.net/c.jar", "sha1": HASH }))
            .is_err()
    );
    assert!(download_entry(&serde_json::Value::Null).is_err());
}

#[test]
fn font_is_taken_out_of_the_jar_and_nothing_else() {
    let jar = archive(&[
        ("assets/minecraft/font/glyph_sizes.bin", b"sizes"),
        (
            "assets/minecraft/textures/font/unicode_page_00.png",
            b"page0",
        ),
        (
            "assets/minecraft/textures/font/unicode_page_FE.png",
            b"pagefe",
        ),
        ("assets/minecraft/textures/font/unicode_page_zz.png", b"bad"),
        (
            "assets/minecraft/textures/font/unicode_page_000.png",
            b"bad",
        ),
        (
            "assets/minecraft/textures/font/unicode_page_../../x.png",
            b"bad",
        ),
        ("assets/minecraft/textures/font/ascii.png", b"ascii"),
        ("assets/minecraft/lang/en_US.lang", b"gui.done=Done"),
        ("net/minecraft/client/Minecraft.class", b"code"),
    ]);
    let mut files = font_files(&jar).unwrap();
    files.sort();
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    // Each is kept under a plain name of its own, the page's digits in lower case.
    assert_eq!(
        names,
        [
            "glyph_sizes.bin",
            "unicode_page_00.png",
            "unicode_page_fe.png"
        ]
    );
    assert_eq!(files[0].1, b"sizes");
    assert_eq!(files[2].1, b"pagefe");
    // A jar without the font, or something that is no jar, is an error.
    let empty = archive(&[("net/minecraft/client/Minecraft.class", b"code")]);
    assert!(font_files(&empty).is_err());
    assert!(font_files(b"not a zip").is_err());
    // Nothing of the font is too large to keep.
    let huge = vec![0_u8; MAX_PAGE as usize + 1];
    let bloated = archive(&[
        ("assets/minecraft/font/glyph_sizes.bin", b"sizes"),
        ("assets/minecraft/textures/font/unicode_page_00.png", &huge),
    ]);
    assert!(font_files(&bloated).is_err());
}

/// A data folder an earlier build left the font in, without the Creative inventory's
/// textures: they are fetched beside it, and the font is written over without complaint.
/// It sets the data folder for the process, so it is run by itself.
#[test]
#[ignore = "network: downloads release 1.6.4's jar from Mojang twice"]
fn creative_textures_are_fetched_beside_an_older_font() -> Result<()> {
    let home = std::env::temp_dir().join(format!("oxide-creative-fetch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: this ignored test is run alone, so no other thread reads the environment.
    unsafe { std::env::set_var("OXIDE_HOME", &home) };
    ensure_files(None)?;
    let creative = crate::creative_inventory::folder();
    std::fs::remove_dir_all(&creative)?;
    assert!(have_font() && creative_textures_missing());
    ensure_creative_textures()?;
    assert!(!creative_textures_missing());
    for name in crate::creative_inventory::TEXTURES {
        let image = image::open(creative.join(name))?;
        assert_eq!((image.width(), image.height()), (256, 256), "{name}");
    }
    assert!(crate::creative_inventory::load_textures());
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

/// Fetches German, the list and the font from Mojang into a folder of its own, and reads
/// them back. It sets the data folder for the process, so it is run by itself.
#[test]
#[ignore = "network: downloads release 1.6.4's languages and font from Mojang"]
fn languages_and_font_download_from_mojang() -> Result<()> {
    let home = std::env::temp_dir().join(format!("oxide-lang-fetch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: this ignored test is run alone, so no other thread reads the environment.
    unsafe { std::env::set_var("OXIDE_HOME", &home) };
    assert!(missing(None));
    ensure_files(Some("de_DE"))?;
    assert!(!missing(Some("de_DE")));
    let languages = super::super::languages();
    assert!(languages.len() > 50, "{} languages", languages.len());
    assert!(languages.iter().any(|l| l.code == "ru_RU"));
    let german = super::super::load("de_DE").expect("downloaded");
    assert_eq!(german.language.name, "Deutsch");
    assert_eq!(german.get("gui.done"), Some("Fertig"));
    // Every key the index names is one 1.6.4's languages have.
    let index = super::super::index();
    let unknown: Vec<_> = index
        .iter()
        .filter(|(_, key)| german.get(key).is_none())
        .collect();
    assert!(unknown.len() < 20, "{unknown:?}");
    let font = folder().join("font");
    assert_eq!(std::fs::read(font.join("glyph_sizes.bin"))?.len(), 0x10000);
    let pages = std::fs::read_dir(&font)?.count();
    assert!(pages > 200, "{pages} font files");
    // A second call has nothing to do, offline or not.
    ensure_files(Some("de_DE"))?;
    // A language 1.6.4 does not have is an error, and leaves nothing behind.
    assert!(ensure_files(Some("zz_ZZ")).is_err());
    assert!(!folder().join("zz_ZZ.lang").exists());
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

/// Release 1.0's Creative inventory texture comes out of 1.0's own jar, and is the 256 pixel
/// sheet the screen reads. It sets the data folder for the process, so it is run by itself.
#[test]
#[ignore = "network: downloads release 1.0's jar from Mojang"]
fn classic_creative_texture_is_fetched_from_release_one() -> Result<()> {
    let home = std::env::temp_dir().join(format!("oxide-classic-fetch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: this ignored test is run alone, so no other thread reads the environment.
    unsafe { std::env::set_var("OXIDE_HOME", &home) };
    assert!(classic_creative_texture_missing());
    ensure_classic_creative_texture()?;
    assert!(!classic_creative_texture_missing());
    let image = image::open(classic_creative_path())?;
    assert_eq!((image.width(), image.height()), (256, 256));
    assert!(crate::creative_inventory::load_classic_texture());
    // Fetched once, it is not fetched again.
    ensure_classic_creative_texture()?;
    std::fs::remove_dir_all(&home)?;
    Ok(())
}
