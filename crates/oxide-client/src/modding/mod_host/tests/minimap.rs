//! `mods/oxide-minimap`: the minimap that was built into the game, as a mod.

use std::sync::Arc;

use super::*;
use crate::modding::{
    mod_events::{EntityView, MapRequest, PlayerView},
    mod_ui::{Composite, DEFAULT_SKIN, Source},
    old_minimap::{OldMinimap, Waypoint},
};

const ID: &str = "oxide-minimap";
/// `Welcome` and what Rei's Minimap reads as: the cave view and animals are allowed.
const WELCOME: &str = "Welcome §0§0§1§3§e§f!";

fn installed(name: &str, storage: Option<serde_json::Value>) -> PathBuf {
    let root = scratch(name).join("mods");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/oxide-minimap");
    copy_pack(&source, &root.join("local").join(ID));
    if let Some(storage) = storage {
        let data = root.join("data/local").join(ID);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("storage.json"), storage.to_string()).unwrap();
    }
    root
}

/// What the mod keeps, once it has been stopped.
fn kept(host: ModHost, root: &Path) -> serde_json::Value {
    drop(host);
    let path = root.join("data/local").join(ID).join("storage.json");
    std::fs::read(path).map_or(serde_json::Value::Null, |bytes| {
        serde_json::from_slice(&bytes).unwrap()
    })
}

fn view(singleplayer: bool) -> HostView {
    let entity = |id, kind, name: &str| EntityView {
        id,
        kind,
        species: 0,
        name: name.into(),
        position: [14.5, 64., -20.5],
        yaw: 0.,
        invisible: false,
        pose: None,
    };
    HostView {
        entities: Arc::new(vec![entity(3, "player", "Alex"), entity(4, "animal", "")]),
        player: PlayerView {
            health: 20,
            ..standing(singleplayer, (0., 0.)).player
        },
        ..standing(singleplayer, (0., 0.))
    }
}

/// A turn of the game with these lines of chat, then a frame: what was drawn on the HUD and
/// the maps asked for, which are then there.
fn play(host: &mut ModHost, view: &HostView, chat: &[&str]) -> (Composite, Vec<MapRequest>) {
    let mut view = view.clone();
    if host.screen_open() {
        view.screen = Some("mod");
    }
    let chat = chat.iter().map(|line| (*line).to_owned()).collect();
    host.advance(view.clone(), false, chat, &[], 0.05);
    host.frame(Some(view), 0.05, true);
    let maps = draw_maps(host);
    let (mut hud, mut screen) = Default::default();
    host.compose(&mut hud, &mut screen);
    healthy_mod(host, ID);
    (hud, maps)
}

/// How many players' heads are on the radar, and whether it has the animal: a square of 3
/// units in plain white.
fn radar(hud: &Composite) -> (usize, bool) {
    let heads = |batch: &&crate::modding::mod_ui::Batch| {
        batch.material.source == Source::Texture(DEFAULT_SKIN)
    };
    let heads: u32 = (hud.batches.iter().filter(heads))
        .map(|batch| batch.indices.end - batch.indices.start)
        .sum();
    let animal = hud.vertices.chunks_exact(4).any(|quad| {
        quad[0].color == [255; 4]
            && quad[0].uv == quad[1].uv
            && (quad[1].position[0] - quad[0].position[0] - 3.).abs() < 1e-3
    });
    (heads as usize / 12, animal)
}

#[test]
fn it_goes_on_from_the_map_that_was_built_in() {
    let root = installed("host-minimap-old", None);
    let mut host = ModHost::new(root.clone(), None, vec![KeyCode::KeyW]);
    let text = |pairs: &[(&str, &str)]| {
        (pairs.iter())
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    };
    let mut seen = view(true);
    seen.old_minimap = Some(Arc::new(OldMinimap {
        options: text(&[
            // Whoever installs the mod wants its map, even if they had this one off.
            ("minimap", "false"),
            ("map_zoom", "4"),
            ("map_round", "true"),
            ("map_corner", "9"),
            ("map_player_marker_color", "4"),
            ("map_radar_categories", "20"),
            ("map_follow_gui", "false"),
        ]),
        // The menu on X, whose large map went to M; the zoom key as it was.
        keys: text(&[("menu", "X"), ("large", "M"), ("zoom", "Z")]),
        waypoints: vec![Waypoint {
            name: "Home".into(),
            position: [-14, 65, 22],
            dimension: 0,
        }],
    }));
    play(&mut host, &seen, &[]);
    let keys: Vec<_> = host.rows()[0].bindings.iter().map(|row| row.2).collect();
    use KeyCode::{KeyC, KeyM, KeyX, KeyZ};
    assert_eq!(keys, [KeyX, KeyZ, KeyM, KeyC].map(Some));
    let stored = kept(host, &root);
    let settings = &stored["settings"];
    // Choices are counted from one here; what was out of range is as it starts.
    for (id, value) in [("zoom", 5), ("color", 5), ("corner", 2), ("scale", 2)] {
        assert_eq!(settings[id].as_f64(), Some(f64::from(value)), "{id}");
    }
    for (id, on) in [
        ("enabled", true),
        ("round", true),
        ("players", false),
        ("animals", true),
        ("mobs", false),
        ("slimes", true),
        ("relief", true),
    ] {
        assert_eq!(settings[id], on, "{id}");
    }
    assert_eq!(stored["world:New World"][0][0], "Home");

    // Once: what the player does after that is not undone by the old files.
    let mut changed = stored.clone();
    changed["settings"]["round"] = false.into();
    changed["settings"]["enabled"] = false.into();
    changed["world:New World"] = serde_json::json!([]);
    cleanup(&root);
    let root = installed("host-minimap-old", Some(changed));
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    play(&mut host, &seen, &[]);
    let stored = kept(host, &root);
    assert_eq!(stored["settings"]["round"], false);
    assert_eq!(stored["settings"]["enabled"], false);
    assert_eq!(stored["world:New World"].as_array().map(Vec::len), Some(0));
    cleanup(&root);
}

#[test]
fn a_server_says_what_the_map_may_show() {
    let start = |unannounced: bool| {
        let storage = serde_json::json!({ "settings":
            { "cave": true, "animals": true, "unannounced": unannounced } });
        let root = installed("host-minimap-server", Some(storage));
        (ModHost::new(root.clone(), None, Vec::new()), root)
    };
    // Eleven seconds of play: the welcome line would have come.
    let wait = |host: &mut ModHost, view: &HostView| {
        for _ in 0..220 {
            step(host, view, 0.05);
        }
    };
    let server = view(false);

    // A world of one's own: all of it.
    let (mut host, root) = start(true);
    play(&mut host, &view(true), &[]);
    let (hud, maps) = play(&mut host, &view(true), &[]);
    assert_eq!(radar(&hud), (1, true));
    assert!(maps.iter().all(|map| map.cave));
    drop(host);
    cleanup(&root);

    // A server that says nothing: no caves, and the radar once it is plain that it will not.
    let (mut host, root) = start(true);
    let (hud, maps) = play(&mut host, &server, &[]);
    assert!(!maps[0].cave && maps[0].pack);
    assert_eq!(radar(&hud), (0, false));
    wait(&mut host, &server);
    assert_eq!(radar(&play(&mut host, &server, &[]).0), (1, true));
    // Its line comes too late to change that.
    play(&mut host, &server, &[WELCOME]);
    assert_eq!(radar(&play(&mut host, &server, &[]).0), (1, true));
    drop(host);
    cleanup(&root);

    let (mut host, root) = start(false);
    play(&mut host, &server, &[]);
    wait(&mut host, &server);
    assert_eq!(radar(&play(&mut host, &server, &[]).0), (0, false));
    drop(host);
    cleanup(&root);

    // One that allows the caves and animals has no players shown, then or later.
    let (mut host, root) = start(true);
    let lines = ["§0§0§1 cave §e§f", "§0§0§e§f", WELCOME, "§0§0§2§e§f"];
    play(&mut host, &server, &[]);
    let (hud, maps) = play(&mut host, &server, &lines);
    assert_eq!(radar(&hud), (0, true));
    assert!(maps[0].cave);
    wait(&mut host, &server);
    assert_eq!(radar(&play(&mut host, &server, &[]).0), (0, true));
    // A mod switched off and on again has not forgotten it; joining again asks anew.
    host.set_enabled(ID, false).unwrap();
    host.set_enabled(ID, true).unwrap();
    play(&mut host, &server, &[]);
    assert_eq!(radar(&play(&mut host, &server, &[]).0), (0, true));
    step(&mut host, &HostView::default(), 0.05);
    play(&mut host, &server, &[]);
    assert_eq!(radar(&play(&mut host, &server, &[]).0), (0, false));
    drop(host);
    cleanup(&root);
}

#[test]
fn an_idle_map_is_not_drawn_again() {
    let root = installed("host-minimap-idle", None);
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    let mut seen = view(true);
    let asked = |host: &mut ModHost, view: &HostView| {
        let mut asked = Vec::new();
        for _ in 0..10 {
            asked.extend(play(host, view, &[]).1);
        }
        asked
    };
    let first = asked(&mut host, &seen);
    assert_eq!(first.len(), 1);
    assert_eq!((first[0].side, first[0].radius), (256, 5));
    // Walking inside what is drawn, and a change far off, ask for nothing.
    seen.player.position[0] += 6.;
    host.chunks_changed([(40, 40)].iter());
    assert_eq!(asked(&mut host, &seen), []);
    // A block set nearby, the evening, another texture pack, and walking off.
    host.chunks_changed([(1, -2)].iter());
    assert_eq!(asked(&mut host, &seen).len(), 1);
    seen.darkness = 3;
    assert_eq!(asked(&mut host, &seen).len(), 1);
    host.colours_changed();
    assert_eq!(asked(&mut host, &seen).len(), 1);
    seen.player.position[0] += 30.;
    let walked = asked(&mut host, &seen);
    assert_eq!((walked.len(), walked[0].center[0]), (1, 46));
    // The widest view needs the larger of the two textures.
    for _ in 0..5 {
        assert!(host.key_pressed(KeyCode::KeyZ));
    }
    let mut widest = 0;
    for _ in 0..10 {
        widest = (asked(&mut host, &seen).iter()).fold(widest, |side, map| side.max(map.side));
    }
    assert_eq!(widest, 512);
    drop(host);
    cleanup(&root);
}

#[test]
fn waypoints_are_named_kept_and_deleted() {
    let storage = serde_json::json!({ "settings": { "deathPoint": true } });
    let root = installed("host-minimap-points", Some(storage));
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    let mut seen = view(true);
    play(&mut host, &seen, &[]);
    assert!(host.key_pressed(KeyCode::KeyC));
    play(&mut host, &seen, &[]);
    for letter in [" ", "B", "é", "x", "§", " "] {
        host.screen_key(KeyCode::KeyB, Some(letter), false);
    }
    host.screen_key(KeyCode::Backspace, None, false);
    host.screen_key(KeyCode::Backspace, None, false);
    host.screen_key(KeyCode::Enter, None, false);
    assert!(!host.screen_open());
    // Escape leaves without one, and an empty name is none.
    play(&mut host, &seen, &[]);
    assert!(host.key_pressed(KeyCode::KeyC));
    host.screen_key(KeyCode::Enter, None, false);
    assert!(host.screen_open());
    host.screen_key(KeyCode::Escape, None, false);
    assert!(!host.screen_open());
    // Dying marks the place, once.
    for health in [0, 0, 20, 0] {
        seen.player.health = health;
        play(&mut host, &seen, &[]);
    }
    let stored = kept(host, &root);
    let points = &stored["world:New World"];
    assert_eq!(
        points.to_string(),
        r#"[["Bé",10,64,-21,0],["Death Point",10,64,-21,0]]"#
    );
    // The first is deleted from the list: Waypoints on the map's menu, then its button.
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    seen.player.health = 20;
    play(&mut host, &seen, &[]);
    let click = |host: &mut ModHost, at: (f32, f32)| {
        host.screen_pointer(Pointer::Pressed(0), at);
        play(host, &seen, &[]);
    };
    assert!(host.key_pressed(KeyCode::KeyM));
    play(&mut host, &seen, &[]);
    click(&mut host, (150., 32. + 22. + 112. + 10.));
    click(&mut host, (213.5 + 100., 50.));
    // Escape goes back to the menu, and the menu's own key closes that.
    host.screen_key(KeyCode::Escape, None, false);
    play(&mut host, &seen, &[]);
    assert!(host.screen_open());
    host.screen_key(KeyCode::KeyM, Some("m"), false);
    assert!(!host.screen_open());
    let stored = kept(host, &root);
    assert_eq!(
        stored["world:New World"].to_string(),
        r#"[["Death Point",10,64,-21,0]]"#
    );
    cleanup(&root);
}

/// Every friend's world has the same address for mods, and waypoints of its own.
#[test]
fn friends_worlds_keep_their_waypoints_apart() {
    let root = installed("host-minimap-friends", None);
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    for (friend, letter) in [("0a1b", "A"), ("2c3d", "B"), ("0a1b", "C")] {
        let mut seen = view(false);
        seen.server = "a friend's world".into();
        seen.friend = Some(friend.into());
        play(&mut host, &seen, &[]);
        assert!(host.key_pressed(KeyCode::KeyC));
        play(&mut host, &seen, &[]);
        host.screen_key(KeyCode::KeyA, Some(letter), false);
        host.screen_key(KeyCode::Enter, None, false);
        step(&mut host, &HostView::default(), 0.05);
    }
    let stored = kept(host, &root);
    let names = |key: &str| -> Vec<String> {
        let rows = stored[key].as_array().unwrap();
        (rows.iter())
            .map(|row| row[0].as_str().unwrap().into())
            .collect()
    };
    assert_eq!(names("friend:0a1b"), ["A", "C"]);
    assert_eq!(names("friend:2c3d"), ["B"]);
    cleanup(&root);
}

/// They would lie over each other in the same corner, on the same keys.
#[test]
fn it_steps_aside_for_reis_minimap() {
    let root = installed("host-minimap-both", None);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/rei-minimap");
    copy_pack(&source, &root.join("local/rei-minimap"));
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    let seen = view(true);
    let maps = |host: &mut ModHost| {
        let mut asked = Vec::new();
        for _ in 0..30 {
            asked.extend(play(host, &seen, &[]).1);
        }
        (
            asked.iter().any(|map| map.pack),
            asked.iter().any(|map| !map.pack),
        )
    };
    let keys = |host: &ModHost, id: &str| {
        let rows = host.rows();
        let row = rows.iter().find(|row| row.id == id).unwrap();
        row.bindings
            .iter()
            .filter(|(.., key)| key.is_some())
            .count()
    };
    assert_eq!(maps(&mut host), (false, true));
    assert_eq!((keys(&host, "rei-minimap"), keys(&host, ID)), (4, 0));
    // Switched off, it leaves the corner and the keys to this one.
    host.set_enabled("rei-minimap", false).unwrap();
    maps(&mut host);
    host.chunks_changed([(0, -2)].iter());
    assert_eq!(maps(&mut host), (true, false));
    assert_eq!(keys(&host, ID), 4);
    drop(host);
    cleanup(&root);
}
