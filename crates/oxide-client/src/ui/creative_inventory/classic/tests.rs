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

fn list_screen() -> Creative {
    let mut screen = Creative::default();
    screen.set_style(Style::List);
    screen.show();
    screen
}

fn one(id: u16, damage: u16, count: u8) -> ItemStack {
    ItemStack { id, count, damage, enchants: Default::default() }
}

#[test]
fn list_is_release_ones_holding_only_what_beta_has() {
    // Beta's alone: no mod's content while it looks.
    let _beta = crate::content::Installing::new(crate::content::Content::default());
    let list: Vec<(u16, u16)> = items().iter().map(|s| (s.id, s.damage)).collect();
    // ContainerCreative's order: cobblestone, stone, then the ores.
    assert_eq!(
        &list[..8],
        &[4, 1, 56, 14, 15, 16, 21, 73].map(|id| (id, 0))
    );
    // The blocks, the items from 256 by their IDs, the records, then fifteen dyes.
    assert_eq!(list.len(), BLOCKS.len() + 104 + 2 + 15);
    assert_eq!(list[BLOCKS.len()], (256, 0));
    assert_eq!(list[BLOCKS.len() + 103], (359, 0));
    assert_eq!(&list[BLOCKS.len() + 104..][..2], &[(2256, 0), (2257, 0)]);
    assert_eq!(
        &list[list.len() - 15..],
        &(1..16).map(|d| (351, d)).collect::<Vec<_>>()[..]
    );
    // The four slabs Beta has of 1.0's six, three woods, grass and fern, sixteen wools.
    for kind in [
        (44, 3),
        (17, 2),
        (18, 2),
        (6, 2),
        (31, 1),
        (31, 2),
        (35, 15),
    ] {
        assert!(list.contains(&kind), "{kind:?}");
    }
    assert!(!list.contains(&(44, 4)) && !list.contains(&(31, 0)));
    // Nothing is listed twice, nothing is of a later release, and all of it has a name.
    let mut seen = std::collections::BTreeSet::new();
    for &(id, damage) in &list {
        assert!(seen.insert((id, damage)), "{id}:{damage} twice");
        assert!(
            (1..=96).contains(&id) || (256..=359).contains(&id) || id == 2256 || id == 2257,
            "{id}"
        );
        assert!(!name(one(id, damage, 1)).is_empty(), "{id}:{damage}");
    }
    // Against 1.6.4's tabs: 1.0 lists neither the snow that lies on the ground nor charcoal.
    let later: Vec<(u16, u16)> = super::super::items(Tab::Search)
        .iter()
        .map(|s| (s.id, s.damage))
        .filter(|kind| !seen.contains(kind))
        .collect();
    assert_eq!(later, [(78, 0), (263, 1)]);
}

#[test]
fn list_hands_out_items_as_release_one_does() {
    let _beta = crate::content::Installing::new(crate::content::Content::default());
    let slots = [None; 45];
    let mut screen = list_screen();
    let at = origin(SIZE);
    // GuiContainer centers its 176 by 208 on the screen.
    assert_eq!(at, [125, 16]);
    assert_eq!(list_slot(0, at), [133, 34]);
    assert_eq!(list_slot(71, at), [133 + 7 * 18, 34 + 8 * 18]);
    assert_eq!(hotbar_slot(36, at), [133, 200]);
    let first = middle(list_slot(0, at));
    let press = |screen: &mut Creative, mouse, button, shift, cursor| {
        let mut ctx = context(&slots, mouse);
        ctx.shift = shift;
        ctx.cursor = cursor;
        screen.press(&ctx, button)
    };
    let cobble = |count| Some(one(4, 0, count));
    // An empty hand takes one with either button, or a stack with Shift.
    assert_eq!(
        press(&mut screen, first, 0, false, None),
        [Action::Cursor(cobble(1))]
    );
    assert_eq!(
        press(&mut screen, first, 1, false, None),
        [Action::Cursor(cobble(1))]
    );
    assert_eq!(
        press(&mut screen, first, 0, true, None),
        [Action::Cursor(cobble(64))]
    );
    // The same item held: one more with the left, up to a stack, or a stack with Shift.
    assert_eq!(
        press(&mut screen, first, 0, false, cobble(5)),
        [Action::Cursor(cobble(6))]
    );
    assert_eq!(
        press(&mut screen, first, 0, false, cobble(64)),
        [Action::Cursor(cobble(64))]
    );
    assert_eq!(
        press(&mut screen, first, 0, true, cobble(5)),
        [Action::Cursor(cobble(64))]
    );
    // One less with the right, down to nothing.
    assert_eq!(
        press(&mut screen, first, 1, false, cobble(5)),
        [Action::Cursor(cobble(4))]
    );
    assert_eq!(
        press(&mut screen, first, 1, false, cobble(1)),
        [Action::Cursor(None)]
    );
    // Anything else held is gone, and the middle button is not the screen's.
    assert_eq!(
        press(&mut screen, first, 0, false, Some(one(1, 0, 3))),
        [Action::Cursor(None)]
    );
    assert!(press(&mut screen, first, 2, false, None).is_empty());
    // 1.0 tells an item by its ID alone: red wool held over white wool is one more red.
    let white = screen
        .items
        .iter()
        .position(|item| (item.id, item.damage) == (35, 0))
        .unwrap();
    assert!(white < COLUMNS * ROWS);
    let red = Some(one(35, 14, 2));
    assert_eq!(
        press(&mut screen, middle(list_slot(white, at)), 0, false, red),
        [Action::Cursor(Some(one(35, 14, 3)))]
    );
    // The hotbar is clicked as the inventory's is; with Shift nothing happens.
    let hotbar = middle(hotbar_slot(38, at));
    assert_eq!(
        press(&mut screen, hotbar, 1, false, cobble(3)),
        [Action::Click {
            slot: 38,
            button: 1,
            shift: false
        }]
    );
    assert!(press(&mut screen, hotbar, 0, true, None).is_empty());
    // Outside the screen what is held is thrown; on the panel between slots nothing happens.
    assert_eq!(
        press(&mut screen, [at[0] - 5, at[1] + 50], 0, false, cobble(3)),
        [Action::Click {
            slot: -999,
            button: 0,
            shift: false
        }]
    );
    assert!(press(&mut screen, [at[0] + 3, at[1] + 3], 0, false, cobble(3)).is_empty());
    // None of the player's other slots are on this screen, and the player is not drawn.
    assert_eq!(screen.doll(SIZE), None);
    for visible in 0..COLUMNS * ROWS {
        assert!(matches!(
            screen.list_over(&context(&slots, middle(list_slot(visible, at)))),
            Over::Item(_)
        ));
    }
    for slot in 36..45 {
        assert_eq!(
            screen.list_over(&context(&slots, middle(hotbar_slot(slot, at)))),
            Over::Slot(slot)
        );
    }
}

#[test]
fn list_scrolls_by_rows_to_its_end() {
    let _beta = crate::content::Installing::new(crate::content::Content::default());
    let slots = [None; 45];
    let mut screen = list_screen();
    let at = origin(SIZE);
    let count = screen.items.len();
    // ContainerCreative.scrollTo: the rows there are, less the eight it never hides.
    assert_eq!(screen.list_hidden_rows(), (count / 8) as i32 - 7);
    assert_eq!(screen.list_shown(0).unwrap().1.id, 4);
    // A notch down is a row down, and the wheel stops at both ends.
    screen.wheel(-1);
    assert_eq!(screen.list_first_row(), 1);
    assert_eq!(screen.list_shown(0), Some((8, screen.items[8])));
    screen.wheel(1);
    screen.wheel(1);
    assert_eq!(screen.list_first_row(), 0);
    for _ in 0..100 {
        screen.wheel(-1);
    }
    let last = screen.list_first_row();
    assert_eq!(last as i32, screen.list_hidden_rows());
    // At the end the last item is shown, and the places after it are empty: they take what
    // is held, and give nothing.
    let end = (0..COLUMNS * ROWS)
        .find(|&visible| screen.list_shown(visible).map(|s| s.0) == Some(count - 1))
        .expect("the last item is on the screen");
    assert_eq!(screen.items[count - 1], one(351, 15, 1));
    assert!(end + 1 < COLUMNS * ROWS);
    let empty = middle(list_slot(end + 1, at));
    assert!(screen.list_shown(end + 1).is_none());
    assert!(screen.press(&context(&slots, empty), 0).is_empty());
    let mut holding = context(&slots, empty);
    holding.cursor = Some(one(4, 0, 9));
    assert_eq!(screen.press(&holding, 0), [Action::Cursor(None)]);
    // The scroll bar held and dragged follows the pointer, and lets go on release
    // (GuiContainerCreative.drawScreen): 14 wide, from 17 down for 162.
    let [x, y, w, h] = track(at);
    assert_eq!([x, y, w, h], [at[0] + 155, at[1] + 17, 14, 162]);
    screen.press(&context(&slots, [x + w / 2, y + 1]), 0);
    assert_eq!(screen.list_first_row(), 0);
    screen.moved(&context(&slots, [x + w / 2, y + h - 1]));
    assert_eq!(screen.list_first_row(), last);
    // Half way down the track is half way down the list.
    screen.moved(&context(&slots, [x + w / 2, y + 8 + 73]));
    assert_eq!(screen.scroll, 0.5);
    screen.release(&context(&slots, [x + w / 2, y + 1]));
    screen.moved(&context(&slots, [x + w / 2, y + 1]));
    assert_eq!(screen.scroll, 0.5);
    // The right button does not take hold of it.
    screen.press(&context(&slots, [x + w / 2, y + 1]), 1);
    screen.moved(&context(&slots, [x + w / 2, y + 1]));
    assert_eq!(screen.scroll, 0.5);
}

#[test]
fn list_has_no_keys_but_the_one_that_shuts_it() {
    let _beta = crate::content::Installing::new(crate::content::Content::default());
    let slots = [None; 45];
    let mut screen = list_screen();
    let at = origin(SIZE);
    let over_item = context(&slots, middle(list_slot(0, at)));
    use winit::keyboard::KeyCode;
    // The inventory key shuts it; a number key over an item, the chat key and typing are
    // not the screen's, as they are 1.6.4's.
    assert_eq!(
        screen.key(&over_item, KeyCode::KeyE, Some("e"), None, true, false),
        (Vec::new(), Key::Close)
    );
    assert_eq!(
        screen.key(
            &over_item,
            KeyCode::Digit3,
            Some("3"),
            Some(2),
            false,
            false
        ),
        (Vec::new(), Key::Pass)
    );
    assert_eq!(
        screen.key(&over_item, KeyCode::KeyT, Some("t"), None, false, true),
        (Vec::new(), Key::Pass)
    );
    screen.paste("wool");
    assert_eq!(screen.items, items());
    // The setting's other choice is 1.6.4's screen, from the top of its own list, on the
    // tab it was last on; and back again.
    screen.wheel(-1);
    screen.set_style(Style::Tabs);
    assert_eq!(screen.style(), Style::Tabs);
    assert_eq!(screen.items, super::super::items(screen.tab()));
    assert_eq!(screen.scroll, 0.);
    assert_eq!(
        screen.key(&over_item, KeyCode::KeyT, Some("t"), None, false, true),
        (Vec::new(), Key::Used)
    );
    assert_eq!(screen.tab(), Tab::Search);
    screen.set_style(Style::List);
    assert_eq!(screen.items, items());
}

#[test]
fn list_draws_from_release_ones_texture_and_names_items() {
    let mut slots = [None; 45];
    slots[36] = Some(one(276, 0, 1));
    let widths = [6_u8; 256];
    let at = origin(SIZE);
    let mut screen = list_screen();
    let build = |screen: &Creative, ctx: &Context<'_>| {
        let mut b = Builder {
            mesh: crate::mesh::Mesh::default(),
            scale: 2.,
            glyph_widths: &widths,
        };
        let tooltip = screen.build(ctx, &mut b);
        (b.mesh.vertices.len(), tooltip.map(|t| t.lines.join("|")))
    };
    let (vertices, tooltip) = build(&screen, &context(&slots, [0, 0]));
    assert!(vertices > 0);
    assert_eq!(tooltip, None);
    // The item under the pointer is named, in the list and in the hotbar, unless something
    // is held.
    let first = middle(list_slot(0, at));
    assert_eq!(
        build(&screen, &context(&slots, first)).1.as_deref(),
        Some("Cobblestone")
    );
    let hotbar = middle(hotbar_slot(36, at));
    assert_eq!(
        build(&screen, &context(&slots, hotbar)).1.as_deref(),
        Some("Diamond Sword")
    );
    assert_eq!(
        build(&screen, &context(&slots, middle(hotbar_slot(37, at)))).1,
        None
    );
    let mut holding = context(&slots, first);
    holding.cursor = slots[36];
    assert_eq!(build(&screen, &holding).1, None);

    // Every quad drawn from the texture: its layer, where it is and what it shows.
    let textured = |screen: &Creative, skin: Option<u32>| -> Vec<(u32, [i32; 4], [i32; 2])> {
        let mut b = Builder {
            mesh: crate::mesh::Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        screen.list_draw(&context(&slots, [0, 0]), &mut b, skin);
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
    // The panel, 176 by 208 from the texture's corner, and the knob from under it: 16
    // square at 154 across, travelling 145 down from 17 (drawGuiContainerBackgroundLayer).
    assert_eq!(
        textured(&screen, Some(44)),
        [
            (44, [at[0], at[1], 176, 208], [0, 0]),
            (44, [at[0] + 154, at[1] + 17, 16, 16], [0, 208]),
        ]
    );
    screen.scroll = 1.;
    assert!(textured(&screen, Some(44)).contains(&(
        44,
        [at[0] + 154, at[1] + 17 + 145, 16, 16],
        [0, 208]
    )));
    screen.scroll = 0.5;
    assert!(textured(&screen, Some(44)).contains(&(
        44,
        [at[0] + 154, at[1] + 17 + 72, 16, 16],
        [0, 208]
    )));
    // Without the texture nothing asks for its layer, and the screen is still drawn.
    assert!(textured(&screen, None).is_empty());
}
