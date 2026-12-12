use super::*;
use crate::modding::mod_pack::tests::{scratch, write_mod};

/// A data folder's `mods` with these mods in `local`, each `(id, extra manifest keys, main)`.
fn mods_folder(name: &str, mods: &[(&str, &str, &str)]) -> PathBuf {
    let root = scratch(name).join("mods");
    for (id, extra, main) in mods {
        write_mod(&root.join("local"), id, extra, main);
    }
    root
}

fn host(root: &Path) -> ModHost {
    ModHost::new(
        root.to_owned(),
        None,
        vec![KeyCode::ControlLeft, KeyCode::KeyW],
    )
}

fn in_world() -> HostView {
    HostView {
        in_world: true,
        server: "play.example:25565".into(),
        username: "Steve".into(),
        ..HostView::default()
    }
}

/// One update of `seconds` with the player in a world and in control.
fn step(host: &mut ModHost, view: &HostView, seconds: f64) {
    host.advance(
        view.clone(),
        false,
        Vec::new(),
        &[KeyCode::ControlLeft, KeyCode::KeyW],
        seconds,
    );
}

fn status(host: &ModHost, id: &str) -> Status {
    host.rows()
        .into_iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("no mod {id}"))
        .status
}

fn logged(host: &ModHost, text: &str) -> bool {
    host.log(500).iter().any(|line| line.contains(text))
}

fn cleanup(root: &Path) {
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}

#[test]
fn local_mods_are_found_and_started() {
    let root = mods_folder(
        "host-found",
        &[
            (
                "second.mod",
                "",
                "return { init = function() print('second up') end }",
            ),
            ("first.mod", r#","name":"First""#, "print('first up')"),
        ],
    );
    // Neither a mod nor a pack: left alone.
    std::fs::create_dir_all(root.join("local/not-a-mod")).unwrap();
    std::fs::write(root.join("local/readme.txt"), "hello").unwrap();
    let host = host(&root);
    let rows = host.rows();
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        ["first.mod", "second.mod"]
    );
    assert_eq!(rows[0].name, "First");
    assert_eq!(rows[0].version, "1.0.0");
    assert!(rows.iter().all(|row| row.status == Status::Enabled));
    assert!(logged(&host, "first up") && logged(&host, "second up"));
    drop(host);
    cleanup(&root);
}

#[test]
fn no_mods_folder_is_no_mods() {
    let root = scratch("host-empty").join("mods");
    let mut host = host(&root);
    assert_eq!(host.rows(), []);
    step(&mut host, &in_world(), 0.05);
    assert_eq!(host.sneak_override(), None);
    assert!(host.command("/mods").unwrap()[0].contains("0 mod(s)"));
    assert_eq!(host.command("/help"), None);
    assert!(ModHost::inactive().command("/mods").unwrap()[0].contains("off"));
    cleanup(&root);
}

#[test]
fn ticks_follow_play_and_events_follow_the_session() {
    let root = mods_folder(
        "host-ticks",
        &[(
            "counter",
            "",
            r#"
            local ticks = 0
            oxide.events.on("tick", function() ticks += 1 end)
            oxide.events.on("join", function(world) print("join", world.server, ticks) end)
            oxide.events.on("leave", function() print("leave", ticks) end)
            oxide.events.on("chat", function(text) print("chat", text) end)
            "#,
        )],
    );
    let mut host = host(&root);
    let menu = HostView::default();
    // No ticks outside a world.
    for _ in 0..10 {
        step(&mut host, &menu, 0.05);
    }
    step(&mut host, &in_world(), 0.);
    assert!(logged(&host, "join play.example:25565 0"));
    // A second of play in uneven steps is twenty ticks.
    for seconds in [0.016, 0.034, 0.1, 0.05, 0.2, 0.2, 0.2, 0.2] {
        step(&mut host, &in_world(), seconds);
    }
    // Paused, nothing ticks; a stall owes at most five.
    host.advance(in_world(), true, vec!["<Alex> hello".into()], &[], 0.5);
    step(&mut host, &in_world(), 0.9);
    step(&mut host, &menu, 0.05);
    assert!(logged(&host, "chat <Alex> hello"));
    assert!(logged(&host, "leave 25"), "{:#?}", host.log(20));
    drop(host);
    cleanup(&root);
}

/// A mod that turns sneaking on and off with a key. While it is on, the sneak key works the
/// other way round.
const SNEAK_TOGGLE: &str = r#"
local toggled = false
oxide.input.bind({ id = "toggle", name = "Toggle Sneak", default = "G" }, function()
    toggled = not toggled
end)
oxide.events.on("tick", function()
    local key = oxide.input.is_down("sneak")
    oxide.player.set_sneaking(if toggled then not key else nil)
end)
"#;

fn sneak_toggle(name: &str) -> PathBuf {
    mods_folder(name, &[("sneak-toggle", "", SNEAK_TOGGLE)])
}

#[test]
fn a_sneak_toggle_holds_and_releases_the_control() {
    let root = sneak_toggle("host-sneak-toggle");
    let mut host = host(&root);
    check_sneak_toggle(&mut host, "sneak-toggle");
    drop(host);
    cleanup(&root);
}

/// Drives a sneak toggle bound to G through every case of key and toggle.
fn check_sneak_toggle(host: &mut ModHost, id: &str) {
    assert_eq!(status(host, id), Status::Enabled);
    assert_eq!(
        host.rows()
            .into_iter()
            .find(|row| row.id == id)
            .unwrap()
            .bindings,
        [("toggle".into(), "Toggle Sneak".into(), Some(KeyCode::KeyG))]
    );
    let free = in_world();
    let held = HostView {
        controls: [false, false, false, false, false, true],
        ..in_world()
    };
    let chat_open = HostView {
        screen: Some("chat"),
        ..in_world()
    };
    // Untoggled, the mod leaves sneaking to the game, key up or down.
    step(host, &free, 0.05);
    assert_eq!(host.sneak_override(), None);
    step(host, &held, 0.05);
    assert_eq!(host.sneak_override(), None);
    // Another key is not the mod's.
    assert!(!host.key_pressed(KeyCode::KeyH));
    // Toggled on: sneaking without the key, standing with it.
    assert!(host.key_pressed(KeyCode::KeyG));
    step(host, &free, 0.05);
    assert_eq!(host.sneak_override(), Some(true));
    step(host, &held, 0.05);
    assert_eq!(host.sneak_override(), Some(false));
    // A screen lets go of the sneak key, so with one open the player stays sneaking.
    step(host, &chat_open, 0.05);
    assert_eq!(host.sneak_override(), Some(true));
    // Toggled off again: back to the game.
    assert!(host.key_pressed(KeyCode::KeyG));
    step(host, &free, 0.05);
    assert_eq!(host.sneak_override(), None);
    assert_eq!(host.take_chat(), Vec::<String>::new());
}

#[test]
fn a_stopped_mod_lets_go_of_sneak() {
    let root = sneak_toggle("host-toggle-stop");
    let mut host = host(&root);
    host.key_pressed(KeyCode::KeyG);
    step(&mut host, &in_world(), 0.05);
    assert_eq!(host.sneak_override(), Some(true));
    assert!(host.command("/mods disable sneak-toggle").unwrap()[0].contains("is off"));
    assert_eq!(host.sneak_override(), None);
    assert_eq!(status(&host, "sneak-toggle"), Status::Disabled);
    // Off, its key is nobody's.
    assert!(!host.key_pressed(KeyCode::KeyG));
    drop(host);
    // The choice is remembered by the next run.
    let mut host = self::host(&root);
    assert_eq!(status(&host, "sneak-toggle"), Status::Disabled);
    assert!(host.command("/mods enable sneak-toggle").unwrap()[0].contains("is on"));
    assert_eq!(status(&host, "sneak-toggle"), Status::Enabled);
    assert!(host.key_pressed(KeyCode::KeyG));
    drop(host);
    cleanup(&root);
}

#[test]
fn bindings_can_be_changed_and_are_remembered() {
    let root = sneak_toggle("host-rebind");
    let mut host = host(&root);
    let reply = |host: &mut ModHost, line: &str| host.command(line).unwrap().join("\n");
    assert!(reply(&mut host, "/mods keys").contains("sneak-toggle toggle§f (Toggle Sneak): G"));
    // The game's own keys are not given away.
    assert!(reply(&mut host, "/mods bind sneak-toggle toggle LCONTROL").contains("game's own"));
    assert!(reply(&mut host, "/mods bind sneak-toggle toggle NOPE").contains("no key"));
    assert!(reply(&mut host, "/mods bind sneak-toggle nothing R").contains("bindings are: toggle"));
    assert!(reply(&mut host, "/mods bind nothing toggle R").contains("no mod"));
    assert!(reply(&mut host, "/mods bind sneak-toggle toggle capital").contains("CAPITAL"));
    assert!(!host.key_pressed(KeyCode::KeyG));
    assert!(host.key_pressed(KeyCode::CapsLock));
    drop(host);
    let mut host = self::host(&root);
    assert_eq!(host.rows()[0].bindings[0].2, Some(KeyCode::CapsLock));
    assert!(reply(&mut host, "/mods bind sneak-toggle toggle none").contains("NONE"));
    drop(host);
    let host = self::host(&root);
    assert_eq!(host.rows()[0].bindings[0].2, None);
    drop(host);
    cleanup(&root);
}

#[test]
fn a_default_key_already_in_use_is_not_taken() {
    let bind = |key: &str| {
        format!(
            r#"oxide.input.bind({{ id = "act", name = "Act", default = "{key}" }}, function() print(oxide.mod.id, "pressed") end)"#
        )
    };
    let root = mods_folder(
        "host-clash",
        &[
            ("a.first", "", &bind("H")),
            ("b.second", "", &bind("H")),
            ("c.zoom", "", &bind("LCONTROL")),
        ],
    );
    let mut host = host(&root);
    let keys: Vec<Option<KeyCode>> = host.rows().iter().map(|row| row.bindings[0].2).collect();
    assert_eq!(keys, [Some(KeyCode::KeyH), None, None]);
    let notices = host.take_chat().join("\n");
    assert!(notices.contains("H is in use") && notices.contains("LCONTROL is in use"));
    assert!(notices.contains("/mods bind c.zoom act <key>"));
    assert!(host.key_pressed(KeyCode::KeyH));
    assert!(logged(&host, "a.first pressed") && !logged(&host, "b.second pressed"));
    // A key another mod's binding has is refused by name.
    let reply = host.command("/mods bind b.second act H").unwrap().join("");
    assert!(reply.contains("\"Act\" of a.first"), "{reply}");
    drop(host);
    cleanup(&root);
}

#[test]
fn a_failing_mod_is_stopped_and_the_others_run_on() {
    let root = mods_folder(
        "host-fault",
        &[
            (
                "bad.mod",
                r#","name":"Bad Mod""#,
                r#"
                oxide.player.set_sneaking(true)
                oxide.events.on("tick", function() error("it broke") end)
                "#,
            ),
            (
                "good.mod",
                "",
                r#"local n = 0 oxide.events.on("tick", function() n += 1 print("good", n) end)"#,
            ),
        ],
    );
    let mut host = host(&root);
    assert_eq!(host.sneak_override(), Some(true));
    for _ in 0..4 {
        step(&mut host, &in_world(), 0.05);
    }
    assert_eq!(status(&host, "bad.mod"), Status::Enabled);
    // The first error is shown once; the rest go to the log.
    let chat = host.take_chat();
    assert_eq!(chat.len(), 1, "{chat:?}");
    assert!(chat[0].contains("Bad Mod had an error") && chat[0].contains("it broke"));
    step(&mut host, &in_world(), 0.05);
    assert!(
        matches!(status(&host, "bad.mod"), Status::Faulted(reason) if reason.contains("too many errors"))
    );
    assert!(host.take_chat()[0].contains("Bad Mod was stopped"));
    // What it held is let go, and the other mod never missed a tick.
    assert_eq!(host.sneak_override(), None);
    for _ in 0..5 {
        step(&mut host, &in_world(), 0.05);
    }
    assert!(logged(&host, "good 10"));
    assert_eq!(status(&host, "good.mod"), Status::Enabled);
    // Reloading gives it another go.
    assert!(host.command("/mods reload bad.mod").unwrap()[0].contains("on"));
    assert_eq!(status(&host, "bad.mod"), Status::Enabled);
    drop(host);
    cleanup(&root);
}

#[test]
fn hostile_mods_end_in_a_clean_fault() {
    let root = mods_folder(
        "host-hostile",
        &[
            ("loop.load", "", "while true do end"),
            (
                "loop.init",
                "",
                "return { init = function() while true do end end }",
            ),
            (
                "loop.caught",
                "",
                "while true do pcall(function() while true do end end) end",
            ),
            (
                "memory",
                r#","memory_mib":1"#,
                "local t = {} while true do t[#t + 1] = string.rep('x', 65536) .. #t end",
            ),
            ("recursion", "", "local function f() return 1 + f() end f()"),
            ("syntax", "", "this is not luau ("),
            ("escape", "", "require('../../../state')"),
            (
                "loop.tick",
                "",
                r#"oxide.events.on("tick", function() while true do end end)"#,
            ),
            (
                "fine",
                "",
                r#"oxide.events.on("tick", function() print("fine ticked") end)"#,
            ),
        ],
    );
    let started = Instant::now();
    let mut host = host(&root);
    for id in [
        "loop.load",
        "loop.init",
        "loop.caught",
        "memory",
        "recursion",
        "syntax",
        "escape",
    ] {
        assert!(
            matches!(status(&host, id), Status::Faulted(_)),
            "{id}: {:?}",
            status(&host, id)
        );
    }
    assert!(matches!(status(&host, "loop.load"), Status::Faulted(r) if r.contains("time limit")));
    assert!(matches!(status(&host, "memory"), Status::Faulted(r) if r.contains("memory")));
    for _ in 0..STRIKES {
        step(&mut host, &in_world(), 0.05);
    }
    assert!(matches!(status(&host, "loop.tick"), Status::Faulted(r) if r.contains("time limit")));
    assert_eq!(status(&host, "fine"), Status::Enabled);
    assert!(logged(&host, "fine ticked"));
    // All of it within the limits' own time, not the scripts'.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    drop(host);
    cleanup(&root);
}

#[test]
fn dependencies_order_the_mods_and_missing_ones_stop_them() {
    let root = mods_folder(
        "host-depends",
        &[
            (
                "a.app",
                r#","depends":{"z.lib":">=1.0"}"#,
                "print('app up')",
            ),
            ("z.lib", "", "print('lib up')"),
            ("needs.missing", r#","depends":{"not.here":"*"}"#, ""),
            ("needs.newer", r#","depends":{"z.lib":">=2.0"}"#, ""),
            ("needs.stopped", r#","depends":{"needs.missing":"*"}"#, ""),
            ("ring.one", r#","depends":{"ring.two":"*"}"#, ""),
            ("ring.two", r#","depends":{"ring.one":"*"}"#, ""),
            ("rival", r#","conflicts":["z.lib"]"#, ""),
        ],
    );
    let host = host(&root);
    let ids: Vec<String> = host.rows().into_iter().map(|row| row.id).collect();
    assert!(
        ids.iter().position(|id| id == "z.lib") < ids.iter().position(|id| id == "a.app"),
        "{ids:?}"
    );
    let log = host.log(500);
    assert!(
        log.iter().position(|l| l.contains("lib up"))
            < log.iter().position(|l| l.contains("app up"))
    );
    for (id, reason) in [
        ("needs.missing", "not.here, which is not here"),
        ("needs.newer", "another version of z.lib"),
        ("needs.stopped", "needs.missing, which is not here"),
        ("ring.one", "depend on each other"),
        ("ring.two", "depend on each other"),
        ("rival", "cannot run beside z.lib"),
    ] {
        assert!(
            matches!(status(&host, id), Status::Rejected(why) if why.contains(reason)),
            "{id}: {:?}",
            status(&host, id)
        );
    }
    assert_eq!(status(&host, "a.app"), Status::Enabled);
    drop(host);
    cleanup(&root);
}

#[test]
fn a_bad_pack_is_listed_with_its_reason() {
    let root = mods_folder("host-bad-pack", &[("good", "", "")]);
    let broken = root.join("local/broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("mod.json"), "{ not json").unwrap();
    write_mod(&root.join("local"), "twin", "", "");
    let copy = root.join("local/twin-copy");
    std::fs::create_dir_all(copy.join("scripts")).unwrap();
    std::fs::copy(root.join("local/twin/mod.json"), copy.join("mod.json")).unwrap();
    std::fs::write(copy.join("scripts/main.luau"), "").unwrap();
    let mut host = host(&root);
    assert!(matches!(status(&host, "broken"), Status::Rejected(why) if why.contains("not JSON")));
    let twins: Vec<Status> = host
        .rows()
        .into_iter()
        .filter(|row| row.id == "twin")
        .map(|row| row.status)
        .collect();
    assert_eq!(twins.len(), 2);
    assert!(twins.contains(&Status::Enabled));
    assert!(
        twins
            .iter()
            .any(|s| matches!(s, Status::Rejected(why) if why.contains("already loaded")))
    );
    assert!(host.command("/mods enable broken").unwrap()[0].contains("cannot run"));
    drop(host);
    cleanup(&root);
}

#[test]
fn storage_is_written_when_a_mod_stops_and_read_when_it_starts() {
    let root = mods_folder(
        "host-storage",
        &[(
            "counter",
            "",
            r#"
            local runs = (oxide.storage.get("runs") or 0) + 1
            oxide.storage.set("runs", runs)
            print("run", runs)
            return { shutdown = function(reason) oxide.storage.set("last", reason) end }
            "#,
        )],
    );
    let mut host = host(&root);
    assert!(logged(&host, "run 1"));
    host.command("/mods reload counter");
    assert!(logged(&host, "run 2"));
    drop(host);
    let saved: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("data/local/counter/storage.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved, serde_json::json!({ "runs": 2, "last": "exit" }));
    let host = self::host(&root);
    assert!(logged(&host, "run 3"));
    drop(host);
    cleanup(&root);
}

#[test]
fn the_mod_being_developed_reloads_when_saved() {
    let root = scratch("host-dev");
    let dev = write_mod(&root, "dev.mod", "", "print('version one')");
    let mut host = ModHost::new(root.join("mods"), Some(dev.clone()), Vec::new());
    assert_eq!(host.rows()[0].source, Source::Dev);
    assert!(logged(&host, "version one"));
    std::fs::write(dev.join("scripts/main.luau"), "print('version two')").unwrap();
    // The folder is looked at once a second.
    step(&mut host, &in_world(), 0.05);
    assert!(!logged(&host, "version two"));
    host.last_scan = Instant::now() - Duration::from_secs(2);
    step(&mut host, &in_world(), 0.05);
    assert!(logged(&host, "version two"));
    assert!(
        host.take_chat()
            .iter()
            .any(|line| line.contains("dev.mod reloaded"))
    );
    // A save that breaks it says so, and the next good save brings it back.
    std::fs::write(dev.join("scripts/main.luau"), "print('version three'").unwrap();
    host.last_scan = Instant::now() - Duration::from_secs(2);
    step(&mut host, &in_world(), 0.05);
    assert!(matches!(status(&host, "dev.mod"), Status::Faulted(_)));
    std::fs::write(dev.join("scripts/main.luau"), "print('version four')").unwrap();
    host.last_scan = Instant::now() - Duration::from_secs(2);
    step(&mut host, &in_world(), 0.05);
    assert_eq!(status(&host, "dev.mod"), Status::Enabled);
    assert!(logged(&host, "version four"));
    drop(host);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn what_mods_ask_for_reaches_the_game_once() {
    let root = mods_folder(
        "host-commands",
        &[(
            "talker",
            r#","name":"Talker""#,
            r#"
            oxide.events.on("join", function()
                oxide.chat.print("§ahello from a mod")
                oxide.chat.send("/home")
            end)
            oxide.ui.hud("mark", function(d) d:rect(0, 0, 4, 4, 0xFF0000) end)
            "#,
        )],
    );
    let mut host = host(&root);
    step(&mut host, &in_world(), 0.05);
    assert_eq!(host.take_sends(), ["/home"]);
    let chat = host.take_chat();
    assert_eq!(chat[0], "§ahello from a mod");
    // The player is told what was said in their name.
    assert!(chat[1].contains("Talker sent: /home"));
    assert_eq!((host.take_sends().len(), host.take_chat().len()), (0, 0));
    // The HUD layer draws only when the HUD is shown.
    host.frame(0.016, false);
    assert!(!host.drew());
    host.frame(0.016, true);
    assert!(host.drew());
    let mut builder = crate::hud::Builder {
        mesh: Default::default(),
        scale: 2.,
        glyph_widths: &[6; 256],
    };
    host.append_hud(&mut builder);
    assert_eq!(builder.mesh.vertices.len(), 4);
    drop(host);
    cleanup(&root);
}

#[test]
fn the_latest_mod_to_hold_sneak_wins() {
    let root = mods_folder(
        "host-sneak",
        &[
            (
                "a.up",
                "",
                r#"oxide.events.on("chat", function() oxide.player.set_sneaking(false) end)"#,
            ),
            ("b.down", "", "oxide.player.set_sneaking(true)"),
        ],
    );
    let mut host = host(&root);
    assert_eq!(host.sneak_override(), Some(true));
    host.advance(in_world(), false, vec!["now".into()], &[], 0.05);
    assert_eq!(host.sneak_override(), Some(false));
    host.command("/mods disable a.up");
    assert_eq!(host.sneak_override(), Some(true));
    drop(host);
    cleanup(&root);
}

#[test]
fn the_folder_is_read_again_without_disturbing_what_runs() {
    let root = mods_folder(
        "host-rescan",
        &[(
            "steady",
            "",
            r#"local n = 0 oxide.events.on("tick", function() n += 1 print("steady", n) end)"#,
        )],
    );
    let mut host = host(&root);
    step(&mut host, &in_world(), 0.05);
    assert!(!host.rescan());
    // A mod put in the folder joins the list and starts; the one running keeps its state.
    let added = write_mod(&root.join("local"), "added", "", "print('added up')");
    let broken = root.join("local/broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("mod.json"), "{ not json").unwrap();
    write_mod(
        &root.join("local"),
        "needs.later",
        r#","depends":{"later":"*"}"#,
        "print('needs up')",
    );
    assert!(host.rescan());
    assert!(!host.rescan());
    step(&mut host, &in_world(), 0.05);
    assert!(logged(&host, "added up") && logged(&host, "steady 2"));
    assert_eq!(status(&host, "added"), Status::Enabled);
    assert!(matches!(status(&host, "broken"), Status::Rejected(_)));
    assert!(matches!(status(&host, "needs.later"), Status::Rejected(_)));
    // A pack that is mended is read again, and a dependency that arrives lets its
    // dependant start.
    std::fs::write(
        broken.join("mod.json"),
        crate::modding::mod_pack::tests::manifest("mended", ""),
    )
    .unwrap();
    std::fs::create_dir_all(broken.join("scripts")).unwrap();
    std::fs::write(broken.join("scripts/main.luau"), "print('mended up')").unwrap();
    write_mod(&root.join("local"), "later", "", "");
    assert!(host.rescan());
    assert_eq!(status(&host, "mended"), Status::Enabled);
    assert_eq!(status(&host, "needs.later"), Status::Enabled);
    assert!(logged(&host, "mended up") && logged(&host, "needs up"));
    // A mod taken out of the folder is stopped and leaves the list.
    std::fs::remove_dir_all(&added).unwrap();
    assert!(host.rescan());
    assert!(host.rows().iter().all(|row| row.id != "added"));
    step(&mut host, &in_world(), 0.05);
    assert!(logged(&host, "steady 3"));
    assert_eq!(host.rows().len(), 4);
    drop(host);
    cleanup(&root);
}

#[test]
fn rows_carry_what_the_mods_screen_shows() {
    let root = mods_folder(
        "host-rows",
        &[(
            "shown",
            r#","name":"Shown","description":"Does a thing.""#,
            "",
        )],
    );
    let mut host = host(&root);
    let row = host.rows().remove(0);
    assert_eq!(
        (
            row.name.as_str(),
            row.version.as_str(),
            row.description.as_str()
        ),
        ("Shown", "1.0.0", "Does a thing.")
    );
    assert_eq!((row.source, row.status), (Source::Local, Status::Enabled));
    assert_eq!(host.folder(), root.join("local"));
    assert!(host.active() && !ModHost::inactive().active());
    // Switched off from the screen, and still off in the next run.
    assert!(host.set_enabled("shown", false).is_ok());
    assert_eq!(host.rows()[0].status, Status::Disabled);
    drop(host);
    let mut host = self::host(&root);
    assert_eq!(host.rows()[0].status, Status::Disabled);
    assert!(host.set_enabled("shown", true).is_ok());
    assert_eq!(host.rows()[0].status, Status::Enabled);
    assert!(ModHost::inactive().set_enabled("shown", true).is_err());
    drop(host);
    cleanup(&root);
}

/// The port of ToggleSneak in `mods/toggle-sneak`, installed as a player would install it.
#[test]
fn the_toggle_sneak_port_behaves_as_the_original() {
    let root = scratch("host-toggle-sneak-port").join("mods");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/toggle-sneak");
    let target = root.join("local/toggle-sneak");
    std::fs::create_dir_all(target.join("scripts")).unwrap();
    for file in ["mod.json", "scripts/main.luau"] {
        std::fs::copy(source.join(file), target.join(file)).unwrap();
    }
    let mut host = host(&root);
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str()),
        ("ToggleSneak", "1.1.1")
    );
    check_sneak_toggle(&mut host, "toggle-sneak");
    drop(host);
    cleanup(&root);
}
