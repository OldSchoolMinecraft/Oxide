#[test]
fn data_paths_ignore_checkout() {
    let home = std::env::temp_dir().join("oxide-home-fixture");
    let env = |key: &str| match key {
        "HOME" => Some(home.clone()),
        _ => None,
    };
    let none = |_: &Path| false;
    assert_eq!(
        data_root("macos", env, none),
        home.join("Library/Application Support/OxideClient")
    );
    assert_eq!(
        data_root("linux", env, none),
        home.join(".local/share/oxide-client")
    );
    let explicit = std::env::temp_dir().join("launcher-game-fixture");
    for os in ["windows", "macos", "linux"] {
        assert_eq!(
            data_root(
                os,
                |key| if key == "OXIDE_HOME" {
                    Some(explicit.clone())
                } else {
                    env(key)
                },
                none
            ),
            explicit
        );
    }
    let xdg = std::env::temp_dir().join("xdg-data-fixture");
    assert_eq!(
        data_root(
            "linux",
            |key| if key == "XDG_DATA_HOME" {
                Some(xdg.clone())
            } else {
                env(key)
            },
            none
        ),
        xdg.join("oxide-client")
    );
    assert_eq!(
        data_root(
            "linux",
            |key| {
                if key == "OXIDE_HOME" || key == "XDG_DATA_HOME" {
                    Some("relative".into())
                } else {
                    env(key)
                }
            },
            none
        ),
        home.join(".local/share/oxide-client")
    );
    assert_eq!(
        data_root(
            "windows",
            |key| if key == "LOCALAPPDATA" {
                Some(home.clone())
            } else {
                None
            },
            none
        ),
        home.join("OxideClient")
    );
}
#[test]
fn data_paths_keep_hydra_data() {
    let home = std::env::temp_dir().join("oxide-home-fixture");
    let env = |key: &str| (key == "HOME").then(|| home.clone());
    let legacy = home.join(".local/share/hydra-client");
    assert_eq!(data_root("linux", env, |path| path == legacy), legacy);
    assert_eq!(
        data_root("macos", env, |path| path.ends_with("HydraClient")),
        home.join("Library/Application Support/HydraClient")
    );
    // Once an Oxide folder exists it wins.
    assert_eq!(
        data_root("linux", env, |_| true),
        home.join(".local/share/oxide-client")
    );
    let launcher = std::env::temp_dir().join("launcher-game-fixture");
    let old_launcher = |key: &str| (key == "HYDRA_HOME").then(|| launcher.clone());
    assert_eq!(data_root("windows", old_launcher, |_| false), launcher);
}
#[test]
fn pet_is_chosen_and_kept() -> Result<()> {
    use crate::pet::{Coat, Pet};
    let path = std::env::temp_dir().join(format!("oxide-pet-{}.txt", std::process::id()));
    std::fs::write(
        &path,
        "pet:dragon
pet_kitten:maybe
",
    )?;
    let mut options = Settings::load(&path);
    assert_eq!((options.pet, options.pet_kitten), (Pet::None, false));
    assert_eq!(options.label(Setting::PetAge), "Pet Age: Adult");
    // The Pets screen sets the pet itself; its age is a setting's button there.
    options.pet = Pet::Cat(Coat::Tuxedo);
    options.change(Setting::PetAge);
    assert_eq!(options.label(Setting::PetAge), "Pet Age: Young");
    assert!(!Setting::OXIDE.contains(&Setting::PetAge));
    options.save(&path)?;
    assert_eq!(Settings::load(&path), options);
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("pet:tuxedo") && text.contains("pet_kitten:true"));
    // The name is kept as typed, its color codes with it, and cut to its limit.
    options.pet_name = "&6Sir Tom: the \"3rd\"".into();
    options.save(&path)?;
    assert_eq!(Settings::load(&path), options);
    options.pet_name = "x".repeat(60);
    options.save(&path)?;
    assert_eq!(
        Settings::load(&path).pet_name,
        "x".repeat(crate::pet::NAME_LENGTH)
    );
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn menu_logo_migrates_and_round_trips() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-menu-logo-{}.txt", std::process::id()));
    std::fs::write(
        &path,
        "unknown:keep\nmenu_logo:invalid\nclassic_logo_text:broken\n",
    )?;
    let mut options = Settings::load(&path);
    assert_eq!(options.menu_logo, MenuLogo::Original);
    assert_eq!(options.classic_logo_text, "oxide");
    options.classic_logo_text = "My Server 173!".into();
    for expected in [MenuLogo::Classic, MenuLogo::Oxide, MenuLogo::Original] {
        options.change(Setting::MenuLogo);
        assert_eq!(options.menu_logo, expected);
        options.save(&path)?;
        assert_eq!(Settings::load(&path), options);
    }
    assert!(std::fs::read_to_string(&path)?.contains("unknown:keep"));
    assert_eq!(logo_text("\n§☃\t"), "oxide");
    assert_eq!(logo_text(&"A".repeat(100)), "A".repeat(20));
    std::fs::remove_file(path)?;
    Ok(())
}
use super::*;

#[test]
fn minimap_defaults_respect_saved() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-map-indicator-{}.txt", std::process::id()));
    std::fs::write(
        &path,
        "map_radar:false\nmap_radar_unannounced:false\nmap_radar_categories:62\n",
    )?;
    let defaults = Settings::default();
    assert!(defaults.map_radar && defaults.map_radar_unannounced);
    assert_eq!(defaults.map_radar_categories, crate::minimap::RADAR_PLAYER);
    assert_eq!(
        defaults.label(Setting::MapPlayerMarkerShape),
        "Player indicator: Arrow"
    );
    assert_eq!(
        defaults.label(Setting::MapPlayerMarkerColor),
        "Indicator colour: Red"
    );

    let mut saved = Settings::load(&path);
    assert!(!saved.map_radar && !saved.map_radar_unannounced);
    assert_eq!(saved.map_radar_categories, crate::minimap::RADAR_ALL);
    saved.change(Setting::MapPlayerMarkerShape);
    saved.change(Setting::MapPlayerMarkerColor);
    saved.save(&path)?;
    assert_eq!(Settings::load(&path), saved);
    assert_eq!(
        saved.label(Setting::MapPlayerMarkerShape),
        "Player indicator: Chevron"
    );
    assert_eq!(
        saved.label(Setting::MapPlayerMarkerColor),
        "Indicator colour: Orange"
    );
    saved.cycle_player_marker(Setting::MapPlayerMarkerShape, false);
    saved.cycle_player_marker(Setting::MapPlayerMarkerShape, false);
    saved.cycle_player_marker(Setting::MapPlayerMarkerColor, false);
    saved.cycle_player_marker(Setting::MapPlayerMarkerColor, false);
    assert_eq!(
        saved.label(Setting::MapPlayerMarkerShape),
        "Player indicator: Head Arrow"
    );
    assert_eq!(
        saved.label(Setting::MapPlayerMarkerColor),
        "Indicator colour: White"
    );
    saved.save(&path)?;
    assert_eq!(Settings::load(&path), saved);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn render_distances_cycle_and_preserve_legacy_ids() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-view-{}.txt", std::process::id()));
    for (id, chunks) in [16, 8, 4, 2].into_iter().enumerate() {
        std::fs::write(&path, format!("render_distance:{id}\n"))?;
        assert_eq!(Settings::load(&path).view_chunks(), chunks);
    }
    let mut options = Settings::default();
    for radius in [16, 20, 24, 28, 32, 48, 64, 96, 128, 2, 4, 8, 12] {
        assert_eq!(options.view_chunks(), radius);
        // No more than 32 chunks are ever loaded, or drawn where they are all there is.
        let loaded = radius.min(32);
        assert_eq!(options.distance(), (loaded * 16) as f32);
        assert_eq!(options.local_view(false), (loaded, (loaded + 2).max(9)));
        // With land to draw past them, only those drawn in full are.
        let full = radius.min(AUTO_FULL_CHUNKS);
        assert_eq!(options.local_view(true), (full, (full + 2).max(9)));
        assert_eq!(
            options.far_land(),
            (radius > AUTO_FULL_CHUNKS).then_some(((radius * 16) as f32, AUTO_FULL_CHUNKS))
        );
        assert_eq!(
            options.label(Setting::RenderDistance),
            format!("Render Distance: {radius} chunks")
        );
        options.save(&path)?;
        assert_eq!(Settings::load(&path).view_chunks(), radius);
        options.change(Setting::RenderDistance);
    }
    assert_eq!(options.view_chunks(), 16);
    std::fs::write(&path, "render_distance:255\n")?;
    assert_eq!(Settings::load(&path).view_chunks(), 16);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn servers_have_betas_render_distances_and_keep_their_own() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-server-view-{}.txt", std::process::id()));
    // A file from before there were two: what servers had, or Far for what Beta has not.
    for (saved, label, chunks) in [(1, "Normal", 8), (3, "Tiny", 2), (8, "Far", 16)] {
        std::fs::write(&path, format!("render_distance:{saved}\n"))?;
        let mut options = Settings::load(&path);
        options.on_server = true;
        assert_eq!(options.view_chunks(), chunks);
        assert_eq!(
            options.label(Setting::RenderDistance),
            format!("Render Distance: {label}")
        );
    }
    let mut options = Settings::default();
    options.set_view_chunks(64);
    options.on_server = true;
    for (label, chunks) in [
        ("Far", 16),
        ("Normal", 8),
        ("Short", 4),
        ("Tiny", 2),
        ("Far", 16),
    ] {
        for setting in [Setting::RenderDistance, Setting::ServerDistance] {
            assert_eq!(options.label(setting), format!("Render Distance: {label}"));
        }
        assert_eq!(options.view_chunks(), chunks);
        assert_eq!(options.distance(), (chunks * 16) as f32);
        // There is no land past a server's chunks.
        assert_eq!(options.far_land(), None);
        options.change(Setting::RenderDistance);
    }
    // Each is saved, and neither moves the other.
    assert_eq!(
        options.label(Setting::RenderDistance),
        "Render Distance: Normal"
    );
    options.save(&path)?;
    let mut options = Settings::load(&path);
    assert!(!options.on_server);
    assert_eq!(options.view_chunks(), 64);
    assert_eq!(
        options.label(Setting::RenderDistance),
        "Render Distance: 64 chunks"
    );
    assert_eq!(
        options.label(Setting::ServerDistance),
        "Render Distance: Normal"
    );
    options.change(Setting::RenderDistance);
    options.save(&path)?;
    let mut options = Settings::load(&path);
    assert_eq!(options.view_chunks(), 96);
    options.on_server = true;
    assert_eq!(options.view_chunks(), 8);
    // A graphics preset moves the one in use.
    options.set_slider(Setting::GraphicsQuality, 0.);
    assert_eq!(options.view_chunks(), 4);
    options.on_server = false;
    assert_eq!(options.view_chunks(), 96);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn distant_land_can_be_off_and_then_the_view_is_all_chunks() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-distant-{}.txt", std::process::id()));
    let mut options = Settings::default();
    options.set_view_chunks(96);
    assert_eq!(options.label(Setting::DistantLand), "Distant Land: ON");
    assert!(options.far_land().is_some());
    options.change(Setting::DistantLand);
    assert_eq!(options.label(Setting::DistantLand), "Distant Land: OFF");
    // As far as chunks are ever drawn, every one of them loaded and in full.
    assert_eq!(options.far_land(), None);
    assert_eq!(options.view_chunks(), 32);
    assert_eq!(options.local_view(true), (32, 34));
    assert_eq!(options.distance(), 512.);
    options.save(&path)?;
    assert_eq!(Settings::load(&path), options);
    // Switched on again the view is as long as it was.
    options.change(Setting::DistantLand);
    assert_eq!(options.view_chunks(), 96);
    // While it is off, what is past 32 chunks is not among the choices.
    options.change(Setting::DistantLand);
    for chunks in [2, 4, 8, 12, 16, 20, 24, 28, 32, 2] {
        options.change(Setting::RenderDistance);
        assert_eq!(options.view_chunks(), chunks);
        assert_eq!(options.far_land(), None);
    }
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn land_detail_and_entity_distance_are_kept() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-detail-{}.txt", std::process::id()));
    let mut options = Settings::default();
    for (label, times) in [
        ("Auto", 1.),
        ("High", 2.),
        ("Ultra", 4.),
        ("Low", 0.5),
        ("Auto", 1.),
    ] {
        assert_eq!(
            options.label(Setting::LandDetail),
            format!("Land Detail: {label}")
        );
        assert_eq!(options.land_detail_times(), times);
        options.save(&path)?;
        assert_eq!(Settings::load(&path), options);
        options.change(Setting::LandDetail);
    }
    for (label, times) in [
        ("Beta", 1.),
        ("1.5x", 1.5),
        ("2x", 2.),
        ("3x", 3.),
        ("4x", 4.),
        ("Beta", 1.),
    ] {
        assert_eq!(
            options.label(Setting::EntityDistance),
            format!("Entity Distance: {label}")
        );
        assert_eq!(options.entity_distance_times(), times);
        options.save(&path)?;
        assert_eq!(Settings::load(&path), options);
        options.change(Setting::EntityDistance);
    }
    // A file edited by hand past the last of them is the last.
    std::fs::write(&path, "land_detail:200\nentity_distance:200\n")?;
    let options = Settings::load(&path);
    assert_eq!(options.land_detail_times(), 4.);
    assert_eq!(options.entity_distance_times(), 4.);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn full_detail_is_kept_and_leaves_no_far_land_where_it_covers_the_view() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-full-{}.txt", std::process::id()));
    let mut options = Settings::default();
    options.set_view_chunks(32);
    assert_eq!(options.label(Setting::FullDetail), "Full Detail: Auto");
    for full in &FULL_CHUNKS[1..] {
        options.change(Setting::FullDetail);
        assert_eq!(
            options.label(Setting::FullDetail),
            format!("Full Detail: {full} chunks")
        );
        assert_eq!(options.far_land(), (*full < 32).then_some((512., *full)));
        options.save(&path)?;
        assert_eq!(Settings::load(&path), options);
    }
    // Drawn in full to its edge, the view is what it was before there was far land.
    assert_eq!(options.local_view(true), (32, 34));
    options.change(Setting::FullDetail);
    assert_eq!(options.full_detail, 0);
    std::fs::write(&path, "full_detail:200\n")?;
    assert!(Settings::load(&path).far_land().is_none());
    std::fs::remove_file(path)?;
    Ok(())
}

/// The old widest, which was the default too, becomes the wider default once; a width chosen
/// before is kept, and so is 320 chosen since.
#[test]
fn chat_width_grows_from_the_old_default() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-chat-width-{}.txt", std::process::id()));
    for (saved, loaded) in [("320", 480), ("200", 200)] {
        std::fs::write(&path, format!("chat_width:{saved}\n"))?;
        assert_eq!(Settings::load(&path).chat_width, loaded);
    }
    let mut options = Settings::default();
    assert_eq!(options.chat_width, 480);
    options.chat_width = 320;
    options.save(&path)?;
    assert_eq!(Settings::load(&path).chat_width, 320);
    assert!(options.opengl_warning, "warned of until asked not to");
    options.opengl_warning = false;
    options.set_slider(Setting::ChatWidth, 1.);
    assert_eq!(options.chat_width, 640);
    options.save(&path)?;
    assert_eq!(Settings::load(&path).chat_width, 640);
    assert_eq!(options.slider(Setting::ChatWidth), Some(1.));
    assert!(!Settings::load(&path).opengl_warning);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn performance_options_round_trip() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-performance-{}.txt", std::process::id()));
    std::fs::write(&path, "unknown:keep\n")?;
    let mut options = Settings::load(&path);
    assert_eq!(options.mesh_threads, 0);
    assert_eq!(options.local_view(false), (16, 18));
    assert!(!options.prefer_integrated_gpu);
    assert!(options.clouds && options.entity_shadows);
    assert_eq!(options.render_scale, 100);
    assert!(!options.vsync);
    // Older files and graphics presets can still use a reduced resolution.
    options.render_scale = 85;
    for setting in [
        Setting::MeshThreads,
        Setting::ChunkBudget,
        Setting::GpuPreference,
        Setting::Clouds,
        Setting::EntityShadows,
        Setting::VSync,
    ] {
        options.change(setting);
    }
    options.save(&path)?;
    let saved = Settings::load(&path);
    std::fs::remove_file(path)?;
    assert_eq!(saved.mesh_threads, 1);
    assert_eq!(saved.local_view(false), (16, 9));
    assert!(saved.prefer_integrated_gpu);
    assert!(!saved.clouds && !saved.entity_shadows);
    assert_eq!(saved.render_scale, 85);
    assert!(saved.vsync);
    Ok(())
}

#[test]
fn graphics_slider_applies_levels() {
    let mut options = Settings {
        mesh_threads: 3,
        ..Default::default()
    };
    assert_eq!(
        options.label(Setting::GraphicsQuality),
        "Graphics Quality: Ultra"
    );
    for (index, level) in GRAPHICS_LEVELS.iter().enumerate() {
        let position = index as f32 / 3.;
        options.set_slider(Setting::GraphicsQuality, position);
        assert_eq!(options.graphics_level(), Some(index));
        assert_eq!(options.slider(Setting::GraphicsQuality), Some(position));
        assert_eq!(options.render_scale, level.resolution);
    }
    options.change(Setting::Clouds);
    assert_eq!(
        options.label(Setting::GraphicsQuality),
        "Graphics Quality: Custom"
    );
    assert_eq!(options.mesh_threads, 3);
    assert!(!options.prefer_integrated_gpu);
}

#[test]
fn backend_persists_and_recovers() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-backend-{}.txt", std::process::id()));
    std::fs::write(&path, "unknown:keep\ngraphics_backend:invalid\n")?;
    let mut options = Settings::load(&path);
    assert_eq!(options.graphics_backend, GraphicsBackend::Auto);
    for backend in [
        GraphicsBackend::Vulkan,
        GraphicsBackend::Dx12,
        GraphicsBackend::Metal,
        GraphicsBackend::OpenGl,
        GraphicsBackend::Auto,
    ] {
        options.graphics_backend = backend;
        options.save(&path)?;
        let expected = backend.available_or_auto(wgpu::Instance::enabled_backend_features());
        assert_eq!(Settings::load(&path).graphics_backend, expected);
    }
    assert!(std::fs::read_to_string(&path)?.contains("unknown:keep"));
    use wgpu::Backends as B;
    let cycle = |enabled: B| {
        let mut seen = vec![GraphicsBackend::Auto];
        while let next @ (GraphicsBackend::Vulkan
        | GraphicsBackend::Dx12
        | GraphicsBackend::Metal
        | GraphicsBackend::OpenGl) = seen.last().unwrap().next(enabled)
        {
            seen.push(next);
        }
        seen.into_iter()
            .map(GraphicsBackend::label)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        cycle(B::VULKAN | B::DX12 | B::GL),
        ["Auto", "Vulkan", "DX12", "OpenGL"]
    );
    assert_eq!(cycle(B::VULKAN | B::GL), ["Auto", "Vulkan", "OpenGL"]);
    assert_eq!(cycle(B::METAL), ["Auto", "Metal"]);
    assert_eq!(
        GraphicsBackend::Vulkan.available_or_auto(B::METAL),
        GraphicsBackend::Auto
    );
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn osm_cosmetics_toggle_persists() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-osm-options-{}.txt", std::process::id()));
    let mut options = Settings::load(&path);
    assert!(!options.disable_osm_cosmetics);
    options.change(Setting::DisableOsmCosmetics);
    options.save(&path)?;
    assert!(Settings::load(&path).disable_osm_cosmetics);
    assert_eq!(
        options.label(Setting::DisableOsmCosmetics),
        "Show OSM Cosmetics: OFF"
    );
    std::fs::remove_file(path)?;
    Ok(())
}
/// The classic walk is the player's own choice, off until they turn it on in Oxide Settings.
#[test]
fn classic_walk_toggle_persists() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "oxide-classic-walk-options-{}.txt",
        std::process::id()
    ));
    let mut options = Settings::load(&path);
    assert!(!options.classic_walk);
    assert_eq!(options.label(Setting::ClassicWalk), "Classic Walk: OFF");
    assert!(Setting::OXIDE.contains(&Setting::ClassicWalk));
    options.change(Setting::ClassicWalk);
    options.save(&path)?;
    assert!(Settings::load(&path).classic_walk);
    assert_eq!(options.label(Setting::ClassicWalk), "Classic Walk: ON");
    std::fs::remove_file(path)?;
    Ok(())
}
/// Discord Status is on or off: there is no plainer status between the two, and a file saved
/// when there was (0 off, 1 on, 2 detailed) reads as on unless it was off.
#[test]
fn discord_status_is_on_or_off() -> Result<()> {
    let path =
        std::env::temp_dir().join(format!("oxide-discord-options-{}.txt", std::process::id()));
    let mut options = Settings::load(&path);
    assert!(options.discord_presence);
    assert_eq!(
        options.label(Setting::DiscordPresence),
        "Discord Status: ON"
    );
    options.change(Setting::DiscordPresence);
    assert_eq!(
        options.label(Setting::DiscordPresence),
        "Discord Status: OFF"
    );
    options.save(&path)?;
    assert!(!Settings::load(&path).discord_presence);
    options.change(Setting::DiscordPresence);
    options.save(&path)?;
    assert!(Settings::load(&path).discord_presence);
    for (saved, shown) in [("0", false), ("1", true), ("2", true), ("nonsense", true)] {
        std::fs::write(&path, format!("discord_presence:{saved}\n"))?;
        assert_eq!(Settings::load(&path).discord_presence, shown, "{saved}");
    }
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn f3_panel_defaults_off() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-f3-options-{}.txt", std::process::id()));
    let mut options = Settings::load(&path);
    assert!(!options.debug_performance);
    assert_eq!(
        options.label(Setting::DebugPerformance),
        "F3 Performance Panel: OFF"
    );
    options.change(Setting::DebugPerformance);
    options.save(&path)?;
    assert!(Settings::load(&path).debug_performance);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn flight_bindings_migrate() -> Result<()> {
    let path =
        std::env::temp_dir().join(format!("oxide-flight-options-{}.txt", std::process::id()));
    std::fs::write(&path, "key_10:ControlLeft\nkey_11:ShiftLeft\n")?;
    let mut options = Settings::load(&path);
    assert_eq!(options.bindings[10], KeyCode::KeyR);
    assert_eq!(options.bindings[11], KeyCode::KeyG);
    assert_eq!(options.flight_speed, 10);
    options.bindings[10] = KeyCode::KeyV;
    options.flight_speed = 25;
    options.save(&path)?;
    assert_eq!(Settings::load(&path), options);
    let speeds: Vec<u16> = (1..=5).chain((10..=100).step_by(5)).collect();
    options.flight_speed = 1;
    options.adjust_flight_speed(false);
    assert_eq!(options.flight_speed, 1);
    for &expected in &speeds {
        assert_eq!(options.flight_speed, expected);
        options.save(&path)?;
        assert_eq!(Settings::load(&path).flight_speed, expected);
        options.adjust_flight_speed(true);
    }
    assert_eq!(options.flight_speed, 100);
    for &expected in speeds.iter().rev() {
        assert_eq!(options.flight_speed, expected);
        options.adjust_flight_speed(false);
    }
    assert_eq!(options.flight_speed, 1);
    std::fs::write(&path, "flight_speed:0\n")?;
    assert_eq!(Settings::load(&path).flight_speed, 1);
    // Options saved before the rename to Oxide keep their rebound flight keys.
    std::fs::write(&path, "hydra_flight_bindings:true\nkey_10:KeyV\n")?;
    let options = Settings::load(&path);
    assert_eq!(options.bindings[10], KeyCode::KeyV);
    options.save(&path)?;
    let saved = std::fs::read_to_string(&path)?;
    assert!(saved.contains("oxide_flight_bindings:true") && !saved.contains("hydra_"));
    std::fs::remove_file(path)?;
    Ok(())
}
/// List Players is Tab, as in release 1.6.4. Flight speed had Tab before it and moves to G, or
/// to a free key where G is taken; any other action the player put on Tab keeps it.
#[test]
fn list_players_takes_tab_from_flight_speed() -> Result<()> {
    use crate::settings::{FLIGHT_SPEED_BINDING, LIST_BINDING};
    let path = std::env::temp_dir().join(format!("oxide-list-key-{}.txt", std::process::id()));
    let load = |text: &str| -> Result<Settings> {
        std::fs::write(&path, text)?;
        let options = Settings::load(&path);
        let unique: std::collections::HashSet<_> = options.bindings.iter().collect();
        assert_eq!(
            unique.len(),
            options.bindings.len(),
            "{text}: two actions share a key"
        );
        Ok(options)
    };
    let fresh = Settings::default();
    assert_eq!(fresh.bindings[LIST_BINDING], KeyCode::Tab);
    assert_eq!(fresh.bindings[FLIGHT_SPEED_BINDING], KeyCode::KeyG);
    // Saved before List Players: Flight speed's Tab was its default.
    let options = load("oxide_flight_bindings:true\nkey_11:Tab\n")?;
    assert_eq!(options.bindings[LIST_BINDING], KeyCode::Tab);
    assert_eq!(options.bindings[FLIGHT_SPEED_BINDING], KeyCode::KeyG);
    // Fog was put on G: Flight speed takes a free key instead.
    let options = load("oxide_flight_bindings:true\nkey_9:KeyG\nkey_11:Tab\n")?;
    assert_eq!(options.bindings[LIST_BINDING], KeyCode::Tab);
    assert_eq!(options.bindings[9], KeyCode::KeyG);
    assert!(![KeyCode::Tab, KeyCode::KeyG].contains(&options.bindings[FLIGHT_SPEED_BINDING]));
    // Jump was put on Tab: it keeps it, and the list takes a free key.
    let options = load("key_4:Tab\n")?;
    assert_eq!(options.bindings[4], KeyCode::Tab);
    assert_ne!(options.bindings[LIST_BINDING], KeyCode::Tab);
    // Once saved, both stay as they are.
    let mut options = load("oxide_flight_bindings:true\nkey_11:Tab\n")?;
    options.bind(LIST_BINDING, KeyCode::KeyL);
    options.bind(FLIGHT_SPEED_BINDING, KeyCode::Tab);
    options.save(&path)?;
    let saved = load(&std::fs::read_to_string(&path)?)?;
    assert_eq!(saved.bindings[LIST_BINDING], KeyCode::KeyL);
    assert_eq!(saved.bindings[FLIGHT_SPEED_BINDING], KeyCode::Tab);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn minimap_keys_bind_and_migrate() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-map-keys-{}.txt", std::process::id()));
    // Drop was on M before the minimap menu could move: Drop keeps it.
    std::fs::write(&path, "oxide_flight_bindings:true\nkey_7:KeyM\n")?;
    let mut options = Settings::load(&path);
    let [menu, zoom, large, waypoint] = [13, 14, 15, 16].map(|i| options.bindings[i]);
    assert_eq!(options.command_key(KeyCode::KeyM), Some(KeyCode::KeyQ));
    assert_eq!(menu, KeyCode::KeyB);
    assert_eq!(options.command_key(KeyCode::KeyB), Some(KeyCode::KeyM));
    assert_eq!(
        [zoom, large, waypoint],
        [KeyCode::KeyZ, KeyCode::KeyX, KeyCode::KeyC]
    );
    options.bind(16, KeyCode::KeyN);
    assert_eq!(options.command_key(KeyCode::KeyN), Some(KeyCode::KeyC));
    // N was Mute microphone's: that action takes C in the swap, so no action is left without one.
    assert_eq!(
        options.command_key(KeyCode::KeyC),
        Some(crate::settings::CONTROLS[crate::settings::MIC_MUTE_BINDING].1)
    );
    options.save(&path)?;
    let saved = Settings::load(&path);
    assert_eq!(saved.bindings[16], KeyCode::KeyN);
    assert_eq!(saved.bindings[13], KeyCode::KeyB);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn chat_and_zoom_keep_bindings() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-chat-zoom-{}.txt", std::process::id()));
    std::fs::write(&path, "key_8:ControlLeft\n")?;
    let mut options = Settings::load(&path);
    assert_eq!(options.chat_scale, 100);
    assert!(options.smooth_zoom);
    assert_eq!(
        options.command_key(KeyCode::ControlLeft),
        Some(KeyCode::KeyT)
    );
    assert_eq!(options.bindings[ZOOM_BINDING], KeyCode::ControlRight);
    std::fs::write(&path, "key_0:ControlRight\nkey_1:KeyB\nkey_8:ControlLeft\n")?;
    let fallback = Settings::load(&path);
    // G is Flight speed's now: zoom takes the next free key.
    assert_eq!(fallback.bindings[ZOOM_BINDING], KeyCode::KeyH);
    assert_eq!(fallback.command_key(KeyCode::KeyC), Some(KeyCode::KeyC));
    options.bind(CHAT_BINDING, KeyCode::KeyY);
    options.bind(ZOOM_BINDING, KeyCode::KeyV);
    assert_eq!(options.command_key(KeyCode::KeyY), Some(KeyCode::KeyT));
    assert_eq!(options.command_key(KeyCode::KeyT), None);
    assert_eq!(options.command_key(KeyCode::Slash), Some(KeyCode::Slash));
    assert_eq!(
        options.command_key(KeyCode::KeyV),
        Some(KeyCode::ControlLeft)
    );
    options.set_slider(Setting::ChatScale, -1.);
    assert_eq!(options.chat_scale, 50);
    options.set_slider(Setting::ChatScale, 2.);
    assert_eq!(options.chat_scale, 150);
    options.set_slider(Setting::ChatScale, 0.75);
    options.change(Setting::SmoothZoom);
    options.save(&path)?;
    assert_eq!(Settings::load(&path), options);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn sensitivity_matches_beta_labels_gain_and_saved_precision() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-sensitivity-{}.txt", std::process::id()));
    let mut options = Settings::default();
    let setting = Setting::Sensitivity;
    assert_eq!(options.slider(setting), Some(0.5));
    // Beta 1.7.3 Java labels and gains for these slider positions.
    for (value, label, gain_bits) in [
        (0., "Sensitivity: *yawn*", 0x3d83126f),
        (2. / 142., "Sensitivity: 2%", 0x3d946610),
        (37. / 142., "Sensitivity: 52%", 0x3eb9548f),
        (0.5, "Sensitivity: 100%", 0x3f800000),
        (1., "Sensitivity: HYPERSPEED!!!", 0x4083126f),
    ] {
        options.set_slider(setting, value);
        assert_eq!(options.label(setting), label);
        assert_eq!((options.mouse_factor() as f32).to_bits(), gain_bits);
    }

    std::fs::write(&path, "sensitivity:1\n")?;
    let mut options = Settings::load(&path);
    assert_eq!(options.slider(setting), Some(0.005));
    for value in [2. / 142., 1.] {
        options.set_slider(setting, value);
        options.save(&path)?;
        assert_eq!(Settings::load(&path).slider(setting), Some(value));
    }
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn fov_slider_limits_and_saved_value() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-fov-{}.txt", std::process::id()));
    let mut options = Settings::default();
    assert_eq!(options.fov, 70);
    assert_eq!(options.hand_fov, 70);
    for (value, degrees) in [(-1., 30), (0.5, 70), (2., 110)] {
        options.set_slider(Setting::Fov, value);
        assert_eq!(options.fov, degrees);
        assert_eq!(
            options.label(Setting::Fov),
            if degrees == 110 {
                "FOV: Quake Pro".into()
            } else {
                format!("FOV: {degrees}")
            }
        );
        options.set_slider(Setting::HandFov, value);
        assert_eq!(options.hand_fov, degrees);
    }
    options.set_slider(Setting::Fov, 0.75);
    options.set_slider(Setting::HandFov, 0.25);
    options.save(&path)?;
    assert_eq!(Settings::load(&path).fov, 90);
    assert_eq!(Settings::load(&path).hand_fov, 50);
    std::fs::write(&path, "fov:999\n")?;
    assert_eq!(Settings::load(&path).fov, 110);
    std::fs::write(&path, "fov:0\n")?;
    assert_eq!(Settings::load(&path).fov, 30);
    assert_eq!(
        Settings::load(&path).hand_fov,
        70,
        "old options get the default arm FOV"
    );
    std::fs::write(&path, "hand_fov:999\n")?;
    assert_eq!(Settings::load(&path).hand_fov, 110);
    std::fs::write(&path, "hand_fov:0\n")?;
    assert_eq!(Settings::load(&path).hand_fov, 30);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn brightness_slider_range_and_save() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-brightness-{}.txt", std::process::id()));
    let mut options = Settings::default();
    assert_eq!(options.gamma, 0, "Moody is the default");
    assert_eq!(options.slider(Setting::Brightness), Some(0.));
    for (value, gamma, label) in [
        (-1., 0, "Brightness: Moody"),
        (0.5, 50, "Brightness: +50%"),
        (0.994, 99, "Brightness: +99%"),
        (2., 100, "Brightness: Bright"),
    ] {
        options.set_slider(Setting::Brightness, value);
        assert_eq!(options.gamma, gamma);
        assert_eq!(options.label(Setting::Brightness), label);
    }
    options.change(Setting::Brightness);
    assert_eq!(options.gamma, 0, "the click cycle wraps");
    options.change(Setting::Brightness);
    assert_eq!(options.gamma, 25);
    options.save(&path)?;
    assert_eq!(Settings::load(&path).gamma, 25);
    std::fs::write(
        &path,
        "gamma:255
",
    )?;
    assert_eq!(Settings::load(&path).gamma, 100);
    std::fs::write(
        &path, "fov:70
",
    )?;
    assert_eq!(Settings::load(&path).gamma, 0);
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn options_round_trip_and_invalid_values() -> Result<()> {
    let p = std::env::temp_dir().join(format!("oxide-options-{}.txt", std::process::id()));
    std::fs::write(
        &p,
        "unknown:keep\nao:false\nparticles:255\nvsync:nonsense\nchunk_uploads:0\n",
    )?;
    let mut s = Settings::load(&p);
    assert_eq!(s.cloud_height, 108);
    assert!(!s.smooth_lighting);
    assert!(!s.vsync);
    assert!(s.debug_watermark);
    assert_eq!(s.particles, 2);
    assert_eq!(s.chunk_uploads, 1);
    for setting in Setting::GENERAL
        .into_iter()
        .chain(Setting::VIDEO)
        .chain(Setting::PERFORMANCE)
        .chain(Setting::DETAIL)
        .chain(Setting::OXIDE)
        .chain(Setting::MULTIPLAYER)
    {
        s.change(setting);
    }
    s.set_slider(Setting::CloudHeight, -1.);
    assert_eq!(s.cloud_height, 108);
    s.set_slider(Setting::CloudHeight, 2.);
    assert_eq!(s.cloud_height, 256);
    s.set_slider(Setting::CloudHeight, 0.5);
    assert_eq!(s.cloud_height, 182);
    assert_eq!(s.slider(Setting::CloudHeight), Some(0.5));
    s.bind(0, KeyCode::KeyS);
    assert_eq!(s.bindings[1], KeyCode::KeyW);
    s.texture_pack = "/test/a: b.zip".into();
    s.save(&p)?;
    assert_eq!(Settings::load(&p), s);
    assert!(std::fs::read_to_string(&p)?.contains("unknown:keep"));
    std::fs::write(&p, "cloud_height:9999\n")?;
    assert_eq!(Settings::load(&p).cloud_height, 256);
    std::fs::write(&p, "cloud_height:64\n")?;
    assert_eq!(Settings::load(&p).cloud_height, 108);
    std::fs::remove_file(p)?;
    Ok(())
}

#[test]
fn item_tooltips_are_a_choice_that_is_kept() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "oxide-item-tooltips-options-{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut options = Settings::load(&path);
    // Beta's own until the other is chosen, on Oxide Settings.
    assert!(!options.modern_tooltips);
    assert_eq!(
        options.label(Setting::ItemTooltips),
        "Item Tooltips: Classic"
    );
    assert!(Setting::OXIDE.contains(&Setting::ItemTooltips));
    options.change(Setting::ItemTooltips);
    assert_eq!(
        options.label(Setting::ItemTooltips),
        "Item Tooltips: Modern"
    );
    options.save(&path)?;
    assert!(Settings::load(&path).modern_tooltips);
    options.change(Setting::ItemTooltips);
    options.save(&path)?;
    assert!(!Settings::load(&path).modern_tooltips);
    std::fs::remove_file(&path)?;
    Ok(())
}

#[test]
fn creative_menu_is_a_choice_that_is_kept() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "oxide-creative-menu-options-{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut options = Settings::load(&path);
    // Release 1.6.4's until 1.0's is chosen, on Oxide Settings.
    assert!(!options.classic_creative);
    assert_eq!(options.label(Setting::CreativeMenu), "Creative Menu: 1.6.4");
    assert!(Setting::OXIDE.contains(&Setting::CreativeMenu));
    options.change(Setting::CreativeMenu);
    assert_eq!(options.label(Setting::CreativeMenu), "Creative Menu: 1.0");
    options.save(&path)?;
    assert!(Settings::load(&path).classic_creative);
    options.change(Setting::CreativeMenu);
    options.save(&path)?;
    assert!(!Settings::load(&path).classic_creative);
    std::fs::remove_file(&path)?;
    Ok(())
}

#[test]
fn raytraced_audio_is_a_choice_that_is_kept() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "oxide-raytraced-audio-options-{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut options = Settings::load(&path);
    // Beta's own sound until it is chosen, on Oxide Settings.
    assert!(!options.raytraced_audio);
    assert_eq!(
        options.label(Setting::RaytracedAudio),
        "Raytraced Audio: OFF"
    );
    assert_eq!(
        options.audio_tuning(),
        crate::acoustics::Tuning {
            muffling: 2.,
            echoes: 1.,
            reverb: 2.,
            length: 2.,
        },
        "until chosen"
    );
    for (setting, at, label) in [
        (Setting::RaytracedEchoes, 1., "Echoes: 400%"),
        (Setting::RaytracedReverb, 0., "Reverb: OFF"),
        (Setting::RaytracedLength, 0., "Reverb Length: 50%"),
        (Setting::RaytracedMuffling, 0.75, "Muffling: 150%"),
    ] {
        let before = options.slider(setting).unwrap();
        let label_before = options.label(setting);
        options.set_slider(setting, before);
        assert_eq!(options.label(setting), label_before);
        options.set_slider(setting, at);
        assert_eq!(options.label(setting), label);
        assert_eq!(options.slider(setting), Some(at));
    }
    options.change(Setting::RaytracedAudio);
    assert_eq!(
        options.label(Setting::RaytracedAudio),
        "Raytraced Audio: ON"
    );
    options.save(&path)?;
    assert!(Settings::load(&path).raytraced_audio);
    assert_eq!(Settings::load(&path).audio_tuning(), options.audio_tuning());
    options.change(Setting::RaytracedAudio);
    options.save(&path)?;
    assert!(!Settings::load(&path).raytraced_audio);
    std::fs::remove_file(&path)?;
    Ok(())
}

#[test]
fn dropped_items_are_a_choice_that_is_kept() -> Result<()> {
    let path = std::env::temp_dir().join(format!(
        "oxide-dropped-items-options-{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut options = Settings::load(&path);
    // Beta's flat sprites until release 1.12's are chosen, on Oxide Settings.
    assert!(!options.dropped_items_3d);
    assert_eq!(options.label(Setting::DroppedItems), "Dropped Items: Flat");
    assert!(Setting::OXIDE.contains(&Setting::DroppedItems));
    options.change(Setting::DroppedItems);
    assert_eq!(options.label(Setting::DroppedItems), "Dropped Items: 3D");
    options.save(&path)?;
    assert!(Settings::load(&path).dropped_items_3d);
    options.change(Setting::DroppedItems);
    options.save(&path)?;
    assert!(!Settings::load(&path).dropped_items_3d);
    std::fs::remove_file(&path)?;
    Ok(())
}

#[test]
fn volumes_are_kept_and_taken_over_from_the_two_sliders() {
    use Category::*;
    let dir = std::env::temp_dir().join(format!("oxide-volumes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("options.txt");
    let mut options = Settings::default();
    for (i, category) in Category::ALL.into_iter().enumerate() {
        options.set_slider(Setting::Volume(category), i as f32 / 10.);
    }
    options.save(&path).unwrap();
    assert_eq!(
        Settings::load(&path).volumes,
        [0, 10, 20, 30, 40, 50, 60, 70, 80]
    );
    // As loud as it was: the master volume times the category's.
    for ([music, sound], [master, under_music, under_sound]) in [
        ([100, 100], [100, 100, 100]),
        ([100, 40], [100, 100, 40]),
        ([0, 50], [50, 0, 100]),
        ([25, 50], [50, 50, 100]),
        ([0, 0], [0, 100, 100]),
    ] {
        let values = [("music", music), ("sound", sound)]
            .map(|(key, value): (&str, u8)| (key.to_owned(), value.to_string()))
            .into();
        let volumes = read_volumes(&values);
        assert_eq!(volumes[Master as usize], master);
        assert_eq!(volumes[Music as usize], under_music);
        for category in [Records, Weather, Blocks, Hostile, Neutral, Players, Ambient] {
            assert_eq!(volumes[category as usize], under_sound);
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_username_typed_is_kept_and_a_bad_one_is_not() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-username-{}.txt", std::process::id()));
    let settings = Settings {
        username: "Player_173".into(),
        ..Settings::default()
    };
    assert!(Settings::default().username.is_empty());
    settings.save(&path)?;
    assert_eq!(Settings::load(&path).username, "Player_173");
    for bad in ["", "two words", "12345678901234567"] {
        std::fs::write(&path, format!("username:{bad}\n"))?;
        assert_eq!(Settings::load(&path).username, "");
    }
    std::fs::remove_file(&path)?;
    Ok(())
}

/// The command, function and hotbar keys can be bound too. In a file saved before they could,
/// each is where it was, but for one the player had given to another action, which keeps it.
#[test]
fn fixed_keys_bind_and_migrate() -> Result<()> {
    use crate::settings::{
        COMMAND_BINDING, CONTROLS, DEBUG_BINDING, HIDE_HUD_BINDING, HOTBAR_BINDINGS, ORBIT_BINDING,
        SCREENSHOT_BINDING,
    };
    let path = std::env::temp_dir().join(format!("oxide-fixed-keys-{}.txt", std::process::id()));
    let load = |text: &str| -> Result<Settings> {
        std::fs::write(&path, text)?;
        let options = Settings::load(&path);
        let unique: std::collections::HashSet<_> = options.bindings.iter().collect();
        assert_eq!(
            unique.len(),
            CONTROLS.len(),
            "{text}: two actions share a key"
        );
        Ok(options)
    };
    let old = load("oxide_flight_bindings:true\nkey_8:KeyT\n")?;
    assert_eq!(old.bindings, Settings::default().bindings);
    for (key, command) in [
        (KeyCode::Slash, KeyCode::Slash),
        (KeyCode::F3, KeyCode::F3),
        (KeyCode::Digit5, KeyCode::Digit5),
    ] {
        assert_eq!(old.command_key(key), Some(command));
    }
    // Zoom was on 5 and Drop on the slash.
    let old = load("oxide_flight_bindings:true\nkey_7:Slash\nkey_12:Digit5\n")?;
    assert_eq!(old.command_key(KeyCode::Slash), Some(KeyCode::KeyQ));
    assert_eq!(old.command_key(KeyCode::Digit5), Some(KeyCode::ControlLeft));
    assert_ne!(old.bindings[COMMAND_BINDING], KeyCode::Slash);
    assert_eq!(old.bindings[HOTBAR_BINDINGS.start + 5], KeyCode::Digit6);
    // Hide HUD was on F6 before the 360 camera came to have it.
    let old = load("oxide_flight_bindings:true\nkey_22:F6\n")?;
    assert_eq!(old.command_key(KeyCode::F6), Some(KeyCode::F1));
    assert_ne!(old.bindings[ORBIT_BINDING], KeyCode::F6);
    assert_eq!(
        old.command_key(old.bindings[ORBIT_BINDING]),
        Some(KeyCode::F6)
    );
    // Bound anew, and kept; the old keys then do nothing.
    let mut options = Settings::default();
    options.bind(COMMAND_BINDING, KeyCode::Period);
    options.bind(SCREENSHOT_BINDING, KeyCode::F12);
    options.bind(HOTBAR_BINDINGS.start, KeyCode::KeyJ);
    // Two that change places.
    options.bind(DEBUG_BINDING, KeyCode::F1);
    options.save(&path)?;
    let saved = load(&std::fs::read_to_string(&path)?)?;
    assert_eq!(saved.bindings, options.bindings);
    assert_eq!(saved.command_key(KeyCode::Period), Some(KeyCode::Slash));
    assert_eq!(saved.command_key(KeyCode::F12), Some(KeyCode::F2));
    assert_eq!(saved.command_key(KeyCode::KeyJ), Some(KeyCode::Digit1));
    assert_eq!(saved.command_key(KeyCode::F1), Some(KeyCode::F3));
    assert_eq!(saved.bindings[HIDE_HUD_BINDING], KeyCode::F3);
    for gone in [KeyCode::Slash, KeyCode::F2, KeyCode::Digit1] {
        assert_eq!(saved.command_key(gone), None);
    }
    std::fs::remove_file(path)?;
    Ok(())
}
#[test]
fn playing_with_friends_is_kept() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-p2p-options-{}.txt", std::process::id()));
    let mut options = Settings::default();
    assert!(options.p2p_relay.is_empty() && options.p2p_direct && !options.p2p_warned);
    options.p2p_relay = "relay.example:25571".into();
    options.p2p_direct = false;
    options.p2p_warned = true;
    options.save(&path)?;
    let saved = Settings::load(&path);
    assert_eq!(saved.p2p_relay, "relay.example:25571");
    assert!(!saved.p2p_direct && saved.p2p_warned);
    // An edited file gives no more than an address could be.
    let long = "r".repeat(300);
    std::fs::write(
        &path,
        format!("p2p_relay:\" a b{long}\"\np2p_direct:maybe\n"),
    )?;
    let edited = Settings::load(&path);
    assert!(edited.p2p_relay.starts_with("abrr") && edited.p2p_relay.len() == RELAY_LENGTH);
    assert!(edited.p2p_direct && !edited.p2p_warned);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn emote_shortcuts_round_trip_and_yield_to_game_controls() -> Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-emote-keys-{}.txt", std::process::id()));
    let mut options = Settings::default();
    options.emote_keys.insert("wave".into(), "KeyK".into());
    options
        .emote_keys
        .insert("custom:bow".into(), "KeyJ".into());
    options.save(&path)?;
    let mut restored = Settings::load(&path);
    assert_eq!(restored, options);
    assert_eq!(restored.emote_for_key(KeyCode::KeyK), Some("wave"));
    restored.bind(0, KeyCode::KeyK);
    assert_eq!(restored.emote_for_key(KeyCode::KeyK), None);
    assert!(
        restored
            .emote_key_conflict(KeyCode::KeyK)
            .unwrap()
            .contains("Forward")
    );
    std::fs::write(
        &path,
        "emote_keys:{\"wave\":\"UnknownKey\",\"clap\":\"KeyJ\"}\n",
    )?;
    let restored = Settings::load(&path);
    assert_eq!(restored.emote_keys.len(), 1);
    assert_eq!(restored.emote_for_key(KeyCode::KeyJ), Some("clap"));
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn front_view_has_a_mouse_direction_of_its_own() -> Result<()> {
    use crate::camera::Perspective::{FirstPerson, Front, Rear};
    let path = std::env::temp_dir().join(format!(
        "oxide-front-mouse-options-{}.txt",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut options = Settings::load(&path);
    let directions =
        |options: &Settings| [FirstPerson, Rear, Front].map(|view| options.look_direction(view));
    assert_eq!(directions(&options), [1., 1., 1.]);
    options.change(Setting::InvertFrontMouse);
    assert_eq!(directions(&options), [1., 1., -1.]);
    options.change(Setting::InvertMouse);
    assert_eq!(directions(&options), [-1., -1., 1.]);
    options.save(&path)?;
    assert_eq!(directions(&Settings::load(&path)), [-1., -1., 1.]);
    std::fs::remove_file(&path)?;
    Ok(())
}
