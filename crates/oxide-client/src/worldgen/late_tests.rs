//! Whole decorated chunks against the game's own classes: Alpha 1.2.6, Beta 1.8.1 and Release
//! 1.0, each by its preset's land. The Java side is `scripts/TraceOldLand.java`, which loads a
//! square of chunks through the game's own World, X outer and Z inner, and writes down every
//! populated chunk. `tests/fixtures/worldgen-old` holds a hash of each chunk's blocks and of its
//! metadata, and its chests and spawners.
use super::{
    decoration::tests::{Area, FNV, fnv, with_stack},
    generation::{Biome, Generator},
    layered::tests::fixture,
};
use crate::{
    late::{Groups, Opened},
    nbt::Tag,
    rules::{RuleSet, Rules, WorldGen},
};
use glam::IVec3;
use std::sync::Arc;

pub(crate) fn preset(id: &str) -> Arc<WorldGen> {
    Rules::resolve(&RuleSet::of(id)).unwrap().worldgen
}

/// The square of `n` by `n` chunks from (`x0`, `z0`), loaded as the harness loads it.
fn square(generator: &Generator, x0: i32, z0: i32, n: i32) -> Area<'_> {
    let mut area = Area::new(generator);
    for x in x0..x0 + n {
        for z in z0..z0 + n {
            area.load((x, z));
        }
    }
    area
}

/// A chest or spawner as the harness writes it.
fn tile_line(tag: &Tag) -> String {
    let (x, y, z) = (tag.int("x"), tag.int("y"), tag.int("z"));
    let kind = tag.string("id");
    let mut line = match kind {
        "Chest" => format!("TileEntityChest {x} {y} {z}"),
        _ => format!(
            "TileEntityMobSpawner {x} {y} {z} {}",
            tag.string("EntityId")
        ),
    };
    for item in tag.list("Items") {
        line.push_str(&format!(
            " {}={}:{}:{}",
            item.byte("Slot"),
            item.short("id"),
            item.byte("Count"),
            item.short("Damage")
        ));
    }
    line
}

/// Where the first blocks differ from the harness's whole dump of a world, `<dir>/<name>.bin`,
/// for looking into a hash that is not Java's.
fn explain(area: &Area, dir: &str, name: &str) -> String {
    let bytes = std::fs::read(format!("{dir}/{name}.bin")).unwrap();
    let mut at = 0;
    let int = |at: usize| i32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    let mut out = String::new();
    while at < bytes.len() {
        let (cx, cz) = (int(at), int(at + 4));
        let blocks = &bytes[at + 8..at + 8 + 32768];
        let metas = &bytes[at + 8 + 32768..at + 8 + 65536];
        let chunk = &area.chunks[&(cx, cz)];
        let mut differ = std::collections::BTreeMap::new();
        for i in 0..32768_usize {
            let p = IVec3::new((i >> 11) as i32, (i & 127) as i32, (i >> 7 & 15) as i32);
            let ours = chunk.get_block(p);
            if ours != (blocks[i], metas[i]) {
                let entry = differ
                    .entry(((blocks[i], metas[i]), ours))
                    .or_insert((0, p + IVec3::new(cx * 16, 0, cz * 16)));
                entry.0 += 1;
            }
        }
        if !differ.is_empty() {
            out.push_str(&format!(
                "chunk {cx} {cz}: (java, ours): (count, first) {differ:?}\n"
            ));
        }
        at += 8 + 65536;
        at += 4 + int(at) as usize;
    }
    out
}

/// A block without what does not follow from the seed alone, or is not of the land: how far a
/// fluid has flowed when the harness looks (and the cobwebs lava may have burnt through), plants
/// that ask the light Java's queue had spread by then, and grass a lake uncovered by the same
/// light. A chest's facing and the mark on a leaf to look for its tree are the game's of each
/// version, and Oxide's are Beta 1.7.3's. `pack.py` does the same to Java's.
fn settled((id, meta): (u8, u8)) -> [u8; 2] {
    match id {
        8..=11 | 30 | 31 | 37..=40 => [0, 0],
        2 => [3, 0],
        18 => [18, meta & 7],
        54 => [54, 0],
        _ => [id, meta],
    }
}

/// The worlds of the fixture made with a preset, chunk by chunk: all but a chunk or two of each
/// are Java's once settled (`settled`), which is where lava met water in another order, and
/// `exact` of them as they are.
fn compare(id: &str, text: &[String], least_exact: usize) {
    let _held = Opened::new(Groups::all());
    let mut lines = text.iter().peekable();
    let mut wrong = String::new();
    let (mut chunks, mut exact) = (0, 0);
    while let Some(head) = lines.next() {
        let v: Vec<&str> = head.split(' ').collect();
        assert_eq!(v[0], "world", "{head}");
        let int = |i: usize| v[i].parse::<i32>().unwrap();
        let ours = v[1] == id;
        let generator = Generator::ruled(v[3].parse().unwrap(), preset(v[1]));
        let area = if ours {
            square(&generator, int(4), int(5), int(6))
        } else {
            Area::new(&generator)
        };
        let mut bad = 0;
        while let Some(line) = lines.next_if(|line| !line.starts_with("world ")) {
            if !ours {
                continue;
            }
            let c: Vec<&str> = line.split(' ').collect();
            if c[0] == "tile" {
                let want = &line[5..];
                if !area.tiles.iter().any(|tag| tile_line(tag) == want) {
                    let near = area.tiles.iter().map(tile_line);
                    let near: Vec<String> = near
                        .filter(|l| l.split(' ').take(4).eq(c[1..5].iter().copied()))
                        .collect();
                    wrong.push_str(&format!("{head}: {want}, ours {near:?}\n"));
                }
                continue;
            }
            let key = (c[1].parse().unwrap(), c[2].parse().unwrap());
            assert!(area.populated.contains(&key), "{head}: {line}");
            let chunk = &area.chunks[&key];
            let block = |i: i32| chunk.get_block(IVec3::new(i >> 11, i & 127, i >> 7 & 15));
            let raw: Vec<u8> = (0..32768).flat_map(|i| <[u8; 2]>::from(block(i))).collect();
            let still: Vec<u8> = (0..32768).flat_map(|i| settled(block(i))).collect();
            let [raw, still] = [raw, still].map(|b| format!("{:016x}", fnv(FNV, &b)));
            chunks += 1;
            exact += usize::from(raw == c[3]);
            bad += usize::from(still != c[4]);
        }
        if bad > 2 {
            wrong.push_str(&format!("{head}: {bad} chunks are not Java's\n"));
            if let Ok(dir) = std::env::var("OXIDE_OLD_LAND") {
                wrong.push_str(&explain(&area, &dir, v[2]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
    println!("{id}: {exact} of {chunks} chunks to the block");
    assert!(
        chunks >= 100 && exact >= least_exact,
        "{id}: {exact} of {chunks} exact"
    );
}

fn whole_chunks() -> Vec<String> {
    fixture(include_bytes!(
        "../../tests/fixtures/worldgen-old/chunks.txt.gz"
    ))
}

/// Alpha 1.2.6's land by its preset: shores, veins, lakes, trees, and the rest of populate.
#[test]
fn late_alpha_chunks_are_java_s() {
    with_stack(|| compare("a1.2.6", &whole_chunks(), 36));
}

/// Beta 1.8.1's by its preset: its biome layers and its own structures, of their own blocks.
#[test]
fn late_adventure_chunks_are_java_s() {
    with_stack(|| compare("b1.8.1", &whole_chunks(), 200));
}

/// Release 1.0's by its preset, with its structures' own blocks, its plants and its mycelium.
#[test]
fn late_release_chunks_are_java_s() {
    with_stack(|| compare("1.0", &whole_chunks(), 200));
}

/// How many blocks of `ids` the populated chunks hold.
fn count(area: &Area, ids: &[u8]) -> usize {
    let chunks = area.populated.iter().map(|key| &area.chunks[key]);
    chunks
        .map(|c| c.block.iter().filter(|id| ids.contains(id)).count())
        .sum()
}

/// The populated chunks, settled, with nothing where one of `without` is.
fn land_without(area: &Area, without: &[u8]) -> Vec<[u8; 2]> {
    let mut land = Vec::new();
    for key in &area.populated {
        for i in 0..32768 {
            let p = IVec3::new(i >> 11, i & 127, i >> 7 & 15);
            let block = area.chunks[key].get_block(p);
            land.push(if without.contains(&block.0) {
                [0, 0]
            } else {
                settled(block)
            });
        }
    }
    land
}

/// Vines, lily pads and huge mushrooms are each there with their rule and not without it, and
/// turning one off moves nothing else in the layered terrain, but that a swamp's trees are not
/// all the same ones without vines: none grows where another's vines hang, and what one that
/// does not grow leaves undrawn moves the rest of its chunk's plants.
#[test]
fn late_plants_follow_their_rules() {
    let _held = Opened::new(Groups::all());
    with_stack(|| {
        let release = preset("1.0");
        // A swamp, and a mushroom island, as in the fixture.
        for (seed, x, z, n, ids, off) in [
            (
                173,
                -24,
                -6,
                5,
                &[106_u8][..],
                WorldGen {
                    vines: false,
                    ..(*release).clone()
                },
            ),
            (
                173,
                -24,
                -6,
                5,
                &[111],
                WorldGen {
                    lily_pads: false,
                    ..(*release).clone()
                },
            ),
            (
                77,
                -112,
                80,
                6,
                &[99, 100],
                WorldGen {
                    big_mushrooms: false,
                    ..(*release).clone()
                },
            ),
        ] {
            let on = Generator::ruled(seed, release.clone());
            let off = Generator::ruled(seed, Arc::new(off));
            let (on, off) = (square(&on, x, z, n), square(&off, x, z, n));
            assert!(count(&on, ids) > 3, "{ids:?}: {}", count(&on, ids));
            assert_eq!(count(&off, ids), 0, "{ids:?}");
            // A huge mushroom turns the ground under it to dirt.
            let mut without = ids.to_vec();
            if ids[0] == 99 {
                without.extend([2, 3, 110]);
            }
            let (a, b) = (land_without(&on, &without), land_without(&off, &without));
            let mut differ = std::collections::BTreeMap::new();
            for pair in a.iter().zip(&b).filter(|(a, b)| a != b) {
                *differ.entry(pair).or_insert(0) += 1;
            }
            // Of 800 thousand blocks, under one in a thousand.
            let few = if ids[0] == 106 { a.len() / 1000 } else { 0 };
            let count: usize = differ.values().sum();
            assert!(count <= few, "{ids:?}: {differ:?}");
        }
    });
}

/// Beta 1.7.3's own terrain has vines and lily pads in its swampland where the rules ask for
/// them, and is what it was to the byte where they do not.
#[test]
fn late_plants_grow_in_beta_s_swampland() {
    let _held = Opened::new(Groups::all());
    with_stack(|| {
        let plain = Generator::new(173);
        let swamp = |x: i32, z: i32| {
            Biome::of(&plain.climate, x * 16 + 16, z * 16 + 16) == Biome::Swampland
        };
        let mut found = (0..4000).map(|i| (i % 64 * 4 - 128, i / 64 * 4 - 128));
        let (x, z) = found
            .find(|&(x, z)| (0..16).all(|i| swamp(x + i % 4, z + i / 4)))
            .expect("a swamp");
        let rules = |vines, lily_pads| {
            Arc::new(WorldGen {
                vines,
                lily_pads,
                ..WorldGen::default()
            })
        };
        let counts = |rules| {
            let generator = Generator::ruled(173, rules);
            let area = square(&generator, x, z, 5);
            (count(&area, &[106]), count(&area, &[111]))
        };
        assert_eq!(counts(rules(false, false)), (0, 0));
        let (vines, pads) = counts(rules(true, true));
        assert!(vines > 20, "{vines} vines");
        println!("{vines} vines and {pads} lily pads at {x} {z}");
    });
}

/// A stronghold, a village and a fortress of a world without their own blocks have none, and with
/// them have what Release 1.0 builds them of, with the mobs of their spawners.
#[test]
fn late_structures_are_of_their_own_blocks() {
    let _held = Opened::new(Groups::all());
    with_stack(|| {
        let own = preset("1.0");
        let swapped = Arc::new(WorldGen {
            own_blocks: false,
            // The frames of its portal are themselves wherever there is an End.
            end: false,
            vines: false,
            lily_pads: false,
            big_mushrooms: false,
            ..(*own).clone()
        });
        for (rules, theirs) in [(own, true), (swapped, false)] {
            for (dimension, kind, ids, mob) in [
                (0, "stronghold", &[97_u8, 98, 101][..], ""),
                (0, "village", &[102], ""),
                (-1, "fortress", &[112, 113, 114], "Blaze"),
            ] {
                let generator = Generator::with(173, dimension, rules.clone()).unwrap();
                let starts = super::structures::starts_near(&generator, kind, (0, 0), 40);
                let (_, b) = starts[0];
                let (x, z) = ((b[0] >> 4) - 1, (b[2] >> 4) - 1);
                let n = ((b[3] >> 4) - x).max((b[5] >> 4) - z) + 2;
                let area = square(&generator, x, z, n);
                for id in ids {
                    let found = count(&area, &[*id]);
                    assert_eq!(found > 0, theirs, "{kind}: {found} of {id}");
                }
                assert!(
                    theirs || count(&area, &(97..=122).collect::<Vec<u8>>()) == 0,
                    "{kind}"
                );
                if !mob.is_empty() {
                    let mobs: Vec<&str> = area.tiles.iter().map(|t| t.string("EntityId")).collect();
                    assert_eq!(mobs.contains(&mob), theirs, "{kind}: {mobs:?}");
                }
            }
        }
    });
}
