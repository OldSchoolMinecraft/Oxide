use super::*;
#[test]
fn region_cache_bounds_open_files() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-region-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    create(&dir, "Region cache", 173)?;
    let mut save = Save::open(&dir)?;
    let mut chunk = Chunk::new();
    let pos = IVec3::new(2, 67, 3);
    Arc::make_mut(&mut chunk).set_block(pos, crate::block::PORTAL, 0);
    let extra = Tag::Compound(Vec::new());
    for i in 0..OPEN_REGION_LIMIT as i32 + 2 {
        save.save_chunk((i * 32, 0), &chunk, &extra, &[], 0)?;
        assert!(save.files.regions.len() <= OPEN_REGION_LIMIT);
    }
    assert!(!save.files.regions.contains_key(&(0, 0)));
    let loaded = save.load_chunk((0, 0))?.unwrap();
    assert_eq!(loaded.chunk.portals, [pos]);
    for i in 1..=ABSENT_REGION_LIMIT as i32 + 2 {
        assert!(save.load_chunk((0, i * 32))?.is_none());
        assert!(save.files.absent.len() <= ABSENT_REGION_LIMIT);
    }
    drop(save);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn worlds_round_trip() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    create(&dir, "Test", java_seed("Glacier"))?;
    let mut save = Save::open(&dir)?;
    assert_eq!(save.seed(), 1_772_835_215); // "Glacier".hashCode() from jshell.
    assert_eq!(java_seed("-173"), -173);
    // Long.parseLong takes no spaces, so the text is hashed; and zero means random.
    assert_eq!(java_seed(" 1"), 32 * 31 + 49);
    assert_ne!(java_seed("0"), java_seed("0").wrapping_sub(java_seed("0")));
    assert!(save.load_chunk((3, -4))?.is_none());

    let mut chunk = crate::generation::Generator::new(1).chunk(3, -4);
    Arc::make_mut(&mut chunk).set_block(IVec3::new(1, 64, 2), crate::block::SIGN, 4);
    Arc::make_mut(&mut chunk).set_block(IVec3::new(2, 64, 2), crate::block::SPAWNER, 0);
    let extra = Tag::Compound(vec![
        ("TerrainPopulated".into(), Tag::Byte(1)),
        (
            "Entities".into(),
            Tag::List(
                10,
                vec![Tag::Compound(vec![(
                    "id".into(),
                    Tag::String("Pig".into()),
                )])],
            ),
        ),
        (
            "TileEntities".into(),
            Tag::List(
                10,
                vec![
                    // A chest whose block was mined is dropped; the spawner stays.
                    Tag::Compound(vec![
                        ("id".into(), Tag::String("Chest".into())),
                        ("x".into(), Tag::Int(48)),
                        ("y".into(), Tag::Int(64)),
                        ("z".into(), Tag::Int(-62)),
                    ]),
                    Tag::Compound(vec![
                        ("id".into(), Tag::String("MobSpawner".into())),
                        ("x".into(), Tag::Int(50)),
                        ("y".into(), Tag::Int(64)),
                        ("z".into(), Tag::Int(-62)),
                    ]),
                ],
            ),
        ),
    ]);
    let sign = (
        IVec3::new(49, 64, -62),
        ["a".into(), "".into(), "c".into(), "".into()],
    );
    save.save_chunk((3, -4), &chunk, &extra, std::slice::from_ref(&sign), 99)?;
    let loaded = save.load_chunk((3, -4))?.unwrap();
    assert_eq!(loaded.chunk.block, chunk.block);
    assert_eq!(loaded.chunk.sky_light.inner, chunk.sky_light.inner);
    assert_eq!(loaded.chunk.spawners, [IVec3::new(2, 64, 2)]);
    assert_eq!(loaded.signs, [sign]);
    assert_eq!(loaded.extra.list("Entities").len(), 1);
    assert_eq!(loaded.extra.byte("TerrainPopulated"), 1);
    let ids: Vec<_> = loaded
        .extra
        .list("TileEntities")
        .iter()
        .map(|t| t.string("id").to_owned())
        .collect();
    assert_eq!(ids, ["MobSpawner", "Sign"]);

    let mut player = Save::new_player(DVec3::new(0.5, 64., -3.5));
    player.slots[36] = Some(ItemStack {
        id: 1,
        count: 64,
        damage: 0,
    });
    player.slots[5] = Some(ItemStack {
        id: 310,
        count: 1,
        damage: 7,
    });
    player.slots[20] = Some(ItemStack {
        id: 35,
        count: 3,
        damage: 14,
    });
    (player.fall_distance, player.air) = (7.5, 120);
    (player.motion, player.on_ground) = (DVec3::new(0.1, -0.9, 11.), true);
    save.save_player(&player)?;
    let weather = Weather::new(4321, true, 99, true);
    save.set_weather(&weather);
    save.save_level(1234)?;
    drop(save);
    let save = Save::open(&dir)?;
    assert_eq!(save.time(), 1234);
    assert_eq!(save.weather(), weather, "rain resumes at full strength");
    let back = save.load_player()?.unwrap();
    assert!((back.feet - player.feet).length() < 1e-9);
    assert_eq!(back.slots, player.slots);
    assert_eq!(
        (back.fall_distance, back.air, back.on_ground),
        (7.5, 120, true)
    );
    assert_eq!(
        back.motion,
        DVec3::new(0.1, -0.9, 0.),
        "a speed over 10 is dropped"
    );
    assert!(dir.join("level.dat_old").is_file());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn player_saved_at_eye_height() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-save-sp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    create(&dir, "SP", 1)?;
    let mut root = nbt::read_gzip(&std::fs::read(dir.join("level.dat"))?)?;
    root.compound_mut("Data").unwrap().set(
        "Player",
        Tag::Compound(vec![
            (
                "Pos".into(),
                Tag::List(
                    6,
                    vec![
                        Tag::Double(10.5),
                        Tag::Double(64. + f64::from(1.62_f32)),
                        Tag::Double(-2.5),
                    ],
                ),
            ),
            (
                "Rotation".into(),
                Tag::List(5, vec![Tag::Float(90.), Tag::Float(10.)]),
            ),
        ]),
    );
    std::fs::write(dir.join("level.dat"), nbt::write_gzip(&root)?)?;
    let mut save = Save::open(&dir)?;
    let player = save.load_player()?.unwrap();
    assert!((player.feet - DVec3::new(10.5, 64., -2.5)).length() < 1e-9);
    save.save_player(&player)?;
    save.save_level(0)?;
    assert!(!dir.join("players").exists());
    let root = nbt::read_gzip(&std::fs::read(dir.join("level.dat"))?)?;
    assert!(
        (root
            .compound("Data")
            .unwrap()
            .compound("Player")
            .unwrap()
            .doubles("Pos")[1]
            - 64.
            - f64::from(1.62_f32))
        .abs()
            < 1e-9
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Java -> Rust -> Java: `OXIDE_BETA_WORLD=<level dir>` is copied, every chunk is rewritten,
/// and the rewritten NBT must match Java's field for field (LastUpdate aside).
#[test]
#[ignore = "needs a Java-written Beta world in OXIDE_BETA_WORLD"]
fn java_world_chunks_round_trip() -> Result<()> {
    let (source, dir, keys) = java_world_copy("round-trip")?;
    let original = |save: &mut Save, key| -> Result<Option<Tag>> {
        let Some(bytes) = save.files.region(key)?.read(key)? else {
            return Ok(None);
        };
        Ok(nbt::read(&mut &bytes[..])?.compound("Level").cloned())
    };
    let mut save = Save::open(&dir)?;
    let mut before = BTreeMap::new();
    for &key in &keys {
        if let Some(level) = original(&mut save, key)? {
            let loaded = save.load_chunk(key)?.expect("Java chunk loads");
            save.save_chunk(key, &loaded.chunk, &loaded.extra, &loaded.signs, 0)?;
            before.insert(key, level);
        }
    }
    assert!(!before.is_empty(), "no chunks in {}", source.display());
    drop(save);
    let mut save = Save::open(&dir)?;
    for (&key, java) in &before {
        let ours = original(&mut save, key)?.unwrap();
        let Tag::Compound(fields) = java else {
            unreachable!()
        };
        for (name, tag) in fields {
            if name == "LastUpdate" {
                continue;
            }
            let mine = ours.get(name);
            // Sign tile entities are rewritten after the other tile entities.
            if name == "TileEntities" {
                let (java, ours) = (java.list(name), ours.list(name));
                assert_eq!(java.len(), ours.len(), "{name} of {key:?}");
                assert!(java.iter().all(|t| ours.contains(t)), "{name} of {key:?}");
            } else {
                assert_eq!(mine, Some(tag), "{name} of {key:?}");
            }
        }
    }
    println!("{} Java chunks round-tripped", before.len());
    drop(save);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn guests_have_files_of_their_own() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-guests-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    create(&dir, "Guests", 173)?;
    let mut save = Save::open(&dir)?;
    assert!(save.load_guest("ab12")?.is_none());
    let mut player = Save::new_player(DVec3::new(10.5, 70., -3.25));
    player.health = 13;
    player.dimension = -1;
    player.spawn_bed = Some(IVec3::new(4, 65, 9));
    player.slots[6] = Some(ItemStack {
        id: 311,
        count: 1,
        damage: 40,
    });
    save.save_guest("ab12", &player)?;
    player.health = 9;
    save.save_guest("ab12", &player)?;
    let read = save.load_guest("ab12")?.expect("saved");
    assert_eq!((read.health, read.dimension), (9, -1));
    assert!((read.feet - player.feet).length() < 1e-9);
    assert_eq!(
        (read.spawn_bed, read.slots),
        (player.spawn_bed, player.slots)
    );
    // Neither beside it nor in level.dat is anything left of it.
    let names: Vec<_> = std::fs::read_dir(dir.join("players"))?
        .map(|entry| Ok(entry?.file_name().into_string().unwrap_or_default()))
        .collect::<Result<_>>()?;
    assert_eq!(names, ["ab12.dat"]);
    assert!(save.load_player()?.is_none());
    for bad in ["", "..", "../level", "ab/12", "AG", "ab12.dat", "\u{e9}"] {
        assert!(save.load_guest(bad).is_err() && save.save_guest(bad, &player).is_err());
    }
    // A damaged file is an error, not a new player to write over it.
    std::fs::write(dir.join("players/cd.dat"), b"nothing")?;
    assert!(save.load_guest("cd").is_err());
    // The world opened elsewhere since: nothing is written over it.
    std::fs::write(dir.join("session.lock"), [0; 8])?;
    assert!(save.save_guest("ab12", &player).is_err());
    drop(save);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
