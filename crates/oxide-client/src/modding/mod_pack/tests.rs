use super::*;
use std::{io::Write, path::PathBuf};

/// An empty folder of this test's own, under the build's target folder.
pub(crate) fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/mod-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

pub(crate) fn manifest(id: &str, extra: &str) -> String {
    format!(r#"{{"format":1,"id":"{id}","version":"1.0.0","api":"0.1"{extra}}}"#)
}

/// Writes an unpacked mod under `root` and returns its folder.
pub(crate) fn write_mod(root: &Path, id: &str, extra: &str, main: &str) -> PathBuf {
    let folder = root.join(id);
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    std::fs::write(folder.join("mod.json"), manifest(id, extra)).unwrap();
    std::fs::write(folder.join("scripts/main.luau"), main).unwrap();
    folder
}

fn zipped(entries: &[(&str, &[u8])]) -> std::io::Cursor<Vec<u8>> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    std::io::Cursor::new(writer.finish().unwrap().into_inner())
}

fn refusal(result: Result<impl Sized>) -> String {
    match result {
        Ok(_) => panic!("it was accepted"),
        Err(error) => format!("{error:#}"),
    }
}

#[test]
fn versions_and_ranges() {
    assert_eq!(Version::parse("1.2.3").unwrap(), Version([1, 2, 3]));
    assert_eq!(Version::parse("2").unwrap(), Version([2, 0, 0]));
    assert_eq!(Version::parse("1.10").unwrap().to_string(), "1.10.0");
    assert!(Version::parse("1.10").unwrap() > Version::parse("1.9.9").unwrap());
    for bad in ["", "1.", "a", "1.2.3.4", "-1", "1.x", "1 .2", "99999999999"] {
        assert!(Version::parse(bad).is_err(), "{bad}");
    }
    let range = Range::parse(">=1.2 <2.0").unwrap();
    for (version, inside) in [
        ("1.2", true),
        ("1.9.9", true),
        ("1.1.9", false),
        ("2.0", false),
    ] {
        assert_eq!(range.contains(Version::parse(version).unwrap()), inside);
    }
    assert!(Range::parse("*").unwrap().contains(Version([0, 0, 1])));
    assert!(Range::parse("1.5").unwrap().contains(Version([3, 0, 0])));
    assert!(!Range::parse("=1.5").unwrap().contains(Version([1, 5, 1])));
    assert!(
        Range::parse(">1 <=1.5")
            .unwrap()
            .contains(Version([1, 5, 0]))
    );
    assert!(Range::parse(">=x").is_err());
}

#[test]
fn manifest_reads_every_key() {
    let manifest = Manifest::parse(
        br#"{
            "format": 1, "id": "osm.shop", "name": "Shop", "version": "1.2.0",
            "authors": ["a", "b"], "description": "Buy and sell.", "api": "0.1",
            "entry": "scripts/start.luau", "uses": ["ui", "input"],
            "depends": { "osm.core": ">=1.0" }, "conflicts": ["other.shop"],
            "scope": "server", "memory_mib": 64, "from_the_future": { "ignored": true }
        }"#,
    )
    .unwrap();
    assert_eq!(manifest.id, "osm.shop");
    assert_eq!(manifest.name, "Shop");
    assert_eq!(manifest.version, Version([1, 2, 0]));
    assert_eq!(manifest.api, (0, 1));
    assert_eq!(manifest.entry, "start");
    assert_eq!(manifest.uses, ["ui", "input"]);
    assert_eq!(manifest.depends.len(), 1);
    assert_eq!(manifest.conflicts, ["other.shop"]);
    assert!(manifest.server_scope);
    assert_eq!(manifest.memory_mib, 64);
    // What may be left out.
    let short = Manifest::parse(manifest_text("sneak-toggle", "").as_bytes()).unwrap();
    assert_eq!(
        (short.name.as_str(), short.entry.as_str()),
        ("sneak-toggle", "main")
    );
    assert_eq!(short.memory_mib, DEFAULT_MEMORY_MIB);
    assert!(!short.server_scope);
}

fn manifest_text(id: &str, extra: &str) -> String {
    manifest(id, extra)
}

#[test]
fn manifest_refuses_what_it_cannot_run() {
    for (json, reason) in [
        ("not json", "not JSON"),
        ("[]", "not an object"),
        (
            r#"{"id":"a","version":"1","api":"0.1"}"#,
            "\"format\" must be 1",
        ),
        (
            r#"{"format":2,"id":"a","version":"1","api":"0.1"}"#,
            "\"format\" must be 1",
        ),
        (
            r#"{"format":1,"version":"1","api":"0.1"}"#,
            "\"id\" is missing",
        ),
        (
            r#"{"format":1,"id":"Bad Id","version":"1","api":"0.1"}"#,
            "lowercase",
        ),
        (
            r#"{"format":1,"id":"a..b","version":"1","api":"0.1"}"#,
            "lowercase",
        ),
        (
            r#"{"format":1,"id":"../a","version":"1","api":"0.1"}"#,
            "lowercase",
        ),
        (
            r#"{"format":1,"id":"a","api":"0.1"}"#,
            "\"version\" is missing",
        ),
        (
            r#"{"format":1,"id":"a","version":"one","api":"0.1"}"#,
            "not numbers",
        ),
        (
            r#"{"format":1,"id":"a","version":"1"}"#,
            "\"api\" is missing",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"1.0"}"#,
            "needs API 1.0",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.13"}"#,
            "needs API 0.13",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0"}"#,
            "a major and a minor",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","entry":"../main.luau"}"#,
            "under scripts/",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","entry":"scripts/main.txt"}"#,
            "under scripts/",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","uses":["telepathy"]}"#,
            "not a feature",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","depends":{"a":"*"}}"#,
            "depends on itself",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","memory_mib":4096}"#,
            "from 1 to 128",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","scope":"world"}"#,
            "neither",
        ),
        (
            r#"{"format":1,"id":"a","version":"1","api":"0.1","name":7}"#,
            "not text",
        ),
    ] {
        let error = refusal(Manifest::parse(json.as_bytes()));
        assert!(error.contains(reason), "{json}: {error}");
    }
    let huge = format!(r#"{{"format":1,"pad":"{}"}}"#, "x".repeat(70_000));
    assert!(refusal(Manifest::parse(huge.as_bytes())).contains("larger than"));
}

#[test]
fn folder_pack_is_read() {
    let root = scratch("folder-pack");
    let folder = write_mod(&root, "demo.mod", "", "return {}");
    std::fs::create_dir_all(folder.join("scripts/lib")).unwrap();
    std::fs::write(folder.join("scripts/lib/util.luau"), "return 1").unwrap();
    std::fs::write(folder.join("scripts/notes.txt"), "not a script").unwrap();
    std::fs::write(folder.join("README.md"), "hello").unwrap();
    let pack = Pack::open(&folder).unwrap();
    assert_eq!(pack.manifest.id, "demo.mod");
    assert_eq!(
        pack.scripts.keys().collect::<Vec<_>>(),
        ["lib/util", "main"]
    );
    // Saving a file changes the folder's fingerprint; reading it does not.
    let before = fingerprint(&folder);
    assert_eq!(before, fingerprint(&folder));
    std::fs::write(
        folder.join("scripts/main.luau"),
        "return { changed = true }",
    )
    .unwrap();
    assert_ne!(before, fingerprint(&folder));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn folder_pack_needs_its_manifest_and_entry() {
    let root = scratch("folder-missing");
    let folder = write_mod(&root, "demo", "", "return {}");
    std::fs::remove_file(folder.join("scripts/main.luau")).unwrap();
    assert!(refusal(Pack::open(&folder)).contains("entry script scripts/main.luau"));
    std::fs::remove_file(folder.join("mod.json")).unwrap();
    assert!(refusal(Pack::open(&folder)).contains("no readable mod.json"));
    // A script that is not text is not a script.
    let folder = write_mod(&root, "binary", "", "");
    std::fs::write(folder.join("scripts/main.luau"), [0x06, 0x03, 0x00, 0xFF]).unwrap();
    assert!(refusal(Pack::open(&folder)).contains("not"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn zipped_pack_is_read() {
    let manifest = manifest("zipped.mod", "");
    let Files {
        manifest: found,
        scripts,
        images,
        sounds,
    } = read_archive(zipped(&[
        ("mod.json", manifest.as_bytes()),
        ("scripts/main.luau", b"return {}"),
        ("scripts/lib/a.luau", b"return 1"),
        ("assets/textures/icon.png", &[0x89, b'P', b'N', b'G']),
        ("assets/notes.txt", b"not an image"),
        ("assets/sounds/rain.ogg", b"OggS"),
    ]))
    .unwrap();
    assert_eq!(found, manifest.as_bytes());
    assert_eq!(scripts.keys().collect::<Vec<_>>(), ["lib/a", "main"]);
    // Images are kept, still encoded, by their path under assets/; nothing else is read.
    assert_eq!(images.keys().collect::<Vec<_>>(), ["textures/icon.png"]);
    assert_eq!(sounds.keys().collect::<Vec<_>>(), ["sounds/rain.ogg"]);
    assert_eq!(
        **images.get("textures/icon.png").unwrap(),
        [0x89, b'P', b'N', b'G']
    );

    let root = scratch("zipped-pack");
    let file = root.join("zipped.oxmod");
    std::fs::write(
        &file,
        zipped(&[
            ("mod.json", manifest.as_bytes()),
            ("scripts/main.luau", b"return {}"),
        ])
        .into_inner(),
    )
    .unwrap();
    assert_eq!(Pack::open(&file).unwrap().manifest.id, "zipped.mod");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn zipped_pack_refuses_unsafe_contents() {
    let manifest = manifest("zipped.mod", "");
    let good: (&str, &[u8]) = ("mod.json", manifest.as_bytes());
    for (name, reason) in [
        ("../outside.luau", "unsafe name"),
        ("scripts/../../outside.luau", "unsafe name"),
        ("/etc/passwd", "unsafe name"),
        ("C:/Windows/system.ini", "unsafe name"),
        ("scripts\\main.luau", "unsafe name"),
        ("scripts/./main.luau", "unsafe name"),
        ("scripts/trailing./x.luau", "unsafe name"),
        ("scripts/a/b/c/d/e/f/g/h/i/j/k/l/m.luau", "unsafe name"),
    ] {
        let error = refusal(read_archive(zipped(&[good, (name, b"x")])));
        assert!(error.contains(reason), "{name}: {error}");
    }
    let error = refusal(read_archive(zipped(&[
        good,
        ("scripts/main.luau", b"a"),
        ("scripts/MAIN.luau", b"b"),
    ])));
    assert!(error.contains("twice"), "{error}");
    let error = refusal(read_archive(zipped(&[("scripts/main.luau", b"a")])));
    assert!(error.contains("no mod.json"), "{error}");
    assert!(refusal(read_archive(std::io::Cursor::new(b"not a zip".to_vec()))).contains("zip"));
}

#[test]
fn zipped_pack_refuses_bombs() {
    let manifest = manifest("zipped.mod", "");
    let good: (&str, &[u8]) = ("mod.json", manifest.as_bytes());
    // A script past its size, however small it packs.
    let big = vec![b' '; 2 * 1024 * 1024];
    let error = refusal(read_archive(zipped(&[good, ("scripts/main.luau", &big)])));
    assert!(error.contains("larger than"), "{error}");
    // A file that inflates far more than a real one would.
    let zeros = vec![0_u8; 12 * 1024 * 1024];
    let error = refusal(read_archive(zipped(&[good, ("assets/blob.bin", &zeros)])));
    assert!(error.contains("inflates more than"), "{error}");
    // More entries than a pack may hold.
    let names: Vec<String> = (0..4100).map(|i| format!("assets/{i}.txt")).collect();
    let mut entries: Vec<(&str, &[u8])> = vec![good];
    entries.extend(names.iter().map(|name| (name.as_str(), &b""[..])));
    let error = refusal(read_archive(zipped(&entries)));
    assert!(error.contains("more than 4096 entries"), "{error}");
}

#[test]
fn names_a_pack_may_hold() {
    for name in [
        "mod.json",
        "scripts/main.luau",
        "assets/textures/a b.png",
        "a/b/c",
    ] {
        assert!(safe_name(name), "{name}");
    }
    for name in [
        "", "/a", "a//b", "a/../b", "..", "a\\b", "a:b", "a/./b", "a/b.", "a /b",
    ] {
        assert!(!safe_name(name), "{name}");
    }
    assert!(valid_id("sneak-toggle") && valid_id("osm.shop_2"));
    for id in ["", "Toggle", "a b", ".a", "a.", "a/b", &"x".repeat(65)] {
        assert!(!valid_id(id), "{id}");
    }
}
