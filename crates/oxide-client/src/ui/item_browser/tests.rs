use super::*;

fn context<'a>(window: Option<(u8, u8, &'a [Option<ItemStack>])>) -> Context<'a> {
    Context {
        size: [427, 240],
        mouse: [0, 0],
        shift: false,
        multiplayer: false,
        raining: false,
        username: "Player",
        cursor: None,
        window,
        player_slots: &[],
        slot_item: None,
    }
}

#[test]
fn item_list_matches_hmi() {
    // Beta's alone: no mod's content while it looks.
    let _beta = crate::content::Installing::new(crate::content::Content::default());
    let items = all_items();
    assert_eq!(items[0], stack(1, 0));
    let count = |id| items.iter().filter(|i| i.id == id).count();
    assert_eq!((count(6), count(17), count(18), count(35)), (3, 3, 2, 16));
    assert_eq!(
        (count(44), count(263), count(351), count(256)),
        (4, 2, 16, 1)
    );
    assert!(
        items
            .windows(2)
            .all(|w| (w[0].id, w[0].damage) < (w[1].id, w[1].damage))
    );
    assert!(items.contains(&stack(2256, 0)) && items.contains(&stack(2257, 0)));
    assert_eq!(nice_name(stack(31, 0), false), "tile.tallgrass");
    assert_eq!(nice_name(stack(43, 0), false), "Double Step");
    assert_eq!(nice_name(stack(43, 0), true), "Double Step 43");
    assert_eq!(nice_name(stack(35, 14), true), "Red Wool 35:14");
    assert_eq!(nice_name(stack(276, 0), true), "Diamond Sword 276");
}

#[test]
#[ignore = "changes the process-wide language, run separately"]
fn slot_tooltip_uses_the_container_language() {
    use crate::lang;

    let config = Config::default();
    let browser = ItemBrowser::new(&config);
    let layout = Layout::new(&config, &context(None), 176);
    // Only the longer name reaches the browser from this slot.
    let draw = |id| {
        let mut ctx = context(None);
        ctx.mouse = [layout.left - 54, 100];
        ctx.slot_item = Some(stack(id, 0));
        let mut b = Builder {
            mesh: Default::default(),
            scale: 1.,
            glyph_widths: &[6; 256],
        };
        browser.tooltip(&config, &ctx, &layout, &mut b, None);
        b.mesh.vertices.len()
    };
    // Use a second item's name as a stand-in translation for a direct comparison.
    lang::set_active(Some(lang::Table::new(
        lang::Language::english(),
        "tile.stone.name=Cobblestone",
    )));
    for modern in [false, true] {
        crate::tooltip::set_modern(modern);
        assert!(draw(4) > 0);
        assert_eq!(draw(1), draw(4));
    }
    lang::set_active(None);
}

#[test]
fn config_reads_mods_file() {
    let mut config = Config {
        cheats: true,
        heal_command: "/heal {0}".into(),
        hidden: vec![
            stack(35, 3),
            stack(35, 4),
            stack(35, 5),
            stack(9, 0),
            stack(35, 9),
        ],
        tabs: [-1, 0],
        ..Config::default()
    };
    config.keys[ALL] = Some(KeyCode::KeyH);
    let text = config.text();
    assert!(text.starts_with("// Config file for HowManyItems\noverlayEnabled=true\n"));
    assert!(text.contains("\nhiddenItems=35:3-5,9,35:9\n"));
    assert!(text.contains("\nkey_Get Recipes:19\n"));
    assert!(text.contains("\nkey_Show All Recipes:35\n"));
    assert!(text.ends_with("mod_HowManyItems:Furnace:0\nmod_HowManyItems:Crafting Table:-1"));
    assert_eq!(Config::parse(&text), config);
    let read = Config::parse(
        "// Config file for HowManyItems\nCHEATSENABLED=TRUE\nmpGiveCommand=/i {1}:{3} {2}\n\
             mpHealCommand=\nrecipeViewerGuiWidth=x\nhiddenItems=35:1-2,7,351:3\n\
             mod_HowManyItems:Furnace:0\nmod_HowManyItems:Crafting Table:4\nkey_Get Uses:0",
    );
    assert!(read.cheats);
    assert_eq!(read.give_command, "/i {1}:{3} {2}");
    assert_eq!(read.viewer_size, [251, 134]);
    assert_eq!(
        read.hidden,
        [stack(35, 1), stack(35, 2), stack(7, 0), stack(351, 3)]
    );
    assert_eq!(read.tab_order(), [TabKind::Smelting, TabKind::Crafting]);
    assert_eq!(read.tabs, [1, 0]);
    assert_eq!(read.keys[USES], None);
    assert_eq!(Config::parse("").tabs, [0, 1]);
}

#[test]
fn give_commands_format_like_java() {
    let args = ["Notch".to_owned(), "35".into(), "64".into(), "14".into()];
    assert_eq!(
        message_format("/give {0} {1} {2}", &args),
        "/give Notch 35 64"
    );
    assert_eq!(message_format("/i {1}:{3} {2}", &args), "/i 35:14 64");
    assert_eq!(message_format("it''s '{0}' {0}", &args), "it's {0} Notch");
}

#[test]
fn search_narrows_and_backs_out() {
    let config = Config::default();
    let mut browser = ItemBrowser::new(&config);
    let all = browser.items.len();
    assert!(!browser.items.contains(&stack(9, 0)));
    for c in "wool".chars() {
        browser.search.push(c);
        browser.searched(&config);
    }
    assert_eq!(browser.items.len(), 16);
    assert_eq!(browser.previous.len(), 4);
    browser.search.pop();
    browser.searched(&config);
    assert_eq!(browser.previous.len(), 3);
    assert!(browser.items.len() > 16);
    browser.search.clear();
    browser.searched(&config);
    assert_eq!(browser.items.len(), all);
    assert!(browser.previous.is_empty());
}

#[test]
fn pages_wrap_around() {
    let config = Config::default();
    let mut browser = ItemBrowser::new(&config);
    let window = vec![None; 45];
    let ctx = context(Some((0, 4, &window)));
    let layout = Layout::new(&config, &ctx, 176);
    // (427-176)/2+176+1 = 302 wide 124: six columns, eleven rows.
    assert_eq!((layout.left, layout.width, layout.height), (302, 125, 200));
    let per_page = layout.per_page(browser.items.len());
    assert_eq!(per_page, 66);
    let len = browser.items.len();
    browser.previous_page(&layout);
    assert_eq!(browser.index, len - len % per_page);
    browser.next_page(&layout);
    assert_eq!(browser.index, 0);
    browser.next_page(&layout);
    assert_eq!(browser.index, per_page);
    // The columns start (125 % 18) / 2 in, a pixel up and left of the item.
    assert_eq!(browser.hovered(&layout, [309, 20]), Some(per_page));
    assert_eq!(browser.hovered(&layout, [308, 20]), None);
    assert_eq!(
        browser.hovered(&layout, [312 + 18, 22 + 18]),
        Some(per_page + 7)
    );
}

#[test]
fn cheat_clicks_give_and_trash() {
    let mut config = Config {
        cheats: true,
        ..Config::default()
    };
    let mut browser = ItemBrowser::new(&config);
    let window = vec![None; 45];
    let mut ctx = context(Some((0, 4, &window)));
    ctx.mouse = [312, 22];
    let first = browser.items[0];
    assert_eq!(
        browser.press(&mut config, &ctx, 0),
        [Effect::Give(ItemStack { count: 64, ..first }), Effect::Pass]
    );
    ctx.multiplayer = true;
    assert_eq!(
        browser.press(&mut config, &ctx, 1),
        [Effect::Chat("/give Player 1 1".into()), Effect::Pass]
    );
    // A kind of log goes with its damage, which the default command has no place for.
    let spruce = browser
        .items
        .iter()
        .position(|&i| i == stack(17, 1))
        .unwrap();
    let layout = Layout::new(&config, &ctx, 176);
    let (_, x, y, ..) = browser.slots(&layout)[spruce];
    ctx.mouse = [x + 1, y + 1];
    assert_eq!(
        browser.press(&mut config, &ctx, 1),
        [Effect::Chat("/give Player 17:1 1".into()), Effect::Pass]
    );
    config.give_command = "/i {1} {2} {3}".into();
    assert_eq!(
        browser.press(&mut config, &ctx, 1),
        [Effect::Chat("/i 17 1 1".into()), Effect::Pass]
    );
    ctx.mouse = [312, 22];
    ctx.multiplayer = false;
    ctx.cursor = Some(ItemStack { count: 3, ..first });
    assert_eq!(
        browser.press(&mut config, &ctx, 1),
        [Effect::Cursor(Some(ItemStack { count: 2, ..first }))]
    );
    ctx.mouse = [10, 228];
    assert_eq!(
        browser.press(&mut config, &ctx, 1),
        [Effect::TrashOne(Some(ItemStack { count: 2, ..first }))]
    );
    ctx.shift = true;
    assert_eq!(
        browser.press(&mut config, &ctx, 0),
        [
            Effect::Sound,
            Effect::ClearMatching(ItemStack { count: 3, ..first }),
            Effect::Cursor(None)
        ]
    );
    ctx.cursor = None;
    // Delete ALL waits a second after deleting an item.
    assert_eq!(browser.press(&mut config, &ctx, 0), [Effect::Sound]);
    ctx.mouse = [45, 5];
    assert_eq!(
        browser.press(&mut config, &ctx, 0),
        [Effect::Sound, Effect::Rain]
    );
}

#[test]
fn hide_mode_toggles_ranges() {
    let mut config = Config {
        hide_mode: true,
        ..Config::default()
    };
    let mut browser = ItemBrowser::new(&config);
    browser.search = "wool".into();
    let items = browser.current_list(all_items(), &config);
    browser.items = items;
    let window = vec![None; 45];
    let mut ctx = context(Some((0, 4, &window)));
    ctx.mouse = [312, 22];
    browser.press(&mut config, &ctx, 0);
    ctx.mouse = [312 + 18 * 2, 22];
    browser.release(&mut config, &ctx, 0);
    assert_eq!(
        &config.hidden[23..],
        [stack(35, 0), stack(35, 1), stack(35, 2)]
    );
    assert!(browser.dirty);
    // Shift on a hidden wool shows it and every wool after it.
    ctx.shift = true;
    ctx.mouse = [312 + 18, 22];
    browser.press(&mut config, &ctx, 0);
    assert_eq!(&config.hidden[23..], [stack(35, 0)]);
    ctx.mouse = [312, 22];
    browser.press(&mut config, &ctx, 0);
    assert_eq!(config.hidden.len(), 23);
    browser.press(&mut config, &ctx, 0);
    assert_eq!(config.hidden.len(), 23 + 16);
}

#[test]
fn keys_open_viewer_and_search() {
    let mut config = Config {
        fast_search: true,
        ..Config::default()
    };
    let mut browser = ItemBrowser::new(&config);
    let window = vec![None; 45];
    let mut ctx = context(Some((0, 4, &window)));
    ctx.slot_item = Some(stack(58, 0));
    browser.sync(&ctx);
    browser.opened = Instant::now();
    let (effects, used) = browser.key(&mut config, &ctx, KeyCode::KeyR, Some("r"), false, false);
    assert!(effects.is_empty() && !used);
    assert!(browser.viewer.is_some());
    let (effects, used) = browser.key(&mut config, &ctx, KeyCode::Backspace, None, false, false);
    assert_eq!((effects, used), (vec![Effect::CloseViewer], false));
    assert!(browser.viewer.is_none());
    ctx.slot_item = None;
    // Back at the container, fast search lets the first 200 ms go by.
    let (_, used) = browser.key(&mut config, &ctx, KeyCode::KeyS, Some("s"), false, false);
    assert!(!used && !browser.focused);
    browser.opened = Instant::now();
    let (_, used) = browser.key(&mut config, &ctx, KeyCode::KeyS, Some("s"), false, false);
    assert!(used && browser.focused);
    assert_eq!(browser.search, "s");
    let (_, used) = browser.key(&mut config, &ctx, KeyCode::KeyE, Some("e"), false, true);
    assert!(used);
    assert_eq!(browser.search, "se");
    browser.key(&mut config, &ctx, KeyCode::Escape, None, false, false);
    assert!(!browser.focused);
    let (_, used) = browser.key(&mut config, &ctx, KeyCode::KeyE, Some("e"), false, true);
    assert!(!used);
    browser.key(&mut config, &ctx, KeyCode::KeyO, Some("o"), false, false);
    assert!(!config.overlay && browser.dirty);
}

#[test]
fn container_items_name_and_id_follow_the_tooltip_style() {
    let mut config = Config {
        item_ids: true,
        ..Config::default()
    };
    let mut browser = ItemBrowser::new(&config);
    let window = vec![None; 45];
    // The pointer on a slot of the container that holds stone, clear of the overlay.
    let ctx = Context {
        mouse: [150, 100],
        slot_item: Some(ItemStack {
            id: 1,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        }),
        ..context(Some((0, 4, &window)))
    };
    let widths = [6; 256];
    let mut draw = |modern: bool| {
        crate::tooltip::set_modern(modern);
        let mut b = Builder {
            mesh: crate::mesh::Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        let stored = browser.build(&mut config, &ctx, &mut b);
        crate::tooltip::set_modern(false);
        // The overlay keeps no tooltip of its own for a container's item.
        assert_eq!(stored, None);
        b.mesh
    };
    // The edge of release 1.6.4's box is purple at its top (0x505000FF).
    let purple = |mesh: &crate::mesh::Mesh| {
        mesh.vertices
            .iter()
            .filter(|v| v.tint == [80. / 255., 0., 1.])
            .count()
    };
    let (classic, modern) = (draw(false), draw(true));
    // Beta's has the ID on a box after the name; release 1.6.4's has it on a line under it,
    // in the one box.
    assert_eq!(purple(&classic), 0);
    assert!(purple(&modern) > 0);
    assert_ne!(classic.vertices.len(), modern.vertices.len());
}
