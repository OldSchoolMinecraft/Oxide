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
        source: Default::default(),
        manifest,
        scripts: scripts
            .iter()
            .map(|(name, source)| ((*name).to_owned(), (*source).to_owned()))
            .collect(),
        images: Default::default(),
        sounds: Default::default(),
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
            _ => None,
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
    // A rectangle, five letters with their shadows, and five letters without.
    assert_eq!(state.borrow().draw.vertices.len(), 4 + 5 * 2 * 4 + 5 * 4);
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
    assert_eq!(
        state.borrow().draw.vertices.len(),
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
        print(oxide.has("ui"), oxide.has("player.set_sneaking"), oxide.has("inventory.read"), oxide.has("nonsense"))
        print(oxide.blocked("ui"), oxide.api.major, oxide.api.minor, oxide.api.version)
        "#,
    );
    assert_eq!(log_of(&state), ["true true true false", "nil 0 14 0.14"]);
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

fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba(rgba));
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

/// Loads `main` from a pack that also holds these images, by their path under `assets/`.
fn running_with(
    main: &str,
    images: &[(&str, Vec<u8>)],
) -> (Vm, Rc<RefCell<ModState>>, Rc<RefCell<HostView>>) {
    let manifest = Manifest::parse(MANIFEST.as_bytes()).unwrap();
    let state = Rc::new(RefCell::new(ModState {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.to_string(),
        ..ModState::default()
    }));
    let view = Rc::new(RefCell::new(HostView::default()));
    let pack = Pack {
        source: Default::default(),
        manifest,
        scripts: [("main".to_owned(), main.to_owned())].into(),
        images: images
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), Arc::new(bytes.clone())))
            .collect(),
        sounds: Default::default(),
    };
    match Vm::load(
        &pack,
        state.clone(),
        view.clone(),
        Duration::from_millis(250),
    ) {
        Ok(vm) => (vm, state, view),
        Err(error) => panic!("the script failed to load: {}", error.message),
    }
}

#[test]
fn images_come_from_the_pack_and_are_drawn() {
    use crate::modding::mod_ui::Source;
    let (vm, state, _) = running_with(
        r#"
        local dot = oxide.assets.image("dot.png")
        local soft = oxide.assets.image("assets/art/soft.png", { filter = "linear" })
        print(dot.width, dot.height, soft.width, soft.height)
        -- The same file again is the same texture.
        local again = oxide.assets.image("dot.png")
        print(pcall(oxide.assets.image, "missing.png"))
        print(pcall(oxide.assets.image, "broken.png"))
        print(pcall(oxide.assets.image, "../mod.json"))
        print(pcall(oxide.assets.image, "dot.png", { filter = "fuzzy" }))
        oxide.ui.hud("art", function(d)
            d:image(dot, 10, 20, 8, 4)
            d:image(soft, 0, 0, 4, 4, { color = 0xFF0000, alpha = 0.5, u0 = 0.25, v1 = 0.5 })
            d:quad(nil, { 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 1, 0, 0 }, 0x00FF00)
            d:quad(dot, { 0, 0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 0, 0, 1, 0, 0 })
            again:set_filter("linear")
            d:image(again, 0, 0, 1, 1)
            d:image(dot, 0, 0, 1, 1, { filter = "linear" })
            print(pcall(d.image, d, 7, 0, 0, 1, 1))
            print(pcall(d.quad, d, nil, { 1, 2, 3 }))
            print(pcall(dot.render, dot, { x = 0, y = 0, z = 0 }))
        end)
        "#,
        &[
            ("dot.png", png(3, 2, [255, 0, 0, 255])),
            ("art/soft.png", png(8, 8, [0, 0, 255, 128])),
            ("broken.png", b"not a png at all".to_vec()),
        ],
    );
    let log = log_of(&state);
    assert_eq!(log[0], "3 2 8 8");
    assert!(log[1].starts_with("false") && log[1].contains("no image assets/missing.png"));
    assert!(log[2].starts_with("false") && log[2].contains("not a PNG"));
    assert!(log[3].starts_with("false"));
    assert!(log[4].starts_with("false") && log[4].contains("nearest"));
    {
        let state = state.borrow();
        let sizes: Vec<_> = state
            .textures
            .iter()
            .map(|t| (t.width, t.height, t.linear))
            .collect();
        assert_eq!(sizes, [(3, 2, false), (8, 8, true)]);
        // The pixels wait for the renderer.
        assert_eq!(state.uploads.len(), 2);
        assert_eq!(state.uploads[0].rgba, [255, 0, 0, 255].repeat(6));
        assert_eq!(state.uploads[1].rgba.len(), 8 * 8 * 4);
    }
    let mut errors = Vec::new();
    vm.draw_hud(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    let state = state.borrow();
    let (dot, soft) = (state.textures[0].id, state.textures[1].id);
    let batches: Vec<_> = state
        .draw
        .batches
        .iter()
        .map(|batch| (batch.material.source, batch.material.linear))
        .collect();
    assert_eq!(
        batches,
        [
            (Source::Texture(dot), false),
            (Source::Texture(soft), true),
            (Source::White, false),
            (Source::Texture(dot), false),
            // The two smoothed draws of the same image are one batch.
            (Source::Texture(dot), true),
        ]
    );
    let first = &state.draw.vertices[..4];
    assert_eq!(first[3].position, [10., 20.]);
    assert_eq!(first[1].position, [18., 24.]);
    assert_eq!((first[3].uv, first[1].uv), ([0., 0.], [1., 1.]));
    let tinted = &state.draw.vertices[4..8];
    assert_eq!(tinted[0].color, [255, 0, 0, 128]);
    assert_eq!((tinted[3].uv, tinted[1].uv), ([0.25, 0.], [1., 0.5]));
    assert_eq!(state.draw.vertices[8].color, [0, 255, 0, 255]);
    let log: Vec<String> = state.log.iter().map(|(_, line)| line.clone()).collect();
    assert!(log[5].starts_with("false"));
    assert!(log[6].starts_with("false") && log[6].contains("16 numbers"));
    assert!(log[7].starts_with("false") && log[7].contains("only a map"));
}

#[test]
fn transforms_and_masks_reach_the_draw_list() {
    use crate::modding::mod_ui::{MASK_CLEAR, MASK_SOLID};
    let (vm, state, _) = running_with(
        r#"
        local cut = oxide.assets.image("cut.png")
        oxide.ui.hud("map", function(d)
            d:push()
            d:translate(10, 10)
            d:rotate(90)
            d:translate(-10, -10)
            d:rect(11, 10, 1, 0)
            d:pop()
            d:mask(cut, 0, 0, 8, 8)
            d:rect(4, 4, 0, 0)
            d:mask(cut, 0, 0, 8, 8, "solid")
            d:rect(2, 6, 0, 0)
            d:unmask()
            d:scale(0.5)
            d:text(8, 8, "A", 0xFFFFFF, { alpha = 0.25, shadow = false })
            print(pcall(d.pop, d))
            print(pcall(d.mask, d, cut, 0, 0, 1, 1, "sideways"))
            for i = 1, 40 do
                if not pcall(d.push, d) then print("pushed", i - 1) break end
            end
        end)
        "#,
        &[("cut.png", png(4, 4, [0, 0, 0, 255]))],
    );
    let mut errors = Vec::new();
    vm.draw_hud(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    let state = state.borrow();
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
    let vertices = &state.draw.vertices;
    // A quarter turn about (10, 10) puts (11, 10) under it.
    assert!(near(vertices[3].position, [10., 11.]));
    assert_eq!(vertices[3].flags, 0);
    assert_eq!(vertices[4].flags, MASK_CLEAR);
    assert!(near(vertices[4].mask, [0.5, 0.5]));
    assert_eq!(vertices[8].flags, MASK_SOLID);
    assert!(near(vertices[8].mask, [0.25, 0.75]));
    // Text at half size, a quarter there.
    let letter = &vertices[12..16];
    assert!(near(letter[3].position, [4., 4.]) && near(letter[1].position, [8., 8.]));
    assert_eq!(letter[0].color[3], 64);
    assert_eq!(
        state.draw.batches[1].material.mask,
        Some(state.textures[0].id)
    );
    let log: Vec<String> = state.log.iter().map(|(_, line)| line.clone()).collect();
    assert!(log[0].starts_with("false") && log[0].contains("without a d:push"));
    assert!(log[1].starts_with("false") && log[1].contains("clear"));
    assert_eq!(log[2], "pushed 32");
}

#[test]
fn a_screen_draws_and_hears_the_pointer_and_the_keys() {
    let (vm, state, view) = running(
        r#"
        local screen = {
            draw = function(d, x, y) d:rect(x, y, 2, 2) print("draw", d.width, d.height) end,
            mouse_pressed = function(x, y, button) print("down", x, y, button) end,
            mouse_released = function(x, y, button) print("up", x, y, button) end,
            mouse_scrolled = function(x, y, notches) print("wheel", notches) end,
            key_pressed = function(key, text, shift)
                print("key", key, text, shift)
                return key == "ESCAPE"
            end,
            closed = function(reason) print("closed", reason) end,
        }
        oxide.events.on("tick", function()
            print(oxide.ui.is_open(), oxide.ui.open(screen), oxide.ui.is_open())
        end)
        oxide.events.on("leave", function() print(oxide.ui.close(), oxide.ui.close()) end)
        "#,
    );
    let mut errors = Vec::new();
    // Not in a world, and not over one of the game's own menus.
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().in_world = true;
    view.borrow_mut().screen = Some("pause");
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(state.borrow().commands.is_empty());
    view.borrow_mut().screen = None;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(state.borrow().commands, [ModCommand::OpenScreen]);
    assert!(state.borrow().screen);
    // Opened again over itself, it is replaced without another request.
    view.borrow_mut().screen = Some("mod");
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(state.borrow().commands, [ModCommand::OpenScreen]);
    view.borrow_mut().gui = (427., 240.);
    view.borrow_mut().cursor = (5., 7.);
    vm.draw_screen(&mut budget(), &mut errors);
    vm.screen_pointer(Pointer::Pressed(0), (5., 7.), &mut budget(), &mut errors);
    vm.screen_pointer(Pointer::Released(1), (6., 8.), &mut budget(), &mut errors);
    vm.screen_pointer(Pointer::Scrolled(-1.), (6., 8.), &mut budget(), &mut errors);
    assert!(vm.screen_key("ESCAPE", None, false, &mut budget(), &mut errors));
    assert!(!vm.screen_key("A", Some("a"), true, &mut budget(), &mut errors));
    assert_eq!(errors, []);
    {
        let state = state.borrow();
        // The screen draws into its own list, not the HUD's.
        assert_eq!(state.screen_draw.vertices.len(), 4);
        assert_eq!(state.screen_draw.vertices[3].position, [5., 7.]);
        assert!(state.draw.vertices.is_empty());
    }
    vm.screen_closed("escape", &mut budget(), &mut errors);
    assert!(!state.borrow().screen);
    // Its functions went with it.
    vm.draw_screen(&mut budget(), &mut errors);
    vm.screen_pointer(Pointer::Pressed(0), (5., 7.), &mut budget(), &mut errors);
    assert!(!vm.screen_key("A", None, false, &mut budget(), &mut errors));
    state.borrow_mut().commands.clear();
    view.borrow_mut().screen = None;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    vm.emit(&Event::Leave, &mut budget(), &mut errors);
    assert_eq!(
        state.borrow().commands,
        [ModCommand::OpenScreen, ModCommand::CloseScreen]
    );
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        [
            "false false false",
            "false false false",
            "false true true",
            "true true true",
            "draw 427 240",
            "down 5 7 0",
            "up 6 8 1",
            "wheel -1",
            "key ESCAPE nil false",
            "key A a true",
            "closed escape",
            "false true true",
            "true false",
        ]
    );
}

#[test]
fn a_map_is_asked_for_and_reports_its_picture() {
    use crate::modding::mod_events::MapRequest;
    let (vm, state, view) = running(
        r#"
        local map = oxide.world.map(128)
        print(map.width, map.height, map:busy(), map:drawn())
        print(pcall(oxide.world.map, 100))
        oxide.events.on("tick", function()
            print(map:render({
                x = 10.7, y = 65.2, z = -20.2, radius = 3, mode = "cave", lighting = "night",
                undulate = false, hide_snow = true, slime = true, light_angle = 15,
            }))
            print(map:render({ x = 0, y = 0, z = 0 }), map:busy())
            print(pcall(map.render, map, { x = 0, y = 0, z = 0, mode = "sideways" }))
            print(pcall(map.render, map, { x = 0, z = 0 }))
        end)
        oxide.events.on("frame", function() print(map:busy(), map:drawn()) end)
        oxide.events.on("chat", function() print(map:stale()) end)
        oxide.events.on("leave", function()
            for i = 1, 5 do
                if not pcall(oxide.world.map) then print("maps", i) break end
            end
        end)
        "#,
    );
    let mut errors = Vec::new();
    // Outside a world nothing is asked for.
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(state.borrow().commands.is_empty());
    view.borrow_mut().in_world = true;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    let texture = state.borrow().textures[0].id;
    assert_eq!(
        state.borrow().commands,
        [ModCommand::RenderMap(MapRequest {
            texture,
            side: 128,
            center: [10, 65, -21],
            radius: 3,
            cave: true,
            pack: false,
            background: None,
            lighting: 2,
            undulate: false,
            depth: true,
            transparency: true,
            environment: true,
            omit_height: true,
            hide_snow: true,
            slime: true,
            light_angle: 15.,
        })]
    );
    {
        // The map starts out clear, and the host says when its picture is there.
        let mut state = state.borrow_mut();
        assert_eq!(state.uploads[0].rgba, vec![0; 128 * 128 * 4]);
        assert!(state.maps[0].busy);
        state.maps[0].busy = false;
        state.maps[0].drawn = Some(([10, -21], 1));
    }
    vm.emit(&Event::Frame(0.016), &mut budget(), &mut errors);
    vm.emit(&Event::Leave, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    // Whether what it shows has changed: the light, or a chunk of its land and no other.
    let area = state.borrow().maps[0].asked.unwrap();
    assert!(area.holds((-3, -6)) && area.holds((0, -2)));
    assert!(!area.holds((-5, -2)) && !area.holds((0, 3)));
    let mut stale = || {
        vm.emit(&Event::Chat(String::new()), &mut budget(), &mut errors);
        log_of(&state).pop().unwrap()
    };
    assert_eq!(stale(), "false");
    view.borrow_mut().darkness = 4;
    assert_eq!(stale(), "true");
    view.borrow_mut().darkness = 0;
    assert_eq!(stale(), "false");
    state.borrow_mut().maps[0].stale = true;
    assert_eq!(stale(), "true");
    let log = log_of(&state);
    assert_eq!(log[0], "128 128 false nil nil nil");
    assert!(log[1].starts_with("false") && log[1].contains("64, 128, 256 or 512"));
    assert_eq!(log[2], "false");
    assert_eq!(log[3], "false false");
    assert!(log[4].starts_with("false") && log[5].starts_with("false"));
    assert_eq!(log[6], "true");
    assert_eq!(log[7], "false true");
    assert!(log[8].contains("sideways") && log[9].starts_with("false"));
    assert_eq!(log[10], "false 10 -21 1");
    // One map made at the start, and room for three more.
    assert_eq!(log[11], "maps 4");
}

#[test]
fn a_mods_own_bindings_can_be_given_keys() {
    use winit::keyboard::KeyCode;
    let (vm, state, view) = running(
        r#"
        oxide.input.bind({ id = "a", default = "M" }, function() end)
        oxide.input.bind({ id = "b" }, function() end)
        oxide.events.on("tick", function()
            print(oxide.input.set_key("a", "R"))
            print(oxide.input.set_key("a", "W"))
            print(oxide.input.set_key("a", "G"))
            print(oxide.input.set_key("b", "R"))
            print(oxide.input.set_key("b", "none"), oxide.input.key("b"))
            print(oxide.input.set_key("a", nil), oxide.input.key("a"))
            print(oxide.input.set_key("b", "LCONTROL"), oxide.input.key("b"))
            print(pcall(oxide.input.set_key, "c", "R"))
            print(pcall(oxide.input.set_key, "a", "NOKEY"))
        end)
        "#,
    );
    {
        let mut view = view.borrow_mut();
        view.taken = vec![KeyCode::KeyW];
        view.mod_keys = vec![
            ("other.mod".into(), KeyCode::KeyG),
            ("test.mod".into(), KeyCode::KeyM),
        ];
    }
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    let log = log_of(&state);
    assert_eq!(log[0], "true nil");
    assert_eq!(log[1], "false W is one of the game's own keys");
    assert_eq!(log[2], "false G is another mod's key");
    assert_eq!(log[3], "false R is another of the mod's own keys");
    // A call that is not the last in a list gives its first value alone.
    assert_eq!(log[4], "true nil");
    assert_eq!(log[5], "true nil");
    assert_eq!(log[6], "true LCONTROL");
    assert!(log[7].starts_with("false") && log[7].contains("no binding"));
    assert!(log[8].starts_with("false") && log[8].contains("no key"));
    // The host is told, to remember the player's choices.
    assert_eq!(
        state.borrow().rebinds,
        [
            ("a".to_owned(), Some(KeyCode::KeyR)),
            ("b".to_owned(), None),
            ("a".to_owned(), None),
            ("b".to_owned(), Some(KeyCode::ControlLeft)),
        ]
    );
}

#[test]
fn entities_and_the_client_are_read_from_the_view() {
    use crate::modding::mod_events::EntityView;
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            local list = oxide.entities.list()
            print(#list)
            for _, e in list do
                print(e.id, e.kind, e.species, e.name, e.x, e.y, e.z, e.yaw)
            end
            print(oxide.client.gui_scale(), oxide.client.world(), oxide.client.screen())
            print(oxide.client.debug_shown())
        end)
        "#,
    );
    {
        let mut view = view.borrow_mut();
        view.gui_scale = 3.;
        view.world = "New World".into();
        view.entities = Arc::new(vec![
            EntityView {
                id: 7,
                kind: "player",
                species: 0,
                name: "Alex".into(),
                position: [1.5, 64., -2.5],
                yaw: 90.,
                invisible: false,
                pose: None,
            },
            EntityView {
                id: 9,
                kind: "mob",
                species: 50,
                name: String::new(),
                position: [0., 70., 0.],
                yaw: -45.,
                invisible: false,
                pose: None,
            },
        ]);
    }
    let mut errors = Vec::new();
    // Outside a world there are no entities and no world.
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_ne!(std::mem::take(&mut state.borrow_mut().reads_entities), 0);
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.singleplayer = true;
        view.screen = Some("mod");
        view.debug_shown = true;
    }
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_ne!(state.borrow().reads_entities, 0);
    assert_eq!(
        log_of(&state),
        [
            "0",
            "3 nil nil",
            "false",
            "2",
            "7 player nil Alex 1.5 64 -2.5 90",
            "9 mob 50 nil 0 70 0 -45",
            "3 New World mod",
            "true",
        ]
    );
}

#[test]
fn a_point_of_the_world_is_placed_on_the_screen() {
    use crate::modding::mod_events::CameraView;
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            print(oxide.camera.project(100, 64, -10))
            print(oxide.camera.project(100, 64, 10))
            print(oxide.camera.project(105, 64, -10))
            print(oxide.camera.project(0/0, 64, -10))
        end)
        "#,
    );
    {
        let mut view = view.borrow_mut();
        view.gui = (400., 200.);
        // A camera at (100, 64, 0) looking along -z, a quarter turn wide, twice as wide as tall.
        view.camera = Some(CameraView {
            matrix: glam::Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 2., 0.05, 256.),
            eye: glam::DVec3::new(100., 64., 0.),
        });
    }
    let mut errors = Vec::new();
    // Outside a world there is nothing to place.
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().in_world = true;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().camera = None;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    let log = log_of(&state);
    assert_eq!(log[..4], ["", "", "", ""]);
    // Straight ahead is the middle of the screen, ten blocks off.
    assert_eq!(log[4], "200 100 10");
    // Behind the camera is nowhere.
    assert_eq!(log[5], "");
    // Five to the right at ten away: half way to the right edge at this width of view.
    let right: Vec<f64> = log[6].split(' ').map(|n| n.parse().unwrap()).collect();
    assert!((right[0] - 250.).abs() < 0.01 && (right[1] - 100.).abs() < 0.01);
    assert!((right[2] - 125_f64.sqrt()).abs() < 0.001);
    assert_eq!(log[7], "");
    // Without a camera, as before the first frame, there is nothing either.
    assert_eq!(log[8..], ["", "", "", ""]);
}

#[test]
fn a_script_kept_waiting_is_not_blamed_for_the_wait() {
    let (vm, _, _) = running(
        r#"
        return {
            wait = function(stall, milliseconds) stall(milliseconds) return 1 end,
            spin = function() while true do end end,
            idle = function(stall) for i = 1, 400 do stall(1) end end,
            count = function() local n = 0 for i = 1, 100000 do n += i end return n end,
        }
        "#,
    );
    // What the game does when a mod calls into it and the call is slow, and what the
    // system does when it gives the thread's turn to another: time passes, and the script
    // is not running.
    let stall = vm
        .lua
        .create_function(|_, milliseconds: u64| {
            std::thread::sleep(Duration::from_millis(milliseconds));
            Ok(())
        })
        .unwrap();
    let function = |name: &str| -> Function { vm.module.as_ref().unwrap().get(name).unwrap() };
    let limit = Duration::from_millis(2);
    // Ten times its limit asleep, and it is let finish.
    let mut budget = Budget::new(limit, Duration::from_secs(1));
    let mut errors = Vec::new();
    let waited = vm.call_for::<i32>(
        &function("wait"),
        (stall.clone(), 20),
        &mut budget,
        &mut errors,
    );
    assert_eq!((waited, errors.len()), (Some(1), 0));
    // It is charged its own limit of the time the mods share, not the wait.
    assert!(
        budget.left >= Duration::from_secs(1) - limit,
        "{:?}",
        budget.left
    );
    // A script that never stops is still stopped at its limit, not after the allowance.
    let started = Instant::now();
    vm.call(&function("spin"), (), &mut budget, &mut errors);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].failure, Failure::Time);
    assert!(
        started.elapsed() < STALL_ALLOWANCE,
        "{:?}",
        started.elapsed()
    );
    // So is one that does real work for longer than it may.
    errors.clear();
    let tight = Duration::from_micros(50);
    vm.call(
        &function("count"),
        (),
        &mut Budget::single(tight),
        &mut errors,
    );
    assert_eq!(
        errors.len(),
        1,
        "counting to 100000 takes longer than 50 microseconds"
    );
    // One that waits on and on is stopped once the allowance is spent.
    errors.clear();
    let started = Instant::now();
    vm.call(
        &function("idle"),
        stall.clone(),
        &mut Budget::single(limit),
        &mut errors,
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].failure, Failure::Time);
    let took = started.elapsed();
    assert!(
        took >= STALL_ALLOWANCE && took < Duration::from_millis(390),
        "{took:?}"
    );
    // And the mod runs again afterwards.
    errors.clear();
    let again = vm.call_for::<i32>(&function("wait"), (stall, 0), &mut budget, &mut errors);
    assert_eq!((again, errors.len()), (Some(1), 0));
}

/// The blocks a mod reads: one chunk at the origin, with what `fill` puts in it.
fn one_chunk(
    fill: impl FnOnce(&mut crate::chunk::Chunk),
) -> std::sync::Arc<crate::modding::mod_events::WorldView> {
    let mut chunk = crate::chunk::Chunk::new();
    fill(std::sync::Arc::make_mut(&mut chunk));
    std::sync::Arc::new(crate::modding::mod_events::WorldView {
        chunks: [((0, 0), chunk)].into(),
        rain: 0.5,
        thunder: 0.,
    })
}

#[test]
fn blocks_light_and_weather_are_read_once_the_game_fills_them_in() {
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            local id, metadata = oxide.world.block(1.9, 2, 3)
            local block, sky = oxide.world.light(1, 2, 3)
            local rain, thunder = oxide.world.weather()
            oxide.log.info(id, metadata, block, sky, rain, thunder)
            oxide.log.info(oxide.world.block(100, 2, 3), oxide.world.block(1, 200, 3), oxide.world.light(1, 200, 3))
        end)
        "#,
    );
    let mut errors = Vec::new();
    view.borrow_mut().in_world = true;
    // Nothing until the game has filled the blocks in; the mod's asking is noted.
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(state.borrow().reads_world);
    view.borrow_mut().blocks = Some(one_chunk(|chunk| {
        let at = glam::IVec3::new(1, 2, 3);
        chunk.set_block(at, 18, 1);
        chunk.set_block_light(at, 7);
        chunk.set_sky_light(at, 0);
    }));
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    // Outside a world nothing is read, whatever the view holds.
    view.borrow_mut().in_world = false;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        log_of(&state),
        [
            "nil nil nil nil nil nil",
            "nil nil",
            "18 1 7 0 0.5 0",
            // No chunk there; air above the world, and the sky's full light.
            "nil 0 0 15",
            "nil nil nil nil nil nil",
            "nil nil",
        ]
    );
}

#[test]
fn particles_and_sounds_wait_for_the_game() {
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            oxide.log.info(
                oxide.particles.spawn({
                    x = 1, y = 2, z = 3, tile = 5, vy = -0.05, gravity = 0.001,
                    lifetime = 300, fade = 20, size = 1.5, color = 0xFF0000, flip = true,
                }),
                oxide.audio.play("ambient.cave.cave", { x = 1, y = 2, z = 3, volume = 0.7, pitch = 0.9 }),
                oxide.audio.play("random.click")
            )
        end)
        "#,
    );
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().in_world = true;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(log_of(&state), ["false false false", "true true true"]);
    let state = state.borrow();
    assert_eq!(
        state.particles,
        [crate::ambient_particles::ModParticle {
            position: glam::DVec3::new(1., 2., 3.),
            velocity: glam::DVec3::new(0., -0.05, 0.),
            tile: 5,
            size: 1.5,
            lifetime: 300,
            gravity: 0.001,
            drag: 0.98,
            fade: 20,
            tint: [1., 0., 0.],
            flip: true,
            collide: true,
        }]
    );
    assert_eq!(state.sounds.len(), 2);
    assert_eq!(state.sounds[0].name, "ambient.cave.cave");
    assert_eq!(state.sounds[0].position, Some([1., 2., 3.]));
    assert_eq!((state.sounds[0].volume, state.sounds[0].pitch), (0.7, 0.9));
    assert_eq!(state.sounds[1].position, None);
    assert_eq!((state.sounds[1].volume, state.sounds[1].pitch), (1., 1.));
}

#[test]
fn bad_particles_sounds_and_models_are_refused() {
    for (script, problem) in [
        (r#"oxide.audio.play("../secret")"#, "not a sound's name"),
        (
            r#"oxide.audio.play("random.click", { x = 1 })"#,
            "all of x, y and z",
        ),
        (
            r#"oxide.particles.spawn({ x = 1, y = 2, z = 3 })"#,
            "needs its tile",
        ),
        (
            r#"oxide.particles.spawn({ y = 2, z = 3, tile = 1 })"#,
            "needs its x",
        ),
        (
            r#"oxide.particles.spawn({ x = 1, y = 2, z = 3, tile = 512 })"#,
            "from 0 to 511",
        ),
        // A torch is not a whole cube; there is no block 200; air has no model.
        (
            r#"oxide.blocks.model(50, { tile = 1 })"#,
            "not a whole cube",
        ),
        (r#"oxide.blocks.model(200, { tile = 1 })"#, "no block 200"),
        (r#"oxide.blocks.model(0, { tile = 1 })"#, "from 1 to 255"),
        (
            r#"oxide.blocks.model(18, { cube = false })"#,
            "needs a cross",
        ),
        // Stone without its faces would be a view through the ground.
        (
            r#"oxide.blocks.model(1, { cube = false, cross = {} })"#,
            "keeps its cube",
        ),
        (
            r#"oxide.blocks.model(18, { tiles = { [16] = 1 } })"#,
            "from 0 to 15",
        ),
        (r#"oxide.blocks.model(18, 5)"#, "is a table"),
        (
            r#"oxide.blocks.on_display_tick({}, function() end)"#,
            "needs the ids",
        ),
        (
            r#"oxide.assets.tile("missing.png")"#,
            "no image assets/missing.png",
        ),
    ] {
        match load_scripts(&[("main", script)], Duration::from_millis(250)).vm {
            Ok(_) => panic!("{script} was not refused"),
            Err(error) => assert!(
                error.message.contains(problem),
                "{script}: {}",
                error.message
            ),
        }
    }
}

#[test]
fn tiles_and_models_are_held_for_the_host() {
    use crate::modding::mod_events::{FREE_TILES, TileClaims};
    let (vm, state, _) = running_with(
        r#"
        local leaf = oxide.assets.tile("leaf.png")
        local part = oxide.assets.tile("sheet.png", {
            x = 8, y = 0, width = 8, height = 8, pack = "leafmod/sheet.png",
        })
        local again = oxide.assets.tile("assets/leaf.png")
        -- A path that leaves the pack is refused.
        local escaped, why = pcall(oxide.assets.tile, "leaf.png", { pack = "../terrain.png" })
        oxide.log.info(leaf, part, again, escaped, string.find(tostring(why), "not a PNG's path", 1, true) ~= nil)
        oxide.blocks.model(18, {
            tile = leaf,
            tiles = { [1] = part },
            rotate = true,
            cross = { size = 0.77, jitter = { 0.45, 0.3, 0.45 }, shade = 0.85 },
            hide_enclosed = true,
        })
        oxide.blocks.model(20, { tile = 1 })
        oxide.blocks.model(20, nil)
        -- The cross on tiles of its own, and the faces on the block's.
        oxide.blocks.model(79, { cross = { tile = leaf, tiles = { [1] = part } } })
        "#,
        &[
            ("leaf.png", png(32, 32, [0, 255, 0, 255])),
            ("sheet.png", png(16, 8, [255, 0, 0, 255])),
        ],
    );
    let (first, second) = (FREE_TILES[0], FREE_TILES[1]);
    assert_eq!(
        log_of(&state),
        [format!("{first} {second} {first} false true")],
        "the same picture is the same tile"
    );
    {
        let state = state.borrow();
        assert!(state.tiles_changed && state.models_changed);
        assert_eq!(state.tiles.len(), 2);
        assert_eq!(
            (
                state.tiles[0].tile,
                state.tiles[0].width,
                state.tiles[0].height
            ),
            (first, 32, 32)
        );
        assert_eq!(*state.tiles[0].rgba, [0, 255, 0, 255].repeat(32 * 32));
        assert_eq!(
            (
                state.tiles[1].tile,
                state.tiles[1].width,
                state.tiles[1].height
            ),
            (second, 8, 8)
        );
        assert_eq!(*state.tiles[1].rgba, [255, 0, 0, 255].repeat(8 * 8));
        // The pack's file that may stand in for it, and which part of it.
        assert_eq!(state.tiles[0].pack, None);
        assert_eq!(
            state.tiles[1].pack,
            Some(crate::modding::mod_events::PackPicture {
                path: "leafmod/sheet.png".into(),
                part: [8, 0, 8, 8],
                of: [16, 8],
            })
        );
        let mut tiles = [Some(first); 16];
        tiles[1] = Some(second);
        assert_eq!(
            state.models,
            [
                (
                    18,
                    crate::mesh::BlockModel {
                        tiles,
                        cube: true,
                        rotate: true,
                        cross: Some(crate::mesh::Cross {
                            // It names none: the model's.
                            tiles,
                            size: 0.77,
                            jitter: [0.45, 0.3, 0.45],
                            shade: 0.85,
                        }),
                        hide_enclosed: true,
                    }
                ),
                (
                    79,
                    crate::mesh::BlockModel {
                        tiles: [None; 16],
                        cube: true,
                        rotate: false,
                        cross: Some(crate::mesh::Cross {
                            tiles,
                            size: 0.5,
                            jitter: [0.; 3],
                            shade: 1.,
                        }),
                        hide_enclosed: false,
                    }
                )
            ]
            .into()
        );
    }
    // While the mod holds them the tiles are taken; they are free again when it is gone.
    let mut other = TileClaims::default();
    assert_eq!(other.claim(), Some(FREE_TILES[2]));
    drop(other);
    drop(vm);
    drop(state);
    assert_eq!(TileClaims::default().claim(), Some(first));
}

#[test]
fn the_atlas_runs_out_of_free_tiles_cleanly() {
    use crate::modding::mod_events::{FREE_TILES, TileClaims};
    let mut claims = TileClaims::default();
    for tile in FREE_TILES {
        assert_eq!(claims.claim(), Some(tile));
    }
    assert_eq!(claims.claim(), None);
    let (_vm, state, _) = running_with(
        r#"print(pcall(oxide.assets.tile, "leaf.png"))"#,
        &[("leaf.png", png(16, 16, [0, 255, 0, 255]))],
    );
    let log = log_of(&state);
    assert!(log[0].contains("no free tile left"), "{log:?}");
    assert!(state.borrow().tiles.is_empty());
}

#[test]
fn display_ticks_reach_the_blocks_listened_for() {
    let (vm, state, _) = running(
        r#"
        oxide.blocks.on_display_tick({ 18, 50 }, function(x, y, z, id, metadata)
            oxide.log.info("tick", x, y, z, id, metadata)
        end)
        oxide.blocks.on_display_tick({ 50 }, function(x, y, z)
            oxide.log.info("torch", x, y, z)
        end)
        "#,
    );
    assert_eq!(state.borrow().display_blocks, [18, 50]);
    let mut errors = Vec::new();
    vm.display_ticks(
        &[
            (glam::IVec3::new(1, 2, 3), 18, 1),
            (glam::IVec3::new(4, 5, 6), 17, 0),
            (glam::IVec3::new(-7, 8, 9), 50, 5),
        ],
        &mut budget(),
        &mut errors,
    );
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        log_of(&state),
        ["tick 1 2 3 18 1", "tick -7 8 9 50 5", "torch -7 8 9"]
    );
}

#[test]
fn light_colours_are_held_for_the_host() {
    let (_vm, state, _) = running(
        r#"
        oxide.blocks.light(50, 0xFFD249)
        oxide.blocks.light(76, 0xFF0000)
        oxide.blocks.light(89, 0x00FF00, 3)
        oxide.blocks.light(76, nil)
        -- Stone gives no light; neither is 300 a colour's metadata.
        print(pcall(oxide.blocks.light, 1, 0xFFFFFF))
        print(pcall(oxide.blocks.light, 50, 0xFFFFFF, 16))
        print(pcall(oxide.blocks.light, 50, 0x1000000))
        "#,
    );
    let state = state.borrow();
    assert!(state.lights_changed);
    assert_eq!(
        state.light_colors,
        [((50, None), 0xFFD249), ((89, Some(3)), 0x00FF00)].into()
    );
    let log: Vec<&str> = state.log.iter().map(|(_, line)| line.as_str()).collect();
    assert!(
        log[0].starts_with("false") && log[0].contains("gives no light"),
        "{log:?}"
    );
    assert!(
        log[1].contains("from 0 to 15") && log[2].contains("0xRRGGBB"),
        "{log:?}"
    );
}

/// Loads `main` from a pack holding BetterWeather's five maps as small squares, one more
/// image that is not square, and a sound.
fn running_with_weather(main: &str) -> (Vm, Rc<RefCell<ModState>>, Rc<RefCell<HostView>>) {
    let manifest = Manifest::parse(MANIFEST.as_bytes()).unwrap();
    let state = Rc::new(RefCell::new(ModState {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.to_string(),
        ..ModState::default()
    }));
    let view = Rc::new(RefCell::new(HostView::default()));
    let map = |blue: u8| Arc::new(png(4, 4, [0, 0, blue, 255]));
    let pack = Pack {
        source: Default::default(),
        manifest,
        scripts: [("main".to_owned(), main.to_owned())].into(),
        images: [
            ("shape.png".to_owned(), map(255)),
            ("details.png".to_owned(), map(51)),
            ("variation.png".to_owned(), map(0)),
            ("fronts.png".to_owned(), map(102)),
            ("density.png".to_owned(), map(255)),
            ("wide.png".to_owned(), Arc::new(png(4, 2, [0, 0, 0, 255]))),
        ]
        .into(),
        sounds: [("sounds/rain.ogg".to_owned(), Arc::new(b"OggS".to_vec()))].into(),
    };
    match Vm::load(
        &pack,
        state.clone(),
        view.clone(),
        Duration::from_millis(250),
    ) {
        Ok(vm) => (vm, state, view),
        Err(error) => panic!("the script failed to load: {}", error.message),
    }
}

#[test]
fn a_mods_weather_is_held_for_the_host() {
    let (vm, state, view) = running_with_weather(
        r#"
        local maps = {
            main_shape = "shape.png", large_details = "details.png",
            variation = "assets/variation.png", fronts = "fronts.png",
            rain_density = "density.png", cloud = 136,
        }
        oxide.weather.set(maps)
        -- What is missing or wrong is said.
        print(pcall(oxide.weather.set, { cloud = 136 }))
        maps.fronts = "wide.png"
        print(pcall(oxide.weather.set, maps))
        maps.fronts = "fronts.png"
        maps.circles = { 1, 2, 3 }
        print(pcall(oxide.weather.set, maps))
        maps.circles = { 137, 138, 139, 141, 142, 143 }
        maps.clouds_speed = 0.002
        maps.frequent_rain = true
        oxide.weather.set(maps)
        oxide.events.on("tick", function() print(oxide.weather.here()) end)
        "#,
    );
    let log = log_of(&state);
    assert!(log[0].contains("needs its main_shape map"), "{log:?}");
    assert!(log[1].contains("a weather map is square"), "{log:?}");
    assert!(log[2].contains("six tiles"), "{log:?}");
    {
        let mut state = state.borrow_mut();
        assert!(std::mem::take(&mut state.weather_changed));
        let spec = state.weather.clone().expect("the weather is set");
        assert_eq!((spec.cloud_tile, spec.clouds_speed), (136, 0.002));
        assert_eq!(spec.circle_tiles, Some([137, 138, 139, 141, 142, 143]));
        assert!(spec.frequent_rain && !spec.eternal_rain && spec.vanilla_clouds.is_none());
        // The maps are read from the images' blue: a front of 0.4 everywhere.
        let field = crate::modding::mod_weather::WeatherField {
            spec,
            time: 0.,
            storm: 0.,
            height: 108,
        };
        assert_eq!(field.sample_front(7, -3, 0.1), 0.4);
        state.log.clear();
    }
    // Where the camera is: nothing until the game says, and nothing outside a world.
    let mut errors = Vec::new();
    view.borrow_mut().in_world = true;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().weather = Some(crate::modding::mod_events::WeatherHere {
        rain: 0.5,
        roof: true,
        cloud: 0.25,
    });
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().in_world = false;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(log_of(&state), ["", "0.5 true 0.25", ""]);
    // The same weather set again is no change; nil gives the game's back.
    let (_vm, state, _) = running_with_weather(
        r#"
        local maps = {
            main_shape = "shape.png", large_details = "details.png", variation = "variation.png",
            fronts = "fronts.png", rain_density = "density.png", cloud = 136,
        }
        oxide.weather.set(maps)
        oxide.weather.set(nil)
        "#,
    );
    assert!(state.borrow().weather.is_none() && state.borrow().weather_changed);
}

#[test]
fn a_looping_sound_is_started_set_and_stopped() {
    use crate::modding::mod_events::LoopCommand;
    let (_vm, state, _) = running_with_weather(
        r#"
        local rain = oxide.audio.loop("sounds/rain.ogg")
        rain:set(0.5, 0.25)
        rain:set(0.5, 0.25)
        rain:set(9, 0.1)
        local other = oxide.audio.loop("assets/sounds/rain.ogg")
        other:stop()
        other:set(1)
        print(pcall(oxide.audio.loop, "sounds/wind.ogg"))
        for _ = 1, 4 do pcall(oxide.audio.loop, "sounds/rain.ogg") end
        print(pcall(oxide.audio.loop, "sounds/rain.ogg"))
        "#,
    );
    let state = state.borrow();
    let log: Vec<&str> = state.log.iter().map(|(_, line)| line.as_str()).collect();
    assert!(
        log[0].contains("no sound assets/sounds/wind.ogg"),
        "{log:?}"
    );
    assert!(log[1].contains("at most 4"), "{log:?}");
    // One stopped, four more made: the first and three of those are held.
    assert_eq!(state.loops.len(), 4);
    let first = state.loops[0];
    let commands: Vec<_> = state
        .loop_commands
        .iter()
        .filter(|command| {
            matches!(command, LoopCommand::Start { id, .. } | LoopCommand::Set { id, .. } | LoopCommand::Stop { id } if *id == first)
        })
        .collect();
    // Started once; of what was asked of it since, only the last is kept, within bounds.
    assert_eq!(commands.len(), 2);
    assert!(matches!(commands[0], LoopCommand::Start { clip, .. } if ***clip == *b"OggS"));
    assert_eq!(
        *commands[1],
        LoopCommand::Set {
            id: first,
            volume: 4.,
            pitch: 0.25
        }
    );
    // The stopped one: started, stopped, and silent afterwards.
    let stops = state
        .loop_commands
        .iter()
        .filter(|command| matches!(command, LoopCommand::Stop { .. }))
        .count();
    assert_eq!(stops, 1);
}

mod content;
mod costs;
mod coverage;
mod drawing;
mod fog;
mod lod;
mod sky;
