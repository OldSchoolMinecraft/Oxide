//! The whole API at once. Each function is called from a script, in a world where it can do
//! what it says; then every function, canvas call and handle is given everything a script
//! could get wrong. A function added to the registry fails here until it is called too, so
//! none can be there untried.

use super::*;

/// How each function is called so that it works: its name, then a script that says true
/// when it did.
const CALLS: &str = include_str!("coverage.txt");

fn calls() -> Vec<(&'static str, &'static str)> {
    CALLS
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.trim().split_once('|').expect("a name and a script"))
        .collect()
}

/// The pack and the world the scripts run in.
fn setting(main: &str) -> Loaded {
    let manifest = Manifest::parse(MANIFEST.as_bytes()).unwrap();
    let state = Rc::new(RefCell::new(ModState {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.to_string(),
        ..ModState::default()
    }));
    let geometry = r#"{"format_version":"1.12.0","minecraft:geometry":[{"description":
        {"identifier":"geometry.cube","texture_width":16,"texture_height":16},"bones":
        [{"name":"it","pivot":[0,0,0],"cubes":[{"origin":[-8,0,-8],"size":[16,16,16],"uv":[0,0]}]}]}]}"#;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ogg = std::fs::read(root.join("mods/better-weather/assets/sounds/rain.ogg")).unwrap();
    let pack = Pack {
        source: Default::default(),
        manifest,
        scripts: [
            ("main", main),
            ("@cube.geo.json", geometry),
            ("@data.json", "[1, 2]"),
        ]
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
        .into(),
        images: ["dot.png", "cube.png"]
            .map(|name| (name.to_owned(), Arc::new(png(16, 16, [200, 100, 50, 255]))))
            .into(),
        sounds: [("beep.ogg".to_owned(), Arc::new(ogg))].into(),
    };
    let view = Rc::new(RefCell::new(world()));
    Loaded {
        vm: Vm::load(
            &pack,
            state.clone(),
            view.clone(),
            Duration::from_millis(250),
        ),
        state,
        view,
    }
}

fn world() -> HostView {
    let mut chunk = crate::chunk::Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            Arc::make_mut(&mut chunk).set_block(glam::IVec3::new(x, 64, z), 1, 0);
        }
    }
    let mut inventory = crate::modding::mod_events::InventoryView::default();
    inventory.slots[36] = Some(crate::inventory::ItemStack {
        id: 50,
        count: 3,
        damage: 0,
    });
    HostView {
        now: 12.5,
        username: "Steve".into(),
        window: (854, 480),
        gui: (427., 240.),
        gui_scale: 2.,
        in_world: true,
        server: "play.example".into(),
        friend: Some("0a1b".into()),
        player: crate::modding::mod_events::PlayerView {
            position: [8.5, 65., 8.5],
            on_ground: true,
            health: 20,
            can_fly: true,
            ..Default::default()
        },
        camera: Some(crate::modding::mod_events::CameraView {
            // As the game's own: the depth runs from 1 near to 0 far.
            matrix: glam::Mat4::perspective_rh(1.2, 1.78, 1000., 0.05)
                * glam::Mat4::look_to_rh(glam::Vec3::ZERO, glam::Vec3::X, glam::Vec3::Y),
            eye: glam::DVec3::new(8.5, 66.62, 8.5),
        }),
        entities: Arc::new(vec![crate::modding::mod_events::EntityView {
            id: 7,
            kind: "player",
            species: 0,
            name: "Alex".into(),
            position: [1., 65., 1.],
            yaw: 0.,
            invisible: false,
            pose: None,
        }]),
        blocks: Some(Arc::new(WorldView {
            chunks: [((0, 0), chunk)].into(),
            rain: 0.5,
            thunder: 0.,
        })),
        old_minimap: Some(Arc::new(crate::modding::old_minimap::OldMinimap {
            options: [("map_zoom".into(), "3".into())].into(),
            keys: [("menu".into(), "N".into())].into(),
            waypoints: vec![crate::modding::old_minimap::Waypoint {
                name: "Home".into(),
                position: [-14, 65, 22],
                dimension: 0,
            }],
        })),
        time: Some(6000.),
        controls: [true, false, false, false, false, false],
        inventory,
        climate: Some(Arc::new(crate::biome::Climate::new(7))),
        emote: Some("bow".into()),
        emotes: Arc::new(vec![("wave".into(), "Wave".into())]),
        ..HostView::default()
    }
}

#[test]
fn every_function_is_called_from_a_script_and_works() {
    let calls = calls();
    let called: std::collections::BTreeSet<&str> = calls.iter().map(|(name, _)| *name).collect();
    let listed: std::collections::BTreeSet<&str> =
        registry::API.iter().map(|entry| entry.name).collect();
    assert_eq!(calls.len(), called.len(), "a function is listed twice");
    let missing: Vec<_> = listed.difference(&called).collect();
    assert!(
        missing.is_empty(),
        "in the API and never called here: {missing:?}"
    );
    let unknown: Vec<_> = called.difference(&listed).collect();
    assert!(
        unknown.is_empty(),
        "called here and not in the API: {unknown:?}"
    );
    for (name, script) in calls {
        // The script is given the API through a copy that notes what it calls: a script
        // that only names its function is found out.
        let main = format!(
            r#"
            local real, called = oxide, {{}}
            local function noting(table, prefix)
                return setmetatable({{}}, {{ __index = function(_, key)
                    local value, name = table[key], prefix .. key
                    if type(value) == "table" then return noting(value, name .. ".") end
                    if type(value) ~= "function" then return value end
                    return function(...) called[name] = true return value(...) end
                end }})
            end
            local oxide = noting(real, "")
            real.events.on("tick", function()
                local worked = (function() {script} end)()
                print(worked == true, called["{name}"] == true)
            end)
            "#
        );
        let loaded = setting(&main);
        let vm = loaded
            .vm
            .unwrap_or_else(|error| panic!("{name}: {}", error.message));
        let mut errors = Vec::new();
        vm.emit(&Event::Tick, &mut budget(), &mut errors);
        assert_eq!(errors, [], "{name}");
        assert_eq!(
            log_of(&loaded.state).last().map(String::as_str),
            Some("true true"),
            "{name}: {script}"
        );
    }
}

/// Everything a script can hand a function that the function did not ask for.
const WRONG: &str = r##"
    local cyclic = {}
    cyclic.it = cyclic
    local wrong = {
        true, 0/0, math.huge, -math.huge, 1e308, -1, 0.5, 2^53, "", "\0\255", string.rep("x", 70000),
        "gui", {}, cyclic, { 0/0, 0/0, 0/0, 0/0, 0/0, 0/0 }, function() end, coroutine.create(function() end),
        buffer.create(8), oxide.assets.image("dot.png"), oxide.assets.font("dot.png"), oxide.assets.model("cube.geo.json"),
    }
    -- A table that has every key there is, and each of them wrong.
    local count = #wrong
    for n = 1, count do
        local value = wrong[n]
        table.insert(wrong, setmetatable({}, { __index = function() return value end, __len = function() return 20 end }))
    end
    -- And one that fails when it is looked into.
    table.insert(wrong, setmetatable({}, { __index = function() error("no") end }))
    local calls, refused = 0, 0
    local function try(f, ...)
        calls += 1
        if not pcall(f, ...) then refused += 1 end
    end
    local function abuse(f, ...)
        try(f, ...)
        local own, given = { ... }, select("#", ...)
        for _, value in wrong do
            for times = 1, 9 do
                local arguments = table.clone(own)
                for n = 1, times do arguments[given + n] = value end
                try(f, table.unpack(arguments, 1, given + times))
            end
            -- Right at first and then wrong: past a check of the first argument alone.
            for _, first in { 1, 50, 18, "x", "tick", "dot.png", "random.click", "forward" } do
                local arguments = table.clone(own)
                arguments[given + 1] = first
                for n = 2, 9 do arguments[given + n] = value end
                try(f, table.unpack(arguments, 1, given + 9))
            end
        end
    end
"##;

/// Whether every number a mod left with the host is one the game can use.
fn sound(state: &ModState) -> Result<(), String> {
    let clips: Vec<_> = state
        .clips
        .iter()
        .map(|clip| (clip.volume, clip.pitch, clip.position))
        .collect();
    let held = [
        format!("{:?} {:?}", state.movement, state.view),
        format!("{:?} {:?}", state.shakes, state.shading),
        format!("{:?} {:?}", state.halo, state.glows),
        format!("{:?} {:?}", state.shapes, state.models),
        format!("{:?} {:?}", state.fog, state.particles),
        format!("{:?} {:?}", state.pictures, state.sounds),
        format!("{:?} {clips:?}", state.weather),
        format!("{:?} {:?}", state.sky_frame, state.sky),
        format!("{:?}", state.things),
    ];
    for text in held {
        // As a whole word, and not in what is quoted: a sound may be asked for by any name.
        let numbers: Vec<&str> = text.split('"').step_by(2).collect();
        if let Some(wrong) = numbers
            .iter()
            .flat_map(|part| part.split(|c: char| !c.is_ascii_alphanumeric()))
            .find(|word| ["NaN", "inf"].contains(word))
        {
            return Err(format!("{wrong} in {}", &text[..text.len().min(600)]));
        }
    }
    for command in &state.loop_commands {
        if let crate::modding::mod_events::LoopCommand::Set { volume, pitch, .. } = command
            && !(volume.is_finite() && pitch.is_finite())
        {
            return Err("a loop's volume or pitch".into());
        }
    }
    let flat = state
        .draw
        .vertices
        .iter()
        .chain(&state.screen_draw.vertices);
    if flat
        .flat_map(|v| v.position.into_iter().chain(v.uv).chain(v.mask))
        .any(|number| !number.is_finite())
    {
        return Err("a vertex on the screen".into());
    }
    if (state.world_draw.vertices.iter())
        .flat_map(|v| v.position.into_iter().chain(v.uv))
        .any(|number| !number.is_finite())
    {
        return Err("a vertex in the world".into());
    }
    Ok(())
}

/// Runs `body` after `WRONG` and checks the mod's state. Returns how many calls it made.
fn abused(what: &str, body: &str) -> u32 {
    let loaded = setting(&format!(
        "{WRONG}\noxide.events.on('tick', function()\n{body}\nend)\n\
         oxide.events.on('leave', function() print('calls', calls, refused) end)"
    ));
    let vm = loaded
        .vm
        .unwrap_or_else(|error| panic!("{what}: {}", error.message));
    loaded
        .state
        .borrow_mut()
        .world_draw
        .begin(loaded.view.borrow().camera);
    let mut errors = Vec::new();
    let long = Duration::from_secs(60);
    vm.emit(&Event::Tick, &mut Budget::new(long, long), &mut errors);
    assert_eq!(errors, [], "{what}");
    if let Err(problem) = sound(&loaded.state.borrow()) {
        panic!("{what} let through a number that is none: {problem}");
    }
    // The VM is none the worse, and says how much it was put through.
    {
        let mut state = loaded.state.borrow_mut();
        state.log.clear();
        state.log_rate = Default::default();
    }
    vm.emit(&Event::Leave, &mut budget(), &mut errors);
    assert_eq!(errors, [], "{what}");
    let line = log_of(&loaded.state).pop().expect("it says so");
    line.split(' ').nth(1).and_then(|n| n.parse().ok()).unwrap()
}

#[test]
fn every_function_stands_whatever_it_is_given() {
    let mut calls = 0;
    for entry in registry::API {
        calls += abused(entry.name, &format!("abuse(oxide.{})", entry.name));
    }
    println!("{} functions, {calls} calls", registry::API.len());
    assert!(calls > 50_000);
}

#[test]
fn every_canvas_call_and_handle_stands_whatever_it_is_given() {
    let (vm, _, _) = running("");
    let names = |table: &Table| {
        let mut names = Vec::new();
        installed(table, "", &mut names);
        names.sort();
        names
    };
    let (flat, world) = (names(&vm.canvas), names(&vm.world_canvas));
    // The canvas of the world is listed as it is, as the other is.
    let mut listed: Vec<&str> = registry::WORLD_CANVAS
        .iter()
        .map(|(name, _, _)| *name)
        .collect();
    listed.sort_unstable();
    assert_eq!(world, listed);
    for (name, canvas) in flat
        .iter()
        .map(|name| (name, "hud"))
        .chain(world.iter().map(|name| (name, "world")))
    {
        let loaded = setting(&format!(
            "{WRONG}\nlocal function draw(d) abuse(d.{name}, d) abuse(d.{name}) end\n\
             if '{canvas}' == 'hud' then oxide.ui.hud('a', draw) else oxide.render.world('a', draw) end"
        ));
        let vm = loaded
            .vm
            .unwrap_or_else(|error| panic!("{}", error.message));
        loaded
            .state
            .borrow_mut()
            .world_draw
            .begin(loaded.view.borrow().camera);
        let mut errors = Vec::new();
        let long = Duration::from_secs(60);
        let mut budget = Budget::new(long, long);
        vm.draw_hud(&mut budget, &mut errors);
        vm.draw_world(&mut budget, &mut errors);
        assert_eq!(errors, [], "{canvas} {name}");
        if let Err(problem) = sound(&loaded.state.borrow()) {
            panic!("{canvas} {name}: {problem}");
        }
    }
    for (what, body) in [
        (
            "image:set_filter",
            "local i = oxide.assets.image('dot.png') abuse(i.set_filter, i)",
        ),
        (
            "map:render",
            "local m = oxide.world.map(64) abuse(m.render, m)",
        ),
        (
            "map:busy",
            "local m = oxide.world.map(64) abuse(m.busy, m) abuse(m.drawn, m)",
        ),
        (
            "loop:set",
            "local l = oxide.audio.loop('beep.ogg') abuse(l.set, l) abuse(l.stop, l)",
        ),
        (
            "placed shape",
            "local s = oxide.render.shape({ { quads = { { 0,0,0,0,0, 1,0,0,1,0, 1,1,0,1,1, 0,1,0,0,1 } } } }) local p = oxide.render.place(s, 1, 60, 1) \
             abuse(p.move, p) abuse(p.phase, p) abuse(p.shape, p) abuse(p.light, p) abuse(p.color, p) abuse(p.face, p) abuse(p.show, p) abuse(p.remove, p)",
        ),
        (
            "placed line",
            "local p = oxide.render.place_line(1, 60, 1, 2, 61, 2) \
             abuse(p.move, p) abuse(p.phase, p) abuse(p.shape, p) abuse(p.light, p)",
        ),
        (
            "placed item",
            "local p = oxide.render.place_item(1, 1, 60, 1) \
             abuse(p.move, p) abuse(p.color, p)",
        ),
        (
            "a shape's part",
            "local q = { 0,0,0,0,0, 1,0,0,1,0, 1,1,0,1,1, 0,1,0,0,1 } \
             for _, key in { 'image', 'quads', 'goals', 'track', 'shown' } do \
                 for _, value in wrong do \
                     local part = { quads = { q } } part[key] = value \
                     try(oxide.render.shape, { part }) \
                     if key ~= 'image' then part[key] = { value } try(oxide.render.shape, { part }) end \
                 end \
             end",
        ),
        (
            "a placed thing's look",
            "for _, key in { 'color', 'alpha', 'light', 'through', 'facing', 'phase', 'reach', 'shown', 'width', 'edges', 'scale' } do \
                 for _, value in wrong do \
                     try(oxide.render.place_line, 1, 60, 1, 2, 61, 2, { [key] = value }) \
                 end \
             end",
        ),
        (
            "font:measure",
            "local f = oxide.assets.font('dot.png') abuse(f.measure, f)",
        ),
    ] {
        abused(what, body);
    }
}

#[test]
fn a_mods_name_opens_nothing() {
    // The same script sees the same API whatever the mod is called: each of the mods this
    // repository ships, and two nobody has heard of.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods");
    let mut ids: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .filter_map(|entry| std::fs::read(entry.path().join("mod.json")).ok())
        .map(|manifest| Manifest::parse(&manifest).unwrap().id)
        .collect();
    assert!(
        ids.iter().any(|id| id == "toggle-sneak") && ids.len() > 5,
        "{ids:?}"
    );
    ids.extend(["nobody.at-all".to_owned(), "oxide".to_owned()]);
    let mut first: Option<Vec<String>> = None;
    for id in ids {
        let manifest =
            format!(r#"{{"format":1,"id":"{id}","name":"{id}","version":"1.0.0","api":"0.1"}}"#);
        let pack = Pack {
            source: Default::default(),
            manifest: Manifest::parse(manifest.as_bytes()).unwrap(),
            scripts: [("main".to_owned(), String::new())].into(),
            images: Default::default(),
            sounds: Default::default(),
        };
        let state = Rc::new(RefCell::new(ModState {
            id: id.clone(),
            ..ModState::default()
        }));
        let vm = Vm::load(&pack, state, Rc::default(), Duration::from_millis(250)).unwrap();
        let mut names = Vec::new();
        for (table, prefix) in [
            (vm.lua.globals().get::<Table>("oxide").unwrap(), "oxide."),
            (vm.canvas.clone(), "d:"),
            (vm.world_canvas.clone(), "w:"),
        ] {
            installed(&table, prefix, &mut names);
        }
        names.sort();
        assert!(names.len() > 100);
        match &first {
            None => first = Some(names),
            Some(first) => assert_eq!(&names, first, "{id} has another API"),
        }
    }
}

#[test]
fn the_client_knows_no_mod_by_name() {
    // No hook is kept for one mod: nowhere in the client, its tests apart, is a shipped
    // mod's id written. What a mod can do is in the registry and nowhere else.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let ids: Vec<String> = std::fs::read_dir(root.join("../../mods"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("mod.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let mut pending = vec![root.join("src")];
    let mut read = 0;
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "tests" {
                    pending.push(path);
                }
                continue;
            }
            if !(name.ends_with(".rs") || name.ends_with(".luau")) || name.ends_with("tests.rs") {
                continue;
            }
            read += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                for id in &ids {
                    assert!(
                        !code.contains(&format!("\"{id}\"")),
                        "{}:{} names the mod {id}",
                        path.display(),
                        number + 1
                    );
                }
            }
        }
    }
    assert!(read > 100);
}
