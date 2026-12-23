//! The blocks of Beta 1.8 and Release 1.0 (`late`), in every state, and their items.

use super::*;
use crate::{block, late, terrain::Terrain};
use glam::{DVec3, IVec3, Vec3};

const FLOOR: i32 = 63;

/// A floor of stone under an open sky, lit in full.
fn ground() -> Terrain {
    let mut terrain = Terrain::empty();
    terrain.lighting.fancy = true;
    for cx in -1..3 {
        for cz in -1..3 {
            let mut chunk = crate::chunk::Chunk::new();
            Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
            terrain.chunks.insert((cx, cz), chunk);
        }
    }
    for x in -16..48 {
        for z in -16..48 {
            let id = if (x + z) & 1 == 0 { 1 } else { 42 };
            terrain.set_remote_block(IVec3::new(x, FLOOR, z), id, 0);
        }
    }
    terrain
}

type Place = (i32, i32, i32, u8, u8);

/// Each picture's name, its blocks above the floor, and where it is seen from and toward.
fn scenes() -> Vec<(&'static str, Vec<Place>, Vec3, Vec3)> {
    use late::*;
    let mut scenes = Vec::new();

    let mut stairs: Vec<Place> = Vec::new();
    for (row, id) in [BRICK_STAIR, STONE_BRICK_STAIR, NETHER_BRICK_STAIR]
        .into_iter()
        .enumerate()
    {
        stairs.extend((0..4).map(|meta| (meta * 2, 0, row as i32 * 2, id, meta as u8)));
    }
    for (x, (id, meta)) in [(44, 4), (44, 5), (43, 4), (43, 5)].into_iter().enumerate() {
        stairs.push((x as i32 * 2, 0, 6, id, meta));
    }
    scenes.push((
        "stairs-slabs",
        stairs,
        Vec3::new(3.5, 5., 13.),
        Vec3::new(3.5, 0., 3.),
    ));

    let mut fences: Vec<Place> = Vec::new();
    for (z, id) in [(0, NETHER_FENCE), (3, block::FENCE)] {
        // Alone; a corner; a run through a gate to a wall; a pumpkin is not joined.
        fences.extend([(0, 0, z, id, 0), (2, 0, z, id, 0), (3, 0, z, id, 0)]);
        fences.extend([(3, 0, z + 1, id, 0), (5, 0, z, id, 0)]);
        fences.extend([(6, 0, z, FENCE_GATE, 0), (7, 0, z, id, 0)]);
        fences.extend([(8, 0, z, STONE_BRICK, 0), (10, 0, z, id, 0)]);
        fences.push((11, 0, z, block::PUMPKIN, 0));
    }
    for meta in 0..8 {
        let place = (meta % 4 * 3, 0, 6 + meta / 4 * 2, FENCE_GATE, meta as u8);
        fences.push(place);
    }
    scenes.push((
        "fences-gates",
        fences,
        Vec3::new(5.5, 6., 14.5),
        Vec3::new(5.5, 0., 4.),
    ));

    let mut panes: Vec<Place> = Vec::new();
    for (z, id) in [(0, GLASS_PANE), (4, IRON_BARS)] {
        // Alone, a run, a cross, a corner, against glass and stone, and two high.
        panes.push((0, 0, z, id, 0));
        panes.extend([(2, 0, z, id, 0), (3, 0, z, id, 0), (4, 0, z, id, 0)]);
        panes.extend([(6, 0, z, id, 0), (7, 0, z, id, 0), (6, 0, z + 1, id, 0)]);
        panes.extend([(9, 0, z, block::STONE, 0), (10, 0, z, id, 0)]);
        panes.extend([(11, 0, z, block::GLASS, 0), (13, 0, z, id, 0)]);
        panes.extend([(14, 0, z, id, 0), (13, 1, z, id, 0), (14, 1, z, id, 0)]);
        panes.extend([(3, 0, z + 1, id, 0), (3, 0, z - 1, id, 0)]);
    }
    scenes.push((
        "panes-bars",
        panes.clone(),
        Vec3::new(7.5, 5., 14.),
        Vec3::new(7.5, 0., 3.),
    ));
    scenes.push((
        "panes-close",
        panes,
        Vec3::new(1.5, 2.5, 3.8),
        Vec3::new(3.5, 0.5, 0.5),
    ));

    let mut vines: Vec<Place> = Vec::new();
    // A pillar with vines on all four sides, and a roof with vines under it.
    for y in 0..3 {
        vines.push((2, y, 2, block::STONE, 0));
        vines.extend([
            (2, y, 1, VINE, 1),
            (2, y, 3, VINE, 4),
            (1, y, 2, VINE, 8),
            (3, y, 2, VINE, 2),
        ]);
    }
    for x in 6..9 {
        for z in 1..4 {
            vines.push((x, 3, z, block::STONE, 0));
            vines.push((x, 2, z, VINE, if x == 6 { 8 } else { 0 }));
        }
    }
    for x in 0..9 {
        for z in 5..8 {
            vines.push((x, -1, z, block::WATER_STILL, 0));
            if (x + z) % 2 == 0 {
                vines.push((x, 0, z, LILY_PAD, 0));
            }
        }
    }
    scenes.push((
        "vines-from-below",
        vines.clone(),
        Vec3::new(7.8, 0.5, 5.5),
        Vec3::new(7.4, 2.6, 2.),
    ));
    scenes.push((
        "vines-lily-pads",
        vines,
        Vec3::new(5., 3.2, 12.),
        Vec3::new(4.5, 0.6, 3.),
    ));

    let mut crops: Vec<Place> = Vec::new();
    for meta in 0..8 {
        crops.push((meta, -1, 0, block::FARMLAND, 7));
        crops.push((meta, 0, 0, MELON_STEM, meta as u8));
    }
    for (x, (dx, dz)) in [(-1, 0), (1, 0), (0, -1), (0, 1)].into_iter().enumerate() {
        let (x, z) = (x as i32 * 4 + 1, 4);
        crops.push((x, -1, z, block::FARMLAND, 7));
        let (stem, fruit) = if x < 8 {
            (MELON_STEM, MELON_BLOCK)
        } else {
            (PUMPKIN_STEM, block::PUMPKIN)
        };
        crops.push((x, 0, z, stem, 7));
        crops.push((x + dx, 0, z + dz, fruit, 0));
    }
    for meta in 0..4 {
        crops.push((9 + meta, -1, 0, block::SOULSAND, 0));
        crops.push((9 + meta, 0, 0, NETHER_WART, meta as u8));
    }
    scenes.push((
        "stems-wart",
        crops,
        Vec3::new(6.5, 3.6, 10.),
        Vec3::new(6.5, 0., 1.8),
    ));

    let mut cubes: Vec<Place> = Vec::new();
    for meta in 0..3 {
        cubes.push((meta * 2, 0, 0, SILVERFISH_STONE, meta as u8));
        cubes.push((6 + meta * 2, 0, 0, STONE_BRICK, meta as u8));
    }
    for (x, id) in [MELON_BLOCK, MYCELIUM, MYCELIUM, NETHER_BRICK, END_STONE]
        .into_iter()
        .enumerate()
    {
        cubes.push((x as i32 * 2, 0, 3, id, 0));
    }
    cubes.push((4, 1, 3, block::SNOW, 0));
    cubes.extend([(10, 0, 3, DRAGON_EGG, 0), (12, 0, 3, DRAGON_EGG, 0)]);
    scenes.push((
        "cubes",
        cubes,
        Vec3::new(6., 4., 10.),
        Vec3::new(6., 0., 1.5),
    ));

    let mut caps: Vec<Place> = Vec::new();
    for (row, id) in [BROWN_CAP, RED_CAP].into_iter().enumerate() {
        for meta in 0..16 {
            let place = (
                meta % 8 * 2,
                0,
                row as i32 * 5 + meta / 8 * 2,
                id,
                meta as u8,
            );
            caps.push(place);
        }
    }
    scenes.push((
        "caps",
        caps,
        Vec3::new(10., 7., 14.),
        Vec3::new(7.5, 0., 4.),
    ));

    let mut machines: Vec<Place> = Vec::new();
    for meta in 0..4 {
        machines.push((meta * 2, 0, 0, CAULDRON, meta as u8));
        machines.push((meta * 2, 0, 3, BREWING_STAND, [0, 1, 3, 7][meta as usize]));
    }
    machines.push((9, 0, 0, ENCHANTMENT_TABLE, 0));
    for meta in 0..8 {
        let place = (
            8 + meta % 4 * 2,
            0,
            3 + meta / 4 * 2,
            END_PORTAL_FRAME,
            meta as u8,
        );
        machines.push(place);
    }
    scenes.push((
        "machines",
        machines.clone(),
        Vec3::new(7.5, 4.5, 10.5),
        Vec3::new(7.5, 0., 1.5),
    ));
    scenes.push((
        "machines-above",
        machines.clone(),
        Vec3::new(3.5, 4.2, 3.2),
        Vec3::new(3.5, 0.4, 0.6),
    ));
    scenes.push((
        "machines-close",
        machines,
        Vec3::new(3.5, 2.2, 5.4),
        Vec3::new(3.5, 0.4, 1.5),
    ));

    let mut portal: Vec<Place> = Vec::new();
    for i in 0..3 {
        portal.extend([
            (1 + i, 0, 0, END_PORTAL_FRAME, 4),
            (1 + i, 0, 4, END_PORTAL_FRAME, 6),
            (0, 0, 1 + i, END_PORTAL_FRAME, 7),
            (4, 0, 1 + i, END_PORTAL_FRAME, 5),
        ]);
        portal.extend((0..3).map(|j| (1 + i, 0, 1 + j, END_PORTAL, 0)));
    }
    scenes.push((
        "end-portal",
        portal.clone(),
        Vec3::new(2.5, 4., 7.),
        Vec3::new(2.5, 0.5, 2.),
    ));
    scenes.push((
        "end-portal-moved",
        portal,
        Vec3::new(4.5, 3., 6.),
        Vec3::new(2.5, 0.5, 2.),
    ));
    scenes
}

fn folder(jar: bool) -> Result<std::path::PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/screenshots/world-rules/late-blocks")
        .join(if jar { "jar" } else { "no-jar" });
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Every new block in every state, in the world. With `OXIDE_RELEASE_JAR` as Release 1.0's
/// pictures have them, and without it as the stand-ins do.
#[test]
#[ignore = "GPU: captures every block of Beta 1.8 and Release 1.0 in the world"]
fn late_blocks_render_in_the_world() -> Result<()> {
    let _late = late::Opened::new(late::Groups::all());
    let dir = folder(crate::assets::late_textures::sheets().is_some())?;
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    let base = Vec3::new(0., (FLOOR + 1) as f32, 0.);
    for (name, places, eye, look) in scenes() {
        let mut terrain = ground();
        terrain.lighting.colors = Arc::new(atlas.colors.clone());
        for &(x, y, z, id, meta) in &places {
            terrain.set_remote_block(IVec3::new(x, FLOOR + 1 + y, z), id, meta);
        }
        for &key in terrain.chunks.keys() {
            renderer.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
        }
        let mut camera = Camera::new(&terrain);
        camera.look_at(base + eye, base + look);
        renderer.set_environment(&terrain, 6000, 0., base + eye);
        renderer.update_water(&camera);
        renderer.update_camera(&camera);
        let picture = renderer.capture_image()?;
        picture.save(dir.join(format!("world-{name}.png")))?;
        // The floor alone, to see that the scene is there at all.
        let bare = ground();
        for &key in bare.chunks.keys() {
            renderer.replace_chunk(key, &Mesh::build_chunk(&bare, key));
        }
        renderer.update_camera(&camera);
        assert!(renderer.capture_image()? != picture, "{name} draws nothing");
    }
    Ok(())
}

/// Every new block's item in a slot, in the hand and dropped.
#[test]
#[ignore = "GPU: captures every block of Beta 1.8 and Release 1.0 as an item"]
fn late_blocks_render_as_items() -> Result<()> {
    use crate::{
        entities::{Entities, Kind, Update},
        first_person::FirstPerson,
        hud::Hud,
        inventory::{Inventory, ItemStack},
    };
    let _late = late::Opened::new(late::Groups::all());
    let dir = folder(crate::assets::late_textures::sheets().is_some())?;
    let atlas = vanilla_test_atlas()?;
    let stack = |id: u16, damage: u16| ItemStack {
        id,
        count: 1,
        damage,
        enchants: Default::default(),
    };
    let shown: Vec<ItemStack> = (u16::from(late::SILVERFISH_STONE)..=u16::from(late::DRAGON_EGG))
        .filter(|&id| !crate::content::hidden(id))
        .flat_map(|id| (0..if id == 98 { 3 } else { 1 }).map(move |damage| (id, damage)))
        .chain([(44, 4), (44, 5), (44, 0), (85, 0), (67, 0)])
        .chain([(late::BREWING_STAND_ITEM, 0), (late::CAULDRON_ITEM, 0)])
        .map(|(id, damage)| stack(id, damage))
        .collect();
    let size = (960, 480);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    let terrain = ground();
    for &key in terrain.chunks.keys() {
        renderer.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
    }
    let mut camera = Camera::new(&terrain);
    let base = Vec3::new(8., (FLOOR + 1) as f32, 8.);
    camera.look_at(base + Vec3::new(0., 2.6, 5.), base + Vec3::new(0., 0.4, 0.));
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);

    let mut builder = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 4.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    builder.solid([0., 0., 240., 120.], [0.55; 3]);
    for (i, &item) in shown.iter().enumerate() {
        let (x, y) = (6. + (i % 10) as f32 * 23., 6. + (i / 10) as f32 * 26.);
        builder.item(item, x, y);
    }
    renderer.replace_ui(&builder.mesh, true);
    renderer
        .capture_image()?
        .save(dir.join("items-slots.png"))?;
    renderer.replace_ui(&Mesh::default(), false);

    // In the hand, one picture beside the other.
    let (across, wide, high) = (5, 384_u32, 216_u32);
    let rows = shown.len().div_ceil(across) as u32;
    let mut sheet = image::RgbaImage::new(wide * across as u32, high * rows);
    renderer.resize(wide, high);
    let mut hands = Vec::new();
    for (i, &item) in shown.iter().enumerate() {
        let mut inventory = Inventory::default();
        inventory.slots[36] = Some(item);
        let mut hand = FirstPerson::default();
        for _ in 0..20 {
            hand.advance(0.05, camera.position, false, inventory.held());
        }
        renderer.update_camera(&camera);
        renderer.update_overlay(
            &Hud::new(20),
            &inventory,
            &hand,
            &atlas.ui.glyph_widths,
            None,
            true,
        );
        let picture = renderer.capture_image()?;
        let (x, y) = ((i % across) as u32 * wide, (i / across) as u32 * high);
        image::imageops::replace(&mut sheet, &picture, x.into(), y.into());
        hands.push(picture);
    }
    sheet.save(dir.join("items-held.png"))?;
    // The two caps' items alone are the same picture: the pores.
    let alike = (hands.windows(2)).filter(|two| two[0] == two[1]).count();
    assert_eq!(alike, 1);

    // Dropped, in rows.
    renderer.resize(size.0, size.1);
    let start = std::time::Instant::now();
    let mut entities = Entities::default();
    for (i, item) in shown.iter().enumerate() {
        let (x, z) = ((i % 10) as f64 * 0.75 - 3.4, (i / 10) as f64 * 1.1 - 1.6);
        entities.apply(
            Update::Spawn {
                id: i as i32 + 1,
                kind: Kind::Item {
                    id: item.id as i16,
                    damage: item.damage as i16,
                    count: 1,
                },
                position: base.as_dvec3() + DVec3::new(x, 0.125, z),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            start,
        )?;
    }
    renderer.update_overlay(
        &Hud::new(20),
        &Inventory::default(),
        &FirstPerson::default(),
        &atlas.ui.glyph_widths,
        None,
        false,
    );
    renderer.replace_ui(&Mesh::default(), false);
    renderer.update_camera(&camera);
    let origin = camera.precise_position();
    let mesh = crate::entity_mesh::build_world(&entities, start, 0., Some(&terrain), origin);
    renderer.replace_relative_entities(&mesh, origin);
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(dir.join("items-dropped.png"))?;
    Ok(())
}
