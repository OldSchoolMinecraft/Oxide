//! Pictures of items in use and of the hunger bar, for looking at. Run each by itself with
//! OXIDE_ASSETS, and with and without OXIDE_RELEASE_JAR.
use super::*;
use crate::{
    entities::Entities,
    first_person::FirstPerson,
    hud::Hud,
    inventory::{Inventory, ItemStack},
    item_use::{Held, Shown},
    world_save::{ItemUse, UseAction},
};
use glam::{DVec3, Vec3};

fn stack(id: u16) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    })
}

fn using(action: UseAction, id: u16, ticks: i32) -> Option<Shown> {
    Some(Shown {
        item: ItemUse {
            action,
            id,
            slot: 0,
            ticks,
        },
        partial: 1.,
    })
}

/// The pictures side by side, `across` to a row, each `cell` in size.
fn sheet(pictures: &[image::RgbaImage], across: u32, cell: (u32, u32), name: &str) -> Result<()> {
    let jar = if std::env::var_os("OXIDE_RELEASE_JAR").is_some() {
        "jar"
    } else {
        "no-jar"
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    let rows = (pictures.len() as u32).div_ceil(across);
    let mut sheet = image::RgbaImage::new(across * cell.0, rows * cell.1);
    for (i, picture) in pictures.iter().enumerate() {
        let small = image::imageops::resize(
            picture,
            cell.0,
            cell.1,
            image::imageops::FilterType::Triangle,
        );
        let i = i as u32;
        let (x, y) = (i % across * cell.0, i / across * cell.1);
        image::imageops::replace(&mut sheet, &small, i64::from(x), i64::from(y));
    }
    sheet.save(dir.join(format!("{name}-{jar}.png")))?;
    Ok(())
}

#[test]
#[ignore = "requires GPU and OXIDE_ASSETS; saves pictures of a sword, food and a bow in use"]
fn late_items_in_use_in_first_person() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let camera = Camera::new(&crate::terrain::Terrain::empty());
    renderer.update_camera(&camera);
    let mut pictures = Vec::new();
    for (id, using) in [
        (267, None),
        (267, using(UseAction::Block, 267, 10)),
        (276, using(UseAction::Block, 276, 10)),
        (297, None),
        (297, using(UseAction::Eat, 297, 3)),
        (297, using(UseAction::Eat, 297, 16)),
        (260, using(UseAction::Eat, 260, 30)),
        (335, using(UseAction::Drink, 335, 16)),
        (261, None),
        (261, using(UseAction::Bow, 261, 5)),
        (261, using(UseAction::Bow, 261, 15)),
        (261, using(UseAction::Bow, 261, 30)),
    ] {
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(id);
        let mut hand = FirstPerson::default();
        for _ in 0..12 {
            hand.advance(0.05, Vec3::ZERO, false, inventory.held());
        }
        hand.using = using;
        let hud = Hud::new(20);
        renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
        pictures.push(renderer.capture_image()?);
    }
    for pair in pictures.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
    sheet(&pictures, 4, (400, 300), "item-use-first-person")
}

#[test]
#[ignore = "requires GPU and OXIDE_ASSETS; saves pictures of a body using items"]
fn late_items_in_use_in_third_person() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (400, 480)))?;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    let mut pictures = Vec::new();
    let cases = [
        (267, None, false),
        (267, using(UseAction::Block, 267, 10), false),
        (297, using(UseAction::Eat, 297, 16), false),
        (261, None, false),
        (261, using(UseAction::Bow, 261, 25), false),
        (261, using(UseAction::Bow, 261, 25), true),
    ];
    for (from, armour) in [
        (Vec3::new(1.2, 1.5, 2.6), false),
        (Vec3::new(-2.8, 1.5, 0.6), true),
    ] {
        for (id, using, sneaking) in cases {
            let now = std::time::Instant::now();
            let mut entities = Entities::default();
            let pose = crate::protocol::Pose {
                feet: DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
            };
            entities.update_local("Local", pose, sneaking, now);
            entities.set_local_held(stack(id));
            entities.tracked.get_mut(&0).expect("the player").item_use = Held {
                using,
                upright_bow: true,
            };
            let mut inventory = Inventory::default();
            if armour {
                for (slot, id) in [(5, 306), (6, 307), (7, 308), (8, 309)] {
                    inventory.slots[slot] = stack(id);
                }
            }
            let mut mesh = crate::entity_mesh::build(&entities, now, 0.);
            mesh.append(crate::entity_mesh::local_armor(
                &entities,
                &inventory,
                now,
                None,
                DVec3::ZERO,
            ));
            renderer.replace_entities(&mesh);
            camera.look_at(from, Vec3::new(0., 1., 0.));
            renderer.update_camera(&camera);
            pictures.push(renderer.capture_image()?);
        }
    }
    sheet(&pictures, 6, (300, 360), "item-use-third-person")?;

    // The inventory's player, eating and drawing behind its screen.
    renderer.replace_entities(&Mesh::default());
    let mut dolls = Vec::new();
    for (id, using, _) in cases.into_iter().take(5) {
        let now = std::time::Instant::now();
        let mut entities = Entities::default();
        let pose = crate::protocol::Pose {
            feet: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        };
        entities.update_local("Local", pose, false, now);
        entities.set_local_held(stack(id));
        let player = entities.tracked.get_mut(&0).expect("the player");
        player.item_use = Held {
            using,
            upright_bow: true,
        };
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(id);
        inventory.open_player();
        let mut hud = Hud::new(20);
        hud.cursor = [150., 200.];
        let size = (400, 480);
        let player = entities.tracked.get(&0);
        let (ui, _) = hud.build(&inventory, size, &atlas.ui.glyph_widths, player);
        renderer.replace_ui(&ui, true);
        dolls.push(renderer.capture_image()?);
    }
    sheet(&dolls, 5, (400, 480), "item-use-doll")
}

#[test]
#[ignore = "requires GPU and OXIDE_ASSETS; saves pictures of the hunger bar"]
fn late_hunger_bar() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (854, 480)))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    let mut armoured = Inventory::default();
    for (slot, id) in [(5, 306), (6, 311), (8, 301)] {
        armoured.slots[slot] = stack(id);
    }
    let bare = Inventory::default();
    let mut pictures = Vec::new();
    // Beta's own bars, then with hunger: full, hurt and hungry under water, and starving on
    // two ticks, one of which shakes.
    for (health, food, air, inventory, seconds) in [
        (15, None, Some(170), &armoured, 0.),
        (20, Some((20, 5.)), None, &bare, 0.),
        (15, Some((13, 2.)), Some(170), &armoured, 0.),
        (4, Some((3, 0.)), None, &armoured, 1.0),
        (4, Some((3, 0.)), None, &armoured, 1.05),
        (1, Some((0, 0.)), None, &bare, 2.),
    ] {
        let mut hud = Hud::new(health);
        hud.food = food;
        hud.food_icons = std::env::var_os("OXIDE_RELEASE_JAR").is_some();
        hud.air = air;
        // A tick's middle, so that rounding cannot choose it.
        hud.advance(seconds + 0.025, health);
        let (ui, _) = hud.build(inventory, (854, 480), &atlas.ui.glyph_widths, None);
        renderer.replace_ui(&ui, false);
        let whole = renderer.capture_image()?;
        pictures.push(image::imageops::crop_imm(&whole, 227, 370, 400, 110).to_image());
    }
    sheet(&pictures, 2, (800, 220), "hunger-bar")
}
