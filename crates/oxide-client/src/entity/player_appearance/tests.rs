use super::*;

#[test]
fn unchanged_roster_retries_full_queue_and_reuses_slots() {
    let mut app = Appearances::fixture(&[]);
    let (jobs, rx) = mpsc::sync_channel(1);
    app.jobs = jobs;
    let sync = |app: &mut Appearances| app.sync_roster(["Zulu", "alpha", "bad name"].into_iter());
    sync(&mut app);
    let first = rx.try_recv().unwrap();
    assert_eq!(first.username, "alpha");
    assert_eq!(app.pending.len(), 1);
    sync(&mut app);
    let second = rx.try_recv().unwrap();
    assert_eq!(second.username, "Zulu");
    assert!(app.pending.is_empty());
    sync(&mut app);
    assert!(rx.try_recv().is_err());
    assert_eq!(app.entries.len(), 2);
    // A case-only disguise replaces the old entry and stale results cannot match.
    app.sync_roster(["Zulu", "alpha", "Alpha"].into_iter());
    let replacement = rx.try_recv().unwrap();
    assert_eq!(replacement.username, "Alpha");
    assert_ne!(first.generation, replacement.generation);
    assert_eq!(first.generation >> 32, replacement.generation >> 32);
    assert_eq!(app.entries["zulu"].generation, second.generation);
    app.sync_roster(["Zulu"].into_iter());
    assert_eq!(app.entries.len(), 1);
    app.set_osm_disabled(true);
    app.sync_roster(["Zulu"].into_iter());
    let new = rx.try_recv().unwrap();
    assert!(new.osm_disabled);
    assert_ne!(new.generation, second.generation);
    app.sync_roster(std::iter::empty());
    assert!(app.entries.is_empty());
}

#[test]
fn full_roster_admits_the_next_player_when_a_slot_opens() {
    let mut app = Appearances::fixture(&[]);
    let (jobs, rx) = mpsc::sync_channel(MAX_PLAYERS);
    app.jobs = jobs;
    let names: Vec<_> = (0..=MAX_PLAYERS).map(|i| format!("Guest{i:03}")).collect();
    app.sync_roster(names.iter().map(String::as_str));
    assert_eq!(rx.try_iter().count(), MAX_PLAYERS);
    assert!(!app.entries.contains_key("guest064"));
    app.sync_roster(names.iter().skip(1).map(String::as_str));
    let next = rx.try_recv().unwrap();
    assert_eq!(next.username, "Guest064");
    assert_eq!(next.generation >> 32, 0);
    assert_eq!(app.entries.len(), MAX_PLAYERS);
}

fn png(pixels: &RgbaImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    pixels
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn hydra_skin_defaults_to_slim() -> Result<()> {
    let mut skin = RgbaImage::from_pixel(64, 64, image::Rgba([100, 80, 60, 255]));
    assert!(!image_with_model(&png(&skin), false)?.2);
    for (x, y) in [(54, 20), (46, 52)] {
        for u in x..x + 2 {
            for v in y..y + 12 {
                skin.put_pixel(u, v, image::Rgba([0; 4]));
            }
        }
    }
    let result = combine(
        Err(anyhow::anyhow!("no Mojang account")),
        HydraOverrides {
            skin: Some(image_with_model(&png(&skin), false)?),
            ..Default::default()
        },
        &RgbaImage::new(64, 32),
    )?;
    assert!(result.modern && result.slim);
    Ok(())
}
#[test]
fn cosmetic_mode_invalidates_overrides() {
    let mut appearances = Appearances::fixture(&[(
        "Player",
        Look {
            layer: 0,
            cape: true,
            modern: true,
            slim: false,
        },
    )]);
    appearances.next = 42;
    appearances.set_osm_disabled(false);
    assert!(appearances.look("Player").is_some());
    appearances.set_osm_disabled(true);
    assert!(appearances.look("Player").is_none());
    assert!(appearances.osm_disabled.load(Ordering::SeqCst));
    assert_eq!(appearances.next, 42);
    appearances.set_osm_disabled(false);
    assert!(!appearances.osm_disabled.load(Ordering::SeqCst));
}
#[test]
fn fallback_keeps_legacy_limbs() -> Result<()> {
    for (w, h) in [(64, 32), (64, 64), (128, 128), (256, 256)] {
        // Atlas pads mob/char.png to a square before passing it to Appearances.
        let fallback = RgbaImage::from_fn(w, h, |_, y| {
            image::Rgba(if y < w / 2 {
                [70, 120, 180, 255]
            } else {
                [0; 4]
            })
        });
        let value = combine(
            Err(anyhow::anyhow!("Mojang unavailable")),
            HydraOverrides::default(),
            &fallback,
        )?;
        assert!(
            !value.modern && !value.slim,
            "default {w}x{h} must reuse the legacy right-limb textures"
        );
        assert_eq!(value.skin.dimensions(), (64, 64));
        assert_eq!(value.skin.get_pixel(44, 24).0, [70, 120, 180, 255]);
        assert_eq!(value.skin.get_pixel(4, 24).0, [70, 120, 180, 255]);
        assert_eq!(
            value.skin.get_pixel(36, 56)[3],
            0,
            "padding is not a modern left arm"
        );
    }
    Ok(())
}
#[test]
fn hydra_components_override_independently() -> Result<()> {
    let fallback = RgbaImage::from_pixel(64, 32, image::Rgba([7, 8, 9, 255]));
    let mojang = || Download {
        skin: RgbaImage::from_pixel(64, 64, image::Rgba([1, 2, 3, 255])),
        cape: Some(RgbaImage::from_pixel(64, 64, image::Rgba([4, 5, 6, 255]))),
        modern: true,
        slim: true,
    };
    let original = combine(Ok(mojang()), HydraOverrides::default(), &fallback)?;
    assert!(original.modern && original.slim);
    assert_eq!(original.skin.get_pixel(0, 0)[0], 1);
    let identical = combine(
        Ok(mojang()),
        HydraOverrides {
            skin: Some((mojang().skin, true, false)),
            ..Default::default()
        },
        &fallback,
    )?;
    assert!(
        identical.slim,
        "identical override retains the Mojang model metadata"
    );
    let cloak = RgbaImage::from_pixel(64, 64, image::Rgba([90, 0, 0, 255]));
    let cape_only = combine(
        Ok(mojang()),
        HydraOverrides {
            cape: Some(cloak.clone()),
            ..Default::default()
        },
        &fallback,
    )?;
    assert!(cape_only.slim);
    assert_eq!(cape_only.skin.get_pixel(0, 0)[0], 1);
    assert_eq!(cape_only.cape.unwrap(), cloak);
    let skin = RgbaImage::from_pixel(64, 64, image::Rgba([80, 0, 0, 255]));
    let skin_only = combine(
        Ok(mojang()),
        HydraOverrides {
            skin: Some((skin.clone(), false, false)),
            ..Default::default()
        },
        &fallback,
    )?;
    assert!(!skin_only.modern && !skin_only.slim);
    assert_eq!(skin_only.skin, skin);
    assert_eq!(skin_only.cape.unwrap().get_pixel(0, 0)[0], 4);
    let no_mojang = combine(
        Err(anyhow::anyhow!("missing")),
        HydraOverrides {
            cape: Some(cloak.clone()),
            ..Default::default()
        },
        &fallback,
    )?;
    assert_eq!(no_mojang.skin.get_pixel(0, 0)[0], 7);
    assert_eq!(no_mojang.cape.unwrap(), cloak);
    Ok(())
}
#[test]
#[ignore = "GPU: checks both default arms and legs after appearance services fail"]
fn offline_services_render_default_player() -> Result<()> {
    use crate::{assets::Atlas, camera::Camera, entities::Update};
    use glam::{DVec3, Vec3};

    let mut atlas = Atlas::load(None, true)?;
    let fallback = RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba(if y >= 32 || (y < 16 && x >= 32) {
            [0; 4]
        } else if y >= 16 && x < 16 {
            [20, 30, 240, 255]
        } else if y >= 16 && x >= 40 {
            [240, 30, 20, 255]
        } else {
            [30, 240, 20, 255]
        })
    });
    atlas.skins[crate::assets::Skin::Player as usize] = fallback.clone();
    let value = combine(
        Err(anyhow::anyhow!("Mojang unavailable")),
        HydraOverrides::default(),
        &fallback,
    )?;
    let mut renderer = pollster::block_on(crate::renderer::Renderer::new(
        None,
        &Mesh::default(),
        &atlas,
        (640, 480),
    ))?;
    let cache = std::env::temp_dir().join(format!("oxide-fallback-render-{}", std::process::id()));
    let cold = cached_with("Fallback", &cache, || Ok(value))?;
    let warm = cached_with("Fallback", &cache, || {
        panic!("fresh fallback must load from disk")
    })?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(cache.join("Fallback.json"))?
        .set_times(
            std::fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(3601)),
        )?;
    let stale = cached_with("Fallback", &cache, || {
        Err(anyhow::anyhow!("services still unavailable"))
    })?;
    let downloads = [cold, warm, stale];
    let looks: Vec<_> = downloads
        .iter()
        .enumerate()
        .map(|(layer, value)| {
            renderer.upload_player_texture(layer as u32, &value.skin);
            Appearances::fixture(&[(
                "Fallback",
                Look {
                    layer: layer as u32,
                    cape: false,
                    modern: value.modern,
                    slim: value.slim,
                },
            )])
        })
        .collect();
    let mut entities = Entities::default();
    let now = std::time::Instant::now();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("Fallback".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/skin-fallback");
    std::fs::create_dir_all(&dir)?;
    for (z, side) in [(4., "front"), (-4., "back")] {
        camera.look_at(Vec3::new(0., 1.2, z), Vec3::Y * 0.9);
        let origin = camera.precise_position();
        for (appearance, name) in [
            (None, "default"),
            (Some(&looks[0]), "fallback"),
            (Some(&looks[1]), "cached"),
            (Some(&looks[2]), "stale"),
        ] {
            let mesh = crate::entity_mesh::build_world_appearance(
                &entities,
                now,
                0.,
                None,
                origin,
                camera.forward(),
                appearance,
            );
            renderer.replace_relative_entities(&mesh, origin);
            renderer.snapshot(&camera, &dir.join(format!("{side}-{name}.png")))?;
        }
        let expected = image::open(dir.join(format!("{side}-default.png")))?.into_rgba8();
        for name in ["fallback", "cached", "stale"] {
            let actual = image::open(dir.join(format!("{side}-{name}.png")))?.into_rgba8();
            assert!(
                actual == expected,
                "{side}: {name} must match the complete default model"
            );
        }
    }
    for name in ["Fallback.json", "Fallback-skin.png"] {
        std::fs::remove_file(cache.join(name))?;
    }
    std::fs::remove_dir(cache)?;
    Ok(())
}
#[test]
fn cache_clear_rejects_inflight_writes() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-cache-clear-{}", std::process::id()));
    let state = CacheState::new(root.clone());
    for name in [
        "mojang",
        "hydra-mojang-v2",
        "hydra-mojang-v3",
        "osm-perks",
        COMBINED_CACHE,
    ] {
        std::fs::create_dir_all(root.join(name))?;
        std::fs::write(root.join(name).join("old.png"), b"old cache")?;
    }
    std::fs::write(root.join("server-icons.keep"), b"unrelated")?;
    let access = CacheAccess {
        state: Some(&state),
        epoch: 0,
    };
    let value = || Download {
        skin: RgbaImage::new(64, 64),
        cape: None,
        modern: true,
        slim: false,
    };
    let result = cached_access(
        "Player",
        &root.join("mojang"),
        || {
            state.clear()?;
            Ok(value())
        },
        access,
    );
    assert!(
        result.is_err(),
        "a completed old download must not refill the cleared cache"
    );
    for name in [
        "mojang",
        "hydra-mojang-v2",
        "hydra-mojang-v3",
        "osm-perks",
        COMBINED_CACHE,
    ] {
        assert!(!root.join(name).exists());
    }
    assert_eq!(std::fs::read(root.join("server-icons.keep"))?, b"unrelated");
    cached_access(
        "Player",
        &root.join("mojang"),
        || Ok(value()),
        CacheAccess {
            state: Some(&state),
            epoch: state.epoch.load(Ordering::SeqCst),
        },
    )?;
    assert!(
        root.join("mojang/Player.json").exists(),
        "a new request can cache fresh textures"
    );
    state.clear()?;
    std::fs::remove_file(root.join("server-icons.keep"))?;
    std::fs::remove_dir(root)?;
    Ok(())
}
#[test]
fn async_clear_invalidates_appearances() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-cache-clear-async-{}", std::process::id()));
    let mut appearances = Appearances::fixture(&[(
        "Player",
        Look {
            layer: 0,
            cape: true,
            modern: false,
            slim: false,
        },
    )]);
    appearances.cache = Arc::new(CacheState::new(root));
    appearances.next = 42;
    appearances.clear_cache(|| {})?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = appearances.poll_cache_clear() {
            result?;
            break;
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "Cache clearing timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(appearances.look("Player").is_none());
    assert_eq!(appearances.next, 42);
    assert!(appearances.clear_reply.is_none());
    Ok(())
}
#[test]
fn cropped_cloaks_keep_uv_layout() -> Result<()> {
    for scale in [1, 2, 4] {
        let mut source =
            RgbaImage::from_pixel(22 * scale, 17 * scale, image::Rgba([20, 40, 60, 255]));
        for y in scale..17 * scale {
            for x in scale..11 * scale {
                source.put_pixel(x, y, image::Rgba([200, 10, 30, 255]));
            }
        }
        let (cape, modern) = image(&png(&source), true)?;
        assert!(!modern);
        assert_eq!(cape.dimensions(), (64, 64));
        assert_eq!(cape.get_pixel(1, 1).0, [200, 10, 30, 255]);
        assert_eq!(cape.get_pixel(21, 16).0, [20, 40, 60, 255]);
        assert_eq!(
            cape.get_pixel(22, 16)[3],
            0,
            "pad rather than stretch the cape atlas"
        );
        assert_eq!(cape.get_pixel(0, 17)[3], 0);
    }
    Ok(())
}
#[test]
fn cached_username_casing_must_match() -> Result<()> {
    assert_ne!(case_cache_key("LeowFlow"), case_cache_key("leowflow"));
    assert_eq!(case_cache_key("leowflow"), "0000");
    let root = std::env::temp_dir().join(format!("oxide-appearance-case-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let make = || {
        Ok(Download {
            skin: RgbaImage::new(64, 64),
            cape: None,
            modern: true,
            slim: false,
        })
    };
    cached_with("MixedCase", &root, make)?;
    let path = root.join("MixedCase.json");
    let mut info: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    info["lookup_name"] = "mixedcase".into();
    std::fs::write(&path, serde_json::to_vec(&info)?)?;
    let requested = std::cell::Cell::new(false);
    cached_with("MixedCase", &root, || {
        requested.set(true);
        make()
    })?;
    assert!(requested.get());
    std::fs::remove_file(path)?;
    std::fs::remove_file(root.join("MixedCase-skin.png"))?;
    std::fs::remove_dir(root)?;
    Ok(())
}
#[test]
fn profile_inputs_and_hosts_are_restricted() {
    assert!(valid_name("Player_123"));
    for name in ["", "../Notch", "A B", "abcdefghijklmnopq", "é"] {
        assert!(!valid_name(name));
    }
    let hash = "a".repeat(64);
    assert_eq!(
        texture_url(&format!("http://textures.minecraft.net/texture/{hash}")).unwrap(),
        format!("https://textures.minecraft.net/texture/{hash}")
    );
    for url in [
        "https://evil.test/texture/",
        "file:///skin.png",
        "https://textures.minecraft.net/texture/../../secret",
    ] {
        assert!(texture_url(url).is_err());
    }
}
#[test]
fn skin_and_cape_dimensions_and_alpha() {
    let legacy = RgbaImage::from_pixel(64, 32, image::Rgba([50, 80, 90, 255]));
    let (skin, modern) = image(&png(&legacy), false).unwrap();
    assert!(!modern);
    assert_eq!(skin.dimensions(), (64, 64));
    assert_eq!(
        skin.get_pixel(40, 8)[3],
        0,
        "opaque legacy hat must be removed"
    );
    assert_eq!(skin.get_pixel(8, 8)[3], 255);
    let modern = RgbaImage::new(64, 64);
    let (skin, modern) = image(&png(&modern), false).unwrap();
    assert!(modern);
    assert_eq!(skin.get_pixel(20, 50)[3], 255);
    assert_eq!(
        skin.get_pixel(4, 40)[3],
        0,
        "overlay transparency must survive"
    );
    assert!(image(&png(&legacy), true).is_ok());
    assert!(image(&png(&RgbaImage::new(64, 64)), true).is_err());
    assert!(image(&png(&RgbaImage::new(63, 32)), false).is_err());
    assert!(image(b"not a PNG", false).is_err());
}
#[test]
fn disk_cache_keeps_cape_and_legacy_flags() -> Result<()> {
    let root = std::env::temp_dir().join(format!("oxide-appearance-test-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    std::fs::write(
        root.join("fixture.json"),
        r#"{"modern":false,"slim":false,"cape":true,"classic":true}"#,
    )?;
    RgbaImage::new(64, 64).save(root.join("fixture-skin.png"))?;
    RgbaImage::from_pixel(64, 32, image::Rgba([80, 20, 30, 255]))
        .save(root.join("fixture-cape.png"))?;
    let value = cached("fixture", &root, &ureq::Agent::new_with_defaults())?;
    // A manifest an older client wrote still names its classic perk; it is ignored.
    assert!(!value.modern && !value.slim);
    assert_eq!(value.cape.unwrap().get_pixel(10, 10).0, [80, 20, 30, 255]);
    for file in ["fixture.json", "fixture-skin.png", "fixture-cape.png"] {
        std::fs::remove_file(root.join(file))?;
    }
    std::fs::remove_dir(root)?;
    Ok(())
}
#[test]
#[ignore = "GPU and live Hydra: verifies exact-case worker lookup and 22x17 cloak upload"]
fn live_hydra_overrides_reach_renderer() -> Result<()> {
    use crate::{assets::Atlas, camera::Camera, entities::Update};
    use glam::{DVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let mut renderer = pollster::block_on(crate::renderer::Renderer::new(
        None,
        &Mesh::default(),
        &atlas,
        (640, 480),
    ))?;
    let mut appearances = Appearances::new(&atlas.skins[crate::assets::Skin::Player as usize])?;
    let mut entities = Entities::default();
    let now = std::time::Instant::now();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Player("LeowFlow".into()),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let deadline = now + Duration::from_secs(45);
    loop {
        appearances.sync(
            &entities,
            Some("LeowFlow"),
            std::iter::empty(),
            &mut renderer,
        );
        if appearances.look("LeowFlow").is_some() {
            break;
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "Live appearance worker timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let look = appearances.look("LeowFlow").unwrap();
    assert!(
        look.cape,
        "the 22x17 Hydra cloak must survive the full worker/cache/upload path"
    );
    assert_eq!(appearances.entries["leowflow"].username, "LeowFlow");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .max_redirects(0)
        .build()
        .into();
    let skin = image(
        &get(&agent, "https://micro.os-mc.net/cosmetics/skin/LeowFlow")?,
        false,
    )?
    .0;
    let cape = image(
        &get(&agent, "https://micro.os-mc.net/cosmetics/cloak/LeowFlow")?,
        true,
    )?
    .0;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(2., 1.8, -4.), Vec3::Y * 1.2);
    let origin = camera.precise_position();
    let mesh = crate::entity_mesh::build_world_appearance(
        &entities,
        now,
        0.,
        None,
        origin,
        camera.forward(),
        Some(&appearances),
    );
    renderer.replace_relative_entities(&mesh, origin);
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/hydra-appearance");
    std::fs::create_dir_all(&dir)?;
    renderer.snapshot(&camera, &dir.join("live-overrides-fixed.png"))?;
    let actual = image::open(dir.join("live-overrides-fixed.png"))?.into_rgba8();
    renderer.upload_player_texture(look.layer, &skin);
    renderer.upload_player_texture(look.layer + 1, &cape);
    renderer.snapshot(&camera, &dir.join("live-overrides-expected.png"))?;
    let expected = image::open(dir.join("live-overrides-expected.png"))?.into_rgba8();
    assert!(
        actual == expected,
        "worker-rendered pixels must match the exact-case Hydra skin and cloak"
    );

    Ok(())
}
#[test]
#[ignore = "contacts the Hydra public skin endpoint"]
fn live_hydra_skin_lookup() -> Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .max_redirects(0)
        .build()
        .into();
    let bytes = get(&agent, "https://micro.os-mc.net/cosmetics/skin/Notch")?;
    let (skin, _) = image(&bytes, false)?;
    assert_eq!(skin.dimensions(), (64, 64));
    Ok(())
}
#[test]
#[ignore = "contacts Mojang public profile and texture services"]
fn live_mojang_skin_lookup() -> Result<()> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let value = fetch("Notch", &agent)?;
    assert_eq!(value.skin.dimensions(), (64, 64));
    assert!(value.skin.pixels().any(|p| p[0] != p[1]));
    let caped = fetch("jeb_", &agent)?;
    assert_eq!(
        caped
            .cape
            .context("Expected cape on live reference profile")?
            .dimensions(),
        (64, 64)
    );
    Ok(())
}
