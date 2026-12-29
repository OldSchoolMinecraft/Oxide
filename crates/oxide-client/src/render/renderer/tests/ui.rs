//! Menus, chat, the HUD and container screens.

use super::*;

#[test]
#[ignore = "GPU: captures original, custom PNG and editable stone title logos"]
fn main_menu_logo_choices() -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        settings::MenuLogo,
    };
    let atlas = Atlas::load(None, false)?;
    assert_eq!(atlas.ui.layers.len(), 24);
    assert_eq!(
        atlas.ui.layers[23].dimensions(),
        atlas.ui.layers[0].dimensions()
    );
    let size = (640, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let mut gui = Gui::new(true);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/menu-logos");
    std::fs::create_dir_all(&dir)?;
    let mut captures = Vec::new();
    for (choice, name) in [
        (MenuLogo::Original, "original"),
        (MenuLogo::Classic, "classic-oxide"),
        (MenuLogo::Oxide, "oxide-png"),
    ] {
        gui.options.menu_logo = choice;
        renderer.replace_ui(
            &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        let pixels = renderer.capture_image()?;
        assert!(
            pixels
                .enumerate_pixels()
                .filter(|(_, y, p)| *y > 60 && *y < 140 && p[0] > 100 && p[1] > 90 && p[2] > 80)
                .count()
                > 500,
            "{name} must have visible title artwork"
        );
        pixels.save(dir.join(format!("{name}.png")))?;
        captures.push(pixels);
    }
    assert_ne!(captures[0], captures[1]);
    assert_ne!(captures[1], captures[2]);
    gui.options.classic_logo_text = "Minecraft".into();
    gui.options.menu_logo = MenuLogo::Classic;
    renderer.replace_ui(
        &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer
        .capture_image()?
        .save(dir.join("classic-minecraft.png"))?;
    gui.options.classic_logo_text = "Oxide 173!".into();
    gui.options.menu_logo = MenuLogo::Classic;
    renderer.replace_ui(
        &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    let custom = renderer.capture_image()?;
    assert_ne!(custom, captures[1]);
    custom.save(dir.join("classic-custom.png"))?;
    gui.screen = Screen::OxideSettings;
    renderer.replace_ui(
        &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.capture_image()?.save(dir.join("settings.png"))?;
    gui.edit_logo_text();
    renderer.replace_ui(
        &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer
        .capture_image()?
        .save(dir.join("text-editor.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: captures the title screen's Mods button and the Mods screen"]
fn mods_screen_renders() -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        menus::ModRow,
    };
    let atlas = Atlas::load(None, false)?;
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mods-screen");
    std::fs::create_dir_all(&dir)?;
    let mut gui = Gui::new(true);
    let mut capture = |gui: &Gui, name: &str| -> Result<image::RgbaImage> {
        renderer.replace_ui(
            &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        let pixels = renderer.capture_image()?;
        pixels.save(dir.join(format!("{name}.png")))?;
        Ok(pixels)
    };
    let title = capture(&gui, "title")?;
    gui.screen = Screen::Mods;
    let empty = capture(&gui, "empty")?;
    assert_ne!(title, empty);
    let row = |id: &str, name: &str, version: &str, description: &str| ModRow {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        description: description.into(),
        detail: id.into(),
        on: true,
        usable: true,
        ..ModRow::default()
    };
    gui.mods = vec![
        row(
            "toggle-sneak",
            "ToggleSneak",
            "1.1.1",
            "A key that turns sneaking on and off.",
        ),
        ModRow {
            on: false,
            ..row(
                "compass",
                "Compass Strip",
                "0.3.0",
                "A compass across the top of the screen, with a much longer description \
                 than the row has room for.",
            )
        },
        ModRow {
            on: false,
            failed: true,
            detail: "Stopped: too many errors: main.luau:12: attempt to index nil".into(),
            ..row("clock", "Clock", "2.0.0", "The time of day on the HUD.")
        },
        ModRow {
            on: false,
            usable: false,
            failed: true,
            detail: "Not loaded: mod.json is not JSON".into(),
            ..row("broken", "broken", "", "")
        },
    ];
    let listed = capture(&gui, "listed")?;
    assert_ne!(empty, listed);
    // Two ticked, one of them on and one off: both buttons are live.
    gui.mods[0].checked = true;
    gui.mods[1].checked = true;
    let ticked = capture(&gui, "ticked")?;
    assert_ne!(listed, ticked);
    for row in gui.mods.iter_mut().filter(|row| row.usable) {
        row.checked = true;
    }
    gui.mods_notice = "Compass Strip cannot run: it needs the mod osm.core".into();
    assert_ne!(ticked, capture(&gui, "all-ticked")?);
    Ok(())
}

#[test]
#[ignore = "GPU: captures the screens for playing with friends, empty and full"]
fn friends_screens_render() -> Result<()> {
    use crate::gui::{
        Friends, Gui, Screen,
        friends::{GuestRow, Hosting, Joining},
    };
    let atlas = Atlas::load(None, false)?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/friends");
    std::fs::create_dir_all(&dir)?;
    let long = "The connection to the relay was lost and could not be made again ".repeat(8);
    let why = "Your router is behind another one, often your provider's, and cannot open a way in.";
    let hosting = |guests: i32, waiting: usize| Hosting {
        status: "Your world is open".into(),
        invite_ready: true,
        shut: (waiting == 0).then(|| why.into()),
        guests: (0..guests)
            .map(|i| GuestRow {
                id: i + 2,
                name: [
                    "Bob",
                    "A_Sixteen_Letter",
                    "W_Wide_MMMMMMMMMMMMMMMMMMMMMMMMMMMMMM",
                ][i as usize % 3]
                    .into(),
                detail: "Direct, 24 ms".into(),
            })
            .collect(),
        waiting: vec!["Knocker_Number".into(); waiting],
    };
    let mods = |count: usize, world: &str| Joining::Mods {
        world: world.into(),
        mods: (0..count)
            .map(|i| {
                let name = [
                    "BuildCraft",
                    "A mod with a name much longer than its row has room for",
                ];
                (name[i % 2].into(), format!("1.0.{i}, 90 KB"))
            })
            .collect(),
    };
    let progress = |fraction| Joining::Progress {
        title: "Joining Alex's world".into(),
        detail: "Getting mod 2 of 5: BuildCraft".into(),
        fraction,
    };
    let host = |hosting| {
        let mut friends = Friends::default();
        friends.hosting = Some(hosting);
        friends
    };
    let join = |joining| {
        let mut friends = Friends::default();
        friends.joining = Some(joining);
        friends
    };
    let mut invited = Friends::default();
    invited.invite = format!("OXP1-{}", "Ab9_WmQ".repeat(40));
    let mut relayed = Friends::default();
    relayed.invite = invited.invite.clone();
    relayed.by = Some("relay.example.org:25571".into());
    let mut states: Vec<(&str, Screen, Friends)> = vec![
        ("pause", Screen::Pause, Friends::default()),
        ("pause-hosting", Screen::Pause, host(hosting(2, 0))),
        ("multiplayer", Screen::Multiplayer, Friends::default()),
        ("direct-connect", Screen::DirectConnect, Friends::default()),
        ("warning", Screen::P2pWarning, Friends::default()),
        ("host-form", Screen::HostGame, Friends::default()),
        ("host-0", Screen::HostGame, host(hosting(0, 0))),
        ("host-3", Screen::HostGame, host(hosting(3, 1))),
        ("host-16", Screen::HostGame, host(hosting(16, 9))),
        ("connection", Screen::FriendsConnection, Friends::default()),
        ("join-empty", Screen::JoinFriend, Friends::default()),
        ("join", Screen::JoinFriend, invited),
        ("join-relayed", Screen::JoinFriend, relayed),
        ("progress", Screen::JoinProgress, join(progress(None))),
        (
            "progress-bar",
            Screen::JoinProgress,
            join(progress(Some(0.4))),
        ),
        ("mods-2", Screen::ModConsent, join(mods(2, "Alex's world"))),
        ("mods-64", Screen::ModConsent, join(mods(64, &long))),
    ];
    for size in [(320, 240), (960, 720), (1920, 1080)] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
        let mut gui = Gui::new(true);
        gui.pause(true);
        gui.options.p2p_direct = size.0 != 1920;
        let mut last = None;
        for (name, screen, friends) in &mut states {
            for notice in ["", long.as_str()] {
                if !notice.is_empty() && !screen.is_friends() {
                    continue;
                }
                gui.screen = *screen;
                friends.notice = notice.into();
                friends.returns = Some(Screen::Pause);
                std::mem::swap(&mut gui.friends, friends);
                gui.focus(false);
                renderer.replace_ui(
                    &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
                    true,
                );
                std::mem::swap(&mut gui.friends, friends);
                let pixels = renderer.capture_image()?;
                let red = if notice.is_empty() { "" } else { "-notice" };
                pixels.save(dir.join(format!("{}-{name}{red}.png", size.0)))?;
                assert_ne!(
                    last.as_ref(),
                    Some(&pixels),
                    "{name}{red} shows nothing new"
                );
                last = Some(pixels);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: captures underlined chat links and external website confirmation"]
fn chat_links_and_warning_render() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let camera = Camera::new(&crate::terrain::Terrain::empty());
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.update_camera(&camera);
    let mut gui = crate::gui::Gui::new(false);
    gui.open_chat(false);
    let chat = std::collections::VecDeque::from([(
        "Visit https://example.com/community for details".to_owned(),
        std::time::Instant::now(),
    )]);
    renderer.replace_ui(
        &gui.build((640, 480), [0.; 2], &atlas.ui.glyph_widths, Some(&chat)),
        true,
    );
    let links = renderer.capture_image()?;
    gui.options.chat_scale = 50;
    renderer.replace_ui(
        &gui.build((640, 480), [0.; 2], &atlas.ui.glyph_widths, Some(&chat)),
        true,
    );
    let compact = renderer.capture_image()?;
    assert_ne!(links, compact, "Chat Scale did not change rendered chat");
    gui.options.chat_scale = 100;
    gui.pending_link = Some("https://example.com/community".into());
    renderer.replace_ui(
        &gui.build((640, 480), [0.; 2], &atlas.ui.glyph_widths, Some(&chat)),
        true,
    );
    let warning = renderer.capture_image()?;
    assert_ne!(links, warning);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/chat-links");
    std::fs::create_dir_all(&dir)?;
    links.save(dir.join("links.png"))?;
    compact.save(dir.join("links-50-percent.png"))?;
    warning.save(dir.join("external-warning.png"))?;
    gui.pending_link = None;
    gui.text("Oxide chat");
    gui.select_all();
    renderer.replace_ui(
        &gui.build((640, 480), [0.; 2], &atlas.ui.glyph_widths, Some(&chat)),
        true,
    );
    let selection = renderer.capture_image()?;
    assert!(selection.get_pixel(64, 453)[0] > links.get_pixel(64, 453)[0]);
    selection.save(dir.join("selection.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: captures narrow and odd-sized menu text and small block items"]
fn small_item_models_and_resized_menu_text() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/small-bug-parity");
    std::fs::create_dir_all(&dir)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let gui = crate::gui::Gui::new(true);
    let camera = Camera::new(&crate::terrain::Terrain::empty());
    for size in [(320, 240), (641, 481), (853, 480), (960, 720), (1281, 961)] {
        renderer.resize(size.0, size.1);
        renderer.update_camera(&camera);
        let menu = gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None);
        renderer.replace_ui(&menu, true);
        renderer
            .capture_image()?
            .save(dir.join(format!("menu-{}x{}.png", size.0, size.1)))?;
    }
    renderer.resize(640, 480);
    renderer.update_camera(&camera);
    let mut builder = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 3.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    builder.solid([0., 0., 214., 160.], [0.15; 3]);
    for (i, id) in [53, 67, 77, 78].into_iter().enumerate() {
        builder.item(
            crate::inventory::ItemStack {
                id,
                count: 1,
                damage: 0,
            },
            20. + i as f32 * 44.,
            40.,
        );
    }
    renderer.replace_ui(&builder.mesh, true);
    renderer
        .capture_image()?
        .save(dir.join("inventory-stairs-button-snow.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: verifies chat occlusion by containers and world shadow blending"]
fn chat_layers_and_shadows_render() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        gui::{Gui, Screen},
        hud::Hud,
        inventory::Inventory,
    };
    use glam::{DVec3, IVec3, Vec3};
    use std::{collections::VecDeque, time::Instant};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/chat-shadows");
    std::fs::create_dir_all(&dir)?;
    let atlas = vanilla_test_atlas()?;
    let mut terrain = crate::terrain::Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 0, z), crate::block::STONE, 0);
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 7., 12.), Vec3::new(8., 1., 8.));
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (960, 720),
    ))?;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);
    let bare = renderer.capture_image()?;
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(90),
            position: DVec3::new(8., 1., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let shadow = crate::entity_shadows::build(&entities, &terrain, now, origin, origin);
    assert!(!shadow.indices.is_empty());
    renderer.replace_shadows(&shadow);
    let shaded = renderer.capture_image()?;
    assert_ne!(bare, shaded, "Shadow did not blend onto the floor");
    let darker = bare
        .pixels()
        .zip(shaded.pixels())
        .filter(|(a, b)| b[0] < a[0])
        .count();
    assert!(darker > 100, "Only {darker} shadow pixels");
    bare.save(dir.join("floor.png"))?;
    shaded.save(dir.join("shadow.png"))?;
    renderer.replace_shadows(&Mesh::default());

    // Exercise the live path with actual models present, including players.
    for (name, kind) in [
        ("player", Kind::Player("ShadowTest".into())),
        ("zombie", Kind::Mob(54)),
        ("cow", Kind::Mob(92)),
        ("spider", Kind::Mob(52)),
    ] {
        entities.apply(
            Update::Spawn {
                id: 1,
                kind,
                position: DVec3::new(8., 1., 8.),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        let model = crate::entity_mesh::build_visible_world(
            &entities,
            now,
            0.,
            Some(&terrain),
            &camera,
            (960, 720),
            1.,
            None,
        )
        .0;
        renderer.replace_relative_entities(&model, origin);
        renderer.replace_shadows(&Mesh::default());
        let unshadowed = renderer.capture_image()?;
        let shadow = crate::entity_shadows::build(&entities, &terrain, now, origin, origin);
        renderer.replace_shadows(&shadow);
        let shadowed = renderer.capture_image()?;
        let darker = unshadowed
            .pixels()
            .zip(shadowed.pixels())
            .filter(|(a, b)| b[0] < a[0])
            .count();
        assert!(darker > 50, "{name}: only {darker} visible shadow pixels");
        shadowed.save(dir.join(format!("{name}-shadow.png")))?;
    }
    let mut local = Entities::default();
    let mut local_camera = Camera::new(&terrain);
    for (name, lift) in [
        ("local-grounded", 0.),
        ("local-jumping", 0.25),
        ("local-landed", 0.),
    ] {
        let player = crate::player::Player::new(DVec3::new(8., 1. + lift, 8.));
        local_camera.set_position(player.eye());
        local.update_local("Local", local_camera.network_pose(), false, now);
        let model = crate::entity_mesh::build_visible_world(
            &local,
            now,
            0.,
            Some(&terrain),
            &camera,
            (960, 720),
            1.,
            None,
        )
        .0;
        renderer.replace_relative_entities(&model, origin);
        renderer.replace_shadows(&Mesh::default());
        let unshadowed = renderer.capture_image()?;
        renderer.replace_shadows(&crate::entity_shadows::build(
            &local,
            &terrain,
            now,
            origin,
            local_camera.precise_position(),
        ));
        let shadowed = renderer.capture_image()?;
        let darker = unshadowed
            .pixels()
            .zip(shadowed.pixels())
            .filter(|(a, b)| b[0] < a[0])
            .count();
        assert!(darker > 50, "{name}: only {darker} visible shadow pixels");
        shadowed.save(dir.join(format!("{name}-shadow.png")))?;
    }
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.replace_shadows(&Mesh::default());

    let mut inventory = Inventory::default();
    let hud = Hud::new(20);
    let mut gui = Gui::new(false);
    gui.screen = Screen::Game;
    let chat = VecDeque::from([(
        "MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMM".into(),
        // Earlier shadow captures can exceed chat's lifetime on a busy GPU.
        Instant::now(),
    )]);
    inventory.open_player();
    let compose = |chat: Option<&VecDeque<(String, Instant)>>| {
        let (mut base, _, window) =
            hud.build_layers(&inventory, (960, 720), &atlas.ui.glyph_widths, None);
        let (messages, screen) =
            gui.build_layers((960, 720), [0.; 2], &atlas.ui.glyph_widths, chat, None);
        base.append(messages);
        base.append(screen);
        base.append(window);
        base
    };
    renderer.replace_ui(&compose(None), true);
    let no_chat = renderer.capture_image()?;
    renderer.replace_ui(&compose(Some(&chat)), true);
    let with_chat = renderer.capture_image()?;
    assert_ne!(
        no_chat, with_chat,
        "Chat did not render behind the container"
    );
    // At scale 3 the message crosses the lower opaque inventory panel.
    for y in 575..597 {
        for x in 225..735 {
            assert_eq!(
                no_chat.get_pixel(x, y),
                with_chat.get_pixel(x, y),
                "Chat covered inventory at {x},{y}"
            );
        }
    }
    with_chat.save(dir.join("inventory-over-chat.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: captures slot rendering, modal hands, sliders, F3 and slime/squid models"]
fn requested_vanilla_ui_and_mob_regressions() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        first_person::FirstPerson,
        gui::{Gui, Screen},
        hud::Hud,
        inventory::{Inventory, ItemStack},
    };
    use glam::{DVec3, Vec3};
    use std::time::{Duration, Instant};
    let atlas = vanilla_test_atlas()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/vanilla-parity");
    std::fs::create_dir_all(&dir)?;
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 720)))?;
    let mut inventory = Inventory::default();
    for (i, id) in [33, 29, 69, 76, 75, 30, 44, 53, 85].into_iter().enumerate() {
        inventory.slots[9 + i] = Some(ItemStack {
            id,
            count: 64,
            damage: 0,
        });
        inventory.slots[36 + i] = Some(ItemStack {
            id,
            count: 64,
            damage: 0,
        });
    }
    let hand = FirstPerson::default();
    let mut hud = Hud::new(20);
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    let hand_count = renderer.hand.count;
    assert!(hand_count > 0);
    inventory.open_player();
    hud.cursor = [242., 365.];
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    let (ui, _) = hud.build(&inventory, (960, 720), &atlas.ui.glyph_widths, None);
    renderer.replace_ui(&ui, true);
    assert_eq!(
        renderer.hand.count, hand_count,
        "Container cleared the hand"
    );
    renderer.snapshot(&camera, &dir.join("inventory.png"))?;
    inventory.window = None;
    let mut gui = Gui::new(false);
    for (screen, name) in [
        (Screen::Chat, "chat"),
        (Screen::Pause, "pause"),
        (Screen::Options, "options"),
        (Screen::SoundSettings, "sound-settings"),
        (Screen::RaytracedAudio, "raytraced-audio"),
        (Screen::OxideSettings, "oxide-settings"),
        (Screen::MultiplayerSettings, "multiplayer-settings"),
        (Screen::Controls, "controls"),
        (Screen::VideoSettings, "video-settings"),
        (Screen::Performance, "performance"),
        (Screen::Detail, "distance-and-detail"),
    ] {
        gui.screen = screen;
        gui.options_parent = Screen::Pause;
        renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
        let (mut ui, _) = hud.build(&inventory, (960, 720), &atlas.ui.glyph_widths, None);
        ui.append(gui.build((960, 720), [155., 140.], &atlas.ui.glyph_widths, None));
        renderer.replace_ui(&ui, true);
        assert_eq!(
            renderer.hand.count, hand_count,
            "Modal {screen:?} cleared the hand"
        );
        renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
    }
    gui.screen = Screen::Controls;
    gui.more_controls = true;
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("controls-more.png"))?;
    gui.screen = Screen::VideoSettings;
    gui.options.change(crate::settings::Setting::Renderer);
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("video-restart-required.png"))?;
    gui.graphics_backend_override = Some(GraphicsBackend::Vulkan);
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("video-launch-override.png"))?;
    gui.graphics_backend_override = None;
    gui.screen = Screen::MultiplayerSettings;
    for (busy, notice, name) in [
        (true, "Clearing skin/cloak cache...", "cache-clearing"),
        (false, "Skin/cloak cache cleared.", "cache-cleared"),
    ] {
        gui.appearance_cache_busy = busy;
        gui.appearance_cache_notice = notice.into();
        renderer.replace_ui(
            &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
    }
    gui.login_server = "example.test:25565".into();
    gui.login_username = "Player".into();
    for (screen, name) in [
        (Screen::SaveLogin, "save-login-prompt"),
        (Screen::LoginSettings, "auto-login-settings"),
    ] {
        gui.screen = screen;
        gui.input = "synthetic-example".into();
        gui.login_saved = true;
        gui.login_enabled = true;
        renderer.replace_ui(
            &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
    }
    hud.show_debug = true;
    hud.debug.set_adapter(renderer.adapter_info());
    let mut meter = crate::frame_metrics::FrameMeter::default();
    for _ in 0..512 {
        meter.observe(1. / 60.);
        hud.debug.update(
            1. / 60.,
            1.,
            &mut meter,
            renderer.stats,
            camera.network_pose(),
            [0, 0],
            (true, 0),
        );
    }
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.snapshot(&camera, &dir.join("f3.png"))?;
    hud.debug.hide_watermark = true;
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    renderer.snapshot(&camera, &dir.join("f3-no-watermark.png"))?;
    renderer.replace_ui(&Mesh::default(), true);
    renderer.hand.count = 0;
    let now = Instant::now();
    for (kind, label) in [(55, "slime"), (94, "squid")] {
        let mut entities = Entities::default();
        let mut metadata = crate::entities::Metadata::new();
        metadata.insert(16, 2);
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(kind),
                position: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
                metadata,
            },
            now,
        )?;
        camera.look_at(Vec3::new(3., 2., -4.), Vec3::new(0., 0.5, 0.));
        let mut pictures = Vec::new();
        for tick in [1, 12, 25] {
            let time = now + Duration::from_millis(tick * 50);
            entities.advance(time, &terrain);
            let origin = camera.precise_position();
            let mesh = crate::entity_mesh::build_world(&entities, time, 0., None, origin);
            assert!(mesh.vertices.len() >= if kind == 55 { 120 } else { 216 });
            if kind == 55 {
                assert!(mesh.vertices.iter().any(|v| v.mode == 35.));
            }
            renderer.replace_relative_entities(&mesh, origin);
            renderer.update_camera(&camera);
            let picture = renderer.capture_image()?;
            if kind == 55 {
                let green = picture
                    .pixels()
                    .filter(|p| f32::from(p[1]) > f32::from(p[0]) * 1.2 + 20. && p[1] > p[2])
                    .count();
                assert!(
                    green > 500,
                    "Slime skin/shell sampled the wrong texture ({green} green pixels)"
                );
            }
            picture.save(dir.join(format!("{label}-{tick}.png")))?;
            pictures.push(picture);
        }
        if kind == 94 {
            assert_ne!(pictures[0], pictures[1], "Squid animation is frozen");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU and Beta textures; captures the world, statistics and achievement screens"]
fn statistics_screens_render() -> Result<()> {
    use crate::gui::{Gui, Screen};
    use crate::menus;
    let atlas = Atlas::load(None, false)?;
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/menus");
    std::fs::create_dir_all(&dir)?;
    let mut shoot = |gui: &Gui, cursor: [f32; 2], name: &str| -> Result<image::RgbaImage> {
        let mesh = gui.build(size, cursor, &atlas.ui.glyph_widths, None);
        renderer.replace_ui(&mesh, true);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        Ok(image)
    };
    let mut gui = Gui::new(true);
    gui.world_rows = (1..=6)
        .map(|i| menus::WorldRow {
            name: format!("World number {i}"),
            detail: format!("World{i} (11/12/26 1:0{i} AM, {i}.5 MB)"),
        })
        .collect();
    gui.screen = Screen::Singleplayer;
    gui.selected = Some(1);
    let worlds = shoot(&gui, [0.; 2], "select-world")?;
    gui.world_rows.truncate(1);
    gui.selected = None;
    let one = shoot(&gui, [0.; 2], "select-world-one")?;
    assert_ne!(worlds, one);
    gui.screen = Screen::CreateWorld;
    gui.focus(true);
    shoot(&gui, [0.; 2], "create-world")?;
    gui.screen = Screen::RenameWorld;
    shoot(&gui, [0.; 2], "rename-world")?;
    gui.screen = Screen::DeleteWorld;
    gui.selected = Some(0);
    shoot(&gui, [0.; 2], "delete-world")?;
    let mut values = std::collections::BTreeMap::new();
    for (id, value) in [
        (1000, 12),
        (1100, 20 * 60 * 95),
        (2000, 1_234_567),
        (2010, 4321),
    ] {
        values.insert(id, value);
    }
    for (block, mined) in [(1, 640), (3, 91), (4, 12), (12, 30), (17, 44), (86, 2)] {
        values.insert(menus::MINED + block, mined);
    }
    for (item, used) in [(270, 120), (274, 55), (268, 9), (297, 3), (261, 77)] {
        values.insert(16908288 + item, used);
        values.insert(16842752 + item, 1);
    }
    values.insert(16973824 + 270, 2);
    gui.stats = menus::Stats::new(&values);
    gui.screen = Screen::Statistics;
    let general = shoot(&gui, [0.; 2], "statistics-general")?;
    gui.stats.tab = 1;
    // The pointer over the first block's icon names it.
    let blocks = shoot(
        &gui,
        [2. * (213. - 108. + 50.), 2. * (32. + 4. + 20. + 8.)],
        "statistics-blocks",
    )?;
    gui.stats.tab = 2;
    gui.stats.header(190.);
    gui.stats.pressed = None;
    let items = shoot(&gui, [0.; 2], "statistics-items")?;
    assert!(general != blocks && blocks != items);
    let mut done = [false; 16];
    done[..3].fill(true);
    gui.map = menus::Map::new(done);
    gui.screen = Screen::Achievements;
    // Over the first achievement, in the middle of the window's opening.
    let map = shoot(&gui, [2. * 193., 2. * 116.], "achievements")?;
    assert_ne!(map, items);
    // The game's own screens, laid out as GuiGameOver, GuiIngameMenu, GuiOptions,
    // GuiControls, GuiMultiplayer and GuiConnectFailed lay them out.
    gui.screen = Screen::Death;
    let death = shoot(&gui, [0.; 2], "death")?;
    gui.pause(true);
    let pause = shoot(&gui, [0.; 2], "pause")?;
    assert_ne!(death, pause);
    gui.options_parent = Screen::Pause;
    for (screen, name) in [
        (Screen::Options, "options"),
        (Screen::Controls, "controls"),
        (Screen::DirectConnect, "direct-connect"),
        (Screen::Error, "disconnected"),
    ] {
        gui.screen = screen;
        assert_ne!(shoot(&gui, [0.; 2], name)?, pause);
    }
    Ok(())
}

#[test]
#[ignore = "GPU: validates Beta inventory tooltip names, placement and carried-stack suppression"]
fn inventory_hover_tooltips_render() -> Result<()> {
    use crate::inventory::{Inventory, ItemStack};
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (800, 600)))?;
    let mut inv = Inventory::default();
    inv.open(1, 0, "Chest".into(), 27);
    for (slot, id, damage) in [(0, 35, 14), (1, 263, 1), (2, 351, 4)] {
        inv.set_slot(
            1,
            slot,
            Some(ItemStack {
                id,
                count: 12,
                damage,
            }),
        );
    }
    let mut hud = crate::hud::Hud::new(20);
    hud.third_person = true;
    let hand = crate::first_person::FirstPerson::default();
    let camera = Camera::new(&crate::terrain::Terrain::empty());
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/inventory");
    std::fs::create_dir_all(&dir)?;
    let (scale, (w, h)) = crate::hud::gui_size((800, 600));
    let left = ((w - 176.) / 2.).floor();
    let top = ((h - 166.) / 2.).floor();
    for (slot, label) in [(0, "red-wool"), (1, "charcoal"), (2, "lapis-lazuli")] {
        hud.cursor = [
            (left + 16. + slot as f32 * 18.) * scale,
            (top + 26.) * scale,
        ];
        assert_eq!(
            crate::hud::window_slot(inv.window.as_ref().unwrap(), hud.cursor, (800, 600)),
            slot
        );
        let tooltip = hud.build(&inv, (800, 600), &atlas.ui.glyph_widths, None).0;
        inv.cursor = Some(ItemStack {
            id: 1,
            count: 1,
            damage: 0,
        });
        let hidden = hud.build(&inv, (800, 600), &atlas.ui.glyph_widths, None).0;
        assert!(tooltip.vertices.len() > hidden.vertices.len());
        inv.cursor = None;
        renderer.update_overlay(&hud, &inv, &hand, &atlas.ui.glyph_widths, None, true);
        renderer.update_camera(&camera);
        renderer
            .capture_image()?
            .save(dir.join(format!("tooltip-{label}.png")))?;
    }
    Ok(())
}

#[test]
#[ignore = "GPU: expandable multiplayer details and dirt bands, using offline metadata"]
fn server_dropdown_details_render() -> Result<()> {
    use crate::{
        gui::{Action, Gui, Screen},
        servers::{Server, Status},
    };
    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::empty();
    let camera = Camera::new(&terrain);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/server-details");
    std::fs::create_dir_all(&dir)?;
    for size in [(960, 720), (1280, 800)] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        let mut gui = Gui::new(true);
        gui.screen = Screen::Multiplayer;
        gui.servers.saved = vec![Server::new("My Beta server", "localhost:25566")];
        gui.servers.statuses=vec![Status::Profile(Arc::new(crate::server_directory::Profile {
            description:"Welcome to our Beta survival community! Build with friends, explore the old world and enjoy classic Minecraft. ".repeat(4),
            version:"Beta 1.7.3".into(),online:12,max:50,cached:true,hydra:false,icon:None,
            players:vec!["Alice".into(),"Bob".into(),"Steve".into()],
        })),Status::NotListed,Status::Unavailable];
        for state in ["collapsed", "expanded", "scrolled"] {
            if state == "expanded" {
                gui.server_action(Action::ServerDetails(0))?;
            }
            if state == "scrolled" {
                gui.scroll_server_players(
                    [160. * 3., 100. * 3.],
                    size,
                    -1.,
                    &atlas.ui.glyph_widths,
                );
            }
            renderer.replace_ui(
                &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
                true,
            );
            renderer.snapshot(&camera, &dir.join(format!("{}-{state}.png", size.0)))?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU and live Legacy Tracker: verifies website metadata and profile images in the server list"]
fn legacy_tracker_server_list_render() -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        servers::{Server, Status},
    };
    let atlas = Atlas::load(None, false)?;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.server_selected = Some(0);
    gui.servers.saved = vec![
        Server::new("RetroMC", "mc.retromc.org"),
        Server::new("BetaMC", "betamc.org"),
        Server::new("Local server", "localhost:25566"),
        Server::new("BetaCraft", "betacraft.uk"),
        Server::new("Sweetwater", "sweetwaterbeta.us"),
    ];
    gui.servers.refresh(false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !gui.servers.poll() {
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "Tracker catalogue timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        gui.servers.len() - gui.servers.listed.len(),
        7,
        "The Legacy Tracker must not add servers"
    );
    assert!(matches!(gui.servers.statuses[4], Status::NotListed));
    assert_eq!(gui.servers.statuses.len(), gui.servers.len());
    let Status::Profile(profile) = &gui.servers.statuses[0] else {
        anyhow::bail!("Missing os-mc.net profile");
    };
    assert!(
        profile.icon.is_some() && !profile.version.is_empty() && !profile.description.is_empty()
    );
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 720)))?;
    renderer.sync_server_icons(
        &gui.servers,
        gui.server_scroll,
        gui.server_visible_rows((960, 720)),
    );
    assert!(renderer.server_icons[0].is_some());
    let terrain = crate::terrain::Terrain::empty();
    let camera = Camera::new(&terrain);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots");
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("legacy-tracker-servers.png"))?;
    let with = renderer.capture_image()?;
    let icon = renderer.server_icons[0].as_ref().unwrap().clone();
    let original = gui.servers.statuses[0].clone();
    // A changed icon must be uploaded even on the same row/page.
    let mut changed = (**profile).clone();
    changed.icon = Some(Arc::new(image::RgbaImage::from_pixel(
        64,
        64,
        image::Rgba([255, 0, 0, 255]),
    )));
    gui.servers.statuses[0] = Status::Profile(Arc::new(changed));
    renderer.sync_server_icons(
        &gui.servers,
        gui.server_scroll,
        gui.server_visible_rows((960, 720)),
    );
    let replaced = renderer.capture_image()?;
    assert!(
        with != replaced,
        "Profile icon was not rendered from the downloaded image"
    );
    assert!(!Arc::ptr_eq(
        &icon,
        renderer.server_icons[0].as_ref().unwrap()
    ));
    gui.servers.statuses[0] = original;
    renderer.sync_server_icons(
        &gui.servers,
        gui.server_scroll,
        gui.server_visible_rows((960, 720)),
    );
    renderer.replace_ui(
        &gui.build((960, 720), [500., 174.], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("legacy-tracker-description.png"))?;
    renderer.replace_ui(
        &gui.build((960, 720), [860., 120.], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("legacy-tracker-players.png"))?;
    gui.scroll_servers(2, (960, 720));
    assert_eq!(gui.server_scroll, 2);
    renderer.sync_server_icons(
        &gui.servers,
        gui.server_scroll,
        gui.server_visible_rows((960, 720)),
    );
    renderer.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("legacy-tracker-scrolled.png"))?;
    Ok(())
}

#[test]
#[ignore = "requires a working GPU and local Beta test textures; writes feature review images"]
fn menus_inventory_water_leaves_and_string_render() -> Result<()> {
    use crate::{
        block,
        first_person::FirstPerson,
        gui::{Gui, Screen},
        hud::Hud,
        inventory::{Inventory, ItemStack},
        terrain::Terrain,
    };
    use glam::{IVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots");
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.width = 16.;
    terrain.target = Vec3::new(6., 15., 6.);
    for x in 0..12 {
        for z in 0..12 {
            terrain.set_remote_block(
                IVec3::new(x, 14, z),
                if (x + z) % 2 == 0 {
                    block::SAND
                } else {
                    block::WOOD
                },
                0,
            );
        }
    }
    for x in 2..7 {
        for z in 2..7 {
            let depth = [1, 4, 12, 12, 1][(x - 2) as usize];
            for y in 16 - depth..=15 {
                terrain.set_remote_block(IVec3::new(x, y, z), block::WATER_STILL, 0);
            }
            terrain.set_remote_block(IVec3::new(x, 15 - depth, z), block::SAND, 0);
        }
    }
    for x in 8..11 {
        for y in 1..4 {
            terrain.set_remote_block(IVec3::new(x, y + 14, 5), block::LEAVES, (x - 8) as u8);
        }
    }
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(14., 22., 15.), Vec3::new(6., 15., 5.));
    let mut r = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (960, 720),
    ))?;
    r.snapshot(&camera, &dir.join("water-leaves.png"))?;
    let mut map = crate::minimap::Minimap::default();
    let mut overlay = Mesh::default();
    let pose = crate::protocol::Pose {
        feet: glam::DVec3::new(8.6, 18., 8.5),
        yaw: 45.,
        pitch: 0.,
    };
    let palette = crate::minimap::Palette::from_atlas(&atlas.pixels);
    let map_frame_time = std::time::Instant::now();
    let mut radar_entities = crate::entities::Entities::default();
    radar_entities.apply(
        crate::entities::Update::Spawn {
            id: 7,
            kind: crate::entities::Kind::Player("Traveler".into()),
            position: glam::DVec3::new(11.5, 18., 11.5),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        map_frame_time,
    )?;
    let frame = || crate::minimap::Frame {
        size: (960, 720),
        glyphs: &atlas.ui.glyph_widths,
        now: map_frame_time,
        world: crate::minimap::WorldOverlay {
            access: crate::minimap::Access::LOCAL,
            entities: Some(&radar_entities),
            ..Default::default()
        },
        palette: Some(&palette),
        local_look: None,
    };
    map.waypoints.push(crate::minimap::Waypoint {
        name: "Lookout".into(),
        position: [6, 15, 5],
        dimension: 0,
    });
    let mut settings = crate::settings::Settings {
        map_zoom: 4,
        map_lighting: false,
        map_radar: true,
        ..Default::default()
    };
    map.configure(&settings);
    map.append_world_markers(&mut overlay, &camera, 0, (960, 720), &atlas.ui.glyph_widths);
    map.append_world(&mut overlay, &terrain, pose, frame());
    if let Some(upload) = map.take_upload() {
        r.upload_minimap(&upload);
    }
    r.replace_ui(&overlay, false);
    r.snapshot(&camera, &dir.join("minimap.png"))?;
    let filtered = r.capture_image()?;
    let mut map_vertices = overlay.vertices.iter().filter(|vertex| vertex.mode == 53.);
    let [left, bottom, texel_width] = map_vertices.next().unwrap().position;
    let [right, top, _] = map_vertices.nth(1).unwrap().position;
    // Sample two interior pixels of a wood tile in the checkerboard.
    let x = (left + right) / 2. + (7.5 - pose.feet.x as f32) * texel_width;
    let y = ((top + bottom) / 2. + (1.5 - pose.feet.z as f32) * texel_width) as u32;
    assert_eq!(
        filtered.get_pixel((x - 0.22 * texel_width) as u32, y),
        filtered.get_pixel((x + 0.22 * texel_width) as u32, y),
        "Zoomed terrain should stay sharp inside a block"
    );
    settings.map_filtering = false;
    map.configure(&settings);
    let mut nearest = Mesh::default();
    map.append_world_markers(&mut nearest, &camera, 0, (960, 720), &atlas.ui.glyph_widths);
    map.append_world(&mut nearest, &terrain, pose, frame());
    r.replace_ui(&nearest, false);
    assert_ne!(
        filtered,
        r.capture_image()?,
        "Map filtering should change terrain edges"
    );
    settings.map_filtering = true;
    settings.map_cave = true;
    settings.map_round = true;
    settings.map_heading_up = true;
    settings.map_transparent = true;
    settings.map_player_marker_shape = 1;
    settings.map_player_marker_color = 4;
    map.configure(&settings);
    let mut cave_overlay = Mesh::default();
    map.append_world(&mut cave_overlay, &terrain, pose, frame());
    if let Some(upload) = map.take_upload() {
        r.upload_minimap(&upload);
    }
    r.replace_ui(&cave_overlay, false);
    r.snapshot(&camera, &dir.join("minimap-cave.png"))?;
    settings.map_player_marker_shape = crate::minimap::HEAD_ARROW;
    map.configure(&settings);
    let mut head_arrow_overlay = Mesh::default();
    map.append_world(&mut head_arrow_overlay, &terrain, pose, frame());
    r.replace_ui(&head_arrow_overlay, false);
    r.snapshot(&camera, &dir.join("minimap-head-arrow.png"))?;
    let mut gui = Gui::new(true);
    gui.options.map_player_marker_shape = settings.map_player_marker_shape;
    gui.options.map_player_marker_color = settings.map_player_marker_color;
    for (screen, name) in [
        (Screen::Main, "main-menu"),
        (Screen::OxideSettings, "oxide-settings-credits"),
        (Screen::Credits, "credits-menu"),
        (Screen::Multiplayer, "multiplayer-menu"),
        (Screen::Pause, "pause-menu"),
        (Screen::MinimapSettings, "minimap-settings"),
        (Screen::MinimapDisplay, "minimap-display-options"),
        (Screen::MinimapSurface, "minimap-surface-options"),
        (Screen::MinimapRadar, "minimap-radar-options"),
        (Screen::Death, "death-menu"),
        (Screen::Respawning, "respawning-menu"),
        (Screen::P2pWarning, "friends-warning"),
        (Screen::HostGame, "friends-host"),
        (Screen::JoinFriend, "friends-join"),
        (Screen::JoinProgress, "friends-progress"),
        (Screen::ModConsent, "friends-mods"),
    ] {
        gui.screen = screen;
        r.replace_ui(
            &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        r.snapshot(&camera, &dir.join(format!("{name}.png")))?;
    }
    gui.server_selected = Some(0);
    gui.servers.statuses = vec![crate::servers::Status::Profile(Arc::new(
        crate::server_directory::Profile {
            description: "A classic Beta server".into(),
            version: "B1.7.3".into(),
            online: 12,
            max: 100,
            cached: false,
            hydra: false,
            icon: None,
            players: vec![],
        },
    ))];
    for (screen, name) in [
        (Screen::Multiplayer, "featured-servers"),
        (Screen::DirectConnect, "direct-connect"),
        (Screen::EditServer, "edit-server"),
        (Screen::DeleteServer, "delete-server"),
    ] {
        gui.screen = screen;
        gui.server_name = "Old School Minecraft".into();
        gui.address = "os-mc.net".into();
        gui.focus(false);
        r.replace_ui(
            &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        r.snapshot(&camera, &dir.join(format!("{name}.png")))?;
    }
    gui.servers.saved = (0..3)
        .map(|i| crate::servers::Server::new(&format!("Saved Server {}", i + 1), "localhost:25566"))
        .collect();
    gui.servers.statuses = vec![
        crate::servers::Status::Unavailable,
        crate::servers::Status::NotListed,
        crate::servers::Status::Pending,
        crate::servers::Status::NotListed,
    ];
    gui.screen = Screen::Multiplayer;
    r.replace_ui(
        &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    r.snapshot(&camera, &dir.join("combined-servers.png"))?;
    let mut inv = Inventory::default();
    inv.slots[36] = Some(ItemStack {
        id: 287,
        count: 32,
        damage: 0,
    });
    inv.slots[9] = Some(ItemStack {
        id: 17,
        count: 4,
        damage: 0,
    });
    inv.slots[5] = Some(ItemStack {
        id: 310,
        count: 1,
        damage: 0,
    });
    let mut hand = FirstPerson::default();
    for _ in 0..12 {
        hand.advance(0.05, camera.position, false, inv.held());
    }
    r.update_overlay(
        &Hud::new(20),
        &inv,
        &hand,
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    r.snapshot(&camera, &dir.join("held-string.png"))?;
    inv.open_player();
    inv.set_slot(
        0,
        1,
        Some(ItemStack {
            id: 17,
            count: 1,
            damage: 0,
        }),
    );
    r.update_overlay(
        &Hud::new(20),
        &inv,
        &hand,
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    r.append_cursor(&inv, [480., 350.], &atlas.ui.glyph_widths);
    r.snapshot(&camera, &dir.join("player-inventory.png"))?;
    inv.window = None;
    gui.open_chat(false);
    gui.text("Hello vanilla server!");
    let mut chat = std::collections::VecDeque::new();
    chat.push_back((
        "§eOxide_Explorer joined the game".into(),
        std::time::Instant::now(),
    ));
    chat.push_back((
        "<Oxide_Explorer> Chat supports server messages, commands and history.".into(),
        std::time::Instant::now(),
    ));
    let (mut ui, _) = Hud::new(20).build(&inv, (960, 720), &atlas.ui.glyph_widths, None);
    ui.append(gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, Some(&chat)));
    r.replace_ui(&ui, true);
    r.snapshot(&camera, &dir.join("chat-menu.png"))?;
    Ok(())
}

#[test]
#[ignore = "requires a working GPU; renders selection, cracks, debris and a container"]
fn interaction_feedback_and_container_render() -> Result<()> {
    use crate::terrain::Terrain;
    use crate::{
        block,
        chunk::Chunk,
        effects::Effects,
        first_person::FirstPerson,
        hud::Hud,
        inventory::{Inventory, ItemStack},
        targeting::BlockHit,
    };
    use anyhow::ensure;
    use glam::{IVec3, Vec3};
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    for x in 0..6 {
        for z in 0..6 {
            terrain.set_remote_block(IVec3::new(x, 0, z), block::WOOD, 0);
        }
    }
    let pos = IVec3::new(2, 1, 2);
    terrain.set_remote_block(pos, block::STONE, 0);
    let assets = std::env::var_os("OXIDE_TEST_ASSETS").map(std::path::PathBuf::from);
    let atlas = Atlas::load(assets.as_deref(), false)?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(5., 3.5, 5.), Vec3::new(2.5, 1.5, 2.5));
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (800, 600),
    ))?;
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;
    let hit = BlockHit {
        pos,
        face: 1,
        state: (block::STONE, 0),
        bounds: crate::shapes::selection(pos, 1, 0).unwrap(),
        distance: 3.,
    };
    let effects = Effects::new(None, None, false);
    renderer.replace_effects(&effects.build(&terrain, Some(hit), None, camera.forward()));
    let selected = renderer.capture_image()?;
    ensure!(
        baseline
            .pixels()
            .zip(selected.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 20,
        "Selection outline did not draw"
    );
    let mut particles = crate::ambient_particles::Ambient::default();
    particles.block_debris(hit, true, &terrain);
    let origin = camera.precise_position();
    renderer
        .replace_relative_particles(&particles.build(&terrain, origin, camera.forward()), origin);
    renderer.update_camera(&camera);
    renderer.replace_effects(&effects.build(&terrain, Some(hit), Some((hit, 6)), camera.forward()));
    let cracked = renderer.capture_image()?;
    ensure!(
        selected
            .pixels()
            .zip(cracked.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 50,
        "Cracks/debris did not draw"
    );
    renderer.snapshot(
        &camera,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/interactions.png"),
    )?;
    renderer.replace_effects(&Mesh::default());
    renderer.replace_relative_particles(&Mesh::default(), camera.precise_position());
    ensure!(
        baseline == renderer.capture_image()?,
        "Cleared feedback left stale geometry"
    );
    let mut inventory = Inventory::default();
    inventory.open(1, 0, "Chest".into(), 27);
    inventory.set_slot(
        1,
        0,
        Some(ItemStack {
            id: 264,
            count: 12,
            damage: 0,
        }),
    );
    inventory.cursor = Some(ItemStack {
        id: 1,
        count: 32,
        damage: 0,
    });
    renderer.update_overlay(
        &Hud::new(20),
        &inventory,
        &FirstPerson::default(),
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    renderer.append_cursor(&inventory, [430., 270.], &atlas.ui.glyph_widths);
    renderer.snapshot(
        &camera,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/container.png"),
    )?;
    Ok(())
}

#[test]
#[ignore = "requires a working GPU; saves HUD/hand review images"]
fn hud_and_hand_render_over_world() -> Result<()> {
    use crate::{
        first_person::FirstPerson,
        hud::Hud,
        inventory::{Inventory, ItemStack},
        terrain::Terrain,
    };
    let terrain = Terrain::generate(173, (0, 0), 0);
    let atlas = Atlas::load(None, false)?;
    let mut camera = Camera::new(&terrain);
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (960, 720),
    ))?;
    renderer.update_camera(&camera);
    let world = renderer.capture_image()?;
    let inventory = Inventory::default();
    let mut hand = FirstPerson::default();
    // Java starts equippedProgress at zero; inspect the settled idle pose.
    hand.advance(0.25, camera.position, false, None);
    let hud = Hud::new(7);
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    let idle = renderer.capture_image()?;
    assert_ne!(world, idle);
    renderer.update_overlay(
        &Hud::new(20),
        &inventory,
        &hand,
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    let full_health = renderer.capture_image()?;
    let mut health_pixels = 0;
    for (x, y, pixel) in idle.enumerate_pixels() {
        if *pixel != *full_health.get_pixel(x, y) {
            health_pixels += 1;
            anyhow::ensure!(
                (207..=453).contains(&x) && (624..651).contains(&y),
                "Health update changed another HUD region at {x}/{y}"
            );
        }
    }
    anyhow::ensure!(
        health_pixels > 200,
        "Health hearts did not reflect server health"
    );
    // Check the hand separately from the health/hotbar/crosshair pixels.
    let hand_changes = idle
        .enumerate_pixels()
        .filter(|(x, y, p)| *x > 600 && *y > 360 && *y < 600 && **p != *world.get_pixel(*x, *y))
        .count();
    anyhow::ensure!(
        hand_changes > 500,
        "Empty arm is missing from the lower-right view ({hand_changes} changed pixels)"
    );
    let screenshots = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots");
    std::fs::create_dir_all(&screenshots)?;
    idle.save(screenshots.join("hud-arm-idle.png"))?;
    let mut underwater = Hud::new(7);
    underwater.air = Some(151);
    renderer.update_overlay(
        &underwater,
        &inventory,
        &hand,
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    let bubbles = renderer.capture_image()?;
    assert_ne!(bubbles, idle);
    for (x, y, pixel) in bubbles.enumerate_pixels() {
        if *pixel != *idle.get_pixel(x, y) {
            anyhow::ensure!(
                (207..=453).contains(&x) && (597..624).contains(&y),
                "Air update changed another HUD region at {x}/{y}"
            );
        }
    }
    bubbles.save(screenshots.join("hud-air-bubbles.png"))?;
    hand.attack();
    hand.advance(0.1, camera.position, false, None);
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    let swing = renderer.capture_image()?;
    assert_ne!(idle, swing);
    swing.save(screenshots.join("hud-arm-swing.png"))?;
    let mut inventory = inventory;
    for (i, (id, count, damage)) in [
        (1, 64, 0),
        (2, 32, 0),
        (257, 1, 120),
        (264, 12, 0),
        (351, 15, 4),
        (17, 64, 2),
        (5, 8, 0),
        (260, 5, 0),
        (359, 1, 40),
    ]
    .into_iter()
    .enumerate()
    {
        inventory.slots[36 + i] = Some(ItemStack { id, count, damage });
    }
    inventory.select(3);
    renderer.update_overlay(
        &hud,
        &inventory,
        &FirstPerson::default(),
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    let items = renderer.capture_image()?;
    assert_ne!(items, idle);
    items.save(screenshots.join("hud-hotbar-items.png"))?;
    let mut equipped = FirstPerson::default();
    for _ in 0..10 {
        equipped.advance(0.05, camera.position, false, inventory.held());
    }
    renderer.update_overlay(
        &hud,
        &inventory,
        &equipped,
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    let held = renderer.capture_image()?;
    assert_ne!(held, items);
    held.save(screenshots.join("hud-held-item.png"))?;
    // Changing arm FOV must affect the held geometry without changing the world.
    for degrees in [30., 110.] {
        camera.set_hand_fov(degrees);
        renderer.update_camera(&camera);
        renderer.update_overlay(
            &hud,
            &inventory,
            &equipped,
            &atlas.ui.glyph_widths,
            None,
            true,
        );
        let adjusted = renderer.capture_image()?;
        assert_ne!(
            adjusted, held,
            "Arm FOV {degrees} did not affect the held item"
        );
        adjusted.save(screenshots.join(format!("hud-arm-fov-{degrees}.png")))?;
        renderer.update_overlay(
            &hud,
            &inventory,
            &equipped,
            &atlas.ui.glyph_widths,
            None,
            false,
        );
        assert_eq!(
            renderer.capture_image()?,
            world,
            "Arm FOV changed world rendering"
        );
    }
    camera.set_hand_fov(70.);
    renderer.update_camera(&camera);
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, false);
    assert_eq!(
        renderer.capture_image()?,
        world,
        "F1 did not clear overlays"
    );
    renderer.resize(1280, 800);
    renderer.update_camera(&camera);
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
    assert_eq!(renderer.capture_image()?.dimensions(), (1280, 800));
    Ok(())
}

#[test]
#[ignore = "requires a working GPU and local reference assets; writes lighting review images"]
fn lighting_modes_and_video_settings_render() -> Result<()> {
    use crate::{
        block,
        gui::{Gui, Screen},
        terrain::Terrain,
    };
    use glam::{IVec3, Vec3};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let atlas = vanilla_test_atlas()?;
    let dir = root.join(".local/screenshots/lighting");
    std::fs::create_dir_all(&dir)?;
    let mut terrain = Terrain::generate(173, (0, 0), 1);
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    let mut changed = Vec::new();
    for x in 2..15 {
        for z in 2..15 {
            for y in 60..65 {
                terrain.set_remote_block(IVec3::new(x, y, z), block::DIRT, 0);
            }
            terrain.set_remote_block(IVec3::new(x, 64, z), block::GRASS, 0);
            changed.push(IVec3::new(x, 64, z));
        }
    }
    for y in 65..69 {
        terrain.set_remote_block(IVec3::new(6, y, 6), block::LOG, 0);
    }
    for x in 3..10 {
        for z in 3..10 {
            for y in 69..71 {
                terrain.set_remote_block(IVec3::new(x, y, z), block::LEAVES, 0);
            }
        }
    }
    for x in 10..14 {
        for y in 65..68 {
            terrain.set_remote_block(IVec3::new(x, y, 6), block::COBBLESTONE, 0);
        }
    }
    terrain.set_remote_block(IVec3::new(9, 65, 7), block::TORCH, 0);
    for x in 2..15 {
        for z in 2..15 {
            changed.push(IVec3::new(x, 70, z));
        }
    }
    terrain.relight_changed(&changed, &mut Default::default());
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(18., 70., 20.), Vec3::new(7., 65.5, 6.));
    let mut images = Vec::new();
    for (smooth, time, name) in [
        (false, 6000, "flat-day"),
        (true, 6000, "smooth-day"),
        (false, 18000, "flat-night"),
        (true, 18000, "smooth-night"),
    ] {
        terrain.lighting.smooth = smooth;
        terrain.lighting.sky_subtracted = crate::lighting::sky_subtracted(time, 0, 0., 0.);
        let mut renderer = pollster::block_on(Renderer::new(
            None,
            &Mesh::build(&terrain),
            &atlas,
            (960, 720),
        ))?;
        renderer.set_environment(&terrain, time, 0., camera.position);
        renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
        images.push(renderer.capture_image()?);
        if smooth && time == 6000 {
            let mut gui = Gui::new(false);
            gui.options_parent = Screen::Pause;
            for (screen, name) in [
                (Screen::Options, "options"),
                (Screen::VideoSettings, "video-settings-on"),
            ] {
                gui.screen = screen;
                renderer.replace_ui(
                    &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
                    true,
                );
                renderer.snapshot(&camera, &dir.join(format!("{name}.png")))?;
            }
            gui.options.smooth_lighting = false;
            renderer.replace_ui(
                &gui.build((960, 720), [0.; 2], &atlas.ui.glyph_widths, None),
                true,
            );
            renderer.snapshot(&camera, &dir.join("video-settings-off.png"))?;
        }
    }
    let changed = images[0]
        .pixels()
        .zip(images[1].pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 1000, "Smooth Lighting did not change the scene");
    let sum = |image: &image::RgbaImage| {
        image
            .pixels()
            .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
            .sum::<u64>()
    };
    assert!(
        sum(&images[2]) < sum(&images[0]) / 2,
        "Night did not darken the scene"
    );
    println!(
        "Lighting modes differ at {changed} pixels; day/night and Video Settings captures saved."
    );
    Ok(())
}

#[test]
#[ignore = "GPU and Beta textures: HowManyItems' overlay, recipe viewer and option screens"]
fn item_browser_screens_render() -> Result<()> {
    item_browser_screens(&vanilla_test_atlas()?, "hmi")
}

#[test]
#[ignore = "GPU: HowManyItems' screens in the optional user-owned PureBDCraft pack"]
fn item_browser_screens_render_in_purebdcraft() -> Result<()> {
    let path = std::env::var_os("OXIDE_TEST_TEXTURE_PACK")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::assets::texture_pack_folder().join("Sphax PureBDCraft.zip"));
    if !path.is_file() {
        eprintln!("Skipping optional PureBDCraft check: set OXIDE_TEST_TEXTURE_PACK to its ZIP");
        return Ok(());
    }
    item_browser_screens(&vanilla_test_atlas()?.with_pack(&path)?, "hmi-purebdcraft")
}

/// Captures HowManyItems' overlay, recipe viewer and option screens under `.local/screenshots`.
fn item_browser_screens(atlas: &Atlas, folder: &str) -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        inventory::{Inventory, ItemStack},
        item_browser::{Config, Context, ItemBrowser},
    };
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/screenshots")
        .join(folder);
    std::fs::create_dir_all(&dir)?;
    let widths = &atlas.ui.glyph_widths;
    let (scale, _) = crate::hud::gui_size(size);
    let mut inv = Inventory::default();
    inv.open(1, 1, "Crafting".into(), 10);
    inv.set_slot(
        1,
        12,
        Some(ItemStack {
            id: 5,
            count: 9,
            damage: 0,
        }),
    );
    let mut hud = crate::hud::Hud::new(20);
    hud.third_person = true;
    let mut shoot = |config: &mut Config,
                     browser: &mut ItemBrowser,
                     inv: &Inventory,
                     mouse: [i32; 2],
                     multiplayer: bool,
                     name: &str|
     -> Result<image::RgbaImage> {
        hud.cursor = mouse.map(|v| (v as f32 + 0.5) * scale);
        let (mut ui, _, window) = hud.build_layers(inv, size, widths, None);
        if browser.viewer.is_none() {
            ui.append(window);
        }
        let w = inv.window.as_ref().unwrap();
        let ctx = Context {
            size: [427, 240],
            mouse,
            shift: false,
            multiplayer,
            raining: false,
            username: "Player",
            cursor: inv.cursor,
            window: Some((w.id, w.kind, &w.slots[..])),
            player_slots: &inv.slots,
            slot_item: None,
        };
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: widths,
        };
        let tooltip = browser.build(config, &ctx, &mut b);
        ui.append(b.mesh);
        ui.append(crate::hud::cursor_mesh(inv, hud.cursor, size, widths));
        if let Some((text, at)) = tooltip {
            let mut b = crate::hud::Builder {
                mesh: Mesh::default(),
                scale,
                glyph_widths: widths,
            };
            crate::item_browser::draw_tooltip(&mut b, &text, at, ctx.size);
            ui.append(b.mesh);
        }
        renderer.replace_ui(&ui, true);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        Ok(image)
    };
    let mut config = Config::default();
    let mut browser = ItemBrowser::new(&config);
    // The first item of the list, beside the workbench: its name above the pointer.
    let recipes = shoot(
        &mut config,
        &mut browser,
        &inv,
        [315, 28],
        false,
        "overlay-recipes",
    )?;
    config.cheats = true;
    let cheats = shoot(
        &mut config,
        &mut browser,
        &inv,
        [10, 230],
        false,
        "overlay-cheats",
    )?;
    assert_ne!(recipes, cheats);
    config.item_ids = true;
    config.centred_search = true;
    shoot(
        &mut config,
        &mut browser,
        &inv,
        [315, 28],
        true,
        "overlay-centred-ids-mp",
    )?;
    config = Config::default();
    browser = ItemBrowser::new(&config);
    browser.focused = true;
    browser.paste(&config, "wool");
    shoot(
        &mut config,
        &mut browser,
        &inv,
        [0, 0],
        false,
        "overlay-search-wool",
    )?;
    // Recipes and uses as R and U open them over the workbench, for the slot's item.
    let open = |config: &mut Config, id: u16, key: winit::keyboard::KeyCode| {
        let mut browser = ItemBrowser::new(config);
        let w = inv.window.as_ref().unwrap();
        let ctx = Context {
            size: [427, 240],
            mouse: [200, 120],
            shift: false,
            multiplayer: false,
            raining: false,
            username: "Player",
            cursor: None,
            window: Some((w.id, w.kind, &w.slots[..])),
            player_slots: &inv.slots,
            slot_item: Some(ItemStack {
                id,
                count: 1,
                damage: 0,
            }),
        };
        let (effects, _) = browser.key(config, &ctx, key, None, false, false);
        assert!(
            effects.is_empty() && browser.viewer.is_some(),
            "{id} {key:?}"
        );
        browser
    };
    use winit::keyboard::KeyCode::{KeyR, KeyU};
    let mut planks = open(&mut config, 5, KeyR);
    let mut plank_uses = open(&mut config, 5, KeyU);
    let mut coal_uses = open(&mut config, 263, KeyU);
    let mut iron = open(&mut config, 265, KeyR);
    let viewer = shoot(
        &mut config,
        &mut planks,
        &inv,
        [200, 120],
        false,
        "viewer-planks",
    )?;
    let uses = shoot(
        &mut config,
        &mut plank_uses,
        &inv,
        [200, 120],
        false,
        "viewer-plank-uses",
    )?;
    assert_ne!(viewer, uses);
    shoot(
        &mut config,
        &mut coal_uses,
        &inv,
        [200, 120],
        false,
        "viewer-coal-uses",
    )?;
    let iron_crafting = shoot(
        &mut config,
        &mut iron,
        &inv,
        [200, 120],
        false,
        "viewer-iron-ingot",
    )?;
    // The furnace tab, second from the left above the 427 by 240 screen's centred panel.
    let viewer = iron.viewer.as_mut().unwrap();
    viewer.click([162, 67], 0, 427, 240, &[]);
    let iron_smelting = shoot(
        &mut config,
        &mut iron,
        &inv,
        [200, 120],
        false,
        "viewer-iron-ingot-smelting",
    )?;
    assert_ne!(iron_crafting, iron_smelting);
    // HowManyItems' own screens over the world.
    let mut gui = Gui::new(false);
    gui.options_parent = Screen::Pause;
    gui.items_parent = Screen::Game;
    let mut menu = |gui: &Gui, cursor: [f32; 2], name: &str| -> Result<image::RgbaImage> {
        let mesh = gui.build(size, cursor, widths, None);
        renderer.replace_ui(&mesh, true);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("{name}.png")))?;
        Ok(image)
    };
    gui.screen = Screen::ItemsOptions;
    // Over Mode, kept still past GuiOptionsHMI's 700 ms.
    let pointer = [2. * (213. - 155. + 20.), 2. * (40. + 10.)];
    let plain = menu(&gui, pointer, "options")?;
    std::thread::sleep(std::time::Duration::from_millis(750));
    let tip = menu(&gui, pointer, "options-mode-tooltip")?;
    assert_ne!(plain, tip);
    gui.screen = Screen::ItemsControls;
    gui.item_binding = Some(2);
    menu(&gui, [0.; 2], "keybinds")?;
    gui.screen = Screen::ItemsTabs;
    gui.item_tabs = gui.items.tab_rows();
    gui.item_tabs[1].1 = false;
    menu(&gui, [0.; 2], "tab-order")?;
    Ok(())
}

#[test]
#[ignore = "GPU: the missing-textures screen drawn with only the built-in fallbacks"]
fn missing_textures_screen_is_readable() -> Result<()> {
    use crate::gui::{Gui, Screen};
    let mut atlas = Atlas::load(None, true)?;
    atlas.missing_textures = true;
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let mut gui = Gui::new(true);
    gui.screen = Screen::MissingTextures;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots");
    std::fs::create_dir_all(&dir)?;
    for (name, mouse) in [
        ("missing-textures", [0.; 2]),
        ("missing-textures-hover", [427., 330.]),
        ("missing-textures-hover-quit", [427., 430.]),
    ] {
        renderer.replace_ui(&gui.build(size, mouse, &atlas.ui.glyph_widths, None), true);
        let pixels = renderer.capture_image()?;
        // White text and the grey buttons must both show without any game textures.
        assert!(
            pixels
                .pixels()
                .filter(|p| p[0] > 240 && p[1] > 240 && p[2] > 240)
                .count()
                > 500
        );
        pixels.save(dir.join(format!("{name}.png")))?;
    }
    Ok(())
}

#[test]
#[ignore = "GPU and network: captures the Creative inventory from release 1.6.4's textures"]
fn creative_inventory_renders() -> Result<()> {
    use crate::creative_inventory::{Context, Creative, Tab};
    // The pack's textures first: they are in the real data folder.
    let atlas = Atlas::load(None, false)?;
    let size = (854, 480);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/creative");
    std::fs::create_dir_all(&dir)?;
    let (scale, (w, h)) = crate::hud::gui_size(size);
    let gui = [w as i32, h as i32];
    let stack = |id, count| {
        Some(crate::inventory::ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    let mut slots = [None; 45];
    slots[5] = stack(310, 1);
    slots[9] = stack(17, 12);
    slots[36] = stack(276, 1);
    slots[37] = stack(1, 64);
    slots[44] = stack(50, 33);
    let hud = crate::hud::Hud::new(20);
    let inventory = crate::inventory::Inventory::default();
    // Each tab, as `folder` names the pictures: first from flat colors, then, once release
    // 1.6.4's textures are fetched, from those.
    let shoot = |renderer: &mut Renderer, folder: &str| -> Result<Vec<image::RgbaImage>> {
        let mut screen = Creative::default();
        screen.show();
        let mut shots = Vec::new();
        for (tab, name, mouse, scroll) in [
            (Tab::Building, "building", [150, 70], 0_i32),
            (Tab::Building, "building-scrolled", [0, 0], -1),
            (Tab::Building, "building-end", [0, 0], -99),
            (Tab::Food, "food", [0, 0], 0),
            (Tab::Search, "search", [150, 70], 0),
            (Tab::Inventory, "inventory", [0, 0], 0),
        ] {
            screen.select(tab);
            for _ in 0..scroll.abs() {
                screen.wheel(scroll);
            }
            let ctx = Context {
                size: gui,
                mouse,
                shift: false,
                slots: &slots,
                cursor: None,
            };
            let mut b = crate::hud::Builder {
                mesh: Mesh::default(),
                scale,
                glyph_widths: &atlas.ui.glyph_widths,
            };
            let tooltip = screen.build(&ctx, &mut b);
            if let Some((feet, eyes, doll)) = screen.doll(gui) {
                b.mesh
                    .append(hud.doll(&inventory, None, feet, eyes, doll, scale));
            }
            if let Some(tooltip) = tooltip {
                crate::tooltip::draw(&mut b, &tooltip.lines, tooltip.mouse, gui);
            }
            renderer.replace_ui(&b.mesh, true);
            let pixels = renderer.capture_image()?;
            pixels.save(dir.join(format!("{folder}-{name}.png")))?;
            shots.push(pixels);
        }
        Ok(shots)
    };
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let plain = shoot(&mut renderer, "plain")?;
    // Release 1.6.4's textures, into a data folder of this test's own.
    let home = std::env::temp_dir().join(format!("oxide-creative-gui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: this ignored test is run alone, so no other thread reads the environment.
    unsafe { std::env::set_var("OXIDE_HOME", &home) };
    assert!(crate::lang::fetch::creative_textures_missing());
    crate::lang::fetch::ensure_creative_textures()?;
    assert!(!crate::lang::fetch::creative_textures_missing());
    assert!(crate::creative_inventory::load_textures());
    assert!(crate::creative_inventory::textures_changed());
    renderer.reload_assets(&atlas);
    let textured = shoot(&mut renderer, "textured")?;
    // The panel's face is 1.6.4's grey either way, and the textures change every picture.
    for (i, (plain, textured)) in plain.iter().zip(&textured).enumerate() {
        let face = |pixels: &image::RgbaImage| {
            pixels
                .pixels()
                .filter(|p| p[0] == 198 && p[1] == 198 && p[2] == 198)
                .count()
        };
        assert!(face(plain) > 5000 && face(textured) > 5000, "picture {i}");
        assert_ne!(plain, textured, "picture {i}");
    }
    // The scroll bar's knob moves down its track as the list is scrolled.
    assert_ne!(textured[0], textured[1]);
    assert_ne!(textured[1], textured[2]);
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

/// The player's own inventory, with the player standing in it.
#[test]
#[ignore = "GPU: captures the survival inventory and its player"]
fn survival_inventory_shows_the_player() -> Result<()> {
    // With OXIDE_TEST_PACK naming a texture pack, as that pack draws it.
    let atlas = Atlas::load(None, false)?;
    let atlas = match std::env::var_os("OXIDE_TEST_PACK") {
        Some(pack) => atlas.with_pack(Path::new(&pack))?,
        None => atlas,
    };
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/inventory");
    std::fs::create_dir_all(&dir)?;
    let mut inventory = crate::inventory::Inventory::default();
    inventory.open_player();
    let hud = crate::hud::Hud::new(20);
    let (mut ui, _, window) = hud.build_layers(&inventory, size, &atlas.ui.glyph_widths, None);
    ui.append(window);
    renderer.replace_ui(&ui, true);
    let pixels = renderer.capture_image()?;
    pixels.save(dir.join("survival.png"))?;
    // Steve's shirt is in the picture: the player is drawn.
    let shirt = pixels
        .pixels()
        .filter(|p| p[2] > 120 && p[1] > 100 && p[0] < 60)
        .count();
    assert!(shirt > 200, "{shirt} shirt pixels");
    Ok(())
}

/// The clock and the compass, large, at a few times of day and headings, as the items sheet
/// has them after their animation has run.
#[test]
#[ignore = "GPU: captures the clock's dial and the compass's needle on the items sheet"]
fn clock_and_compass_items_render() -> Result<()> {
    // With OXIDE_TEST_PACK naming a texture pack, as that pack draws them.
    let atlas = Atlas::load(None, false)?;
    let atlas = match std::env::var_os("OXIDE_TEST_PACK") {
        Some(pack) => atlas.with_pack(Path::new(&pack))?,
        None => atlas,
    };
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/instruments");
    std::fs::create_dir_all(&dir)?;
    atlas.ui.layers[13].save(dir.join("dial-layer.png"))?;
    let stack = |id| crate::inventory::ItemStack {
        id,
        count: 1,
        damage: 0,
    };
    let mut shots = Vec::new();
    for (name, time, yaw) in [
        ("noon", 6000, 0.),
        ("dusk", 12000, 90.),
        ("midnight", 18000, 180.),
        ("dawn", 0, 270.),
    ] {
        // The needles swing in over many ticks.
        for _ in 0..200 {
            renderer.update_instruments(
                0.05,
                glam::DVec3::ZERO,
                yaw,
                glam::IVec3::X * 100,
                time,
                0,
            );
        }
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale: 12.,
            glyph_widths: &atlas.ui.glyph_widths,
        };
        b.solid([0., 0., 72., 40.], [0.25; 3]);
        b.item(stack(347), 4., 4.);
        b.item(stack(345), 28., 4.);
        renderer.replace_ui(&b.mesh, true);
        let pixels = renderer.capture_image()?;
        pixels.save(dir.join(format!("{name}.png")))?;
        shots.push(pixels);
    }
    // The dial turns with the time, and the needle with the heading.
    assert_ne!(shots[0], shots[2]);
    assert_ne!(shots[1], shots[3]);
    Ok(())
}

/// Fetches a few of release 1.6.4's languages into a folder of its own and draws the
/// Options and Language screens in them. It sets the data folder and the language for the
/// process, so it is run by itself.
#[test]
#[ignore = "GPU and network: captures the menus in German, Russian, Japanese and Arabic"]
fn menus_render_in_other_languages() -> Result<()> {
    use crate::gui::{Gui, Screen};
    // The textures first: they are in the real data folder.
    let atlas = Atlas::load(None, false)?;
    let home = std::env::temp_dir().join(format!("oxide-lang-render-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: this ignored test is run alone, so no other thread reads the environment.
    unsafe { std::env::set_var("OXIDE_HOME", &home) };
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/languages");
    std::fs::create_dir_all(&dir)?;
    let mut gui = Gui::new(true);
    let capture = |renderer: &mut Renderer, gui: &Gui, name: &str| -> Result<_> {
        renderer.replace_ui(
            &gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        let pixels = renderer.capture_image()?;
        pixels.save(dir.join(format!("{name}.png")))?;
        Ok(pixels)
    };
    gui.screen = Screen::Options;
    let mut previous = capture(&mut renderer, &gui, "options-en_US")?;
    for code in ["de_DE", "ru_RU", "ja_JP", "ar_SA"] {
        crate::lang::fetch::ensure_files(Some(code))?;
        assert!(crate::lang::apply(code), "{code}");
        assert!(crate::lang::font_changed());
        renderer.reload_assets(&atlas);
        gui.options.language = code.into();
        gui.screen = Screen::Options;
        let options = capture(&mut renderer, &gui, &format!("options-{code}"))?;
        // Each language's screen reads differently from the last.
        assert_ne!(options, previous, "{code}");
        previous = options;
    }
    // The list of languages, each named in its own script.
    gui.languages = crate::lang::languages();
    gui.screen = Screen::Language;
    capture(&mut renderer, &gui, "language-list")?;
    // And the title screen in Russian.
    crate::lang::apply("ru_RU");
    renderer.reload_assets(&atlas);
    gui.options.language = "ru_RU".into();
    gui.screen = Screen::Main;
    capture(&mut renderer, &gui, "main-ru_RU")?;
    crate::lang::set_active(None);
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

/// The Pets screen at three window sizes, with the pointer on a pet and on a color, and with
/// no pet chosen. The cats and the Aether animals are the plain ones tests draw; the dragons
/// and the rabbits are in their textures when `OXIDE_TEST_PETS` names a pets folder. It is run
/// by itself: the models' texture layers are handed to one renderer, the first that asks.
#[test]
#[ignore = "GPU: captures the Pets screen"]
fn pets_screen_renders() -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        pet::{Coat, Pet},
        pets_menu::Layout,
    };
    let atlas = vanilla_test_atlas()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    for size in [(854, 480), (1920, 1080), (640, 480)] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
        crate::emote::model::layers::renderer_replaced();
        let (scale, (w, h)) = crate::hud::gui_size(size);
        let layout = Layout::new(w, h);
        let middle = |[x, y, w, h]: [f32; 4]| [(x + w / 2.) * scale, (y + h / 2.) * scale];
        let mut gui = Gui::new(true);
        let mut shots = Vec::new();
        for (name, pet, young, typed, mouse) in [
            ("none", Pet::None, false, "", [0.; 2]),
            (
                "red-dragon",
                Pet::RedDragon,
                false,
                "&6Sir &cSmaug",
                middle(
                    layout.tile(
                        Pet::kinds()
                            .iter()
                            .position(|kind| *kind == Pet::RedDragon)
                            .unwrap(),
                    ),
                ),
            ),
            (
                "young-cow",
                Pet::Cow,
                true,
                "&aDaisy",
                middle(layout.swatch(10)),
            ),
            (
                "tabby",
                Pet::Cat(Coat::Tabby),
                false,
                "&eTom &7the &fCat",
                [0.; 2],
            ),
            ("ender-dragon", Pet::EnderDragon, false, "&5Ender", [0.; 2]),
            // Its feet show under it, and its wings beat.
            ("chicken", Pet::Chicken, false, "", [0.; 2]),
            (
                "mr-chonks",
                Pet::Cat(Coat::Chonks),
                false,
                "&6Mr Chonks",
                [0.; 2],
            ),
            ("young-chonks", Pet::Cat(Coat::Chonks), true, "", [0.; 2]),
            ("mini-me", Pet::MiniPlayer, false, "&bMini Me", [0.; 2]),
            ("baby-me", Pet::MiniPlayer, true, "", [0.; 2]),
        ] {
            gui.options.pet = pet;
            gui.options.pet_kitten = young;
            gui.options.pet_name = typed.into();
            gui.open_pets();
            assert_eq!(gui.screen, Screen::Pets);
            // Twice: the first asks for the models' texture layers, which are then uploaded.
            for _ in 0..2 {
                let mesh = gui.build(size, mouse, &atlas.ui.glyph_widths, None);
                for (layer, pixels) in crate::emote::model::layers::take_uploads() {
                    renderer.upload_player_texture(layer, &pixels);
                }
                renderer.replace_ui(&mesh, true);
            }
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("screen-{}x{}-{name}.png", size.0, size.1)))?;
            shots.push(image);
        }
        // Choosing a pet changes what is drawn.
        for pair in shots.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
    }
    Ok(())
}

/// The Dogs screen at two window sizes: a breed chosen, the list gone along with the pointer
/// on a skin, and the Pets screen with a dog on it. There are dogs only where
/// `OXIDE_TEST_PETS` names a pets folder with the Better Dogs pack in its `dog`, and they are
/// among the choices only with `OXIDE_TEST_DOG_CHOICES` set. It is run by itself, as
/// `pets_screen_renders` is.
#[test]
#[ignore = "GPU: captures the Dogs screen; needs OXIDE_TEST_PETS and OXIDE_TEST_DOG_CHOICES"]
fn dogs_screen_renders() -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        pet::Pet,
        pets_menu::dogs::Layout,
    };
    let breeds = crate::pet::dog::breeds();
    anyhow::ensure!(
        !breeds.is_empty(),
        "OXIDE_TEST_PETS names no dog pack, or OXIDE_TEST_DOG_CHOICES is not set"
    );
    let atlas = vanilla_test_atlas()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pets");
    std::fs::create_dir_all(&dir)?;
    for size in [(854, 480), (640, 480)] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
        crate::emote::model::layers::renderer_replaced();
        let (scale, (w, h)) = crate::hud::gui_size(size);
        let layout = Layout::new(w, h);
        let middle = |[x, y, w, h]: [f32; 4]| [(x + w / 2.) * scale, (y + h / 2.) * scale];
        let mut gui = Gui::new(true);
        let mut shoot = |gui: &Gui, name: &str, mouse: [f32; 2]| -> Result<()> {
            // Twice: the first asks for the models' texture layers, which are then uploaded.
            for _ in 0..2 {
                let mesh = gui.build(size, mouse, &atlas.ui.glyph_widths, None);
                for (layer, pixels) in crate::emote::model::layers::take_uploads() {
                    renderer.upload_player_texture(layer, &pixels);
                }
                renderer.replace_ui(&mesh, true);
            }
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("dogs-screen-{}x{}-{name}.png", size.0, size.1)))?;
            Ok(())
        };
        // The Pets screen with no pet: the dogs' square is in its grid.
        gui.options.pet = Pet::None;
        gui.open_pets();
        shoot(&gui, "pets-none", [0.; 2])?;
        // Opened with no dog chosen, the Dogs screen chooses the first of the first breed.
        gui.open_dogs(size);
        assert_eq!(gui.screen, Screen::Dogs);
        assert_eq!(gui.options.pet, Pet::Dog(breeds[0].skins[0]));
        shoot(&gui, "first", [0.; 2])?;
        // A breed far down the list, the list gone along to it, and the pointer on a skin.
        let far = breeds.len() * 3 / 4;
        gui.options.pet = Pet::Dog(*breeds[far].skins.last().unwrap());
        gui.screen = Screen::Pets;
        gui.open_dogs(size);
        assert!(gui.dog_scroll > 0);
        shoot(&gui, "far", middle(layout.skin(0)))?;
        // And back on the Pets screen, the dog is the chosen pet.
        gui.screen = Screen::Pets;
        shoot(&gui, "pets-dog", [0.; 2])?;
    }
    Ok(())
}

/// An item's name in the survival inventory and the Pets screen's note, in Beta's tooltip and
/// in release 1.6.4's.
#[test]
#[ignore = "GPU: captures item tooltips in both styles"]
fn item_tooltips_render_in_both_styles() -> Result<()> {
    use crate::{
        gui::Gui,
        inventory::{Inventory, ItemStack},
    };
    let atlas = vanilla_test_atlas()?;
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/tooltips");
    std::fs::create_dir_all(&dir)?;
    let (scale, (w, h)) = crate::hud::gui_size(size);
    // A diamond pickaxe, a stack of oak planks and a golden apple in the inventory.
    let mut inventory = Inventory::default();
    for (slot, id, count) in [(9, 278, 1), (10, 5, 64), (17, 322, 3)] {
        inventory.slots[slot] = Some(ItemStack {
            id,
            count,
            damage: 0,
        });
    }
    inventory.open_player();
    let window = inventory.window.as_ref().unwrap();
    let mut hud = crate::hud::Hud::new(20);
    let mut gui = Gui::new(true);
    gui.open_pets();
    let pets = crate::pets_menu::Layout::new(w, h);
    let mut shots = Vec::new();
    for (style, modern) in [("classic", false), ("modern", true)] {
        crate::tooltip::set_modern(modern);
        // The pickaxe at the left, and the apple at the right where a box may leave the window.
        for (name, slot) in [("pickaxe", 9), ("apple", 17)] {
            let [x, y] = crate::hud::slot_position(window, slot, (w, h));
            hud.cursor = [(x + 8.) * scale, (y + 8.) * scale];
            let (mut ui, _, window) =
                hud.build_layers(&inventory, size, &atlas.ui.glyph_widths, None);
            ui.append(window);
            renderer.replace_ui(&ui, true);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("inventory-{name}-{style}.png")))?;
            shots.push(image);
        }
        let [x, y, ..] = pets.swatch(6);
        let mouse = [(x + 5.) * scale, (y + 5.) * scale];
        let mesh = gui.build(size, mouse, &atlas.ui.glyph_widths, None);
        renderer.replace_ui(&mesh, true);
        renderer
            .capture_image()?
            .save(dir.join(format!("pets-color-{style}.png")))?;
    }
    crate::tooltip::set_modern(false);
    // The same item is named in another box.
    assert_ne!(shots[0], shots[2]);
    assert_ne!(shots[1], shots[3]);
    Ok(())
}

/// The notes that are not an item's name, in Beta's tooltip box and in release 1.6.4's: an
/// option's hint in Video Settings and on the Performance screen, and a server's players. In
/// British English, where 1.6.4 calls its frame rate limit "Max Framerate", the Performance
/// button still says Performance. It changes the language, so it is run by itself.
#[test]
#[ignore = "GPU: captures option hints and a server's player list in both tooltip styles"]
fn option_hints_and_player_list_render() -> Result<()> {
    use crate::gui::{Gui, Screen};
    let atlas = vanilla_test_atlas()?;
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/tooltips");
    std::fs::create_dir_all(&dir)?;
    let (scale, (w, h)) = crate::hud::gui_size(size);
    // British English, if the data folder has it: the language the slip showed in.
    let british = crate::lang::apply("en_GB");
    if british {
        renderer.reload_assets(&atlas);
    }
    let mut gui = Gui::new(true);
    gui.options.language = if british { "en_GB" } else { "en_US" }.into();
    gui.servers.saved = vec![crate::servers::Server::new(
        "My Survival Server",
        "play.example.net:25565",
    )];
    gui.servers.statuses = vec![crate::servers::Status::Profile(std::sync::Arc::new(
        crate::server_directory::Profile {
            description: "The oldest Beta 1.7.3 server".into(),
            version: "Beta 1.7.3".into(),
            online: 7,
            max: 100,
            cached: false,
            hydra: false,
            icon: None,
            players: [
                "Notch",
                "jeb_",
                "Dinnerbone",
                "Grumm",
                "C418",
                "Bopogamel",
                "kappische",
            ]
            .map(String::from)
            .to_vec(),
        },
    ))];
    // Video Settings' grid starts at a sixth of the height less 14, its Performance button in
    // the second row's right cell; the Performance screen's own grid starts a row lower.
    let video_top = h / 6. - 14.;
    let performance_top = (h / 6.).min(h - 213.);
    let mut shots = Vec::new();
    for (style, modern) in [("classic", false), ("modern", true)] {
        crate::tooltip::set_modern(modern);
        for (name, screen, mouse) in [
            (
                "video-performance",
                Screen::VideoSettings,
                [w / 2. + 60., video_top + 24. + 10.],
            ),
            (
                "video-vsync",
                Screen::VideoSettings,
                [w / 2. + 80., video_top + 6. * 24. + 10.],
            ),
            (
                "performance-distance",
                Screen::Performance,
                [w / 2. - 80., performance_top + 10.],
            ),
            // The player count ends 107 right of the middle, on the first slot's second line.
            ("players", Screen::Multiplayer, [w / 2. + 100., 52.]),
            // The connection bars, at the first slot's top right.
            ("servers-bars", Screen::Multiplayer, [w / 2. + 101., 40.]),
        ] {
            gui.screen = screen;
            let mesh = gui.build(size, mouse.map(|v| v * scale), &atlas.ui.glyph_widths, None);
            renderer.replace_ui(&mesh, true);
            let image = renderer.capture_image()?;
            image.save(dir.join(format!("{name}-{style}.png")))?;
            shots.push(image);
        }
    }
    crate::tooltip::set_modern(false);
    crate::lang::apply("en_US");
    // Each note is drawn in another box in the other style.
    for i in 0..5 {
        assert!(
            shots[i] != shots[i + 5],
            "shot {i} is the same in both styles"
        );
    }
    // The list with a server chosen and another's description open.
    gui.screen = Screen::Multiplayer;
    gui.server_selected = Some(0);
    gui.server_action(crate::gui::Action::ServerDetails(0))?;
    let mesh = gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None);
    renderer.replace_ui(&mesh, true);
    renderer
        .capture_image()?
        .save(dir.join("servers-selected-and-open.png"))?;
    // Oxide Settings, saying that Discord has nothing to show.
    gui.screen = Screen::OxideSettings;
    gui.discord_unconfigured = true;
    let mesh = gui.build(size, [0.; 2], &atlas.ui.glyph_widths, None);
    renderer.replace_ui(&mesh, true);
    renderer
        .capture_image()?
        .save(dir.join("oxide-settings-discord.png"))?;
    Ok(())
}

/// Release 1.0's Creative inventory, the Creative Menu setting's other choice: from flat
/// colors, and then from 1.0's `allitems.png` where `OXIDE_TEST_ALLITEMS` names a copy of it
/// (it is Mojang's, out of 1.0's jar). It sets the data folder for the process, so it is run
/// by itself.
#[test]
#[ignore = "GPU: captures release 1.0's Creative inventory"]
fn classic_creative_inventory_renders() -> Result<()> {
    use crate::creative_inventory::{Context, Creative, Style};
    let atlas = Atlas::load(None, false)?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/creative");
    std::fs::create_dir_all(&dir)?;
    let stack = |id, count| {
        Some(crate::inventory::ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    let mut slots = [None; 45];
    slots[36] = stack(276, 1);
    slots[37] = stack(1, 64);
    slots[44] = stack(50, 33);
    let shoot = |renderer: &mut Renderer,
                 size: (u32, u32),
                 folder: &str|
     -> Result<Vec<image::RgbaImage>> {
        let (scale, (w, h)) = crate::hud::gui_size(size);
        let gui = [w as i32, h as i32];
        let mut screen = Creative::default();
        screen.set_style(Style::List);
        screen.show();
        let mut shots = Vec::new();
        // The panel is 176 by 208 in the middle: its first item, then its hotbar.
        let (left, top) = ((gui[0] - 176) / 2, (gui[1] - 208) / 2);
        for (name, mouse, scroll, held) in [
            ("top", [left + 16, top + 26], 0_i32, None),
            (
                "scrolled",
                [left + 16 + 18 * 3, top + 26 + 18 * 2],
                -6,
                None,
            ),
            ("end", [left + 16, top + 192], -99, stack(35, 7)),
        ] {
            for _ in 0..scroll.abs() {
                screen.wheel(scroll);
            }
            let ctx = Context {
                size: gui,
                mouse,
                shift: false,
                slots: &slots,
                cursor: held,
            };
            let mut b = crate::hud::Builder {
                mesh: Mesh::default(),
                scale,
                glyph_widths: &atlas.ui.glyph_widths,
            };
            let tooltip = screen.build(&ctx, &mut b);
            assert_eq!(screen.doll(gui), None);
            if let Some(item) = held {
                b.item(item, (mouse[0] - 8) as f32, (mouse[1] - 8) as f32);
            }
            if let Some(tooltip) = tooltip {
                crate::tooltip::draw(&mut b, &tooltip.lines, tooltip.mouse, gui);
            }
            renderer.replace_ui(&b.mesh, true);
            let pixels = renderer.capture_image()?;
            pixels.save(dir.join(format!("classic-{folder}-{}x{}-{name}.png", size.0, size.1)))?;
            shots.push(pixels);
        }
        Ok(shots)
    };
    // A data folder of this test's own, with 1.0's texture in it when one is named.
    let home = std::env::temp_dir().join(format!("oxide-classic-creative-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    // SAFETY: this ignored test is run alone, so no other thread reads the environment.
    unsafe { std::env::set_var("OXIDE_HOME", &home) };
    let texture = std::env::var_os("OXIDE_TEST_ALLITEMS");
    for size in [(854, 480), (640, 480)] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
        let plain = shoot(&mut renderer, size, "plain")?;
        // The list scrolls, and what is shown changes with it.
        assert!(plain[0] != plain[1] && plain[1] != plain[2]);
        // The panel's face is the grey of every container, and there is a lot of it.
        let face = |pixels: &image::RgbaImage| {
            pixels
                .pixels()
                .filter(|p| p[0] == 198 && p[1] == 198 && p[2] == 198)
                .count()
        };
        assert!(face(&plain[0]) > 5000);
        let Some(texture) = &texture else {
            continue;
        };
        let creative = crate::creative_inventory::folder();
        std::fs::create_dir_all(&creative)?;
        std::fs::copy(
            texture,
            creative.join(crate::creative_inventory::classic::TEXTURE),
        )?;
        assert!(!crate::lang::fetch::classic_creative_texture_missing());
        assert!(crate::creative_inventory::load_classic_texture());
        renderer.reload_assets(&atlas);
        let textured = shoot(&mut renderer, size, "textured")?;
        for (i, (plain, textured)) in plain.iter().zip(&textured).enumerate() {
            assert!(face(textured) > 5000, "picture {i}");
            // The first size's plain pictures were taken before the texture was there.
            assert!(size != (854, 480) || plain != textured, "picture {i}");
        }
    }
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}

/// Rei's Minimap as the mod draws it, on Beta's own terrain: the square and the round map,
/// the large map, the radar, waypoints, and each of its screens. The captures go to
/// `.local/screenshots/rei-minimap` to be looked at beside the original.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "GPU: captures Rei's Minimap, drawn by its Lua mod"]
fn rei_minimap_mod_renders() -> Result<()> {
    use crate::modding::{
        mod_api::Pointer,
        mod_events::{EntityView, HostView, PlayerView},
        mod_host::{ModHost, Status},
        mod_map,
        mod_pack::tests::scratch,
        mod_ui::Composite,
    };
    use winit::keyboard::KeyCode;

    fn copy_pack(source: &Path, target: &Path) {
        std::fs::create_dir_all(target).unwrap();
        for entry in std::fs::read_dir(source).unwrap().flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy_pack(&entry.path(), &to);
            } else {
                std::fs::copy(entry.path(), to).unwrap();
            }
        }
    }

    let atlas = vanilla_test_atlas().or_else(|_| Atlas::load(None, false))?;
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/rei-minimap");
    std::fs::create_dir_all(&dir)?;

    // Beta's terrain for a seed, around the player.
    let seed = 3257840388504953787_i64;
    let generator = crate::generation::Generator::new(seed);
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.lighting.climate = std::sync::Arc::new(crate::biome::Climate::new(seed));
    terrain.lighting.colors = std::sync::Arc::new(atlas.colors.clone());
    for cx in -10..=10 {
        for cz in -10..=10 {
            terrain.chunks.insert((cx, cz), generator.chunk(cx, cz));
        }
    }

    let root = scratch("render-rei-minimap").join("mods");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/rei-minimap");
    copy_pack(&source, &root.join("local/rei-minimap"));
    let minimap = vec![KeyCode::KeyM, KeyCode::KeyZ, KeyCode::KeyX, KeyCode::KeyC];
    let mut host = ModHost::with_keys(
        root.clone(),
        None,
        minimap.clone(),
        vec![("minimap", minimap)],
    );
    let (scale, gui) = crate::hud::gui_size(size);
    let mut view = HostView {
        in_world: true,
        singleplayer: true,
        world: "New World".into(),
        username: "Steve".into(),
        window: size,
        gui,
        gui_scale: scale,
        glyph_widths: atlas.ui.glyph_widths,
        player: PlayerView {
            position: [8.5, 70., 8.5],
            yaw: 30.,
            ..Default::default()
        },
        ..HostView::default()
    };
    let mut biomes = mod_map::Biomes::default();
    let (mut hud, mut screen) = (Composite::default(), Composite::default());
    // One frame of the game: the mods' update and frame, their maps drawn at once, their
    // textures handed over, and what they drew given to the renderer.
    let mut frame = |host: &mut ModHost, renderer: &mut Renderer, view: &HostView| {
        for _ in 0..2 {
            host.advance(view.clone(), false, Vec::new(), &[], 0.05);
            host.frame(Some(view.clone()), 0.05, true);
            let (uploads, dropped) = host.take_textures();
            for upload in uploads {
                renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
            }
            for id in dropped {
                renderer.drop_mod_texture(id);
            }
            for request in host.take_map_requests() {
                let stop = std::sync::atomic::AtomicBool::new(false);
                let rgba = mod_map::draw(&terrain, Some(seed), &request, &mut biomes, &stop)
                    .expect("the map is drawn");
                if host.map_drawn(
                    request.texture,
                    Some([request.center[0], request.center[2]]),
                ) {
                    renderer.upload_mod_texture(request.texture, request.side, request.side, &rgba);
                }
            }
        }
        host.compose(&mut hud, &mut screen);
        renderer.replace_mod_draw(&hud, &screen, u32::MAX);
        let chat = host.take_chat();
        let row = host.rows().remove(0);
        assert!(
            row.status == Status::Enabled && !chat.iter().any(|line| line.contains("error")),
            "{chat:#?}"
        );
    };
    let capture = |renderer: &Renderer, name: &str| -> Result<image::RgbaImage> {
        let pixels = renderer.capture_image()?;
        pixels.save(dir.join(format!("{name}.png")))?;
        Ok(pixels)
    };
    let press = |host: &mut ModHost,
                 renderer: &mut Renderer,
                 view: &HostView,
                 key: KeyCode,
                 frame: &mut dyn FnMut(&mut ModHost, &mut Renderer, &HostView)| {
        let mut held = view.clone();
        held.keys = vec![key];
        frame(host, renderer, &held);
        frame(host, renderer, view);
    };
    let click = |host: &mut ModHost, at: (f32, f32)| {
        host.screen_pointer(Pointer::Pressed(0), at);
        host.screen_pointer(Pointer::Released(0), at);
    };

    let blank = capture(&renderer, "0-blank")?;
    frame(&mut host, &mut renderer, &view);
    frame(&mut host, &mut renderer, &view);
    let square = capture(&renderer, "1-square")?;
    assert_ne!(blank, square);
    // The map is in the top right corner: the middle of the screen is untouched.
    assert_eq!(blank.get_pixel(427, 240), square.get_pixel(427, 240));
    assert_ne!(
        blank.get_pixel(854 - 74, 74),
        square.get_pixel(854 - 74, 74)
    );

    // The menu, and each of its pages.
    press(&mut host, &mut renderer, &view, KeyCode::KeyM, &mut frame);
    assert!(host.screen_open());
    view.screen = Some("mod");
    frame(&mut host, &mut renderer, &view);
    let menu = capture(&renderer, "2-menu")?;
    assert_ne!(square, menu);
    let centre_x = gui.0 / 2.;
    let row = |rows: f32, row: f32| ((gui.1 - rows * 10.) / 2.).floor() + row * 10. + 5.;
    for (index, name) in [
        (3., "3-minimap-options"),
        (4., "4-surface-options"),
        (5., "5-radar-options"),
        (6., "6-about"),
    ] {
        click(&mut host, (centre_x, row(7., index)));
        frame(&mut host, &mut renderer, &view);
        let page = capture(&renderer, name)?;
        assert_ne!(menu, page);
        // "Back" is under the page, in the middle.
        host.screen_key(KeyCode::Escape, None, false);
        view.screen = None;
        frame(&mut host, &mut renderer, &view);
        press(&mut host, &mut renderer, &view, KeyCode::KeyM, &mut frame);
        view.screen = Some("mod");
        frame(&mut host, &mut renderer, &view);
    }
    // Entities Radar on, from its page: the first row.
    click(&mut host, (centre_x, row(7., 5.)));
    frame(&mut host, &mut renderer, &view);
    click(&mut host, (centre_x, row(7., 0.)));
    frame(&mut host, &mut renderer, &view);
    host.screen_key(KeyCode::Escape, None, false);
    view.screen = None;
    view.entities = vec![
        EntityView {
            id: 5,
            kind: "player",
            species: 0,
            name: "Alex".into(),
            position: [20.5, 70., 8.5],
            yaw: 90.,
            pose: None,
        },
        EntityView {
            id: 6,
            kind: "animal",
            species: 90,
            name: String::new(),
            position: [8.5, 70., 30.5],
            yaw: 0.,
            pose: None,
        },
        EntityView {
            id: 7,
            kind: "mob",
            species: 50,
            name: String::new(),
            position: [-10.5, 60., -4.5],
            yaw: 200.,
            pose: None,
        },
        EntityView {
            id: 8,
            kind: "mob",
            species: 56,
            name: String::new(),
            position: [0.5, 90., 0.5],
            yaw: 0.,
            pose: None,
        },
    ];
    frame(&mut host, &mut renderer, &view);
    // A waypoint: C, a name, Enter through the fields.
    press(&mut host, &mut renderer, &view, KeyCode::KeyC, &mut frame);
    assert!(host.screen_open());
    view.screen = Some("mod");
    frame(&mut host, &mut renderer, &view);
    for letter in ["H", "o", "m", "e"] {
        host.screen_key(KeyCode::KeyH, Some(letter), false);
    }
    frame(&mut host, &mut renderer, &view);
    capture(&renderer, "7-waypoint-editor")?;
    for _ in 0..4 {
        host.screen_key(KeyCode::Enter, None, false);
    }
    assert!(!host.screen_open());
    view.screen = None;
    // Walk away from it, so that it is off the small map's edge.
    view.player.position = [8.5 + 90., 70., 8.5 - 40.];
    frame(&mut host, &mut renderer, &view);
    frame(&mut host, &mut renderer, &view);
    capture(&renderer, "8-square-radar-waypoint")?;
    view.player.position = [8.5, 70., 8.5];
    frame(&mut host, &mut renderer, &view);
    frame(&mut host, &mut renderer, &view);

    // The waypoints list.
    press(&mut host, &mut renderer, &view, KeyCode::KeyM, &mut frame);
    view.screen = Some("mod");
    frame(&mut host, &mut renderer, &view);
    let below = ((gui.1 + 70.) / 2.).floor() + 7. + 7.;
    click(&mut host, (centre_x, below));
    frame(&mut host, &mut renderer, &view);
    capture(&renderer, "9-waypoints")?;
    // Back, Keyconfig.
    click(
        &mut host,
        (centre_x - 45., ((gui.1 + 90.) / 2.).floor() + 14.),
    );
    frame(&mut host, &mut renderer, &view);
    click(&mut host, (centre_x + 65., below));
    frame(&mut host, &mut renderer, &view);
    capture(&renderer, "10-keyconfig")?;
    host.screen_key(KeyCode::Escape, None, false);
    view.screen = None;
    frame(&mut host, &mut renderer, &view);

    // The round map: Minimap Options, Map Shape.
    press(&mut host, &mut renderer, &view, KeyCode::KeyM, &mut frame);
    view.screen = Some("mod");
    frame(&mut host, &mut renderer, &view);
    click(&mut host, (centre_x, row(7., 3.)));
    frame(&mut host, &mut renderer, &view);
    click(&mut host, (centre_x, row(10., 0.)));
    frame(&mut host, &mut renderer, &view);
    host.screen_key(KeyCode::Escape, None, false);
    view.screen = None;
    frame(&mut host, &mut renderer, &view);
    frame(&mut host, &mut renderer, &view);
    let round = capture(&renderer, "11-round")?;
    assert_ne!(square, round);
    // Zoomed in, and the zoom shown under the map.
    press(&mut host, &mut renderer, &view, KeyCode::KeyZ, &mut frame);
    for _ in 0..12 {
        frame(&mut host, &mut renderer, &view);
    }
    capture(&renderer, "12-round-zoom")?;
    // The large map, with the waypoints named while the zoom key is held.
    press(&mut host, &mut renderer, &view, KeyCode::KeyX, &mut frame);
    let mut held = view.clone();
    held.keys = vec![KeyCode::KeyZ];
    frame(&mut host, &mut renderer, &view);
    frame(&mut host, &mut renderer, &held);
    let large = capture(&renderer, "13-large")?;
    assert_ne!(round, large);
    assert_ne!(blank.get_pixel(427, 300), large.get_pixel(427, 300));
    drop(host);
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
    Ok(())
}

/// Chat a Bukkit server wrapped, put together again and wrapped between words at this chat's
/// width, with Chat Omega and without; and Video Settings' warning of OpenGL.
#[test]
#[ignore = "GPU: wrapped chat and the OpenGL warning"]
fn wrapped_chat_and_opengl_warning_render() -> Result<()> {
    use crate::gui::{Gui, Screen};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/chat-wrap");
    std::fs::create_dir_all(&dir)?;
    let atlas = vanilla_test_atlas()?;
    let terrain = crate::terrain::Terrain::empty();
    let capture = |gui: &Gui, size, chat, name: &str| -> Result<()> {
        let mut renderer =
            pollster::block_on(Renderer::new(None, &Mesh::build(&terrain), &atlas, size))?;
        renderer.update_camera(&Camera::new(&terrain));
        let (mut ui, screen) = gui.build_layers(size, [0.; 2], &atlas.ui.glyph_widths, chat, None);
        ui.append(screen);
        renderer.replace_ui(&ui, true);
        renderer.capture_image()?.save(dir.join(name))?;
        Ok(())
    };
    let now = std::time::Instant::now();
    let mut chat = std::collections::VecDeque::new();
    for message in [
        "§7[Admin] §cLeo§f: does anyone know where the big spruce forest north of spawn went, I was building a cabin there",
        "<Alice> it is past the river, follow the road and turn left at https://example.com/map/forest",
    ] {
        let mut lines = crate::chat_links::tests::bukkit_wrap(message);
        lines[0].insert_str(0, crate::chat_sender::MARK);
        chat.extend(lines.into_iter().map(|line| (line, now)));
    }
    let mut gui = Gui::new(false);
    gui.open_chat(false);
    for (width, omega) in [(480, true), (480, false), (320, true)] {
        gui.options.chat_width = width;
        gui.options.chat_oxide_mark = omega;
        let name = format!("chat-{width}-{omega}.png");
        capture(&gui, (1920, 1080), Some(&chat), &name)?;
    }
    let mut gui = Gui::new(true);
    gui.screen = Screen::VideoSettings;
    gui.options.graphics_backend = crate::settings::GraphicsBackend::OpenGl;
    capture(&gui, (640, 480), None, "opengl.png")?;
    gui.graphics_backend_override = Some(crate::settings::GraphicsBackend::Vulkan);
    capture(&gui, (640, 480), None, "opengl-override.png")?;
    // The three ways to have come to OpenGL, each with its own advice, at the smallest screen.
    use crate::settings::GraphicsBackend::{Auto, OpenGl};
    for (name, saved, launch) in [
        ("saved", OpenGl, None),
        ("auto", Auto, None),
        ("launch", Auto, Some(OpenGl)),
    ] {
        let mut gui = Gui::new(true);
        gui.startup_graphics_backend = saved;
        gui.graphics_backend_override = launch;
        gui.warn_of_opengl_launch();
        // Ticked in one of them.
        gui.options.opengl_warning = name != "auto";
        capture(&gui, (640, 480), None, &format!("warning-{name}.png"))?;
    }
    Ok(())
}

/// Release 1.6.4's tab list: two columns for 33 players, a nickname in its colour, and the Oxide
/// mark before the Oxide players' names; each player's head (a skin that came, and Beta's own
/// before one has) and their connection's bars; and the mark in chat, white beside a coloured name
/// and fading with its line. Without a Hydra server's list, the list says it has only those
/// nearby, and has no bars.
#[test]
#[ignore = "GPU: the tab list and the Oxide mark in chat"]
fn player_list_and_oxide_marks_render() -> Result<()> {
    use crate::{
        gui::{Gui, Screen},
        hud::TabList,
        hud::{Hud, OXIDE_MARK},
        hydra_flags::{FLAG_OXIDE, ListedPlayer},
        inventory::Inventory,
        network::PlayerList,
    };
    use std::{
        collections::VecDeque,
        time::{Duration, Instant},
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/player-list");
    std::fs::create_dir_all(&dir)?;
    let atlas = vanilla_test_atlas()?;
    let terrain = crate::terrain::Terrain::empty();
    let size = (960, 720);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::build(&terrain), &atlas, size))?;
    renderer.update_camera(&Camera::new(&terrain));
    let listed = |name: &str, display_name: &str, oxide: bool| ListedPlayer {
        name: name.into(),
        display_name: display_name.into(),
        flags: if oxide { FLAG_OXIDE } else { 0 },
        ping: None,
    };
    // A skin whose face is red, with a blue hat over its left half.
    let mut skin = image::RgbaImage::new(64, 64);
    for y in 8..16 {
        for x in 8..16 {
            skin.put_pixel(x, y, image::Rgba([220, 40, 40, 255]));
        }
        for x in 40..44 {
            skin.put_pixel(x, y, image::Rgba([40, 40, 220, 255]));
        }
    }
    renderer.upload_player_texture(0, &skin);
    let mut players = vec![
        listed("Leo", "", true),
        listed("Notch", "\u{a7}6~Markus", false),
        listed("Alice", "", true),
    ];
    for i in 0..30 {
        players.push(listed(&format!("Player{i}"), "", i % 3 == 0));
    }
    // Good, good, middling, poor, very poor, and the rest unknown.
    for (player, ping) in players.iter_mut().zip([40, 220, 450, 800, 1500]) {
        player.ping = Some(ping);
    }
    let mut heads = vec![None; players.len()];
    heads[0] = Some(0);
    let inventory = Inventory::default();
    let mut hud = Hud::new(20);
    let mut gui = Gui::new(false);
    gui.screen = Screen::Game;
    // Chat Omega is off at first; the tab list has the mark either way.
    gui.options.chat_oxide_mark = true;
    let now = Instant::now();
    let chat = VecDeque::from([
        (
            format!("{OXIDE_MARK} \u{a7}7[Admin] \u{a7}cLeo\u{a7}f: and it fades with its line"),
            now - Duration::from_millis(9500),
        ),
        ("<Notch> no mark for another client".to_owned(), now),
        (format!("{OXIDE_MARK} <Alice> the omega is white"), now),
    ]);
    let mut capture = |hud: &Hud, name: &str| -> Result<image::RgbaImage> {
        let (mut ui, _, window) = hud.build_layers(&inventory, size, &atlas.ui.glyph_widths, None);
        let (messages, screen) =
            gui.build_layers(size, [0.; 2], &atlas.ui.glyph_widths, Some(&chat), None);
        ui.append(messages);
        ui.append(screen);
        ui.append(window);
        renderer.replace_ui(&ui, true);
        let image = renderer.capture_image()?;
        image.save(dir.join(name))?;
        Ok(image)
    };
    let without = capture(&hud, "no-list.png")?;
    hud.player_list = Some(TabList {
        list: PlayerList {
            players: players.clone(),
            complete: true,
        },
        heads: heads.clone(),
    });
    let full = capture(&hud, "list.png")?;
    assert_ne!(without, full, "the list did not draw");
    hud.player_list = Some(TabList {
        list: PlayerList {
            players: players[..3].to_vec(),
            complete: false,
        },
        heads: heads[..3].to_vec(),
    });
    capture(&hud, "nearby-only.png")?;
    // Names longer than 1.6.4's column, alone and among two columns.
    players[1].display_name = "\u{a7}c[Moderator] \u{a7}6~MarkusTheLongNamedOne".into();
    for (name, count) in [("long-names.png", 3), ("long-names-columns.png", 33)] {
        hud.player_list = Some(TabList {
            list: PlayerList {
                players: players[..count].to_vec(),
                complete: true,
            },
            heads: heads[..count].to_vec(),
        });
        capture(&hud, name)?;
    }
    // The Username screen, as it opens and with a name typed.
    let small = (320, 240);
    for (name, typed) in [("username-empty.png", ""), ("username.png", "Player_173")] {
        let mut asking = Gui::new(true);
        asking.ask_username = true;
        asking.options.username = typed.into();
        asking.open_title();
        let (mut ui, screen) =
            asking.build_layers(small, [0.; 2], &atlas.ui.glyph_widths, None, None);
        ui.append(screen);
        let mut renderer =
            pollster::block_on(Renderer::new(None, &Mesh::build(&terrain), &atlas, small))?;
        renderer.update_camera(&Camera::new(&terrain));
        renderer.replace_ui(&ui, true);
        renderer.capture_image()?.save(dir.join(name))?;
    }
    // Oxide Settings with Chat Omega on its eighth row, at the smallest screen.
    let (settings_ui, screen) = {
        let mut settings = Gui::new(true);
        settings.screen = Screen::OxideSettings;
        settings.discord_unconfigured = true;
        settings.build_layers(small, [0.; 2], &atlas.ui.glyph_widths, None, None)
    };
    let mut ui = settings_ui;
    ui.append(screen);
    let mut small_renderer =
        pollster::block_on(Renderer::new(None, &Mesh::build(&terrain), &atlas, small))?;
    small_renderer.update_camera(&Camera::new(&terrain));
    small_renderer.replace_ui(&ui, true);
    small_renderer
        .capture_image()?
        .save(dir.join("oxide-settings.png"))?;
    Ok(())
}

/// BuildCraft's blocks that stand as models of their own, as items in slots: the pipes as
/// tubes, the engines as their models at rest, the hopper, tank, frame, laser and assembly
/// table as their boxes. It installs the mod's content: run it by itself.
#[test]
#[ignore = "GPU: captures a mod's modelled blocks as items in slots; run it by itself"]
fn a_mods_modelled_blocks_as_items() -> Result<()> {
    fn copy(source: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    let mut atlas = vanilla_test_atlas()?;
    let root = std::env::temp_dir().join(format!("oxide-gpu-bc-items-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/buildcraft"),
        &root.join("mods/local/buildcraft"),
    )?;
    let mut host = crate::modding::mod_host::ModHost::new(root.join("mods"), None, Vec::new());
    let content = host
        .take_content()
        .with_context(|| format!("the mod added nothing: {:#?}", host.log(20)))?;
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(host.take_tiles().unwrap_or_default());
    drawing.paint(&mut atlas, None);
    drawing.set_item_tiles(host.take_item_tiles().unwrap_or_default());
    drawing.paint_items(&mut atlas);
    // Its items drawn as boxes: the pipes.
    let mut boxed: Vec<u16> = (content.items.iter())
        .filter(|(_, item)| !item.shape.boxes.is_empty())
        .map(|(&id, _)| id)
        .collect();
    boxed.sort_unstable();
    anyhow::ensure!(boxed.len() >= 29, "only {} items with boxes", boxed.len());
    let _installed = crate::content::Installing::new(content);

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mod-items");
    std::fs::create_dir_all(&dir)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 240)))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let mut builder = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 3.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    builder.solid([0., 0., 214., 80.], [0.55; 3]);
    let shown: [(u16, u16); 12] = [
        (230, 0),
        (241, 4),
        (242, 0),
        (244, 0),
        (231, 0),
        (231, 1),
        (231, 2),
        (236, 0),
        (246, 0),
        (248, 0),
        (249, 0),
        (243, 0),
    ];
    for (i, (id, damage)) in shown.into_iter().enumerate() {
        builder.item(
            crate::inventory::ItemStack {
                id,
                count: 1,
                damage,
            },
            4. + (i % 6) as f32 * 34.,
            8. + (i / 6) as f32 * 34.,
        );
    }
    renderer.replace_ui(&builder.mesh, true);
    renderer
        .capture_image()?
        .save(dir.join("buildcraft-items.png"))?;
    let mut builder = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 2.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    builder.solid([0., 0., 320., 120.], [0.55; 3]);
    for (i, id) in boxed.into_iter().enumerate() {
        builder.item(
            crate::inventory::ItemStack {
                id,
                count: 1,
                damage: 0,
            },
            4. + (i % 15) as f32 * 20.,
            4. + (i / 15) as f32 * 20.,
        );
    }
    renderer.replace_ui(&builder.mesh, true);
    renderer
        .capture_image()?
        .save(dir.join("buildcraft-pipe-items.png"))?;
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
