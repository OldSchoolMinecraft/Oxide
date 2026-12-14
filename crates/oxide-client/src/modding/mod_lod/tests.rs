use super::*;
use crate::block;
use glam::IVec3;

const SPEC: LodSpec = LodSpec {
    distance: 1024.,
    detail: 1.,
};

fn tints() -> Tints {
    Tints {
        climate: Arc::new(Climate::new(173)),
        colors: Arc::default(),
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
    // Every block within reach is in a tile, and the one underfoot in a tile of level 0.
    let holding = |bx: i32, bz: i32| {
        tiles.iter().copied().find(|tile| {
            let (min_x, min_z) = tile.origin();
            (min_x..min_x + tile.side()).contains(&bx) && (min_z..min_z + tile.side()).contains(&bz)
        })
    };
    assert_eq!(holding(1234, -988).map(|tile| tile.level), Some(0));
    for (dx, dz) in [(0, 900), (-700, 0), (500, -500), (60, 70), (-200, 130)] {
        let tile = holding(1234 + dx, -988 + dz).expect("a tile holds the block");
        let far = f64::from(dx).hypot(f64::from(dz));
        // No tile is nearer than twice its own width, but for those of level 0.
        assert!(
            tile.level == 0 || far >= f64::from(tile.side()) * 2. - 1.,
            "{tile:?} at {far}"
        );
    }
    assert!(tiles.iter().any(|tile| tile.level >= 3));
    // More detail reaches further; less land is fewer tiles.
    let finer = select(LodSpec { detail: 2., ..SPEC }, x, z);
    assert!(finer.len() > tiles.len());
    let nearer = select(
        LodSpec {
            distance: 256.,
            ..SPEC
        },
        x,
        z,
    );
    assert!(nearer.len() < tiles.len());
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
    assert_eq!(tile.origin(), (-384, 640));
    // The chunks it reads are its own and the ring of cells about it.
    assert!(tile.reads((-24, 40)) && tile.reads((-25, 40)) && tile.reads((-17, 47)));
    assert!(tile.reads((-16, 48)) && !tile.reads((-26, 40)) && !tile.reads((-15, 40)));
}

#[test]
fn a_chunk_is_read_as_its_highest_blocks_that_show_from_afar() {
    let mut chunk = chunk(|x, _| if x < 8 { 64 } else { 70 });
    let blocks = Arc::make_mut(&mut chunk);
    // A flower and a torch are looked through; water, leaves and snow are not.
    blocks.set_block(IVec3::new(0, 64, 0), 37, 0);
    blocks.set_block(IVec3::new(1, 64, 0), 50, 5);
    blocks.set_block(IVec3::new(2, 64, 0), block::WATER_STILL, 0);
    blocks.set_block(IVec3::new(3, 68, 0), 18, 0);
    blocks.set_block(IVec3::new(4, 64, 0), block::SNOW, 0);
    let lod = ChunkLod::read(&chunk, 0, 0, &tints());
    let grass = lod.cell(0, 5, 5);
    assert_eq!(grass.height, 64);
    assert_eq!(lod.cell(0, 0, 0), grass);
    assert_eq!(lod.cell(0, 1, 0), grass);
    let water = lod.cell(0, 2, 0);
    assert_eq!(water.height, 65);
    assert!(water.rgb[2] > water.rgb[0] * 2);
    assert_eq!(lod.cell(0, 3, 0).height, 69);
    let snow = lod.cell(0, 4, 0);
    assert_eq!((snow.height, snow.rgb), (65, [0xEB, 0xEF, 0xEF]));
    assert_eq!(lod.cell(0, 12, 3).height, 70);
    // Coarser cells take after most of their blocks, not the one that stands out.
    assert_eq!(lod.cell(1, 4, 0), grass);
    assert_eq!(lod.cell(4, 0, 0).height, 70);
    assert_eq!(lod.cell(3, 0, 0).height, 64);
    assert_eq!(lod.cell(3, 8, 0).height, 70);
    // Coordinates are the world's: only their place in the chunk counts.
    assert_eq!(lod.cell(0, 16 + 12, -16 + 3).height, 70);
    // Kept once: the same again is no change.
    let store = Store::default();
    assert!(store.put((0, 0), lod.clone()));
    assert!(!store.put((0, 0), lod));
}

#[test]
fn a_tile_is_a_top_for_like_cells_and_a_side_where_one_stands_higher() {
    let key = TileKey {
        level: 1,
        x: 0,
        z: 0,
    };
    let flat = Cell {
        height: 64,
        rgb: [100, 200, 50],
    };
    let cells = vec![flat; RING * RING];
    let mesh = tile_mesh(key, &cells);
    // One top for the whole tile, and a skirt under each of its 4 * 32 edge cells.
    assert_eq!(mesh.vertices.len(), (1 + 4 * 32) * 4);
    assert_eq!(mesh.heights, (60., 64.));
    let top = &mesh.vertices[..4];
    assert!(
        top.iter()
            .all(|v| v.position[1] == 64. && v.color == [100, 200, 50, 255])
    );
    let reach = top
        .iter()
        .map(|v| v.position[0].max(v.position[2]))
        .fold(0., f32::max);
    assert_eq!(reach, 64.);
    // One cell stands 6 higher: its own top, four sides, and the rest in a few runs.
    let mut cells = vec![flat; RING * RING];
    cells[11 * RING + 11].height = 70;
    let mesh = tile_mesh(key, &cells);
    let sides: Vec<_> = mesh
        .vertices
        .chunks(4)
        .filter(|face| {
            face.iter().any(|v| v.position[1] == 70.) && face.iter().any(|v| v.position[1] == 64.)
        })
        .collect();
    assert_eq!(sides.len(), 4);
    // East and west are darker than north and south, as a block's are.
    let shades: Vec<u8> = sides.iter().map(|face| face[0].color[0]).collect();
    assert_eq!(shades.iter().filter(|c| **c == 60).count(), 2);
    assert_eq!(shades.iter().filter(|c| **c == 80).count(), 2);
    assert!(mesh.vertices.len() / 4 < 1 + 4 * 32 + 4 + 8);
    assert!(mesh.vertices.len() / 4 <= MAX_FACES);
    // Nothing where there is nothing.
    let mesh = tile_mesh(key, &vec![Cell::default(); RING * RING]);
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
fn land_never_loaded_is_as_the_seed_makes_it_and_what_was_loaded_is_as_it_was() {
    let land = Land {
        generator: Generator::new(173),
        colors: Arc::default(),
    };
    let store = Store::default();
    let key = TileKey {
        level: 2,
        x: 3,
        z: -2,
    };
    let generated = tile_cells(key, &store, Some(&land));
    assert_eq!(generated.len(), RING * RING);
    assert!(generated.iter().all(|cell| cell.height >= 64));
    // The same again: nothing in it is rolled.
    assert_eq!(generated, tile_cells(key, &store, Some(&land)));
    assert!(generated.iter().any(|cell| *cell != generated[0]));
    // With no seed to go by, there is nothing where no chunk was.
    let empty = tile_cells(key, &store, None);
    assert!(empty.iter().all(|cell| cell.height == 0));
    // A chunk that was loaded shows as it was, whatever the seed says.
    let (x, z) = key.origin();
    let built = ChunkLod::read(&chunk(|_, _| 120), x >> 4, z >> 4, &tints());
    store.put((x >> 4, z >> 4), built);
    let cells = tile_cells(key, &store, Some(&land));
    let inside = |i: usize, k: usize| cells[(i + 1) * RING + k + 1];
    assert_eq!(inside(0, 0).height, 120);
    assert_eq!(inside(3, 3).height, 120);
    assert_eq!(inside(4, 0), generated[5 * RING + 1]);
}

#[test]
fn the_land_is_built_around_the_camera_and_follows_it() {
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), chunk(|_, _| 100));
    let world = World {
        seed: 173,
        colors: terrain.lighting.colors.clone(),
    };
    let mut lod = Lod::new(LodSpec {
        distance: 256.,
        detail: 0.5,
    });
    let mut held: HashSet<TileKey> = HashSet::new();
    let mut shown = Vec::new();
    let run = |lod: &mut Lod, eye: DVec3, held: &mut HashSet<TileKey>, shown: &mut Vec<TileKey>| {
        let started = std::time::Instant::now();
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
            let (built, wanted) = lod.progress();
            if wanted > 0 && built == wanted && lod.stale.is_empty() && lod.building.is_empty() {
                break;
            }
            assert!(
                started.elapsed().as_secs() < 120,
                "{built} of {wanted} tiles were built"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let eye = DVec3::new(8., 70., 8.);
    run(&mut lod, eye, &mut held, &mut shown);
    let wanted = select(lod.spec, eye.x, eye.z);
    shown.sort_unstable();
    assert_eq!(shown, wanted);
    assert_eq!(held.len(), wanted.len());
    // The loaded chunk was read meanwhile, and is in the tile over it as it is.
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
    // Far off, other tiles are wanted; those left behind are dropped once they are built.
    let eye = DVec3::new(900., 70., 8.);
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
    assert_eq!(lod.progress().0, 0);
}
