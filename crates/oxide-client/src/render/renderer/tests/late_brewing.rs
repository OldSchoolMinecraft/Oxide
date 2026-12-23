//! Release 1.0's potions and brewing stand (`mechanics.brewing`), for looking at: the pictures
//! go to `.local/screenshots/world-rules/`.
use super::*;
use crate::{
    ambient_particles::Ambient,
    entities::{Entities, Kind, Update},
    first_person::FirstPerson,
    hud::Hud,
    inventory::{BREWING, Inventory, ItemStack},
    late::{self, Groups, Opened},
    terrain::Terrain,
};
use glam::{DVec3, IVec3, Vec3};

fn pictures() -> Result<std::path::PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn stack(id: u16, count: u8, damage: u16) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage,
        enchants: Default::default(),
    })
}

#[test]
#[ignore = "GPU: captures the brewing stand's window, potions in slots and their notes"]
fn late_brewing_window_renders() -> Result<()> {
    let _late = Opened::new(Groups::all());
    let dir = pictures()?;
    let atlas = vanilla_test_atlas()?;
    let size = (960, 720);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    let camera = Camera::new(&Terrain::empty());
    let mut inventory = Inventory::default();
    // Each liquid there is, to drink and then to throw, and the hand holds one.
    let kinds = [0, 8194, 8202, 8201, 8197, 8204, 8193, 8195, 8200, 8196];
    for (at, damage) in kinds.into_iter().enumerate() {
        inventory.slots[9 + at] = stack(late::POTION, 1, damage);
        inventory.slots[19 + at] = stack(late::POTION, 1, damage | 16384);
    }
    let hotbar = [
        (late::POTION, 8229),
        (late::GLASS_BOTTLE, 0),
        (late::POTION, 16421),
    ];
    for (at, (id, damage)) in hotbar.into_iter().enumerate() {
        inventory.slots[36 + at] = stack(id, 1, damage);
    }
    let mut hud = Hud::new(20);
    for (selected, name) in [(0, "potion-in-hand"), (2, "splash-in-hand")] {
        inventory.selected = selected;
        let mut hand = FirstPerson::default();
        for _ in 0..20 {
            hand.advance(0.05, Vec3::ZERO, false, inventory.held());
        }
        renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
        renderer.update_camera(&camera);
        renderer
            .capture_image()?
            .save(dir.join(format!("{name}.png")))?;
    }
    let hand = FirstPerson::default();
    let mut slots = vec![
        stack(late::POTION, 1, 16),
        stack(late::GLASS_BOTTLE, 1, 0),
        stack(late::POTION, 1, 0),
        stack(late::NETHER_WART_ITEM, 5, 0),
    ];
    slots.extend_from_slice(&inventory.slots[9..45]);
    inventory.open(1, BREWING, "Brewing Stand".into(), 4);
    inventory.set_items(1, &slots);
    let mut frames = Vec::new();
    // The window is 176 by 166 at twice its size here; the pointer is on a hotbar potion.
    for (name, left, cursor) in [
        ("brewing-idle", 0, [0., 0.]),
        ("brewing-half", 301, [400., 330.]),
        ("brewing-nearly-done", 3, [326., 488.]),
    ] {
        inventory.window.as_mut().expect("open").progress[0] = left;
        hud.cursor = cursor;
        renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, true);
        renderer.update_camera(&camera);
        let frame = renderer.capture_image()?;
        frame.save(dir.join(format!("{name}.png")))?;
        frames.push(frame);
    }
    assert!(frames[0] != frames[1] && frames[1] != frames[2]);
    Ok(())
}

#[test]
#[ignore = "GPU: captures potions dropped, thrown and broken"]
fn late_potions_render_in_the_world() -> Result<()> {
    let _late = Opened::new(Groups::all());
    let dir = pictures()?;
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
    terrain.chunks.insert((0, 0), chunk);
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        terrain.set_remote_block(IVec3::new(x, 0, z), 1, 0);
    }
    terrain.set_remote_block(IVec3::new(5, 1, 6), late::BREWING_STAND, 0);
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    let item = |id: u16, damage: u16| Kind::Item {
        id: id as i16,
        damage: damage as i16,
        count: 1,
    };
    let shown = [
        item(late::POTION, 8193),
        item(late::POTION, 8195),
        item(late::POTION, 16388),
        item(late::GLASS_BOTTLE, 0),
        Kind::Potion(16389),
        Kind::Potion(16386),
    ];
    for (at, kind) in shown.into_iter().enumerate() {
        let high = if matches!(kind, Kind::Potion(_)) {
            2.2
        } else {
            1.125
        };
        entities.apply(
            Update::Spawn {
                id: at as i32 + 1,
                kind,
                position: DVec3::new(6. + at as f64 * 0.8, high, 8.5),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 540)))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8.2, 3., 12.), Vec3::new(8.2, 1.4, 8.));
    let origin = camera.precise_position();
    let mut ambient = Ambient::default();
    ambient.advance(0., &terrain, origin);
    for (on, name) in [(false, "potions-flat"), (true, "potions-3d")] {
        crate::object_mesh::set_items_3d(on);
        let mesh = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), origin);
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        renderer
            .capture_image()?
            .save(dir.join(format!("{name}.png")))?;
    }
    crate::object_mesh::set_items_3d(false);
    renderer.replace_relative_entities(&Mesh::default(), origin);
    ambient.potion_broken(IVec3::new(8, 1, 8), 16389, 0);
    assert!(ambient.count() >= 100);
    let mut frames = Vec::new();
    for tick in 0..=12 {
        if matches!(tick, 1 | 5 | 12) {
            let mesh = ambient.build(&terrain, origin, camera.forward());
            renderer.replace_relative_particles(&mesh, origin);
            renderer.update_camera(&camera);
            let frame = renderer.capture_image()?;
            frame.save(dir.join(format!("potion-broken-{tick}.png")))?;
            frames.push(frame);
        }
        ambient.advance(0.05, &terrain, origin);
    }
    assert!(frames[0] != frames[1] && frames[1] != frames[2]);
    Ok(())
}
