//! The layered terrain against Beta 1.9 pre6 itself. Each test runs the client's copy of a
//! port on what the Java harness ran the game's own classes on, and compares what comes out
//! with what Java wrote: bit for bit where it is a number, id for id where it is a block.
//!
//! Java's values are in `tests/fixtures/worldgen-1.0`, cut from the ports' golden files (the
//! README there says how).
use super::{
    Land, carvers,
    features::{self, UNSWAPPED},
    layers::Layers,
    terrain::Terrain,
    trees,
};
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, ChunkKey},
    chunk::Chunk,
    decoration::tests::Area,
    generation::Generator,
    rules::{RuleSet, Rules, WorldGen},
    worldgen::{structures::framework::JavaRandomExt, substitute},
};
use glam::IVec3;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::Arc,
};

/// The lines of a fixture. A run of a dump's blocks up a column, `b x y z id meta n`, is
/// given back as the `B x y z id meta` lines Java wrote.
pub(crate) fn fixture(bytes: &[u8]) -> Vec<String> {
    let mut text = String::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_string(&mut text)
        .expect("a fixture");
    let mut lines = Vec::new();
    for line in text.lines() {
        let Some(run) = line.strip_prefix("b ") else {
            lines.push(line.to_owned());
            continue;
        };
        let v: Vec<i32> = run.split(' ').map(|n| n.parse().unwrap()).collect();
        for y in v[1]..v[1] + v[5] {
            lines.push(format!("B {} {} {} {} {}", v[0], y, v[2], v[3], v[4]));
        }
    }
    lines
}

/// Release 1.0's rules for the land, as the preset has them.
fn release() -> Arc<WorldGen> {
    Rules::resolve(&RuleSet::of("1.0")).unwrap().worldgen
}

fn ints(line: &str) -> Vec<i32> {
    line.split(' ').map(|v| v.parse().unwrap()).collect()
}

/// The port's `layers_match_java`, for part of its dump: three seeds, the biomes at both
/// scales (GenLayer's block layer and its quarter layer), temperatures and rainfall as floats
/// and as the raw layer, in rectangles, whole chunks and single columns; and two of the
/// rectangles round a corner test of GenLayerMushroomIsland. `Land::columns`, which is what
/// the client asks, is held to the same chunks.
#[test]
fn layers_are_java_s() {
    let text = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/layers.txt.gz"
    ));
    let mut lines = text.iter();
    let rules = release();
    let mut cache: HashMap<i64, Land> = HashMap::new();
    let mut counts: HashMap<char, usize> = HashMap::new();
    while let Some(head) = lines.next() {
        let parts: Vec<&str> = head.split(' ').collect();
        let kind = parts[0].chars().next().unwrap();
        let seed: i64 = parts[1].parse().unwrap();
        let land = cache
            .entry(seed)
            .or_insert_with(|| Land::new(seed, &rules));
        let layers = &land.layers;
        let int = |i: usize| parts[i].parse::<i32>().unwrap();
        let bits = |values: Vec<f32>| -> Vec<i32> {
            values.into_iter().map(|f| f.to_bits() as i32).collect()
        };
        match kind {
            'B' | 'Q' | 'T' | 'R' | 't' | 'r' => {
                let (x, z, w, h) = (int(2), int(3), int(4), int(5));
                let want = ints(lines.next().unwrap());
                assert_eq!(want.len(), (w * h) as usize);
                let ids = |ids: Vec<u8>| ids.into_iter().map(i32::from).collect();
                let got: Vec<i32> = match kind {
                    'B' => ids(layers.biomes(x, z, w, h)),
                    'Q' => ids(layers.biomes_quarter(x, z, w, h)),
                    'T' => bits(layers.temperatures(x, z, w, h)),
                    'R' => bits(layers.rainfall(x, z, w, h)),
                    't' => layers.temperatures_raw(x, z, w, h),
                    _ => layers.rainfall_raw(x, z, w, h),
                };
                assert!(got == want, "mismatch: {head}");
            }
            'P' => {
                let (x, z) = (int(2), int(3));
                assert_eq!(i32::from(layers.biome_at(x, z)), int(4), "{head}");
                assert_eq!(layers.temperature_at(x, z).to_bits() as i32, int(5), "{head}");
                assert_eq!(layers.rainfall_at(x, z).to_bits() as i32, int(6), "{head}");
                let cold = !(f32::from_bits(int(5) as u32) > 0.15);
                assert_eq!(layers.is_cold_at(x, z), cold, "{head}");
                // What the client asks of a column.
                assert_eq!(i32::from(land.biome_at(x, z)), int(4), "{head}");
                assert_eq!(land.temperature_at(x, z).to_bits() as i32, int(5), "{head}");
                assert_eq!(land.snows(x, z), cold, "{head}");
            }
            'C' | 'D' => {
                let (cx, cz) = (int(2), int(3));
                let want = ints(lines.next().unwrap());
                let columns = land.columns(cx, cz);
                let got: Vec<i32> = if kind == 'C' {
                    assert!(columns.biomes.iter().map(|b| i32::from(*b)).eq(want.iter().copied()));
                    layers
                        .biomes(cx * 16, cz * 16, 16, 16)
                        .into_iter()
                        .map(i32::from)
                        .collect()
                } else {
                    assert_eq!(bits(columns.temperature.to_vec()), want, "{head}");
                    bits(layers.temperatures(cx * 16, cz * 16, 16, 16))
                };
                assert!(got == want, "mismatch: {head}");
            }
            _ => panic!("unknown line: {head}"),
        }
        *counts.entry(kind).or_default() += 1;
    }
    assert_eq!(cache.len(), 3);
    for kind in ['B', 'Q', 'T', 'R', 't', 'r', 'C', 'D'] {
        assert!(counts[&kind] >= 8, "{kind}: {counts:?}");
    }
    assert_eq!(counts[&'P'], 360);
}

/// The port's `find_and_viable_match_java`, for part of its dump: WorldChunkManager's
/// func_35556_a (where the spawn and the strongholds look for a biome, and the random number
/// that follows) and areBiomesViable (villages and strongholds).
#[test]
fn biomes_are_found_where_java_finds_them() {
    let text = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/find.txt.gz"
    ));
    let spawn: [u8; 3] = [4, 6, 5];
    let strong: [u8; 4] = [2, 4, 3, 6];
    let village: [u8; 2] = [1, 2];
    let mut cache: HashMap<i64, Layers> = HashMap::new();
    let (mut finds, mut found, mut viables) = (0, 0, 0);
    for line in &text {
        let parts: Vec<&str> = line.split(' ').collect();
        let seed: i64 = parts[1].parse().unwrap();
        let layers = cache.entry(seed).or_insert_with(|| Layers::new(seed));
        let x: i32 = parts[2].parse().unwrap();
        let z: i32 = parts[3].parse().unwrap();
        let radius: i32 = parts[4].parse().unwrap();
        if parts[0] == "F" {
            let list: &[u8] = if parts[5] == "0" { &spawn } else { &strong };
            let mut random = JavaRandom::new(parts[6].parse().unwrap());
            let got = layers.find_biome_position(x, z, radius, list, &mut random);
            let rest = if parts[7] == "null" {
                assert_eq!(got, None, "{line}");
                8
            } else {
                let at = (parts[7].parse().unwrap(), parts[8].parse().unwrap());
                assert_eq!(got, Some(at), "{line}");
                found += 1;
                9
            };
            assert_eq!(random.next_int_raw(), parts[rest].parse::<i32>().unwrap(), "{line}");
            finds += 1;
        } else {
            let viable = |allowed: &[u8]| layers.are_biomes_viable(x, z, radius, allowed);
            assert_eq!(viable(&village), parts[5] == "true", "{line}");
            assert_eq!(viable(&strong), parts[6] == "true", "{line}");
            viables += 2;
        }
    }
    assert!(finds == 40 && found >= 2 && viables == 800, "{finds} {found} {viables}");
}

fn hex_bytes(line: &str, tag: &str) -> Vec<u8> {
    let (head, body) = line.split_once(' ').unwrap();
    assert_eq!(head, tag);
    (0..body.len() / 2)
        .map(|i| u8::from_str_radix(&body[i * 2..i * 2 + 2], 16).unwrap())
        .collect()
}

/// The port's `chunks_match_java`, for five of its chunks (three worlds; one chunk with ice,
/// one of a mushroom island): given the biome and temperature arrays Java's WorldChunkManager
/// gave ChunkProviderGenerate, the noise field bit for bit, the blocks after generateTerrain,
/// and the blocks after replaceBlocksForBiome, under the Release 1.0 preset's rules.
///
/// Then the whole of it as the client runs it: where the client's own layers give those same
/// arrays, `Land::blocks` without its carvers is Java's chunk, with Oxide's block for what it
/// lacks (grass for mycelium).
#[test]
fn terrain_is_java_s() {
    let text = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/terrain.txt.gz"
    ));
    let rules = release();
    assert_eq!(rules.sea_level, 63);
    let uncarved = WorldGen {
        caves: false,
        ravines: false,
        // The land of the worlds without the newer blocks, whose mycelium is grass.
        own_blocks: false,
        big_mushrooms: false,
        ..(*rules).clone()
    };
    let mut lines = text.iter().peekable();
    let mut seen = [false; 256];
    let (mut chunks, mut whole) = (0, 0);
    while let Some(world) = lines.next() {
        let head: Vec<&str> = world.split(' ').collect();
        assert_eq!(head[0], "world");
        let seed: i64 = head[1].parse().unwrap();
        let height: usize = head[2].parse().unwrap();
        let sea: i32 = head[3].parse().unwrap();
        assert_eq!((height, sea), (128, 63));
        let terrain = Terrain::with(seed, height, sea);
        let land = Land::new(seed, &rules);
        while lines.peek().is_some_and(|line| line.starts_with("chunk")) {
            let c: Vec<&str> = lines.next().unwrap().split(' ').collect();
            let (cx, cz): (i32, i32) = (c[1].parse().unwrap(), c[2].parse().unwrap());
            let list = |line: &str, tag: &str| -> Vec<u8> {
                let mut parts = line.split(' ');
                assert_eq!(parts.next(), Some(tag));
                parts.map(|v| v.parse().unwrap()).collect()
            };
            let quarter = list(lines.next().unwrap(), "quarter");
            let biomes = list(lines.next().unwrap(), "block");
            let hex = |line: &str, tag: &str| -> Vec<u64> {
                let values = line.strip_prefix(tag).unwrap().split(' ');
                values.map(|v| u64::from_str_radix(v, 16).unwrap()).collect()
            };
            let temps: Vec<f32> = hex(lines.next().unwrap(), "temps ")
                .into_iter()
                .map(|bits| f32::from_bits(bits as u32))
                .collect();
            let noise = hex(lines.next().unwrap(), "noise ");
            let stage1 = hex_bytes(lines.next().unwrap(), "stage1");
            let want = hex_bytes(lines.next().unwrap(), "blocks");
            assert_eq!((quarter.len(), biomes.len(), temps.len()), (100, 256, 256));
            assert_eq!(want.len(), 16 * height * 16);
            let at = format!("seed {seed} chunk {cx} {cz}");

            let field = terrain.noise_field(
                cx.wrapping_mul(4),
                0,
                cz.wrapping_mul(4),
                5,
                height / 8 + 1,
                5,
                &quarter,
            );
            assert_eq!(field.len(), noise.len(), "{at}");
            for (i, (got, want)) in field.iter().zip(&noise).enumerate() {
                assert_eq!(got.to_bits(), *want, "{at} noise {i}");
            }
            let mut raw = vec![0; want.len()];
            terrain.terrain(cx, cz, &quarter, &mut raw);
            if let Some(i) = (0..raw.len()).find(|&i| raw[i] != stage1[i]) {
                panic!("{at} generateTerrain block {i}: {} vs {}", raw[i], stage1[i]);
            }
            let got = terrain.chunk(&rules, cx, cz, &quarter, &biomes, &temps);
            if let Some(i) = (0..want.len()).find(|&i| got[i] != want[i]) {
                panic!(
                    "{at} block {i} (x {} z {} y {}): {} vs {}",
                    i / height / 16,
                    i / height % 16,
                    i % height,
                    got[i],
                    want[i]
                );
            }
            for &b in &want {
                seen[usize::from(b)] = true;
            }
            chunks += 1;

            // The client's own way to the same chunk.
            let columns = land.columns(cx, cz);
            let own = land.layers.biomes_quarter(
                cx.wrapping_mul(4).wrapping_sub(2),
                cz.wrapping_mul(4).wrapping_sub(2),
                10,
                10,
            );
            if own == quarter && columns.biomes[..] == biomes[..] && columns.temperature[..] == temps[..] {
                let swapped: Vec<u8> = want
                    .iter()
                    .map(|&id| if id > 96 { substitute::block(id, 0).0 } else { id })
                    .collect();
                assert!(land.blocks(&uncarved, cx, cz) == swapped, "{at}: Land::blocks");
                whole += 1;
            }
        }
    }
    assert_eq!(chunks, 5);
    // Every block the two passes write: stone, grass, dirt, bedrock, still water, sand,
    // sandstone, ice, mycelium.
    for id in [0, 1, 2, 3, 7, 9, 12, 24, 79, 110] {
        assert!(seen[id], "no chunk of the fixture holds block {id}");
    }
    assert!(whole >= 2, "{whole} chunks were Java's own biomes");
}

/// Harness.FakeManager.getBiomeGenAt(x, z).topBlock: plains, desert, mushroom island.
fn top_block(x: i32, z: i32) -> u8 {
    match ((x >> 3) + (z >> 3)).rem_euclid(3) {
        0 => 2,
        1 => 12,
        _ => 110,
    }
}

/// Harness.input: the chunk the carvers are let into. Kind 0 is hills of stone under dirt and
/// grass with water to 63; kind 1 is all stone.
fn carver_input(kind: i32, cx: i32, cz: i32) -> Vec<u8> {
    let mut b = vec![0u8; 32768];
    for x in 0..16 {
        for z in 0..16 {
            let wx = cx.wrapping_mul(16).wrapping_add(x);
            let wz = cz.wrapping_mul(16).wrapping_add(z);
            let mix = wx
                .wrapping_mul(3)
                .wrapping_add(wz.wrapping_mul(5))
                .wrapping_add((wx >> 2).wrapping_mul(wz >> 3));
            let h = 60 + mix.rem_euclid(13);
            for y in 0..128 {
                let id = if kind == 1 || y <= h - 4 {
                    1
                } else if y < h {
                    3
                } else if y == h {
                    2
                } else if y < 63 {
                    9
                } else if y == 63 {
                    8
                } else {
                    0
                };
                b[((x * 16 + z) * 128 + y) as usize] = id;
            }
        }
    }
    b
}

/// The port's `carvers_match_java`, for 48 of its runs (the most carved and some ordinary
/// ones of each kind): MapGenCaves, MapGenRavine and the two in ChunkProviderGenerate's
/// order, with Java's 40, 15 and 50, in both of the harness's chunks. A run of ravines alone
/// is also made with `worldgen::ravine`, which carves them into the climate terrain.
#[test]
fn caves_and_ravines_are_java_s() {
    let text = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/carvers.txt.gz"
    ));
    let rules = release();
    assert_eq!((rules.cave_frequency, rules.ravine_rarity), (40, 50));
    let mut changed = [0; 6];
    for line in &text {
        let mut parts = line.split(' ');
        let seed: i64 = parts.next().unwrap().parse().unwrap();
        let cx: i32 = parts.next().unwrap().parse().unwrap();
        let cz: i32 = parts.next().unwrap().parse().unwrap();
        let kind: i32 = parts.next().unwrap().parse().unwrap();
        let mode: i32 = parts.next().unwrap().parse().unwrap();
        let diffs: usize = parts.next().unwrap().parse().unwrap();
        let mut expected = Vec::with_capacity(32768);
        for run in parts.next().unwrap().split(',') {
            let (id, count) = run.split_once(':').unwrap();
            let id: u8 = id.parse().unwrap();
            expected.extend(std::iter::repeat_n(id, count.parse().unwrap()));
        }
        assert_eq!(expected.len(), 32768);
        let before = carver_input(kind, cx, cz);
        let mut blocks = before.clone();
        if mode == 0 || mode == 2 {
            let (most, rarity) = (rules.cave_frequency, carvers::CAVE_RARITY);
            carvers::caves(seed, cx, cz, &mut blocks, most, rarity, &top_block);
        }
        if mode == 1 || mode == 2 {
            carvers::ravines(seed, cx, cz, &mut blocks, rules.ravine_rarity, &top_block);
        }
        let at = format!("seed {seed} chunk ({cx}, {cz}) kind {kind} mode {mode}");
        if let Some(i) = (0..32768).find(|&i| blocks[i] != expected[i]) {
            panic!(
                "{at}: block {i} (x {} z {} y {}) is {} but Java has {}",
                i >> 11,
                (i >> 7) & 15,
                i & 127,
                blocks[i],
                expected[i]
            );
        }
        let ours = blocks.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert_eq!(ours, diffs, "{at}: the input is not the harness's");
        if mode == 1 {
            let mut blocks = before.clone();
            crate::worldgen::ravine::ravines(seed, cx, cz, &mut blocks, 50, &top_block);
            assert!(blocks == expected, "{at}: worldgen::ravine");
        }
        if diffs > 0 {
            changed[(kind * 3 + mode) as usize] += 1;
        }
    }
    assert_eq!(text.len(), 48);
    assert!(changed.iter().all(|runs| *runs >= 5), "{changed:?}");
}

/// A world in memory of the chunks from (`x0`, `z0`) to (`x1`, `z1`), each column filled by
/// `base`.
fn area<'a>(
    generator: &'a Generator,
    (x0, z0): ChunkKey,
    (x1, z1): ChunkKey,
    base: impl Fn(i32, i32, i32) -> u8,
) -> Area<'a> {
    let mut area = Area::new(generator);
    for cx in x0..=x1 {
        for cz in z0..=z1 {
            let mut chunk = Chunk::new();
            let c = Arc::make_mut(&mut chunk);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        c.block[((x * 16 + z) * 128 + y) as usize] =
                            base(cx * 16 + x, y, cz * 16 + z);
                    }
                }
            }
            area.chunks.insert((cx, cz), chunk);
        }
    }
    area
}

/// The port's `minable_matches_java`, for its first 60 streams (180 veins, sizes 0 to 33):
/// WorldGenMinable of Beta 1.9 pre6 against the vein the layered decorator uses, which is the
/// client's own Beta 1.7.3 vein started four blocks lower (the two versions differ by
/// `nextInt(3) - 2` against `+ 2`, and by nothing else). Every block replaced, and the random
/// number after each stream.
#[test]
fn ore_veins_are_java_s() {
    let text = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/minable.txt.gz"
    ));
    let generator = Generator::new(0);
    // The harness's stone: seven blocks in eight.
    let stone = |x: i32, y: i32, z: i32| {
        let mix = x
            .wrapping_mul(31)
            .wrapping_add(y.wrapping_mul(17))
            .wrapping_add(z.wrapping_mul(13));
        if mix & 7 != 0 { block::STONE } else { block::AIR }
    };
    let (mut cases, mut positions, mut streams) = (0, 0, 0);
    let mut lines = text.iter().peekable();
    while let Some(first) = lines.peek() {
        let v: Vec<i64> = first.split(' ').map(|s| s.parse().unwrap()).collect();
        let (seed, cx, cz) = (v[0], v[3] as i32 >> 4, v[5] as i32 >> 4);
        // One world and one random for the stream: the vein of each call is put back to stone.
        let mut world = area(&generator, (cx - 1, cz - 1), (cx + 2, cz + 2), stone);
        let mut w = Blocks::new(&mut world, JavaRandom::new(seed), JavaRandom::new(0));
        let mut call_of_case = 0;
        loop {
            let line = lines.next().unwrap();
            if let Some(next) = line.strip_prefix("next ") {
                let next: i64 = next.parse().unwrap();
                assert_eq!(w.random.long(), next, "random state after the vein");
                streams += 1;
                break;
            }
            let v: Vec<i64> = line.split(' ').map(|s| s.parse().unwrap()).collect();
            let (size, call) = (v[1] as i32, v[2]);
            assert_eq!((v[0], call), (seed, call_of_case));
            call_of_case += 1;
            // The harness draws the position from the same random before each call.
            for _ in 0..3 {
                w.int(16);
            }
            let (x, y, z) = (v[3] as i32, v[4] as i32, v[5] as i32);
            w.ore(IVec3::new(x, y - 4, z), block::DIAMOND_ORE, size, true);
            let mut got = Vec::new();
            for (&(cx, cz), chunk) in &mut w.level.chunks {
                for (i, id) in Arc::make_mut(chunk).block.iter_mut().enumerate() {
                    let (bx, by, bz) = ((i >> 11) as i32, (i & 127) as i32, (i >> 7 & 15) as i32);
                    let at = [cx * 16 + bx, by, cz * 16 + bz];
                    if *id == block::DIAMOND_ORE {
                        got.push(at);
                        *id = block::STONE;
                    }
                    assert_eq!(*id, stone(at[0], at[1], at[2]), "{line}: {at:?}");
                }
            }
            assert_eq!(w.level.chunks.len(), 16, "{line}: the vein left its chunks");
            let mut expected: Vec<[i32; 3]> = v[7..]
                .chunks(3)
                .map(|c| [c[0] as i32, c[1] as i32, c[2] as i32])
                .collect();
            assert_eq!(expected.len(), v[6] as usize);
            expected.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, expected, "seed {seed} size {size} call {call} at ({x}, {y}, {z})");
            cases += 1;
            positions += expected.len();
        }
    }
    assert_eq!((cases, streams), (180, 60));
    assert!(positions > 1000, "{positions}");
}

/// `DecoWorld.hash` of the decorator's Java harness.
fn hash(a: i32, b: i32, c: i32, salt: i32) -> i32 {
    let mut h = a.wrapping_mul(73856093)
        ^ b.wrapping_mul(19349663)
        ^ c.wrapping_mul(83492791)
        ^ salt.wrapping_mul(0x9E3779B1u32 as i32);
    h ^= ((h as u32) >> 13) as i32;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= ((h as u32) >> 15) as i32;
    h & 0x7fffffff
}

/// What stands for mycelium in the decorator's world here. Oxide knows nothing of block 110
/// (its terrain swaps it for grass before anything is decorated), and the three generators
/// replayed treat it as they treat any solid, opaque block they neither grow on nor replace:
/// cobblestone is one, and the harness's world has none.
const MYCELIUM_HERE: u8 = block::COBBLESTONE;

/// `DecoWorld.base`, mode 0: the untouched terrain of the decorator's harness. Ground at 57
/// to 69 with water to 62, in patches topped with sand, clay, mycelium, gravel or grass, over
/// stone with pockets of air, water, lava and gravel.
fn deco_base(x: i32, y: i32, z: i32) -> u8 {
    if !(0..128).contains(&y) {
        return 0;
    }
    if y == 0 {
        return 7;
    }
    let s = 57 + hash(x >> 3, z >> 3, 0, 1) % 12 + i32::from(hash(x >> 1, z >> 1, 0, 2) % 5 == 0);
    let soil = hash(x >> 4, z >> 4, 0, 3) % 8;
    if y > s {
        return if y <= 62 { 9 } else { 0 };
    }
    if y == s {
        if soil == 0 {
            return 12;
        }
        if s < 62 {
            return if soil == 3 { 82 } else { 3 };
        }
        return match soil {
            1 => MYCELIUM_HERE,
            2 => 13,
            _ => 2,
        };
    }
    if y >= s - 3 {
        return if soil == 0 { 12 } else { 3 };
    }
    match hash(x >> 2, y >> 2, z >> 2, 4) % 100 {
        0..=11 => 0,
        12 => 9,
        13 => 11,
        14 | 15 => 13,
        _ => 1,
    }
}

/// The port's `generator` test of one WorldGen class, for the first of its three seeds: 400
/// calls at places drawn from the same random the generator then draws from, in one world
/// that keeps what each call wrote. Compared with Java: what each call returned, the random
/// number after the last, and every block of the world (what Java wrote, and nothing else
/// changed). `start` is how the harness chose a call's height: 'T' the top solid block, 'H'
/// World.getHeightValue.
fn replay(
    expected: Vec<String>,
    start: char,
    run: impl Fn(&mut Blocks<Area>, i32, i32, i32) -> bool,
) {
    assert_eq!(expected[0], "SEED 0");
    let generator = Generator::new(0);
    let mut world = area(&generator, (-5, -5), (4, 4), deco_base);
    let loaded = world.chunks.len();
    // Chunk.heightMap: one above the highest block that stops any light (Block.lightOpacity
    // of Beta 1.9 pre6; of the blocks in this world, all but air, vines and the fluids' 3).
    let height = |w: &mut Blocks<Area>, x: i32, z: i32| {
        (0..128)
            .rev()
            .find(|&y| !matches!(w.id(IVec3::new(x, y, z)), block::AIR | features::VINE))
            .map_or(0, |y| y + 1)
    };
    UNSWAPPED.set(true);
    let mut w = Blocks::new(&mut world, JavaRandom::new(0), JavaRandom::new(0));
    let mut returned = String::new();
    for _ in 0..400 {
        let x = w.int(96) - 48;
        let z = w.int(96) - 48;
        let _ = w.int(4);
        let _ = w.int(128);
        let y = match start {
            'T' => features::top_solid_block(&mut w, x, z),
            _ => height(&mut w, x, z),
        };
        returned.push(if run(&mut w, x, y, z) { '1' } else { '0' });
    }
    let next = w.random.long();
    UNSWAPPED.set(false);
    assert_eq!(format!("RET {returned}"), expected[1]);
    assert_eq!(format!("RNG {next}"), expected[2]);
    assert!(returned.contains('1') && returned.contains('0'));
    let mut written: HashMap<[i32; 3], (u8, u8)> = HashMap::new();
    for line in &expected[3..] {
        let v: Vec<i32> = line.strip_prefix("B ").unwrap().split(' ').map(|n| n.parse().unwrap()).collect();
        written.insert([v[0], v[1], v[2]], (v[3] as u8, v[4] as u8));
    }
    assert!(written.len() > 1000);
    assert_eq!(world.chunks.len(), loaded, "a generator left the world");
    let mut kinds = HashSet::new();
    let mut found = 0;
    for (&(cx, cz), chunk) in &world.chunks {
        for x in cx * 16..cx * 16 + 16 {
            for z in cz * 16..cz * 16 + 16 {
                for y in 0..128 {
                    let mut got = chunk.get_block(IVec3::new(x, y, z));
                    // The harness's world is blocks and nothing else. Oxide's runs
                    // BlockLeaves.onBlockRemoval as the game does, where a trunk goes through
                    // a crown: the leaves round it are marked to be looked at (8).
                    if got.0 == block::LEAVES {
                        got.1 &= 7;
                    }
                    let want = match written.get(&[x, y, z]) {
                        Some(&block) => {
                            found += 1;
                            kinds.insert(block.0);
                            block
                        }
                        None => (deco_base(x, y, z), 0),
                    };
                    assert_eq!(got, want, "block at {x} {y} {z}");
                }
            }
        }
    }
    assert_eq!(found, written.len(), "Java wrote outside the world loaded here");
    assert!(!kinds.contains(&110) && !kinds.contains(&MYCELIUM_HERE));
}

/// WorldGenSand as BiomeDecorator makes it (`new WorldGenSand(7, sand)`), with
/// World.getTopSolidOrLiquidBlock for its height.
#[test]
fn sand_discs_are_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/gen_sand.txt.gz"
    ));
    replay(expected, 'T', |w, x, y, z| features::sand(w, x, y, z, 7, block::SAND, true));
}

/// WorldGenClay as BiomeDecorator makes it (`new WorldGenClay(4)`).
#[test]
fn clay_discs_are_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/gen_clay.txt.gz"
    ));
    replay(expected, 'T', |w, x, y, z| features::clay(w, x, y, z, 4, true));
}

/// WorldGenSwamp, with its vines hung: the swap for what Oxide lacks is off, so that every
/// block is Java's.
#[test]
fn swamp_trees_are_java_s() {
    let expected = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/gen_swamp.txt.gz"
    ));
    assert!(expected.iter().any(|line| line.ends_with(" 106 8")));
    replay(expected, 'H', |w, x, y, z| trees::swamp(w, x, y, z));
}
