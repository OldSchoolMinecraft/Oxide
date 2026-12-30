use super::*;
use crate::modding::mod_api::Pointer;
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
                "loop.hidden",
                "",
                r#"oxide.events.on("tick", function() pcall(function() while true do end end) end)"#,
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
    // Each is stopped the first time it is stuck, with no strikes given. In the game the one
    // that ran first has spent the tick's time, and the other's turn comes in a later tick.
    for _ in 0..STRIKES - 1 {
        step(&mut host, &in_world(), 0.05);
    }
    assert!(matches!(status(&host, "loop.tick"), Status::Faulted(r) if r.contains("time limit")));
    assert!(matches!(status(&host, "loop.hidden"), Status::Faulted(r) if r.contains("time limit")));
    assert_eq!(status(&host, "fine"), Status::Enabled);
    assert!(logged(&host, "fine ticked"));
    // All of it within the limits' own time, not the scripts': three never stop loading, and
    // two never end a tick.
    let limits = 3 * LOAD_LIMIT + 2 * CALL_LIMIT;
    assert!(
        started.elapsed() < limits + Duration::from_secs(5),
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
    // Of another length each time: two saves within one tick of the file system's clock, which
    // on some systems is 16 ms long, are else the same to the host.
    std::fs::write(dev.join("scripts/main.luau"), "print('version two', 2)").unwrap();
    // The folder is looked at once a second.
    step(&mut host, &in_world(), 0.05);
    assert!(!logged(&host, "version two"));
    host.last_scan = Instant::now() - Duration::from_secs(2);
    step(&mut host, &in_world(), 0.05);
    assert!(
        logged(&host, "version two"),
        "{:?} {:?}",
        status(&host, "dev.mod"),
        host.log(500)
    );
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
    std::fs::write(dev.join("scripts/main.luau"), "print('version four', 4)").unwrap();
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
    host.frame(None, 0.016, false);
    assert!(!host.drew());
    host.frame(None, 0.016, true);
    assert!(host.drew());
    let (mut hud, mut screen) = Default::default();
    host.compose(&mut hud, &mut screen);
    assert_eq!((hud.vertices.len(), screen.vertices.len()), (4, 0));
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
fn the_toggle_sneak_port_makes_the_sneak_key_a_switch() {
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
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("ToggleSneak", "1.2.0", &Status::Enabled)
    );
    // The sneak key is the switch: the mod has no key of its own.
    assert_eq!(row.bindings, []);
    let free = in_world();
    let held = HostView {
        controls: [false, false, false, false, false, true],
        ..in_world()
    };
    let chat_open = HostView {
        screen: Some("chat"),
        ..in_world()
    };
    let frame = |host: &mut ModHost, view: &HostView| {
        host.frame(Some(view.clone()), 0.016, true);
        host.sneak_override()
    };
    // Until the key is pressed, sneaking is the game's.
    step(&mut host, &free, 0.05);
    assert_eq!(frame(&mut host, &free), None);
    // A press switches it on, however long the key is held, and it stays on when the
    // key comes up.
    assert_eq!(frame(&mut host, &held), Some(true));
    assert_eq!(frame(&mut host, &held), Some(true));
    assert_eq!(frame(&mut host, &free), Some(true));
    assert_eq!(frame(&mut host, &free), Some(true));
    // A screen lets go of the sneak key: the player stays sneaking, and closing it is
    // not a press.
    assert_eq!(frame(&mut host, &chat_open), Some(true));
    assert_eq!(frame(&mut host, &free), Some(true));
    // The next press switches it off at once, and with the key up the control is the
    // game's again.
    assert_eq!(frame(&mut host, &held), Some(false));
    assert_eq!(frame(&mut host, &held), Some(false));
    assert_eq!(frame(&mut host, &free), None);
    // A quick tap between two ticks is still a press.
    assert_eq!(frame(&mut host, &held), Some(true));
    assert_eq!(frame(&mut host, &free), Some(true));
    step(&mut host, &free, 0.05);
    assert_eq!(host.sneak_override(), Some(true));
    assert_eq!(host.take_chat(), Vec::<String>::new());
    // Switched off, the mod lets go.
    assert!(host.set_enabled("toggle-sneak", false).is_ok());
    assert_eq!(host.sneak_override(), None);
    drop(host);
    cleanup(&root);
}

/// `mods/fps-counter` draws what a mod that writes the right number there draws.
#[test]
fn the_fps_counter_counts_every_frame() {
    let root = mods_folder("host-fps-counter", &[]);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/fps-counter");
    copy_pack(&source, &root.join("local/fps-counter"));
    let mut host = host(&root);
    assert_eq!(status(&host, "fps-counter"), Status::Enabled);
    let drawn = |host: &mut ModHost, view: &HostView, frames: u32, seconds: f64| {
        step(host, view, 0.05);
        for _ in 0..frames {
            host.frame(Some(view.clone()), seconds, true);
        }
        // Past the time a HUD's last drawing is kept for.
        step(host, view, 0.05);
        host.frame(Some(view.clone()), seconds, true);
        let (mut hud, mut screen) = Default::default();
        host.compose(&mut hud, &mut screen);
        format!("{:?}", hud.vertices)
    };
    let expected = |text: &str| {
        let main = format!("oxide.ui.hud('x', function(d) d:text(2, 2, '{text}', 0xFFFFFF) end)");
        let root = mods_folder("host-fps-expected", &[("expected", "", &main)]);
        let mut host = self::host(&root);
        let picture = drawn(&mut host, &in_world(), 1, 0.016);
        drop(host);
        cleanup(&root);
        picture
    };
    let nothing = "[]";
    // Nothing until there is something to say, then the rate, slow or far past the 250 times
    // a second a HUD is drawn.
    let view = in_world();
    assert_eq!(drawn(&mut host, &view, 1, 0.015625), nothing);
    assert_eq!(drawn(&mut host, &view, 40, 0.015625), expected("64 FPS"));
    assert_eq!(
        drawn(&mut host, &view, 2000, 1. / 1024.),
        expected("1024 FPS")
    );
    // The F3 screen has the corner to itself.
    let debugging = HostView {
        debug_shown: true,
        ..in_world()
    };
    assert_eq!(drawn(&mut host, &debugging, 1, 0.015625), nothing);
    assert_ne!(drawn(&mut host, &view, 1, 0.015625), nothing);
    drop(host);
    cleanup(&root);
}

/// Copies a pack's folder, with its scripts and images, into a mods folder.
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

/// A frame with the HUD shown, then what the mods drew: vertices of the HUD layers and of
/// the open screen.
fn frame(host: &mut ModHost, view: &HostView) -> (usize, usize) {
    step(host, view, 0.05);
    host.frame(Some(view.clone()), 0.016, true);
    let (mut hud, mut screen) = Default::default();
    host.compose(&mut hud, &mut screen);
    (hud.vertices.len(), screen.vertices.len())
}

fn rei(name: &str) -> (PathBuf, ModHost) {
    let root = scratch(name).join("mods");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/rei-minimap");
    copy_pack(&source, &root.join("local/rei-minimap"));
    let taken = vec![KeyCode::ControlLeft, KeyCode::KeyW];
    let host = ModHost::new(root.clone(), None, taken);
    (root, host)
}

/// The view of a player standing in a world, with the pointer at `cursor`.
fn standing(singleplayer: bool, cursor: (f32, f32)) -> HostView {
    HostView {
        singleplayer,
        world: if singleplayer {
            "New World".into()
        } else {
            String::new()
        },
        gui: (427., 240.),
        gui_scale: 2.,
        window: (854, 480),
        cursor,
        player: crate::modding::mod_events::PlayerView {
            position: [10.5, 64., -20.5],
            yaw: 30.,
            ..Default::default()
        },
        ..in_world()
    }
}

fn healthy(host: &mut ModHost) {
    let chat = host.take_chat();
    assert!(
        status(host, "rei-minimap") == Status::Enabled
            && !chat
                .iter()
                .any(|line| line.contains("error") || line.contains("stopped")),
        "{chat:#?}\n{:#?}",
        host.log(40)
    );
}

#[test]
fn the_rei_minimap_port_draws_its_map_and_its_menu() {
    let (root, mut host) = rei("host-rei-minimap");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("Rei's Minimap", "1.8.0", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    // Its keys are the original's.
    let bound: Vec<(String, Option<KeyCode>)> = row
        .bindings
        .iter()
        .map(|(id, _, key)| (id.clone(), *key))
        .collect();
    assert_eq!(bound.len(), 10);
    for (id, key) in [
        ("menu-key", KeyCode::KeyM),
        ("toggle-zoom", KeyCode::KeyZ),
        ("toggle-large-map", KeyCode::KeyX),
        ("set-waypoint", KeyCode::KeyC),
    ] {
        assert!(bound.contains(&(id.to_owned(), Some(key))), "{bound:?}");
    }
    let view = standing(true, (0., 0.));
    // Nothing is drawn until the map has its first picture, which it asks for at once.
    assert_eq!(frame(&mut host, &view), (0, 0));
    healthy(&mut host);
    let requests = host.take_map_requests();
    assert_eq!(requests.len(), 1, "{:#?}", host.log(20));
    let request = requests[0];
    // The player's block, at the eyes; a zoom of 1 reaches four chunks; Rei's defaults.
    assert_eq!((request.center, request.radius), ([10, 65, -21], 4));
    assert!(
        !request.cave
            && request.lighting == 0
            && request.undulate
            && request.depth
            && request.transparency
            && request.environment
            && request.omit_height
            && !request.hide_snow
            && !request.slime
            && request.light_angle == -45.
    );
    assert!(host.map_drawn(request.texture, Some([10, -21])));
    let (hud, screen) = frame(&mut host, &view);
    healthy(&mut host);
    // The map, its frame, four compass letters, the arrow, and the two lines of text.
    assert!(hud > 4 * 7 && screen == 0, "{hud} {screen}");

    // M opens the menu: a screen of the mod's, with the map still drawn behind it.
    let mut pressed = view.clone();
    pressed.keys = vec![KeyCode::KeyM];
    frame(&mut host, &pressed);
    healthy(&mut host);
    assert!(host.screen_open());
    let mut menu = view.clone();
    menu.screen = Some("mod");
    let (hud, screen) = frame(&mut host, &menu);
    healthy(&mut host);
    assert!(hud > 0 && screen > 100, "{hud} {screen}");

    // The first row is "Rei's Minimap: Enable". A click on it switches the map off.
    let rows = 7.;
    let row_y = ((240. - rows * 10.) / 2_f32).floor() + 5.;
    host.screen_pointer(Pointer::Pressed(0), (213., row_y));
    host.screen_pointer(Pointer::Released(0), (213., row_y));
    healthy(&mut host);
    let (hud, _) = frame(&mut host, &menu);
    assert_eq!(hud, 0);
    host.screen_pointer(Pointer::Pressed(0), (213., row_y));
    host.screen_pointer(Pointer::Released(0), (213., row_y));
    // Escape closes the menu.
    host.screen_key(KeyCode::Escape, None, false);
    healthy(&mut host);
    assert!(!host.screen_open());
    drop(host);
    cleanup(&root);
}

const SCREEN_MOD: &str = r#"
    local keep = false
    local screen
    screen = {
        draw = function(d) d:rect(0, 0, 4, 4) end,
        mouse_pressed = function(x, y, button)
            if button == 1 then oxide.ui.close() end
            if button == 2 then error("the screen broke") end
        end,
        key_pressed = function(key)
            if key == "K" then keep = not keep end
            if key == "B" then error("the screen broke") end
            return keep
        end,
        closed = function(reason)
            print("closed: " .. reason)
            if reason == "game" then oxide.ui.open(screen) end
        end,
    }
    oxide.events.on("chat", function(line)
        if line == "open " .. oxide.mod.id then print("opened: " .. tostring(oxide.ui.open(screen))) end
    end)
"#;

/// A chat line that tells the mod `id` to open its screen.
fn open_screen(host: &mut ModHost, view: &HostView, id: &str) {
    host.advance(view.clone(), false, vec![format!("open {id}")], &[], 0.05);
}

#[test]
fn a_screen_closes_on_escape_unless_it_takes_the_key() {
    let root = mods_folder(
        "host-screen",
        &[("first", "", SCREEN_MOD), ("second", "", SCREEN_MOD)],
    );
    let mut host = host(&root);
    let view = in_world();
    assert!(!host.screen_open());
    open_screen(&mut host, &view, "first");
    assert!(host.screen_open() && logged(&host, "opened: true"));
    // Only the open screen draws, and into the screen's layer.
    assert_eq!(frame(&mut host, &view), (0, 4));
    // Escape closes it, and the mod is told why.
    host.screen_key(KeyCode::Escape, None, false);
    assert!(!host.screen_open() && logged(&host, "[first] closed: escape"));
    assert_eq!(frame(&mut host, &view), (0, 0));
    // A screen that says it took Escape stays, until Escape is pressed again at once.
    open_screen(&mut host, &view, "first");
    host.screen_key(KeyCode::KeyK, Some("k"), false);
    host.screen_key(KeyCode::Escape, None, false);
    assert!(host.screen_open());
    host.screen_key(KeyCode::Escape, None, false);
    assert!(!host.screen_open());
    // A screen whose key handler fails cannot hold the player either.
    open_screen(&mut host, &view, "first");
    host.screen_key(KeyCode::KeyB, None, false);
    assert!(host.screen_open());
    host.screen_key(KeyCode::Escape, None, false);
    assert!(host.screen_open(), "it still keeps Escape");
    host.screen_key(KeyCode::KeyK, None, false);
    host.screen_key(KeyCode::Escape, None, false);
    assert!(!host.screen_open());
    // The mod closes its own screen without being told so.
    open_screen(&mut host, &view, "first");
    let closes = host
        .log(500)
        .iter()
        .filter(|l| l.contains("closed:"))
        .count();
    host.screen_pointer(Pointer::Pressed(1), (1., 1.));
    assert!(!host.screen_open());
    assert_eq!(
        host.log(500)
            .iter()
            .filter(|l| l.contains("closed:"))
            .count(),
        closes
    );
    // Another mod's screen takes its place.
    open_screen(&mut host, &view, "first");
    open_screen(&mut host, &view, "second");
    assert!(host.screen_open() && logged(&host, "[first] closed: replaced"));
    // The game closing it lets the mod open it again; the game then shows it or not.
    host.close_screen("game");
    assert!(logged(&host, "[second] closed: game") && host.screen_open());
    // A mod that is switched off takes its screen with it.
    host.set_enabled("second", false).unwrap();
    assert!(!host.screen_open());
    assert_eq!(status(&host, "first"), Status::Enabled);
    drop(host);
    cleanup(&root);
}

/// What a HUD layer drew stands for a few milliseconds of frames, and is drawn anew at once
/// where it would be wrong: the camera under a mark in the world, a map's new picture, another
/// window or screen.
#[test]
fn a_hud_is_not_drawn_again_for_every_frame() {
    let counting = |more: &str| {
        format!(
            r#"local n = 0
            local map = oxide.world.map(64)
            oxide.input.bind({{ id = "map", default = "M" }}, function()
                map:render({{ x = 0, y = 0, z = 0 }})
            end)
            oxide.ui.hud("it", function(d) n += 1 d:rect(n, 0, 1, 1) {more} end)"#
        )
    };
    let (plain, marks) = (counting(""), counting("oxide.camera.project(0, 0, 0)"));
    let root = mods_folder(
        "host-kept",
        &[("a-plain", "", &plain), ("b-marks", "", &marks)],
    );
    let mut host = host(&root);
    let mut view = in_world();
    view.camera = Some(crate::modding::mod_events::CameraView {
        matrix: glam::Mat4::IDENTITY,
        eye: glam::DVec3::ZERO,
    });
    // How often each has drawn, which is where its rectangle is.
    let drawn = |host: &mut ModHost, view: &HostView, seconds: f64| {
        host.pass(true, false, false, seconds);
        host.frame(Some(view.clone()), seconds, true);
        let (mut hud, mut screen) = Default::default();
        host.compose(&mut hud, &mut screen);
        assert_eq!(hud.vertices.len(), 8);
        [hud.vertices[3].position[0], hud.vertices[7].position[0]]
    };
    step(&mut host, &view, 0.05);
    assert_eq!(drawn(&mut host, &view, 0.001), [1., 1.]);
    assert_eq!(drawn(&mut host, &view, 0.001), [1., 1.]);
    assert_eq!(drawn(&mut host, &view, 0.001), [1., 1.]);
    assert_eq!(drawn(&mut host, &view, 0.0035), [2., 2.]);
    view.camera.as_mut().unwrap().eye.x = 1.;
    assert_eq!(drawn(&mut host, &view, 0.001), [2., 3.]);
    view.gui = (100., 50.);
    assert_eq!(drawn(&mut host, &view, 0.001), [3., 4.]);
    view.screen = Some("chat");
    assert_eq!(drawn(&mut host, &view, 0.001), [4., 5.]);
    assert!(host.key_pressed(KeyCode::KeyM));
    for request in host.take_map_requests() {
        host.map_drawn(request.texture, Some([0, 0]));
    }
    // The key is the first mod's, and so is the picture.
    assert_eq!(drawn(&mut host, &view, 0.001), [5., 5.]);
    drop(host);
    cleanup(&root);
}

/// The mods have a turn when something is due in it, and not for every frame.
#[test]
fn a_turn_waits_for_something_to_be_due() {
    let main = r#"
        local timers, ticks = 0, 0
        oxide.timer.every(0.02, function() timers += 1 end)
        oxide.events.on("tick", function() ticks += 1 end)
        oxide.events.on("chat", function()
            print(`{ticks >= 19 and ticks <= 20} {timers >= 19 and timers <= 20} {ticks} {timers}`)
        end)
    "#;
    let root = mods_folder("host-due", &[("a", "", main)]);
    let mut host = host(&root);
    let view = in_world();
    // Going into the world is told at once.
    assert!(host.pass(true, false, false, 0.));
    host.advance(view.clone(), false, Vec::new(), &[], 0.);
    let mut turns = 0;
    for _ in 0..1000 {
        if host.pass(true, false, false, 0.001) {
            turns += 1;
            host.advance(view.clone(), false, Vec::new(), &[], 0.);
        }
    }
    assert!(turns < 80, "{turns} turns");
    // A second of play: each tick in its time, each timer in its own (a tick at the least), and a line of chat at once.
    assert!(host.pass(true, false, true, 0.));
    host.advance(view, false, vec!["said".into()], &[], 0.);
    assert!(logged(&host, "true true"), "{:?}", host.log(5));
    drop(host);
    cleanup(&root);
}

/// However long one mod takes over a frame, the others' HUD layers and the open screen are
/// drawn in it: they do not flash, or stay away for good.
#[test]
fn a_slow_mod_does_not_keep_the_others_from_drawing() {
    // Nothing is left for whoever comes after the first.
    BATCH.set(Duration::from_nanos(1));
    let slow = (
        "a-slow",
        "",
        r#"oxide.render.world("slow", function() for _ = 1, 20000 do math.sqrt(2) end end)"#,
    );
    let drawing = r#"
        oxide.events.on("frame", function() print("frame") end)
        oxide.ui.hud("map", function(d) d:rect(0, 0, 10, 10, 0xFF0000) end)
        oxide.input.bind({ id = "menu", default = "M" }, function()
            oxide.ui.open({ draw = function(d) d:rect(0, 0, 5, 5, 0x00FF00) end })
        end)
    "#;
    let root = mods_folder("host-slow", &[slow, ("b-map", "", drawing)]);
    let mut host = host(&root);
    let mut view = in_world();
    view.camera = Some(crate::modding::mod_events::CameraView {
        matrix: glam::Mat4::IDENTITY,
        eye: glam::DVec3::ZERO,
    });
    for turn in 0..6 {
        assert_eq!(frame(&mut host, &view), (4, 0), "turn {turn}");
    }
    assert!(host.key_pressed(KeyCode::KeyM));
    view.screen = Some("mod");
    for turn in 0..6 {
        assert_eq!(frame(&mut host, &view), (4, 4), "turn {turn}");
    }
    drop(host);
    cleanup(&root);
}

#[test]
fn a_stopped_mod_gives_up_its_images_and_maps() {
    let root = mods_folder(
        "host-textures",
        &[(
            "painter",
            "",
            r#"
            local dot = oxide.assets.image("dot.png")
            local map = oxide.world.map(64)
            oxide.events.on("tick", function() map:render({ x = 1, y = 2, z = 3 }) end)
            oxide.ui.hud("dot", function(d) d:image(dot, 0, 0, 2, 2) end)
            "#,
        )],
    );
    let assets = root.join("local/painter/assets");
    std::fs::create_dir_all(&assets).unwrap();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([9, 8, 7, 255]))
        .save(assets.join("dot.png"))
        .unwrap();
    let mut host = host(&root);
    assert_eq!(
        status(&host, "painter"),
        Status::Enabled,
        "{:#?}",
        host.log(20)
    );
    // The image's pixels and the map's clear ones wait for the renderer.
    let (uploads, dropped) = host.take_textures();
    assert_eq!(
        uploads
            .iter()
            .map(|u| (u.width, u.height))
            .collect::<Vec<_>>(),
        [(2, 2), (64, 64)]
    );
    assert!(dropped.is_empty());
    assert_eq!(uploads[0].rgba, [9, 8, 7, 255].repeat(4));
    let (image, map) = (uploads[0].id, uploads[1].id);
    step(&mut host, &in_world(), 0.05);
    let requests = host.take_map_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!((requests[0].texture, requests[0].center), (map, [1, 2, 3]));
    // The mod asks again only once its picture is there, or could not be drawn.
    step(&mut host, &in_world(), 0.05);
    assert!(host.take_map_requests().is_empty());
    assert!(host.map_drawn(map, None));
    step(&mut host, &in_world(), 0.05);
    assert_eq!(host.take_map_requests().len(), 1);
    assert!(
        !host.map_drawn(image, Some([0, 0])),
        "an image is not a map"
    );
    // Switched off, its textures are the renderer's to forget, and its picture is not waited for.
    step(&mut host, &in_world(), 0.05);
    host.set_enabled("painter", false).unwrap();
    assert!(host.take_map_requests().is_empty());
    let (uploads, dropped) = host.take_textures();
    assert!(uploads.is_empty());
    assert_eq!(dropped, [image, map]);
    assert!(!host.map_drawn(map, Some([0, 0])));
    drop(host);
    cleanup(&root);
}

/// Answers the map requests a frame made, as the game does once the picture is drawn.
fn draw_maps(host: &mut ModHost) -> Vec<crate::modding::mod_events::MapRequest> {
    let requests = host.take_map_requests();
    for request in &requests {
        host.map_drawn(
            request.texture,
            Some([request.center[0], request.center[2]]),
        );
    }
    requests
}

#[test]
fn the_rei_minimap_port_honours_a_servers_welcome() {
    let (root, mut host) = rei("host-rei-welcome");
    let view = standing(false, (0., 0.));
    frame(&mut host, &view);
    draw_maps(&mut host);
    healthy(&mut host);
    // On a server nothing is allowed until its welcome line says so. Other chat is not it.
    host.advance(
        view.clone(),
        false,
        vec!["§0§0§e§f no codes".into(), "<Alex> §0§0§1 hello".into()],
        &[],
        0.05,
    );
    assert!(host.take_chat().is_empty());
    // §1 the cave map, §2 players and §4 mobs on the radar; §7 to §d mean nothing here.
    host.advance(
        view.clone(),
        false,
        vec!["§0§0§1§2§4§7§d§e§fWelcome!".into()],
        &[],
        0.05,
    );
    assert_eq!(
        host.take_chat(),
        [
            "§E[Rei's Minimap] enabled: cavemapping.",
            "§E[Rei's Minimap] enabled: entities radar (Player, Mob)",
        ]
    );
    // Once welcomed, a second line changes nothing.
    host.advance(view.clone(), false, vec!["§0§0§3§e§f".into()], &[], 0.05);
    assert!(host.take_chat().is_empty());
    drop(host);
    cleanup(&root);

    // A server that says nothing within ten seconds is one that allows nothing.
    let (root, mut host) = rei("host-rei-no-welcome");
    frame(&mut host, &view);
    for _ in 0..11 {
        host.advance(view.clone(), false, Vec::new(), &[], 1.);
        host.frame(Some(view.clone()), 1., true);
    }
    host.advance(view.clone(), false, vec!["§0§0§1§e§f".into()], &[], 0.05);
    assert!(host.take_chat().is_empty());
    healthy(&mut host);
    drop(host);
    cleanup(&root);
}

#[test]
fn the_rei_minimap_port_keeps_waypoints_and_follows_its_keys() {
    let (root, host) = rei("host-rei-waypoints");
    // The original's options, as its option.txt would have held them: a round map, the
    // death point on.
    let storage = root.join("data/local/rei-minimap");
    std::fs::create_dir_all(&storage).unwrap();
    drop(host);
    std::fs::write(
        storage.join("storage.json"),
        r#"{"options":{"MAP_SHAPE":"ROUND","DEATH_POINT":"ENABLE","DEFAULT_ZOOM":"X2_0"}}"#,
    )
    .unwrap();
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    let view = standing(true, (0., 0.));
    frame(&mut host, &view);
    healthy(&mut host);
    let first = draw_maps(&mut host);
    // A round map lights its slopes as it turns: 45 degrees less the player's 30. The
    // zoom eases from 1 to the default of 2, and the picture covers both on the way.
    assert_eq!((first[0].light_angle, first[0].radius), (15., 4));
    let press = |host: &mut ModHost, key: KeyCode| {
        let mut held = view.clone();
        held.keys = vec![key];
        frame(host, &held);
        frame(host, &view);
    };
    // X: the large map, seventeen chunks a side, lit from its top left.
    press(&mut host, KeyCode::KeyX);
    let large = draw_maps(&mut host);
    assert_eq!((large[0].radius, large[0].light_angle), (8, -45.));
    press(&mut host, KeyCode::KeyX);
    draw_maps(&mut host);
    // Z steps the zoom on, and with the sneak key held, back.
    press(&mut host, KeyCode::KeyZ);
    let mut radius = 0;
    for _ in 0..80 {
        frame(&mut host, &view);
        if let Some(request) = draw_maps(&mut host).first() {
            radius = request.radius;
        }
    }
    assert_eq!(radius, 1, "zoom 4 reaches one chunk");
    let mut sneaking = view.clone();
    sneaking.keys = vec![KeyCode::KeyZ];
    sneaking.controls[5] = true;
    frame(&mut host, &sneaking);
    for _ in 0..80 {
        frame(&mut host, &view);
        if let Some(request) = draw_maps(&mut host).first() {
            radius = request.radius;
        }
    }
    assert_eq!(radius, 2);

    // C, let go: the editor for a new waypoint, where the player stands.
    press(&mut host, KeyCode::KeyC);
    assert!(host.screen_open());
    let mut editing = view.clone();
    editing.screen = Some("mod");
    frame(&mut host, &editing);
    for letter in ["B", "a", "s", "e", ":", "1"] {
        host.screen_key(KeyCode::KeyB, Some(letter), false);
    }
    host.screen_key(KeyCode::Backspace, None, false);
    // Return moves through the name and the three coordinates, and accepts at the last.
    for _ in 0..4 {
        assert!(host.screen_open());
        host.screen_key(KeyCode::Enter, None, false);
    }
    assert!(!host.screen_open());
    healthy(&mut host);

    // Dying with Death Point on leaves a waypoint of its own kind.
    let mut dead = view.clone();
    dead.screen = Some("death");
    frame(&mut host, &dead);
    frame(&mut host, &dead);
    healthy(&mut host);
    drop(host);
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(storage.join("storage.json")).unwrap())
            .unwrap();
    let points = saved["points:New World"]["0"]
        .as_array()
        .expect("the overworld's waypoints");
    assert_eq!(points.len(), 2, "{saved:#}");
    // The name: the colon was refused and the 1 rubbed out. Then the player's block at
    // the eyes, switched on, and its kind.
    assert_eq!(points[0][0], "Base");
    assert_eq!(
        (
            points[0][1].as_i64(),
            points[0][2].as_i64(),
            points[0][3].as_i64()
        ),
        (Some(10), Some(65), Some(-21))
    );
    assert_eq!(
        (points[0][4].as_bool(), points[0][6].as_i64()),
        (Some(true), Some(0))
    );
    assert_eq!(points[1][0], "Death Point");
    assert_eq!(points[1][6].as_i64(), Some(1));
    // The options were not touched: nothing saved them again.
    assert_eq!(saved["options"]["MAP_SHAPE"], "ROUND");

    // The waypoints are there again the next time the world is entered.
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    frame(&mut host, &view);
    assert_eq!(
        host.take_chat(),
        ["§E[Rei's Minimap] 2 Waypoints loaded for New World"]
    );
    drop(host);
    cleanup(&root);
}

#[test]
#[ignore = "timing: prints how long the Rei mod's frame takes"]
fn rei_minimap_frame_cost() {
    let (root, mut host) = rei("host-rei-cost");
    let mut view = standing(true, (100., 100.));
    view.entities = (0..60)
        .map(|i| crate::modding::mod_events::EntityView {
            id: i,
            kind: if i % 2 == 0 { "animal" } else { "mob" },
            species: if i % 2 == 0 { 90 } else { 50 },
            name: String::new(),
            position: [
                10.5 + f64::from(i % 9) * 3.,
                64.,
                -20.5 + f64::from(i / 9) * 3.,
            ],
            yaw: 0.,
            invisible: false,
            pose: None,
        })
        .collect::<Vec<_>>()
        .into();
    frame(&mut host, &view);
    draw_maps(&mut host);
    let time = |label: &str, host: &mut ModHost, view: &HostView| {
        let mut worst = std::time::Duration::ZERO;
        let started = std::time::Instant::now();
        for _ in 0..500 {
            let one = std::time::Instant::now();
            host.frame(Some(view.clone()), 0.016, true);
            worst = worst.max(one.elapsed());
            draw_maps(host);
        }
        println!(
            "{label}: mean {:?}, worst {:?}",
            started.elapsed() / 500,
            worst
        );
    };
    time("square map", &mut host, &view);
    let mut pressed = view.clone();
    pressed.keys = vec![KeyCode::KeyM];
    frame(&mut host, &pressed);
    let mut menu = view.clone();
    menu.screen = Some("mod");
    time("menu open", &mut host, &menu);
    healthy(&mut host);
    drop(host);
    cleanup(&root);
}

#[test]
fn the_rei_minimap_port_marks_waypoints_in_the_world() {
    use crate::modding::mod_events::CameraView;
    let (root, host) = rei("host-rei-markers");
    drop(host);
    // Two waypoints ten blocks north of the player, one of them switched off, and one in
    // the Nether.
    let storage = root.join("data/local/rei-minimap");
    std::fs::create_dir_all(&storage).unwrap();
    std::fs::write(
        storage.join("storage.json"),
        r#"{"points:New World":{
            "0":[["Home",10,65,-31,true,16711680,0],["Mine",10,65,-31,false,255,0]],
            "-1":[["Portal",10,65,-31,true,255,0]]}}"#,
    )
    .unwrap();
    let mut host = ModHost::new(root.clone(), None, Vec::new());
    let mut view = standing(true, (0., 0.));
    frame(&mut host, &view);
    draw_maps(&mut host);
    let (plain, _) = frame(&mut host, &view);
    healthy(&mut host);
    // With a camera looking north from the player's eyes the waypoint is in view: its
    // label's box, "Home (10m)" with its shadow, and the mark under it.
    let ahead = CameraView {
        matrix: glam::Mat4::perspective_rh(1.2, 427. / 240., 0.05, 256.),
        eye: glam::DVec3::new(10.5, 65.62, -20.5),
    };
    view.camera = Some(ahead);
    let (marked, _) = frame(&mut host, &view);
    healthy(&mut host);
    assert_eq!(marked - plain, 4 + "Home (10m)".len() * 2 * 4 + 4);
    // The mark is in the middle of the screen, a little under the label.
    let (mut hud, mut screen) = Default::default();
    host.compose(&mut hud, &mut screen);
    let mark = &hud.vertices[4 + "Home (10m)".len() * 8..][..4];
    let (left, right) = (mark[3].position[0], mark[1].position[0]);
    assert!(
        (left + 1. - 213.5).abs() < 0.5 && right - left == 2.,
        "{left} {right}"
    );
    assert!((mark[3].position[1] - 120.).abs() < 12.);
    assert_eq!(mark[0].color, [0xEB, 0x85, 0xFF, 255]);
    // With the F3 screen showing nothing of the mod's is drawn, so that it can be read.
    let mut debugging = view.clone();
    debugging.debug_shown = true;
    assert_eq!(frame(&mut host, &debugging), (0, 0));
    assert_eq!(frame(&mut host, &view).0, marked);
    // Behind the player, or with a screen open, it is not marked.
    view.camera = Some(CameraView {
        matrix: ahead.matrix * glam::Mat4::from_rotation_y(std::f32::consts::PI),
        ..ahead
    });
    assert_eq!(frame(&mut host, &view).0, plain);
    view.camera = Some(ahead);
    let mut chatting = view.clone();
    chatting.screen = Some("chat");
    assert_eq!(frame(&mut host, &chatting).0, plain);
    // In the Nether the mark is the Nether's waypoint.
    view.player.dimension = -1;
    frame(&mut host, &view);
    draw_maps(&mut host);
    let (nether, _) = frame(&mut host, &view);
    assert_eq!(nether - plain, 4 + "Portal (10m)".len() * 2 * 4 + 4);
    healthy(&mut host);
    drop(host);
    cleanup(&root);
}

/// A bundled mod from this repository's `mods/`, installed as a player would install it.
fn bundled(name: &str, id: &str) -> (PathBuf, ModHost) {
    let root = scratch(name).join("mods");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../mods")
        .join(id);
    copy_pack(&source, &root.join("local").join(id));
    let host = host(&root);
    (root, host)
}

/// A world of dark, open chunks around the origin, with the sky shut out.
fn dark_world(reach: i32) -> std::sync::Arc<crate::modding::mod_events::WorldView> {
    let mut chunk = crate::chunk::Chunk::new();
    std::sync::Arc::make_mut(&mut chunk).sky_light.inner.fill(0);
    let mut chunks = crate::chunk_map::ChunkMap::new();
    for x in -reach..=reach {
        for z in -reach..=reach {
            chunks.insert((x, z), chunk.clone());
        }
    }
    std::sync::Arc::new(crate::modding::mod_events::WorldView {
        chunks,
        rain: 0.,
        thunder: 0.,
    })
}

#[test]
fn the_better_leaves_port_draws_bushes_and_drops_leaves() {
    use crate::modding::mod_events::FREE_TILES;
    let (root, mut host) = bundled("host-better-leaves", "better-leaves");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("Better Leaves", "1.1.0", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    // Two bushy textures and five leaves, in the atlas's free tiles.
    let tiles = host.take_tiles().expect("the mod filled tiles");
    assert_eq!(
        tiles.iter().map(|slot| slot.tile).collect::<Vec<_>>(),
        FREE_TILES[..7]
    );
    assert_eq!((tiles[0].width, tiles[0].height), (32, 32));
    assert!(
        tiles[2..]
            .iter()
            .all(|slot| (slot.width, slot.height) == (8, 8))
    );
    // Each of the five leaves has something drawn in it.
    for slot in &tiles[2..] {
        assert!(slot.rgba.chunks(4).any(|pixel| pixel[3] != 0));
    }
    assert!(host.take_tiles().is_none(), "taken once");
    // The bushy textures are the cross's alone, with spruce on its own; the faces keep the
    // game's.
    let models = host.take_models().expect("the mod set a model");
    let model = models[&18];
    let mut expected = [Some(FREE_TILES[0]); 16];
    for metadata in [1, 5, 9, 13] {
        expected[metadata] = Some(FREE_TILES[1]);
    }
    assert_eq!(model.tiles, [None; 16]);
    assert!(model.cube && model.rotate && model.hide_enclosed);
    assert_eq!(
        model.cross,
        Some(crate::mesh::Cross {
            tiles: expected,
            size: 0.77,
            jitter: [0.45, 0.3, 0.45],
            shade: 0.85,
        })
    );
    let watched = host.watched_blocks().expect("the mod listens for leaves");
    assert_eq!(
        watched.iter().filter(|listened| **listened).count(),
        1,
        "leaves alone"
    );
    assert!(watched[18]);

    // Leaves over open air, with a display tick each: one in 128 drops a leaf.
    let view = HostView {
        blocks: Some(dark_world(0)),
        ..in_world()
    };
    step(&mut host, &view, 0.05);
    let hits: Vec<_> = (0..256)
        .map(|index| {
            (
                glam::IVec3::new(index % 16, 70, index / 16),
                18,
                (index % 4) as u8,
            )
        })
        .collect();
    let mut leaves = Vec::new();
    for _ in 0..60 {
        host.display_ticks(&hits);
        leaves.extend(host.take_particles());
    }
    healthy_mod(&mut host, "better-leaves");
    assert!(host.wants_world());
    // About 120 of 15360; far from none and far from all.
    assert!(leaves.len() > 40 && leaves.len() < 400, "{}", leaves.len());
    for leaf in &leaves {
        assert_eq!((leaf.lifetime, leaf.fade, leaf.collide), (300, 20, true));
        assert_eq!(
            (leaf.velocity.y, leaf.gravity, leaf.drag),
            (-0.049, 0.001, 0.98)
        );
        assert!(leaf.velocity.x.abs() <= 0.1 && leaf.velocity.z.abs() <= 0.1);
        assert!((1. ..=2.).contains(&leaf.size));
        assert!(FREE_TILES[2..7].contains(&leaf.tile));
        assert_eq!(leaf.position.y, 70.);
        // The colour follows the tree: ColorizerFoliage's pine, birch and basic.
        let kind = (leaf.position.x as i32 + leaf.position.z as i32 * 16) % 4;
        let color = match kind {
            1 | 3 => 0x619961,
            2 => 0x80A755,
            _ => 0x48B518,
        };
        assert_eq!(leaf.tint, crate::biome::rgb(color));
    }
    assert!(leaves.iter().any(|leaf| leaf.flip) && leaves.iter().any(|leaf| !leaf.flip));
    // Leaves with something under them drop nothing.
    let mut floor = crate::chunk::Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            std::sync::Arc::make_mut(&mut floor).set_block(glam::IVec3::new(x, 69, z), 18, 0);
        }
    }
    let view = HostView {
        blocks: Some(std::sync::Arc::new(crate::modding::mod_events::WorldView {
            chunks: [((0, 0), floor)].into(),
            rain: 0.,
            thunder: 0.,
        })),
        ..in_world()
    };
    step(&mut host, &view, 0.05);
    for _ in 0..30 {
        host.display_ticks(&hits);
    }
    assert!(host.take_particles().is_empty());

    // Switched off, the game is given the atlas and the leaves back.
    assert!(host.set_enabled("better-leaves", false).is_ok());
    assert_eq!(host.take_tiles(), Some(Vec::new()));
    assert_eq!(host.take_models(), Some(BTreeMap::new()));
    assert!(host.watched_blocks().is_none());
    drop(host);
    cleanup(&root);
}

fn healthy_mod(host: &mut ModHost, id: &str) {
    let chat = host.take_chat();
    assert!(
        status(host, id) == Status::Enabled
            && !chat
                .iter()
                .any(|line| line.contains("error") || line.contains("stopped")),
        "{chat:#?}\n{:#?}",
        host.log(40)
    );
}

#[test]
fn the_cave_sounds_port_plays_in_the_dark_on_servers() {
    let (root, mut host) = bundled("host-cave-sounds", "cave-sounds");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("Cave Sounds", "1.0.0", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    let eyes = glam::DVec3::new(8.5, 40. + 1.62, 8.5);
    let player = crate::modding::mod_events::PlayerView {
        position: [8.5, 40., 8.5],
        ..Default::default()
    };
    // In singleplayer the game plays them itself: the mod does not so much as look.
    let alone = HostView {
        singleplayer: true,
        blocks: Some(dark_world(1)),
        player,
        ..in_world()
    };
    for _ in 0..100 {
        step(&mut host, &alone, 0.05);
    }
    assert!(!host.wants_world() && host.take_sounds().is_empty());
    healthy_mod(&mut host, "cave-sounds");

    // On a server, in the dark: World.soundCounter runs out within ten minutes, and then
    // a block near enough is soon picked.
    let view = HostView {
        blocks: Some(dark_world(1)),
        player,
        ..in_world()
    };
    let mut sounds = Vec::new();
    let mut ticks = 0;
    while sounds.is_empty() && ticks < 40_000 {
        step(&mut host, &view, 0.05);
        sounds = host.take_sounds();
        ticks += 1;
    }
    healthy_mod(&mut host, "cave-sounds");
    assert_eq!(sounds.len(), 1, "after {ticks} ticks");
    let sound = &sounds[0];
    assert_eq!(sound.name, "ambient.cave.cave");
    assert_eq!(sound.volume, 0.7);
    assert!((0.8..=1.0).contains(&sound.pitch));
    let at = glam::DVec3::from_array(sound.position.expect("it sounds at a place"));
    // The middle of a block, within 8 of the player's eyes and more than 2 from them.
    assert_eq!(at - at.floor(), glam::DVec3::splat(0.5));
    let distance = at.distance(eyes);
    assert!(distance > 2. && distance < 8., "{distance}");
    // And then no other for at least five minutes.
    for _ in 0..5999 {
        step(&mut host, &view, 0.05);
    }
    assert!(host.take_sounds().is_empty());

    // In daylight nothing plays, however long it is listened for.
    drop(host);
    let mut host = self::host(&root);
    let mut lit = crate::chunk::Chunk::new();
    std::sync::Arc::make_mut(&mut lit).sky_light.inner.fill(255);
    let view = HostView {
        blocks: Some(std::sync::Arc::new(crate::modding::mod_events::WorldView {
            chunks: [((0, 0), lit)].into(),
            rain: 0.,
            thunder: 0.,
        })),
        player,
        ..in_world()
    };
    for _ in 0..13_000 {
        step(&mut host, &view, 0.05);
    }
    assert!(host.wants_world() && host.take_sounds().is_empty());
    healthy_mod(&mut host, "cave-sounds");
    drop(host);
    cleanup(&root);
}

#[test]
fn better_light_colours_every_light_and_has_them_glow() {
    let (root, mut host) = bundled("host-better-light", "better-light");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("BetterLight", "1.0.0", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    // Every block that gives light in Beta, and no other.
    let looked = host.take_looks().expect("the mod set colours");
    let mut coloured: Vec<u8> = looked.glows.iter().map(|((id, _), _)| *id).collect();
    coloured.sort_unstable();
    let lights: Vec<u8> = (0..=255)
        .filter(|id| crate::lighting::properties(*id).emission > 0)
        .collect();
    assert_eq!(coloured, lights);
    // A light is as bright as it was: its strongest channel is all there.
    for ((id, _), color) in &looked.glows {
        let most = color.iter().copied().fold(0., f32::max);
        assert!(most > 0.6 && (most == 1. || *id == 39), "{id}");
    }
    assert!(host.take_looks().is_none(), "taken once");
    let halo = host.halo().expect("the mod set a halo");
    assert!(halo.strength > 0. && (0. ..=1.).contains(&halo.spread));
    // It paints no corner any more: nothing it does is the mesher's.
    assert!(
        host.take_light_colors()
            .is_none_or(|lights| lights.is_empty())
    );
    // Switched off, the game is given its own light back.
    assert!(host.set_enabled("better-light", false).is_ok());
    let looked = host.take_looks().expect("the colours are taken back");
    assert!(looked.glows.is_empty() && looked.looks.is_none());
    assert!(host.halo().is_none());
    drop(host);
    cleanup(&root);
}

#[test]
fn the_no_fog_port_moves_the_fog_out_of_sight() {
    let (root, mut host) = bundled("host-no-fog", "no-fog");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("NoFog", "1.0.0", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    // NoFog's EntityRenderer.setupFog: the far plane times 0 and times 1000.
    assert_eq!(host.fog(), Some((0., 1000.)));
    // Switched off, the game's own fog is back.
    assert!(host.set_enabled("no-fog", false).is_ok());
    assert_eq!(host.fog(), None);
    drop(host);
    cleanup(&root);
}

/// Beta's own unused tiles all taken, as beside The Aether, mods are given those of the rows
/// below, and the weather draws from these as well.
#[test]
fn the_weather_takes_tiles_past_betas_own() {
    use crate::modding::mod_events::{FREE_TILES, TileClaims};
    let mut others = TileClaims::default();
    while others.claim().is_some_and(|tile| tile < 255) {}
    let past = FREE_TILES.iter().position(|tile| *tile == 257).unwrap();
    let (root, mut host) = bundled("host-better-weather-beside", "better-weather");
    assert_eq!(
        host.rows()[0].status,
        Status::Enabled,
        "{:#?}",
        host.log(20)
    );
    let weather = host.take_weather().flatten().expect("the mod set one");
    assert_eq!(weather.cloud_tile, FREE_TILES[past]);
    assert_eq!(
        weather.circle_tiles.unwrap(),
        FREE_TILES[past + 1..past + 7]
    );
    drop(host);
    cleanup(&root);
}

#[test]
fn the_better_weather_port_sets_its_weather_and_its_rain_sound() {
    use crate::modding::mod_events::{FREE_TILES, LoopCommand, WeatherHere};
    let (root, mut host) = bundled("host-better-weather", "better-weather");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("BetterWeather", "0.1.4", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    // The cloud's picture and the six frames of the rings, in the atlas's free tiles.
    let tiles = host.take_tiles().expect("the mod filled tiles");
    assert_eq!(
        tiles.iter().map(|slot| slot.tile).collect::<Vec<_>>(),
        FREE_TILES[..7]
    );
    assert_eq!((tiles[0].width, tiles[0].height), (32, 32));
    assert!(
        tiles[1..]
            .iter()
            .all(|slot| (slot.width, slot.height) == (16, 16))
    );
    // Legacypack has rings of its own for the mod, twice as fine: each frame is the pack's.
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/texturepacks/legacypack.zip");
    let rings = "assets/better_weather/textures/water_circles.png";
    let rings = crate::assets::pack_images(&pack, &[rings])
        .remove(0)
        .expect("Legacypack has the rings");
    assert_eq!(rings.dimensions(), (32, 192));
    let mut atlas = crate::assets::Atlas::preview();
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(tiles.clone());
    drawing.paint(&mut atlas, Some(&pack));
    let side = atlas.pixels.width() / 16;
    assert_eq!(side, 32, "the atlas is as fine as the rings");
    for (frame, slot) in (0_u32..).zip(&tiles[1..]) {
        let (x, y) = (u32::from(slot.tile % 16), u32::from(slot.tile / 16));
        let drawn = image::imageops::crop_imm(&atlas.pixels, x * side, y * side, side, side);
        let given = image::imageops::crop_imm(&rings, 0, frame * 32, 32, 32);
        assert_eq!(drawn.to_image(), given.to_image(), "frame {frame}");
    }
    // Its weather: the original's maps and its config's defaults.
    let weather = host
        .take_weather()
        .expect("the weather changed")
        .expect("the mod set one");
    assert_eq!(weather.cloud_tile, FREE_TILES[0]);
    assert_eq!(
        weather.circle_tiles,
        Some(std::array::from_fn(|frame| FREE_TILES[1 + frame]))
    );
    assert_eq!(*weather, {
        let mut expected = crate::modding::mod_weather::tests::better_weather();
        expected.cloud_tile = weather.cloud_tile;
        expected.circle_tiles = weather.circle_tiles;
        expected
    });
    assert!(host.take_weather().is_none(), "taken once");
    // The rain's sound is made ready, silent.
    let commands = host.take_loop_commands();
    let [LoopCommand::Start { id, clip }] = &commands[..] else {
        panic!("{commands:?}");
    };
    assert!(clip.starts_with(b"OggS") && clip.len() > 100_000);
    // WeatherSounds.updateSound: half the rain about, low under a roof, nothing in the dry.
    let heard = |host: &mut ModHost, weather: Option<WeatherHere>| {
        let view = HostView {
            weather,
            ..in_world()
        };
        step(host, &view, 0.05);
        host.take_loop_commands()
    };
    let here = |rain: f32, roof: bool| {
        Some(WeatherHere {
            rain,
            roof,
            cloud: 0.,
        })
    };
    let set = |volume: f32, pitch: f32| {
        vec![LoopCommand::Set {
            id: *id,
            volume,
            pitch,
        }]
    };
    assert_eq!(heard(&mut host, here(0., false)), set(0., 1.));
    assert_eq!(heard(&mut host, here(0.5, false)), set(0.25, 1.));
    assert_eq!(heard(&mut host, here(0.5, false)), [], "no change");
    assert_eq!(heard(&mut host, here(1., true)), set(0.5, 0.25));
    assert_eq!(heard(&mut host, None), set(0., 1.));
    // Its key takes the sunset's colour off the clouds and puts it back, with a line of
    // chat each time, and changes nothing the clouds are built from.
    host.take_chat();
    assert!(host.key_pressed(KeyCode::KeyG));
    let plain = host
        .take_weather()
        .expect("the weather changed")
        .expect("the mod set one");
    assert_eq!(plain.sunset_glow, 0.);
    assert!(plain.same_clouds(&weather));
    let chat = host.take_chat();
    assert!(
        chat.len() == 1 && chat[0].ends_with("clouds: off"),
        "{chat:?}"
    );
    assert!(host.key_pressed(KeyCode::KeyG));
    let again = host
        .take_weather()
        .expect("the weather changed")
        .expect("the mod set one");
    assert_eq!(*again, *weather);
    let chat = host.take_chat();
    assert!(
        chat.len() == 1 && chat[0].ends_with("clouds: on"),
        "{chat:?}"
    );
    healthy_mod(&mut host, "better-weather");
    // Switched off: the game's weather back, the sound ended, the tiles given up.
    assert!(host.set_enabled("better-weather", false).is_ok());
    assert_eq!(host.take_weather(), Some(None));
    assert_eq!(host.take_loop_commands(), [LoopCommand::Stop { id: *id }]);
    assert_eq!(host.take_tiles(), Some(Vec::new()));
    drop(host);
    cleanup(&root);
}

mod minimap;
mod play;
mod sky;
mod visitor;

#[test]
fn a_mods_chat_command_is_answered_by_it_and_sent_nowhere() {
    let root = mods_folder(
        "host-chat-commands",
        &[
            (
                "first.mod",
                "",
                r#"oxide.commands.add("ping", function(arguments, line)
                    print("ping", #arguments, arguments[1], arguments[2], line)
                end, "Answers")"#,
            ),
            (
                "second.mod",
                "",
                r#"oxide.commands.add("ping", function() print("second ping") end)
                oxide.commands.add("pong", function(arguments) print("pong", #arguments) end, "Also answers")
                oxide.commands.add("gone", function() print("gone") end)
                print("removed", oxide.commands.remove("gone"), oxide.commands.remove("gone"))"#,
            ),
        ],
    );
    let mut host = host(&root);
    step(&mut host, &in_world(), 0.05);
    // The mod's: answered here, so the game sends it nowhere.
    assert_eq!(host.command("/ping a b"), Some(Vec::new()));
    assert!(
        logged(&host, "[first.mod] ping 2 a b /ping a b"),
        "{:#?}",
        host.log(10)
    );
    // Two mods with one name: the first to start answers it.
    assert!(!logged(&host, "second ping"));
    assert_eq!(host.command("/PONG"), Some(Vec::new()));
    assert!(logged(&host, "[second.mod] pong 0"), "{:#?}", host.log(10));
    assert!(logged(&host, "removed true false"));
    // What no mod has is the game's, as before: a server's command, or chat.
    assert_eq!(host.command("/gone"), None);
    assert_eq!(host.command("/home"), None);
    assert_eq!(host.command("hello"), None);
    assert_eq!(host.command("/"), None);
    let listed = host.command("/mods commands").unwrap().join("\n");
    for line in [
        "/ping§f (first.mod): Answers",
        "/pong§f (second.mod): Also answers",
    ] {
        assert!(listed.contains(line), "{listed}");
    }
    // A mod switched off takes its commands with it.
    host.set_enabled("second.mod", false).unwrap();
    assert_eq!(host.command("/pong"), None);
    assert!(
        host.command("/mods commands")
            .unwrap()
            .join("\n")
            .contains("/ping")
    );
    drop(host);
    cleanup(&root);
}

#[test]
fn a_model_may_wear_one_of_the_games_pictures() {
    let root = mods_folder(
        "host-game-picture",
        &[(
            "wears",
            "",
            r#"print("nothing", (pcall(oxide.assets.model, "cube.geo.json", "game:nothing.png")))
            local cow = oxide.assets.model("cube.geo.json", "game:mob/cow.png")
            print("faces", cow.faces)"#,
        )],
    );
    std::fs::create_dir_all(root.join("local/wears/assets")).unwrap();
    std::fs::write(
        root.join("local/wears/assets/cube.geo.json"),
        r#"{"format_version":"1.12.0","minecraft:geometry":[{"description":
        {"identifier":"geometry.cube","texture_width":64,"texture_height":32},"bones":
        [{"name":"it","pivot":[0,0,0],"cubes":[{"origin":[-4,0,-4],"size":[8,8,8],"uv":[0,0]}]}]}]}"#,
    )
    .unwrap();
    let mut host = host(&root);
    assert!(
        logged(&host, "nothing false") && logged(&host, "faces 6"),
        "{:#?}",
        host.log(10)
    );
    // Clear until the game gives its pictures.
    let (uploads, _) = host.take_textures();
    assert_eq!(uploads.len(), 1);
    let id = uploads[0].id;
    assert!(uploads[0].rgba.iter().all(|byte| *byte == 0));
    // The game keeps a 64 by 32 picture in the top half of a square: the model, made for
    // one 64 by 32, wears that half alone, fitted.
    let picture = |top: [u8; 4], bottom: [u8; 4]| {
        let image = image::RgbaImage::from_fn(64, 64, |_, y| {
            image::Rgba(if y < 32 { top } else { bottom })
        });
        std::sync::Arc::new([("mob/cow.png".to_owned(), image)].into_iter().collect())
    };
    host.set_game_pictures("one", picture([200, 0, 0, 255], [0, 0, 200, 255]));
    assert_eq!(host.game_pictures_pack(), Some("one"));
    let (uploads, _) = host.take_textures();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].id, id);
    assert!(
        uploads[0]
            .rgba
            .chunks(4)
            .all(|pixel| pixel == [200, 0, 0, 255])
    );
    // Once, until the pack changes.
    assert!(host.take_textures().0.is_empty());
    host.set_game_pictures("two", picture([0, 200, 0, 255], [0, 0, 200, 255]));
    let (uploads, _) = host.take_textures();
    assert!(uploads.len() == 1 && uploads[0].rgba[..4] == [0, 200, 0, 255]);
    drop(host);
    cleanup(&root);
}

/// One mod's items are another's to find, by name or by the mod, and HowManyItems lists
/// them with Beta's.
#[test]
fn a_mod_finds_the_items_another_adds() {
    let root = mods_folder(
        "host-items",
        &[
            (
                "gears",
                r#","uses":["content"]"#,
                r#"oxide.items.add(4000, { name = "Copper Gear", tile = 1, names = { [1] = "Tin Gear" }, subtypes = true })"#,
            ),
            (
                "user",
                r#","uses":["content"],"depends":{"gears":"*"}"#,
                r#"
                oxide.events.on("tick", function()
                    local tin = oxide.items.find("tin gear")[1]
                    local theirs = oxide.items.list("gears")
                    if tin then
                        print("found", tin.id, tin.damage, tin.mod, #theirs, oxide.items.info(4000).name)
                    end
                end)
                "#,
            ),
        ],
    );
    let mut host = host(&root);
    let content = host
        .take_content()
        .unwrap_or_else(|| panic!("the gears mod added no item: {:#?}", host.log(20)));
    assert_eq!(content.owners.get(&4000).map(String::as_str), Some("gears"));
    let _installed = crate::content::Installing::new(content);
    assert!(
        crate::item_browser::all_items().contains(&crate::inventory::ItemStack {
            id: 4000,
            count: 1,
            damage: 1,
        })
    );
    step(&mut host, &in_world(), 0.05);
    assert!(
        logged(&host, "found 4000 1 gears 2 Copper Gear"),
        "{:#?}",
        host.log(20)
    );
    drop(host);
    cleanup(&root);
}
