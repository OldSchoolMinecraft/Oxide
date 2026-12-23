//! `oxide.blocks.add`, `items.add`, `recipes.add`, `dimensions.add` and what a mod asks of a
//! singleplayer world: what a script says is what the game is given, and what it gets wrong
//! is refused with the reason.

use super::*;
use crate::{
    content::{Drop, Shape, Tool, WorldEvent, WorldOrder},
    dimension::Feature,
    inventory::ItemStack,
    modding::mod_events::ModCommand,
};

#[test]
fn what_a_script_adds_is_what_the_game_is_given() {
    let (_, state, _) = running(
        r#"
        oxide.blocks.add(169, {
            name = "Holystone", names = { [2] = "Mossy Holystone" }, subtypes = true,
            tile = 140, tiles = { top = 141, [2] = 142, [3] = { side = 143 } },
            colors = { [1] = 0xFF8000 },
            hardness = 0.5, sound = "stone", tool = "pickaxe", level = 1, needs_tool = true,
            drops = { { metadata = 0, item = 169, damage = 0 }, { item = 400, count = { 2, 4 } } },
            placed = 1, fuel = 300, ticks = true,
        })
        oxide.blocks.add(171, { name = "Aercloud", shape = "clear", solid = false, tile = 150, opacity = 3 })
        oxide.blocks.add(197, { name = "Flower", shape = "cross", tile = 151, on = { 167, 166 }, drops = false })
        oxide.blocks.add(182, { name = "Torch", shape = "torch", tile = 152, light = 14 })
        oxide.blocks.add(165, { name = "Portal", shape = "pane", tile = 153, hardness = -1, usable = { 1, 3 }, lets_place = true })
        oxide.blocks.add(198, {
            name = "Engine", shape = "cutout", tile = 154,
            item = {
                boxes = { { 0, 0, 0, 1, 0.25, 1, tile = 155 }, { 0.25, 0.25, 0.25, 0.75, 1, 0.75 } },
                states = { [2] = { { 0, 0, 0, 1, 1, 1, tiles = { top = 156 } } } },
            },
        })
        oxide.items.add(400, {
            name = "Zanite Pickaxe", icon = 150, stack = 1, durability = 250,
            tool = { kind = "pickaxe", speed = 6, level = 2 }, attack = 4,
        })
        oxide.items.add(401, { name = "Seeds", icon = 151, places = { 197, 3 }, food = 2, usable = true })
        oxide.items.add(402, { name = "Pipe", tile = 300, tiles = { [1] = 301 }, shape = { boxes = { { 0.25, 0, 0.25, 0.75, 1, 0.75 } } } })
        oxide.items.claim(326, 89)
        oxide.items.claim(326, 89)
        oxide.recipes.add({ output = 400, shape = { "ZZZ", " Y ", " Y " }, key = { Z = 169, Y = { 280, 0 } } })
        oxide.recipes.add({ output = { 401, 4 }, ingredients = { 197 } })
        oxide.recipes.add({ output = { 265, 1, 0 }, smelt = 169 })
        oxide.dimensions.add(3, {
            name = "the Aether",
            land = { stone = 169, top = 167, filler = 166 },
            features = {
                { kind = "lake", liquid = 9, chance = 3 },
                { kind = "vein", block = 181, size = 16, count = 20 },
                { kind = "cloud", block = { 171, 1 }, size = 8, chance = 13, from = 32, span = 64 },
                { kind = "trees", kinds = { { log = 175, leaves = 177, weight = 99 }, { log = { 175, 2 }, leaves = 178, tall = true } } },
            },
            sky = 0xC0C0FF, fog = 0x8080A0, time = 6000, clouds = 8, weather = false,
            below = { dimension = 0, y = 127 },
        })
        "#,
    );
    let state = state.borrow();
    assert!(state.content_changed);
    let content = &state.content;
    let stone = &content.blocks[&169];
    assert_eq!(
        (stone.name.as_str(), stone.name(2)),
        ("Holystone", "Mossy Holystone")
    );
    assert!(stone.subtypes && stone.needs_tool && stone.ticks && stone.solid);
    assert_eq!(
        (stone.shape, stone.opacity, stone.placed, stone.fuel),
        (Shape::Cube, 255, 1, 300)
    );
    assert_eq!(stone.tool, Some((Tool::Pickaxe, 1)));
    // Beta's order of faces: bottom, top, then the four sides.
    assert_eq!(stone.tiles[0], [140, 141, 140, 140, 140, 140]);
    assert_eq!(stone.tiles[2], [142; 6]);
    assert_eq!(stone.tiles[3], [140, 141, 143, 143, 143, 143]);
    assert_eq!(stone.colors[1], [1., 128. / 255., 0.]);
    assert_eq!(stone.colors[0], [1.; 3]);
    assert_eq!(
        stone.drops,
        [
            Drop {
                metadata: Some(0),
                item: 169,
                count: (1, 1),
                damage: Some(0)
            },
            Drop {
                metadata: None,
                item: 400,
                count: (2, 4),
                damage: None
            },
        ]
    );
    let cloud = &content.blocks[&171];
    assert_eq!(
        (cloud.shape, cloud.solid, cloud.opacity),
        (Shape::Clear, false, 3)
    );
    let flower = &content.blocks[&197];
    assert_eq!(
        (flower.shape, flower.solid, flower.opacity),
        (Shape::Cross, false, 0)
    );
    assert_eq!(flower.stands_on, [167, 166]);
    assert_eq!(flower.dropped(197, 0, |_| 0), None);
    assert_eq!(
        (content.blocks[&182].shape, content.blocks[&182].emission),
        (Shape::Torch, 14)
    );
    assert_eq!(
        (
            content.blocks[&165].shape,
            content.blocks[&165].usable,
            content.blocks[&165].lets_place
        ),
        (Shape::Pane, 0b1010, true)
    );
    // The engine's item is drawn as its boxes, the third kind of it as one of its own.
    let engine = &content.blocks[&198].item_shape;
    assert_eq!(engine.boxes.len(), 2);
    assert_eq!(
        (engine.boxes[0].high, engine.boxes[0].tiles[2]),
        ([1., 0.25, 1.], Some(155))
    );
    assert_eq!(engine.boxes[1].tiles, [None; 6]);
    assert_eq!(engine.of(2).len(), 1);
    assert_eq!(engine.of(2)[0].tiles[2], Some(156));
    assert!(content.blocks[&169].item_shape.boxes.is_empty());
    // The pipe is a tube; the pickaxe flat.
    let pipe = &content.items[&402].shape;
    assert_eq!(
        (pipe.boxes.len(), pipe.boxes[0].low, pipe.boxes[0].tiles),
        (1, [0.25, 0., 0.25], [None; 6])
    );
    assert!(content.items[&400].shape.boxes.is_empty());
    let pick = &content.items[&400];
    assert_eq!(
        (pick.max_stack, pick.max_damage, pick.attack),
        (1, 250, Some(4))
    );
    assert!(
        pick.handheld
            && pick
                .tool
                .is_some_and(|tool| tool.speed == 6. && tool.level == 2)
    );
    let seeds = &content.items[&401];
    assert_eq!(
        (seeds.places, seeds.food, seeds.usable),
        (Some((197, 3)), Some(2), true)
    );
    let pipe = &content.items[&402];
    assert!(pipe.atlas && !seeds.atlas);
    assert_eq!((pipe.icon(0), pipe.icon(1)), (300, 301));
    assert_eq!(content.claims, [(326, Some(89))]);
    assert_eq!(content.recipes.len(), 2);
    let shaped = &content.recipes[0];
    assert_eq!((shaped.width, shaped.height, shaped.output.id), (3, 3, 400));
    assert_eq!(shaped.ingredients[0], Some((169, -1)));
    assert_eq!(shaped.ingredients[3], None);
    assert_eq!(shaped.ingredients[4], Some((280, 0)));
    assert_eq!(
        (content.recipes[1].width, content.recipes[1].output.count),
        (0, 4)
    );
    assert_eq!(content.smelting[&169].id, 265);
    let aether = &content.dimensions[&3];
    assert_eq!(aether.name, "the Aether");
    assert_eq!(
        (aether.land.stone, aether.land.top, aether.land.filler),
        (169, 167, 166)
    );
    assert_eq!(aether.features.len(), 4);
    assert!(matches!(
        aether.features[0],
        Feature::Lake {
            liquid: 9,
            chance: 3
        }
    ));
    assert!(matches!(
        aether.features[2],
        Feature::Cloud {
            block: (171, 1),
            size: 8,
            flat: false,
            chance: 13,
            from: 32,
            span: 64
        }
    ));
    let Feature::Trees { kinds, .. } = &aether.features[3] else {
        panic!("trees");
    };
    assert_eq!(kinds[0].1, 99);
    assert!(kinds[1].0.tall && kinds[1].0.log == (175, 2));
    assert_eq!(aether.sky, Some([192. / 255., 192. / 255., 1.]));
    assert_eq!(
        (aether.time, aether.clouds, aether.weather),
        (Some(6000), Some(8.), false)
    );
    assert_eq!(aether.below, Some((0, 127.)));
}

#[test]
fn what_a_script_gets_wrong_is_refused_with_the_reason() {
    for (script, reason) in [
        ("oxide.blocks.add(50, { tile = 1 })", "from 97 to 255"),
        ("oxide.blocks.add(200, {})", "a tile, or tiles by face"),
        (
            "oxide.blocks.add(200, { tile = 1, shape = \"blob\" })",
            "no shape",
        ),
        (
            "oxide.blocks.add(200, { tile = 1, sound = \"moo\" })",
            "no sound",
        ),
        (
            "oxide.blocks.add(200, { tile = 1, tool = \"spoon\" })",
            "no tool",
        ),
        (
            "oxide.blocks.add(200, { tile = 512 })",
            "a tile is a whole number",
        ),
        (
            "oxide.blocks.add(200, { tile = 1, light = 16 })",
            "light is a whole number",
        ),
        (
            "oxide.blocks.add(200, { tile = 1, drops = 5 })",
            "drops is a table",
        ),
        ("oxide.items.add(300, { icon = 1 })", "from 360 to 31999"),
        ("oxide.items.add(2256, { icon = 1 })", "Beta's records"),
        (
            "oxide.items.add(400, { name = \"x\" })",
            "an item has an icon",
        ),
        (
            "oxide.items.add(400, { icon = 1, tile = 2 })",
            "an icon or a tile, not both",
        ),
        (
            "oxide.items.add(400, { tile = 2, icons = { 3 } })",
            "has no `icons`",
        ),
        (
            "oxide.items.add(400, { icon = 1, shape = { boxes = { { 0, 0, 0, 1, 1, 1 } } } })",
            "from the terrain atlas",
        ),
        ("oxide.recipes.add({ output = 1 })", "a shape and a key"),
        (
            "oxide.recipes.add({ output = 1, shape = { \"AB\", \"A\" }, key = { A = 1, B = 2 } })",
            "all as long",
        ),
        (
            "oxide.recipes.add({ output = 1, shape = { \"A\" }, key = {} })",
            "the key has no \"A\"",
        ),
        (
            "oxide.dimensions.add(0, { land = { stone = 1, top = 2, filler = 3 } })",
            "from 1 to 127",
        ),
        (
            "oxide.dimensions.add(3, { land = { stone = 1, top = 2, filler = 3 }, features = { { kind = \"volcano\" } } })",
            "no feature",
        ),
        (
            "oxide.world.fill(0, 0, 0, 100, 100, 100, 1)",
            "at most 32768 blocks",
        ),
        ("oxide.player.launch(0, 50, 0)", "at most 10 blocks a tick"),
        ("oxide.inventory.set(3, 1)", "a slot of the player's"),
    ] {
        let error = load_error(script, Duration::from_millis(250));
        assert!(
            error.message.contains(reason),
            "{script}: {}",
            error.message
        );
    }
}

#[test]
fn a_singleplayer_world_is_asked_and_a_server_is_not() {
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            print(
                oxide.world.set_block(1.5, 64, -2.5, 169, 2),
                oxide.world.fill(3, 60, 3, 1, 62, 1, 4),
                oxide.world.drop(0.5, 70, 0.5, { 280, 2 }, { 0, 0.25, -0.5 }, 0),
                oxide.world.grow_tree(4, 65, 4, { log = 17, leaves = { 18, 1 }, tall = true, soil = { 2, 3 } }),
                oxide.player.travel(-1, 10, nil, 20),
                oxide.player.travel(42),
                oxide.player.launch(0, 2, 0),
                oxide.inventory.give({ 264, 3 }),
                oxide.inventory.set(36, nil)
            )
        end)
        oxide.events.on("block_ticked", function(x, y, z, id, metadata) print("ticked", x, y, z, id, metadata) end)
        oxide.events.on("block_broken", function(x, y, z, id, metadata, tool) print("broken", x, y, z, id, metadata, tool) end)
        oxide.events.on("block_used", function(x, y, z, id, metadata, face, item) print("used", x, y, z, id, metadata, face, item and item.id) end)
        oxide.events.on("item_used", function(item, x, y, z, face) print("item", item.id, item.count, x, y, z, face) end)
        oxide.events.on("arrived", function(dimension, x, y, z) print("arrived", dimension, x, y, z) end)
        "#,
    );
    let mut errors = Vec::new();
    // On a server, and outside any world, nothing is asked.
    for (in_world, singleplayer) in [(false, false), (true, false)] {
        {
            let mut view = view.borrow_mut();
            (view.in_world, view.singleplayer) = (in_world, singleplayer);
        }
        vm.emit(&Event::Tick, &mut budget(), &mut errors);
    }
    assert_eq!(errors, []);
    let refused = "false false false false false false false false false";
    assert_eq!(log_of(&state), [refused, refused]);
    assert!(state.borrow().commands.is_empty());
    {
        let mut view = view.borrow_mut();
        (view.in_world, view.singleplayer) = (true, true);
    }
    state.borrow_mut().log.clear();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    // All but the journey to a dimension there is not.
    assert_eq!(
        log_of(&state),
        ["true true true true true false true true true"]
    );
    let orders: Vec<WorldOrder> = state
        .borrow()
        .commands
        .iter()
        .map(|command| match command {
            ModCommand::World(order) => order.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(orders.len(), 8);
    assert_eq!(
        orders[0],
        WorldOrder::SetBlock {
            at: [1, 64, -3],
            block: (169, 2)
        }
    );
    // The corners in either order.
    assert_eq!(
        orders[1],
        WorldOrder::Fill {
            from: [1, 60, 1],
            to: [3, 62, 3],
            block: (4, 0)
        }
    );
    assert!(matches!(
        orders[2],
        WorldOrder::Drop {
            stack: ItemStack {
                id: 280,
                count: 2,
                damage: 0,
                ..
            },
            motion: Some([0., 0.25, -0.5]),
            delay: 0,
            ..
        }
    ));
    assert!(
        matches!(orders[3], WorldOrder::Grow { at: [4, 65, 4], tree, soil }
        if tree.tall && tree.leaves == (18, 1) && soil.top == 2 && soil.filler == 3)
    );
    assert_eq!(
        orders[4],
        WorldOrder::Travel {
            to: -1,
            x: Some(10.),
            y: None,
            z: Some(20.)
        }
    );
    assert_eq!(orders[5], WorldOrder::Launch([0., 2., 0.]));
    assert!(matches!(
        orders[6],
        WorldOrder::Give(ItemStack {
            id: 264,
            count: 3,
            ..
        })
    ));
    assert_eq!(
        orders[7],
        WorldOrder::SetSlot {
            slot: 36,
            stack: None
        }
    );

    // What the world tells the mods of.
    state.borrow_mut().log.clear();
    let stick = ItemStack {
        id: 280,
        count: 5,
        damage: 0,
        enchants: Default::default(),
    };
    for event in [
        WorldEvent::Ticked {
            at: [1, 2, 3],
            block: (179, 0),
        },
        WorldEvent::Broken {
            at: [1, 2, 3],
            block: (169, 1),
            tool: 400,
        },
        WorldEvent::Used {
            at: [4, 5, 6],
            face: 1,
            block: (173, 0),
            item: Some(stick),
        },
        WorldEvent::ItemUsed {
            item: stick,
            on: Some(([7, 8, 9], 3)),
        },
        WorldEvent::ItemUsed {
            item: stick,
            on: None,
        },
        WorldEvent::Arrived {
            dimension: 3,
            at: [0.5, 80., -0.5],
        },
    ] {
        vm.emit(&Event::World(event), &mut budget(), &mut errors);
    }
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        [
            "ticked 1 2 3 179 0",
            "broken 1 2 3 169 1 400",
            "used 4 5 6 173 0 1 280",
            "item 280 5 7 8 9 3",
            "item 280 5 nil nil nil nil",
            "arrived 3 0.5 80 -0.5",
        ]
    );
}

/// A world the tests lend to a mod (`mod_live`): one chest at the origin, one item lying by
/// it, and every place ground beneath air.
#[derive(Default)]
struct FakeWorld {
    chest: Vec<Option<ItemStack>>,
    item: Option<ItemStack>,
    harvested: Vec<glam::IVec3>,
    powered: Vec<(glam::IVec3, bool)>,
    orders: Vec<WorldOrder>,
}

impl crate::modding::mod_live::LiveWorld for FakeWorld {
    fn block(&self, at: glam::IVec3) -> Option<(u8, u8)> {
        Some(match at.to_array() {
            [0, 0, 0] => (54, 0),
            [_, y, _] if y < 0 => (1, 0),
            _ if self.orders.iter().any(
                |o| matches!(o, WorldOrder::SetBlock { at: a, .. } if *a == at.to_array()),
            ) =>
            {
                (4, 0)
            }
            _ => (0, 0),
        })
    }
    fn container(&mut self, at: glam::IVec3) -> Option<crate::modding::mod_live::Container> {
        (at == glam::IVec3::ZERO).then(|| crate::modding::mod_live::Container {
            kind: "chest",
            slots: self.chest.clone(),
        })
    }
    fn set_slot(&mut self, at: glam::IVec3, slot: usize, stack: Option<ItemStack>) -> bool {
        let fits = at == glam::IVec3::ZERO && slot < self.chest.len();
        if fits {
            self.chest[slot] = stack;
        }
        fits
    }
    fn powered(&mut self, at: glam::IVec3) -> Option<(bool, bool)> {
        Some((at.x == 1, false))
    }
    fn set_power(&mut self, at: glam::IVec3, on: bool) -> bool {
        self.powered.push((at, on));
        true
    }
    fn harvest(&mut self, at: glam::IVec3, _effects: bool) -> Option<Vec<ItemStack>> {
        (at.y < 0).then(|| {
            self.harvested.push(at);
            vec![ItemStack {
                id: 4,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            }]
        })
    }
    fn loose_items(
        &mut self,
        _min: glam::DVec3,
        _max: glam::DVec3,
    ) -> Vec<crate::modding::mod_live::LooseItem> {
        self.item
            .map(|stack| crate::modding::mod_live::LooseItem {
                id: 77,
                position: [0.5, 1.2, 0.5],
                motion: [0., -0.04, 0.],
                stack,
                delay: 0,
                age: 30,
                arrow: false,
            })
            .into_iter()
            .collect()
    }
    fn take(&mut self, entity: i32) -> Option<ItemStack> {
        (entity == 77).then(|| self.item.take()).flatten()
    }
    fn order(&mut self, order: WorldOrder) {
        self.orders.push(order);
    }
}

#[test]
fn a_lent_world_answers_a_script_at_once() {
    let (vm, state, view) = running(
        r#"
        oxide.events.on("tick", function()
            local chest = oxide.world.container(0, 0, 0)
            print(chest and chest.kind, chest and chest.size, chest and chest.slots[1] and chest.slots[1].count)
            print(oxide.world.set_slot(0, 0, 0, 2, { 4, 9 }), oxide.world.set_slot(0, 0, 0, 30, 4), oxide.world.set_slot(5, 0, 0, 0, 4))
            if not chest then return end
            print(oxide.world.container(0, 0, 0).slots[2].count, oxide.world.container(5, 0, 0))
            print(oxide.world.powered(1, 0, 0))
            print(oxide.world.set_power(3, 4, 5, true))
            local drops = oxide.world.harvest(2, -1, 2)
            print(#drops, drops[1].id, oxide.world.harvest(2, 5, 2))
            local items = oxide.world.items(-2, -2, -2, 2, 2, 2)
            print(#items, items[1].id, items[1].item.id, items[1].age, items[1].y)
            print(oxide.world.take(77).count, oxide.world.take(77), #oxide.world.items(-2, -2, -2, 2, 2, 2))
            print(oxide.world.block(9, 9, 9), oxide.world.set_block(9, 9, 9, 4), oxide.world.block(9, 9, 9))
        end)
        "#,
    );
    {
        let mut view = view.borrow_mut();
        (view.in_world, view.singleplayer) = (true, true);
    }
    let mut world = FakeWorld {
        chest: vec![None; 27],
        item: Some(ItemStack {
            id: 264,
            count: 3,
            damage: 0,
            enchants: Default::default(),
        }),
        ..FakeWorld::default()
    };
    world.chest[1] = Some(ItemStack {
        id: 1,
        count: 5,
        damage: 0,
        enchants: Default::default(),
    });
    let mut errors = Vec::new();
    {
        let _lent = crate::modding::mod_live::lend(&mut world);
        vm.emit(&Event::Tick, &mut budget(), &mut errors);
    }
    assert_eq!(errors, []);
    assert_eq!(
        log_of(&state),
        [
            "chest 27 5",
            "true false false",
            "9 nil",
            "true false",
            "true",
            "1 4 nil",
            "1 77 264 30 1.2",
            "3 nil 0",
            "0 true 4 0",
        ]
    );
    assert_eq!(
        world.chest[2],
        Some(ItemStack {
            id: 4,
            count: 9,
            damage: 0,
            enchants: Default::default(),
        })
    );
    assert_eq!(world.powered, [(glam::IVec3::new(3, 4, 5), true)]);
    assert_eq!(world.harvested, [glam::IVec3::new(2, -1, 2)]);
    // What it asked was done, not queued.
    assert!(state.borrow().commands.is_empty());

    // Outside the game's turn nothing is at hand.
    state.borrow_mut().log.clear();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(log_of(&state), ["nil nil nil", "false false false"]);
}
