use super::*;
#[test]
fn java_save_import() -> Result<()> {
    use crate::nbt::{self, Tag};
    let root = std::env::temp_dir().join(format!("oxide-import-test-{}", std::process::id()));
    let source = root.join("java");
    let saves = root.join("saves");
    crate::world_save::create(&source, "Java Beta", -173)?;
    let mut level = nbt::read_gzip(&std::fs::read(source.join("level.dat"))?)?;
    level.compound_mut("Data").unwrap().set(
        "Player",
        Tag::Compound(vec![
            (
                "Pos".into(),
                Tag::List(
                    6,
                    vec![Tag::Double(3.5), Tag::Double(65.62), Tag::Double(-8.5)],
                ),
            ),
            (
                "Rotation".into(),
                Tag::List(5, vec![Tag::Float(45.), Tag::Float(10.)]),
            ),
            ("Health".into(), Tag::Short(17)),
        ]),
    );
    std::fs::write(source.join("level.dat"), nbt::write_gzip(&level)?)?;
    {
        let mut save = crate::world_save::Save::open(&source)?;
        let mut chunk = crate::chunk::Chunk::new();
        std::sync::Arc::make_mut(&mut chunk).set_block(
            glam::IVec3::new(1, 64, 2),
            crate::block::DIAMOND_BLOCK,
            0,
        );
        save.save_chunk((-1, 2), &chunk, &Tag::Compound(vec![]), &[], 0)?;
    }
    let original = std::fs::read(source.join("level.dat"))?;
    let lock = std::fs::read(source.join("session.lock"))?;
    let region = crate::region_file::path(&source, (-1, 2));
    std::fs::create_dir_all(source.join("DIM-1/region"))?;
    std::fs::copy(
        &region,
        source
            .join("DIM-1/region")
            .join(region.file_name().unwrap()),
    )?;
    let imported = import_world(&saves, &source)?;
    assert_eq!(imported.name, "Java Beta");
    assert_eq!(imported.seed, "-173");
    assert_eq!(std::fs::read(source.join("level.dat"))?, original);
    assert_eq!(std::fs::read(source.join("session.lock"))?, lock);
    assert!(!level_dir(&imported).join("session.lock").exists());
    assert_eq!(
        std::fs::read(
            level_dir(&imported)
                .join("DIM-1/region")
                .join(region.file_name().unwrap())
        )?,
        std::fs::read(&region)?
    );
    let mut save = crate::world_save::Save::open(&level_dir(&imported))?;
    assert_eq!(save.seed(), -173);
    assert_eq!(save.load_player()?.unwrap().health, 17);
    assert!(save.load_chunk((-1, 2))?.is_some());
    drop(save);
    assert_eq!(std::fs::read(source.join("session.lock"))?, lock);
    let second = import_world(&saves, &source)?;
    assert_ne!(second.path, imported.path);
    std::fs::write(imported.path.join(".oxide-importing"), [])?;
    assert_eq!(list(&saves)?.len(), 1);
    std::fs::remove_file(imported.path.join(".oxide-importing"))?;
    let direct = saves.join("Direct Java");
    std::fs::create_dir_all(&direct)?;
    std::fs::write(direct.join("level.dat_old"), &original)?;
    let worlds = list(&saves)?;
    assert_eq!(worlds.len(), 3);
    let world = worlds.iter().find(|w| w.path == direct).unwrap();
    assert_eq!(level_dir(world), direct);
    rename(&saves, world, "Renamed Java")?;
    assert_eq!(
        list(&saves)?
            .iter()
            .find(|w| w.path == direct)
            .unwrap()
            .name,
        "Renamed Java"
    );
    delete(&saves, world)?;
    level
        .compound_mut("Data")
        .unwrap()
        .set("version", Tag::Int(19133));
    std::fs::write(source.join("level.dat"), nbt::write_gzip(&level)?)?;
    assert!(import_world(&saves, &source).is_err());
    assert_eq!(list(&saves)?.len(), 2);
    assert!(import_world(&source.join("nested"), &source).is_err());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn deletion_is_confined() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-worlds-{}", std::process::id()));
    let world = create(&root, "../World : one", "-173")?;
    assert_eq!(list(&root)?.len(), 1);
    assert_eq!(list(&root)?[0].name, "../World : one");
    let other = root.join("outside");
    std::fs::create_dir_all(&other)?;
    let forged = World {
        path: root.clone(),
        name: "bad".into(),
        seed: String::new(),
    };
    assert!(delete(&root, &forged).is_err());
    delete(&root, &world)?;
    assert!(list(&root)?.is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn hydra_worlds_load() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-hydra-worlds-{}", std::process::id()));
    let folder = root.join("Old");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join("hydra-world.json"),
        r#"{"name":"Old world","seed":"7"}"#,
    )?;
    let worlds = list(&root)?;
    assert_eq!((worlds.len(), worlds[0].seed.as_str()), (1, "7"));
    rename(&root, &worlds[0], "Renamed")?;
    assert_eq!(list(&root)?[0].name, "Renamed");
    assert!(!folder.join("oxide-world.json").exists());
    std::fs::write(folder.join(".hydra-importing"), [])?;
    assert!(list(&root)?.is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn rules_are_kept_and_never_hide_a_world() -> Result<()> {
    use crate::rules::{RuleSet, Rules, store};
    let root = std::env::temp_dir().join(format!("oxide-rules-worlds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // A world made plain has no rules file, and plays as Beta 1.7.3.
    let plain = create(&root, "Plain", "1")?;
    assert!(!store::world_file(&plain.path).exists());
    assert_eq!(rules(&plain)?, Rules::default());
    assert!(!store::world_file(&plain.path).exists());
    // One made with rules has them from before it is first opened.
    let mut set = RuleSet::of("a1.2.6");
    set.overrides.insert("terrain.sea_level".into(), 70.into());
    set.overrides
        .insert("mechanics.later".into(), "kept".into());
    let ruled = create_with_rules(&root, "Ruled", "173", &set)?;
    assert!(ruled.path.join("oxide-world.json").is_file());
    // With the values its land is made by, from this first writing on.
    let set = crate::rules::pinned(&set)?;
    assert!(set.worldgen.is_some());
    assert_eq!(store::load(&ruled.path)?, Some(set.clone()));
    assert_eq!(rules(&ruled)?.worldgen.sea_level, 70);
    assert!(!level_dir(&ruled).exists(), "nothing has opened it");
    // Rules that come to nothing make no world.
    let mut bad = RuleSet::of("b1.7.3");
    bad.overrides
        .insert("terrain.sea_level".into(), "high".into());
    assert!(create_with_rules(&root, "Bad", "", &bad).is_err());
    assert_eq!(list(&root)?.len(), 2);
    assert!(!root.join("Bad").exists());
    // A rename keeps the rules, and whatever else the world's file held.
    std::fs::write(
        ruled.path.join("oxide-world.json"),
        r#"{"name":"Ruled","seed":"173","later":{"kept":true}}"#,
    )?;
    rename(&root, &ruled, "Renamed")?;
    let listed = list(&root)?;
    let renamed = listed.iter().find(|world| world.name == "Renamed").unwrap();
    assert_eq!((renamed.seed.as_str(), &renamed.path), ("173", &ruled.path));
    let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        ruled.path.join("oxide-world.json"),
    )?)?;
    assert_eq!(meta["later"]["kept"], true);
    assert_eq!(store::load(&ruled.path)?, Some(set));
    // A rules file that can't be read: the world is listed, renamed and deleted as ever,
    // and only opening it says what is wrong.
    std::fs::write(store::world_file(&ruled.path), "{ not rules")?;
    assert_eq!(list(&root)?.len(), 2);
    rename(&root, renamed, "Still here")?;
    assert!(list(&root)?.iter().any(|world| world.name == "Still here"));
    assert!(format!("{:#}", rules(&ruled).unwrap_err()).contains("oxide-rules.json"));
    assert_eq!(rules(&plain)?, Rules::default());
    // A Java level dropped in bare keeps its rules beside its level.dat.
    let bare = root.join("Bare");
    crate::world_save::create(&bare, "Bare", 7)?;
    let world = list(&root)?
        .into_iter()
        .find(|world| world.name == "Bare")
        .unwrap();
    assert_eq!(
        (level_dir(&world), rules(&world)?),
        (bare.clone(), Rules::default())
    );
    store::save(&world.path, &RuleSet::of("a1.2.6"))?;
    assert!(bare.join("oxide-rules.json").is_file());
    assert!(!rules(&world)?.mechanics.beds);
    assert_eq!(list(&root)?.len(), 3);
    delete(&root, &world)?;
    assert!(!bare.exists());
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn file_names_are_folder_names_before_they_are_taken() {
    let root = std::env::temp_dir().join(format!("oxide-file-names-{}", std::process::id()));
    assert_eq!(file_name(" a/b: c? "), "a_b_ c_");
    assert_eq!(file_name(".."), "World");
    assert_eq!(folder_name(&root, " a/b: c? "), "a_b_ c_");
    std::fs::create_dir_all(root.join("World")).unwrap();
    assert_eq!(
        (file_name("World"), folder_name(&root, "World").as_str()),
        ("World".into(), "World-")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_imported_world_brings_its_rules() -> Result<()> {
    use crate::rules::{RuleSet, Rules, store};
    let root = std::env::temp_dir().join(format!("oxide-import-rules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let saves = root.join("saves");
    // A level dropped bare, with its rules beside its level.dat.
    let bare = root.join("Bare");
    crate::world_save::create(&bare, "Bare", 7)?;
    let mut set = RuleSet::of("1.0");
    set.overrides.insert("terrain.sea_level".into(), 70.into());
    store::save(&bare, &set)?;
    let kept = store::load(&bare)?;
    let imported = import_world(&saves, &bare)?;
    assert_eq!(store::load(&imported.path)?, kept);
    // The land's values are the file's own now: what Oxide lacks of them is no longer noted.
    let (got, made) = (rules(&imported)?, Rules::resolve(&set)?);
    assert_eq!((&got.worldgen, &got.mechanics, &got.mobs), (&made.worldgen, &made.mechanics, &made.mobs));
    assert_eq!(got.worldgen.sea_level, 70);
    assert!(!level_dir(&imported).join(store::WORLD_FILE).exists());
    assert!(level_dir(&imported).join("level.dat").is_file());
    // The level of one of Oxide's own worlds: its rules are in the folder above.
    let ruled = create_with_rules(&root.join("own"), "Ruled", "173", &set)?;
    crate::world_save::create(&level_dir(&ruled), "Ruled", 173)?;
    let again = import_world(&saves, &level_dir(&ruled))?;
    assert_eq!(store::load(&again.path)?, kept);
    // A level with none plays as Beta 1.7.3, as ever.
    let plain = root.join("Plain");
    crate::world_save::create(&plain, "Plain", 7)?;
    let plain = import_world(&saves, &plain)?;
    assert!(!store::world_file(&plain.path).exists());
    assert_eq!(rules(&plain)?, Rules::default());
    // Rules that can't be read stop the import, and leave nothing behind.
    std::fs::write(store::world_file(&bare), "{ not rules")?;
    let before = list(&saves)?.len();
    let error = format!("{:#}", import_world(&saves, &bare).unwrap_err());
    assert!(error.contains("oxide-rules.json"), "{error}");
    assert_eq!(list(&saves)?.len(), before);
    std::fs::remove_dir_all(root)?;
    Ok(())
}
