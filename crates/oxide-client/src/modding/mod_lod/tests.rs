use super::*;
use crate::block;

const SPEC: LodSpec = LodSpec {
    distance: 1024.,
    detail: 1.,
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
    let tiles = select(SPEC, x, z);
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
    );
    assert!(farther.iter().any(|tile| tile.level == 2));
    assert!(farther.iter().all(|tile| tile.level <= 2));
    let finer = select(LodSpec { detail: 2., ..SPEC }, x, z);
    assert!(finer.len() > tiles.len());
    assert!(finer.iter().all(|tile| tile.level == 0));
    let coarser = select(
        LodSpec {
            detail: 0.25,
            ..SPEC
        },
        x,
        z,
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
fn a_chunk_is_read_as_its_highest_blocks_that_show_from_afar() {
    let mut chunk = chunk(|x, _| if x < 8 { 64 } else { 70 });
    let blocks = Arc::make_mut(&mut chunk);
    // A flower and a torch are looked through; water, leaves and snow are not.
    blocks.set_block(IVec3::new(0, 64, 0), 37, 0);
    blocks.set_block(IVec3::new(1, 64, 0), 50, 5);
    blocks.set_block(IVec3::new(2, 64, 0), block::WATER_STILL, 0);
    blocks.set_block(IVec3::new(4, 64, 0), block::SNOW, 0);
    blocks.set_block(IVec3::new(4, 62, 0), block::DIRT, 0);
    // A tree: its trunk at (5, 5) and a crown over it and the column beside it.
    for y in 64..68 {
        blocks.set_block(IVec3::new(5, y, 5), 17, 0);
    }
    for y in 67..70 {
        blocks.set_block(IVec3::new(5, y, 6), 18, 0);
    }
    blocks.set_block(IVec3::new(5, 68, 5), 18, 0);
    // A cave deep under a hill is not air under a crown.
    for y in 20..24 {
        blocks.set_block(IVec3::new(12, y, 3), 0, 0);
    }
    let land = land();
    let lod = ChunkLod::read(&chunk, 0, 0, &land);
    let (grass_tint, leaf_tint) = land.tints(6, 6);
    // Grass on stone: its top, a grass block's side, and stone under it.
    let grass = lod.cell(0, 7, 7);
    assert_eq!((grass.height, grass.bottom, grass.under), (64, 0, 0));
    assert_eq!((grass.top, grass.tint), (tiles::GRASS, bytes(grass_tint)));
    assert_eq!(grass.bands[0], [tiles::GRASS_SIDE, 1]);
    assert_eq!(
        (grass.side(0), grass.side(1)),
        (tiles::GRASS_SIDE, tiles::STONE)
    );
    assert_eq!(
        (grass.side(40), grass.deep, grass.flags),
        (tiles::STONE, tiles::STONE, 0)
    );
    assert_eq!(lod.cell(0, 0, 0), grass);
    assert_eq!(lod.cell(0, 1, 0), grass);
    // Water, with the grass it lies on showing through it.
    let water = lod.cell(0, 2, 0);
    assert_eq!(
        (water.height, water.top, water.flags),
        (65, tiles::WATER, WATER)
    );
    assert_eq!(
        (water.under, water.under_top, water.bottom),
        (64, tiles::GRASS, 0)
    );
    // A layer of snow is a cover on the block under it: no higher, with a snowy side,
    // and the dirt and the stone under that.
    let snow = lod.cell(0, 4, 0);
    assert_eq!((snow.height, snow.top), (64, tiles::SNOW));
    assert_eq!(
        snow.bands,
        [[tiles::SNOWY_SIDE, 1], [tiles::DIRT, 1], [tiles::STONE, 23]]
    );
    // The trunk's column is whole: leaves, then the log, then the grass it stands on.
    let trunk = lod.cell(0, 5, 5);
    assert_eq!(
        (trunk.height, trunk.bottom, trunk.top),
        (69, 0, tiles::LEAVES)
    );
    assert_eq!(
        trunk.bands,
        [[tiles::LEAVES, 1], [tiles::LOG, 4], [tiles::GRASS_SIDE, 1]]
    );
    assert_eq!((trunk.deep, trunk.tint), (tiles::STONE, bytes(leaf_tint)));
    // The column beside it has air under its leaves, and the grass under that.
    let crown = lod.cell(0, 5, 6);
    assert_eq!((crown.height, crown.bottom, crown.under), (70, 67, 64));
    assert_eq!(
        (crown.top, crown.bands[0], crown.deep),
        (tiles::LEAVES, [tiles::LEAVES, 3], tiles::LEAVES)
    );
    assert_eq!(
        (crown.under_top, crown.under_side),
        (tiles::GRASS, tiles::GRASS_SIDE)
    );
    assert_eq!(
        (crown.tint, crown.under_tint),
        (bytes(leaf_tint), bytes(grass_tint))
    );
    assert_eq!((crown.ground(), crown.underside()), (64, tiles::LEAVES));
    let hill = lod.cell(0, 12, 3);
    assert_eq!((hill.height, hill.bottom, hill.ground()), (70, 0, 70));
    // Coarser cells take after most of their blocks, not the one that stands out.
    assert_eq!(lod.cell(1, 6, 6), grass);
    assert_eq!(lod.cell(4, 0, 0).height, 70);
    assert_eq!(lod.cell(3, 0, 0).height, 64);
    assert_eq!(lod.cell(3, 8, 0).height, 70);
    // Coordinates are the world's: only their place in the chunk counts.
    assert_eq!(lod.cell(0, 16 + 12, -16 + 3).height, 70);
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

#[test]
fn a_tile_is_a_top_for_like_cells_and_a_side_where_one_stands_clear() {
    let key = TileKey {
        level: 1,
        x: 0,
        z: 0,
    };
    let tint = [100, 200, 50];
    let soil = [(tiles::GRASS_SIDE, 1), (tiles::DIRT, 3)];
    let flat = Cell::stacked(64, tiles::GRASS, tint, &soil, tiles::STONE);
    let cells = vec![flat; RING * RING];
    let mesh = tile_mesh(key, &cells, true);
    // One top for the whole tile, and a skirt along each of its four edges: a grass block's
    // side and the dirt under it, each one face from end to end.
    assert_eq!(mesh.vertices.len(), (1 + 4 * 2) * 4);
    assert_eq!(mesh.heights, (60., 64.));
    let top = &mesh.vertices[..4];
    assert!(top.iter().all(|v| v.height() == 64.
        && v.tint == [100, 200, 50, 255]
        && v.info == [tiles::GRASS, 255, FLAT, 0]));
    let reach = top.iter().map(|v| v.position[0].max(v.position[1])).max();
    assert_eq!(reach, Some(TILE as u8));
    // The faces that reach from one height to another: each one's first corner.
    let between = |mesh: &TileMesh, low: f32, high: f32| {
        mesh.vertices
            .chunks(4)
            .filter(|face| {
                let ys = face.iter().map(|v| v.height());
                (
                    ys.clone().fold(f32::MAX, f32::min),
                    ys.fold(f32::MIN, f32::max),
                ) == (low, high)
            })
            .map(|face| face[0])
            .collect::<Vec<LodVertex>>()
    };
    let level = |mesh: &TileMesh, y: f32| between(mesh, y, y);
    // Cells that differ only in their sides are still one top.
    let mut cells = vec![flat; RING * RING];
    cells[11 * RING + 11].bands[1] = [tiles::DIRT, 5];
    assert_eq!(level(&tile_mesh(key, &cells, true), 64.).len(), 1);
    // One cell stands 6 higher: its own top, and on each of its four sides a grass
    // block's side, three of dirt and two of stone.
    cells[11 * RING + 11] = Cell { height: 70, ..flat };
    let mesh = tile_mesh(key, &cells, true);
    let grass = between(&mesh, 69., 70.);
    assert_eq!(grass.len(), 4);
    assert!(
        grass
            .iter()
            .all(|v| v.info[0] == tiles::GRASS_SIDE && v.tint == [100, 200, 50, 255])
    );
    // East and west are darker than north and south, as a block's are.
    let lit = |lie: u8| {
        grass
            .iter()
            .filter(|v| v.info[2] == lie)
            .map(|v| v.info[1])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (lit(ACROSS_X), lit(ACROSS_Z)),
        (vec![153, 153], vec![204, 204])
    );
    let dirt = between(&mesh, 66., 69.);
    assert_eq!(dirt.len(), 4);
    assert!(
        dirt.iter()
            .all(|v| v.info[0] == tiles::DIRT && v.tint == [255; 4])
    );
    let stone = between(&mesh, 64., 66.);
    assert!(stone.len() == 4 && stone.iter().all(|v| v.info[0] == tiles::STONE));
    assert_eq!(level(&mesh, 70.).len(), 1);
    // A crown over the ground: its top, its underside, the ground under it, and its four
    // sides from where the air ends up. The ground under it has no sides of its own.
    let mut cells = vec![flat; RING * RING];
    let crown = Cell {
        bottom: 67,
        under: 64,
        under_top: tiles::GRASS,
        under_tint: tint,
        under_side: tiles::GRASS_SIDE,
        ..Cell::stacked(
            70,
            tiles::LEAVES,
            [20, 90, 20],
            &[(tiles::LEAVES, 3)],
            tiles::LEAVES,
        )
    };
    cells[11 * RING + 11] = crown;
    let mesh = tile_mesh(key, &cells, true);
    let sides = between(&mesh, 67., 70.);
    assert_eq!(sides.len(), 4);
    assert!(
        sides
            .iter()
            .all(|v| v.info[0] == tiles::LEAVES && v.tint == [20, 90, 20, 255])
    );
    assert!(between(&mesh, 64., 67.).is_empty() && between(&mesh, 64., 70.).is_empty());
    assert_eq!(level(&mesh, 70.)[0].info, [tiles::LEAVES, 255, FLAT, 0]);
    assert_eq!(level(&mesh, 67.)[0].info, [tiles::LEAVES, 127, FLAT, 0]);
    let shaded = level(&mesh, 64.);
    assert!(
        shaded
            .iter()
            .any(|v| v.info == [tiles::GRASS, 178, FLAT, 0] && v.tint == [100, 200, 50, 255])
    );
    // Under Fast graphics the leaves are the tile after.
    let fast = tile_mesh(key, &cells, false);
    assert!(
        between(&fast, 67., 70.)
            .iter()
            .all(|v| v.info[0] == tiles::LEAVES + 1)
    );
    assert_eq!(fast.vertices.len(), mesh.vertices.len());
    // Two crowns side by side are one: no leaves between them, and the sides they have in
    // one plane are one face.
    cells[11 * RING + 12] = crown;
    let mesh = tile_mesh(key, &cells, true);
    assert_eq!(between(&mesh, 67., 70.).len(), 4);
    assert_eq!(level(&mesh, 70.).len(), 1);
    // A crown beside a cliff that reaches halfway up it shows only above the cliff.
    cells[11 * RING + 12] = Cell { height: 68, ..flat };
    let mesh = tile_mesh(key, &cells, true);
    assert_eq!(between(&mesh, 67., 70.).len(), 3);
    assert_eq!(between(&mesh, 68., 70.).len(), 1);
    assert!(mesh.vertices.len() / 4 <= MAX_FACES);
    // Water lies an eighth of a block under its block's top. Its bed shows through it by
    // its depth: the face has the bed's tile and the depth.
    let shallow = sea(64, 62, tiles::SAND);
    assert_eq!((shallow.under, shallow.under_top), (62, tiles::SAND));
    let mesh = tile_mesh(key, &vec![shallow; RING * RING], true);
    let surface = level(&mesh, 63.875);
    assert_eq!(surface.len(), 1);
    assert_eq!(surface[0].info, [tiles::WATER, 255, FLAT, 2]);
    assert_eq!(surface[0].tint, [tiles::SAND, 0, 0, 255]);
    assert_eq!(mesh.vertices.len(), (1 + 4) * 4);
    // Deep water is alike whatever is under it, and however deep.
    assert_eq!(sea(64, 20, tiles::SAND), sea(64, 50, tiles::STONE));
    assert_eq!(sea(64, 20, tiles::SAND).under, 59);
    // Nothing where there is nothing.
    let mesh = tile_mesh(key, &vec![Cell::default(); RING * RING], true);
    assert!(mesh.vertices.is_empty());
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
    assert_eq!(estimated.len(), RING * RING);
    assert!(estimated.iter().all(|cell| cell.height >= 64));
    // The same again: nothing in it is rolled.
    assert_eq!(estimated, tile_cells(key, &store, Some(&land)));
    assert!(estimated.iter().any(|cell| *cell != estimated[0]));
    // With no seed to go by, there is nothing where no chunk was.
    let empty = tile_cells(key, &store, None);
    assert!(empty.iter().all(|cell| cell.height == 0));
    // A chunk that was loaded shows as it was, whatever the seed says.
    let (x, z) = key.origin();
    let built = ChunkLod::read(&chunk(|_, _| 120), x >> 4, z >> 4, &land);
    store.put((x >> 4, z >> 4), built, true);
    let cells = tile_cells(key, &store, Some(&land));
    let inside = |i: usize, k: usize| cells[(i + 1) * RING + k + 1];
    assert_eq!(inside(0, 0).height, 120);
    assert_eq!(inside(3, 3).height, 120);
    assert_eq!(inside(4, 0), estimated[5 * RING + 1]);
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
            .flat_map(|kept| kept.lod.0[..256].to_vec())
            .filter(|cell| cell.bottom > 0 && cell.under > 0)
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
        assert_eq!(chunks.kept[&(2, 3)].lod.cell(0, 8, 8).height, 120);
        assert_eq!(chunks.kept[&(2, 3)].lod.cell(0, 0, 0).height, 64);
        assert!(!chunks.kept[&(4, 4)].seen && !chunks.kept[&(2, 2)].seen);
        assert_ne!(chunks.kept[&(4, 4)].lod.cell(0, 8, 8).height, 120);
    });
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
    let stamped = stamp(173, &land.colors);
    assert_ne!(stamped, stamp(174, &land.colors));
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
    assert_eq!(cells[17 * RING + 17].height, 64);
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
    let stranger = Store::new(Some(folder.clone()), stamp(174, &land.colors));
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
        colors: terrain.lighting.colors.clone(),
        folder: None,
        level: None,
        fancy: true,
    };
    let mut lod = Lod::new(LodSpec {
        distance: 160.,
        detail: 0.25,
    });
    let mut held: HashSet<TileKey> = HashSet::new();
    let mut shown = Vec::new();
    let run = |lod: &mut Lod, eye: DVec3, held: &mut HashSet<TileKey>, shown: &mut Vec<TileKey>| {
        let started = std::time::Instant::now();
        let mut drawn = None;
        loop {
            let changes = lod.update(eye, &world, &terrain);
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
    let wanted = select(lod.spec, eye.x, eye.z);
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
    assert_eq!(cells[RING + 1].height, 100);
    assert!(cells[17 * RING + 1].height >= 60);
    {
        let chunks = lod.store.lock();
        assert!(chunks.kept[&(0, 0)].seen && !chunks.kept[&(1, 0)].seen);
        assert!(chunks.kept.len() >= 300);
    }
    // Farther on, other tiles are wanted; those left behind are dropped once they are built.
    let eye = DVec3::new(300., 70., 8.);
    run(&mut lod, eye, &mut held, &mut shown);
    let wanted = select(lod.spec, eye.x, eye.z);
    shown.sort_unstable();
    assert_eq!(shown, wanted);
    assert_eq!(held.len(), wanted.len());
    // Another world starts from nothing.
    let other = World {
        seed: 174,
        ..world.clone()
    };
    let changes = lod.update(eye, &other, &terrain);
    assert!(changes.reset && changes.built.is_empty());
    assert_eq!(lod.progress().built, 0);
}
