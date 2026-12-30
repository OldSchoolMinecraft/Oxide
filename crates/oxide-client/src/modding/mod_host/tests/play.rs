//! What mods make of playing: how the player moves and what they see, what they are told of
//! the world, and what they say to each other. Every hook is checked with mods that have
//! nothing in common with the ones this repository ships.

use super::*;
use crate::{camera::Perspective, player::Movement};

fn playing() -> HostView {
    HostView {
        player: crate::modding::mod_events::PlayerView {
            health: 20,
            on_ground: true,
            ..Default::default()
        },
        gui: (427., 240.),
        ..in_world()
    }
}

/// `forward`, `back`, `left`, `right`, `jump`, `sneak` held or not.
fn holding(view: &HostView, control: usize) -> HostView {
    let mut view = view.clone();
    view.controls[control] = true;
    view
}

#[test]
fn several_mods_change_the_movement_together() {
    let root = mods_folder(
        "host-movement",
        &[
            (
                "a.fast",
                "",
                "oxide.player.set_movement({ speed = 2, jump = 3 })",
            ),
            (
                "b.high",
                "",
                r#"
                oxide.events.on("tick", function()
                    oxide.player.set_movement({ jump = 1.5, fly = true })
                    oxide.player.set_sprinting(true)
                end)
                "#,
            ),
        ],
    );
    let mut host = host(&root);
    assert_eq!(
        host.movement(),
        Movement {
            speed: 2.,
            jump: 3.,
            ..Default::default()
        }
    );
    assert!(!host.sprint_held());
    step(&mut host, &playing(), 0.05);
    // The one that spoke last has the jump; the speed is still the first one's.
    assert_eq!(
        host.movement(),
        Movement {
            speed: 2.,
            jump: 1.5,
            fly: Some(true),
            ..Default::default()
        }
    );
    assert!(host.sprint_held());
    // A mod that stops leaves nothing behind.
    host.set_enabled("b.high", false).unwrap();
    assert_eq!(host.movement().jump, 3.);
    assert_eq!(host.movement().fly, None);
    assert!(!host.sprint_held());
    host.set_enabled("a.fast", false).unwrap();
    assert_eq!(host.movement(), Movement::default());
    drop(host);
    cleanup(&root);
}

#[test]
fn a_mod_that_breaks_lets_go_of_the_player_and_the_view() {
    let root = mods_folder(
        "host-movement-fault",
        &[(
            "breaks",
            "",
            r#"
            oxide.player.set_movement({ speed = 5, fly = true })
            oxide.player.set_sprinting(true)
            oxide.camera.set({ fov = 0.5, perspective = "back" })
            oxide.camera.shake(5, 5)
            oxide.events.on("tick", function() error("broken") end)
            "#,
        )],
    );
    let mut host = host(&root);
    assert_eq!(host.movement().speed, 5.);
    assert_eq!(host.view_change().2, Some(Perspective::Rear));
    for _ in 0..5 {
        step(&mut host, &playing(), 0.05);
    }
    assert!(matches!(status(&host, "breaks"), Status::Faulted(_)));
    assert_eq!(host.movement(), Movement::default());
    assert!(!host.sprint_held());
    assert_eq!(host.view_change(), (Default::default(), false, None));
    drop(host);
    cleanup(&root);
}

/// Creative flight in any game mode, and sprinting by two taps or a key, which makes the
/// flight faster and the view wider.
const RUNNER: &str = r#"
    local running, was_forward, was_sprinting = false, false, false
    local last_tap = -math.huge
    local function tell(sprinting)
        oxide.player.set_movement({ fly = true, fly_speed = if sprinting then 2 else 1 })
        oxide.camera.set({ fov = if sprinting then 1.15 else 1, smooth = true })
    end
    oxide.input.bind({ id = "sprint", name = "Sprint", default = "LMENU" }, function() end)
    tell(false)
    oxide.events.on("frame", function()
        local forward = oxide.input.is_down("forward")
        if forward and not was_forward then
            local now = oxide.timer.now()
            running = now - last_tap <= 0.35
            last_tap = now
        elseif not forward then
            running = false
        end
        was_forward = forward
        oxide.player.set_sprinting(running or oxide.input.is_down("sprint"))
        local sprinting = oxide.player.sprinting() == true
        if sprinting ~= was_sprinting then
            was_sprinting = sprinting
            tell(sprinting)
        end
    end)
"#;

#[test]
fn a_mod_flies_in_survival_and_sprints() {
    let root = mods_folder("host-runner", &[("a.runner", "", RUNNER)]);
    let mut host = host(&root);
    let row = host.rows().remove(0);
    assert_eq!(row.status, Status::Enabled);
    assert_eq!(
        row.bindings,
        [(
            "sprint".to_owned(),
            "Sprint".to_owned(),
            Some(KeyCode::AltLeft)
        )]
    );
    // Creative flight is allowed from the start, whatever the game mode.
    assert_eq!(host.movement().fly, Some(true));
    let idle = playing();
    let forward = holding(&idle, 0);
    let frame = |host: &mut ModHost, view: &HostView, seconds: f64| {
        step(host, view, seconds);
        host.frame(Some(view.clone()), seconds, true);
    };
    // Walking is walking.
    frame(&mut host, &idle, 0.05);
    for _ in 0..20 {
        frame(&mut host, &forward, 0.05);
    }
    assert!(!host.sprint_held());
    // Two taps: sprinting, for as long as the second is held.
    frame(&mut host, &idle, 0.5);
    frame(&mut host, &forward, 0.05);
    frame(&mut host, &idle, 0.1);
    for _ in 0..20 {
        frame(&mut host, &forward, 0.05);
        assert!(host.sprint_held());
    }
    frame(&mut host, &idle, 0.05);
    assert!(!host.sprint_held());
    // Two taps too far apart are two steps.
    frame(&mut host, &idle, 0.6);
    frame(&mut host, &forward, 0.05);
    frame(&mut host, &idle, 0.4);
    frame(&mut host, &forward, 0.05);
    assert!(!host.sprint_held());
    // The key does it too.
    let mut key = forward.clone();
    key.keys = vec![KeyCode::AltLeft];
    frame(&mut host, &key, 0.05);
    assert!(host.sprint_held());
    // Once the player really runs, the view widens and flight is twice as fast.
    key.player.sprinting = true;
    frame(&mut host, &key, 0.05);
    assert_eq!(host.movement().fly_speed, 2.);
    let (change, smooth, _) = host.view_change();
    assert!(change.fov > 1. && smooth);
    frame(&mut host, &idle, 0.05);
    assert_eq!(host.movement().fly_speed, 1.);
    assert_eq!(host.view_change().0.fov, 1.);
    assert_eq!(host.take_chat(), Vec::<String>::new());
    // Switched off, even in the air, it leaves the player as the game has them.
    host.set_enabled("a.runner", false).unwrap();
    assert_eq!(host.movement(), Movement::default());
    assert!(!host.sprint_held());
    drop(host);
    cleanup(&root);
}

#[test]
fn views_add_up_and_shakes_die_away() {
    let root = mods_folder(
        "host-view",
        &[
            (
                "a.zoom",
                "",
                r#"oxide.camera.set({ fov = 0.5, roll = 10, perspective = "front" })"#,
            ),
            (
                "b.lean",
                "",
                r#"
                oxide.camera.set({ fov = 0.5, roll = 5, up = 1, smooth = true, perspective = "back" })
                oxide.events.on("leave", function() end)
                oxide.input.bind({ id = "shake", default = "K" }, function() oxide.camera.shake(8, 1) end)
                "#,
            ),
        ],
    );
    let mut host = host(&root);
    let (change, smooth, perspective) = host.view_change();
    assert_eq!(
        (change.fov, change.roll, change.offset),
        (0.25, 15., [0., 1., 0.])
    );
    assert!(smooth);
    assert_eq!(perspective, Some(Perspective::Rear));
    step(&mut host, &playing(), 0.05);
    assert!(host.key_pressed(KeyCode::KeyK));
    let mut furthest = 0_f32;
    for _ in 0..10 {
        step(&mut host, &playing(), 0.03);
        furthest = furthest.max((host.view_change().0.roll - 15.).abs());
    }
    assert!(furthest > 1. && furthest <= 8., "{furthest}");
    step(&mut host, &playing(), 1.);
    assert_eq!(host.view_change().0.roll, 15.);
    drop(host);
    cleanup(&root);
}

#[test]
fn mods_are_told_what_happens_in_the_world() {
    let root = mods_folder(
        "host-events",
        &[(
            "told",
            "",
            r#"
            for _, event in { "dimension", "respawn", "resize", "chunk_loaded", "chunk_unloaded",
                "block_changed", "entity_removed", "emote_started", "emote_ended" } do
                oxide.events.on(event, function(...) print(event, ...) end)
            end
            oxide.events.on("entity_added", function(entity)
                print("entity_added", entity.id, entity.kind, entity.name)
            end)
            "#,
        )],
    );
    let mut host = host(&root);
    // The game is asked to fill in what the events are worked out from.
    assert!(host.wants_world() && host.wanted_entities() != 0);
    let world = |chunks: &[((i32, i32), &std::sync::Arc<crate::chunk::Chunk>)]| {
        Some(std::sync::Arc::new(crate::modding::mod_events::WorldView {
            chunks: chunks
                .iter()
                .map(|(at, chunk)| (*at, (*chunk).clone()))
                .collect(),
            ..Default::default()
        }))
    };
    let alex = crate::modding::mod_events::EntityView {
        id: 7,
        kind: "player",
        species: 0,
        name: "Alex".into(),
        position: [0.; 3],
        yaw: 0.,
        invisible: false,
        pose: None,
    };
    let chunk = crate::chunk::Chunk::new();
    let mut view = playing();
    view.entities_known = true;
    view.entities = std::sync::Arc::new(vec![alex]);
    view.blocks = world(&[((0, 0), &chunk), ((-1, 2), &chunk)]);
    let mut seen = 0;
    let mut told = |host: &mut ModHost, view: &HostView| {
        step(host, view, 0.05);
        let lines: Vec<String> = host
            .log(500)
            .into_iter()
            .filter_map(|line| line.strip_prefix("[told] ").map(str::to_owned))
            .filter(|line| !line.starts_with("loaded "))
            .collect();
        let new = lines[seen..].to_vec();
        seen = lines.len();
        new
    };
    let mut first = told(&mut host, &view);
    first.sort();
    assert_eq!(
        first,
        [
            "chunk_loaded -1 2",
            "chunk_loaded 0 0",
            "entity_added 7 player Alex"
        ]
    );
    assert_eq!(told(&mut host, &view), Vec::<String>::new());
    // A torch is placed, and beside it a block only turns.
    let mut changed = chunk.clone();
    {
        let chunk = std::sync::Arc::make_mut(&mut changed);
        chunk.set_block(glam::IVec3::new(3, 70, 15), 50, 5);
        chunk.set_block(glam::IVec3::new(4, 71, 0), 0, 2);
    }
    view.blocks = world(&[((0, 0), &chunk), ((-1, 2), &changed)]);
    assert_eq!(
        told(&mut host, &view),
        [
            "block_changed -13 70 47 50 5 0 0",
            "block_changed -12 71 32 0 2 0 0"
        ]
    );
    view.entities = Default::default();
    view.emote = Some("wave".into());
    view.gui = (300., 200.);
    view.blocks = world(&[((0, 0), &chunk)]);
    assert_eq!(
        told(&mut host, &view),
        [
            "resize 300 200",
            "emote_started wave",
            "chunk_unloaded -1 2",
            "entity_removed 7"
        ]
    );
    // Another dimension: its chunks are all new, though one is at the place of another.
    view.emote = None;
    view.player.dimension = -1;
    view.player.health = 0;
    view.blocks = world(&[((0, 0), &changed)]);
    assert_eq!(
        told(&mut host, &view),
        [
            "dimension -1",
            "emote_ended wave",
            "chunk_unloaded 0 0",
            "chunk_loaded 0 0"
        ]
    );
    view.player.health = 20;
    assert_eq!(told(&mut host, &view), ["respawn"]);
    drop(host);
    cleanup(&root);
}

#[test]
fn mods_call_each_other_and_tell_each_other_things() {
    let root = mods_folder(
        "host-peers",
        &[
            (
                "shop",
                "",
                r#"
                local sold = 0
                oxide.mods.export("price", function(item, options)
                    sold += 1
                    return options.base * 2, { item = item, sold = sold }
                end)
                oxide.mods.export("slow", function() while true do end end)
                oxide.mods.export("back", function() return oxide.mods.call("buyer", "hello") end)
                oxide.mods.export("gone", function() end)
                oxide.mods.export("gone", nil)
                "#,
            ),
            (
                "buyer",
                r#","depends":{"shop":"*"}"#,
                r#"
                oxide.mods.export("hello", function() return "hi" end)
                oxide.events.on("shop:opened", function(data) print("told", data.name, #data.list) end)
                oxide.events.on("buyer:own", function(data) print("own", data) end)
                oxide.events.on("tick", function()
                    for _, mod in oxide.mods.list() do print("mod", mod.id, mod.version) end
                    local price, receipt = oxide.mods.call("shop", "price", "cake", { base = 4 })
                    print("price", price, receipt.item, receipt.sold)
                    print(pcall(oxide.mods.call, "shop", "gone"))
                    print(pcall(oxide.mods.call, "nobody", "price"))
                    print(pcall(oxide.mods.call, "shop", "price", print))
                    print(pcall(oxide.mods.call, "shop", "back"))
                    print(pcall(oxide.mods.call, "buyer", "hello"))
                    oxide.events.emit("own", 5)
                end)
                oxide.events.on("leave", function()
                    print("slow", pcall(oxide.mods.call, "shop", "slow"))
                    print("again", pcall(oxide.mods.call, "shop", "slow"))
                end)
                "#,
            ),
            (
                "teller",
                "",
                r#"oxide.events.on("tick", function() oxide.events.emit("news", { 1 }) end)"#,
            ),
        ],
    );
    let mut host = host(&root);
    step(&mut host, &playing(), 0.05);
    step(&mut host, &playing(), 0.01);
    for line in [
        "mod buyer",
        "mod shop",
        "mod teller",
        "price 8 cake 1",
        "offers no function \"gone\"",
        "no mod \"nobody\" is running",
        "not a function",
        "in the middle of this call",
        "own 5",
    ] {
        assert!(logged(&host, line), "{line}\n{:#?}", host.log(60));
    }
    // A mod that runs away in another's call is stopped there: it is not run a second time,
    // and the one that called it goes on.
    let outside = HostView {
        in_world: false,
        ..playing()
    };
    step(&mut host, &outside, 0.05);
    assert!(
        logged(&host, "slow false runtime error: shop.slow"),
        "{:#?}",
        host.log(60)
    );
    assert!(logged(&host, "again false runtime error: shop has stopped"));
    assert!(matches!(status(&host, "shop"), Status::Faulted(r) if r.contains("time limit")));
    for id in ["buyer", "teller"] {
        assert_eq!(status(&host, id), Status::Enabled);
    }
    // One that is stopped can no longer be called, and takes its functions with it.
    step(&mut host, &playing(), 0.05);
    assert!(logged(&host, "no mod \"shop\" is running"));
    drop(host);
    cleanup(&root);
}

#[test]
fn the_players_things_and_the_worlds_shape_are_read() {
    let root = mods_folder(
        "host-reads",
        &[(
            "reads",
            "",
            r#"
            oxide.events.on("tick", function()
                local held = oxide.inventory.held()
                print("held", held.id, held.count, held.name, oxide.inventory.selected())
                print("slot", oxide.inventory.slots()[9].id, oxide.inventory.slots()[0])
                local window = oxide.inventory.window()
                print("window", window.kind, window.title, window.size, window.slots[1].count, window.slots[0])
                print("cursor", oxide.inventory.cursor())
                local pick = oxide.inventory.item(278)
                print("item", pick.name, pick.max_stack, pick.max_damage, pick.block, oxide.inventory.item(9999))
                print("height", oxide.world.height(3, 4), oxide.world.height(3, 4, true), oxide.world.height(99, 0))
                local hit = oxide.world.raycast(3.5, 75, 4.5, 0, -1, 0, 20)
                print("ray", hit.x, hit.y, hit.z, hit.id, hit.side, hit.distance, hit.hit_y)
                print("miss", oxide.world.raycast(8.5, 75, 4.5, 0, 1, 0, 20))
                print("boxes", #oxide.world.boxes(3, 64, 4), oxide.world.boxes(3, 64, 4)[1][5], #oxide.world.boxes(3, 90, 4), oxide.world.boxes(99, 0, 0))
                print("collides", oxide.world.collides(3.2, 64.5, 4.2, 3.4, 70, 4.4), oxide.world.collides(3.2, 66, 4.2, 3.4, 70, 4.4))
                print("biome", oxide.world.biome(0, 0))
                print("text", oxide.player.can_fly(), oxide.player.flying(), oxide.player.sprinting())
            end)
            "#,
        )],
    );
    let mut host = host(&root);
    let item = |id, count| {
        Some(crate::inventory::ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    let mut view = playing();
    view.inventory.slots[38] = item(50, 12);
    view.inventory.slots[9] = item(1, 64);
    view.inventory.selected = 2;
    view.inventory.window = Some(crate::modding::mod_events::WindowView {
        kind: "chest",
        title: "Chest".into(),
        slots: vec![None, item(3, 5), None],
    });
    let mut chunk = crate::chunk::Chunk::new();
    {
        let chunk = std::sync::Arc::make_mut(&mut chunk);
        chunk.set_block(glam::IVec3::new(3, 64, 4), 1, 0);
        // A torch on the stone: a block, and nothing that stops the player.
        chunk.set_block(glam::IVec3::new(3, 65, 4), 50, 5);
    }
    view.blocks = Some(std::sync::Arc::new(crate::modding::mod_events::WorldView {
        chunks: [((0, 0), chunk)].into(),
        ..Default::default()
    }));
    view.climate = Some(std::sync::Arc::new(crate::biome::Climate::new(1234)));
    step(&mut host, &view, 0.05);
    let (temperature, humidity) = crate::biome::Climate::new(1234).at(0, 0);
    let biome = crate::generation::Biome::at(temperature, humidity).name();
    for line in [
        "held 50 12 Torch 3",
        "slot 1 nil",
        "window chest Chest 3 5 nil",
        "item Diamond Pickaxe 1 1561 false nil",
        "height 66 65 nil",
        "ray 3 65 4 50",
        "miss nil",
        "boxes 1 65 0 nil",
        "collides true false",
        &format!("biome {biome}"),
        "text false false false",
    ] {
        assert!(logged(&host, line), "{line}\n{:#?}", host.log(60));
    }
    assert_eq!(status(&host, "reads"), Status::Enabled);
    drop(host);
    cleanup(&root);
}
