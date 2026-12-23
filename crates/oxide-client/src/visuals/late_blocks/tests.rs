use super::*;
use crate::{chunk::Chunk, late, mesh};

const AT: IVec3 = IVec3::new(8, 64, 8);

fn built(blocks: &[(IVec3, u8, u8)]) -> Mesh {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    for &(pos, id, meta) in blocks {
        terrain.set_remote_block(pos, id, meta);
    }
    Mesh::build(&terrain)
}

fn tiles(mesh: &Mesh) -> Vec<u32> {
    let mut tiles: Vec<u32> = mesh.vertices.iter().map(|v| v.atlas_tile()).collect();
    tiles.sort_unstable();
    tiles.dedup();
    tiles
}

/// The least and the greatest corner of what is drawn, from the block's own corner.
fn extent(mesh: &Mesh) -> (Vec3, Vec3) {
    (mesh.vertices.iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), v| {
        let p = Vec3::from_array(v.position) - AT.as_vec3();
        (low.min(p), high.max(p))
    })
}

const PAGE: u32 = TERRAIN_PAGE as u32;

#[test]
fn every_late_block_is_drawn_in_every_state() {
    let _late = late::Opened::new(late::Groups::all());
    for id in SILVERFISH_STONE..=DRAGON_EGG {
        for meta in 0..16 {
            // A vine on no wall shows under a ceiling alone.
            if id == VINE && meta == 0 {
                continue;
            }
            let mesh = built(&[(AT, id, meta)]);
            assert!(!mesh.indices.is_empty(), "{id}:{meta}");
            let (low, high) = extent(&mesh);
            assert!(
                low.min_element() >= -0.07 && high.max_element() <= 1.02,
                "{id}:{meta}"
            );
        }
    }
}

#[test]
fn late_blocks_are_not_drawn_in_other_worlds() {
    let _held = crate::content::Installing::new(Default::default());
    for id in SILVERFISH_STONE..=DRAGON_EGG {
        assert!(!append(
            &mut Mesh::default(),
            &Terrain::empty(),
            &mut ColumnClimate::default(),
            AT,
            id,
            0
        ));
        assert!(built(&[(AT, id, 0)]).indices.is_empty(), "{id}");
    }
    // Beta's slabs have four kinds there, whatever their metadata.
    assert_eq!(mesh::material(block::SLAB, 5, &FACES[2]).0, 176);
}

#[test]
fn late_stand_shows_a_bottle_for_each_bit() {
    let _late = late::Opened::new(late::Groups::all());
    // The half of the picture with a bottle is its left, which only an arm with one has.
    let left = |meta| {
        (built(&[(AT, BREWING_STAND, meta)]).vertices.iter())
            .filter(|v| v.atlas_tile() == PAGE + 157 && v.uv[0] == 0.)
            .count()
    };
    for (meta, bottles) in [(0, 0), (1, 1), (5, 2), (7, 3)] {
        // Two corners of each of an arm's two sides.
        assert_eq!(left(meta), bottles * 4, "{meta}");
    }
}

#[test]
fn late_cauldron_fills_with_its_metadata() {
    let _late = late::Opened::new(late::Groups::all());
    let level = |meta| {
        (built(&[(AT, CAULDRON, meta)]).vertices.iter())
            .find(|v| v.atlas_tile() == 205)
            .map(|v| (v.position[1] - 64.) * 16.)
    };
    assert_eq!(
        [0, 1, 2, 3].map(level),
        [None, Some(9.), Some(12.), Some(15.)]
    );
}

#[test]
fn late_stems_bend_to_their_own_fruit_once_grown() {
    let _late = late::Opened::new(late::Groups::all());
    let bent = |id, meta, fruit| {
        let blocks = [(AT, id, meta), (AT + IVec3::X, fruit, 0)];
        tiles(&built(&blocks)).contains(&(PAGE + 127))
    };
    assert!(bent(MELON_STEM, 7, MELON_BLOCK) && bent(PUMPKIN_STEM, 7, block::PUMPKIN));
    assert!(!bent(MELON_STEM, 6, MELON_BLOCK) && !bent(MELON_STEM, 7, block::PUMPKIN));
    // From green to yellow, and higher with every step.
    assert_eq!(color(MELON_STEM, 0), crate::biome::rgb(0x00FF00));
    assert_eq!(color(MELON_STEM, 7), crate::biome::rgb(0xE0C71C));
    for meta in 0..8 {
        let (_, high) = extent(&built(&[(AT, MELON_STEM, meta)]));
        assert!((high.y - f32::from(meta * 2 + 2) / 16.).abs() < 1e-4);
    }
}

#[test]
fn late_eye_and_portal_are_drawn() {
    let _late = late::Opened::new(late::Groups::all());
    let eye = |meta| tiles(&built(&[(AT, END_PORTAL_FRAME, meta)])).contains(&(PAGE + 174));
    assert!(!eye(3) && eye(7));
    let portal = built(&[(AT, END_PORTAL, 0)]);
    assert!(portal.vertices.iter().all(|v| v.mode == PORTAL_MODE));
}

#[test]
fn late_mycelium_is_snowy_under_snow_and_caps_have_faces() {
    let _late = late::Opened::new(late::Groups::all());
    let bare = tiles(&built(&[(AT, MYCELIUM, 0)]));
    assert_eq!(bare, [PAGE + 2, PAGE + 77, PAGE + 78]);
    let snowy = tiles(&built(&[
        (AT, MYCELIUM, 0),
        (AT + IVec3::Y, block::SNOW, 0),
    ]));
    assert!(snowy.contains(&68) && !snowy.contains(&(PAGE + 77)));
    let stem = tiles(&built(&[(AT, RED_CAP, 10)]));
    assert_eq!(stem, [PAGE + 141, PAGE + 142]);
    assert_eq!(tiles(&built(&[(AT, RED_CAP, 14)])), [PAGE + 125]);
}

/// Whole cubes of these are merged as Beta's are, and look the same merged.
#[test]
fn late_cubes_are_meshed_greedily() {
    let _late = late::Opened::new(late::Groups::all());
    let mut terrain = Terrain::empty();
    let mut chunk = Chunk::new();
    std::sync::Arc::make_mut(&mut chunk)
        .sky_light
        .inner
        .fill(255);
    terrain.chunks.insert((0, 0), chunk);
    let mut row = |id: u8, greedy: bool| {
        for x in 4..12 {
            terrain.set_remote_block(IVec3::new(x, 64, 8), id, 0);
        }
        terrain.lighting.greedy = greedy;
        Mesh::build(&terrain).vertices.len()
    };
    assert_eq!(row(NETHER_BRICK, true), row(block::BRICK, true));
    assert_eq!(row(NETHER_BRICK, false), (8 * 4 + 2) * 4);
    assert!(row(NETHER_BRICK, true) < row(NETHER_BRICK, false));
}

#[test]
fn late_items_are_drawn_flat_or_as_blocks() {
    let _late = late::Opened::new(late::Groups::all());
    for (id, solid) in [
        (STONE_BRICK, true),
        (FENCE_GATE, true),
        (NETHER_FENCE, true),
        (BRICK_STAIR, true),
        (DRAGON_EGG, true),
        (ENCHANTMENT_TABLE, true),
        (GLASS_PANE, false),
        (IRON_BARS, false),
        (VINE, false),
        (LILY_PAD, false),
        (END_PORTAL_FRAME, false),
    ] {
        assert_eq!(crate::special_blocks::item_in_3d(id), solid, "{id}");
    }
    assert!(item_tint(VINE.into()).is_some() && item_tint(GLASS_PANE.into()).is_none());
    // The slab's own kinds, whichever world asked for a slab's mesh first.
    let slab = |meta| crate::special_blocks::inventory_shape(block::SLAB, meta).unwrap();
    assert_eq!(slab(5).vertices[0].tile, PAGE + 54);
    let names = [4, 5].map(|damage| {
        crate::item_names::name(crate::inventory::ItemStack {
            id: 44,
            count: 1,
            damage,
            enchants: Default::default(),
        })
    });
    assert_eq!(names, [Some("Bricks Slab"), Some("Stone Bricks Slab")]);
    assert_eq!(late::slabs().collect::<Vec<_>>(), [4, 5]);
    late::open(Some(late::Groups::default()));
    assert_eq!(late::slabs().count(), 0);
    assert_eq!(slab(1).vertices[0].tile, 192);
}

#[test]
fn late_tiles_have_a_beta_tile_for_the_far_land() {
    let _late = late::Opened::new(late::Groups::all());
    // None of the cubes is drawn there as plain stone.
    for id in [
        STONE_BRICK,
        BROWN_CAP,
        RED_CAP,
        MELON_BLOCK,
        MYCELIUM,
        NETHER_BRICK,
        END_STONE,
        BRICK_STAIR,
    ] {
        for meta in 0..16 {
            for face in &FACES {
                let (tile, ..) = mesh::material(id, meta, face);
                assert_ne!(far_tile(tile), 1, "{id}:{meta}");
            }
        }
    }
    assert_eq!(far_tile(TERRAIN_PAGE + 7), 7);
    assert_eq!(far_tile(176), 176);
}

#[test]
fn late_blocks_sound_as_what_they_are_made_of() {
    use crate::sound_rules::{BlockEvent, block as sound, placement};
    let at = glam::DVec3::ZERO;
    let name = |id, event| sound(id, event, at).map(|sound| sound.name.to_string());
    let opened = late::Opened::new(late::Groups::all());
    for (id, step, broken) in [
        (GLASS_PANE, "step.stone", "random.glass"),
        (END_PORTAL_FRAME, "step.stone", "random.glass"),
        (FENCE_GATE, "step.wood", "step.wood"),
        (VINE, "step.grass", "step.grass"),
        (NETHER_BRICK, "step.stone", "step.stone"),
    ] {
        assert_eq!(name(id, BlockEvent::Step).as_deref(), Some(step));
        assert_eq!(name(id, BlockEvent::Break).as_deref(), Some(broken));
    }
    assert!(placement(CAULDRON_ITEM, CAULDRON, at).is_some());
    drop(opened);
    let _held = crate::content::Installing::new(Default::default());
    assert!(name(GLASS_PANE, BlockEvent::Break).is_none());
}

/// Debris is drawn from the block's own picture, in its own colour, and falls.
#[test]
fn late_debris_has_the_blocks_picture() {
    let _late = late::Opened::new(late::Groups::all());
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), Chunk::new());
    for (state, tile) in [((NETHER_BRICK, 0), 224), ((block::SLAB, 5), 54)] {
        let mut ambient = crate::ambient_particles::Ambient::default();
        let hit = crate::targeting::BlockHit {
            pos: AT,
            face: 1,
            state,
            bounds: Default::default(),
            distance: 0.,
        };
        ambient.block_debris(hit, true, &terrain);
        let mesh = ambient.build(&terrain, AT.as_dvec3(), Vec3::NEG_Z);
        assert!(!mesh.vertices.is_empty());
        let rows = crate::assets::ATLAS_ROWS as f32;
        for v in &mesh.vertices {
            let place = ((v.uv[1] * rows) as u16, (v.uv[0] * 16.) as u16);
            assert_eq!(place.0 * 16 + place.1, TERRAIN_PAGE + tile);
        }
    }
}
