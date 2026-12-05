use super::*;

const SIZE: [i32; 2] = [427, 240];

fn context(slots: &[Option<ItemStack>; 45], mouse: [i32; 2]) -> Context<'_> {
    Context {
        size: SIZE,
        mouse,
        shift: false,
        slots,
        cursor: None,
    }
}

/// The middle of a slot drawn at `place`.
fn middle([x, y]: [i32; 2]) -> [i32; 2] {
    [x + 8, y + 8]
}

fn at_tab(tab: Tab) -> [i32; 2] {
    let [x, y, w, _] = tab_rect(tab, origin(SIZE));
    // The top of an upper tab and the bottom of a lower one are clear of the panel.
    [x + w / 2, if tab.place().0 { y + 4 } else { y + 28 }]
}

#[test]
fn tabs_hold_only_beta_items_in_id_order() {
    let ids = |tab| -> Vec<(u16, u16)> { items(tab).iter().map(|s| (s.id, s.damage)).collect() };
    let building = ids(Tab::Building);
    assert_eq!(&building[..5], &[(1, 0), (2, 0), (3, 0), (4, 0), (5, 0)]);
    // The three woods, sixteen wools and four slabs are items of their own.
    for kind in [(17, 2), (35, 0), (35, 15), (44, 3)] {
        assert!(building.contains(&kind), "{kind:?}");
    }
    assert!(!building.contains(&(44, 4)));
    // Release 1.6.4 lists grass and fern, not the shrub that is tall grass 0.
    let decorations = ids(Tab::Decorations);
    assert!(decorations.contains(&(31, 1)) && decorations.contains(&(31, 2)));
    assert!(!decorations.contains(&(31, 0)));
    assert_eq!(decorations.last(), Some(&(355, 0)));
    assert_eq!(
        ids(Tab::Transportation),
        [
            (27, 0),
            (28, 0),
            (66, 0),
            (328, 0),
            (329, 0),
            (333, 0),
            (342, 0),
            (343, 0)
        ]
    );
    assert_eq!(
        ids(Tab::Food),
        [260, 282, 297, 319, 320, 322, 349, 350, 354, 357].map(|id| (id, 0))
    );
    assert!(ids(Tab::Materials).contains(&(263, 1)));
    assert!(ids(Tab::Materials).contains(&(351, 15)));
    assert!(ids(Tab::Combat).contains(&(317, 0)));
    assert!(ids(Tab::Misc).contains(&(2257, 0)));
    assert!(items(Tab::Inventory).is_empty());
    // Every item is in ascending order, and no later release's ID is among them.
    let all = ids(Tab::Search);
    assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(
        all.iter()
            .all(|&(id, _)| id <= 96 || (256..=359).contains(&id) || id == 2256 || id == 2257)
    );
    // The search is every other tab's items together.
    let listed: usize = Tab::ALL
        .iter()
        .filter(|&&tab| !matches!(tab, Tab::Search | Tab::Inventory))
        .map(|&tab| items(tab).len())
        .sum();
    assert_eq!(all.len(), listed);
    // What 1.6.4 keeps out of its tabs stays out: fluids, fire, a spawner, the halves of
    // doors and beds, wire, and the blocks that are only another's lit or moving state.
    for id in [
        8, 9, 10, 11, 26, 34, 36, 43, 51, 52, 55, 59, 60, 62, 63, 64, 68, 71, 74, 75, 83, 90, 92,
        93, 94, 95,
    ] {
        assert_eq!(tab_of(id), None, "block {id}");
    }
    // Every listed item has a name to show.
    for item in items(Tab::Search) {
        assert!(!name(item).is_empty(), "{item:?}");
        assert_ne!(name(item), "null", "{item:?}");
    }
}

#[test]
fn tabs_are_where_release_puts_them_and_open_on_release() {
    let at = origin(SIZE);
    let rects: Vec<[i32; 4]> = Tab::ALL.iter().map(|&tab| tab_rect(tab, at)).collect();
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            let apart = a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] != b[1];
            assert!(apart, "{a:?} and {b:?}");
        }
    }
    // renderCreativeTab: 28 across and a pixel between, the sixth against the right edge;
    // the upper row 28 above the panel and the lower 4 short of its foot.
    let place = |tab| {
        let [x, y, ..] = tab_rect(tab, at);
        [x - at[0], y - at[1]]
    };
    assert_eq!(place(Tab::Building), [0, -28]);
    assert_eq!(place(Tab::Decorations), [29, -28]);
    assert_eq!(place(Tab::Misc), [116, -28]);
    assert_eq!(place(Tab::Search), [167, -28]);
    assert_eq!(place(Tab::Food), [0, 132]);
    assert_eq!(place(Tab::Combat), [58, 132]);
    // Materials keeps the fifth place: the fourth is Brewing's, and stays empty.
    assert_eq!(place(Tab::Materials), [116, 132]);
    assert_eq!(place(Tab::Inventory), [167, 132]);
    assert!(Tab::ALL.iter().all(|tab| place(*tab) != [87, 132]));
    let slots = [None; 45];
    let mut screen = Creative::default();
    screen.show();
    assert_eq!(screen.tab(), Tab::Building);
    for tab in Tab::ALL {
        // The press is the tab's, but it opens when the button comes up
        // (GuiContainerCreative.mouseMovedOrUp).
        assert!(screen.press(&context(&slots, at_tab(tab)), 0).is_empty());
        if tab != Tab::Building {
            assert_ne!(screen.tab(), tab);
        }
        screen.release(&context(&slots, at_tab(tab)));
        assert_eq!(screen.tab(), tab);
    }
    // Let go anywhere else, nothing opens.
    screen.release(&context(&slots, [2, 2]));
    assert_eq!(screen.tab(), Tab::Inventory);
    // func_74232_a's area: 32 high outside the panel, both far edges counted, and the last
    // column two pixels right of where it is drawn.
    let corner = |tab| tab_corner(tab, at);
    let [x, y] = corner(Tab::Building);
    assert_eq!([x - at[0], y - at[1]], [0, -32]);
    assert!(clicks_tab([x, y], Tab::Building, at));
    assert!(clicks_tab([x + 28, y + 32], Tab::Building, at));
    assert!(!clicks_tab([x + 29, y + 32], Tab::Building, at));
    assert!(!clicks_tab([x, y - 1], Tab::Building, at));
    let [x, y] = corner(Tab::Inventory);
    assert_eq!([x - at[0], y - at[1]], [169, 136]);
    assert!(!clicks_tab([x - 1, y + 5], Tab::Inventory, at));
}

#[test]
fn list_hands_out_items_and_takes_them_back() {
    let slots = [None; 45];
    let mut screen = Creative::default();
    screen.show();
    let stone = middle(list_slot(0, origin(SIZE)));
    let dirt = middle(list_slot(2, origin(SIZE)));
    let one = |count| {
        Some(ItemStack {
            id: 1,
            count,
            damage: 0,
        })
    };
    // An empty hand takes one, and each left click after it one more.
    let mut ctx = context(&slots, stone);
    assert_eq!(screen.press(&ctx, 0), [Action::Cursor(one(1))]);
    ctx.cursor = one(1);
    assert_eq!(screen.press(&ctx, 0), [Action::Cursor(one(2))]);
    // The right button takes one back, down to nothing.
    ctx.cursor = one(2);
    assert_eq!(screen.press(&ctx, 1), [Action::Cursor(one(1))]);
    ctx.cursor = one(1);
    assert_eq!(screen.press(&ctx, 1), [Action::Cursor(None)]);
    // A stack never grows past what the item stacks to.
    ctx.cursor = one(64);
    assert_eq!(screen.press(&ctx, 0), [Action::Cursor(one(64))]);
    // Shift takes a whole stack, into an empty hand or onto the same item.
    ctx.cursor = None;
    ctx.shift = true;
    assert_eq!(screen.press(&ctx, 0), [Action::Cursor(one(64))]);
    ctx.cursor = one(3);
    assert_eq!(screen.press(&ctx, 0), [Action::Cursor(one(64))]);
    ctx.shift = false;
    // The middle button takes a stack into an empty hand and does nothing to a full one.
    ctx.cursor = None;
    assert_eq!(screen.press(&ctx, 2), [Action::Cursor(one(64))]);
    ctx.cursor = one(5);
    assert!(screen.press(&ctx, 2).is_empty());
    // Something else held is thrown away on the list, by an item or an empty place.
    let mut other = context(&slots, dirt);
    other.cursor = one(5);
    assert_eq!(screen.press(&other, 0), [Action::Cursor(None)]);
    // A tool comes one at a time even with Shift.
    screen.select(Tab::Tools);
    let mut tools = context(&slots, stone);
    tools.shift = true;
    let taken = screen.press(&tools, 0);
    assert_eq!(
        taken,
        [Action::Cursor(Some(ItemStack {
            id: 256,
            count: 1,
            damage: 0
        }))]
    );
}

#[test]
fn hotbar_and_inventory_slots_are_the_players() {
    let mut slots = [None; 45];
    let sword = Some(ItemStack {
        id: 276,
        count: 1,
        damage: 0,
    });
    slots[36] = sword;
    slots[38] = Some(ItemStack {
        id: 4,
        count: 20,
        damage: 0,
    });
    let mut screen = Creative::default();
    screen.show();
    let at = origin(SIZE);
    let hotbar = |slot| middle(player_slot(Tab::Building, slot, at).unwrap());
    // Under a list only the hotbar is shown; a click on it is the inventory's own click.
    assert!(player_slot(Tab::Building, 9, at).is_none());
    assert!(player_slot(Tab::Building, 5, at).is_none());
    let click = screen.press(&context(&slots, hotbar(36)), 1);
    assert_eq!(
        click,
        [Action::Click {
            slot: 36,
            button: 1,
            shift: false
        }]
    );
    // Shift there empties the slot.
    let mut shifted = context(&slots, hotbar(38));
    shifted.shift = true;
    assert_eq!(screen.press(&shifted, 0), [Action::Set(38, None)]);
    // A number key over an item of the list fills that hotbar slot with a stack of it.
    let over_stone = context(&slots, middle(list_slot(0, at)));
    let (actions, result) = screen.key(&over_stone, KeyCode::Digit5, None, Some(4), false, false);
    assert_eq!(result, Key::Used);
    assert_eq!(
        actions,
        [Action::Set(
            40,
            Some(ItemStack {
                id: 1,
                count: 64,
                damage: 0
            })
        )]
    );
    // Over one of the player's slots it trades places with the hotbar's.
    let over_sword = context(&slots, hotbar(36));
    let (actions, _) = screen.key(&over_sword, KeyCode::Digit3, None, Some(2), false, false);
    assert_eq!(
        actions,
        [Action::Set(38, sword), Action::Set(36, slots[38])]
    );
    // Outside the screen what is held is thrown.
    let outside = screen.press(&context(&slots, [2, 2]), 0);
    assert_eq!(
        outside,
        [Action::Click {
            slot: -999,
            button: 0,
            shift: false
        }]
    );
    // The inventory tab shows the armour and the rest, each slot in a place of its own.
    screen.select(Tab::Inventory);
    let mut places = Vec::new();
    for slot in 5..45 {
        let place = player_slot(Tab::Inventory, slot, at).expect("shown");
        assert!(!places.contains(&place), "slot {slot} at {place:?}");
        places.push(place);
        let click = screen.press(&context(&slots, middle(place)), 0);
        assert_eq!(
            click,
            [Action::Click {
                slot: slot as i16,
                button: 0,
                shift: false
            }]
        );
    }
    assert!(!places.contains(&bin(at)));
    // Its Shift is the inventory's own Shift, not a way to empty a slot.
    let mut shifted = context(&slots, middle(player_slot(Tab::Inventory, 38, at).unwrap()));
    shifted.shift = true;
    assert_eq!(
        screen.press(&shifted, 0),
        [Action::Click {
            slot: 38,
            button: 0,
            shift: true
        }]
    );
    // "Destroy Item" takes what is held, and with Shift everything carried.
    let mut destroying = context(&slots, middle(bin(at)));
    destroying.cursor = sword;
    assert_eq!(screen.press(&destroying, 0), [Action::Cursor(None)]);
    destroying.shift = true;
    assert_eq!(screen.press(&destroying, 0), [Action::Clear]);
}

#[test]
fn search_finds_items_by_name() {
    let slots = [None; 45];
    let ctx = context(&slots, [0, 0]);
    let mut screen = Creative::default();
    screen.show();
    // On a list the keys are the game's: the inventory key shuts the screen, and the chat
    // key opens the search.
    let (_, result) = screen.key(&ctx, KeyCode::KeyE, Some("e"), None, true, false);
    assert_eq!(result, Key::Close);
    let (_, result) = screen.key(&ctx, KeyCode::KeyG, Some("g"), None, false, false);
    assert_eq!(result, Key::Pass);
    let (_, result) = screen.key(&ctx, KeyCode::KeyT, Some("t"), None, false, true);
    assert_eq!((result, screen.tab()), (Key::Used, Tab::Search));
    let everything = screen.items.len();
    // In the search the same keys are letters.
    for (key, text) in [
        (KeyCode::KeyP, "P"),
        (KeyCode::KeyI, "i"),
        (KeyCode::KeyC, "c"),
        (KeyCode::KeyK, "k"),
        (KeyCode::KeyA, "a"),
        (KeyCode::KeyX, "x"),
        (KeyCode::KeyE, "e"),
    ] {
        let (_, result) = screen.key(&ctx, key, Some(text), None, key == KeyCode::KeyE, false);
        assert_eq!(result, Key::Used);
    }
    assert_eq!(screen.search, "Pickaxe");
    let found: Vec<u16> = screen.items.iter().map(|s| s.id).collect();
    assert_eq!(found, [257, 270, 274, 278, 285], "the five pickaxes");
    // Backspace widens it again, and Escape is left for the game to shut the screen.
    let (_, result) = screen.key(&ctx, KeyCode::Backspace, None, None, false, false);
    assert_eq!(result, Key::Used);
    assert_eq!(screen.search, "Pickax");
    for _ in 0..10 {
        screen.key(&ctx, KeyCode::Backspace, None, None, false, false);
    }
    assert_eq!(screen.items.len(), everything);
    let (_, result) = screen.key(&ctx, KeyCode::Escape, None, None, false, false);
    assert_eq!(result, Key::Pass);
    // No more is typed than the field holds, and what the font cannot draw is left out.
    screen.paste("abcdefghijklmnopqrstuvwxyz\n\u{4e2d}");
    assert_eq!(screen.search.chars().count(), SEARCH_LENGTH);
    assert!(screen.items.is_empty());
    // Going back to the search starts it afresh.
    screen.select(Tab::Building);
    screen.select(Tab::Search);
    assert!(screen.search.is_empty());
    assert_eq!(screen.items.len(), everything);
}

#[test]
fn long_lists_scroll_by_rows() {
    let slots = [None; 45];
    let mut screen = Creative::default();
    screen.show();
    // Building Blocks is longer than the forty-five places shown.
    assert!(screen.items.len() > COLUMNS * ROWS);
    assert!(screen.scrolls());
    assert_eq!(screen.shown(0).unwrap().1.id, 1);
    // A notch down is a row down.
    screen.wheel(-1);
    assert_eq!(screen.first_row(), 1);
    assert_eq!(screen.shown(0), Some((9, screen.items[9])));
    screen.wheel(1);
    assert_eq!(screen.first_row(), 0);
    // The wheel stops at both ends.
    screen.wheel(1);
    assert_eq!(screen.first_row(), 0);
    for _ in 0..100 {
        screen.wheel(-1);
    }
    let last = screen.first_row();
    assert_eq!(last, screen.hidden_rows());
    // Scrolled all the way, the list's last item is on the screen.
    let end = screen.items.len() - 1;
    assert!((0..COLUMNS * ROWS).any(|visible| screen.shown(visible).map(|s| s.0) == Some(end)));
    // The scroll bar held and dragged follows the pointer, and lets go on release.
    let [x, y, w, h] = track(origin(SIZE));
    screen.press(&context(&slots, [x + w / 2, y + 1]), 0);
    assert_eq!(screen.first_row(), 0);
    screen.moved(&context(&slots, [x + w / 2, y + h - 1]));
    assert_eq!(screen.first_row(), last);
    screen.release(&context(&slots, [x + w / 2, y + h - 1]));
    screen.moved(&context(&slots, [x + w / 2, y + 1]));
    assert_eq!(screen.first_row(), last);
    // The knob is drawn 12 wide at the track's left, and travels 95 of its 112 pixels
    // (drawGuiContainerBackgroundLayer).
    let at = origin(SIZE);
    assert_eq!(screen.knob(at), [at[0] + 175, at[1] + 18 + 95]);
    screen.scroll = 0.;
    assert_eq!(screen.knob(at), [at[0] + 175, at[1] + 18]);
    screen.scroll = 0.5;
    assert_eq!(screen.knob(at), [at[0] + 175, at[1] + 18 + 47]);
    screen.scroll = 1.;
    // A short list has nothing to scroll, and the wheel leaves it alone.
    screen.select(Tab::Food);
    assert!(!screen.scrolls());
    screen.wheel(-1);
    assert_eq!(screen.first_row(), 0);
    assert!(
        screen
            .press(&context(&slots, [x + w / 2, y + 40]), 0)
            .is_empty()
    );
}

#[test]
fn screen_draws_and_names_what_is_under_the_pointer() {
    let mut slots = [None; 45];
    slots[36] = Some(ItemStack {
        id: 276,
        count: 1,
        damage: 0,
    });
    let widths = [6_u8; 256];
    let build = |screen: &Creative, ctx: &Context<'_>| {
        let mut b = Builder {
            mesh: crate::mesh::Mesh::default(),
            scale: 2.,
            glyph_widths: &widths,
        };
        let tooltip = screen.build(ctx, &mut b);
        (b.mesh.vertices.len(), tooltip.map(|t| t.lines.join("|")))
    };
    let mut screen = Creative::default();
    screen.show();
    let at = origin(SIZE);
    for tab in Tab::ALL {
        screen.select(tab);
        let (vertices, tooltip) = build(&screen, &context(&slots, [0, 0]));
        assert!(vertices > 0, "{tab:?}");
        assert_eq!(tooltip, None);
        // A tab names itself.
        let (_, tooltip) = build(&screen, &context(&slots, at_tab(tab)));
        assert_eq!(tooltip.as_deref(), Some(tab.name()));
    }
    screen.select(Tab::Building);
    let (_, tooltip) = build(&screen, &context(&slots, middle(list_slot(0, at))));
    assert_eq!(tooltip.as_deref(), Some("Stone"));
    let hotbar = middle(player_slot(Tab::Building, 36, at).unwrap());
    let (_, tooltip) = build(&screen, &context(&slots, hotbar));
    assert_eq!(tooltip.as_deref(), Some("Diamond Sword"));
    // An empty slot has no name, and nothing is named while something is held.
    let empty = middle(player_slot(Tab::Building, 37, at).unwrap());
    assert_eq!(build(&screen, &context(&slots, empty)).1, None);
    let mut holding = context(&slots, hotbar);
    holding.cursor = slots[36];
    assert_eq!(build(&screen, &holding).1, None);
    // A tab is named even then (renderCreativeInventoryHoveringText).
    let mut over_tab = context(&slots, at_tab(Tab::Tools));
    over_tab.cursor = slots[36];
    assert_eq!(build(&screen, &over_tab).1.as_deref(), Some("Tools"));
    // On the search an item's tab is named under it, in blue.
    screen.select(Tab::Search);
    let (_, tooltip) = build(&screen, &context(&slots, middle(list_slot(0, at))));
    assert_eq!(tooltip.as_deref(), Some("Stone|§9Building Blocks"));
    screen.select(Tab::Inventory);
    let (_, tooltip) = build(&screen, &context(&slots, middle(bin(at))));
    assert_eq!(tooltip.as_deref(), Some("Destroy Item"));
    assert_eq!(
        screen.doll(SIZE),
        Some((
            [(at[0] + 43) as f32, (at[1] + 45) as f32],
            (at[1] + 15) as f32,
            20.
        ))
    );
    screen.select(Tab::Tools);
    assert_eq!(screen.doll(SIZE), None);
}

#[test]
fn textures_draw_the_same_screen_in_the_same_places() {
    let slots = [None; 45];
    let widths = [6_u8; 256];
    let at = origin(SIZE);
    let mut screen = Creative::default();
    screen.show();
    // Every quad drawn from the textures: its layer, where it is and what it shows.
    let textured = |screen: &Creative| -> Vec<(u32, [i32; 4], [i32; 2])> {
        let mut b = Builder {
            mesh: crate::mesh::Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        screen.draw(&context(&slots, [0, 0]), &mut b, Some(40));
        b.mesh
            .vertices
            .chunks(4)
            .filter(|quad| quad[0].mode == 55.)
            .map(|quad| {
                // Bottom left, bottom right, top right, top left.
                let (x, y) = (quad[3].position[0], quad[3].position[1]);
                let (w, h) = (quad[1].position[0] - x, quad[1].position[1] - y);
                let [u, v] = quad[3].uv.map(|c| (c * 256.).round() as i32);
                (quad[0].tile, [x, y, w, h].map(|c| c.round() as i32), [u, v])
            })
            .collect()
    };
    let quads = textured(&screen);
    // Ten tabs behind, the background, the knob, and the open tab in front.
    assert_eq!(quads.len(), 13);
    // tab_items.png whole, at the panel's corner.
    assert!(quads.contains(&(41, [at[0], at[1], 195, 136], [0, 0])));
    // The open tab from the row of tabs in front; one behind from the first row; a lower
    // one behind from the third, by its column.
    assert!(quads.contains(&(40, [at[0], at[1] - 28, 28, 32], [0, 32])));
    assert!(quads.contains(&(40, [at[0] + 29, at[1] - 28, 28, 32], [28, 0])));
    assert!(quads.contains(&(40, [at[0] + 116, at[1] + 132, 28, 32], [112, 64])));
    assert!(quads.contains(&(40, [at[0] + 167, at[1] + 132, 28, 32], [140, 64])));
    // The knob, 12 by 15 from 232, at the top of its track; scrolled, 95 lower.
    assert!(quads.contains(&(40, [at[0] + 175, at[1] + 18, 12, 15], [232, 0])));
    screen.scroll = 1.;
    assert!(textured(&screen).contains(&(40, [at[0] + 175, at[1] + 113, 12, 15], [232, 0])));
    // A list too short to scroll shows the knob that can't move.
    screen.select(Tab::Food);
    assert!(textured(&screen).contains(&(40, [at[0] + 175, at[1] + 18, 12, 15], [244, 0])));
    // The search and the inventory have backgrounds of their own, and the inventory no knob.
    screen.select(Tab::Search);
    assert!(textured(&screen).contains(&(42, [at[0], at[1], 195, 136], [0, 0])));
    screen.select(Tab::Inventory);
    let quads = textured(&screen);
    assert!(quads.contains(&(43, [at[0], at[1], 195, 136], [0, 0])));
    assert!(quads.contains(&(40, [at[0] + 167, at[1] + 132, 28, 32], [140, 96])));
    assert_eq!(quads.len(), 12);
    // Without the textures nothing asks for their layers.
    let mut b = Builder {
        mesh: crate::mesh::Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    screen.draw(&context(&slots, [0, 0]), &mut b, None);
    assert!(b.mesh.vertices.iter().all(|v| v.mode != 55.));
}

#[test]
fn tooltip_is_releases_box_kept_on_the_screen() {
    let widths = [6_u8; 256];
    let draw = |lines: &[&str], mouse: [i32; 2]| {
        let mut b = Builder {
            mesh: crate::mesh::Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        let tooltip = Tooltip {
            lines: lines.iter().map(|line| line.to_string()).collect(),
            mouse,
        };
        draw_tooltip(&mut b, &tooltip, SIZE);
        // The box's filled middle is the third quad: its corner and size.
        let quad = &b.mesh.vertices[8..12];
        let (x, y) = (quad[3].position[0], quad[3].position[1]);
        let (w, h) = (quad[1].position[0] - x, quad[1].position[1] - y);
        [x, y, w, h].map(|c| c.round() as i32)
    };
    // "Stone" is 30 wide: twelve right of the pointer and twelve up, three around it.
    assert_eq!(draw(&["Stone"], [100, 100]), [109, 85, 36, 14]);
    // A second line is ten lower, after two more under the first.
    assert_eq!(draw(&["Stone", "§9Building Blocks"], [100, 100])[3], 26);
    // Near the right edge it goes to the pointer's left, and near the foot it is lifted.
    assert_eq!(
        draw(&["Stone"], [SIZE[0] - 10, 100])[0],
        SIZE[0] - 10 + 12 - 28 - 30 - 3
    );
    assert_eq!(draw(&["Stone"], [100, SIZE[1] - 2])[1], SIZE[1] - 8 - 6 - 3);
}
