//! The structures against Beta 1.9 pre6 itself. Each test runs the client's copy of a port as
//! the port's own tests ran it: through `framework::Blocks` into a plain world in memory (the
//! Java harness's `StubWorld`, which is a formula and what was written over it), with nothing
//! swapped for what Oxide lacks. What it comes to is compared, line for line, with what the
//! Java classes wrote for the same calls.
//!
//! The lines are in `tests/fixtures/worldgen-1.0`, cut from the ports' golden files (the
//! README there says how). A dump's blocks are sorted by x, then z, then y.
use super::{
    fortress::{MapGenNetherBridge, NetherBridgeKind},
    framework::*,
    mineshaft::{MapGenMineshaft, MineshaftKind},
    stronghold::{MapGenStronghold, StrongholdKind},
    village::{MapGenVillage, VillageKind},
};
use crate::worldgen::layered::tests::fixture;
use std::collections::{BTreeMap, HashMap};

/// `StubWorld.base`: the untouched terrain. Mode 0: stone under 64. Mode 1: stone with pockets
/// of air, water, lava, gravel and (tile-less) chests in 4-block cells. Mode 2: netherrack
/// under 40. Mode 3: netherrack with pockets. `HILLS`: the village harness's rolling ground.
fn synthetic_base(mode: i32, x: i32, y: i32, z: i32) -> u8 {
    if !(0..128).contains(&y) {
        return 0;
    }
    if mode == HILLS {
        return hills(x, y, z);
    }
    if mode == 0 {
        return if y < 64 { 1 } else { 0 };
    }
    if mode == 2 {
        return if y < 40 { 87 } else { 0 };
    }
    let mut h = (x >> 2).wrapping_mul(73856093)
        ^ (y >> 2).wrapping_mul(19349663)
        ^ (z >> 2).wrapping_mul(83492791);
    h ^= ((h as u32) >> 13) as i32;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= ((h as u32) >> 15) as i32;
    let r = (h & 0x7fffffff) % 1000;
    if mode == 3 {
        return match r {
            0..=449 => 0,
            450..=489 => 11,
            490..=499 => 9,
            500..=519 => 13,
            520..=524 => 51,
            _ => 87,
        };
    }
    if y >= 64 {
        return 0;
    }
    match r {
        0..=119 => 0,
        120..=123 => 9,
        124..=125 => 11,
        126..=159 => 13,
        160..=169 => 54,
        _ => 1,
    }
}

/// The village harness's mode 2, which the fortress harness uses for another world.
const HILLS: i32 = 20;

fn tri(v: i32, p: i32) -> i32 {
    let m = v.rem_euclid(2 * p);
    if m < p { m } else { 2 * p - m }
}

/// `StubWorld.hash2`.
fn hash2(x: i32, z: i32) -> i32 {
    let mut h = x.wrapping_mul(73856093) ^ z.wrapping_mul(83492791);
    h ^= ((h as u32) >> 13) as i32;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= ((h as u32) >> 15) as i32;
    h & 0x7fffffff
}

/// `StubWorld.hills`, over `StubWorld.hillHeight`.
fn hills(x: i32, y: i32, z: i32) -> u8 {
    let h = 60 + (tri(x, 23) + tri(z, 31) + tri(x.wrapping_add(z), 17)) / 6;
    if y < h - 4 {
        return 1;
    }
    if y < h - 1 {
        return 3;
    }
    if y == h - 1 {
        return if h > 63 { 2 } else { 12 };
    }
    if y <= 63 {
        return 9;
    }
    let r = hash2(x, z);
    if r % 61 == 0 && y < h + 4 {
        return 17;
    }
    if r % 37 == 0 && y == h + 5 {
        return 18;
    }
    0
}

/// `StubBiomes.areBiomesViable`.
fn biomes_viable(x: i32, z: i32, r: i32) -> bool {
    let (x0, z0, x1, z1) = ((x - r) >> 2, (z - r) >> 2, (x + r) >> 2, (z + r) >> 2);
    for qz in z0..=z1 {
        for qx in x0..=x1 {
            if hash2(qx >> 5, qz >> 5) % 8 == 0 {
                return false;
            }
        }
    }
    true
}

enum Tile {
    Chest([Option<ItemStack>; CHEST_SLOTS]),
    Spawner(String),
}

/// Sort key of the dump: x, then z, then y.
type Key = (i32, i32, i32);

#[derive(Default)]
struct TestBlocks {
    mode: i32,
    overlay: HashMap<Key, (u8, u8)>,
    /// Chunks that exist: `(cx0, cz0, cx1, cz1)`, upper bounds exclusive. `None`: all.
    existing: Option<(i32, i32, i32, i32)>,
    rand_calls: i32,
    scheduled: i32,
}

impl Blocks for TestBlocks {
    fn get(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        assert!((0..128).contains(&y));
        match self.overlay.get(&(x, z, y)) {
            Some(block) => *block,
            None => (synthetic_base(self.mode, x, y, z), 0),
        }
    }
    fn set(&mut self, x: i32, y: i32, z: i32, id: u8, meta: u8) {
        assert!((0..128).contains(&y));
        self.overlay.insert((x, z, y), (id, meta));
    }
    fn chunk_exists(&self, cx: i32, cz: i32) -> bool {
        self.existing
            .is_none_or(|(x0, z0, x1, z1)| cx >= x0 && cx < x1 && cz >= z0 && cz < z1)
    }
    fn world_rand_next_int(&mut self, _bound: i32) -> i32 {
        self.rand_calls += 1;
        0
    }
    fn schedule_block_update(&mut self, _x: i32, _y: i32, _z: i32, _id: i32, _delay: i32) {
        self.scheduled += 1;
    }
}

#[derive(Default)]
struct TestTiles {
    tiles: BTreeMap<Key, Tile>,
}

impl TileSink for TestTiles {
    fn chest(&mut self, x: i32, y: i32, z: i32, slots: &[Option<ItemStack>; CHEST_SLOTS]) {
        self.tiles.insert((x, z, y), Tile::Chest(*slots));
    }
    fn spawner(&mut self, x: i32, y: i32, z: i32, mob: &str) {
        self.tiles.insert((x, z, y), Tile::Spawner(mob.to_string()));
    }
}

/// `Harness.dumpWorld`. A tile entity is listed only while its block is still there. The
/// fortress harness leaves out what was written as it already was (`changed`): its lava
/// writes a great deal of that.
fn dump_world(blocks: &TestBlocks, tiles: &TestTiles, changed: bool, out: &mut Vec<String>) {
    let mut keys: Vec<&Key> = blocks.overlay.keys().collect();
    keys.sort();
    for key in keys {
        let (id, meta) = blocks.overlay[key];
        if changed && (id, meta) == (synthetic_base(blocks.mode, key.0, key.2, key.1), 0) {
            continue;
        }
        out.push(format!("B {} {} {} {} {}", key.0, key.2, key.1, id, meta));
    }
    for (key, tile) in &tiles.tiles {
        let id = blocks.overlay.get(key).map_or(0, |block| block.0);
        match tile {
            Tile::Chest(slots) if id == 54 => {
                let mut line = format!("C {} {} {}", key.0, key.2, key.1);
                for (slot, stack) in slots.iter().enumerate() {
                    if let Some(stack) = stack {
                        line.push_str(&format!(
                            " {}={}:{}:{}",
                            slot, stack.id, stack.count, stack.damage
                        ));
                    }
                }
                out.push(line);
            }
            Tile::Spawner(mob) if id == 52 => {
                out.push(format!("S {} {} {} {}", key.0, key.2, key.1, mob))
            }
            _ => {}
        }
    }
}

fn compare(name: &str, expected: &[String], actual: &[String]) {
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(a, e, "{name}: line {} differs", i + 1);
    }
    assert_eq!(actual.len(), expected.len(), "{name}: line count differs");
}

fn bb(b: &StructureBoundingBox) -> String {
    format!(
        "{} {} {} {} {} {}",
        b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z
    )
}

fn pos(p: Option<(i32, i32, i32)>) -> String {
    p.map_or("null".to_string(), |c| format!("{} {} {}", c.0, c.1, c.2))
}

fn dump_pieces(start: &StructureStart, out: &mut Vec<String>) {
    for piece in &start.components {
        let base = piece.base();
        out.push(format!(
            "P {} {} {} {}",
            piece.class_name(),
            base.component_type,
            base.coord_base_mode,
            bb(&base.bounding_box)
        ));
    }
}

/// Every start the generator knows, in HashMap order, with its pieces; a village's line also
/// says whether it is big enough to be built.
fn dump_starts<K: StructureKind>(g: &MapGenStructure<K>, sizeable: bool, out: &mut Vec<String>) {
    for entry in g.coord_map.order() {
        let key = g.coord_map.key_at(entry);
        let start = g.coord_map.value_at(entry);
        let mut line = format!(
            "START {} {} {} {}",
            key as i32,
            (key >> 32) as i32,
            bb(&start.bounding_box),
            start.components.len()
        );
        if sizeable {
            line.push_str(&format!(" {}", start.sizeable as i32));
        }
        out.push(line);
        dump_pieces(start, out);
    }
    assert!(!g.coord_map.treeified);
}

/// ChunkProviderGenerate.populate's seeding of the chunk's random, then
/// MapGenStructure.generateStructuresInChunk.
fn populate<K: StructureKind>(
    g: &mut MapGenStructure<K>,
    blocks: &mut TestBlocks,
    tiles: &mut TestTiles,
    r: &mut JavaRandom,
    seed: i64,
    (cx, cz): (i32, i32),
    out: &mut Vec<String>,
) {
    r.set_seed(seed);
    let l1 = r.next_long() / 2 * 2 + 1;
    let l2 = r.next_long() / 2 * 2 + 1;
    r.set_seed(
        (i64::from(cx)
            .wrapping_mul(l1)
            .wrapping_add(i64::from(cz).wrapping_mul(l2)))
            ^ seed,
    );
    let mut world = World::new(blocks, tiles);
    let res = g.generate_structures_in_chunk(&mut world, r, cx, cz);
    out.push(format!("G {} {} {} {}", cx, cz, res as i32, r.next_int_raw()));
}

/// The port's `mineshafts_match_java`, for its window "c" of seed 0 in the world with pockets:
/// the 40 by 40 chunks round the origin, generated and populated in two halves, with every
/// start and piece, each chunk's result and next random number, `find_nearest`,
/// `is_inside_structure`, and every block, chest (with its loot) and spawner written.
#[test]
fn a_mineshaft_is_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/mineshaft.txt.gz"
    ));
    let head: Vec<i64> = expected[0]
        .split(' ')
        .skip(1)
        .map(|v| v.parse().unwrap())
        .collect();
    let (seed, mode, cx0, cz0, n) = (
        head[0],
        head[1] as i32,
        head[2] as i32,
        head[3] as i32,
        head[4] as i32,
    );
    let mut out = vec![expected[0].clone()];
    let mut blocks = TestBlocks {
        mode,
        ..Default::default()
    };
    let mut tiles = TestTiles::default();
    let mut g = MapGenMineshaft::new(MineshaftKind::default());
    let mut r = JavaRandom::new(0);
    let half = n / 2;
    // The mineshaft harness lists the pieces only where it says so; here, both times.
    let starts = |g: &MapGenMineshaft, out: &mut Vec<String>| dump_starts(g, false, out);
    for phase in 0..2 {
        let xa = cx0 + phase * half;
        let xb = xa + half;
        for cx in xa..xb {
            for cz in cz0..cz0 + n {
                g.generate(seed, cx, cz);
            }
        }
        starts(&g, &mut out);
        for cx in xa..xb {
            for cz in cz0..cz0 + n {
                populate(&mut g, &mut blocks, &mut tiles, &mut r, seed, (cx, cz), &mut out);
            }
        }
        starts(&g, &mut out);
    }
    let mut q = JavaRandom::new(seed ^ 99);
    for i in 0..40 {
        let x = (cx0 + q.next_int(n)) * 16 + q.next_int(16);
        let y = q.next_int(128);
        let z = (cz0 + q.next_int(n)) * 16 + q.next_int(16);
        if i < 8 {
            let c = g.find_nearest(seed, x, y, z);
            out.push(format!("NEAR {} {} {} {}", x, y, z, pos(c)));
        }
        out.push(format!(
            "IN {} {} {} {}",
            x,
            y,
            z,
            g.is_inside_structure(x, y, z) as i32
        ));
    }
    for entry in g.coord_map.order() {
        let start = g.coord_map.value_at(entry);
        let b = start.components[start.components.len() / 2]
            .base()
            .bounding_box;
        out.push(format!(
            "IN2 {} {}",
            g.is_inside_structure(b.min_x, b.min_y, b.min_z) as i32,
            g.is_inside_structure(b.max_x + 1, b.max_y, b.max_z) as i32
        ));
    }
    dump_world(&blocks, &tiles, false, &mut out);
    assert!(out.iter().filter(|l| l.starts_with("B ")).count() > 5000);
    assert!(out.iter().any(|l| l.starts_with("C ")) && out.iter().any(|l| l.starts_with("S ")));
    compare("mineshaft", &expected, &out);
}

/// `StubLayer.biome`: the formula biome layer of the Java harness. x, z in quarter-block units.
fn stub_biome(bmode: i32, x: i32, z: i32) -> i32 {
    if bmode == 1 {
        return 0;
    }
    let mut h = (x >> 2).wrapping_mul(73856093) ^ (z >> 2).wrapping_mul(83492791);
    h ^= ((h as u32) >> 13) as i32;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= ((h as u32) >> 15) as i32;
    h &= 0x7fffffff;
    if bmode == 0 {
        return h % 16;
    }
    if h % 97 == 0 { 4 } else { 1 }
}

fn layer(bmode: i32) -> impl FnMut(i32, i32, i32, i32) -> Vec<i32> {
    move |x, z, w, h| {
        let mut r = Vec::with_capacity((w * h) as usize);
        for j in 0..h {
            for i in 0..w {
                r.push(stub_biome(bmode, x + i, z + j));
            }
        }
        r
    }
}

const SEEDS: [i64; 4] = [0, 173, -4172144997902289642, 8675309123456789012];

/// The port's `placement_matches_java`, for its first 90 worlds: where MapGenStronghold puts
/// its three over each of the harness's three biome layers, the nearest to a point, and the
/// generator's next random number.
#[test]
fn strongholds_are_placed_where_java_places_them() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/stronghold_place.txt.gz"
    ));
    let mut out = Vec::new();
    let mut r = JavaRandom::new(7);
    for i in 0..expected.len() / 3 {
        let seed = if i < SEEDS.len() {
            SEEDS[i]
        } else {
            r.next_long()
        };
        for bmode in 0..3 {
            let mut g = MapGenStronghold::new(StrongholdKind::new(layer(bmode)));
            let qx = r.next_int(4000) - 2000;
            let qy = r.next_int(128);
            let qz = r.next_int(4000) - 2000;
            let near = g.find_nearest(seed, qx, qy, qz);
            let c = g.kind.structure_coords.unwrap();
            out.push(format!(
                "PLACE {} {} {} {} {} {} {} {} | {} {} {} {} {} {}",
                seed,
                bmode,
                c[0].0,
                c[0].1,
                c[1].0,
                c[1].1,
                c[2].0,
                c[2].1,
                qx,
                qy,
                qz,
                pos(near),
                g.coord_map.len(),
                g.rand.next_int_raw()
            ));
        }
    }
    assert_eq!(out.len(), 90);
    compare("stronghold_place", &expected, &out);
}

/// The port's `worlds_match_java`, for the first of the three strongholds of seed 173 in the
/// world with pockets: the 22 by 22 chunks round it, generated and populated in two halves,
/// with its pieces, each chunk's result and next random number, `find_nearest`,
/// `is_inside_structure`, and every block, chest and spawner written. The fixture holds the
/// Java dump as far as the second stronghold, and of the blocks those of these chunks: this
/// run writes no others.
#[test]
fn a_stronghold_is_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/stronghold.txt.gz"
    ));
    let head: Vec<i64> = expected[0]
        .split(' ')
        .skip(1)
        .map(|v| v.parse().unwrap())
        .collect();
    let (seed, mode, bmode) = (head[0], head[1] as i32, head[2] as i32);
    let mut out = vec![expected[0].clone()];
    let mut blocks = TestBlocks {
        mode,
        ..Default::default()
    };
    let mut tiles = TestTiles::default();
    let mut g = MapGenStronghold::new(StrongholdKind::new(layer(bmode)));
    let mut r = JavaRandom::new(0);
    let mut q = JavaRandom::new(seed ^ 99);
    out.push(format!("NEAR0 {}", pos(g.find_nearest(seed, 100, 30, -200))));
    let c = g.kind.structure_coords.unwrap()[0];
    let (n, half) = (22, 11);
    let (cx0, cz0) = (c.0 - 11, c.1 - 11);
    out.push(format!("COORD {} {}", c.0, c.1));
    for phase in 0..2 {
        let xa = cx0 + phase * half;
        let xb = xa + half;
        for cx in xa..xb {
            for cz in cz0..cz0 + n {
                g.generate(seed, cx, cz);
            }
        }
        dump_starts(&g, false, &mut out);
        for cx in xa..xb {
            for cz in cz0..cz0 + n {
                populate(&mut g, &mut blocks, &mut tiles, &mut r, seed, (cx, cz), &mut out);
            }
        }
        dump_starts(&g, false, &mut out);
    }
    let b = g
        .coord_map
        .get(chunk_xz_to_int(c.0, c.1))
        .unwrap()
        .bounding_box;
    for k in 0..40 {
        let x = b.min_x + q.next_int(b.get_x_size());
        let y = b.min_y + q.next_int(b.get_y_size());
        let z = b.min_z + q.next_int(b.get_z_size());
        if k < 8 {
            out.push(format!(
                "NEAR {} {} {} {}",
                x,
                y,
                z,
                pos(g.find_nearest(seed, x, y, z))
            ));
        }
        out.push(format!(
            "IN {} {} {} {}",
            x,
            y,
            z,
            g.is_inside_structure(x, y, z) as i32
        ));
    }
    dump_world(&blocks, &tiles, false, &mut out);
    assert!(out.iter().filter(|l| l.starts_with("B ")).count() > 5000);
    assert!(out.iter().any(|l| l.starts_with("C ")));
    compare("stronghold", &expected, &out);
}

/// The port's `villages_match_java`, for its window 2 of seed 0 on the rolling ground: the
/// chunks round a village generated, then populated from the far corner, with every start and
/// piece, each chunk's result and next random number, `is_inside_structure`, the villagers the
/// houses ask for, and every block written.
#[test]
fn a_village_is_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/village.txt.gz"
    ));
    let head: Vec<&str> = expected[0].split(' ').collect();
    let seed: i64 = head[1].parse().unwrap();
    let (sx, sz, n, v): (i32, i32, i32, i32) = (
        head[2].parse().unwrap(),
        head[3].parse().unwrap(),
        head[4].parse().unwrap(),
        head[5].parse().unwrap(),
    );
    assert_eq!(v, 2);
    let mut out = vec![expected[0].clone()];
    let mut blocks = TestBlocks {
        mode: HILLS,
        ..Default::default()
    };
    let mut tiles = TestTiles::default();
    let mut g = MapGenVillage::new(VillageKind::new(Box::new(biomes_viable)));
    let mut r = JavaRandom::new(0);
    for cx in sx - n..=sx + n {
        for cz in sz - n..=sz + n {
            g.generate(seed, cx, cz);
        }
    }
    dump_starts(&g, true, &mut out);
    for cz in sz - n..=sz + n {
        for cx in (sx - n..=sx + n).rev() {
            populate(&mut g, &mut blocks, &mut tiles, &mut r, seed, (cx, cz), &mut out);
        }
    }
    dump_starts(&g, true, &mut out);
    let mut q = JavaRandom::new(seed ^ 99);
    for _ in 0..60 {
        let x = (sx - 6 + q.next_int(12)) * 16 + q.next_int(16);
        let y = 60 + q.next_int(20);
        let z = (sz - 6 + q.next_int(12)) * 16 + q.next_int(16);
        out.push(format!(
            "IN {} {} {} {}",
            x,
            y,
            z,
            g.is_inside_structure(x, y, z) as i32
        ));
    }
    for v in g.kind.villagers.lock().unwrap().iter() {
        out.push(format!("V {} {}.0 {} {} 0.5 0.5", v.x, v.y, v.z, v.profession));
    }
    assert!(tiles.tiles.is_empty());
    dump_world(&blocks, &tiles, false, &mut out);
    assert!(out.iter().filter(|l| l.starts_with("B ")).count() > 500);
    compare("village", &expected, &out);
}

/// The port's `fortresses_match_java`, for one of its windows: 32 by 32 chunks generated and
/// populated in two halves, with every start and piece, each chunk's result and next random
/// number, `find_nearest`, `is_inside_structure`, how often the lava asked the world for a
/// random number and for a later tick, and every block and spawner written, the lava of the
/// wells where it flowed to included.
#[test]
fn a_fortress_is_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/fortress.txt.gz"
    ));
    // The lava of the synthetic world recurses as deep as vanilla's does.
    let out = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn({
            let head = expected[0].clone();
            move || fortress_window(&head)
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(out.iter().filter(|l| l.starts_with("B ")).count() > 5000);
    assert!(out.iter().any(|l| l.starts_with("S ")));
    compare("fortress", &expected, &out);
}

fn fortress_window(first: &str) -> Vec<String> {
    let head: Vec<i64> = first
        .split(' ')
        .skip(1)
        .map(|v| v.parse().unwrap())
        .collect();
    let (seed, mode, cx0, cz0, n) = (
        head[0],
        head[1] as i32,
        head[2] as i32,
        head[3] as i32,
        head[4] as i32,
    );
    let mut out = vec![first.to_owned()];
    let mut blocks = TestBlocks {
        mode,
        existing: Some((cx0, cz0, cx0 + n, cz0 + n)),
        ..Default::default()
    };
    let mut tiles = TestTiles::default();
    let mut g = MapGenNetherBridge::new(NetherBridgeKind);
    let mut r = JavaRandom::new(seed);
    let half = n / 2;
    for phase in 0..2 {
        let xa = cx0 + phase * half;
        let xb = xa + half;
        for cx in xa..xb {
            for cz in cz0..cz0 + n {
                g.generate(seed, cx, cz);
            }
        }
        dump_starts(&g, false, &mut out);
        for cx in xa..xb {
            for cz in cz0..cz0 + n {
                let mut world = World::new(&mut blocks, &mut tiles);
                let res = g.generate_structures_in_chunk(&mut world, &mut r, cx, cz);
                out.push(format!("G {} {} {} {}", cx, cz, res as i32, r.next_int_raw()));
            }
        }
        dump_starts(&g, false, &mut out);
    }
    let mut q = JavaRandom::new(seed ^ 99);
    for i in 0..60 {
        let x = (cx0 + q.next_int(n)) * 16 + q.next_int(16);
        let y = 40 + q.next_int(50);
        let z = (cz0 + q.next_int(n)) * 16 + q.next_int(16);
        if i < 6 {
            let c = g.find_nearest(seed, x, y, z);
            out.push(format!("NEAR {} {} {} {}", x, y, z, pos(c)));
        }
        out.push(format!(
            "IN {} {} {} {}",
            x,
            y,
            z,
            g.is_inside_structure(x, y, z) as i32
        ));
    }
    for entry in g.coord_map.order() {
        let start = g.coord_map.value_at(entry);
        let b = start.components[start.components.len() / 2]
            .base()
            .bounding_box;
        out.push(format!(
            "IN2 {} {}",
            g.is_inside_structure(b.min_x, b.min_y, b.min_z) as i32,
            g.is_inside_structure(b.max_x + 1, b.max_y, b.max_z) as i32
        ));
    }
    out.push(format!("STAT {} {}", blocks.rand_calls, blocks.scheduled));
    dump_world(&blocks, &tiles, true, &mut out);
    out
}

/// With the End on, a stronghold of any terrain has its portal room; without, Beta 1.9 pre6's
/// has one by luck and Beta 1.8.1's never.
#[test]
fn late_every_stronghold_leads_to_the_end_where_there_is_one() {
    use super::Edition;
    let rooms = |edition, portal| {
        (0..60)
            .filter(|&seed| {
                let mut kind = StrongholdKind::new(layer(0));
                (kind.edition, kind.portal) = (edition, portal);
                let start = kind.get_structure_start(seed, &mut JavaRandom::new(seed), 50, 3);
                let mut classes = start.components.iter().map(|piece| piece.class_name());
                classes.any(|name| name == "ComponentStrongholdPortalRoom")
            })
            .count()
    };
    for edition in [Edition::Pre6, Edition::Adventure, Edition::Release] {
        assert_eq!(rooms(edition, true), 60);
    }
    let lucky = rooms(Edition::Pre6, false);
    assert!(lucky > 0 && lucky < 60, "{lucky}");
    assert_eq!(rooms(Edition::Adventure, false), 0);
}
