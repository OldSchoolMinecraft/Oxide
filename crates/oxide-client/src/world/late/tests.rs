use super::*;
use crate::{block, content, registry};

fn cell(id: u16) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    })
}

#[test]
fn late_layer_is_known_only_while_it_is_open() {
    let held = content::Installing::new(Content::default());
    assert!(!known() && registry::block(STONE_BRICK).is_none());
    drop(held);
    let opened = Opened::new(Groups::all());
    assert!(known());
    let brick = registry::block(STONE_BRICK).expect("stone brick");
    assert_eq!((brick.hardness, brick.opaque), (1.5, true));
    assert_eq!(brick.textures[1][0], (TERRAIN_PAGE + 100) as i16);
    let table = registry::block(ENCHANTMENT_TABLE).expect("enchantment table");
    assert!(!table.opaque && table.resistance == 6000.);
    // Beta's own are as they were.
    assert_eq!(registry::block(block::STONE).unwrap().textures[0][0], 1);
    drop(opened);
}

#[test]
fn late_groups_that_are_off_have_no_recipes_and_are_not_listed() {
    let bricks = [cell(1), cell(1), cell(1), cell(1)];
    let _opened = Opened::new(Groups::default().with(Group::StoneBricks));
    let made = crate::crafting::result(&bricks, 2).expect("four stone make stone brick");
    assert_eq!((made.id, made.count), (u16::from(STONE_BRICK), 4));
    assert!(!content::hidden(STONE_BRICK.into()));
    // The gate's block is known, for a world that holds one, and can't be made or found.
    assert!(content::kind(FENCE_GATE).is_some() && content::hidden(FENCE_GATE.into()));
    let gate = [280, 5, 280, 280, 5, 280, 0, 0, 0].map(|id| cell(id).filter(|_| id != 0));
    assert_eq!(crate::crafting::result(&gate, 3), None);
    open(Some(Groups::default().with(Group::FenceGates)));
    assert_eq!(
        crate::crafting::result(&gate, 3).map(|made| made.id),
        Some(FENCE_GATE.into())
    );
    assert_eq!(crate::crafting::result(&bricks, 2), None);
}

#[test]
fn late_ids_a_mod_took_are_told_of_and_stay_the_mods() {
    let mut mods = Content::default();
    let own = BlockKind {
        name: "Mine".into(),
        ..BlockKind::default()
    };
    mods.blocks.insert(STONE_BRICK, own);
    mods.owners.insert(STONE_BRICK.into(), "my-mod".into());
    let _held = content::Installing::new(mods);
    let trouble = conflict().expect("the mod has 98");
    assert!(trouble.contains("98 (my-mod)"), "{trouble}");
    assert_eq!(content::kind(STONE_BRICK).unwrap().name, "Mine");
}

#[test]
fn every_late_thing_has_a_group_a_name_and_a_tile() {
    let data = data();
    assert_eq!(
        (data.content.blocks.len(), data.content.items.len()),
        (26, 32)
    );
    for (id, kind) in &data.content.blocks {
        assert!(!kind.name.is_empty() && group_of(u16::from(*id)).is_some());
        let page = TERRAIN_PAGE..TERRAIN_PAGE + 256;
        assert!(kind.tiles.iter().flatten().all(|tile| page.contains(tile)));
    }
    for (id, kind) in &data.content.items {
        assert!(!kind.name.is_empty() && group_of(*id).is_some());
        assert!((ITEM_PAGE..ITEM_PAGE + 256).contains(&kind.icon));
    }
    // Every group gives something, but for the two that are only ways to make Beta's things.
    for group in Group::ALL {
        let gives = data.groups.values().any(|of| of == group);
        let only = matches!(group, Group::OreSmelting | Group::StewAnyOrder);
        assert!(gives != only, "{group:?}");
    }
}
