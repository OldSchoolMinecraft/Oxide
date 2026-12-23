use super::*;
use crate::{block, lighting, registry};

fn stone_like() -> BlockKind {
    BlockKind {
        name: "Holystone".into(),
        names: vec![(2, "Mossy Holystone".into())],
        subtypes: true,
        hardness: 0.5,
        tiles: [[140; 6]; 16],
        tool: Some((Tool::Pickaxe, 0)),
        needs_tool: true,
        ..BlockKind::default()
    }
}

fn pick() -> ItemKind {
    ItemKind {
        name: "Zanite Pickaxe".into(),
        icon: 150,
        max_stack: 1,
        max_damage: 250,
        tool: Some(ToolKind {
            tool: Tool::Pickaxe,
            speed: 6.,
            level: 2,
        }),
        ..ItemKind::default()
    }
}

#[test]
fn a_mods_block_is_dug_lit_and_named_as_betas_are_and_gone_with_the_mod() {
    let mut content = Content::default();
    content.blocks.insert(200, stone_like());
    content.blocks.insert(
        201,
        BlockKind {
            name: "Lamp".into(),
            shape: Shape::Clear,
            opacity: 0,
            emission: 14,
            drops: vec![Drop {
                metadata: None,
                item: 348,
                count: (2, 4),
                damage: Some(0),
            }],
            ..BlockKind::default()
        },
    );
    content.items.insert(17015, pick());
    {
        let _installed = Installing::new(content);
        let stone = registry::block(200).expect("the mod's block");
        assert_eq!(stone.hardness, 0.5);
        assert!(stone.opaque && stone.solid && !stone.harvest_by_hand);
        assert!(block::material::is_opaque_cube(200));
        assert!(!block::material::is_opaque_cube(201));
        assert_eq!(lighting::properties(200).opacity, 255);
        assert_eq!(lighting::properties(201).emission, 14);
        assert!(lighting::properties(201).ao_transparent);
        // Bare hands leave nothing; any pickaxe harvests it, a better one faster.
        assert!(!registry::harvest(0, 200));
        assert!(registry::harvest(270, 200));
        assert!(registry::harvest(17015, 200));
        let by_hand = registry::strength(0, 200, false, true);
        let wood = registry::strength(270, 200, false, true);
        let zanite = registry::strength(17015, 200, false, true);
        assert!(by_hand < wood && wood < zanite, "{by_hand} {wood} {zanite}");
        // The mod's pickaxe digs Beta's stone as an iron one does, and no dirt faster.
        assert!(registry::harvest(17015, block::DIAMOND_ORE));
        assert!(!registry::harvest(17015, block::OBSIDIAN));
        assert_eq!(
            registry::strength(17015, block::STONE, false, true),
            registry::strength(257, block::STONE, false, true)
        );
        assert_eq!(registry::max_stack(17015), 1);
        assert_eq!(registry::max_damage(17015), 250);
        let stack = |id, damage| crate::inventory::ItemStack {
            id,
            count: 1,
            damage,
            enchants: Default::default(),
        };
        assert_eq!(crate::item_names::name(stack(200, 0)), Some("Holystone"));
        assert_eq!(
            crate::item_names::name(stack(200, 2)),
            Some("Mossy Holystone")
        );
        assert_eq!(
            crate::item_names::name(stack(17015, 0)),
            Some("Zanite Pickaxe")
        );
        assert!(crate::item_names::has_subtypes(200));
        assert!(crate::item_names::ids().any(|id| id == 17015));
        assert_eq!(crate::placement::block_item(200), Some(200));
        // What it leaves: itself with its metadata, or what the mod said.
        let kind = kind(200).unwrap();
        assert_eq!(kind.dropped(200, 2, |_| 0), Some(stack(200, 2)));
        let lamp = super::kind(201).unwrap();
        let most = lamp.dropped(201, 0, |bound| bound - 1).unwrap();
        assert_eq!((most.id, most.count, most.damage), (348, 4, 0));
        assert_eq!(lamp.dropped(201, 0, |_| 0).unwrap().count, 2);
    }
    // Gone with the mod; held so that no other test installs its own meanwhile.
    let _none = Installing::new(Content::default());
    assert!(registry::block(200).is_none());
    assert_eq!(lighting::properties(201).emission, 0);
    assert!(!registry::harvest(17015, block::DIAMOND_ORE));
    assert_eq!(
        crate::item_names::name(crate::inventory::ItemStack {
            id: 200,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        }),
        None
    );
}

#[test]
fn a_mods_recipes_are_crafted_and_smelted() {
    let stack = |id, count| crate::inventory::ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    };
    let mut content = Content::default();
    // Three across over two sticks: a pickaxe.
    content.recipes.push(Recipe {
        width: 3,
        height: 3,
        ingredients: vec![
            Some((200, -1)),
            Some((200, -1)),
            Some((200, -1)),
            None,
            Some((280, -1)),
            None,
            None,
            Some((280, -1)),
            None,
        ],
        output: stack(17015, 1),
    });
    content.recipes.push(Recipe {
        width: 0,
        height: 0,
        ingredients: vec![Some((201, -1))],
        output: stack(348, 4),
    });
    content.smelting.insert(202, stack(265, 1));
    let _installed = Installing::new(content);
    let mut grid = vec![None; 9];
    for (cell, id) in [(0, 200), (1, 200), (2, 200), (4, 280), (7, 280)] {
        grid[cell] = Some(stack(id, 1));
    }
    assert_eq!(crate::crafting::result(&grid, 3), Some(stack(17015, 1)));
    grid[8] = Some(stack(1, 1));
    assert_eq!(crate::crafting::result(&grid, 3), None);
    let mut small = vec![None; 4];
    small[3] = Some(stack(201, 1));
    assert_eq!(crate::crafting::result(&small, 2), Some(stack(348, 4)));
    assert_eq!(registry::smelted(202), Some(stack(265, 1)));
    // Beta's own still come first.
    let mut planks = vec![None; 4];
    planks[0] = Some(stack(17, 1));
    assert_eq!(crate::crafting::result(&planks, 2), Some(stack(5, 4)));
}

#[test]
fn a_mods_blocks_are_meshed_as_cubes_and_crossed_planes() {
    let mut content = Content::default();
    content.blocks.insert(200, stone_like());
    content.blocks.insert(
        202,
        BlockKind {
            name: "Flower".into(),
            shape: Shape::Cross,
            solid: false,
            tiles: [[141; 6]; 16],
            opacity: 0,
            ..BlockKind::default()
        },
    );
    let _installed = Installing::new(content);
    let mut world = crate::terrain::Terrain::empty();
    world.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let at = glam::IVec3::new(8, 64, 8);
    world.set_remote_block(at, 200, 0);
    let cube = crate::mesh::Mesh::build_chunk(&world, (0, 0));
    assert_eq!(cube.vertices.len(), 24, "six faces");
    assert!(
        cube.vertices
            .iter()
            .all(|vertex| vertex.atlas_tile() == 140)
    );
    assert_eq!(crate::shapes::collision(at, 200, 0).len(), 1);
    world.set_remote_block(at, 202, 0);
    let cross = crate::mesh::Mesh::build_chunk(&world, (0, 0));
    assert!(!cross.vertices.is_empty());
    assert!(
        cross
            .vertices
            .iter()
            .all(|vertex| vertex.atlas_tile() == 141)
    );
    assert_eq!(
        crate::shapes::collision(at, 202, 0).len(),
        0,
        "nothing bumps into a flower"
    );
    assert!(
        crate::shapes::selection(at, 202, 0).is_some(),
        "but it can be pointed at"
    );
}
