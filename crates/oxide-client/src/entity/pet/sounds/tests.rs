use super::*;

/// Every sound has its files under `sounds`, numbered from one, and a name the game plays
/// it by that begins as a pet's own sound does.
#[test]
fn every_sound_has_its_files_and_its_name() {
    let files: Vec<_> = files().collect();
    assert_eq!(files.len(), 3 + 5 + 14 + 7);
    assert_eq!(
        files[0],
        ("sounds/cat", "purr1.ogg", "mob/cat/purr1.ogg".to_owned())
    );
    assert!(files.contains(&(
        "sounds/enderman",
        "idle5.ogg",
        "mob/endermen/idle5.ogg".into()
    )));
    assert!(files.contains(&(
        "sounds/happy_ghast",
        "ambient14.ogg",
        "mob/happy_ghast/ambient14.ogg".into()
    )));
    // A ghastling's are filed as the happy ghast's are, whatever the assets call them.
    assert!(files.contains(&(
        "sounds/ghastling",
        "ambient7.ogg",
        "mob/ghastling/ghastling7.ogg".into()
    )));
    for (folder, file, _) in &files {
        assert!(
            folder.starts_with(FOLDER) && file.ends_with(".ogg"),
            "{folder}/{file}"
        );
    }
    // The name a sound is played by is its place under the folder, with dots.
    for name in [CAT_PURR, ENDERMAN_IDLE, HAPPY_GHAST, GHASTLING] {
        let place = name.strip_prefix(PREFIX).expect("a pet's own sound");
        let (folder, stem) = place.split_once('.').unwrap();
        let first = format!("{stem}1.ogg");
        assert!(
            files
                .iter()
                .any(|(of, file, _)| *of == format!("{FOLDER}/{folder}") && *file == first),
            "{name}"
        );
    }
    assert!(check(b"OggS\0\x02rest").is_ok());
    assert!(check(b"RIFF").is_err() && check(b"").is_err());
}

/// The sounds are read again when what is in the folder may have changed.
#[test]
fn a_change_is_counted() {
    let before = generation();
    changed();
    assert!(generation() > before);
}

/// A launcher's own assets, where `OXIDE_TEST_PET_JAR` names a Minecraft jar of its
/// (release 1.21.6 or later has every sound): the sounds are copied into
/// `OXIDE_TEST_PETS`' `sounds`, or a folder of the test's own.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "needs a launcher's assets: OXIDE_TEST_PET_JAR names a Minecraft jar of its"]
fn a_launchers_sounds_are_brought_in() -> anyhow::Result<()> {
    use anyhow::Context;
    let jar = PathBuf::from(std::env::var_os("OXIDE_TEST_PET_JAR").context("no jar")?);
    let pets = std::env::var_os("OXIDE_TEST_PETS").map_or_else(
        || std::env::temp_dir().join(format!("oxide-pet-real-sounds-{}", std::process::id())),
        PathBuf::from,
    );
    let copied = import_beside(&jar, &pets);
    println!("{copied} sounds copied to {}", pets.join(FOLDER).display());
    for (folder, file, _) in files() {
        let path = pets.join(folder).join(file);
        let bytes =
            std::fs::read(&path).with_context(|| format!("{} is not there", path.display()))?;
        check(&bytes).with_context(|| path.display().to_string())?;
    }
    assert_eq!(copied, files().count());
    Ok(())
}

/// The sounds are copied out of a launcher's assets: an index that names each file's
/// digest, and the files under their digests. What is no sound, or is not there, is left.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn sounds_come_out_of_a_launchers_assets() -> anyhow::Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-pet-sounds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let assets = root.join("launcher/assets");
    std::fs::create_dir_all(assets.join("indexes"))?;
    let object = |digest: &str, bytes: &[u8]| -> anyhow::Result<()> {
        let folder = assets.join("objects").join(&digest[..2]);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(digest), bytes)?;
        Ok(())
    };
    let purr = "a".repeat(40);
    let idle = format!("b{}", "1".repeat(39));
    let wrong = format!("c{}", "2".repeat(39));
    let absent = format!("d{}", "3".repeat(39));
    object(&purr, b"OggS purr")?;
    object(&idle, b"OggS idle")?;
    object(&wrong, b"not a sound")?;
    // A release's index, and an older one in the form sounds were filed in before 1.7.
    std::fs::write(
        assets.join("indexes/29.json"),
        format!(
            r#"{{"objects": {{
                "minecraft/sounds/mob/cat/purr1.ogg": {{"hash": "{purr}", "size": 9}},
                "minecraft/sounds/mob/cat/purr2.ogg": {{"hash": "{wrong}", "size": 11}},
                "minecraft/sounds/mob/cat/purr3.ogg": {{"hash": "{absent}", "size": 1}},
                "minecraft/sounds/mob/happy_ghast/ambient1.ogg": {{"hash": "../../../x"}}
            }}}}"#
        ),
    )?;
    std::fs::write(
        assets.join("indexes/legacy.json"),
        format!(r#"{{"objects": {{"sounds/mob/endermen/idle2.ogg": {{"hash": "{idle}"}}}}}}"#),
    )?;
    std::fs::write(assets.join("indexes/notes.txt"), "not an index")?;
    std::fs::write(assets.join("indexes/broken.json"), "{")?;
    let pets = root.join("pets");
    // The assets are found beside a jar in the launcher's libraries or versions.
    let jar = root.join("launcher/libraries/com/mojang/minecraft/1.21.11/client.jar");
    assert_eq!(import_beside(&jar, &pets), 2);
    assert_eq!(
        std::fs::read(pets.join("sounds/cat/purr1.ogg"))?,
        b"OggS purr"
    );
    assert_eq!(
        std::fs::read(pets.join("sounds/enderman/idle2.ogg"))?,
        b"OggS idle"
    );
    assert!(!pets.join("sounds/cat/purr2.ogg").exists());
    assert!(!pets.join("sounds/cat/purr3.ogg").exists());
    assert!(!pets.join("sounds/happy_ghast").exists());
    // A jar with no launcher about it has none.
    assert_eq!(import_beside(&root.join("elsewhere/client.jar"), &pets), 0);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
