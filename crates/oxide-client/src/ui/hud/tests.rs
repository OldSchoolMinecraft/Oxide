#[test]
fn centered_text_snaps_to_pixels() {
    let widths = [6; 256];
    let mut b = super::Builder {
        mesh: super::Mesh::default(),
        scale: 2.,
        glyph_widths: &widths,
    };
    b.center("Menu", 160.5, 10.5, [1.; 3]);
    assert!(
        b.mesh
            .vertices
            .iter()
            .all(|v| v.position[0] % 2. == 0. && v.position[1] % 2. == 0.)
    );
}
#[test]
fn grass_icons_share_side_overlay() {
    let widths = [6; 256];
    let mut builder = super::Builder {
        mesh: super::Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    builder.item(
        super::ItemStack {
            id: 2,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        },
        0.,
        0.,
    );
    let mut held = super::Mesh::default();
    crate::object_mesh::block_cube(&mut held, 2, 0, glam::Mat4::IDENTITY, 1.);
    for mesh in [&builder.mesh, &held] {
        let top = mesh.vertices.iter().find(|v| v.tile == 0).unwrap().tint;
        assert!(top[1] > top[0] && top[0] > top[2]);
        let sides: Vec<_> = mesh.vertices.iter().filter(|v| v.mode == 1.).collect();
        assert!(!sides.is_empty());
        assert!(sides.iter().all(|v| v.tint == top));
        assert!(
            mesh.vertices
                .iter()
                .filter(|v| v.tile == 2)
                .all(|v| v.tint == [1.; 3])
        );
    }
}
#[test]
fn font_colors_match_retromcp() {
    let palette = [
        0x000000_u32,
        0x0000aa,
        0x00aa00,
        0x00aaaa,
        0xaa0000,
        0xaa00aa,
        0xffaa00,
        0xaaaaaa,
        0x555555,
        0x5555ff,
        0x55ff55,
        0x55ffff,
        0xff5555,
        0xff55ff,
        0xffff55,
        0xffffff,
    ];
    for (code, color) in palette.into_iter().enumerate() {
        let rgb = [
            ((color >> 16) & 255) as u8,
            ((color >> 8) & 255) as u8,
            (color & 255) as u8,
        ];
        assert_eq!(
            super::formatting_color(code as u8, false),
            rgb.map(|v| f32::from(v) / 255.)
        );
        let shadow = if code == 6 {
            [42, 42, 0]
        } else {
            rgb.map(|v| v / 4)
        };
        assert_eq!(
            super::formatting_color(code as u8, true),
            shadow.map(|v| f32::from(v) / 255.)
        );
    }
}
#[test]
fn furnace_gui_matches_java() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../data/vanilla-lava-furnace.json"
    ))
    .unwrap();
    for sample in data["furnace"].as_array().unwrap() {
        let progress = std::array::from_fn(|i| sample["progress"][i].as_i64().unwrap() as i16);
        let actual = furnace_progress(progress);
        let expected = sample["rects"].as_array().unwrap();
        assert_eq!(actual.len() + 1, expected.len());
        for ((dest, source), row) in actual.iter().zip(&expected[1..]) {
            let rect = [
                dest[0] + 72.,
                dest[1] + 37.,
                source[0],
                source[1],
                dest[2],
                dest[3],
            ];
            for i in 0..6 {
                assert_eq!(f64::from(rect[i]), row[i].as_f64().unwrap());
            }
        }
    }
    let mut inventory = crate::inventory::Inventory::default();
    inventory.open(1, 2, "ignored".into(), 3);
    let window = inventory.window.as_ref().unwrap();
    for (i, row) in data["slots"].as_array().unwrap().iter().enumerate() {
        let actual = slot_position(window, i, (320., 240.));
        assert_eq!(
            actual,
            [
                72. + row[0].as_f64().unwrap() as f32,
                37. + row[1].as_f64().unwrap() as f32
            ]
        );
    }
}
use super::*;
#[test]
fn block_icons_use_gui_lighting() {
    let widths = [6; 256];
    let mut b = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    let stone = ItemStack {
        id: 1,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    b.item(stone, 0., 0.);
    let mut shades: Vec<_> = b
        .mesh
        .vertices
        .iter()
        .map(|v| (v.shade * 1000.).round() as i32)
        .collect();
    shades.sort();
    shades.dedup();
    // Right (+X, lit as -X by Tessellator's byte wrap), left (+Z), top.
    assert_eq!(shades, [500, 743, 1000]);
}
#[test]
fn special_icons_use_flat_sprites() {
    let widths = [6; 256];
    for (id, vertices) in [
        (50, 4),
        (69, 4),
        (75, 4),
        (76, 4),
        (30, 4),
        (29, 12),
        (33, 12),
        (44, 12),
        (53, 24),
        (67, 24),
        (85, 48),
    ] {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        b.item(
            ItemStack {
                id,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            },
            0.,
            0.,
        );
        assert_eq!(b.mesh.vertices.len(), vertices, "item {id}");
        if matches!(id, 75 | 76) {
            assert_eq!(b.mesh.vertices[0].tile, if id == 75 { 115 } else { 99 });
        }
        if matches!(id, 29 | 33) {
            let top = if id == 29 { 106_u8 } else { 107 };
            assert!(b.mesh.vertices.iter().any(|v| v.tile == u32::from(top)));
        }
    }
}
#[test]
fn inventory_player_draws_armour() {
    let mut inventory = Inventory::default();
    for (slot, id) in [(5, 306), (6, 307), (7, 308), (8, 309)] {
        inventory.slots[slot] = Some(ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        });
    }
    let pose = crate::entity_mesh::PortraitPose::from_cursor(-30., 10.);
    let look = crate::player_appearance::Look {
        layer: 4,
        cape: false,
        modern: false,
        slim: false,
    };
    let doll = crate::entity_mesh::portrait_with_fire(&inventory, Some(look), pose, false, None);
    let order = far_to_near(&doll);
    let quads = order.as_chunks::<6>().0;
    assert!(quads.len() < doll.indices.len() / 6);
    let point = |i: u32| glam::Vec3::from_array(doll.vertices[i as usize].position);
    let normal = |q: &[u32; 6]| {
        (point(q[1]) - point(q[0]))
            .cross(point(q[2]) - point(q[0]))
            .normalize()
    };
    let middle = |q: &[u32; 6]| q.iter().map(|&i| point(i)).sum::<glam::Vec3>() / 6.;
    let mode = |q: &[u32; 6]| doll.vertices[q[0] as usize].mode;
    assert!(quads.iter().all(|q| normal(q).z > 0.));
    let mut covered = 0;
    for (a, armour) in quads.iter().enumerate().filter(|(_, q)| mode(q) == 3.) {
        for (s, skin) in quads.iter().enumerate().filter(|(_, q)| mode(q) == 15.) {
            let n = normal(armour);
            let apart = middle(armour) - middle(skin);
            // Armour sits at most a model pixel out from the face it covers.
            let same_face = n.dot(normal(skin)) > 0.999
                && (0.0..0.07).contains(&apart.dot(n))
                && (apart - n * apart.dot(n)).length() < 0.01;
            if same_face {
                covered += 1;
                assert!(s < a, "skin face {s} drawn after the armour over it {a}");
            }
        }
    }
    assert!(covered > 10);
}
#[test]
fn screen_darkens_for_sleep() {
    let inv = Inventory::default();
    let mut hud = Hud::new(20);
    let shade = |hud: &Hud| {
        let mesh = hud.build(&inv, (320, 240), &[6; 256], None).0;
        let dark = [16. / 255., 16. / 255., 32. / 255.];
        let quad: Vec<_> = mesh
            .vertices
            .into_iter()
            .filter(|v| v.mode == 12. && v.tint == dark)
            .collect();
        quad.first().map(|v| (quad.len(), v.shade))
    };
    assert_eq!(shade(&hud), None);
    hud.sleep_timer = 50;
    assert_eq!(shade(&hud), Some((4, 110. / 255.)));
    hud.sleep_timer = 100;
    assert_eq!(shade(&hud), Some((4, 220. / 255.)));
    hud.sleep_timer = 105;
    assert_eq!(shade(&hud), Some((4, 110. / 255.)));
}
#[test]
fn record_title_fades() {
    let inv = Inventory::default();
    let mut hud = Hud::new(20);
    let text = |hud: &Hud| {
        let mesh = hud.build(&inv, (320, 240), &[6; 256], None).0;
        mesh.vertices
            .into_iter()
            .filter(|v| v.mode == 13.)
            .collect::<Vec<_>>()
    };
    assert!(text(&hud).is_empty());
    hud.now_playing("cat");
    let shown = text(&hud);
    // "Now playing: C418 - cat", each glyph with its shadow, above the hotbar.
    assert_eq!(shown.len(), "Now playing: C418 - cat".len() * 8);
    assert!(
        shown
            .iter()
            .all(|v| v.shade == 1. && v.position[1] < 240. - 22.)
    );
    hud.advance(2.5, 20);
    assert!(text(&hud).iter().all(|v| v.shade < 1. && v.shade > 0.));
    hud.advance(0.5, 20);
    assert!(text(&hud).is_empty());
}
#[test]
fn portal_overlay_fades_in() {
    let inv = Inventory::default();
    let mut hud = Hud::new(20);
    let tinted = |hud: &Hud| {
        let mesh = hud.build(&inv, (320, 240), &[6; 256], None).0;
        mesh.vertices
            .into_iter()
            .filter(|v| v.mode == 36.)
            .collect::<Vec<_>>()
    };
    assert!(tinted(&hud).is_empty());
    hud.portal = 0.5;
    let quad = tinted(&hud);
    assert_eq!(quad.len(), 4);
    assert_eq!(quad[0].tile, 14);
    assert!((quad[0].shade - (0.0625 * 0.8 + 0.2)).abs() < 1e-6);
    assert_eq!(quad[1].position, [320., 240., 0.]);
}

#[test]
fn slot_hitbox_and_hover() {
    let mut inv = Inventory::default();
    inv.open_player();
    let window = inv.window.as_ref().unwrap();
    let [x, y] = slot_position(window, 9, (320., 240.));
    assert_eq!(window_slot(window, [x - 1., y - 1.], (320, 240)), 9);
    let mut hud = Hud::new(20);
    hud.cursor = [0., 0.];
    let plain = hud.build(&inv, (320, 240), &[6; 256], None).0;
    hud.cursor = [x, y];
    let hovered = hud.build(&inv, (320, 240), &[6; 256], None).0;
    assert_eq!(hovered.vertices.len(), plain.vertices.len() + 4);
    assert_eq!(hovered.vertices.last().unwrap().mode, 12.);
}
#[test]
fn air_bubbles_show_underwater() {
    let inventory = Inventory::default();
    let mut hud = Hud::new(20);
    let dry = hud
        .build(&inventory, (320, 240), &[6; 256], None)
        .0
        .vertices
        .len();
    for (air, bubbles, popping) in [
        (300, 10, 0),
        (151, 6, 1),
        (150, 5, 0),
        (1, 1, 1),
        (0, 0, 0),
        (-19, 0, 0),
    ] {
        hud.air = Some(air);
        let mesh = hud.build(&inventory, (320, 240), &[6; 256], None).0;
        assert_eq!(mesh.vertices.len(), dry + bubbles * 4);
        assert_eq!(
            mesh.vertices
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|quad| { quad[0].mode == 5. && quad[0].uv == [25. / 256., 27. / 256.] })
                .count(),
            popping
        );
    }
}
#[test]
fn health_and_hotbar_layout() {
    let mut inventory = Inventory::default();
    inventory.select(8);
    let (mesh, _) = Hud::new(7).build(&inventory, (960, 720), &[6; 256], None);
    // Four vertices per sprite: hotbar + selector + ten outlines + four fills.
    assert_eq!(mesh.vertices.len(), 16 * 4);
    let selector = &mesh.vertices[4];
    assert_eq!(selector.position[0], ((320. / 2.) - 91. - 1. + 160.) * 3.);
    let half = mesh
        .vertices
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|v| v[0].mode == 5. && (v[0].uv[0] - 61. / 256.).abs() < 0.00001)
        .count();
    assert_eq!(half, 1);
    assert_eq!(
        item_tile(ItemStack {
            id: 257,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        }),
        Some(98)
    );
    assert_eq!(
        item_tile(ItemStack {
            id: 351,
            count: 1,
            damage: 15,
            enchants: Default::default(),
        }),
        Some(191)
    );
    // ItemCoal has no icon of its own for charcoal: both draw coal's.
    assert_eq!(
        item_tile(ItemStack {
            id: 263,
            count: 1,
            damage: 1,
            enchants: Default::default(),
        }),
        Some(7)
    );
}

#[test]
fn record_text_takes_java_awt_colours() {
    // Color.HSBtoRGB(0, 0.7, 0.6) is 0x992E2E, and a third round is its green.
    assert_eq!(hsb(0., 0.7, 0.6), [153. / 255., 46. / 255., 46. / 255.]);
    assert_eq!(
        hsb(1. / 3., 0.7, 0.6),
        [46. / 255., 153. / 255., 46. / 255.]
    );
}

#[test]
fn font_mapping_includes_accents() {
    assert_eq!(super::font_glyph('A'), Some(65));
    assert_eq!(super::font_glyph('é'), Some(130));
    assert_eq!(super::font_glyph('£'), Some(156));
    assert_eq!(super::font_glyph('⌂'), Some(127));
    assert_eq!(super::font_glyph('`'), None);
    assert_eq!(super::font_glyph('§'), None);
}

#[test]
fn item_name_is_drawn_in_the_tooltip_style_chosen() {
    let mut inv = Inventory::default();
    inv.slots[9] = Some(ItemStack {
        id: 1,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    });
    inv.open_player();
    let window = inv.window.as_ref().unwrap();
    let [x, y] = slot_position(window, 9, (320., 240.));
    let widths = [6; 256];
    let mut hud = Hud::new(20);
    let screen = |hud: &Hud| hud.build_layers(&inv, (320, 240), &widths, None).2;
    // The edge of release 1.6.4's box is purple at its top (0x505000FF).
    let purple = |mesh: &Mesh| {
        mesh.vertices
            .iter()
            .filter(|v| v.tint == [80. / 255., 0., 1.])
            .count()
    };
    hud.cursor = [x + 4., y + 4.];
    crate::tooltip::set_modern(false);
    let classic = screen(&hud);
    crate::tooltip::set_modern(true);
    let modern = screen(&hud);
    // Beta's box is one quad and release 1.6.4's is nine, about the same name.
    assert_eq!(modern.vertices.len(), classic.vertices.len() + 8 * 4);
    assert_eq!(purple(&classic), 0);
    assert!(purple(&modern) > 0);
    // Off the item there is no name in either.
    hud.cursor = [1., 1.];
    let away = screen(&hud);
    assert_eq!(purple(&away), 0);
    assert!(away.vertices.len() < classic.vertices.len());
    crate::tooltip::set_modern(false);
    assert_eq!(screen(&hud).vertices.len(), away.vertices.len());
}

/// The tab list's columns are as wide as the longest name needs, with its box about them and
/// the bars clear of the name, and no wider than the screen; short names leave 1.6.4's width.
#[test]
fn the_tab_list_is_as_wide_as_its_longest_name() {
    use crate::hydra_flags::ListedPlayer;
    let drawn = |names: &[&str], w: f32, complete: bool| {
        let players = (names.iter())
            .map(|name| ListedPlayer {
                name: "x".into(),
                display_name: (*name).into(),
                flags: 0,
                ping: None,
            })
            .collect();
        let list = crate::network::PlayerList { players, complete };
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &[6; 256],
        };
        draw_player_list(
            &mut b,
            w,
            &TabList {
                list,
                heads: vec![],
            },
        );
        // The box is the first thing drawn. How many letters there are, without their shadows.
        let xs = b.mesh.vertices[..4].iter().map(|v| v.position[0]);
        let edges = (xs.clone().fold(f32::MAX, f32::min), xs.fold(0., f32::max));
        let letters = b.mesh.vertices.iter().filter(|v| v.mode == 7.).count() / 8;
        (edges, letters)
    };
    let width = |((left, right), _): ((f32, f32), usize)| right - left;
    // A column, and a pixel of the box beyond it.
    assert_eq!(width(drawn(&["Notch"], 480., true)), 151.);
    assert_eq!(width(drawn(&["SixteenLetters16"], 480., true)), 151.);
    // 30 letters of 6, 17 before them, the bars' 12 and the pixel between two bands.
    let long = "a".repeat(30);
    let (edges, letters) = drawn(&["Notch", &long], 480., true);
    assert_eq!(edges.1 - edges.0, 180. + 17. + 12. + 1. + 1.);
    assert_eq!(letters, 5 + 30, "nothing is cut off");
    // Its colour codes take no room.
    let coloured = format!("\u{a7}6{long}");
    assert_eq!(width(drawn(&[&coloured], 480., true)), edges.1 - edges.0);
    // In two columns both grow, and stay on the screen.
    let many: Vec<&str> = std::iter::once(long.as_str())
        .chain(std::iter::repeat_n("Notch", 24))
        .collect();
    let (edges, letters) = drawn(&many, 480., true);
    assert_eq!(edges.1 - edges.0, 2. * 210. + 1.);
    assert_eq!(letters, 30 + 24 * 5);
    // Where the screen has no room for it the name is cut, as before.
    let endless = "a".repeat(100);
    let ((left, right), letters) = drawn(&[&endless], 320., true);
    assert!(
        left >= 0. && right <= 320. && right - left > 310.,
        "{left} {right}"
    );
    assert!(letters > 40 && letters < 50, "{letters}");
}

#[test]
fn a_mods_item_is_drawn_from_the_sheet_or_the_terrain_atlas() {
    use crate::content::{Content, Installing, ItemKind};
    let mut content = Content::default();
    content.items.insert(
        5000,
        ItemKind {
            icon: 12,
            ..ItemKind::default()
        },
    );
    content.items.insert(
        5001,
        ItemKind {
            icon: 300,
            icons: vec![(2, 301)],
            atlas: true,
            ..ItemKind::default()
        },
    );
    let _installed = Installing::new(content);
    let stack = |id, damage| ItemStack {
        id,
        count: 1,
        damage,
        enchants: Default::default(),
    };
    assert_eq!(item_tile(stack(5000, 0)), Some(12));
    assert_eq!(item_picture(stack(5000, 0)), Some((12, false)));
    // An atlas item has no tile on the sheet of items, and is drawn from the terrain's.
    assert_eq!(item_tile(stack(5001, 0)), None);
    assert_eq!(terrain_item_tile(stack(5001, 2)), Some(301));
    assert_eq!(item_picture(stack(5001, 0)), Some((300, true)));
    assert_eq!(item_picture(stack(257, 0)), Some((98, false)));
    assert_eq!(item_picture(stack(1, 0)), Some((1, true)));
}

/// GuiIngame.renderGameOverlay of Release 1.0: the food shakes only with no saturation left,
/// one tick in three for each point of it and one more, and the hearts from two down.
#[test]
fn late_hunger_shakes_as_release_1_0_shakes_it() {
    let still = ([0; 10], [1; 10]);
    for tick in 0..200 {
        assert_eq!(shakes(tick, 20, (20, 5.)), still);
        assert_eq!(shakes(tick, 5, (3, 0.1)), still);
        let (hearts, food) = shakes(tick, 20, (3, 0.));
        assert_eq!(hearts, [0; 10]);
        assert!(tick % 10 == 0 || food == [1; 10], "tick {tick}");
        assert!(food.iter().all(|down| *down < 3));
    }
    let moved = |level| (0..610).filter(move |t| shakes(*t, 20, (level, 0.)).1 != [1; 10]);
    assert_eq!(moved(3).count(), 61);
    assert!(moved(0).count() > 600);
    // One random for both, the hearts' ten first.
    let mut random = crate::biome::JavaRandom::new(i64::from(30_i32.wrapping_mul(312871)));
    let hearts: [u32; 10] = std::array::from_fn(|_| random.int(2) as u32);
    let food: [u32; 10] = std::array::from_fn(|_| random.int(3) as u32);
    assert_eq!(shakes(30, 4, (3, 0.)), (hearts, food));
}

/// With a food bar the armour stands over the hearts and the air over the food; without one
/// both are where Beta 1.7.3 has them.
#[test]
fn late_bars_make_room_for_the_food() {
    let mut inventory = Inventory::default();
    inventory.slots[6] = Some(ItemStack {
        id: 307,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    });
    // Where the icons drawn from `row` of icons.png are, in GUI pixels from the hotbar's left
    // and up from the bottom.
    let places = |food, row: f32| -> Vec<(i32, i32)> {
        let mut hud = Hud::new(20);
        hud.air = Some(300);
        hud.food = food;
        hud.food_icons = true;
        let (mesh, _) = hud.build(&inventory, (320, 240), &[6; 256], None);
        let corners = mesh.vertices.as_chunks::<4>().0.iter();
        let icons = corners.filter(|quad| {
            let top = quad.iter().map(|v| v.uv[1]).fold(f32::MAX, f32::min);
            quad[0].mode == 5. && (top * 256. - row).abs() < 0.1
        });
        icons
            .map(|quad| {
                let at = |axis: usize| {
                    let all = quad.iter().map(|v| v.position[axis]);
                    all.fold(f32::MAX, f32::min) as i32
                };
                (at(0) - 69, 240 - at(1))
            })
            .collect()
    };
    let (armour, air, food) = (9., 18., 27.);
    assert_eq!(places(None, food), []);
    assert_eq!(places(None, armour)[0], (173, 32));
    assert_eq!(places(None, air)[0], (0, 41));
    let fed = Some((20, 5.));
    assert_eq!(places(fed, food)[0], (173, 32));
    assert_eq!(places(fed, armour)[0], (0, 41));
    assert_eq!(places(fed, air)[0], (173, 41));
}
