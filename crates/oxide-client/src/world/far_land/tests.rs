use super::{
    columns::{MOST, PLANT, WATER},
    mesh::{Cells, IS_CURTAIN, LodVertex},
    *,
};
use crate::block;

const SPEC: LodSpec = LodSpec {
    distance: 1024.,
    detail: 1.,
    loaded: 0,
};

fn land() -> Land {
    Land {
        generator: Generator::new(173),
        colors: Arc::default(),
        level: None,
    }
}

/// A chunk of stone up to `height(x, z)`, with grass on top.
fn chunk(height: impl Fn(i32, i32) -> i32) -> Arc<Chunk> {
    let mut chunk = Chunk::new();
    let blocks = Arc::make_mut(&mut chunk);
    for x in 0..16 {
        for z in 0..16 {
            let top = height(x, z);
            for y in 0..top {
                let id = if y == top - 1 {
                    block::GRASS
                } else {
                    block::STONE
                };
                blocks.set_block(IVec3::new(x, y, z), id, 0);
            }
        }
    }
    chunk
}

/// Runs `f` on a thread with the stack populate's springs need.
fn with_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, f)
            .unwrap()
            .join()
            .unwrap()
    })
}

#[test]
fn the_tiles_chosen_cover_the_land_once_and_are_finer_nearby() {
    let (x, z) = (1234.5, -987.25);
    let tiles = select(SPEC, x, z, None);
    for (i, a) in tiles.iter().enumerate() {
        assert!(a.distance(x, z) <= 1024.);
        for b in &tiles[i + 1..] {
            assert!(!a.overlaps(*b), "{a:?} and {b:?} share land");
        }
    }
    let holding = |bx: i32, bz: i32| {
        tiles.iter().copied().find(|tile| {
            let (min_x, min_z) = tile.origin();
            (min_x..min_x + tile.side()).contains(&bx) && (min_z..min_z + tile.side()).contains(&bz)
        })
    };
    // Block by block out to 512 blocks, and in cells of two beyond.
    for (dx, dz, level) in [
        (0, 0, 0),
        (60, 70, 0),
        (-200, 130, 0),
        (300, -300, 0),
        (0, 440, 0),
        (0, 900, 1),
        (-700, 0, 1),
        (500, -500, 1),
    ] {
        let tile = holding(1234 + dx, -988 + dz).expect("a tile holds the block");
        assert_eq!(tile.level, level, "{dx}, {dz}");
    }
    // Twice the land has cells of four at its edge; more detail reaches further.
    let farther = select(
        LodSpec {
            distance: 2048.,
            ..SPEC
        },
        x,
        z,
        None,
    );
    assert!(farther.iter().any(|tile| tile.level == 2));
    assert!(farther.iter().all(|tile| tile.level <= 2));
    let finer = select(LodSpec { detail: 2., ..SPEC }, x, z, None);
    assert!(finer.len() > tiles.len());
    assert!(finer.iter().all(|tile| tile.level == 0));
    let coarser = select(
        LodSpec {
            detail: 0.25,
            ..SPEC
        },
        x,
        z,
        None,
    );
    assert!(coarser.len() < tiles.len() / 4);
    assert!(coarser.iter().any(|tile| tile.level == 3));
}

#[test]
fn a_tile_overlaps_itself_its_parents_and_its_children_only() {
    let tile = TileKey {
        level: 2,
        x: -3,
        z: 5,
    };
    assert!(tile.overlaps(tile));
    for child in tile.children() {
        assert!(tile.overlaps(child) && child.overlaps(tile));
        assert_eq!(child.ancestor(2), tile);
    }
    assert!(!tile.overlaps(TileKey {
        level: 2,
        x: -2,
        z: 5
    }));
    assert!(!tile.overlaps(TileKey {
        level: 1,
        x: -4,
        z: 10
    }));
    assert_eq!(tile.origin(), (-768, 1280));
    // The chunks it reads are its own and the ring of cells about it.
    assert_eq!(tile.chunks(), [(-49, -32), (79, 96)]);
    assert!(tile.reads((-48, 80)) && tile.reads((-49, 80)) && tile.reads((-33, 95)));
    assert!(tile.reads((-32, 96)) && !tile.reads((-50, 80)) && !tile.reads((-31, 80)));
}

#[test]
fn a_chunk_is_read_as_the_layers_that_stand_in_its_columns() {
    let mut chunk = chunk(|x, _| if x < 8 { 64 } else { 70 });
    let blocks = Arc::make_mut(&mut chunk);
    // A torch is looked through; a flower, water, leaves and snow are not.
    blocks.set_block(IVec3::new(0, 64, 0), block::POPPY, 0);
    blocks.set_block(IVec3::new(1, 64, 0), block::TORCH, 5);
    blocks.set_block(IVec3::new(2, 64, 0), block::WATER_STILL, 0);
    blocks.set_block(IVec3::new(3, 64, 0), block::WATER_STILL, 0);
    blocks.set_block(IVec3::new(3, 65, 0), block::ICE, 0);
    blocks.set_block(IVec3::new(4, 64, 0), block::SNOW, 0);
    blocks.set_block(IVec3::new(4, 62, 0), block::DIRT, 0);
    // A spruce: its trunk at (5, 5), and beside it three tiers of leaves with air between.
    for y in 64..72 {
        blocks.set_block(IVec3::new(5, y, 5), block::LOG, 1);
    }
    blocks.set_block(IVec3::new(5, 72, 5), block::LEAVES, 1);
    for y in [66, 68, 71] {
        blocks.set_block(IVec3::new(5, y, 6), block::LEAVES, 1);
    }
    // A cave deep under a hill is not air under a ledge; a floating hill's is.
    for y in 20..24 {
        blocks.set_block(IVec3::new(12, y, 3), 0, 0);
    }
    for y in 30..50 {
        blocks.set_block(IVec3::new(13, y, 3), 0, 0);
    }
    let land = land();
    let lod = ChunkLod::read(&chunk, 0, 0, &land);
    let (grass_tint, _) = land.tints(6, 6);
    let spans = |x: i32, z: i32| -> Vec<(u8, u8)> {
        let column = lod.column(0, x, z);
        column.iter().map(|l| (l.bottom, l.height)).collect()
    };
    // Grass on stone: its top, a grass block's side, and stone under it.
    let [grass] = *lod.column(0, 7, 7) else {
        panic!("the ground is one layer");
    };
    assert_eq!((grass.bottom, grass.height, grass.flags), (0, 64, 0));
    assert_eq!((grass.top, grass.tint), (tiles::GRASS, bytes(grass_tint)));
    assert_eq!(
        [grass.side(0), grass.side(1), grass.side(40), grass.deep],
        [tiles::GRASS_SIDE, tiles::STONE, tiles::STONE, tiles::STONE]
    );
    assert_eq!(lod.column(0, 1, 0), [grass]);
    // A flower stands on it.
    let [flower, under] = *lod.column(0, 0, 0) else {
        panic!("a flower and the ground");
    };
    assert_eq!(under, grass);
    assert!(flower.is(PLANT) && (flower.bottom, flower.height, flower.top) == (64, 65, 12));
    // Water, with the grass it lies on showing through it; and under ice the same, not the
    // water, which is not drawn there.
    let [water] = *lod.column(0, 2, 0) else {
        panic!("water is all there is of its column");
    };
    assert!(water.is(WATER) && (water.height, water.top) == (65, tiles::WATER));
    assert_eq!((water.depth, water.bed), (1, tiles::GRASS));
    let [ice] = *lod.column(0, 3, 0) else {
        panic!("ice is all there is of its column");
    };
    assert!(ice.is(WATER) && (ice.height, ice.top) == (66, tiles::ICE));
    assert_eq!((ice.depth, ice.bed), (2, tiles::GRASS));
    // A layer of snow is a cover on the block under it: no higher, with a snowy side,
    // and the dirt and the stone under that.
    let [snow] = *lod.column(0, 4, 0) else {
        panic!("snow is part of the ground");
    };
    assert_eq!((snow.height, snow.top), (64, tiles::SNOW));
    assert_eq!(
        snow.bands,
        [[tiles::SNOWY_SIDE, 1], [tiles::DIRT, 1], [tiles::STONE, 23]]
    );
    // Every tier of the spruce has the air under it: none of them reaches the ground.
    assert_eq!(spans(5, 6), [(71, 72), (68, 69), (66, 67), (0, 64)]);
    assert!(
        lod.column(0, 5, 6)[..3]
            .iter()
            .all(|tier| tier.top == tiles::PINE_LEAVES && tier.tint == bytes(rgb(PINE)))
    );
    // The trunk goes down to the ground, which is a layer of its own.
    assert_eq!(spans(5, 5), [(64, 73), (0, 64)]);
    assert_eq!(
        lod.column(0, 5, 5)[0].bands[..2],
        [[tiles::PINE_LEAVES, 1], [116, 8]]
    );
    assert_eq!(spans(12, 3), [(0, 70)]);
    assert_eq!(spans(13, 3), [(50, 70), (0, 30)]);
    // Coarser cells take after most of their blocks, not the one that stands out, and have
    // no flowers.
    assert_eq!(lod.column(1, 6, 6), [grass]);
    assert!(lod.column(1, 0, 0).iter().all(|layer| !layer.is(PLANT)));
    assert_eq!(lod.column(3, 0, 0)[0].height, 64);
    assert_eq!(lod.column(3, 8, 0)[0].height, 70);
    // Coordinates are the world's: only their place in the chunk counts.
    assert_eq!(lod.column(0, 16 + 12, -16 + 3)[0].height, 70);
}

#[test]
fn a_chunk_the_game_had_is_kept_over_one_generated() {
    let land = land();
    let store = Store::default();
    let flat = ChunkLod::read(&chunk(|_, _| 64), 0, 0, &land);
    let high = ChunkLod::read(&chunk(|_, _| 90), 0, 0, &land);
    // Generated, then seen as the same: no change to what shows.
    assert!(store.put((0, 0), flat.clone(), false));
    assert!(!store.put((0, 0), flat.clone(), false));
    assert!(!store.put((0, 0), flat.clone(), true));
    // Seen otherwise: kept. Generated again: not.
    assert!(store.put((0, 0), high.clone(), true));
    assert!(!store.put((0, 0), flat, false));
    assert!(*store.lock().kept[&(0, 0)].lod == high);
}

/// A tile of the same column everywhere, but where `other` says what else there is.
fn cells(usual: &[Layer], other: &[((i32, i32), &[Layer])]) -> Cells {
    let mut cells = Cells::new();
    for x in -1..=TILE {
        for z in -1..=TILE {
            let here = other.iter().find(|(at, _)| *at == (x, z));
            cells.push(here.map_or(usual, |(_, column)| column));
        }
    }
    cells
}

/// The faces of a tile that look one way, as their corners.
fn looking(mesh: &TileMesh, way: u8) -> Vec<[LodVertex; 4]> {
    let way = usize::from(way);
    mesh.faces[mesh.starts[way] as usize..mesh.starts[way + 1] as usize]
        .iter()
        .map(|face| face.corners())
        .collect()
}

/// From what height up to what a face goes.
fn reach(face: &[LodVertex]) -> (f32, f32) {
    let ys = face.iter().map(|v| v.height());
    (
        ys.clone().fold(f32::MAX, f32::min),
        ys.fold(f32::MIN, f32::max),
    )
}

const AROUND: [u8; 4] = [NORTH, WEST, EAST, SOUTH];

#[test]
fn a_tile_is_a_top_for_like_cells_and_a_side_where_one_stands_clear() {
    let key = TileKey {
        level: 1,
        x: 0,
        z: 0,
    };
    let tint = [101, 198, 48];
    let soil = [(tiles::GRASS_SIDE, 1), (tiles::DIRT, 3)];
    let ground = |height| Layer::stacked((0, height), tiles::GRASS, tint, &soil, tiles::STONE);
    let flat = [ground(64)];
    let mesh = tile_mesh(key, &cells(&flat, &[]), true, true);
    // One top for the whole tile, and a skirt along each of its four edges: a grass block's
    // side and the dirt under it, each one face from end to end.
    assert_eq!(mesh.faces.len(), 1 + 4 * 2);
    assert_eq!(mesh.heights, (60., 64.));
    let [top] = looking(&mesh, UP)[..] else {
        panic!("one top");
    };
    assert!(top.iter().all(|v| v.height() == 64.
        && v.tint == [101, 198, 48, 0]
        && v.info == [tiles::GRASS, 255, UP, 0]));
    let far = top.iter().map(|v| v.position[0].max(v.position[1])).max();
    assert_eq!(far, Some(TILE as u8));
    // One cell stands 6 higher: its own top, and on each of its four sides a grass block's
    // side, three of dirt and two of stone.
    let high = [ground(70)];
    let mesh = tile_mesh(key, &cells(&flat, &[((10, 10), &high)]), true, true);
    for (way, shade) in AROUND.into_iter().zip([204, 153, 153, 204]) {
        let mut faces = looking(&mesh, way);
        faces.retain(|face| reach(face).0 >= 64.);
        let seen: Vec<_> = faces.iter().map(|f| (reach(f), f[0].info[0])).collect();
        assert_eq!(
            seen,
            [
                ((64., 66.), tiles::STONE),
                ((66., 69.), tiles::DIRT),
                ((69., 70.), tiles::GRASS_SIDE)
            ],
            "{way}"
        );
        // East and west are darker than north and south, as a block's are.
        assert!(
            faces
                .iter()
                .flat_map(|f| f.iter())
                .all(|v| v.info[1] == shade)
        );
        assert!(faces[0].iter().all(|v| v.tint == [255, 255, 255, 0]));
        assert!(faces[2].iter().all(|v| v.tint == [101, 198, 48, 0]));
    }
    // Each is turned the way it is kept as looking.
    for way in [NORTH, WEST, UP, EAST, SOUTH] {
        for face in looking(&mesh, way) {
            assert!(face.iter().all(|v| v.info[2] == way));
            let at = |i: usize| {
                let [x, z, ..] = face[i].position;
                glam::Vec3::new(f32::from(x), face[i].height(), f32::from(z))
            };
            let normal = (at(1) - at(0)).cross(at(2) - at(0)).normalize();
            let looks = match way {
                NORTH => glam::Vec3::NEG_Z,
                WEST => glam::Vec3::NEG_X,
                UP => glam::Vec3::Y,
                EAST => glam::Vec3::X,
                _ => glam::Vec3::Z,
            };
            assert!(normal.abs_diff_eq(looks, 1e-4), "{way}: {normal}");
        }
    }
    assert_eq!(mesh.starts[FACINGS] as usize, mesh.faces.len());
    // Nothing where there is nothing.
    let mesh = tile_mesh(key, &cells(&[], &[]), true, true);
    assert!(mesh.faces.is_empty() && mesh.heights == (0., 0.));
}

#[test]
fn every_tier_of_a_spruce_is_drawn_with_the_air_under_it() {
    let key = TileKey {
        level: 1,
        x: 0,
        z: 0,
    };
    let ground = Layer::stacked((0, 64), tiles::GRASS, WHITE, &[], tiles::STONE);
    let tier = |bottom| {
        let leaves = [(tiles::PINE_LEAVES, 1)];
        let span = (bottom, bottom + 1);
        Layer::stacked(
            span,
            tiles::PINE_LEAVES,
            [20, 89, 20],
            &leaves,
            tiles::PINE_LEAVES,
        )
    };
    let spruce = [tier(71), tier(68), tier(66), ground];
    let both: [((i32, i32), &[Layer]); 2] = [((10, 10), &spruce), ((10, 11), &spruce)];
    let mesh = tile_mesh(key, &cells(&[ground], &both), true, true);
    // What was seen before: one wall of leaves from the second tier to the ground.
    for way in AROUND {
        let mut seen: Vec<_> = looking(&mesh, way)
            .iter()
            .filter(|face| face[0].info[0] == tiles::PINE_LEAVES)
            .map(|face| reach(face))
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Two columns side by side are one face across, with none between them.
        assert_eq!(seen, [(66., 67.), (68., 69.), (71., 72.)], "{way}");
    }
    let under: Vec<f32> = looking(&mesh, DOWN).iter().map(|f| reach(f).0).collect();
    assert_eq!(under, [66., 68., 71.]);
    // Under Fast graphics the leaves are the tile after.
    let fast = tile_mesh(key, &cells(&[ground], &both), false, true);
    assert_eq!(fast.faces.len(), mesh.faces.len());
    assert!(
        looking(&fast, DOWN)[0]
            .iter()
            .all(|v| v.info[0] == tiles::PINE_LEAVES + 1)
    );
    // Where a trunk stands on the ground neither's face there is drawn.
    let log = Layer::stacked((64, 70), 21, WHITE, &[(116, 6)], 116);
    let trunk: [((i32, i32), &[Layer]); 1] = [((10, 10), &[log, ground])];
    let mesh = tile_mesh(key, &cells(&[ground], &trunk), true, true);
    assert!(looking(&mesh, DOWN).is_empty());
    assert!(looking(&mesh, UP).iter().all(|face| {
        let [x, z] = [0, 1].map(|axis| face.iter().map(move |v| v.position[axis]));
        let over = |mut at: Box<dyn Iterator<Item = u8>>| {
            let first = at.next().unwrap();
            let (least, most) = at.fold((first, first), |(a, b), v| (a.min(v), b.max(v)));
            least <= 10 && most >= 11
        };
        reach(face).0 != 64. || !(over(Box::new(x)) && over(Box::new(z)))
    }));
}

#[test]
fn blocks_are_darker_where_they_meet_if_lighting_is_smooth() {
    let key = TileKey {
        level: 0,
        x: 0,
        z: 0,
    };
    let ground = |height| Layer::stacked((0, height), tiles::STONE, WHITE, &[], tiles::STONE);
    let (low, high) = ([ground(64)], [ground(66)]);
    let step = cells(&low, &[((10, 10), &high)]);
    let mesh = tile_mesh(key, &step, true, true);
    // The cell east of the block: its two western corners touch it, by a side (and, with
    // nothing else there, only that): one in four of the blocks that meet there.
    let dark = (0.7625_f32 * 255.) as u8;
    let beside = looking(&mesh, UP)
        .into_iter()
        .find(|face| face[0].position[..2] == [11, 10])
        .expect("its shade is its own, so it is a face of its own");
    assert_eq!(
        [0, 1, 2, 3].map(|i| beside[i].info[1]),
        [dark, dark, 255, 255]
    );
    // The block's own side is dark along the ground and not over it.
    let east: Vec<_> = looking(&mesh, EAST)
        .into_iter()
        .filter(|face| face[0].position[0] == 11)
        .collect();
    assert_eq!(
        east.iter().map(|f| reach(f)).collect::<Vec<_>>(),
        [(64., 65.), (65., 66.)]
    );
    assert!(east[0][0].info[1] < east[0][2].info[1]);
    assert!(east[1].iter().all(|v| v.info[1] == 153));
    // Not so without smooth lighting, nor far off.
    let flat = tile_mesh(key, &step, true, false);
    let coarse = tile_mesh(TileKey { level: 1, ..key }, &step, true, true);
    for mesh in [&flat, &coarse] {
        assert!(
            looking(mesh, UP)
                .iter()
                .all(|f| f.iter().all(|v| v.info[1] == 255))
        );
    }
}

/// Through the water or ice of a chunk drawn in full, what is under the far land beside it
/// is seen: without anything there it would be the sky.
#[test]
fn what_is_under_the_surface_is_closed_where_chunks_meet() {
    let key = TileKey {
        level: 0,
        x: 0,
        z: 0,
    };
    let ninth = 1. / 9.;
    let curtains = |cells: &Cells| {
        let mesh = tile_mesh(key, cells, true, true);
        let faces: Vec<Vec<LodVertex>> = looking(&mesh, CURTAINS)
            .iter()
            .map(|f| f.to_vec())
            .collect();
        assert!(faces.iter().flatten().all(|v| v.info[3] == IS_CURTAIN));
        // Only where chunks meet: every sixteen cells, along one axis or the other.
        for face in &faces {
            let axis = usize::from(matches!(face[0].info[2], NORTH | SOUTH));
            assert!(face.iter().all(|v| v.position[axis] % 16 == 0));
        }
        faces
    };
    let sea = [Layer::sea(64, 50, tiles::SAND)];
    let shallow = [Layer::sea(64, 62, tiles::SAND)];
    let ice = [Layer::ice(64, 50, tiles::SAND)];
    let shore = [Layer::stacked(
        (0, 66),
        tiles::GRASS,
        WHITE,
        &[],
        tiles::DIRT,
    )];
    for water in [&sea, &shallow, &ice] {
        // From the bottom of the world to the surface, along every edge of every chunk.
        let faces = curtains(&cells(water, &[]));
        assert_eq!(faces.len(), 4 * 4);
        for face in &faces {
            let (low, high) = reach(face);
            assert!(low == 0. && (high - (64. - ninth)).abs() < 1e-3);
            // It is the bed, as dark as the water over it leaves it.
            let light = crate::lighting::brightness(15 - 3 * water[0].depth, 0);
            assert!(
                face.iter()
                    .all(|v| v.info[0] == water[0].bed && v.info[1] == (light * 255.) as u8)
            );
        }
    }
    // Beside their water, land goes down under it, darker by the block, with no gap.
    let mut mixed = Cells::new();
    for x in -1..=TILE {
        for _ in -1..=TILE {
            mixed.push(if x < 16 { &shore } else { &sea });
        }
    }
    let mut east: Vec<_> = curtains(&mixed)
        .into_iter()
        .filter(|face| face[0].info[2] == EAST && face[0].position[0] == 16)
        .collect();
    east.sort_by(|a, b| reach(a).0.total_cmp(&reach(b).0));
    assert_eq!(reach(&east[0]).0, 0.);
    assert!(
        east.windows(2)
            .all(|pair| reach(&pair[0]).1 == reach(&pair[1]).0)
    );
    assert!(
        east.windows(2)
            .all(|pair| pair[0][0].info[1] <= pair[1][0].info[1])
    );
    assert_eq!(reach(east.last().unwrap()).1, 63.);
    // The block at the surface is the land's own side: from there up.
    let mesh = tile_mesh(key, &mixed, true, true);
    let low = looking(&mesh, EAST)
        .into_iter()
        .filter(|face| face[0].position[0] == 16)
        .map(|face| reach(&face).0)
        .fold(f32::MAX, f32::min);
    assert_eq!(low, 63.);
    // Farther off no chunk is drawn in full, and there are none.
    let far = tile_mesh(TileKey { level: 1, ..key }, &cells(&sea, &[]), true, true);
    assert!(looking(&far, CURTAINS).is_empty());
}

#[test]
fn zoomed_in_the_land_looked_at_is_as_fine_as_if_it_were_near() {
    let spec = LodSpec {
        distance: 2048.,
        ..SPEC
    };
    let (x, z) = (100., -40.);
    let east = glam::Vec3::X;
    assert_eq!(Zoom::new(1., east, 1.2), None);
    let zoom = Zoom::new(10., east, 0.2);
    let plain = select(spec, x, z, None);
    let zoomed = select(spec, x, z, zoom);
    // Still all of the land, once.
    let area = |tiles: &[TileKey]| {
        tiles
            .iter()
            .map(|t| i64::from(t.side()).pow(2))
            .sum::<i64>()
    };
    for (i, a) in zoomed.iter().enumerate() {
        assert!(zoomed[i + 1..].iter().all(|b| !a.overlaps(*b)));
    }
    assert!((area(&plain) - area(&zoomed)).abs() < area(&plain) / 20);
    let over = |tiles: &[TileKey], bx: i32, bz: i32| {
        let holds = |tile: &&TileKey| {
            let (least_x, least_z) = tile.origin();
            (least_x..least_x + tile.side()).contains(&bx)
                && (least_z..least_z + tile.side()).contains(&bz)
        };
        tiles.iter().find(holds).expect("a tile").level
    };
    for (ahead, coarse) in [(700, 1), (1500, 2), (2000, 2)] {
        assert_eq!(over(&plain, 100 + ahead, -40), coarse);
        assert_eq!(over(&zoomed, 100 + ahead, -40), 0, "{ahead} ahead");
        assert_eq!(over(&zoomed, 100 - ahead, -40), coarse, "{ahead} behind");
    }
    // Looking a hair aside asks for nothing new; looking away does.
    let zoom = zoom.unwrap();
    let aside =
        |angle: f32| Zoom::new(10., glam::Vec3::new(angle.cos(), 0., angle.sin()), 0.2).unwrap();
    assert!(zoom.will_do(aside(0.01)) && !zoom.will_do(aside(0.1)));
    assert!(aside(3.13).will_do(aside(-3.14)));
    // Straight down it is all around.
    assert_eq!(
        Zoom::new(4., glam::Vec3::NEG_Y, 0.2).unwrap().within,
        std::f64::consts::PI
    );
}

#[test]
fn the_grids_height_is_the_height_the_generator_gives_the_land() {
    let generator = Generator::new(173);
    let (mut close, mut total, mut worst) = (0, 0, 0_f32);
    for (cx, cz) in [(0, 0), (5, -3), (-12, 9), (40, 40), (-33, 2), (7, 61)] {
        let chunk = generator.chunk(cx, cz);
        for i in 0..4 {
            for k in 0..4 {
                let (x, z) = (i * 4, k * 4);
                // The land's own top: under any water, and not in a cave's mouth.
                let column = ((x * 16 + z) * 128) as usize;
                let Some(top) = (0..128).rev().find(|y| {
                    !matches!(chunk.block[column + y], 0 | block::WATER_STILL | block::ICE)
                }) else {
                    continue;
                };
                let grid = generator.grid_height(cx * 4 + i, cz * 4 + k);
                let off = (grid - (top as f32 + 1.)).abs();
                total += 1;
                close += usize::from(off <= 2.5);
                worst = worst.max(off);
            }
        }
    }
    println!("{close} of {total} within 2.5 blocks; the worst is {worst} off");
    assert!(close * 10 >= total * 9, "{close} of {total}; worst {worst}");
}

#[test]
fn land_never_loaded_is_estimated_and_what_was_loaded_is_as_it_was() {
    let land = land();
    let store = Store::default();
    let key = TileKey {
        level: 2,
        x: 3,
        z: -2,
    };
    let estimated = tile_cells(key, &store, Some(&land));
    let all = |cells: &Cells| -> Vec<Vec<Layer>> {
        (-1..=TILE)
            .flat_map(|x| (-1..=TILE).map(move |z| (x, z)))
            .map(|(x, z)| cells.at(x, z).to_vec())
            .collect()
    };
    assert!(all(&estimated).iter().all(|column| column[0].height >= 64));
    // The same again: nothing in it is rolled.
    assert_eq!(estimated, tile_cells(key, &store, Some(&land)));
    assert!(
        all(&estimated)
            .iter()
            .any(|column| column != estimated.at(0, 0))
    );
    // With no seed to go by, there is nothing where no chunk was.
    let empty = tile_cells(key, &store, None);
    assert!(all(&empty).iter().all(|column| column.is_empty()));
    // A chunk that was loaded shows as it was, whatever the seed says.
    let (x, z) = key.origin();
    let built = ChunkLod::read(&chunk(|_, _| 120), x >> 4, z >> 4, &land);
    store.put((x >> 4, z >> 4), built, true);
    let cells = tile_cells(key, &store, Some(&land));
    assert_eq!(cells.at(0, 0)[0].height, 120);
    assert_eq!(cells.at(3, 3)[0].height, 120);
    assert_eq!(cells.at(4, 0), estimated.at(4, 0));
}

#[test]
fn chunks_are_generated_as_the_game_generates_and_decorates_them() {
    with_stack(|| {
        let land = land();
        let store = Store::default();
        // One the game had loaded is left as it was.
        let seen = ChunkLod::read(&chunk(|_, _| 120), 3, 3, &land);
        store.put((3, 3), seen.clone(), true);
        let started = std::time::Instant::now();
        let changed = generate((0, 0), &store, &land);
        println!("64 chunks generated in {:?}", started.elapsed());
        assert_eq!(changed.len(), 63);
        assert!(!changed.contains(&(3, 3)));
        assert!(*store.lock().kept[&(3, 3)].lod == seen);
        // Each is the chunk ChunkProviderGenerate makes, with what populate adds to it
        // from itself and its three neighbours: here, checked against the world the
        // decoration's own tests build chunk by chunk.
        let mut area = Area {
            generator: &land.generator,
            chunks: HashMap::new(),
            populated: HashSet::new(),
            lights: light_queue::Queue::default(),
            ticks: Ticks::default(),
        };
        for cx in 3..6 {
            for cz in 4..7 {
                for key in [(cx, cz), (cx + 1, cz), (cx, cz + 1), (cx + 1, cz + 1)] {
                    area.chunk(key);
                }
                crate::decoration::populate(&mut area, &land.generator, (cx, cz));
            }
        }
        let alone = ChunkLod::read(&area.chunks[&(4, 5)], 4, 5, &land);
        assert!(*store.lock().kept[&(4, 5)].lod == alone);
        // There are trees in it: crowns with air and ground under them.
        let crowns = store
            .lock()
            .kept
            .values()
            .flat_map(|kept| (0..256).map(|i| kept.lod.column(0, i / 16, i % 16).len()))
            .filter(|&layers| layers > 1)
            .inspect(|&layers| assert!(layers <= MOST))
            .count();
        println!("{crowns} columns have air under what stands highest");
        assert!(crowns > 20);
        // Done once: nothing is left to generate there.
        assert!(generate((0, 0), &store, &land).is_empty());
    });
}

#[test]
fn a_chunk_the_world_has_saved_is_read_from_its_save_not_generated() {
    use crate::nbt::Tag;
    let level = std::env::temp_dir().join(format!("oxide-lod-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&level);
    // A level with two chunks saved: a tower the player built, populated, and a chunk
    // saved at the edge of what was loaded, which populate had not been through.
    let tower = chunk(|x, z| if (x, z) == (8, 8) { 120 } else { 64 });
    let save = |key: (i32, i32), chunk: &Chunk, populated: i8| {
        let tag = Tag::Compound(vec![(
            "Level".into(),
            Tag::Compound(vec![
                ("Blocks".into(), Tag::ByteArray(chunk.block.clone())),
                ("Data".into(), Tag::ByteArray(chunk.metadata.inner.clone())),
                ("TerrainPopulated".into(), Tag::Byte(populated)),
            ]),
        )]);
        let mut bytes = Vec::new();
        crate::nbt::write(&mut bytes, &tag).unwrap();
        let mut region =
            crate::region_file::RegionFile::open(&crate::region_file::path(&level, key)).unwrap();
        region.write(key, &bytes, 0).unwrap();
        region.flush().unwrap();
    };
    save((2, 3), &tower, 1);
    save((4, 4), &tower, 0);
    // The save itself, to be left as it is whatever is read of it and generated beside it.
    let path = crate::region_file::path(&level, (2, 3));
    let before = std::fs::read(&path).unwrap();
    with_stack(|| {
        let land = Land {
            level: Some(level.clone()),
            ..land()
        };
        let store = Store::default();
        let changed = generate((0, 0), &store, &land);
        assert_eq!(changed.len(), 64);
        let chunks = store.lock();
        // The saved chunk is as it was left, and counts as one the game had; the one not
        // yet populated was generated, as were the rest.
        assert!(chunks.kept[&(2, 3)].seen);
        assert_eq!(chunks.kept[&(2, 3)].lod.column(0, 8, 8)[0].height, 120);
        assert_eq!(chunks.kept[&(2, 3)].lod.column(0, 0, 0)[0].height, 64);
        assert!(!chunks.kept[&(4, 4)].seen && !chunks.kept[&(2, 2)].seen);
        assert_ne!(chunks.kept[&(4, 4)].lod.column(0, 8, 8)[0].height, 120);
    });
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the save was written to"
    );
    let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
    assert_eq!(files, 1, "something was added to the save");
    // A region file that is not one reads as nothing saved.
    std::fs::write(crate::region_file::path(&level, (40, 40)), b"not a region").unwrap();
    let mut saved = Saved {
        level: &level,
        regions: HashMap::new(),
    };
    assert!(saved.chunk((40, 40)).is_none() && saved.chunk((99, 99)).is_none());
    assert!(saved.chunk((2, 3)).is_some() && saved.chunk((4, 4)).is_none());
    let _ = std::fs::remove_dir_all(&level);
}

#[test]
fn chunks_kept_are_saved_and_read_back_for_the_same_world_only() {
    let folder = std::env::temp_dir().join(format!("oxide-lod-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let land = land();
    let high = ChunkLod::read(&chunk(|x, z| 70 + x + z), -1, 40, &land);
    let flat = ChunkLod::read(&chunk(|_, _| 64), 5, 5, &land);
    let rules = crate::rules::WorldGen::default();
    let stamped = stamp(173, &land.colors, &rules);
    assert_ne!(stamped, stamp(174, &land.colors, &rules));
    // Beta 1.7.3's rules leave the stamp what it was before there were rules: the seed and
    // the colours alone. Any other rules are another world's.
    let mut before = 0xCBF2_9CE4_8422_2325_u64;
    let colors = [&land.colors.grass, &land.colors.foliage];
    let maps = colors.into_iter().flatten().flat_map(|map| map.as_raw());
    for byte in 173_i64.to_le_bytes().iter().chain(maps) {
        before = (before ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
    }
    assert_eq!(stamped, before);
    let lower = crate::rules::WorldGen {
        sea_level: 63,
        ..rules.clone()
    };
    assert_ne!(stamped, stamp(173, &land.colors, &lower));
    assert_eq!(
        stamp(173, &land.colors, &lower),
        stamp(173, &land.colors, &lower.clone())
    );
    {
        let store = Store::new(Some(folder.clone()), stamped);
        store.put((-1, 40), high.clone(), true);
        store.put((5, 5), flat.clone(), false);
        store.save_changed();
        assert!(store.take_changed().is_empty());
    }
    assert!(folder.join("r.-1.1.lod").is_file() && folder.join("r.0.0.lod").is_file());
    let store = Store::new(Some(folder.clone()), stamped);
    assert!(store.lock().kept.is_empty());
    store.read_around((-1, 40), (5, 40));
    {
        let chunks = store.lock();
        assert_eq!(chunks.kept.len(), 1);
        assert!(*chunks.kept[&(-1, 40)].lod == high && chunks.kept[&(-1, 40)].seen);
    }
    // A tile's cells read the files they need; a chunk read back as generated gives way
    // to one the game then loads.
    let cells = tile_cells(
        TileKey {
            level: 0,
            x: 1,
            z: 1,
        },
        &store,
        None,
    );
    assert_eq!(cells.at(16, 16)[0].height, 64);
    assert!(!store.lock().kept[&(5, 5)].seen);
    assert!(store.put((5, 5), high.clone(), true));
    // Saving a region keeps what its file held and this session never asked for.
    let other = Store::new(Some(folder.clone()), stamped);
    other.put((6, 6), flat.clone(), true);
    other.save_changed();
    let again = Store::new(Some(folder.clone()), stamped);
    again.read((0, 0));
    assert_eq!(again.lock().kept.len(), 2);
    // Another world of the same name, or other colours, reads nothing of it; nor is a
    // damaged file read.
    let stranger = Store::new(
        Some(folder.clone()),
        stamp(174, &land.colors, &crate::rules::WorldGen::default()),
    );
    stranger.read((0, 0));
    assert!(stranger.lock().kept.is_empty());
    let file = std::fs::read(folder.join("r.0.0.lod")).unwrap();
    assert!(parse_region(&file, stamped).is_some());
    assert!(parse_region(&file[..file.len() - 9], stamped).is_none());
    assert!(parse_region(b"something else", stamped).is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_land_is_built_around_the_camera_and_follows_it() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), chunk(|_, _| 100));
    let world = World {
        seed: 173,
        rules: crate::rules::WorldGen::shared(),
        colors: terrain.lighting.colors.clone(),
        folder: None,
        level: None,
        fancy: true,
        smooth: true,
    };
    let mut lod = Lod::new(LodSpec {
        distance: 160.,
        detail: 0.25,
        loaded: 0,
    });
    let mut held: HashSet<TileKey> = HashSet::new();
    let mut shown = Vec::new();
    let run = |lod: &mut Lod, eye: DVec3, held: &mut HashSet<TileKey>, shown: &mut Vec<TileKey>| {
        let started = std::time::Instant::now();
        let mut drawn = None;
        loop {
            let changes = lod.update(eye, None, &world, &terrain);
            if changes.reset {
                held.clear();
            }
            for key in changes.dropped {
                assert!(held.remove(&key), "{key:?} was dropped but never built");
            }
            held.extend(changes.built.iter().map(|mesh| mesh.key));
            if let Some(now) = changes.shown {
                // Only what is built is shown, and no land twice.
                for (i, a) in now.iter().enumerate() {
                    assert!(held.contains(a), "{a:?} is shown but not built");
                    assert!(now[i + 1..].iter().all(|b| !a.overlaps(*b)));
                }
                *shown = now;
            }
            let progress = lod.progress();
            if drawn.is_none() && progress.wanted > 0 && progress.built == progress.wanted {
                drawn = Some(started.elapsed());
            }
            if lod.settled() {
                break;
            }
            assert!(
                started.elapsed().as_secs() < 300,
                "the land did not settle: {progress:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        println!("drawn in {drawn:?}, exact in {:?}", started.elapsed());
    };
    let eye = DVec3::new(8., 70., 8.);
    run(&mut lod, eye, &mut held, &mut shown);
    let wanted = select(lod.spec, eye.x, eye.z, None);
    shown.sort_unstable();
    assert_eq!(shown, wanted);
    assert_eq!(held.len(), wanted.len());
    // The loaded chunk was read meanwhile, and is in the tile over it as it is; the chunk
    // beside it was generated.
    let cells = tile_cells(
        TileKey {
            level: 0,
            x: 0,
            z: 0,
        },
        &lod.store,
        None,
    );
    assert_eq!(cells.at(0, 0)[0].height, 100);
    assert!(cells.at(16, 0)[0].height >= 60);
    {
        let chunks = lod.store.lock();
        assert!(chunks.kept[&(0, 0)].seen && !chunks.kept[&(1, 0)].seen);
        assert!(chunks.kept.len() >= 300);
    }
    // Farther on, other tiles are wanted; those left behind are dropped once they are built.
    let eye = DVec3::new(300., 70., 8.);
    run(&mut lod, eye, &mut held, &mut shown);
    let wanted = select(lod.spec, eye.x, eye.z, None);
    shown.sort_unstable();
    assert_eq!(shown, wanted);
    assert_eq!(held.len(), wanted.len());
    // Another world starts from nothing.
    let other = World {
        seed: 174,
        ..world.clone()
    };
    let changes = lod.update(eye, None, &other, &terrain);
    assert!(changes.reset && changes.built.is_empty());
    assert_eq!(lod.progress().built, 0);
    // The same rules held elsewhere are the same world; other rules are another, whose
    // generator has them.
    let again = World {
        rules: Arc::new(crate::rules::WorldGen::default()),
        ..other.clone()
    };
    assert!(!lod.update(eye, None, &again, &terrain).reset);
    let lower = World {
        rules: Arc::new(crate::rules::WorldGen {
            sea_level: 63,
            ..Default::default()
        }),
        ..other.clone()
    };
    assert!(lod.update(eye, None, &lower, &terrain).reset);
    assert_eq!(lod.land.as_ref().unwrap().generator.rules.sea_level, 63);
    assert!(!lod.update(eye, None, &lower, &terrain).reset);
}

/// However the tiles come in and wherever the camera goes meanwhile, nothing is drawn twice,
/// and land that something was drawn for goes on being drawn until it is out of reach.
#[test]
fn no_land_is_drawn_twice_or_lost_while_the_camera_moves() {
    let mut seed = 0x2545_F491_u32;
    let mut roll = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below.max(1)
    };
    let spec = LodSpec {
        distance: 900.,
        detail: 0.5,
        loaded: 0,
    };
    let (mut x, mut z) = (-310., 95.);
    let mut built: HashSet<TileKey> = HashSet::new();
    let mut before: HashSet<(i32, i32)> = HashSet::new();
    let (mut whole, mut partial) = (0, 0);
    for step in 0..600 {
        // On its way, with now and then a leap; and some of what is missing is built, from
        // none of it to all.
        if step % 97 == 96 {
            x += roll(1200) as f64 - 600.;
        } else {
            x += roll(40) as f64;
            z += roll(40) as f64 - 14.;
        }
        let wanted = select(spec, x, z, None);
        let mut missing: Vec<TileKey> = wanted
            .iter()
            .copied()
            .filter(|tile| !built.contains(tile))
            .collect();
        let some = match step % 5 {
            0 => missing.len(),
            1 => 0,
            _ => roll(missing.len() + 1).min(6),
        };
        for _ in 0..some {
            built.insert(missing.swap_remove(roll(missing.len())));
        }
        let (shown, dropped) = arrange(&wanted, &built);
        assert!(shown.iter().all(|tile| built.contains(tile)));
        for tile in &dropped {
            assert!(built.remove(tile) && !shown.contains(tile));
        }
        // Each chunk-wide square of land, and how many times it is drawn.
        let mut drawn: HashSet<(i32, i32)> = HashSet::new();
        for tile in &shown {
            let (x, z) = tile.origin();
            for cx in x >> 6..(x + tile.side()) >> 6 {
                for cz in z >> 6..(z + tile.side()) >> 6 {
                    assert!(drawn.insert((cx, cz)), "{cx}, {cz} is drawn twice");
                }
            }
        }
        let within = |&(cx, cz): &(i32, i32)| {
            let tile = TileKey {
                level: 0,
                x: cx,
                z: cz,
            };
            tile.distance(x, z) <= 900.
        };
        let lost = before
            .iter()
            .filter(|square| within(square) && !drawn.contains(square))
            .count();
        assert_eq!(lost, 0, "land was lost at step {step}");
        if missing.is_empty() {
            whole += 1;
            assert_eq!(
                shown.iter().copied().collect::<HashSet<_>>(),
                wanted.iter().copied().collect()
            );
            assert_eq!(built.len(), wanted.len(), "what is not wanted was kept");
        } else {
            partial += 1;
        }
        before = drawn;
    }
    assert!(whole > 100 && partial > 200, "{whole}, {partial}");
}

#[test]
fn a_chunks_light_is_kept_and_its_cells_come_back_as_they_were() {
    let land = land();
    // Every column its own height or light: as many kinds of cell as there can be.
    let mut lit = chunk(|x, z| 1 + (x * 16 + z) % 120);
    let blocks = Arc::make_mut(&mut lit);
    for x in 0..16 {
        for z in 0..16 {
            let (top, level) = (1 + (x * 16 + z) % 120, (x * 16 + z) as u8 / 16);
            blocks.set_block_light(IVec3::new(x, top, z), level);
        }
    }
    let lod = ChunkLod::read(&lit, 0, 0, &land);
    for x in 0..16 {
        for z in 0..16 {
            let layer = lod.column(0, x, z)[0];
            assert_eq!(i32::from(layer.height), 1 + (x * 16 + z) % 120);
            assert_eq!(layer.light, (x * 16 + z) as u8 / 16);
        }
    }
    assert_eq!(lod.kinds(), 256);
    // Into a file and out of it, with what follows it left; and nothing of a part of it.
    let mut body = Vec::new();
    lod.write(&mut body);
    body.extend_from_slice(b"next");
    let (back, rest) = ChunkLod::parse(&body).expect("it was just written");
    assert!(back == lod && rest == b"next");
    for cut in [0, 1, 2, 300, 900, body.len() - 5] {
        assert!(ChunkLod::parse(&body[..cut]).is_none());
    }
    // A face under a torch is lit by it and is not one with the dark beside it.
    let flat = Layer::stacked((0, 64), tiles::STONE, WHITE, &[], tiles::STONE);
    let torch = [Layer { light: 14, ..flat }];
    let key = TileKey {
        level: 0,
        x: 0,
        z: 0,
    };
    let mesh = tile_mesh(key, &cells(&[flat], &[((10, 10), &torch)]), true, true);
    let tops = looking(&mesh, UP);
    assert!(tops.len() > 1);
    let lit = tops
        .iter()
        .filter(|face| face.iter().all(|v| v.tint[3] == 14));
    assert_eq!(lit.count(), 1);
}

/// The player's edits reach the far land, also where the chunk was let go of before it was
/// read; and nothing is read again that did not change.
#[test]
fn a_changed_chunk_is_read_again_and_one_that_left_is_read_from_the_save() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), chunk(|_, _| 100));
    let world = World {
        seed: 173,
        rules: crate::rules::WorldGen::shared(),
        colors: terrain.lighting.colors.clone(),
        folder: None,
        level: None,
        fancy: true,
        smooth: true,
    };
    let eye = DVec3::new(8., 70., 8.);
    let mut lod = Lod::new(LodSpec {
        distance: 128.,
        detail: 0.25,
        // Nothing is generated: only the estimate and the chunk loaded.
        loaded: 64,
    });
    let settle = |lod: &mut Lod, terrain: &Terrain| {
        let started = std::time::Instant::now();
        while {
            lod.update(eye, None, &world, terrain);
            lod.built.is_empty()
                || !lod.building.is_empty()
                || !lod.stale.is_empty()
                || !lod.unread.is_empty()
                || lod.reading > 0
        } {
            assert!(started.elapsed().as_secs() < 60);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    settle(&mut lod, &terrain);
    let height = |lod: &Lod| lod.store.lock().kept[&(0, 0)].lod.column(0, 4, 4)[0].height;
    assert_eq!(height(&lod), 100);
    // The player builds a tower.
    let held = Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    for y in 100..120 {
        held.set_block(IVec3::new(4, y, 4), block::STONE, 0);
    }
    for _ in 0..50 {
        lod.update(eye, None, &world, &terrain);
        assert_eq!(lod.reading, 0, "nothing was said to have changed");
    }
    lod.note_changed([(0, 0)].into_iter());
    settle(&mut lod, &terrain);
    assert_eq!(height(&lod), 120);
    // One that is gone by the time it would be read waits to be read from the save.
    terrain.chunks.clear();
    lod.note_changed([(0, 0)].into_iter());
    lod.update(eye, None, &world, &terrain);
    assert_eq!(lod.left.len(), 1);
    assert_eq!(lod.left[0].0, (0, 0));
}

#[test]
fn far_regions_are_let_go_of_only_once_they_are_saved() {
    let folder = std::env::temp_dir().join(format!("oxide-lod-forget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let land = land();
    let store = Store::new(Some(folder.clone()), 7);
    let high = ChunkLod::read(&chunk(|_, _| 90), 0, 0, &land);
    store.read_around((0, 0), (100, 0));
    store.put((0, 0), high.clone(), true);
    store.put((100, 0), high.clone(), true);
    // Not while they are yet to be saved, nor while that is under way.
    store.forget_beyond((0., 0.), 256.);
    assert_eq!(store.lock().kept.len(), 2);
    let changed = store.take_changed();
    store.forget_beyond((0., 0.), 256.);
    assert_eq!(store.lock().kept.len(), 2);
    for region in changed {
        store.save(region).unwrap();
    }
    store.forget_beyond((0., 0.), 256.);
    assert_eq!(store.lock().kept.len(), 1);
    // Asked for again, it is read back.
    store.read_around((100, 0), (100, 0));
    assert!(*store.lock().kept[&(100, 0)].lod == high);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn what_is_zoomed_in_on_is_generated_first() {
    let terrain = Terrain::empty();
    let world = World {
        seed: 173,
        rules: crate::rules::WorldGen::shared(),
        colors: terrain.lighting.colors.clone(),
        folder: None,
        level: None,
        fancy: true,
        smooth: true,
    };
    let eye = DVec3::new(64., 90., 64.);
    let spec = LodSpec {
        distance: 2048.,
        ..SPEC
    };
    let zoom = Zoom::new(10., glam::Vec3::X, 0.1);
    for (zoom, ahead) in [(None, false), (zoom, true)] {
        let mut lod = Lod::new(spec);
        lod.update(eye, zoom, &world, &terrain);
        assert!(!lod.generating.is_empty());
        // Nearest first either way; but with the zoom, of what lies that way.
        for &(x, z) in &lod.generating {
            assert!(x.abs() <= 8 && z.abs() <= 3);
            if ahead {
                assert!(
                    zoom.unwrap().sees(square_tile((x, z)), eye.x, eye.z),
                    "{x}, {z}"
                );
                assert!(x >= -1);
            }
        }
        let aside = lod.generating.iter().any(|&(x, _)| x < 0);
        assert!(ahead || aside || lod.generating.len() < 4);
    }
}
