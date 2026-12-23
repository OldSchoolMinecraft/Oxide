//! Release 1.0's experience and enchanting: the orbs, the bar, the table's book and screen, and
//! the glint.
use super::*;
use crate::{
    enchants::Enchants,
    entities::{Entities, Kind, Update},
    inventory::{Inventory, ItemStack},
    late,
    terrain::Terrain,
};
use glam::{DVec3, IVec3, Vec3};

fn stack(id: u16, enchants: &[(u8, u8)]) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Enchants::of(enchants.iter().copied()),
    }
}

fn different(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
}

fn folder() -> Result<std::path::PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[test]
#[ignore = "GPU: the enchantment table's screen, tooltip and book, and the experience bar"]
fn late_enchanting_screens() -> Result<()> {
    let _late = late::Opened::new(late::Groups::all());
    let atlas = vanilla_test_atlas()?;
    assert_eq!(
        crate::assets::GLINT_LAYER,
        27,
        "the number terrain.wgsl has"
    );
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&Camera::new(&Terrain::empty()));
    let widths = &atlas.ui.glyph_widths;
    let dir = folder()?;
    let mut hud = crate::hud::Hud::new(13);
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(stack(276, &[]));
    inventory.slots[37] = Some(stack(278, &[(32, 5), (34, 3)]));
    inventory.slots[38] = Some(stack(261, &[]));
    inventory.slots[6] = Some(stack(311, &[(0, 4)]));
    let mut draw = |hud: &crate::hud::Hud, inventory: &Inventory, name: &str| -> Result<_> {
        renderer.replace_ui(&hud.build(inventory, size, widths, None).0, false);
        let image = renderer.capture_image()?;
        image.save(dir.join(name))?;
        Ok(image)
    };
    let before = draw(&hud, &inventory, "hud-beta.png")?;
    hud.experience = Some((27, 0.6));
    hud.experience_bar = true;
    let with_bar = draw(&hud, &inventory, "hud-experience.png")?;
    assert!(different(&before, &with_bar) > 1000);
    hud.food = Some((13, 1.));
    hud.food_icons = true;
    hud.air = Some(200);
    draw(&hud, &inventory, "hud-experience-food.png")?;
    (hud.food, hud.air) = (None, None);

    inventory.open(7, crate::enchanting::WINDOW, "Enchant".into(), 1);
    let mut slots = vec![Some(stack(276, &[]))];
    slots.extend_from_slice(&inventory.slots[9..45]);
    slots[29] = Some(stack(278, &[(32, 5), (34, 3)]));
    inventory.set_items(7, &slots);
    let shut = draw(&hud, &inventory, "table-empty.png")?;
    let window = inventory.window.as_mut().expect("open");
    (window.progress, window.names) = ([8, 21, 45], 1234);
    let letters = &atlas.ui.layers[crate::assets::ALTERNATE_LAYER as usize];
    hud.enchanting
        .advance(inventory.window.as_ref(), Some(letters));
    std::thread::sleep(std::time::Duration::from_millis(520));
    hud.enchanting
        .advance(inventory.window.as_ref(), Some(letters));
    // On the second offer.
    hud.cursor = [440., 175.];
    let open = draw(&hud, &inventory, "table-offers.png")?;
    assert!(different(&shut, &open) > 5000);
    let row =
        crate::enchanting_screen::offer_at(inventory.window.as_ref().unwrap(), hud.cursor, size);
    assert_eq!(row, Some(1));
    // On the pickaxe, whose enchantments are listed.
    crate::tooltip::set_modern(true);
    hud.cursor = [318., 372.];
    draw(&hud, &inventory, "table-tooltip.png")?;
    crate::tooltip::set_modern(false);
    draw(&hud, &inventory, "table-tooltip-classic.png")?;
    Ok(())
}

#[test]
#[ignore = "GPU: orbs, the book over the table, and the glint on what is held, dropped and worn"]
fn late_enchanted_things_in_the_world() -> Result<()> {
    let _late = late::Opened::new(late::Groups::all());
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
    }
    let table = IVec3::new(8, 1, 7);
    terrain.set_remote_block(table, late::ENCHANTMENT_TABLE, 0);
    for x in 6..=10 {
        for y in 1..=2 {
            terrain.set_remote_block(IVec3::new(x, y, 5), crate::block::BOOKSHELF, 0);
        }
    }
    assert_eq!(
        crate::enchanting_table::nearby(&terrain, DVec3::ZERO),
        [table]
    );
    let atlas = vanilla_test_atlas()?;
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (960, 600),
    ))?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8.5, 3.2, 11.2), Vec3::new(8.5, 1.4, 6.5));
    let origin = camera.precise_position();
    let forward = camera.forward();
    let mut random = crate::biome::JavaRandom::new(9);
    let mut book = crate::enchanting_table::Book::default();
    for _ in 0..30 {
        book.tick(table, DVec3::new(9.5, 2.6, 9.), &mut random);
    }
    terrain.books.insert((table.x, table.y, table.z), book);

    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let mut spawn = |id: i32, kind: Kind, at: DVec3| {
        let spawn = Update::Spawn {
            id,
            kind,
            position: at,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        };
        entities.apply(spawn, now)
    };
    for (i, value) in [1, 7, 37, 149, 617, 2477].into_iter().enumerate() {
        let at = DVec3::new(6.4 + i as f64 * 0.75, 1.4, 9.2);
        spawn(10 + i as i32, Kind::Object { kind: 2 }, at)?;
        let _ = value;
    }
    let item = |id| Kind::Item {
        id,
        damage: 0,
        count: 1,
    };
    spawn(20, item(276), DVec3::new(6.6, 1.2, 8.))?;
    spawn(21, item(276), DVec3::new(10.4, 1.2, 8.))?;
    spawn(30, Kind::Player("Worn".into()), DVec3::new(5.4, 1., 7.5))?;
    spawn(31, Kind::Player("Plain".into()), DVec3::new(11.6, 1., 7.5))?;
    for (i, value) in [1, 7, 37, 149, 617, 2477].into_iter().enumerate() {
        let orb = entities.tracked.get_mut(&(10 + i as i32)).expect("an orb");
        orb.rock = (
            crate::local_world::experience::picture(value),
            i as i32 * 3,
            1,
        );
    }
    let image = |entities: &Entities, renderer: &mut Renderer, name: &str| -> Result<_> {
        let mut mesh = crate::entity_mesh::build_world_view(
            entities,
            now,
            0.,
            Some(&terrain),
            origin,
            forward,
        );
        crate::enchanting_table::append(&mut mesh, &terrain, now, origin);
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        image.save(folder()?.join(name))?;
        Ok(image)
    };
    for (id, enchants) in [(30, &[(0, 4)][..]), (31, &[])] {
        let player = entities.tracked.get_mut(&id).expect("a player");
        player.equipment = [
            Some(stack(276, enchants)),
            Some(stack(313, enchants)),
            Some(stack(312, enchants)),
            Some(stack(311, enchants)),
            Some(stack(310, enchants)),
        ];
    }
    let plain = image(&entities, &mut renderer, "enchanted-world-before.png")?;
    entities.tracked.get_mut(&20).expect("a sword").equipment[0] = Some(stack(276, &[(16, 5)]));
    let shone = image(&entities, &mut renderer, "enchanted-world.png")?;
    let changed = different(&plain, &shone);
    assert!(changed > 30, "the glint does not show or run: {changed}");

    // The letters from the shelves.
    let mut ambient = crate::ambient_particles::Ambient::default();
    for _ in 0..200 {
        ambient.advance(0.05, &terrain, DVec3::new(8.5, 2.6, 9.));
    }
    renderer.replace_relative_particles(&ambient.build(&terrain, origin, forward), origin);
    let letters = image(&entities, &mut renderer, "enchanting-letters.png")?;
    assert!(different(&letters, &shone) > 20);

    // In the hand.
    let mut hand = crate::first_person::FirstPerson::default();
    let mut captures = Vec::new();
    for enchants in [&[][..], &[(16, 5)][..]] {
        let held = Some(stack(276, enchants));
        for _ in 0..40 {
            hand.advance(0.05, Vec3::ZERO, false, held);
        }
        upload_mesh(
            &renderer.device,
            &renderer.queue,
            &mut renderer.hand,
            &hand.build(),
        );
        renderer.update_camera(&camera);
        captures.push(renderer.capture_image()?);
    }
    captures[1].save(folder()?.join("enchanted-hand.png"))?;
    assert!(different(&captures[0], &captures[1]) > 500);
    Ok(())
}
