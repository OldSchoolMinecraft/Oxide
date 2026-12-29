#[test]
fn crafting_results_survive_updates() {
    for kind in [1, 4] {
        for shift in [false, true] {
            let mut inv = Inventory::default();
            if kind == 4 {
                inv.open_player();
            } else {
                inv.open(7, 1, "Craft".into(), 9);
            }
            let id = inv.window.as_ref().unwrap().id;
            let custom = Some(ItemStack {
                id: 264,
                count: 3,
                damage: 0,
            });
            let mut slots = vec![None; inv.window.as_ref().unwrap().slots.len()];
            slots[0] = custom;
            slots[1] = Some(ItemStack {
                id: 17,
                count: 2,
                damage: 0,
            });
            inv.set_items(id, &slots);
            assert_eq!(inv.window.as_ref().unwrap().slots[0], custom);
            let packet = inv.click(0, 1, shift).unwrap();
            assert_eq!(&packet[8..], &[1, 8, 3, 0, 0]); // clicked diamond stack, not vanilla planks
            inv.transaction(id, 1, false);
            assert_eq!(inv.window.as_ref().unwrap().slots, slots);
            assert_eq!(inv.cursor, None);
            inv.click(0, 0, shift).unwrap();
            let correction = Some(ItemStack {
                id: 266,
                count: 2,
                damage: 0,
            });
            inv.set_slot(id, 0, correction);
            inv.transaction(id, 2, false);
            assert_eq!(inv.window.as_ref().unwrap().slots[0], correction);
        }
    }
}

#[test]
fn empty_and_closed_results_preserved() {
    let mut inv = Inventory::default();
    inv.set_slot(
        0,
        1,
        Some(ItemStack {
            id: 17,
            count: 2,
            damage: 0,
        }),
    );
    let custom = Some(ItemStack {
        id: 264,
        count: 3,
        damage: 0,
    });
    inv.set_slot(0, 0, custom);
    inv.open_player();
    assert_eq!(inv.window.as_ref().unwrap().slots[0], custom);
    inv.set_slot(0, 0, None);
    inv.click(9, 0, false).unwrap();
    assert_eq!(inv.window.as_ref().unwrap().slots[0], None);
    inv.set_slot(
        0,
        36,
        Some(ItemStack {
            id: 1,
            count: 8,
            damage: 0,
        }),
    );
    assert_eq!(inv.window.as_ref().unwrap().slots[0], None);
    // A genuine ingredient edit invalidates that result and predicts vanilla.
    inv.set_slot(
        0,
        1,
        Some(ItemStack {
            id: 17,
            count: 1,
            damage: 0,
        }),
    );
    assert_eq!(inv.window.as_ref().unwrap().slots[0].unwrap().id, 5);
}

#[test]
fn bulk_sync_reaches_shared_slots() {
    let mut inv = Inventory::default();
    inv.open(7, 0, "Chest".into(), 27);
    let mut slots = vec![None; 45];
    slots[36] = Some(ItemStack {
        id: 264,
        count: 3,
        damage: 0,
    });
    inv.set_items(0, &slots);
    assert_eq!(inv.window.as_ref().unwrap().slots[54], slots[36]);
    inv.set_slot(255, 0, slots[36]);
    assert_eq!(inv.cursor, slots[36]);
}
#[test]
fn odd_chests_keep_whole_rows() {
    // Essentials' disposal sign opens a 40-slot InventoryPlayer as a chest.
    let mut inv = Inventory::default();
    inv.open(7, 0, "Inventory".into(), 40);
    let w = inv.window.as_ref().unwrap();
    assert_eq!((w.top_slots, w.slots.len()), (36, 72));
    let mut stacks = vec![None; 72];
    stacks[36 + 27] = Some(ItemStack {
        id: 264,
        count: 3,
        damage: 0,
    });
    inv.set_items(7, &stacks);
    assert_eq!(inv.hotbar()[0], stacks[63]);
}
#[test]
fn double_click_gathers_stacks() {
    use std::time::{Duration, Instant};
    let mut inv = Inventory::default();
    inv.open_player();
    let now = Instant::now();
    for (slot, count) in [(9, 8), (10, 10), (11, 60)] {
        inv.set_slot(
            0,
            slot,
            Some(ItemStack {
                id: 1,
                count,
                damage: 0,
            }),
        );
    }
    inv.pointer_down_at(9, 0, false, now);
    inv.next_click().unwrap();
    inv.pointer_down_at(9, 0, false, now + Duration::from_millis(100));
    assert_eq!(inv.cursor.unwrap().count, 64);
    assert!(inv.slots[9].is_none());
    assert!(inv.slots[10].is_none());
    assert_eq!(inv.slots[11].unwrap().count, 14);
    while inv.next_click().is_some() {}
    inv.transaction(0, 1, false);
    assert!(inv.cursor.is_none());
    for (slot, count) in [(9, 8), (10, 10), (11, 60)] {
        assert_eq!(inv.slots[slot].unwrap().count, count);
    }
}
#[test]
fn double_click_respects_metadata_and_timing() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    for (first, delay, expected) in [(8, 100, 11), (64, 100, 64), (8, 300, 0)] {
        let mut inv = Inventory::default();
        inv.open_player();
        inv.set_slot(
            0,
            9,
            Some(ItemStack {
                id: 35,
                count: first,
                damage: 14,
            }),
        );
        inv.set_slot(
            0,
            10,
            Some(ItemStack {
                id: 35,
                count: 20,
                damage: 3,
            }),
        );
        inv.set_slot(
            0,
            11,
            Some(ItemStack {
                id: 35,
                count: 3,
                damage: 14,
            }),
        );
        inv.pointer_down_at(9, 0, false, now);
        inv.next_click().unwrap();
        inv.pointer_down_at(9, 0, false, now + Duration::from_millis(delay));
        while inv.next_click().is_some() {}
        assert_eq!(inv.cursor.map_or(0, |s| s.count), expected);
        assert_eq!(inv.slots[10].unwrap().count, 20);
        if first == 64 {
            assert_eq!(inv.slots[11].unwrap().count, 3);
        }
    }
}
fn java_stack(value: &serde_json::Value) -> Option<ItemStack> {
    value.as_array().map(|v| ItemStack {
        id: v[0].as_u64().unwrap() as u16,
        count: v[1].as_u64().unwrap() as u8,
        damage: v[2].as_u64().unwrap() as u16,
    })
}
#[test]
fn predicted_clicks_match_java() {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-inventory.json")).unwrap();
    for scene in data["cases"].as_array().unwrap() {
        let mut inv = Inventory::default();
        let kind = scene["kind"].as_u64().unwrap() as u8;
        if kind == 4 {
            inv.open_player();
        } else {
            inv.open(7, kind, "Reference".into(), if kind == 3 { 9 } else { 27 });
        }
        let id = inv.window.as_ref().unwrap().id;
        for i in 0..2 {
            inv.set_slot(
                id,
                scene["indices"][i].as_i64().unwrap() as i16,
                java_stack(&scene["initial"][i]),
            );
        }
        if scene["fill_player"].as_bool().unwrap() {
            for i in 27..63 {
                inv.set_slot(
                    id,
                    i,
                    Some(ItemStack {
                        id: 1,
                        count: 64,
                        damage: 0,
                    }),
                );
            }
        }
        inv.cursor = java_stack(&scene["cursor"]);
        for state in scene["states"].as_array().unwrap() {
            let click = &state["click"];
            let packet = inv.click(
                click[0].as_i64().unwrap() as i16,
                click[1].as_u64().unwrap() as u8,
                click[2].as_u64().unwrap() != 0,
            );
            assert_eq!(
                inv.cursor,
                java_stack(&state["cursor"]),
                "{} cursor",
                scene["name"]
            );
            for (i, slot) in inv.window.as_ref().unwrap().slots.iter().enumerate() {
                assert_eq!(
                    *slot,
                    java_stack(&state["slots"][i]),
                    "{} slot {i}",
                    scene["name"]
                );
            }
            if let Some(packet) = packet {
                let item_id = i16::from_be_bytes([packet[8], packet[9]]);
                let result = (item_id >= 0).then(|| ItemStack {
                    id: item_id as u16,
                    count: packet[10],
                    damage: u16::from_be_bytes([packet[11], packet[12]]),
                });
                assert_eq!(
                    result,
                    java_stack(&state["result"]),
                    "{} wire result",
                    scene["name"]
                );
            } else {
                assert!(state["result"].is_null());
            }
        }
    }
}
#[test]
fn pipelined_rejection_restores_dependents() {
    let mut inv = Inventory::default();
    inv.open_player();
    inv.cursor = Some(ItemStack {
        id: 1,
        count: 8,
        damage: 0,
    });
    for slot in 9..12 {
        inv.click(slot, 1, false).unwrap();
    }
    assert_eq!(inv.cursor.unwrap().count, 5);
    inv.transaction(0, 1, true);
    inv.transaction(0, 2, false);
    assert_eq!(inv.slots[9].unwrap().count, 1);
    assert!(inv.slots[10].is_none());
    assert!(inv.slots[11].is_none());
    assert_eq!(inv.cursor.unwrap().count, 7);
    inv.click(12, 1, false).unwrap();
    let authoritative = inv.slots[12]; // even an equal-value server correction wins
    inv.set_slot(0, 12, authoritative);
    inv.set_slot(255, -1, None);
    inv.transaction(0, 4, false);
    assert_eq!(inv.slots[12], authoritative);
    assert!(inv.cursor.is_none());
}
#[test]
fn furnace_slots_match_java() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../data/vanilla-lava-furnace.json"
    ))
    .unwrap();
    for sample in data["accepts"].as_array().unwrap() {
        let slot = sample[0].as_u64().unwrap() as usize;
        let id = sample[1].as_u64().unwrap() as u16;
        assert_eq!(
            slot_accepts(
                2,
                slot,
                Some(ItemStack {
                    id,
                    count: 1,
                    damage: 0
                })
            ),
            sample[2].as_bool().unwrap()
        );
    }
    for sample in data["shifts"].as_array().unwrap() {
        let slot = sample["slot"].as_i64().unwrap() as i16;
        let mut inv = Inventory::default();
        inv.open(12, 2, "Furnace".into(), 3);
        inv.set_slot(
            12,
            slot,
            Some(ItemStack {
                id: 264,
                count: 5,
                damage: 0,
            }),
        );
        assert!(inv.click(slot, 0, true).is_some());
        let action = inv.window.as_ref().unwrap().pending.unwrap();
        inv.transaction(12, action, true);
        for (i, stack) in inv.window.as_ref().unwrap().slots.iter().enumerate() {
            assert_eq!(
                u64::from(stack.map_or(0, |s| s.count)),
                sample["counts"][i].as_u64().unwrap(),
                "source {slot}, target {i}"
            );
        }
    }
}
#[test]
fn pickup_pop_follows_count_increases() {
    use std::time::{Duration, Instant};
    let mut inv = Inventory::default();
    let now = Instant::now();
    let stack = ItemStack {
        id: 1,
        count: 1,
        damage: 0,
    };
    inv.set_slot_at(0, 36, Some(stack), now);
    assert_eq!(inv.pickup_remaining(0, now), 5.);
    assert!((inv.pickup_remaining(0, now + Duration::from_millis(125)) - 2.5).abs() < 1e-6);
    assert_eq!(
        inv.pickup_remaining(0, now + Duration::from_millis(250)),
        0.
    );
    inv.set_slot_at(0, 36, Some(stack), now);
    assert_eq!(inv.pickup_remaining(0, now), 0.);
    inv.set_slot_at(0, 36, Some(ItemStack { count: 2, ..stack }), now);
    assert_eq!(inv.pickup_remaining(0, now), 5.);
    inv.set_items(0, &[None; 45]);
    assert_eq!(inv.pickup_remaining(0, now), 0.);
}
use super::*;

fn finish_clicks(inv: &mut Inventory, accept: bool) {
    while inv.next_click().is_some() {
        let w = inv.window.as_ref().unwrap();
        inv.transaction(w.id, w.pending.unwrap(), accept);
    }
}
#[test]
fn rapid_clicks_predict_without_acks() {
    let mut inv = Inventory::default();
    inv.slots[36] = Some(ItemStack {
        id: 1,
        count: 9,
        damage: 0,
    });
    inv.open_player();
    inv.pointer_down(36, 1, false);
    assert!(inv.next_click().is_some());
    inv.pointer_down(37, 1, false);
    assert!(inv.next_click().is_some());
    assert_eq!(inv.slots[37].unwrap().count, 1);
    assert_eq!(inv.cursor.unwrap().count, 4);
    inv.transaction(0, 1, true);
    inv.transaction(0, 2, true);
    assert_eq!(inv.slots[36].unwrap().count, 4);
    assert_eq!(inv.slots[37].unwrap().count, 1);
    assert_eq!(inv.cursor.unwrap().count, 4);
}
#[test]
fn right_drag_places_one_per_slot() {
    let mut inv = Inventory::default();
    inv.open_player();
    inv.cursor = Some(ItemStack {
        id: 1,
        count: 11,
        damage: 0,
    });
    inv.pointer_down(9, 0, false);
    inv.pointer_move(10);
    inv.pointer_move(9);
    inv.pointer_move(11);
    inv.pointer_move(0); // Crafting output must not receive items.
    inv.pointer_move(5); // Stone is not a helmet.
    inv.pointer_up(0);
    finish_clicks(&mut inv, true);
    assert_eq!(inv.slots[9].unwrap().count, 11);
    assert!(inv.slots[10].is_none());
    assert!(inv.slots[11].is_none());
    assert!(inv.cursor.is_none());
    inv.cursor = Some(ItemStack {
        id: 1,
        count: 2,
        damage: 0,
    });
    inv.pointer_down(12, 1, false);
    inv.pointer_move(13);
    inv.pointer_move(12);
    inv.pointer_move(14);
    inv.pointer_up(1);
    finish_clicks(&mut inv, true);
    assert_eq!(inv.slots[12].unwrap().count, 1);
    assert_eq!(inv.slots[13].unwrap().count, 1);
    assert!(inv.slots[14].is_none());
    assert!(inv.cursor.is_none());
}
#[test]
fn drag_limits_cancel_placements() {
    let mut inv = Inventory::default();
    inv.open_player();
    inv.cursor = Some(ItemStack {
        id: 1,
        count: 8,
        damage: 0,
    });
    inv.set_slot(
        0,
        9,
        Some(ItemStack {
            id: 1,
            count: 63,
            damage: 0,
        }),
    );
    inv.pointer_down(9, 1, false);
    inv.pointer_move(10);
    inv.pointer_up(1);
    finish_clicks(&mut inv, true);
    assert_eq!(inv.slots[9].unwrap().count, 64);
    assert_eq!(inv.slots[10].unwrap().count, 1);
    assert_eq!(inv.cursor.unwrap().count, 6);
    inv.pointer_down(11, 1, false);
    inv.pointer_move(12);
    inv.pointer_up(1);
    finish_clicks(&mut inv, false);
    assert!(inv.slots[11].is_none());
    assert!(inv.slots[12].is_none());
    assert_eq!(inv.cursor.unwrap().count, 6);
}
#[test]
fn crafting_and_armor_keep_vanilla_slots() {
    let mut inv = Inventory::default();
    inv.slots[36] = Some(ItemStack {
        id: 17,
        count: 2,
        damage: 2,
    });
    inv.open_player();
    inv.click(36, 0, false).unwrap();
    inv.transaction(0, 1, true);
    inv.click(1, 1, false).unwrap();
    inv.transaction(0, 2, true);
    assert_eq!(
        inv.window.as_ref().unwrap().slots[0],
        Some(ItemStack {
            id: 5,
            count: 4,
            damage: 0
        })
    );
    inv.click(36, 0, false).unwrap();
    inv.transaction(0, 3, true);
    inv.click(0, 1, false).unwrap();
    inv.transaction(0, 4, true);
    assert_eq!(
        inv.cursor,
        Some(ItemStack {
            id: 5,
            count: 4,
            damage: 0
        })
    );
    assert_eq!(inv.window.as_ref().unwrap().slots[1], None);
    inv.click(5, 0, false).unwrap();
    inv.transaction(0, 5, true);
    assert_eq!(inv.slots[5], None);
    assert_eq!(inv.cursor.unwrap().count, 4);
    inv.click(37, 0, false).unwrap();
    inv.transaction(0, 6, true);
    inv.set_slot(
        0,
        38,
        Some(ItemStack {
            id: 310,
            count: 1,
            damage: 0,
        }),
    );
    inv.click(38, 0, false).unwrap();
    inv.transaction(0, 7, true);
    inv.click(5, 0, false).unwrap();
    inv.transaction(0, 8, true);
    assert_eq!(inv.slots[5].unwrap().id, 310);
    assert_eq!(inv.cursor, None);
    inv.click(5, 0, false).unwrap();
    inv.transaction(0, 9, false);
    assert_eq!(inv.slots[5].unwrap().id, 310);
    assert_eq!(inv.cursor, None);
}
#[test]
fn accepted_commits_rejected_restores() {
    let mut inv = Inventory::default();
    inv.open(7, 0, "Chest".into(), 27);
    let stone = Some(ItemStack {
        id: 1,
        count: 32,
        damage: 0,
    });
    inv.set_slot(7, 27, stone);
    let packet = inv.click(27, 0, false).unwrap();
    assert_eq!(packet[0], 102);
    // Vanilla predicts immediately; successful acknowledgments do not replay it.
    assert_eq!(inv.cursor, stone);
    assert_eq!(inv.window.as_ref().unwrap().slots[27], None);
    inv.transaction(7, 1, true);
    assert_eq!(inv.cursor, stone);
    assert_eq!(inv.slots[9], None);
    inv.click(0, 1, false).unwrap();
    inv.transaction(7, 2, true);
    assert_eq!(inv.window.as_ref().unwrap().slots[0].unwrap().count, 1);
    assert_eq!(inv.cursor.unwrap().count, 31);
    inv.click(1, 0, false).unwrap();
    let corrected = Some(ItemStack {
        id: 264,
        count: 1,
        damage: 0,
    });
    inv.set_slot(7, 1, corrected);
    inv.set_slot(255, -1, None);
    inv.transaction(7, 3, false);
    assert_eq!(inv.window.as_ref().unwrap().slots[1], corrected);
    assert_eq!(inv.cursor, None);
    assert!(inv.window.as_ref().unwrap().pending.is_none());
}
#[test]
fn shift_click_respects_limits() {
    let mut inv = Inventory::default();
    inv.open(3, 0, "Chest".into(), 27);
    inv.set_slot(
        3,
        27,
        Some(ItemStack {
            id: 1,
            count: 50,
            damage: 0,
        }),
    );
    inv.set_slot(
        3,
        0,
        Some(ItemStack {
            id: 1,
            count: 60,
            damage: 0,
        }),
    );
    inv.click(27, 0, true).unwrap();
    inv.transaction(3, 1, true);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(w.slots[0].unwrap().count, 64);
    assert_eq!(w.slots[1].unwrap().count, 46);
    assert_eq!(w.slots[27], None);
}
#[test]
fn window_selection_and_cursor_separate() {
    let mut inventory = Inventory::default();
    let stack = Some(ItemStack {
        id: 264,
        count: 32,
        damage: 0,
    });
    inventory.set_slot(0, 36, stack);
    inventory.set_slot(1, 36, None);
    inventory.set_slot(255, -1, None);
    inventory.set_slot(0, -1, None);
    assert_eq!(inventory.held(), stack);
    assert!(inventory.select(inventory.scrolled_slot(1)));
    assert_eq!(inventory.selected, 8);
    assert!(inventory.select(inventory.scrolled_slot(-1)));
    assert_eq!(inventory.selected, 0);
    assert!(!inventory.select(9));
    inventory.set_items(0, &[]);
    assert_eq!(inventory.held(), None);
}

#[test]
fn armor_icons_follow_wear() {
    let mut inventory = Inventory::default();
    for (slot, id) in (5..9).zip(310..314) {
        inventory.set_slot(
            0,
            slot,
            Some(ItemStack {
                id,
                count: 1,
                damage: 0,
            }),
        );
    }
    assert_eq!(inventory.armor(), 20);
    for stack in inventory.slots[5..9].iter_mut().flatten() {
        stack.damage = crate::registry::max_damage(stack.id);
    }
    assert_eq!(inventory.armor(), 1);
    inventory.set_items(1, &[]);
    assert_eq!(inventory.armor(), 1);
    inventory.set_items(0, &[]);
    assert_eq!(inventory.armor(), 0);
}

#[test]
fn shift_click_crafting_grid_fills_from_start() {
    // ContainerWorkbench: func_28125_a(stack, 10, 46, false).
    let mut inv = Inventory::default();
    inv.open(5, 1, "Crafting".into(), 10);
    inv.set_slot(
        5,
        1,
        Some(ItemStack {
            id: 4,
            count: 5,
            damage: 0,
        }),
    );
    assert!(inv.click(1, 0, true).is_some());
    let slots = &inv.window.as_ref().unwrap().slots;
    assert_eq!(slots[10].map(|s| s.count), Some(5));
    assert!(slots[11..].iter().all(Option::is_none));
}

#[test]
fn alpha_clicks_and_durability() {
    // Beta 1.1_02 keeps Alpha's rules and sends them without a shift flag.
    let mut inv = Inventory {
        version: crate::protocol::Version::Beta11,
        ..Default::default()
    };
    inv.open_player();
    let log = |damage| {
        Some(ItemStack {
            id: 17,
            count: 1,
            damage,
        })
    };
    inv.set_slot(0, 9, log(0));
    inv.set_slot(0, 10, log(2));
    // No shift-click before Beta 1.2, and stacks match by ID alone.
    assert_eq!(
        inv.click(10, 0, true),
        Some(vec![102, 0, 0, 10, 0, 0, 1, 0, 17, 1, 2])
    );
    assert_eq!(inv.cursor, log(2));
    assert!(inv.click(9, 0, false).is_some());
    assert_eq!(inv.cursor, None);
    assert_eq!(
        inv.window.as_ref().unwrap().slots[9].map(|s| s.count),
        Some(2)
    );
    assert_eq!(
        [
            inv.max_damage(285),
            inv.max_damage(278),
            inv.max_damage(294)
        ],
        [32, 1024, 64]
    );
    inv.version = Default::default();
    assert_eq!(inv.max_damage(278), 1561);
}

fn stack(id: u16, count: u8) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage: 0,
    })
}
/// Sends everything queued, accepting each click; the slots and shift flags sent.
fn sent(inv: &mut Inventory) -> Vec<(i16, bool)> {
    let mut clicks = Vec::new();
    while let Some(packet) = inv.next_click() {
        clicks.push((i16::from_be_bytes([packet[2], packet[3]]), packet[7] != 0));
        let id = inv.window.as_ref().unwrap().id;
        inv.transaction(id, i16::from_be_bytes([packet[5], packet[6]]), true);
    }
    clicks
}

#[test]
fn oversized_stacks_move_whole() {
    // A server's 64 cookies, which stack to 8: Container.func_28125_a puts what is left
    // whole into the first empty slot, and the server accepts the click without sending
    // the slots again, so a prediction that split it stayed wrong until the window closed.
    assert_eq!(crate::registry::max_stack(357), 8);
    let mut inv = Inventory::default();
    inv.open(3, 0, "Chest".into(), 27);
    inv.set_slot(3, 0, stack(357, 64));
    inv.pointer_down(0, 0, true);
    assert_eq!(sent(&mut inv), [(0, true)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(w.slots[62], stack(357, 64));
    assert_eq!(w.slots.iter().flatten().count(), 1);
    assert_eq!(inv.slots[44], stack(357, 64));
    // A stack of its kind with room is topped up to 8 first; the rest is one stack.
    inv.set_slot(3, 1, stack(357, 5));
    inv.set_slot(3, 2, stack(357, 30));
    inv.set_slot(3, 62, None);
    inv.pointer_down(2, 0, true);
    assert_eq!(sent(&mut inv), [(2, true)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(w.slots[2], None);
    assert_eq!(w.slots[62], stack(357, 30));
    inv.set_slot(3, 61, stack(357, 5));
    inv.pointer_down(62, 0, true);
    assert_eq!(sent(&mut inv), [(62, true)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(w.slots[1], stack(357, 8));
    assert_eq!(w.slots[0], stack(357, 27));
    assert_eq!(w.slots[62], None);

    // Container.slotClick: an empty slot takes all of it, up to the slot's 64.
    let mut inv = Inventory::default();
    inv.open_player();
    inv.set_slot(0, 9, stack(357, 64));
    inv.click(9, 0, false).unwrap();
    assert_eq!(inv.cursor, stack(357, 64));
    inv.click(10, 0, false).unwrap();
    assert_eq!((inv.cursor, inv.slots[10]), (None, stack(357, 64)));
    // A different item swaps with it.
    inv.set_slot(0, 11, stack(1, 3));
    inv.click(11, 0, false).unwrap();
    inv.click(10, 0, false).unwrap();
    assert_eq!((inv.cursor, inv.slots[10]), (stack(357, 64), stack(1, 3)));
    inv.click(11, 0, false).unwrap();
    // Cookies put on it: the room under the item's limit is negative, and the server
    // moves the excess the other way.
    inv.set_slot(0, 12, stack(357, 3));
    inv.click(12, 0, false).unwrap();
    inv.click(11, 0, false).unwrap();
    assert_eq!((inv.cursor, inv.slots[11]), (stack(357, 59), stack(357, 8)));
    // And an ordinary stack fills to the item's limit.
    inv.set_slot(0, 13, stack(357, 6));
    inv.click(13, 1, false).unwrap();
    assert_eq!((inv.cursor, inv.slots[13]), (stack(357, 58), stack(357, 7)));
    inv.click(13, 0, false).unwrap();
    assert_eq!((inv.cursor, inv.slots[13]), (stack(357, 57), stack(357, 8)));
}

#[test]
fn shift_click_crafts_all() {
    let mut inv = Inventory::default();
    inv.open(5, 1, "Crafting".into(), 10);
    // Planks over planks are sticks: three crafts, then two planks are left in one slot.
    inv.set_slot(5, 1, stack(5, 5));
    inv.set_slot(5, 4, stack(5, 3));
    assert_eq!(inv.window.as_ref().unwrap().slots[0], stack(280, 4));
    inv.pointer_down(0, 0, true);
    assert_eq!(sent(&mut inv), [(0, true); 3]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(
        (w.slots[0], w.slots[1], w.slots[4]),
        (None, stack(5, 2), None)
    );
    assert_eq!(w.slots[45], stack(280, 12));
    assert_eq!(inv.confirmed_crafts.len(), 3);

    // The recipe that the leftovers make is not crafted: one plank and two pairs over
    // sticks are a pickaxe once, and then a hoe that stays in the result slot.
    let mut inv = Inventory::default();
    inv.open(5, 1, "Crafting".into(), 10);
    for (slot, item) in [
        (1, (5, 1)),
        (2, (5, 2)),
        (3, (5, 2)),
        (5, (280, 3)),
        (8, (280, 3)),
    ] {
        inv.set_slot(5, slot, stack(item.0, item.1));
    }
    assert_eq!(inv.window.as_ref().unwrap().slots[0], stack(270, 1));
    inv.pointer_down(0, 0, true);
    assert_eq!(sent(&mut inv), [(0, true)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(w.slots[45], stack(270, 1));
    assert_eq!(w.slots[0], stack(290, 1));
    assert_eq!((w.slots[2], w.slots[5]), (stack(5, 1), stack(280, 2)));

    // Crafting stops while the whole result still fits: a Beta server throws away the
    // part of a result that does not.
    let mut inv = Inventory::default();
    inv.open(5, 1, "Crafting".into(), 10);
    inv.set_slot(5, 1, stack(5, 9));
    inv.set_slot(5, 4, stack(5, 9));
    for slot in 10..46 {
        inv.set_slot(5, slot, stack(1, 64));
    }
    inv.set_slot(5, 45, stack(280, 54));
    inv.pointer_down(0, 1, true);
    assert_eq!(sent(&mut inv), [(0, true); 2]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(w.slots[45], stack(280, 62));
    assert_eq!((w.slots[0], w.slots[1]), (stack(280, 4), stack(5, 7)));

    // The player's own grid: a log is four planks each time.
    let mut inv = Inventory::default();
    inv.slots[1] = stack(17, 3);
    inv.open_player();
    inv.pointer_down(0, 0, true);
    assert_eq!(sent(&mut inv), [(0, true); 3]);
    assert_eq!((inv.slots[1], inv.slots[44]), (None, stack(5, 12)));
}

#[test]
fn shift_click_fills_furnace() {
    let mut inv = Inventory::default();
    inv.open(12, 2, "Furnace".into(), 3);
    // What smelts goes to the input, by ordinary clicks a Beta server knows.
    inv.set_slot(12, 3, stack(15, 10));
    inv.pointer_down(3, 0, true);
    assert_eq!(sent(&mut inv), [(3, false), (0, false)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(
        (w.slots[0], w.slots[3], inv.cursor),
        (stack(15, 10), None, None)
    );
    // Fuel goes to the fuel slot, and what it has no room for goes back.
    inv.set_slot(12, 1, stack(263, 62));
    inv.set_slot(12, 30, stack(263, 5));
    inv.pointer_down(30, 0, true);
    assert_eq!(sent(&mut inv), [(30, false), (1, false), (30, false)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(
        (w.slots[1], w.slots[30], inv.cursor),
        (stack(263, 64), stack(263, 3), None)
    );
    // A full slot, or one holding something else, takes nothing and nothing is sent.
    inv.pointer_down(30, 0, true);
    inv.set_slot(12, 4, stack(4, 7));
    inv.pointer_down(4, 0, true);
    assert_eq!(sent(&mut inv), []);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(
        (w.slots[0], w.slots[4], w.slots[30]),
        (stack(15, 10), stack(4, 7), stack(263, 3))
    );
    // A log smelts, so it is input before it is fuel; more of the input joins it.
    inv.set_slot(12, 0, stack(17, 60));
    inv.set_slot(12, 31, stack(17, 8));
    inv.pointer_down(31, 0, true);
    assert_eq!(sent(&mut inv), [(31, false), (0, false), (31, false)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!((w.slots[0], w.slots[31]), (stack(17, 64), stack(17, 4)));
    // Anything else moves between the storage and the hotbar, as Beta's shift-click does,
    // and the furnace's own slots empty into the player's.
    inv.set_slot(12, 5, stack(264, 2));
    inv.pointer_down(5, 0, true);
    inv.pointer_down(1, 0, true);
    assert_eq!(sent(&mut inv), [(5, true), (1, true)]);
    let w = inv.window.as_ref().unwrap();
    assert_eq!(
        (w.slots[5], w.slots[32], w.slots[1]),
        (None, stack(264, 2), None)
    );
    assert_eq!(w.slots[30], stack(263, 64));
    assert_eq!(w.slots[3], stack(263, 3));
    // With a stack on the cursor there is no hand free to carry it: Beta's shift-click.
    inv.set_slot(12, 0, None);
    inv.set_slot(12, 6, stack(15, 4));
    inv.click(32, 0, false).unwrap();
    inv.pointer_down(6, 0, true);
    assert_eq!(sent(&mut inv), [(6, true)]);
    assert_eq!(inv.window.as_ref().unwrap().slots[0], None);
}

/// Shift-click puts armour on where nothing is worn, by ordinary clicks any Beta server knows;
/// Beta's own shift-click, which the server would make of it, only moves it to the hotbar.
#[test]
fn shift_click_puts_armor_on() {
    let mut inv = Inventory::default();
    // An iron set: the first piece in the hotbar, the others in the storage.
    for (slot, id) in [(36, 306), (9, 307), (20, 308), (35, 309)] {
        inv.slots[slot] = stack(id, 1);
    }
    inv.open_player();
    for (slot, worn) in [(36, 5), (9, 6), (20, 7), (35, 8)] {
        inv.pointer_down(slot, 0, true);
        assert_eq!(sent(&mut inv), [(slot, false), (worn, false)]);
        assert_eq!((inv.slots[slot as usize], inv.cursor), (None, None));
    }
    assert_eq!(
        inv.slots[5..9],
        [stack(306, 1), stack(307, 1), stack(308, 1), stack(309, 1)]
    );
    // With a helmet on, another moves as in Beta, and so does what is not armour. A pumpkin
    // can be worn, but a stack of them is for building.
    inv.set_slot(0, 10, stack(310, 1));
    inv.pointer_down(10, 0, true);
    assert_eq!(sent(&mut inv), [(10, true)]);
    assert_eq!(
        (inv.slots[5], inv.slots[36]),
        (stack(306, 1), stack(310, 1))
    );
    inv.pointer_down(5, 0, true);
    assert_eq!(sent(&mut inv), [(5, true)]);
    assert_eq!((inv.slots[5], inv.slots[9]), (None, stack(306, 1)));
    inv.set_slot(0, 11, stack(86, 3));
    inv.pointer_down(11, 0, true);
    assert_eq!(sent(&mut inv), [(11, true)]);
    assert_eq!((inv.slots[5], inv.slots[37]), (None, stack(86, 3)));
    // Only one of a stack a server made is worn; the rest goes back.
    inv.set_slot(0, 12, stack(314, 3));
    inv.pointer_down(12, 0, true);
    assert_eq!(sent(&mut inv), [(12, false), (5, false), (12, false)]);
    assert_eq!(
        (inv.slots[5], inv.slots[12]),
        (stack(314, 1), stack(314, 2))
    );
    // With something on the cursor there is no hand free for it.
    inv.set_slot(0, 5, None);
    inv.click(37, 0, false).unwrap();
    inv.pointer_down(9, 0, true);
    assert_eq!(sent(&mut inv), [(9, true)]);
    assert_eq!(inv.slots[5], None);
    // In a chest armour goes into the chest.
    inv.open(3, 0, "Chest".into(), 27);
    inv.set_slot(3, 27, stack(306, 1));
    inv.pointer_down(27, 0, true);
    assert_eq!(sent(&mut inv), [(27, true)]);
    assert_eq!(inv.window.as_ref().unwrap().slots[0], stack(306, 1));
}

/// Presses a hotbar key over a slot and gives back the slots clicked for it.
fn press_hotbar(inv: &mut Inventory, slot: i16, hotbar: u8) -> Vec<i16> {
    inv.hotbar_key(slot, hotbar);
    std::iter::from_fn(|| inv.next_click())
        .map(|packet| {
            assert_eq!((packet[4], packet[7]), (0, 0), "an ordinary left click");
            i16::from_be_bytes([packet[2], packet[3]])
        })
        .collect()
}

#[test]
fn hotbar_keys_swap_with_the_slot_under_the_pointer() {
    let mut inv = Inventory::default();
    inv.set_slot(0, 9, stack(1, 32));
    inv.set_slot(0, 37, stack(264, 3));
    inv.open_player();
    assert_eq!(press_hotbar(&mut inv, 9, 1), [9, 37, 9]);
    assert_eq!((inv.slots[9], inv.slots[37]), (stack(264, 3), stack(1, 32)));
    // Either side may be empty, and both.
    assert_eq!(press_hotbar(&mut inv, 9, 0), [9, 36]);
    assert_eq!((inv.slots[9], inv.slots[36]), (None, stack(264, 3)));
    assert_eq!(press_hotbar(&mut inv, 20, 0), [36, 20]);
    assert_eq!((inv.slots[20], inv.slots[36]), (stack(264, 3), None));
    assert!(press_hotbar(&mut inv, 9, 0).is_empty());
    // One hotbar slot with another, but not with itself.
    assert_eq!(press_hotbar(&mut inv, 37, 8), [37, 44]);
    assert!(press_hotbar(&mut inv, 44, 8).is_empty());
    assert_eq!((inv.slots[37], inv.slots[44]), (None, stack(1, 32)));
    // Outside the slots, or with a stack in hand, a key does nothing.
    assert!(press_hotbar(&mut inv, -1, 8).is_empty());
    assert!(press_hotbar(&mut inv, -999, 8).is_empty());
    inv.click(44, 0, false).unwrap();
    assert!(press_hotbar(&mut inv, 20, 8).is_empty());
    assert_eq!(inv.cursor, stack(1, 32));
}

#[test]
fn hotbar_keys_fill_up_a_stack_of_the_same_kind() {
    let mut inv = Inventory::default();
    inv.set_slot(0, 9, stack(1, 32));
    inv.set_slot(0, 36, stack(1, 50));
    inv.open_player();
    assert_eq!(press_hotbar(&mut inv, 9, 0), [9, 36, 9]);
    assert_eq!((inv.slots[9], inv.slots[36]), (stack(1, 18), stack(1, 64)));
    assert!(press_hotbar(&mut inv, 9, 0).is_empty());
    assert_eq!(inv.cursor, None);
}

#[test]
fn hotbar_keys_keep_to_what_a_slot_takes() {
    let mut inv = Inventory::default();
    inv.set_slot(0, 5, stack(310, 1));
    inv.set_slot(0, 36, stack(1, 5));
    inv.set_slot(0, 37, stack(306, 1));
    inv.set_slot(0, 38, stack(86, 4));
    inv.open_player();
    // No stone on the head, nor four pumpkins in a helmet's place.
    assert!(press_hotbar(&mut inv, 5, 0).is_empty());
    assert!(press_hotbar(&mut inv, 5, 2).is_empty());
    assert_eq!(press_hotbar(&mut inv, 5, 1), [5, 37, 5]);
    assert_eq!(
        (inv.slots[5], inv.slots[37]),
        (stack(306, 1), stack(310, 1))
    );
    // Into the empty place one pumpkin goes, and the rest go back.
    assert_eq!(press_hotbar(&mut inv, 5, 8), [5, 44]);
    assert_eq!(press_hotbar(&mut inv, 5, 2), [38, 5, 38]);
    assert_eq!((inv.slots[5], inv.slots[38]), (stack(86, 1), stack(86, 3)));
    // A crafted result is taken once, to a free hotbar slot only.
    inv.set_slot(0, 1, stack(17, 2));
    assert_eq!(inv.window.as_ref().unwrap().slots[0], stack(5, 4));
    assert!(press_hotbar(&mut inv, 0, 0).is_empty());
    assert_eq!(press_hotbar(&mut inv, 0, 4), [0, 40]);
    assert_eq!((inv.slots[1], inv.slots[40]), (stack(17, 1), stack(5, 4)));
    assert_eq!(inv.cursor, None);
}

#[test]
fn hotbar_keys_reach_the_hotbar_from_any_container() {
    for (kind, top) in [(0, 27), (1, 10), (2, 3), (3, 9)] {
        let mut inv = Inventory::default();
        inv.open(7, kind, "Container".into(), top);
        let top = usize::from(top);
        let mut slots = vec![None; top + 36];
        slots[1] = stack(264, 3);
        slots[top + 27 + 4] = stack(1, 7);
        inv.set_items(7, &slots);
        let key = (top + 27 + 4) as i16;
        assert_eq!(press_hotbar(&mut inv, 1, 4), [1, key, 1], "kind {kind}");
        assert_eq!(inv.window.as_ref().unwrap().slots[1], stack(1, 7));
        assert_eq!(inv.hotbar()[4], stack(264, 3));
        // The server's refusal of the first click takes all of them back.
        inv.transaction(7, 1, false);
        assert_eq!(inv.window.as_ref().unwrap().slots, slots, "kind {kind}");
        assert_eq!(inv.cursor, None);
    }
}
