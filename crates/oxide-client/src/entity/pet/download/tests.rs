use super::*;
use std::{cell::RefCell, io::Write, path::PathBuf};

/// A PNG of one color, `width` by `height`.
fn png(width: u32, height: u32, shade: u8) -> Vec<u8> {
    let image =
        image::RgbaImage::from_pixel(width, height, image::Rgba([shade, shade, shade, 255]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// A texture of the shape its kind has: a dragon's sheet is square, the others' are wide.
fn texture(kind: &str, shade: u8) -> Vec<u8> {
    match kind {
        "dragon" => png(256, 256, shade),
        "herobrine" => png(64, 64, shade),
        "parrot" => png(32, 32, shade),
        _ => png(64, 32, shade),
    }
}

fn archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        writer
            .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn manifest(zip: &[u8]) -> Vec<u8> {
    serde_json::json!({ "bundle_sha256": sha256(zip).to_uppercase() })
        .to_string()
        .into_bytes()
}

/// An archive of every texture but those named in `without`, each in a shade of its own.
fn bundle(without: &[&str]) -> Vec<u8> {
    let files: Vec<_> = wanted()
        .enumerate()
        .filter(|(_, (_, file))| !without.contains(file))
        .map(|(i, (kind, file))| (format!("{kind}/{file}"), texture(kind, 10 + i as u8)))
        .collect();
    archive(&files)
}

/// An empty folder of the test's own.
fn folder(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("oxide-pet-download-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

/// A server with `zip` on it, which notes what it is asked for.
struct Server {
    zip: Vec<u8>,
    json: Vec<u8>,
    asked: RefCell<Vec<File>>,
}

impl Server {
    fn new(zip: Vec<u8>) -> Self {
        Self {
            json: manifest(&zip),
            zip,
            asked: RefCell::default(),
        }
    }

    fn sync(&self, folder: &Path) -> Result<()> {
        let fetch = |file| {
            self.asked.borrow_mut().push(file);
            Ok(match file {
                File::Manifest => self.json.clone(),
                File::Archive => self.zip.clone(),
            })
        };
        sync(folder, Some(&fetch))
    }

    fn asked(&self) -> Vec<File> {
        self.asked.take()
    }
}

#[test]
fn missing_textures_are_downloaded_and_the_players_own_are_kept() {
    let folder = folder("download");
    std::fs::create_dir_all(folder.join("cat")).unwrap();
    let own = png(128, 64, 200);
    std::fs::write(folder.join("cat/black.png"), &own).unwrap();
    let server = Server::new(bundle(&[]));
    server.sync(&folder).unwrap();
    assert_eq!(server.asked(), [File::Manifest, File::Archive]);
    assert!(missing(&folder).is_empty());
    // Every texture is where the pets read it, and the player's own is as it was.
    assert_eq!(std::fs::read(folder.join("cat/black.png")).unwrap(), own);
    assert_eq!(
        std::fs::read(folder.join("cat/ocelot.png")).unwrap(),
        png(64, 32, 10)
    );
    assert!(folder.join("aether/Mob_FlyingPigWings.png").is_file());
    assert_eq!(
        std::fs::read(folder.join("textures.zip")).unwrap(),
        server.zip
    );
    // With nothing missing, the server is not asked again.
    server.sync(&folder).unwrap();
    assert_eq!(server.asked(), []);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn kept_archive_restores_a_texture_without_the_network() {
    let folder = folder("kept");
    let server = Server::new(bundle(&[]));
    server.sync(&folder).unwrap();
    server.asked();
    std::fs::remove_file(folder.join("aether/aerbunny.png")).unwrap();
    std::fs::remove_file(folder.join("cat/red.png")).unwrap();
    // Offline: nothing to ask, and nothing needs asking.
    sync(&folder, None).unwrap();
    assert!(missing(&folder).is_empty());
    std::fs::remove_file(folder.join("cat/red.png")).unwrap();
    server.sync(&folder).unwrap();
    assert_eq!(server.asked(), []);
    assert!(missing(&folder).is_empty());
    // A kept archive that no longer matches its manifest is not trusted: it is fetched again.
    std::fs::remove_file(folder.join("cat/red.png")).unwrap();
    std::fs::write(folder.join("textures.zip"), b"damaged").unwrap();
    sync(&folder, None).unwrap();
    assert_eq!(missing(&folder), [("cat", "red.png")]);
    server.sync(&folder).unwrap();
    assert_eq!(server.asked(), [File::Manifest, File::Archive]);
    assert!(missing(&folder).is_empty());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn server_is_asked_for_the_archive_again_only_when_it_has_another() {
    let folder = folder("update");
    let server = Server::new(bundle(&["aerbunny.png"]));
    server.sync(&folder).unwrap();
    assert_eq!(server.asked(), [File::Manifest, File::Archive]);
    assert_eq!(missing(&folder), [("aether", "aerbunny.png")]);
    // The same archive is still on the server: its manifest is read and that is all.
    server.sync(&folder).unwrap();
    assert_eq!(server.asked(), [File::Manifest]);
    // A new archive has the aerbunny, and other cats: only what was missing is taken from it.
    let ocelot = std::fs::read(folder.join("cat/ocelot.png")).unwrap();
    let mut files: Vec<_> = wanted()
        .map(|(kind, file)| (format!("{kind}/{file}"), texture(kind, 99)))
        .collect();
    files.push(("readme.txt".into(), b"hello".to_vec()));
    let newer = Server::new(archive(&files));
    newer.sync(&folder).unwrap();
    assert_eq!(newer.asked(), [File::Manifest, File::Archive]);
    assert!(missing(&folder).is_empty());
    assert_eq!(
        std::fs::read(folder.join("aether/aerbunny.png")).unwrap(),
        png(64, 32, 99)
    );
    assert_eq!(
        std::fs::read(folder.join("cat/ocelot.png")).unwrap(),
        ocelot
    );
    assert_eq!(
        std::fs::read(folder.join("textures.zip")).unwrap(),
        newer.zip
    );
    assert!(!folder.join("readme.txt").exists());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn offline_without_an_archive_asks_nothing_and_adds_nothing() {
    let folder = folder("offline");
    sync(&folder, None).unwrap();
    assert_eq!(missing(&folder).len(), 29);
    assert!(!folder.exists());
}

/// Mr Chonks's coat is Oxide's own, and comes in the archive as the others' textures do.
#[test]
fn mr_chonks_coat_comes_with_the_other_textures() {
    // A folder from before his coat was in the archive: it has every texture but that.
    let folder = folder("chonks");
    let older = Server::new(bundle(&["mr_chonks.png"]));
    older.sync(&folder).unwrap();
    assert_eq!(older.asked(), [File::Manifest, File::Archive]);
    assert_eq!(missing(&folder), [("cat", "mr_chonks.png")]);
    // While the server has only that archive, its manifest is read and that is all.
    older.sync(&folder).unwrap();
    assert_eq!(older.asked(), [File::Manifest]);
    // An archive with his coat in it is fetched, and the coat is all that is taken from it.
    let ocelot = std::fs::read(folder.join("cat/ocelot.png")).unwrap();
    let files: Vec<_> = wanted()
        .map(|(kind, file)| (format!("{kind}/{file}"), texture(kind, 99)))
        .collect();
    let newer = Server::new(archive(&files));
    newer.sync(&folder).unwrap();
    assert_eq!(newer.asked(), [File::Manifest, File::Archive]);
    assert!(missing(&folder).is_empty());
    assert_eq!(
        std::fs::read(folder.join("cat/mr_chonks.png")).unwrap(),
        png(64, 32, 99)
    );
    assert_eq!(
        std::fs::read(folder.join("cat/ocelot.png")).unwrap(),
        ocelot
    );
    std::fs::remove_dir_all(&folder).unwrap();
    // A coat of the player's own painting is left as it is.
    std::fs::create_dir_all(folder.join("cat")).unwrap();
    let own = png(128, 64, 200);
    std::fs::write(folder.join("cat/mr_chonks.png"), &own).unwrap();
    newer.sync(&folder).unwrap();
    assert!(missing(&folder).is_empty());
    assert_eq!(
        std::fs::read(folder.join("cat/mr_chonks.png")).unwrap(),
        own
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn archives_that_do_not_match_or_hold_no_textures_are_refused() {
    let folder = folder("refused");
    let zip = bundle(&[]);
    // Not the archive the manifest names.
    let mut wrong = Server::new(zip.clone());
    wrong.json = manifest(b"another");
    assert!(wrong.sync(&folder).is_err());
    assert_eq!(wrong.asked(), [File::Manifest, File::Archive]);
    // A manifest that names none is not followed to an archive; nor is one that is not JSON.
    wrong.json = b"{}".to_vec();
    assert!(wrong.sync(&folder).is_err());
    assert_eq!(wrong.asked(), [File::Manifest]);
    wrong.json = b"<html>Not Found</html>".to_vec();
    assert!(wrong.sync(&folder).is_err());
    assert_eq!(wrong.asked(), [File::Manifest]);
    // Not a ZIP, and a ZIP with nothing of the pets' in it: names that only resemble theirs,
    // or that would leave the folder, are not theirs.
    assert!(Server::new(b"not a zip".to_vec()).sync(&folder).is_err());
    let strangers = archive(&[
        ("terrain.png".into(), png(64, 32, 1)),
        ("black.png".into(), png(64, 32, 1)),
        ("cat/../../black.png".into(), png(64, 32, 1)),
        ("pets/cat/black.png".into(), png(64, 32, 1)),
    ]);
    assert!(Server::new(strangers).sync(&folder).is_err());
    // None of them left anything behind.
    assert!(!folder.exists());
    // A server that cannot be reached is an error too.
    let down = |_: File| -> Result<Vec<u8>> { anyhow::bail!("connection refused") };
    assert!(sync(&folder, Some(&down)).is_err());
    assert!(!folder.exists());
}

#[test]
fn texture_of_the_wrong_shape_is_skipped_and_the_rest_are_added() {
    let folder = folder("shape");
    let files: Vec<_> = wanted()
        .map(|(kind, file)| {
            let bytes = match file {
                "siamese.png" => png(64, 64, 5),
                "sheepuff.png" => b"not a png".to_vec(),
                // A dragon's sheet is square; a wide one is another animal's.
                "dragon_eyes.png" => png(64, 32, 5),
                _ => texture(kind, 5),
            };
            (format!("{kind}/{file}"), bytes)
        })
        .collect();
    Server::new(archive(&files)).sync(&folder).unwrap();
    assert_eq!(
        missing(&folder),
        [
            ("cat", "siamese.png"),
            ("aether", "sheepuff.png"),
            ("dragon", "dragon_eyes.png")
        ]
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn every_texture_has_a_name_of_its_own_in_the_archive() {
    let names: Vec<String> = wanted()
        .map(|(kind, file)| format!("{kind}/{file}"))
        .collect();
    assert_eq!(names.len(), 29);
    let unique: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
    assert!(names.contains(&"cat/black.png".to_owned()));
    assert!(names.contains(&"cat/mr_chonks.png".to_owned()));
    assert!(names.contains(&"aether/Mob_FlyingCowBase.png".to_owned()));
    assert!(names.contains(&"dragon/dragon_eyes.png".to_owned()));
    assert!(names.contains(&"rabbit/caerbannog.png".to_owned()));
    assert!(names.contains(&"enderman/enderman_eyes.png".to_owned()));
    assert!(names.contains(&"herobrine/herobrine.png".to_owned()));
    assert!(names.contains(&"parrot/parrot_yellow_blue.png".to_owned()));
}

/// Installs the pair `scripts/build-pet-textures.py` wrote, as the client would after
/// downloading it: `OXIDE_PET_BUNDLE` is the folder with `pets.zip` and `pets.json` in it.
#[test]
#[ignore = "needs OXIDE_PET_BUNDLE: a folder with a built pets.zip and pets.json"]
fn built_bundle_installs_every_texture() {
    let bundle = PathBuf::from(std::env::var_os("OXIDE_PET_BUNDLE").expect("OXIDE_PET_BUNDLE"));
    let folder = folder("built");
    let fetch = |file| {
        Ok(std::fs::read(bundle.join(match file {
            File::Manifest => "pets.json",
            File::Archive => "pets.zip",
        }))?)
    };
    sync(&folder, Some(&fetch)).unwrap();
    assert_eq!(missing(&folder), []);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Downloads the textures from the server into a folder of its own.
#[test]
#[ignore = "network: downloads the pets' textures from os-mc.net"]
fn textures_download_from_the_server() {
    let folder = folder("server");
    let agent = agent();
    let fetch = |file| match file {
        File::Manifest => get(&agent, JSON_URL, MAX_JSON),
        File::Archive => get(&agent, ZIP_URL, MAX_ZIP),
    };
    sync(&folder, Some(&fetch)).unwrap();
    assert_eq!(missing(&folder), []);
    std::fs::remove_dir_all(&folder).unwrap();
}
