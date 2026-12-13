use super::*;
use crate::modding::{
    mod_events::{Level, ModCommand},
    mod_pack::Manifest,
};

const MANIFEST: &str =
    r#"{"format":1,"id":"test.mod","name":"Test Mod","version":"1.2.0","api":"0.1"}"#;

struct Loaded {
    vm: Result<Vm, CallError>,
    state: Rc<RefCell<ModState>>,
    view: Rc<RefCell<HostView>>,
}

fn load_scripts(scripts: &[(&str, &str)], limit: Duration) -> Loaded {
    let manifest = Manifest::parse(MANIFEST.as_bytes()).unwrap();
    let state = Rc::new(RefCell::new(ModState {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.to_string(),
        ..ModState::default()
    }));
    let view = Rc::new(RefCell::new(HostView::default()));
    let pack = Pack {
        manifest,
        scripts: scripts
            .iter()
            .map(|(name, source)| ((*name).to_owned(), (*source).to_owned()))
            .collect(),
    };
    Loaded {
        vm: Vm::load(&pack, state.clone(), view.clone(), limit),
        state,
        view,
    }
}

fn load(main: &str) -> Loaded {
    load_scripts(&[("main", main)], Duration::from_millis(250))
}

/// Loads `main`, which must load cleanly.
fn running(main: &str) -> (Vm, Rc<RefCell<ModState>>, Rc<RefCell<HostView>>) {
    let loaded = load(main);
    match loaded.vm {
        Ok(vm) => (vm, loaded.state, loaded.view),
        Err(error) => panic!("the script failed to load: {}", error.message),
    }
}

fn budget() -> Budget {
    Budget::new(Duration::from_millis(50), Duration::from_secs(1))
}

fn log_of(state: &Rc<RefCell<ModState>>) -> Vec<String> {
    state
        .borrow()
        .log
        .iter()
        .map(|(_, line)| line.clone())
        .collect()
}

/// The error a script that must fail to load fails with.
fn load_error(main: &str, limit: Duration) -> CallError {
    match load_scripts(&[("main", main)], limit).vm {
        Ok(_) => panic!("the script loaded"),
        Err(error) => error,
    }
}

#[test]
fn entry_script_returns_its_callbacks() {
    let (vm, state, _) = running(
        r#"
        local mod = {}
        function mod.init() oxide.log.info("started", oxide.mod.id, oxide.mod.version) end
        function mod.shutdown(reason) oxide.log.warn("stopping:", reason) end
        return mod
        "#,
    );
    let mut errors = Vec::new();
    vm.init(&mut budget(), &mut errors);
    vm.shutdown("disable", &mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(
        state.borrow().log,
        [
            (Level::Info, "started test.mod 1.2.0".to_owned()),
            (Level::Warn, "stopping: disable".to_owned()),
        ]
    );
}

#[test]
fn script_without_callbacks_still_loads() {
    let (vm, state, _) = running(r#"print("loaded", 1 + 1, true, nil)"#);
    let mut errors = Vec::new();
    vm.init(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(log_of(&state), ["loaded 2 true nil"]);
}

#[test]
fn sandbox_has_no_way_out() {
    // Each line must hold; the script raises on the first that does not.
    let (_, state, _) = running(
        r#"
        local function refused(what, f)
            local ok = pcall(f)
            if ok then error("allowed: " .. what) end
        end
        for _, name in { "io", "package", "debug", "loadstring", "getfenv", "setfenv", "dofile", "loadfile", "newproxy" } do
            if _G[name] ~= nil then error("present: " .. name) end
        end
        for _, name in { "execute", "getenv", "remove", "rename", "exit", "tmpname" } do
            if os[name] ~= nil then error("present: os." .. name) end
        end
        assert(type(os.clock()) == "number" and type(os.time()) == "number")
        assert(type(collectgarbage("count")) == "number")
        refused("collectgarbage collect", function() collectgarbage("collect") end)
        refused("collectgarbage stop", function() collectgarbage("stop") end)
        -- The libraries and the API cannot be rewritten.
        refused("string.rep =", function() string.rep = nil end)
        refused("math.huge =", function() math.huge = 0 end)
        refused("os.time =", function() os.time = nil end)
        refused("oxide.player =", function() oxide.player = {} end)
        refused("oxide.player.position =", function() oxide.player.position = nil end)
        refused("oxide.api.major =", function() oxide.api.major = 99 end)
        refused("string metatable", function() getmetatable("").__index = {} end)
        refused("rawset on a library", function() rawset(string, "rep", nil) end)
        -- Only the pack's own scripts can be required.
        refused("require ..", function() require("../other/main") end)
        refused("require absolute", function() require("/etc/passwd") end)
        refused("require drive", function() require("C:\\Windows\\win") end)
        refused("require another mod", function() require("@other/main") end)
        refused("require missing", function() require("missing") end)
        print("held")
        "#,
    );
    assert_eq!(log_of(&state), ["held"]);
}

#[test]
fn compiled_chunks_are_never_loaded() {
    // What Luau's compiler writes for a script: it must not run when given as a script.
    let bytecode = mlua::chunk::Compiler::new()
        .compile("oxide.log.info('ran')")
        .unwrap();
    let as_text: String = bytecode.iter().map(|&byte| char::from(byte)).collect();
    let loaded = load(&as_text);
    assert!(loaded.vm.is_err());
    assert_eq!(log_of(&loaded.state), Vec::<String>::new());
}

#[test]
fn endless_loop_is_cut_off() {
    let started = Instant::now();
    let error = load_error("while true do end", Duration::from_millis(20));
    assert_eq!(error.failure, Failure::Time);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn catching_the_time_limit_does_not_buy_more() {
    let started = Instant::now();
    let error = load_error(
        r#"
        while true do
            pcall(function() while true do end end)
        end
        "#,
        Duration::from_millis(20),
    );
    assert_eq!(error.failure, Failure::Time);
    assert!(started.elapsed() < Duration::from_secs(2));
    let started = Instant::now();
    let error = load_error(
        r#"
        local function again() while true do pcall(again) end end
        again()
        "#,
        Duration::from_millis(20),
    );
    assert_eq!(error.failure, Failure::Time);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn coroutines_share_the_time_limit() {
    let error = load_error(
        "coroutine.wrap(function() while true do end end)()",
        Duration::from_millis(20),
    );
    assert_eq!(error.failure, Failure::Time);
}

#[test]
fn runaway_recursion_is_an_error_not_a_crash() {
    let error = load_error(
        "local function f() return 1 + f() end f()",
        Duration::from_secs(5),
    );
    assert_eq!(error.failure, Failure::Script);
}

#[test]
fn memory_is_capped() {
    for script in [
        // Luau keeps one copy of equal strings, so each of these is made different.
        "local t = {} while true do t[#t + 1] = string.rep('x', 1024 * 1024) .. #t end",
        "local s = 'x' while true do s = s .. s end",
        "local t = {} while true do t[#t + 1] = buffer.create(1024 * 1024) end",
        "local t = {} for i = 1, 1e9 do t[i] = i end",
    ] {
        let started = Instant::now();
        let error = load_error(script, Duration::from_secs(20));
        assert_eq!(
            error.failure,
            Failure::Memory,
            "{script}: {}",
            error.message
        );
        assert!(started.elapsed() < Duration::from_secs(10), "{script}");
    }
    // One allocation far past the limit is refused outright.
    for script in ["string.rep('x', 2^30)", "buffer.create(2^30)"] {
        assert!(load(script).vm.is_err(), "{script}");
    }
}

#[test]
fn a_mod_runs_again_after_hitting_its_limits() {
    let (vm, state, _) = running(
        r#"
        oxide.events.on("tick", function()
            if not spent then
                spent = true
                while true do end
            end
            oxide.log.info("ticked")
        end)
        "#,
    );
    let mut errors = Vec::new();
    let mut tight = Budget::new(Duration::from_millis(5), Duration::from_secs(1));
    vm.emit(&Event::Tick, &mut tight, &mut errors);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].failure, Failure::Time);
    errors.clear();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(log_of(&state), ["ticked"]);
}

#[test]
fn spent_budget_skips_callbacks() {
    let (vm, state, _) = running(r#"oxide.events.on("tick", function() print("ran") end)"#);
    let mut spent = Budget::new(Duration::from_millis(2), Duration::ZERO);
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut spent, &mut errors);
    assert_eq!((spent.skipped, errors.len()), (1, 0));
    assert_eq!(log_of(&state), Vec::<String>::new());
}

#[test]
fn script_errors_carry_their_place() {
    let (vm, _, _) = running(
        r#"
        oxide.events.on("tick", function()
            local nothing = nil
            return nothing.field
        end)
        "#,
    );
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].failure, Failure::Script);
    assert!(
        errors[0].message.contains("test.mod/scripts/main.luau:4"),
        "{}",
        errors[0].message
    );
}

#[test]
fn events_reach_their_handlers() {
    let (vm, state, _) = running(
        r#"
        local ticks = 0
        local handle = oxide.events.on("tick", function() ticks += 1 print("tick", ticks) end)
        oxide.events.on("frame", function(seconds) print("frame", seconds) end)
        oxide.events.on("join", function(world) print("join", world.singleplayer, world.server) end)
        oxide.events.on("leave", function() print("leave", oxide.events.off(handle), oxide.events.off(handle)) end)
        oxide.events.on("chat", function(text) print("chat", text) end)
        assert(not pcall(oxide.events.on, "explode", function() end))
        "#,
    );
    assert!(vm.listens("tick") && !vm.listens("explode"));
    let mut errors = Vec::new();
    let mut b = budget();
    for event in [
        Event::Join {
            server: "play.example:25565".into(),
            singleplayer: false,
        },
        Event::Join {
            server: String::new(),
            singleplayer: true,
        },
        Event::Tick,
        Event::Frame(0.25),
        Event::Chat("<Steve> hi".into()),
        Event::Leave,
        Event::Tick,
    ] {
        vm.emit(&event, &mut b, &mut errors);
    }
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        [
            "join false play.example:25565",
            "join true nil",
            "tick 1",
            "frame 0.25",
            "chat <Steve> hi",
            "leave true false",
        ]
    );
    assert!(!vm.listens("tick"));
}

#[test]
fn timers_run_when_due() {
    let (vm, state, view) = running(
        r#"
        oxide.timer.after(1, function() print("once") end)
        local beats = 0
        local beat
        beat = oxide.timer.every(0.5, function()
            beats += 1
            print("beat", beats, oxide.timer.now())
            if beats == 3 then oxide.timer.cancel(beat) end
        end)
        local never = oxide.timer.after(0.1, function() print("never") end)
        assert(oxide.timer.cancel(never) and not oxide.timer.cancel(never))
        assert(not pcall(oxide.timer.after, -1, function() end))
        assert(not pcall(oxide.timer.after, 0/0, function() end))
        "#,
    );
    let mut errors = Vec::new();
    for now in [0.25, 0.5, 1., 1.5, 2., 9.] {
        view.borrow_mut().now = now;
        vm.run_timers(now, &mut budget(), &mut errors);
    }
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        ["beat 1 0.5", "once", "beat 2 1", "beat 3 1.5"]
    );
    assert!(!vm.has_timers());
}

#[test]
fn storage_keeps_plain_data() {
    let (_, state, _) = running(
        r#"
        oxide.storage.set("speed", 10)
        oxide.storage.set("name", "Steve")
        oxide.storage.set("on", true)
        oxide.storage.set("list", { 1, 2, { deep = "yes" } })
        oxide.storage.set("map", { x = 1.5, y = { 3, 4 } })
        oxide.storage.set("gone", 1)
        oxide.storage.set("gone", nil)
        oxide.storage.delete("never-set")
        assert(oxide.storage.get("speed") == 10)
        assert(oxide.storage.get("list")[3].deep == "yes")
        assert(oxide.storage.get("map").y[2] == 4)
        assert(oxide.storage.get("gone") == nil)
        assert(#oxide.storage.keys() == 5)
        -- What is not plain data is refused, and leaves the store as it was.
        assert(not pcall(oxide.storage.set, "f", function() end))
        assert(not pcall(oxide.storage.set, "nan", 0/0))
        assert(not pcall(oxide.storage.set, "mixed", { 1, 2, x = 3 }))
        local ring = {}
        ring.ring = ring
        assert(not pcall(oxide.storage.set, "ring", ring))
        assert(not pcall(oxide.storage.set, "", 1))
        assert(not pcall(oxide.storage.set, "big", string.rep("x", 2 * 1024 * 1024)))
        assert(#oxide.storage.keys() == 5)
        "#,
    );
    let state = state.borrow();
    assert_eq!(state.storage.get("speed"), Some(&serde_json::json!(10)));
    assert_eq!(
        state.storage.get("list"),
        Some(&serde_json::json!([1, 2, { "deep": "yes" }]))
    );
    assert_eq!(
        state.storage.get("map"),
        Some(&serde_json::json!({ "x": 1.5, "y": [3, 4] }))
    );
}

#[test]
fn bindings_are_registered_and_called() {
    let (vm, state, view) = running(
        r#"
        oxide.input.bind({ id = "toggle", name = "Toggle Thing", default = "lcontrol" }, function() print("pressed") end)
        oxide.input.bind({ id = "plain" }, function() print("plain") end)
        assert(not pcall(oxide.input.bind, { id = "Bad Id" }, function() end))
        assert(not pcall(oxide.input.bind, { id = "x", default = "NOT_A_KEY" }, function() end))
        assert(not pcall(oxide.input.is_down, "nothing"))
        oxide.events.on("tick", function()
            print(oxide.input.key("toggle"), oxide.input.is_down("toggle"), oxide.input.is_down("sneak"), oxide.input.is_down("jump"))
        end)
        "#,
    );
    {
        let mut state = state.borrow_mut();
        assert_eq!(state.bindings.len(), 2);
        assert_eq!(state.bindings[0].name, "Toggle Thing");
        assert_eq!(state.bindings[0].default, Some(KeyCode::ControlLeft));
        assert!(state.bindings[0].pending && state.bindings[0].key.is_none());
        assert_eq!(
            (state.bindings[1].name.as_str(), state.bindings[1].default),
            ("plain", None)
        );
        state.bindings[0].key = Some(KeyCode::KeyG);
    }
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    {
        let mut view = view.borrow_mut();
        view.keys = vec![KeyCode::KeyG];
        view.controls[5] = true;
    }
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    vm.binding_pressed("toggle", &mut budget(), &mut errors);
    vm.binding_pressed("unknown", &mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        ["G false false false", "G true true false", "pressed"]
    );
}

use winit::keyboard::KeyCode;

#[test]
fn binding_again_keeps_the_key() {
    let (vm, state, _) = running(
        r#"
        oxide.input.bind({ id = "toggle", default = "R" }, function() print("first") end)
        oxide.events.on("tick", function()
            oxide.input.bind({ id = "toggle", name = "Renamed" }, function() print("second") end)
        end)
        "#,
    );
    state.borrow_mut().bindings[0].key = Some(KeyCode::KeyR);
    state.borrow_mut().bindings[0].pending = false;
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    vm.binding_pressed("toggle", &mut budget(), &mut errors);
    assert_eq!(errors, []);
    let state = state.borrow();
    assert_eq!(state.bindings.len(), 1);
    assert_eq!(state.bindings[0].key, Some(KeyCode::KeyR));
    assert_eq!(state.bindings[0].name, "Renamed");
    assert_eq!(state.log.last().unwrap().1, "second");
}

#[test]
fn player_reads_follow_the_view() {
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            print(oxide.player.position())
            print(oxide.player.look())
            print(oxide.player.health(), oxide.player.on_ground(), oxide.player.sneaking(), oxide.player.dimension())
            print(oxide.client.in_world(), oxide.client.singleplayer(), oxide.client.server(), oxide.client.screen(), oxide.client.username())
            print(oxide.client.gui_size())
        end)
        "#,
    );
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.server = "play.example".into();
        view.username = "Steve".into();
        view.screen = Some("chat");
        view.gui = (427., 240.);
        view.player.position = [1.5, 64., -3.25];
        view.player.yaw = 90.;
        view.player.pitch = -10.5;
        view.player.health = 17;
        view.player.on_ground = true;
        view.player.dimension = -1;
    }
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        [
            "",
            "",
            // A call that returns nothing is nil in the middle of a list and nothing at its end.
            "nil nil nil",
            "false false nil nil ",
            "0 0",
            "1.5 64 -3.25",
            "90 -10.5",
            "17 true false -1",
            "true false play.example chat Steve",
            "427 240",
        ]
    );
}

#[test]
fn sneak_is_held_and_given_back() {
    let (vm, state, _) = running(
        r#"
        local step = 0
        oxide.events.on("tick", function()
            step += 1
            if step == 1 then oxide.player.set_sneaking(true)
            elseif step == 2 then oxide.player.set_sneaking(false)
            else oxide.player.set_sneaking(nil) end
        end)
        "#,
    );
    let mut errors = Vec::new();
    assert_eq!(state.borrow().sneak, None);
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    let first = state.borrow().sneak.unwrap();
    assert!(first.1);
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    let second = state.borrow().sneak.unwrap();
    assert!(!second.1 && second.0 > first.0);
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(state.borrow().sneak, None);
    assert_eq!(errors, []);
}

#[test]
fn chat_lines_are_queued_cleaned_and_limited() {
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            oxide.chat.print("§ahello\n there")
            for i = 1, 8 do print(oxide.chat.send("line §c" .. i .. "\r\n")) end
            print(oxide.chat.send("   "))
        end)
        "#,
    );
    let mut errors = Vec::new();
    // Outside a world nothing is sent.
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(
        state.borrow().commands,
        [ModCommand::ChatPrint("§ahello there".into())]
    );
    state.borrow_mut().commands.clear();
    state.borrow_mut().log.clear();
    view.borrow_mut().in_world = true;
    view.borrow_mut().now = 100.;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    let sent: Vec<String> = state
        .borrow()
        .commands
        .iter()
        .filter_map(|command| match command {
            ModCommand::ChatSend(line) => Some(line.clone()),
            ModCommand::ChatPrint(_) => None,
        })
        .collect();
    assert_eq!(sent, ["line 1", "line 2", "line 3", "line 4", "line 5"]);
    assert_eq!(
        log_of(&state),
        [
            "true", "true", "true", "true", "true", "false", "false", "false", "false"
        ]
    );
}

#[test]
fn hud_layers_fill_the_draw_list() {
    let (vm, state, view) = running(
        r#"
        oxide.ui.hud("label", function(d)
            d:rect(2, 2, d:measure("Sneak") + 4, 12, 0x000000, 0.5)
            d:text(4, 4, "Sneak", 0xFFFF55)
            d:text(4, d.height - 10, "plain", nil, { shadow = false })
            d:text(0/0, 0, "not drawn")
            d:rect(0, 0, math.huge, 1)
        end)
        oxide.ui.hud("gone", function(d) d:text(0, 0, "never") end)
        assert(oxide.ui.remove_hud("gone") and not oxide.ui.remove_hud("gone"))
        "#,
    );
    view.borrow_mut().gui = (427., 240.);
    assert!(vm.draws());
    let mut errors = Vec::new();
    vm.draw_hud(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    let mut builder = crate::hud::Builder {
        mesh: Default::default(),
        scale: 2.,
        glyph_widths: &[6; 256],
    };
    state.borrow().draw.append_to(&mut builder);
    // A rectangle, five letters with their shadows, and five letters without.
    assert_eq!(builder.mesh.vertices.len(), 4 + 5 * 2 * 4 + 5 * 4);
    assert!(!state.borrow().draw.overflowed);
}

#[test]
fn drawing_past_the_limit_is_left_out() {
    let (vm, state, _) = running(
        r#"
        oxide.ui.hud("flood", function(d)
            for i = 1, 20000 do d:rect(i, 0, 1, 1) end
        end)
        "#,
    );
    let mut errors = Vec::new();
    vm.draw_hud(
        &mut Budget::new(Duration::from_secs(5), Duration::from_secs(5)),
        &mut errors,
    );
    assert_eq!(errors, []);
    assert!(state.borrow().draw.overflowed);
    let mut builder = crate::hud::Builder {
        mesh: Default::default(),
        scale: 1.,
        glyph_widths: &[6; 256],
    };
    state.borrow().draw.append_to(&mut builder);
    assert_eq!(
        builder.mesh.vertices.len(),
        crate::modding::mod_ui::MAX_VERTICES
    );
}

#[test]
fn log_flood_is_dropped_with_one_warning() {
    let (_, state, _) = running("for i = 1, 1000 do oxide.log.info(i) end");
    let state = state.borrow();
    assert_eq!(state.log.len(), 21);
    assert_eq!(state.log[20].0, Level::Warn);
}

#[test]
fn require_loads_the_packs_own_scripts_once() {
    let loaded = load_scripts(
        &[
            (
                "main",
                r#"
                local a = require("lib/counter")
                local b = require("./lib/counter.luau")
                assert(a == b)
                a.add() b.add()
                print(a.count, require("lib/side"))
                assert(not pcall(require, "lib/ring"))
                "#,
            ),
            (
                "lib/counter",
                r#"
                print("counter loaded")
                local counter = { count = 0 }
                function counter.add() counter.count += 1 end
                return counter
                "#,
            ),
            ("lib/side", "print('side loaded')"),
            ("lib/ring", "return require('lib/ring')"),
        ],
        Duration::from_millis(250),
    );
    assert!(loaded.vm.is_ok(), "{:?}", loaded.vm.err());
    assert_eq!(
        log_of(&loaded.state),
        ["counter loaded", "side loaded", "2 true"]
    );
}

#[test]
fn has_knows_features_and_functions() {
    let (_, state, _) = running(
        r#"
        print(oxide.has("ui"), oxide.has("player.set_sneaking"), oxide.has("world.read"), oxide.has("nonsense"))
        print(oxide.blocked("ui"), oxide.api.major, oxide.api.minor, oxide.api.version)
        "#,
    );
    assert_eq!(log_of(&state), ["true true false false", "nil 0 1 0.1"]);
}

/// Every function under `oxide`, by the name the registry would list it under.
fn installed(table: &Table, prefix: &str, names: &mut Vec<String>) {
    for pair in table.pairs::<String, Value>() {
        let (name, value) = pair.unwrap();
        match value {
            Value::Function(_) => names.push(format!("{prefix}{name}")),
            Value::Table(inner) => installed(&inner, &format!("{prefix}{name}."), names),
            _ => {}
        }
    }
}

#[test]
fn registry_lists_exactly_the_installed_api() {
    let (vm, _, _) = running("");
    let oxide: Table = vm.lua.globals().get("oxide").unwrap();
    let mut names = Vec::new();
    installed(&oxide, "", &mut names);
    names.sort();
    let mut listed: Vec<String> = registry::API
        .iter()
        .map(|entry| entry.name.to_owned())
        .collect();
    listed.sort();
    assert_eq!(names, listed);
    let mut canvas = Vec::new();
    installed(&vm.canvas, "", &mut canvas);
    canvas.sort();
    let mut listed: Vec<&str> = registry::CANVAS
        .iter()
        .filter(|(_, signature, _)| signature.starts_with('('))
        .map(|(name, _, _)| *name)
        .collect();
    listed.sort_unstable();
    assert_eq!(canvas, listed);
    for entry in registry::API {
        assert!(
            entry.feature.is_empty() || crate::modding::mod_pack::FEATURES.contains(&entry.feature),
            "{} names the feature {:?}",
            entry.name,
            entry.feature
        );
    }
    assert_eq!(
        registry::EVENT_DOCS.map(|(name, _, _)| name),
        crate::modding::mod_events::EVENTS
    );
}

/// The files written from the registry. `OXIDE_WRITE_MOD_DOCS=1 cargo test` writes them
/// again after the API changes.
#[test]
fn written_api_files_are_current() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let definitions = root.join("mods/oxide.d.luau");
    let guide = root.join("docs/MODDING.md");
    let (begin, end) = ("<!-- api:begin -->\n", "<!-- api:end -->");
    let text = std::fs::read_to_string(&guide)
        .unwrap()
        .replace("\r\n", "\n");
    let (before, rest) = text
        .split_once(begin)
        .expect("docs/MODDING.md has no api:begin");
    let (current, after) = rest
        .split_once(end)
        .expect("docs/MODDING.md has no api:end");
    if std::env::var_os("OXIDE_WRITE_MOD_DOCS").is_some() {
        std::fs::write(&definitions, registry::definitions()).unwrap();
        std::fs::write(
            &guide,
            format!("{before}{begin}{}{end}{after}", registry::reference()),
        )
        .unwrap();
        return;
    }
    assert_eq!(
        std::fs::read_to_string(&definitions)
            .unwrap()
            .replace("\r\n", "\n"),
        registry::definitions(),
        "mods/oxide.d.luau is out of date: run with OXIDE_WRITE_MOD_DOCS=1"
    );
    assert_eq!(
        current,
        registry::reference(),
        "docs/MODDING.md's API tables are out of date: run with OXIDE_WRITE_MOD_DOCS=1"
    );
}

/// Luau's interrupt comes at calls and loop turns, not inside a library function, so one
/// long library call could outstay the limit. These are the worst known: each must still end
/// promptly, by Luau's own bounds or by the memory cap.
#[test]
fn long_library_calls_end_promptly() {
    for script in [
        // Backtracking that doubles with every letter.
        "string.find(string.rep('a', 40), '(a*)*b')",
        "string.find(string.rep('a', 5000), string.rep('a*', 100) .. 'b')",
        "string.match(string.rep('a', 200000), '.-.-.-.-.-.-.-.-x')",
        "string.gsub(string.rep('ab', 100000), '(a*)(b*)*c', '')",
        // Large inputs to the table and string libraries.
        "local t = table.create(200000, 'x') table.concat(t, ', ')",
        "local t = {} for i = 1, 200000 do t[i] = (i * 7919) % 200003 end table.sort(t)",
        "string.format('%099d %099.99f', 1, 1)",
        "string.rep('ab', 4 * 1024 * 1024):reverse():upper():lower()",
    ] {
        let started = Instant::now();
        let loaded = load_scripts(&[("main", script)], Duration::from_millis(20));
        let took = started.elapsed();
        println!(
            "{took:>12.3?}  {}  {script}",
            match &loaded.vm {
                Ok(_) => "ran".to_owned(),
                Err(error) => format!("{:?}", error.failure),
            }
        );
        assert!(took < Duration::from_secs(2), "{script} took {took:?}");
    }
}
