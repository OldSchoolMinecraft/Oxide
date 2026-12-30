//! What one call of each much-used part of the API costs a mod.
use super::*;

/// Each case is run `N` times in a loop of its own, less what the empty loop takes; the best
/// of eleven such runs is told, and the bytes of Luau memory a call leaves behind.
const SCRIPT: &str = r#"
    local N = 100
    local dot = oxide.assets.image("dot.png")
    local corners = { 0,64,0,0,0, 1,64,0,1,0, 1,65,0,1,1, 0,65,0,0,1 }
    local flat = { 0,0,0,0, 9,0,1,0, 9,9,1,1, 0,9,0,1 }
    local look = { light = 0.7 }
    local stack = { 280, 1, 0 }
    local world, position, now = oxide.world, oxide.player.position, oxide.timer.now
    local small = { orientation = 2, energy = 1.5, heat = 20, progress = 0.5, part = 1, tank = { false, 0 } }
    local cases: { { any } } = {
        { "(empty loop)", function(w, d) for i = 1, N do end end },
        { "a Luau function", function(w, d) local function f(x) return x end for i = 1, N do f(i) end end },
        { "timer.now", function(w, d) for i = 1, N do now() end end },
        { "player.position", function(w, d) for i = 1, N do position() end end },
        { "world.block", function(w, d) for i = 1, N do world.block(3, 60, 3) end end },
        { "world.brightness", function(w, d) for i = 1, N do world.brightness(3, 64, 3) end end },
        { "w:quad", function(w, d) for i = 1, N do w:quad(dot, corners, look) end end },
        { "w:quad, new tables", function(w, d) for i = 1, N do w:quad(dot, { 0,64,0,0,0, 1,64,0,1,0, 1,65,0,1,1, 0,65,0,0,1 }, { light = 0.7 }) end end },
        { "w:box", function(w, d) for i = 1, N do w:box(0, 64, 0, 1, 65, 1, look) end end },
        { "w:line", function(w, d) for i = 1, N do w:line(0, 64, 0, 1, 65, 1, look) end end },
        { "w:item", function(w, d) for i = 1, N do w:item(stack, 0, 64, 0, look) end end },
        { "d:rect", function(w, d) for i = 1, N do d:rect(1, 2, 3, 4, 0xFF0000) end end },
        { "d:image", function(w, d) for i = 1, N do d:image(dot, 1, 2, 3, 4) end end },
        { "d:quad", function(w, d) for i = 1, N do d:quad(dot, flat) end end },
        { "d:text", function(w, d) for i = 1, N do d:text(1, 2, "Engines: 30") end end },
        { "tiles.set", function(w, d) for i = 1, N do oxide.tiles.set(1, 2, 3, small) end end },
    }
    local part = function(name, x)
        return { name = name, pivot = { x, 12, 0 }, boxes = { { -2, 0, -2, 4, 12, 4, u = 0, v = 16 } } }
    end
    local beast = oxide.assets.parts({ texture = dot, width = 64, height = 32, parts = {
        part("head", 0), part("body", 0), part("leg1", 1), part("leg2", 2), part("leg3", 3), part("leg4", 4),
    } })
    local held = { yaw = 90, light = 0.8, pose = {} }
    for _, name in { "head", "body", "leg1", "leg2", "leg3", "leg4" } do
        held.pose[name] = { 0.1, 0.2, 0 }
    end
    local bare = { yaw = 90, light = 0.8 }
    table.insert(cases, { "w:model", function(w, d) for i = 1, N do w:model(beast, 0, 64, 0, bare) end end })
    table.insert(cases, { "w:model, posed", function(w, d) for i = 1, N do w:model(beast, 0, 64, 0, held) end end })
    table.insert(cases, { "entities.list, each", function(w, d) oxide.entities.list() end })
    table.insert(cases, { "world.time", function(w, d) for i = 1, N do world.time() end end })
    if oxide.render.place then
        local many = {}
        for _ = 1, 100 do table.move(corners, 1, 20, #many + 1, many) end
        local packed = buffer.create(#many * 8)
        for at, number in many do buffer.writef64(packed, (at - 1) * 8, number) end
        local shape = oxide.render.shape({ { image = dot, quads = { corners } } })
        local thing = oxide.render.place(shape, 0, 64, 0)
        table.insert(cases, { "w:quads, for each", function(w, d) w:quads(dot, many, look) end })
        table.insert(cases, { "w:quads, buffer", function(w, d) w:quads(dot, packed, look) end })
        table.insert(cases, { "placed:move", function(w, d) for i = 1, N do thing:move(i, 64, 0, 0.05) end end })
        table.insert(cases, { "placed:phase", function(w, d) for i = 1, N do thing:phase(0, i, 0.05) end end })
        table.insert(cases, { "render.place", function(w, d) for i = 1, N do oxide.render.place(shape, i, 64, 0, look) end end })
    end
    local canvas
    oxide.render.world("costs", function(w) canvas = w end)
    oxide.ui.hud("costs", function(d)
        local empty = 0
        for _, case in cases do
            local best, bytes = math.huge, math.huge
            for _ = 1, 11 do
                local held, start = collectgarbage("count"), os.clock()
                case[2](canvas, d)
                best = math.min(best, os.clock() - start)
                local grown = collectgarbage("count") - held
                if grown >= 0 then bytes = math.min(bytes, grown * 1024 / N) end
            end
            best *= 1e9 / N
            if empty == 0 then empty = best else best -= empty end
            print(string.format("%-20s %8.0f ns %6.0f bytes", case[1], best, bytes))
        end
    end)
"#;

/// cargo test --release -p oxide-client api_costs -- --ignored --nocapture
#[test]
#[ignore = "timing: what the calls mods make most cost"]
fn api_costs() {
    let (vm, state, view) = running_with(SCRIPT, &[("dot.png", png(4, 4, [255; 4]))]);
    {
        let mut view = view.borrow_mut();
        view.gui = (400., 200.);
        view.in_world = true;
        view.singleplayer = true;
        // A hundred, so that what the list costs is told for each.
        view.entities = std::sync::Arc::new(
            (0..100)
                .map(|id| crate::modding::mod_events::EntityView {
                    id,
                    kind: "mod",
                    species: 0,
                    name: "aether:moa".into(),
                    position: [0.; 3],
                    yaw: 0.,
                    invisible: false,
                    pose: Some(Default::default()),
                })
                .collect(),
        );
        let mut chunks = crate::chunk_map::ChunkMap::new();
        chunks.insert((0, 0), crate::chunk::Chunk::new());
        view.blocks = Some(std::sync::Arc::new(crate::modding::mod_events::WorldView {
            chunks,
            ..Default::default()
        }));
    }
    let mut errors = Vec::new();
    let mut budget = Budget::new(Duration::from_secs(30), Duration::from_secs(60));
    vm.draw_world(&mut budget, &mut errors);
    vm.draw_hud(&mut budget, &mut errors);
    assert_eq!(errors, []);
    for line in log_of(&state) {
        println!("{line}");
    }
}

/// cargo test --release -p oxide-client event_costs -- --ignored --nocapture
#[test]
#[ignore = "timing: what telling a mod of an event costs"]
fn event_costs() {
    use crate::{content::WorldEvent, modding::mod_events::Event};
    const N: u32 = 1000;
    let vm = running(
        r#"
        for _, name in { "tick", "frame", "world_tick", "block_ticked", "block_changed", "chunk_loaded" } do
            oxide.events.on(name, function() end)
        end
        "#,
    )
    .0;
    let cases = [
        ("respawn, not heard", Event::Respawn),
        ("tick", Event::Tick),
        ("frame", Event::Frame(0.01)),
        (
            "world_tick",
            Event::World(WorldEvent::WorldTick { time: 7 }),
        ),
        (
            "block_ticked",
            Event::World(WorldEvent::Ticked {
                at: [1, 2, 3],
                block: (179, 0),
            }),
        ),
        (
            "block_changed",
            Event::BlockChanged {
                at: [1, 2, 3],
                now: (179, 0),
                before: (0, 0),
            },
        ),
        ("chunk_loaded", Event::ChunkLoaded(1, 2)),
    ];
    let mut errors = Vec::new();
    for (name, event) in &cases {
        let mut best = f64::MAX;
        let mut asked = 0;
        for _ in 0..11 {
            let mut budget = Budget::new(Duration::from_secs(30), Duration::from_secs(60));
            let before = crate::alloc_report::asked();
            let started = std::time::Instant::now();
            for _ in 0..N {
                vm.emit(event, &mut budget, &mut errors);
            }
            best = best.min(started.elapsed().as_nanos() as f64 / f64::from(N));
            asked = crate::alloc_report::asked() - before;
        }
        println!(
            "{name:<20} {best:8.0} ns {:6.2} allocations",
            asked as f64 / f64::from(N)
        );
    }
    assert_eq!(errors, []);
}
