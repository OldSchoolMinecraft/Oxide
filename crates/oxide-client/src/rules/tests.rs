use super::{catalog::Span, store, *};
use crate::protocol::Version;
use serde_json::json;

fn overridden(base: &str, overrides: &[(&str, Value)]) -> RuleSet {
    let mut set = RuleSet::of(base);
    for (key, value) in overrides {
        set.overrides.insert((*key).into(), value.clone());
    }
    set
}

/// A value of `entry`'s kind that Oxide can do and that is not `now`, under which the
/// default's other values still resolve (a pack's least is not over its most).
fn another(entry: &Entry, now: &Value) -> Option<Value> {
    let others = match &entry.kind {
        Kind::Bool => vec![json!(!now.as_bool()?)],
        Kind::Choice(names) => names.iter().map(|name| json!(name)).collect(),
        Kind::Int { step, .. } => {
            let now = now.as_i64()?;
            vec![json!(now + step), json!(now - step)]
        }
        Kind::Float { min, max, .. } => vec![json!(max), json!(min)],
        Kind::Biomes => vec![json!(["plains"]), json!("default")],
    };
    others.into_iter().find(|other| {
        let set = overridden(preset::DEFAULT, &[(&entry.key, other.clone())]);
        other != now && entry.can_be(other) && Rules::resolve(&set).is_ok()
    })
}

#[test]
fn catalog_is_whole() {
    let catalog = catalog();
    assert_eq!(catalog.entries().len(), 210);
    for entry in catalog.entries() {
        let key = &entry.key;
        assert!(
            key.starts_with(&format!("{}.", entry.category.id())),
            "{key}"
        );
        assert_eq!(entry.frozen, entry.category.worldgen(), "{key}");
        assert!(!entry.label.is_empty() && !entry.hint.is_empty(), "{key}");
        // Every version an option is dated by is in the timeline.
        for id in [&entry.span.since, &entry.span.until].into_iter().flatten() {
            assert!(preset::position(id).is_some(), "{key}: {id}");
        }
        if let Kind::Choice(names) = &entry.kind {
            for name in names {
                let value = json!(name);
                entry.check(&value).unwrap();
                // A choice Oxide can do has its name in the typed enum: it resolves.
                if entry.can_be(&value) {
                    let set = overridden(preset::DEFAULT, &[(key, value)]);
                    assert!(
                        Rules::resolve(&set).unwrap().notes().is_empty(),
                        "{key} {name}"
                    );
                }
            }
        }
        // What Oxide can't do has something to fall back to.
        if !entry.implemented {
            assert_eq!(entry.kind, Kind::Bool, "{key}");
        }
        assert!(entry.fallback().is_some() || entry.implemented, "{key}");
    }
    for biome in &catalog.biomes {
        assert_eq!(biome_named(biome).map(biome_id), Some(biome.as_str()));
    }
    assert_eq!(catalog.of(Category::Mechanics).count(), 23);
    // The options the brief names as outside Oxide.
    for key in [
        "mechanics.attack_cooldown",
        "ores.emerald.enabled",
    ] {
        let entry = catalog.get(key).unwrap();
        assert!(!entry.implemented && !entry.can_be(&json!(true)) && entry.can_be(&json!(false)));
    }
    // Both kinds of land, the four structures and the animals of new chunks are Oxide's.
    let generator = catalog.get("terrain.generator").unwrap();
    assert!(generator.can_be(&json!("climate")) && generator.can_be(&json!("layered")));
    for key in [
        "structures.villages",
        "structures.strongholds",
        "structures.mineshafts",
        "structures.nether_fortresses",
        "mobs.spawn_with_chunks",
    ] {
        let entry = catalog.get(key).unwrap();
        assert!(entry.implemented && entry.can_be(&json!(true)), "{key}");
    }
}

#[test]
fn every_preset_has_every_option() {
    let ids: Vec<&str> = preset::presets().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["a1.2.6", "b1.7.3", "b1.8.1", "1.0"]);
    for preset in preset::presets() {
        let id = &preset.id;
        for entry in catalog().entries() {
            let value = preset.values.get(&entry.key);
            let value = value.unwrap_or_else(|| panic!("{id} has no {}", entry.key));
            entry.check(value).unwrap_or_else(|e| panic!("{id}: {e}"));
            // A version's own values are ones it could have had.
            assert!(entry.available(value, id), "{id}: {} = {value}", entry.key);
        }
        for key in preset.values.keys() {
            assert!(catalog().get(key).is_some(), "{id}: {key} is no option");
        }
        let version = &preset::timeline()[preset::position(id).unwrap()];
        assert!(
            version.preset && version.approximate == preset.approximate,
            "{id}"
        );
        assert_eq!(RuleSet::of(id).name, preset.name);
        Rules::resolve(&RuleSet::of(id)).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    // No source of these two was at hand.
    let approximate = |id| preset::find(id).unwrap().approximate;
    assert!(approximate("a1.2.6") && approximate("b1.8.1"));
    assert!(!approximate("b1.7.3") && !approximate("1.0"));
    assert!(preset::find("b1.2").is_none() && preset::position("b1.2").is_some());
}

#[test]
fn options_are_available_from_their_version_on() {
    let entry = |key| catalog().get(key).unwrap();
    let on = json!(true);
    let hunger = entry("mechanics.hunger");
    assert!(!hunger.available(&on, "a1.2.6") && !hunger.available(&on, "b1.7.3"));
    assert!(hunger.available(&on, "b1.8.1") && hunger.available(&on, "1.0"));
    assert!(!hunger.exists_in("b1.7.3") && hunger.exists_in("1.0"));
    // Off is in every version, and nothing is in a version there is not.
    assert!(hunger.available(&json!(false), "a1.2.6"));
    assert!(!hunger.available(&on, "1.9") && !hunger.available(&json!(false), "1.9"));
    let lapis = entry("ores.lapis.enabled");
    assert!(!lapis.available(&on, "a1.2.6") && !lapis.available(&on, "b1.1_02"));
    assert!(lapis.available(&on, "b1.2") && lapis.available(&on, "b1.7.3"));
    // `until` ends it: Beta 1.8 had no beaches.
    let beaches = entry("terrain.beaches");
    assert!(beaches.available(&on, "a1.2.6") && beaches.available(&on, "b1.7.3"));
    assert!(!beaches.available(&on, "b1.8.1") && !beaches.available(&on, "1.0"));
    // A choice's names have versions of their own.
    let eating = entry("mechanics.eating");
    assert!(eating.available(&json!("instant"), "1.0") && eating.exists_in("a1.2.6"));
    assert!(!eating.available(&json!("timed"), "b1.7.3"));
    assert!(eating.available(&json!("timed"), "b1.8.1"));
    let movement = entry("mechanics.movement");
    assert!(movement.available(&json!("alpha"), "a1.2.6"));
    assert!(!movement.available(&json!("alpha"), "b1.7.3"));
    assert!(!movement.available(&json!("beta"), "a1.2.6"));
    // A number is where its option is.
    assert!(entry("terrain.sea_level").available(&json!(63), "a1.2.6"));
    let nether = entry("structures.nether_fortresses");
    assert!(!nether.available(&on, "b1.8.1") && nether.available(&on, "1.0"));
    let span = Span {
        since: Some("b1.3".into()),
        until: Some("b1.5".into()),
    };
    let held: Vec<bool> = ["b1.2", "b1.3", "b1.4", "b1.5", "b1.6"]
        .iter()
        .map(|id| span.holds(id))
        .collect();
    assert_eq!(held, [false, true, true, true, false]);
}

#[test]
fn the_default_is_beta_173_as_its_file_has_it() {
    let resolved = Rules::resolve(&RuleSet::default()).unwrap();
    assert_eq!(resolved, Rules::default());
    assert_eq!(resolved.mechanics, Mechanics::default());
    assert_eq!(*resolved.worldgen, WorldGen::default());
    assert_eq!(resolved.mobs, Mobs::default());
    assert!(resolved.notes().is_empty());
    assert_eq!(RuleSet::default().base, "b1.7.3");
    // The default's land is told by its pointer, wherever the rules came from.
    assert!(Arc::ptr_eq(&resolved.worldgen, &WorldGen::shared()));
    assert!(Arc::ptr_eq(
        &Rules::default().worldgen,
        &Rules::shared().worldgen
    ));
    assert!(resolved.worldgen.is_default());
    // The numbers the game has in its code today.
    let (land, mobs) = (&resolved.worldgen, &resolved.mobs);
    assert_eq!(
        (land.sea_level, land.cave_frequency, land.dungeon_attempts),
        (64, 40, 8)
    );
    assert_eq!((land.water_lake_rarity, land.lava_lake_rarity), (4, 8));
    assert_eq!((land.water_springs, land.lava_springs), (50, 20));
    assert_eq!(
        (land.iron.attempts, land.iron.size, land.iron.max_height),
        (20, 8, 64)
    );
    assert_eq!(
        (land.lapis.attempts, land.lapis.size, land.lapis.max_height),
        (1, 6, 16)
    );
    assert_eq!(
        (mobs.sheep.weight, mobs.cow.weight, mobs.wolf.weight),
        (12, 8, 2)
    );
    assert!(mobs.wolf.biomes.allow(Biome::Taiga) && !mobs.wolf.biomes.allow(Biome::Plains));
    assert!(mobs.pig.biomes.allow(Biome::Desert));
    assert_eq!(
        (mobs.cap_monster, mobs.cap_creature, mobs.cap_water),
        (70, 15, 5)
    );
}

#[test]
fn a_rule_set_is_written_back_with_what_it_did_not_know() {
    let text = r#"{
        "format": 1,
        "name": "Mine",
        "base": "b1.8.1",
        "terrain": "b1.7.3",
        "made_with": {"oxide": "9.9"},
        "overrides": {"mechanics.hunger": false, "mechanics.flying_pigs": {"speed": 3}}
    }"#;
    let set = RuleSet::parse(text).unwrap();
    assert_eq!((set.name.as_str(), set.base.as_str()), ("Mine", "b1.8.1"));
    assert_eq!(
        (set.terrain.as_deref(), set.terrain()),
        (Some("b1.7.3"), "b1.7.3")
    );
    let written = set.to_text();
    assert_eq!(RuleSet::parse(&written).unwrap(), set);
    let json: Value = serde_json::from_str(&written).unwrap();
    assert_eq!(
        json["overrides"]["mechanics.flying_pigs"],
        json!({"speed": 3})
    );
    assert_eq!(json["made_with"], json!({"oxide": "9.9"}));
    assert_eq!(
        (&json["format"], &json["terrain"]),
        (&json!(1), &json!("b1.7.3"))
    );
    // The key of a newer build does nothing, and says so.
    let rules = Rules::resolve(&set).unwrap();
    assert!(!rules.mechanics.hunger && rules.mechanics.sprinting);
    assert!(
        rules
            .notes()
            .iter()
            .any(|n| n.key == "mechanics.flying_pigs")
    );
    // With no terrain version, none is written, and the base is the land's.
    let plain = RuleSet::parse(r#"{"base": "1.0"}"#).unwrap();
    assert_eq!(
        (plain.terrain(), plain.to_json().get("terrain")),
        ("1.0", None)
    );
    assert_eq!(RuleSet::parse(&plain.to_text()).unwrap(), plain);
    for (bad, about) in [
        ("[]", "Not a set of rules"),
        ("{", "Not JSON"),
        (r#"{"name": "x"}"#, "No base version"),
        (r#"{"base": 3}"#, "base must be text"),
        (r#"{"base": "1.0", "overrides": []}"#, "overrides must be"),
        (r#"{"base": "1.0", "format": 2}"#, "newer version"),
        (r#"{"base": "1.0", "format": "one"}"#, "format must be"),
    ] {
        let error = format!("{:#}", RuleSet::parse(bad).unwrap_err());
        assert!(error.contains(about), "{bad}: {error}");
    }
}

#[test]
fn overrides_are_over_the_terrain_version_over_the_base() {
    // Beta 1.7.3 played on Alpha's land: no lapis in it, and the squid Beta has.
    let mut set = RuleSet::of("b1.7.3");
    set.terrain = Some("a1.2.6".into());
    let rules = Rules::resolve(&set).unwrap();
    assert!(!rules.worldgen.lapis.enabled && !rules.worldgen.sandstone);
    assert!(!rules.worldgen.tall_grass && !rules.worldgen.birch);
    assert!(rules.mechanics.beds && rules.mechanics.weather);
    assert_eq!(rules.mechanics.movement, Style::Beta);
    assert!(rules.mobs.squid.enabled && rules.mobs.wolf.enabled);
    // An override is over both.
    set.overrides
        .insert("ores.lapis.enabled".into(), json!(true));
    set.overrides.insert("mechanics.beds".into(), json!(false));
    let rules = Rules::resolve(&set).unwrap();
    assert!(rules.worldgen.lapis.enabled && !rules.worldgen.sandstone && !rules.mechanics.beds);
    // The other way about: Alpha played on Beta's land.
    let mut set = RuleSet::of("a1.2.6");
    let alpha = Rules::resolve(&set).unwrap();
    assert!(!alpha.worldgen.lapis.enabled && !alpha.mechanics.beds && !alpha.mobs.squid.enabled);
    assert_eq!(
        (
            alpha.mechanics.movement,
            alpha.mechanics.mining,
            alpha.mechanics.crafting
        ),
        (Style::Alpha, Style::Alpha, Style::Alpha)
    );
    set.terrain = Some("b1.7.3".into());
    let mixed = Rules::resolve(&set).unwrap();
    assert!(mixed.worldgen.is_default());
    assert_eq!(
        (&mixed.mechanics, &mixed.mobs),
        (&alpha.mechanics, &alpha.mobs)
    );
    // The versions after Beta 1.7.3, as far as Oxide goes.
    let release = Rules::resolve(&RuleSet::of("1.0")).unwrap();
    assert!(release.mechanics.hunger && release.mechanics.sprinting);
    assert_eq!(release.mechanics.eating, Eating::Timed);
    assert_eq!(release.mechanics.bow, Bow::Charged);
    assert_eq!(release.mechanics.sword_damage, SwordDamage::Modern);
    assert_eq!(release.mechanics.regeneration, Regeneration::Hunger);
    assert_eq!(release.mechanics.critical_hits, CriticalHits::Modern);
    assert_eq!(
        (release.worldgen.sea_level, release.worldgen.ravines),
        (63, true)
    );
    assert_eq!(
        (release.worldgen.clay.attempts, release.worldgen.clay.size),
        (1, 4)
    );
    assert_eq!(
        (release.mobs.ghast.weight, release.mobs.zombie_pigman.weight),
        (50, 100)
    );
    assert_eq!(
        (release.mobs.wolf.weight, release.mobs.animal_spawn_interval),
        (5, 400)
    );
    assert!(release.mobs.animals_persist && !release.mobs.pig.biomes.allow(Biome::Desert));
}

#[test]
fn what_oxide_has_not_falls_back_and_is_noted() {
    // Beta 1.8.1 and Release 1.0 ask for nothing that Oxide lacks.
    for id in ["b1.8.1", "1.0"] {
        let rules = Rules::resolve(&RuleSet::of(id)).unwrap();
        assert_eq!(rules.notes(), [], "{id}");
        let land = &rules.worldgen;
        let family = match id {
            "1.0" => TerrainKind::Layered,
            _ => TerrainKind::Adventure,
        };
        assert_eq!(land.generator, family, "{id}");
        assert!(land.villages && land.strongholds && land.mineshafts, "{id}");
        assert!(land.own_blocks && land.vines, "{id}");
        assert!(rules.mechanics.experience && rules.mobs.late.enderman, "{id}");
        assert!(rules.mobs.spawn_with_chunks && rules.late().is_some(), "{id}");
        let release = id == "1.0";
        assert_eq!(
            (land.nether_fortresses, land.end, land.lily_pads),
            (release, release, release)
        );
        assert_eq!(rules.mobs.late.ender_dragon, release);
    }
    // Asked for by hand, it is the same.
    let set = overridden("b1.7.3", &[("mechanics.attack_cooldown", json!(true))]);
    let rules = Rules::resolve(&set).unwrap();
    assert_eq!(rules.notes().len(), 1);
    assert_eq!(rules.mechanics, Mechanics::default());
    // An option that was not in the base version can still be turned on.
    let set = overridden("a1.2.6", &[("mechanics.hunger", json!(true))]);
    let rules = Rules::resolve(&set).unwrap();
    assert!(rules.mechanics.hunger && rules.notes().is_empty());
}

#[test]
fn a_value_of_the_wrong_kind_is_an_error_naming_its_key() {
    for (key, value) in [
        ("terrain.sea_level", json!("high")),
        ("terrain.sea_level", json!(300)),
        ("terrain.sea_level", json!(0)),
        ("terrain.sea_level", json!(63.5)),
        ("terrain.caves", json!(1)),
        ("mechanics.eating", json!("slow")),
        ("mechanics.eating", json!(true)),
        ("mobs.wolf.biomes", json!(["forest", "moon"])),
        ("mobs.wolf.biomes", json!("everywhere")),
        ("mobs.pig.group_min", json!(9)),
        ("ores.iron.size", json!(null)),
    ] {
        let error = Rules::resolve(&overridden("b1.7.3", &[(key, value.clone())]));
        let error = format!("{:#}", error.unwrap_err());
        assert!(error.contains(key), "{key} = {value}: {error}");
    }
    let error = format!("{:#}", Rules::resolve(&RuleSet::of("b1.9")).unwrap_err());
    assert!(error.contains("b1.9"), "{error}");
    // A version that only dates options is the base of nothing.
    assert!(Rules::resolve(&RuleSet::of("b1.2")).is_err());
    let mut set = RuleSet::default();
    set.terrain = Some("c0.30".into());
    assert!(format!("{:#}", Rules::resolve(&set).unwrap_err()).contains("c0.30"));
}

#[test]
fn the_fingerprint_follows_every_option_of_world_generation() {
    let default = WorldGen::default();
    // Fixed: the same rules are the same land in every run and every build. (Beta 1.7.3's
    // own is never fed to far land's stamp, so this number may change with the catalog.)
    assert_eq!(default.fingerprint(), WorldGen::shared().fingerprint());
    assert_eq!(
        default.fingerprint(),
        Rules::resolve(&RuleSet::default())
            .unwrap()
            .worldgen
            .fingerprint()
    );
    assert_eq!(default.fingerprint(), DEFAULT_FINGERPRINT);
    // `values` is every option of world generation that Oxide has, and nothing else.
    let mut listed: Vec<String> = default.values().into_iter().map(|(key, _)| key).collect();
    listed.sort();
    let mut wanted: Vec<String> = catalog()
        .entries()
        .iter()
        .filter(|entry| entry.category.worldgen() && entry.implemented)
        .map(|entry| entry.key.clone())
        .collect();
    wanted.sort();
    assert_eq!(listed, wanted);
    let resolved = resolve_values(&RuleSet::default()).unwrap().values;
    for (key, value) in default.values() {
        assert_eq!(resolved[&key], value, "{key}");
    }
    // Each one changes it, and none of the others do.
    let mut seen = vec![default.fingerprint()];
    for entry in catalog().entries() {
        let Some(other) = another(entry, &resolved[&entry.key]) else {
            // Nothing else Oxide can do: an option it has not, or a choice of one.
            let choice = matches!(entry.kind, Kind::Choice(_));
            assert!(!entry.implemented || choice, "{}", entry.key);
            continue;
        };
        let rules = Rules::resolve(&overridden("b1.7.3", &[(&entry.key, other.clone())]));
        let rules = rules.unwrap_or_else(|e| panic!("{} = {other}: {e}", entry.key));
        let print = rules.worldgen.fingerprint();
        if entry.category.worldgen() {
            assert!(!seen.contains(&print), "{} = {other}", entry.key);
            assert!(!rules.worldgen.is_default());
            seen.push(print);
        } else {
            assert_eq!(print, default.fingerprint(), "{}", entry.key);
            assert!(Arc::ptr_eq(&rules.worldgen, &WorldGen::shared()));
            assert!(
                rules != Rules::default(),
                "{} is read by nothing",
                entry.key
            );
        }
    }
    assert_ne!(
        Rules::resolve(&RuleSet::of("a1.2.6"))
            .unwrap()
            .worldgen
            .fingerprint(),
        default.fingerprint()
    );
}

/// `WorldGen::default().fingerprint()`.
const DEFAULT_FINGERPRINT: u64 = 6_691_708_567_068_294_915;

#[test]
fn a_server_has_beta_rules_with_alpha_ways_where_it_has_them() {
    assert_eq!(Rules::for_server(Version::Beta173), Rules::default());
    for version in [Version::Alpha126, Version::Beta11] {
        let rules = Rules::for_server(version);
        let mechanics = &rules.mechanics;
        assert_eq!(
            (mechanics.movement, mechanics.mining, mechanics.crafting),
            (Style::Alpha, Style::Alpha, Style::Alpha)
        );
        // Nothing else of Alpha's preset: the server decides the rest.
        let expected = Mechanics {
            movement: Style::Alpha,
            mining: Style::Alpha,
            crafting: Style::Alpha,
            ..Mechanics::default()
        };
        assert_eq!(*mechanics, expected);
        assert!(mechanics.beds && mechanics.weather);
        assert!(Arc::ptr_eq(&rules.worldgen, &WorldGen::shared()));
        assert_eq!(rules.mobs, Mobs::default());
        assert!(rules.notes().is_empty());
    }
}

#[test]
fn a_generator_carries_its_rules() {
    use crate::generation::Generator;
    assert!(Arc::ptr_eq(&Generator::new(173).rules, &WorldGen::shared()));
    assert!(Arc::ptr_eq(
        &Generator::nether(173).rules,
        &WorldGen::shared()
    ));
    let rules = Arc::new(WorldGen {
        sea_level: 70,
        ..WorldGen::default()
    });
    for dimension in [0, -1] {
        let generator = Generator::with(173, dimension, rules.clone()).unwrap();
        assert!(Arc::ptr_eq(&generator.rules, &rules));
        assert_eq!(generator.hell.is_some(), dimension == -1);
    }
    assert!(Generator::with(173, 99, rules.clone()).is_none());
    // Rules that are the default's make the default's land, shared or not, and others
    // their own.
    let same = Arc::new(WorldGen::default());
    let (ruled, plain) = (Generator::ruled(173, same), Generator::new(173));
    assert_eq!(ruled.chunk(3, -7).block, plain.chunk(3, -7).block);
    let raised = Generator::ruled(173, rules);
    assert_ne!(raised.chunk(3, -7).block, plain.chunk(3, -7).block);
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("oxide-rules-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_world_keeps_its_rules_in_its_folder() -> Result<()> {
    let folder = scratch("world");
    // No file: Beta 1.7.3, and reading writes none.
    assert_eq!(store::load(&folder)?, None);
    assert_eq!(store::rules(&folder)?, Rules::default());
    assert_eq!(std::fs::read_dir(&folder)?.count(), 0);
    let mut set = overridden("b1.8.1", &[("terrain.sea_level", json!(70))]);
    set.terrain = Some("b1.7.3".into());
    set.overrides
        .insert("mechanics.of_a_newer_build".into(), json!(7));
    store::save(&folder, &set)?;
    assert!(store::world_file(&folder).ends_with("oxide-rules.json"));
    // The file holds the set and, from this first writing on, the values of world generation.
    let set = pinned(&set)?;
    assert_eq!(store::load(&folder)?, Some(set.clone()));
    assert_eq!(set.unpinned().worldgen, None);
    let rules = store::rules(&folder)?;
    assert_eq!(rules, Rules::resolve(&set.unpinned())?);
    assert_eq!(
        (rules.worldgen.sea_level, rules.mechanics.hunger),
        (70, true)
    );
    // Only the file itself is left.
    let names: Vec<_> = std::fs::read_dir(&folder)?
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(names, ["oxide-rules.json"]);
    // Rules that resolve to nothing are not saved over ones that do.
    let bad = overridden("b1.7.3", &[("terrain.sea_level", json!("high"))]);
    assert!(store::save(&folder, &bad).is_err());
    assert_eq!(store::load(&folder)?, Some(set));
    // A file that can't be read is an error that names it, never the default.
    for text in [
        "{ not json",
        r#"{"base": "b1.7.3", "overrides": {"terrain.caves": 3}}"#,
        r#"{"base": "b9"}"#,
    ] {
        std::fs::write(store::world_file(&folder), text)?;
        let error = format!("{:#}", store::rules(&folder).unwrap_err());
        assert!(error.contains("oxide-rules.json"), "{error}");
    }
    let error = format!("{:#}", store::rules(&folder).unwrap_err());
    assert!(error.contains("b9"), "{error}");
    std::fs::remove_dir_all(folder)?;
    Ok(())
}

#[test]
fn presets_of_the_user_are_saved_listed_and_deleted() -> Result<()> {
    let root = scratch("presets").join("rulesets");
    // The folder is made when there is something to save.
    assert!(store::list_presets(&root)?.is_empty() && !root.exists());
    let mut hard = overridden("1.0", &[("mobs.cap.monster", json!(200))]);
    hard.name = "Hard: more".into();
    let path = store::save_preset(&root, &hard)?;
    assert_eq!(path, root.join("Hard_ more.json"));
    assert_eq!(path, store::preset_file(&root, &hard.name));
    assert_eq!(store::load_preset(&path)?, hard);
    let mut calm = RuleSet::of("a1.2.6");
    calm.name = "Calm".into();
    store::save_preset(&root, &calm)?;
    // Saved again under its name, it is replaced.
    hard.overrides.insert("mobs.cap.monster".into(), json!(300));
    assert_eq!(store::save_preset(&root, &hard)?, path);
    // A file that can't be used is listed with why, and a file that is no preset is not.
    std::fs::write(
        root.join("Broken.json"),
        r#"{"base": "b1.7.3", "overrides": {"terrain.caves": "no"}}"#,
    )?;
    std::fs::write(root.join("notes.txt"), "not a preset")?;
    let listed = store::list_presets(&root)?;
    let names: Vec<String> = listed.iter().map(|preset| preset.name()).collect();
    assert_eq!(names, ["Broken", "Calm", "Hard: more"]);
    assert!(
        listed[0]
            .rules
            .as_ref()
            .unwrap_err()
            .contains("terrain.caves")
    );
    assert_eq!(listed[1].rules.as_ref().unwrap(), &calm);
    assert_eq!(listed[2].rules.as_ref().unwrap(), &hard);
    // Names need not be saved, but a preset needs one.
    let mut nameless = RuleSet::default();
    nameless.name = " ".into();
    assert!(store::save_preset(&root, &nameless).is_err());
    assert!(store::save_preset(&root, &overridden("b0", &[])).is_err());
    // Only a preset of this folder is deleted.
    let outside = root.parent().unwrap().join("outside.json");
    std::fs::write(&outside, "{}")?;
    assert!(store::delete_preset(&root, &outside).is_err());
    assert!(store::delete_preset(&root, &root.join("notes.txt")).is_err());
    assert!(outside.exists());
    store::delete_preset(&root, &path)?;
    assert_eq!(store::list_presets(&root)?.len(), 2);
    assert!(store::presets_root().ends_with("rulesets"));
    std::fs::remove_dir_all(root.parent().unwrap())?;
    Ok(())
}

/// The values of world generation a world was made with are in its file from the first
/// writing on, and are what its land is made by from then on, whatever the set says later.
#[test]
fn a_world_s_land_is_fixed_by_its_file() -> Result<()> {
    let folder = scratch("pinned");
    let frozen: Vec<&Entry> = catalog().entries().iter().filter(|e| e.frozen).collect();
    assert!(frozen.len() > 60);
    for entry in catalog().entries() {
        assert_eq!(entry.frozen, entry.category.worldgen(), "{}", entry.key);
    }
    let mut set = overridden("1.0", &[("terrain.sea_level", json!(70))]);
    set.terrain = Some("b1.8.1".into());
    store::save(&folder, &set)?;
    let file: Value = serde_json::from_str(&std::fs::read_to_string(store::world_file(&folder))?)?;
    let pins = file["worldgen"].as_object().expect("the fixed values");
    let made = Rules::resolve(&set)?;
    // Every option fixed at a world's making, as it resolved: and no other.
    // With them, that the world knows the newer blocks, which is no option.
    assert_eq!(pins.len(), frozen.len() + 1);
    assert_eq!(pins[KNOWS_LATE], json!(true));
    let resolved = resolve_values(&set)?;
    for entry in &frozen {
        assert_eq!(pins.get(&entry.key), resolved.values.get(&entry.key), "{}", entry.key);
    }
    assert_eq!(pins["terrain.sea_level"], json!(70));
    // Beta 1.8.1 had no End.
    assert_eq!(pins["structures.end"], json!(false));
    assert_eq!((&file["base"], &file["terrain"]), (&json!("1.0"), &json!("b1.8.1")));
    assert_eq!(file["overrides"], json!({"terrain.sea_level": 70}));

    // What the set says of the land afterwards changes nothing of it; the rest still does.
    let mut later = store::load(&folder)?.unwrap();
    assert_eq!(later.unpinned(), set);
    later.base = "b1.7.3".into();
    later.terrain = Some("a1.2.6".into());
    later.overrides.insert("terrain.sea_level".into(), json!(40));
    later.overrides.insert("terrain.caves".into(), json!(false));
    later.overrides.insert("mechanics.hunger".into(), json!(true));
    let rules = Rules::resolve(&later)?;
    assert_eq!(rules.worldgen, made.worldgen);
    assert_eq!(rules.worldgen.fingerprint(), made.worldgen.fingerprint());
    assert_ne!(Rules::resolve(&later.unpinned())?.worldgen, made.worldgen);
    assert!(rules.mechanics.hunger && !rules.mechanics.sprinting);
    store::save(&folder, &later)?;
    assert_eq!(store::load(&folder)?, Some(later.clone()));
    assert_eq!(store::rules(&folder)?.worldgen, made.worldgen);
    assert_eq!(pinned(&later)?, later);

    // A file from before the values were kept resolves as it did, and gets them when saved.
    let old = r#"{"base": "b1.8.1", "overrides": {"ores.coal.size": 20}}"#;
    std::fs::write(store::world_file(&folder), old)?;
    let loaded = store::load(&folder)?.unwrap();
    assert_eq!(loaded.worldgen, None);
    let before = store::rules(&folder)?;
    assert_eq!(before, Rules::resolve(&overridden("b1.8.1", &[("ores.coal.size", json!(20))]))?);
    store::save(&folder, &loaded)?;
    let saved = store::load(&folder)?.unwrap();
    assert_eq!(saved.worldgen.as_ref().map(|pins| pins.len()), Some(frozen.len() + 1));
    assert_eq!(store::rules(&folder)?.worldgen, before.worldgen);

    // A fixed value this version of Oxide can't do is an error that says so: never other land.
    let mut text = file.clone();
    text["worldgen"]["ores.emerald.enabled"] = json!(true);
    std::fs::write(store::world_file(&folder), text.to_string())?;
    let error = format!("{:#}", store::rules(&folder).unwrap_err());
    assert!(error.contains("ores.emerald.enabled") && error.contains("can't do"), "{error}");
    assert!(error.contains("oxide-rules.json"), "{error}");
    // The same value in the overrides of a set is only noted.
    assert!(Rules::resolve(&overridden("b1.7.3", &[("ores.emerald.enabled", json!(true))])).is_ok());
    // So is one of the wrong kind, and a block that is no object.
    let mut text = file.clone();
    text["worldgen"]["terrain.sea_level"] = json!("high");
    std::fs::write(store::world_file(&folder), text.to_string())?;
    let error = format!("{:#}", store::rules(&folder).unwrap_err());
    assert!(error.contains("terrain.sea_level"), "{error}");
    let mut text = file.clone();
    text["worldgen"] = json!([1]);
    std::fs::write(store::world_file(&folder), text.to_string())?;
    assert!(store::rules(&folder).is_err());

    // An option added after the world was made is as Beta 1.7.3 has it (or as the catalog
    // says it was), not as the set's version has it; a value of a newer build's is kept.
    let mut text = file.clone();
    let pins = text["worldgen"].as_object_mut().unwrap();
    pins.remove("terrain.ravines");
    pins.insert("terrain.of_a_newer_build".into(), json!(3));
    std::fs::write(store::world_file(&folder), text.to_string())?;
    let rules = store::rules(&folder)?;
    assert!(made.worldgen.ravines && !rules.worldgen.ravines);
    let kept = store::load(&folder)?.unwrap();
    store::save(&folder, &kept)?;
    let pins = store::load(&folder)?.unwrap().worldgen.unwrap();
    assert_eq!(pins["terrain.ravines"], json!(false));
    assert_eq!(pins["terrain.of_a_newer_build"], json!(3));
    assert_eq!(pins.len(), frozen.len() + 2);

    // A preset is a start and what was changed from it: it holds no world's values.
    let root = folder.join("rulesets");
    let mut preset = pinned(&set)?;
    preset.name = "Mine".into();
    let path = store::save_preset(&root, &preset)?;
    assert!(!std::fs::read_to_string(&path)?.contains("worldgen"));
    assert_eq!(store::load_preset(&path)?, preset.unpinned());
    std::fs::write(&path, pinned(&preset)?.to_text())?;
    assert_eq!(store::load_preset(&path)?.worldgen, None);
    std::fs::remove_dir_all(folder)?;
    Ok(())
}

#[test]
fn presets_keep_to_files_of_their_own() -> Result<()> {
    let root = scratch("own").join("rulesets");
    // Two names that come to one file name: the later gets a file of its own, both are kept.
    let mut first = RuleSet::of("b1.7.3");
    first.name = "Hard: more".into();
    let mut second = RuleSet::of("1.0");
    second.name = "Hard? more".into();
    let a = store::save_preset(&root, &first)?;
    let b = store::save_preset(&root, &second)?;
    assert_ne!(a, b);
    assert_eq!(store::save_preset(&root, &second)?, b);
    assert_eq!(store::save_preset(&root, &first)?, a);
    assert_eq!(store::load_preset(&a)?, first);
    assert_eq!(store::load_preset(&b)?, second);
    assert_eq!(store::list_presets(&root)?.len(), 2);
    // The names Windows keeps for its devices are no file's.
    for name in ["CON", "nul", "Com1", "LPT9", "aux.old"] {
        let file = store::preset_file(&root, name);
        assert_eq!(file.file_name().unwrap().to_string_lossy(), format!("_{name}.json"));
    }
    for name in ["Console", "COM0", "COM10", "LPT", "Nulls"] {
        let file = store::preset_file(&root, name);
        assert_eq!(file.file_name().unwrap().to_string_lossy(), format!("{name}.json"));
    }
    std::fs::remove_dir_all(root.parent().unwrap())?;
    Ok(())
}

/// A world made before there were newer blocks keeps its land, and one that has had them
/// knows them whatever its rules say later.
#[test]
fn a_world_knows_newer_blocks_from_when_it_has_them() -> Result<()> {
    let folder = scratch("knows-late");
    assert!(Rules::default().late().is_none());
    assert!(Rules::resolve(&RuleSet::of("a1.2.6"))?.late().is_none());
    // A file as Oxide wrote it before: no word of the options that came since.
    let mut set = pinned(&RuleSet::of("1.0"))?;
    let pins = set.worldgen.as_mut().unwrap();
    for key in [KNOWS_LATE, "structures.own_blocks", "vegetation.vines", "vegetation.lily_pads"] {
        pins.remove(key);
    }
    for key in ["structures.end", "vegetation.big_mushrooms"] {
        pins.insert(key.into(), json!(false));
    }
    let land = Rules::resolve(&set)?.worldgen;
    assert!(!land.own_blocks && !land.vines && !land.end);
    // Turned back to Beta 1.7.3 after it had them.
    store::save(&folder, &set)?;
    let mut kept = store::load(&folder)?.unwrap();
    kept.base = "b1.7.3".into();
    let rules = Rules::resolve(&kept)?;
    assert_eq!(rules.late(), Some(crate::late::Groups::default()));
    assert_eq!(rules.worldgen, land);
    Ok(())
}
