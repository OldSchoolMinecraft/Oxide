use super::*;
use crate::{chunk::Chunk, targeting};
use std::time::Instant;

#[test]
fn rejected_break_retries_after_cooldown() {
    let (mut terrain, mut hit) = fixture();
    hit.state = (crate::block::TORCH, 0);
    terrain.set_remote_block(hit.pos, hit.state.0, hit.state.1);
    let input = InteractionInput {
        attack: true,
        on_ground: true,
        target: Some(Target::Block(hit)),
        ..Default::default()
    };
    let mut controller = Controller::default();
    let start = vec![Command::Dig { status: 0, hit }];
    assert_eq!(controller.advance(0.05, input, &terrain), start);
    controller.break_predicted(hit);
    // The server restored the original block before the next input tick. Minecraft.runTick
    // clicks again for a held button 5 ticks after the last click.
    assert!(controller.advance(0.2, input, &terrain).is_empty());
    assert_eq!(controller.advance(0.05, input, &terrain), start);
}

/// PlayerControllerMP.clickBlock breaks a block that gives way at once on the click itself,
/// whatever blockHitDelay says: tall grass goes as fast as the button is pressed.
#[test]
fn every_click_breaks_tall_grass() {
    let (mut terrain, hit) = fixture();
    let mut controller = Controller::default();
    for x in 0..6 {
        let mut hit = hit;
        hit.pos.x += x;
        hit.state = (crate::block::TALL_GRASS, 1);
        terrain.set_remote_block(hit.pos, hit.state.0, hit.state.1);
        let input = InteractionInput {
            attack: true,
            on_ground: true,
            target: Some(Target::Block(hit)),
            ..Default::default()
        };
        // Two clicks a tick apart, the button let go between them.
        controller.press_attack();
        assert_eq!(
            controller.advance(0.001, input, &terrain),
            vec![Command::Dig { status: 0, hit }],
            "click {x}"
        );
        controller.break_predicted(hit);
        let released = InteractionInput {
            attack: false,
            ..input
        };
        assert!(controller.advance(0.03, released, &terrain).is_empty());
    }
}

#[test]
fn short_tap_hits_immediately() {
    let (terrain, hit) = fixture();
    let input = InteractionInput {
        attack: true,
        on_ground: true,
        target: Some(Target::Block(hit)),
        ..Default::default()
    };
    let mut controller = Controller::default();
    controller.press_attack();
    assert_eq!(
        controller.advance(0.001, input, &terrain),
        vec![Command::Dig { status: 0, hit }, Command::Hit(hit)]
    );
    controller.press_attack();
    assert!(
        controller.advance(0.001, input, &terrain).is_empty(),
        "another press while mining must not accelerate held progress"
    );
    assert_eq!(
        controller.advance(
            0.001,
            InteractionInput {
                attack: false,
                ..input
            },
            &terrain
        ),
        vec![Command::Dig { status: 1, hit }]
    );
}

#[test]
fn mining_sound_order_matches_java() {
    use crate::sound_rules::{self, BlockEvent};
    let oracle: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-block-audio.json")).unwrap();
    for case in oracle["mining"].as_array().unwrap() {
        let (mut terrain, mut hit) = fixture();
        let id = case["id"].as_u64().unwrap() as u8;
        let tool = case["tool"].as_u64().unwrap() as u16;
        hit.state = (id, 0);
        terrain.set_remote_block(hit.pos, id, 0);
        let input = InteractionInput {
            attack: true,
            on_ground: true,
            target: Some(Target::Block(hit)),
            held: (tool != 0).then_some(ItemStack {
                id: tool,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            }),
            ..Default::default()
        };
        let mut controller = Controller::default();
        let mut events = Vec::new();
        for tick in 0..200 {
            let mut broken = false;
            for command in controller.advance(0.05, input, &terrain) {
                let event = match command {
                    Command::Hit(_) => Some(BlockEvent::Hit),
                    Command::Dig { status, .. } => {
                        events.push(serde_json::json!({"tick": tick, "dig": status}));
                        if status == 2
                            || status == 0 && registry::strength(tool, id, false, true) >= 1.
                        {
                            broken = true;
                            Some(BlockEvent::Break)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(sound) =
                    event.and_then(|e| sound_rules::block(id, e, hit.pos.as_dvec3()))
                {
                    events.push(serde_json::json!({"tick": tick, "sound": sound.name,
                        "volume": f64::from(sound.volume), "pitch": f64::from(sound.pitch)}));
                }
            }
            if broken {
                break;
            }
        }
        let expected = case["events"].as_array().unwrap();
        assert_eq!(
            events.len(),
            expected.len(),
            "block {id}, tool {tool}: {events:?}"
        );
        for (actual, expected) in events.iter().zip(expected) {
            for key in ["tick", "dig", "sound"] {
                assert_eq!(actual[key], expected[key], "block {id}, tool {tool}");
            }
            for key in ["volume", "pitch"] {
                if let Some(expected) = expected[key].as_f64() {
                    assert!((actual[key].as_f64().unwrap() - expected).abs() < 1e-6);
                }
            }
        }
    }
}

#[test]
fn right_click_repeats_every_five_ticks() {
    let (terrain, hit) = fixture();
    let input = InteractionInput {
        use_item: true,
        on_ground: true,
        target: Some(Target::Block(hit)),
        ..Default::default()
    };
    let released = InteractionInput {
        use_item: false,
        ..input
    };
    let mut controller = Controller::default();
    controller.press_use();
    assert_eq!(
        controller.advance(0.001, input, &terrain),
        vec![Command::Use(Some(hit))]
    );
    // A tap released before the next tick still counted; a second press two ticks later clicks too.
    controller.advance(0.1, released, &terrain);
    controller.press_use();
    assert_eq!(
        controller.advance(0.001, input, &terrain),
        vec![Command::Use(Some(hit))]
    );
    let held: Vec<_> = (0..10)
        .map(|_| controller.advance(0.05, input, &terrain).len())
        .collect();
    assert_eq!(held, [0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    // The post-break mining cooldown never delays right-click.
    let mut controller = Controller::default();
    let (mut tnt, _) = fixture();
    tnt.set_remote_block(hit.pos, crate::block::TNT, 0);
    let tnt_hit = BlockHit {
        state: (crate::block::TNT, 0),
        ..hit
    };
    let attack = InteractionInput {
        attack: true,
        use_item: false,
        target: Some(Target::Block(tnt_hit)),
        ..input
    };
    let dig = Command::Dig {
        status: 0,
        hit: tnt_hit,
    };
    assert_eq!(controller.advance(0.05, attack, &tnt), vec![dig]);
    let pressed = InteractionInput {
        attack: false,
        use_item: true,
        ..attack
    };
    controller.press_use();
    assert_eq!(
        controller.advance(0.001, pressed, &tnt),
        vec![Command::Use(Some(tnt_hit))]
    );
}

/// A pet under the empty hand takes the right click: it is patted on the press and, held,
/// as often as a held click repeats, and the block behind it is not clicked. With the pet
/// gone from under the hand the click is the block's again.
#[test]
fn a_right_click_pats_the_pet_under_the_hand() {
    let (terrain, hit) = fixture();
    let input = InteractionInput {
        use_item: true,
        on_ground: true,
        target: Some(Target::Block(hit)),
        pat: true,
        ..Default::default()
    };
    let mut controller = Controller::default();
    controller.press_use();
    assert_eq!(
        controller.advance(0.001, input, &terrain),
        vec![Command::Pat]
    );
    let held: Vec<_> = (0..10)
        .flat_map(|tick| {
            let commands = controller.advance(0.05, input, &terrain);
            commands.into_iter().map(move |command| (tick, command))
        })
        .collect();
    assert_eq!(held, [(4, Command::Pat), (9, Command::Pat)]);
    let block = InteractionInput {
        pat: false,
        ..input
    };
    let after: Vec<_> = (0..5)
        .flat_map(|_| controller.advance(0.05, block, &terrain))
        .collect();
    assert_eq!(after, [Command::Use(Some(hit))]);
    // A pet is patted with the right button alone: the left one mines through it as before.
    let mut controller = Controller::default();
    let mining = InteractionInput {
        attack: true,
        use_item: false,
        ..input
    };
    controller.press_attack();
    assert_eq!(
        controller.advance(0.05, mining, &terrain)[0],
        Command::Dig { status: 0, hit }
    );
}

#[test]
fn clicked_block_keeps_break_progress() {
    use crate::block::{BUTTON, LEVER, REDSTONE_ORE, REDSTONE_ORE_LIT, TRAPDOOR, WOOD_DOOR};
    // onBlockClicked changes these blocks when the server handles the start packet.
    let mut cases = Vec::new();
    cases.extend((1..=6).map(|m| ((LEVER, m), (LEVER, m | 8))));
    cases.extend((1..=4).map(|m| ((BUTTON, m), (BUTTON, m | 8))));
    cases.extend((0..4).map(|m| ((TRAPDOOR, m), (TRAPDOOR, m | 4))));
    cases.extend((0..4).map(|m| ((WOOD_DOOR, m), (WOOD_DOOR, m | 4))));
    cases.extend((8..12).map(|m| ((WOOD_DOOR, m), (WOOD_DOOR, m | 4))));
    cases.push(((REDSTONE_ORE, 0), (REDSTONE_ORE_LIT, 0)));
    for (before, clicked) in cases {
        let (mut terrain, mut hit) = fixture();
        let set = |terrain: &mut Terrain, hit: &mut BlockHit, state: (u8, u8)| {
            hit.state = state;
            hit.bounds = targeting::selection(hit.pos, state.0, state.1).unwrap();
            terrain.set_remote_block(hit.pos, state.0, state.1);
        };
        set(&mut terrain, &mut hit, before);
        let mut controller = Controller::default();
        let mut input = InteractionInput {
            attack: true,
            on_ground: true,
            target: Some(Target::Block(hit)),
            ..Default::default()
        };
        assert_eq!(
            controller.advance(0.05, input, &terrain),
            vec![Command::Dig { status: 0, hit }, Command::Hit(hit)]
        );
        let mut progress = registry::strength(0, hit.state.0, false, true);
        let mut finished = false;
        for tick in 0..400 {
            // The click's update arrives; later the block changes back, as a button pops out.
            if tick == 0 || tick == 5 {
                set(
                    &mut terrain,
                    &mut hit,
                    if tick == 0 { clicked } else { before },
                );
                input.target = Some(Target::Block(hit));
            }
            progress += registry::strength(0, hit.state.0, false, true);
            let commands = controller.advance(0.05, input, &terrain);
            assert!(
                !commands
                    .iter()
                    .any(|c| matches!(c, Command::Dig { status: 0 | 1, .. })),
                "{before:?} restarted at tick {tick}: {commands:?}"
            );
            if commands.contains(&Command::Dig { status: 2, hit }) {
                assert!(progress >= 1.);
                finished = true;
                break;
            }
            assert!(progress < 1.);
        }
        assert!(finished, "{before:?}");
    }
}

#[test]
fn held_melee_repeats_every_five_ticks() {
    let (terrain, _) = fixture();
    let mut controller = Controller::default();
    let input = InteractionInput {
        attack: true,
        target: Some(Target::Entity(42)),
        ..Default::default()
    };
    let mut attacks = Vec::new();
    for tick in 0..16 {
        if controller
            .advance(0.05, input, &terrain)
            .contains(&Command::Entity {
                id: 42,
                attack: true,
            })
        {
            attacks.push(tick);
        }
    }
    assert_eq!(attacks, [0, 5, 10, 15]);
}
#[test]
fn singleplayer_mining_continues_across_blocks() {
    let (mut terrain, stone) = fixture();
    let flower = BlockHit {
        pos: IVec3::new(2, 1, 1),
        state: (crate::block::DANDELION, 0),
        ..stone
    };
    terrain.set_remote_block(flower.pos, flower.state.0, 0);
    let mut controller = Controller {
        local: true,
        ..Default::default()
    };
    let mut input = InteractionInput {
        attack: true,
        on_ground: true,
        target: Some(Target::Block(stone)),
        ..Default::default()
    };
    // The press clicks; sendBlockRemoving only takes note of the block.
    controller.press_attack();
    assert_eq!(
        controller.advance(0.05, input, &terrain),
        vec![Command::Dig {
            status: 0,
            hit: stone
        }]
    );
    assert_eq!(
        controller.advance(0.05, input, &terrain),
        vec![Command::Hit(stone)]
    );
    // Held onto a flower: no click, the damage starts over, then it breaks.
    input.target = Some(Target::Block(flower));
    let moved = controller.advance(0.05, input, &terrain);
    assert!(moved.is_empty());
    let broke = controller.advance(0.05, input, &terrain);
    assert!(broke.contains(&Command::Dig {
        status: 2,
        hit: flower
    }));
    // Then five ticks' wait before the next damage.
    terrain.set_remote_block(flower.pos, flower.state.0, 0);
    for _ in 0..5 {
        assert!(controller.advance(0.05, input, &terrain).is_empty());
    }
}

fn fixture() -> (Terrain, BlockHit) {
    let mut t = Terrain::empty();
    t.chunks.insert((0, 0), Chunk::new());
    t.set_remote_block(IVec3::new(1, 1, 1), 1, 0);
    let Some(Target::Block(h)) = targeting::pick(
        &t,
        None,
        DVec3::new(1.5, 1.5, 3.),
        DVec3::NEG_Z,
        Instant::now(),
    ) else {
        panic!()
    };
    (t, h)
}
#[test]
fn water_penalty_uses_eye_height() {
    let mut t = Terrain::empty();
    t.chunks.insert((0, 0), Chunk::new());
    t.set_remote_block(IVec3::new(1, 1, 1), 9, 0);
    assert!(eyes_in_water(&t, DVec3::new(1.5, 1.95, 1.5)));
    assert!(!eyes_in_water(&t, DVec3::new(1.5, 2., 1.5)));
    t.set_remote_block(IVec3::new(1, 1, 1), 8, 7);
    assert!(eyes_in_water(&t, DVec3::new(1.5, 1.2, 1.5)));
    assert!(!eyes_in_water(&t, DVec3::new(1.5, 1.3, 1.5)));
}
#[test]
fn mining_lifecycle_waits_for_server() {
    let (t, h) = fixture();
    let mut c = Controller::default();
    let i = InteractionInput {
        attack: true,
        target: Some(Target::Block(h)),
        held: Some(ItemStack {
            id: 278,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        }),
        on_ground: true,
        ..Default::default()
    };
    assert!(matches!(
        c.advance(0.05, i, &t)[0],
        Command::Dig { status: 0, .. }
    ));
    for _ in 0..4 {
        c.advance(0.05, i, &t);
    }
    assert!(c.cracks().is_some());
    let stopped = c.advance(0., InteractionInput { attack: false, ..i }, &t);
    assert!(matches!(stopped[0], Command::Dig { status: 1, .. }));
    assert!(c.cracks().is_none());
    let mut done = 0;
    for _ in 0..30 {
        done += c
            .advance(0.05, i, &t)
            .iter()
            .filter(|c| matches!(c, Command::Dig { status: 2, .. }))
            .count();
    }
    assert_eq!(done, 1);
    assert_eq!(t.block(h.pos), 1);
}

#[test]
fn crack_stage_sends_no_dig_packets() {
    let (terrain, hit) = fixture();
    let mut controller = Controller {
        mining: Some(Mining {
            hit,
            progress: 0.21,
            previous_progress: 0.19,
            ticks: 2,
        }),
        ..Default::default()
    };
    let input = InteractionInput {
        attack: true,
        target: Some(Target::Block(hit)),
        on_ground: true,
        ..Default::default()
    };
    assert_eq!(controller.cracks().unwrap().1, 1);
    assert!(controller.advance(0.0125, input, &terrain).is_empty());
    assert_eq!(controller.cracks().unwrap().1, 1);
    assert!(controller.advance(0.025, input, &terrain).is_empty());
    assert_eq!(controller.cracks().unwrap().1, 2);
}
#[test]
fn mining_time_ignores_frame_rate() {
    let (t, h) = fixture();
    for rate in [20, 60, 144] {
        let mut c = Controller::default();
        let i = InteractionInput {
            attack: true,
            target: Some(Target::Block(h)),
            held: Some(ItemStack {
                id: 278,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            }),
            on_ground: true,
            ..Default::default()
        };
        let mut done = 0;
        for _ in 0..rate {
            done += c
                .advance(1. / rate as f64, i, &t)
                .iter()
                .filter(|c| matches!(c, Command::Dig { status: 2, .. }))
                .count();
        }
        assert_eq!(done, 1);
    }
}

#[test]
fn alpha_streams_dig_packets() {
    let (t, h) = fixture();
    let mut c = Controller {
        alpha: true,
        ..Default::default()
    };
    let i = InteractionInput {
        attack: true,
        target: Some(Target::Block(h)),
        on_ground: true,
        ..Default::default()
    };
    c.press_attack();
    assert_eq!(
        c.advance(0.05, i, &t),
        [Command::Dig { status: 0, hit: h }, Command::Mining(h)]
    );
    assert_eq!(
        c.advance(0.05, i, &t),
        [Command::Mining(h), Command::Hit(h)]
    );
    let released = InteractionInput { attack: false, ..i };
    assert_eq!(c.advance(0.05, released, &t), [Command::Release]);
    assert!(c.advance(0.05, released, &t).is_empty());
}

/// Release 1.6.4's PlayerControllerMP in Creative, tick by tick: the click breaks, held it
/// breaks again 5 ticks on and every 6 after, and nothing cracks.
#[test]
fn creative_breaks_and_places_at_releases_pace() {
    let (t, h) = fixture();
    let mut c = Controller {
        local: true,
        creative: true,
        ..Default::default()
    };
    let mining = InteractionInput {
        attack: true,
        target: Some(Target::Block(h)),
        on_ground: true,
        ..Default::default()
    };
    c.press_attack();
    let mut breaks = Vec::new();
    for tick in 0..24 {
        let commands = c.advance(0.05, mining, &t);
        assert!(c.cracks().is_none(), "tick {tick}");
        if !commands.is_empty() {
            assert_eq!(
                commands,
                [Command::Dig { status: 0, hit: h }],
                "tick {tick}"
            );
            breaks.push(tick);
        }
    }
    assert_eq!(breaks, [0, 5, 11, 17, 23]);
    // Letting go and clicking again breaks at once, whatever was left of the delay.
    let idle = InteractionInput {
        attack: false,
        ..mining
    };
    assert!(c.advance(0.05, idle, &t).is_empty());
    c.press_attack();
    assert_eq!(
        c.advance(0.05, mining, &t),
        [Command::Dig { status: 0, hit: h }]
    );
    // Use held places every 4 ticks in Creative, and every 5 as Beta does outside it.
    let pace = |creative| {
        let mut c = Controller {
            local: true,
            creative,
            ..Default::default()
        };
        let placing = InteractionInput {
            use_item: true,
            target: Some(Target::Block(h)),
            on_ground: true,
            ..Default::default()
        };
        c.press_use();
        let mut uses = Vec::new();
        for tick in 0..13 {
            if c.advance(0.05, placing, &t) == [Command::Use(Some(h))] {
                uses.push(tick);
            }
        }
        uses
    };
    assert_eq!(pace(true), [0, 4, 8, 12]);
    assert_eq!(pace(false), [0, 5, 10]);
}

/// The break's sound and debris are due whenever the block goes: in Creative at every click,
/// stone as much as grass.
#[test]
fn creative_clicks_break_every_block() {
    let (stone, grass) = (0.03, 1.5);
    // Survival: the click breaks only what gives way at once; the mining's end breaks the rest.
    assert!(!breaks_now(false, 0, 0, stone, false));
    assert!(breaks_now(false, 0, 0, grass, false));
    assert!(breaks_now(false, 2, 0, stone, false));
    assert!(!breaks_now(false, 1, 0, stone, false));
    // Creative: any block at the click, bare-handed or with a tool.
    assert!(breaks_now(true, 0, 0, stone, false));
    assert!(breaks_now(true, 0, 0, grass, false));
    assert!(breaks_now(true, 0, 278, stone, false));
    // Not with a sword in the hand, of any of the five.
    for sword in [267, 268, 272, 276, 283] {
        assert!(!breaks_now(true, 0, sword, grass, false), "sword {sword}");
    }
    // Not when the click put out fire, and there is no mining to end.
    assert!(!breaks_now(true, 0, 0, stone, true));
    assert!(!breaks_now(true, 2, 0, stone, false));
    // Fire on the face changes nothing in Survival: World.onBlockHit puts it out and the
    // block is clicked all the same.
    assert!(breaks_now(false, 0, 0, grass, true));
}

#[test]
fn alpha_tool_strength() {
    use crate::block::{FARMLAND, STONE};
    let dig = |alpha, tool, block| strength(alpha, tool, block, false, true, 0.);
    assert_eq!(dig(true, 285, STONE), dig(false, 270, STONE));
    assert!(dig(false, 285, STONE) > dig(true, 285, STONE));
    assert_eq!(dig(true, 256, FARMLAND), dig(false, 0, FARMLAND));
    assert_eq!(dig(false, 278, STONE), dig(true, 278, STONE));
}
