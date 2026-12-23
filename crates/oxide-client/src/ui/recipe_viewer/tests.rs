use super::*;

fn config() -> item_browser::Config {
    item_browser::Config::default()
}

#[test]
fn planks_recipes_and_uses() {
    let planks = stack(5, 0);
    let viewer = RecipeViewer::open(Some(planks), false, Some(4), &config()).unwrap();
    assert_eq!(viewer.tabs[0].kind, TabKind::Crafting);
    assert_eq!(viewer.tabs[0].size, 1);
    assert_eq!(viewer.tabs[1].size, 0);
    assert_eq!(viewer.page[0][0], Some(ItemStack { count: 4, ..planks }));
    // A log of any kind shows as the plain log, which is not the filter's item.
    assert_eq!(viewer.page[0][1], Some(stack(17, 0)));
    let uses = RecipeViewer::open(Some(planks), true, Some(4), &config()).unwrap();
    assert!(uses.tabs[0].size > 10);
    assert_eq!(uses.tabs[1].size, 0);
}

#[test]
fn crafting_table_uses_every_recipe() {
    // No mod's recipes among them while it counts.
    let _none = crate::content::Installing::new(crate::content::Content::default());
    let table = stack(58, 0);
    let viewer = RecipeViewer::open(Some(table), true, None, &config()).unwrap();
    assert_eq!(viewer.tabs[0].size, crate::crafting::recipes().len());
    assert_eq!(viewer.per_page(), 4);
    assert_eq!(viewer.page.len(), 4);
}

#[test]
fn empty_view_closes_and_keeps_filter() {
    assert!(RecipeViewer::open(Some(stack(7, 0)), false, Some(4), &config()).is_none());
    let mut viewer = RecipeViewer::open(Some(stack(5, 0)), false, Some(4), &config()).unwrap();
    viewer.push(Some(stack(7, 0)), false);
    assert_eq!(viewer.filter.len(), 1);
    assert_eq!(viewer.tabs[0].size, 1);
    // Glass is only smelted.
    viewer.push(Some(stack(20, 0)), false);
    assert_eq!(viewer.filter.len(), 2);
    assert_eq!(viewer.tabs[viewer.current].kind, TabKind::Smelting);
    assert!(!viewer.pop());
    assert_eq!(viewer.tabs[viewer.current].kind, TabKind::Crafting);
    assert!(viewer.pop());
}

#[test]
fn pages_wrap_round_both_ways() {
    let mut viewer = RecipeViewer::open(None, false, Some(1), &config()).unwrap();
    let size = viewer.tabs[0].size;
    assert_eq!(viewer.per_page(), 1);
    viewer.turn(false);
    assert_eq!(viewer.index, size - 1);
    viewer.turn(true);
    assert_eq!(viewer.index, 0);
}

#[test]
fn furnace_shows_only_smelting() {
    let viewer = RecipeViewer::open_station(stack(61, 0), Some(2), &config()).unwrap();
    assert_eq!(viewer.tabs[0].size, 0);
    assert_eq!(viewer.tabs[viewer.current].kind, TabKind::Smelting);
    let charcoal = RecipeViewer::open(Some(stack(263, 1)), false, None, &config()).unwrap();
    let smelting = &charcoal.tabs[1];
    assert_eq!(smelting.size, 1);
    assert_eq!(charcoal.current, 1);
    // TabSmelting gives the input the filter's damage.
    assert_eq!(charcoal.page[0][1], Some(stack(17, 1)));
}

#[test]
fn missing_ingredients_count_each_item_once() {
    let mut cells = vec![None; 10];
    cells[0] = Some(stack(58, 0));
    for cell in [1, 2, 4, 5] {
        cells[cell] = Some(stack(5, 0));
    }
    let mut slots = vec![None; 45];
    slots[36] = Some(ItemStack {
        count: 3,
        ..stack(5, 0)
    });
    assert_eq!(
        missing(&cells, &slots)[..5],
        [false, false, false, false, true]
    );
    assert_eq!(stack_target(&cells, &slots), 1);
    slots[37] = Some(ItemStack {
        count: 64,
        ..stack(5, 0)
    });
    assert_eq!(stack_target(&cells, &slots), 16);
}

struct Window {
    slots: Vec<Option<ItemStack>>,
    cursor: Option<ItemStack>,
}
impl Clicker for Window {
    fn slots(&self) -> Vec<Option<ItemStack>> {
        self.slots.clone()
    }
    fn cursor(&self) -> Option<ItemStack> {
        self.cursor
    }
    fn click(&mut self, slot: i16, button: u8, shift: bool) -> bool {
        let mut inventory = crate::inventory::Inventory::default();
        inventory.open_player();
        let w = inventory.window.as_mut().unwrap();
        w.slots.clone_from(&self.slots);
        inventory.cursor = self.cursor;
        if inventory.click(slot, button, shift).is_none() {
            return false;
        }
        self.slots
            .clone_from(&inventory.window.as_ref().unwrap().slots);
        self.cursor = inventory.cursor;
        true
    }
}

#[test]
fn setup_fills_grid_not_armour() {
    let mut cells = vec![None; 10];
    cells[0] = Some(stack(58, 0));
    for cell in [1, 2, 4, 5] {
        cells[cell] = Some(stack(5, 0));
    }
    let mut slots = vec![None; 45];
    slots[5] = Some(stack(298, 0));
    slots[3] = Some(stack(4, 0));
    slots[36] = Some(ItemStack {
        count: 10,
        ..stack(5, 0)
    });
    let mut window = Window {
        slots,
        cursor: None,
    };
    setup_recipe(&cells, true, false, &mut window);
    for slot in 1..=4 {
        assert_eq!(window.slots[slot], Some(stack(5, 0)), "slot {slot}");
    }
    assert_eq!(window.slots[5], Some(stack(298, 0)));
    assert_eq!(window.slots[0], Some(stack(58, 0)));
    assert_eq!(window.cursor, None);
    let planks: u8 = window.slots[9..]
        .iter()
        .flatten()
        .filter(|s| s.id == 5)
        .map(|s| s.count)
        .sum();
    assert_eq!(planks, 6);
    assert!(window.slots[9..].iter().flatten().any(|s| s.id == 4));
}

#[test]
fn recipe_backgrounds_sit_on_dark_backdrop() {
    // Packs such as Legacypack leave their slots transparent: the panel's light grey must not
    // show through them. No mod's recipes among them while it counts.
    let _none = crate::content::Installing::new(crate::content::Content::default());
    let widths = [6; 256];
    let mut b = Builder {
        mesh: crate::mesh::Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    let viewer = RecipeViewer::open(Some(stack(58, 0)), true, None, &config()).unwrap();
    viewer.build(&mut b, 427, 240, [-100; 2], &[], &mut None);
    let quads: Vec<_> = b.mesh.vertices.chunks(4).collect();
    let mut backgrounds = 0;
    for (i, quad) in quads.iter().enumerate() {
        if quad[0].mode != 28. {
            continue;
        }
        backgrounds += 1;
        let under = quads[i - 1];
        assert_eq!(under[0].mode, 8.);
        assert_eq!(under[0].tint, RECIPE_BACKDROP);
        for (a, b) in under.iter().zip(quad.iter()) {
            assert_eq!(a.position, b.position);
        }
    }
    assert_eq!(backgrounds, viewer.per_page());
}

#[test]
fn a_mods_items_and_recipes_are_listed_with_betas() {
    use crate::content::{Content, Installing, ItemKind, Recipe};
    let gear = ItemKind {
        name: "Gear".into(),
        names: vec![(1, "Stone Gear".into()), (2, "Iron Gear".into())],
        subtypes: true,
        ..ItemKind::default()
    };
    let wrench = ItemKind {
        name: "Wrench".into(),
        ..ItemKind::default()
    };
    let mut content = Content::default();
    content.items.insert(3000, gear);
    content.items.insert(3001, wrench);
    content.recipes.push(Recipe {
        width: 2,
        height: 1,
        ingredients: vec![Some((3000, 2)), Some((265, -1))],
        output: ItemStack {
            id: 3001,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        },
    });
    content.smelting.insert(3001, stack(265, 0));
    let _installed = Installing::new(content);
    let items = item_browser::all_items();
    let listed: Vec<_> = items.iter().filter(|i| i.id >= 3000).copied().collect();
    assert_eq!(
        listed,
        [
            stack(3000, 0),
            stack(3000, 1),
            stack(3000, 2),
            stack(3001, 0)
        ]
    );
    let made = RecipeViewer::open(Some(stack(3001, 0)), false, None, &config()).unwrap();
    assert_eq!(made.tabs[0].size, 1);
    assert_eq!(made.page[0][0], Some(stack(3001, 0)));
    assert_eq!(made.page[0][1], Some(stack(3000, 2)));
    let uses = RecipeViewer::open(Some(stack(3000, 2)), true, None, &config()).unwrap();
    assert_eq!(uses.tabs[0].size, 1);
    // Its furnace recipe is with Beta's.
    let smelted = RecipeViewer::open(Some(stack(3001, 0)), true, None, &config()).unwrap();
    assert_eq!(smelted.tabs[1].size, 1);
    drop(_installed);
    assert!(!item_browser::all_items().iter().any(|i| i.id >= 3000));
}
