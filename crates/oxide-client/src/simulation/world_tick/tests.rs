use super::*;
use crate::{
    block_update::tests::{floor, run},
    decoration::tests::{Area, with_stack},
    generation::Generator,
};

#[test]
fn rain_stops_and_fades() {
    let mut weather = Weather::new(1, true, 50, false);
    assert!(weather.wet() && weather.rain == 1.);
    let mut random = JavaRandom::new(3);
    weather.update(&mut random);
    assert!(
        !weather.raining && weather.rain_time == 0,
        "the timer ran out"
    );
    assert_eq!(weather.thunder_time, 49);
    weather.update(&mut random);
    assert!(
        (12_000..180_000).contains(&weather.rain_time),
        "the next dry spell"
    );
    let mut wet_ticks = 2;
    while weather.wet() {
        weather.update(&mut random);
        wet_ticks += 1;
    }
    // 1 - 80 * 0.01 in float steps lands just above 0.2, so it takes one more.
    assert_eq!(wet_ticks, 81, "strength falls 0.01 a tick to 0.2");
}

#[test]
fn sky_darkens_at_night_and_in_storms() {
    let clear = Weather::default();
    assert_eq!(sky_subtracted(6000, &clear), 0);
    assert_eq!(sky_subtracted(18000, &clear), 11);
    let rain = Weather::new(1000, true, 1000, false);
    assert_eq!(sky_subtracted(6000, &rain), 3);
    let storm = Weather::new(1000, true, 1000, true);
    assert_eq!(sky_subtracted(6000, &storm), 5);
}

#[test]
fn batched_random_ticks_match() {
    with_stack(|| {
        let generator = Generator::new(1);
        let ticked: Vec<ChunkKey> = vec![(0, 0), (1, 0), (0, 1), (1, 1)];
        let simulate = |batched: bool| {
            let mut area = Area::new(&generator);
            for x in -1..=2 {
                for z in -1..=2 {
                    area.load((x, z));
                }
            }
            let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
            // Every id, many times, where the random ticks below will land
            // (the LCG reaches few positions): a block random_tick handles
            // that the batch skipped would make the worlds differ.
            let mut lcg = 3;
            for i in 0..400 * ticked.len() * 80 {
                let key = ticked[i / 80 % ticked.len()];
                let v = next(&mut lcg);
                let p = IVec3::new(
                    key.0 * 16 + (v & 15),
                    v >> 16 & 127,
                    key.1 * 16 + (v >> 8 & 15),
                );
                if i % 16 == 0 {
                    let id = (i / 16 % 256) as u8;
                    w.set_with_meta(p, id, if id == block::LEAVES { 8 } else { 0 });
                }
            }
            let before: Vec<_> = (0..32)
                .flat_map(|x| (0..32).flat_map(move |z| (0..128).map(move |y| (x, y, z))))
                .map(|(x, y, z)| w.id(IVec3::new(x, y, z)))
                .collect();
            let mut world_random = JavaRandom::new(11);
            let mut lcg = 3;
            for _ in 0..400 {
                w.level.time += 1;
                let mut b = Blocks::new(&mut *w.level, JavaRandom::new(0), world_random);
                for &key in &ticked {
                    let base = IVec3::new(key.0 * 16, 0, key.1 * 16);
                    if batched {
                        b.random_blocks(key, base, &mut lcg);
                    } else {
                        for _ in 0..80 {
                            let v = next(&mut lcg);
                            let p = base + IVec3::new(v & 15, v >> 16 & 127, v >> 8 & 15);
                            let id = b.id(p);
                            b.random_tick(p, id);
                        }
                    }
                }
                b.run_ticks();
                world_random = b.world_random;
            }
            drop(w);
            let changed = (0..32)
                .flat_map(|x| (0..32).flat_map(move |z| (0..128).map(move |y| (x, y, z))))
                .zip(&before)
                .filter(|&((x, y, z), &id)| area.block(IVec3::new(x, y, z)).0 != id)
                .count();
            (area, lcg, world_random.long(), changed)
        };
        let (each, each_lcg, each_random, changed) = simulate(false);
        let (batch, batch_lcg, batch_random, _) = simulate(true);
        assert!(changed > 100, "the ticks changed {changed} blocks");
        assert_eq!((batch_lcg, batch_random), (each_lcg, each_random));
        assert_eq!(
            batch.chunks.keys().collect::<Vec<_>>(),
            each.chunks.keys().collect::<Vec<_>>()
        );
        for (key, chunk) in &each.chunks {
            let other = &batch.chunks[key];
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        let p = IVec3::new(key.0 * 16 + x, y, key.1 * 16 + z);
                        assert_eq!(
                            (
                                other.get_block(p),
                                other.get_block_light(p),
                                other.get_sky_light(p)
                            ),
                            (
                                chunk.get_block(p),
                                chunk.get_block_light(p),
                                chunk.get_sky_light(p)
                            ),
                            "{p}"
                        );
                    }
                }
            }
        }
        assert_eq!(batch.drops.len(), each.drops.len());
    });
}

#[test]
fn leaves_decay_away_from_logs() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let log = IVec3::new(8, 64, 8);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
    w.set(log, block::LOG);
    for x in 9..=13 {
        w.set_with_meta(IVec3::new(x, 64, 8), block::LEAVES, 8);
    }
    w.set_with_meta(IVec3::new(8, 70, 8), block::LEAVES, 8);
    w.leaves(IVec3::new(12, 64, 8));
    assert_eq!(
        w.id(IVec3::new(12, 64, 8)),
        block::LEAVES,
        "four steps through leaves"
    );
    assert_eq!(w.meta(IVec3::new(12, 64, 8)), 0, "the flag is cleared");
    w.leaves(IVec3::new(13, 64, 8));
    assert_eq!(w.id(IVec3::new(13, 64, 8)), block::AIR, "five steps away");
    w.leaves(IVec3::new(8, 70, 8));
    assert_eq!(w.id(IVec3::new(8, 70, 8)), block::AIR, "not connected");
}

#[test]
fn fire_burns_out_or_spreads() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let alone = IVec3::new(4, 64, 4);
    let by_wood = IVec3::new(12, 64, 12);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
    for p in [
        by_wood + IVec3::X,
        by_wood + IVec3::NEG_X,
        by_wood + IVec3::Y,
    ] {
        w.set(p, block::WOOD);
    }
    w.set_notify(alone, block::FIRE);
    w.set_notify(by_wood, block::FIRE);
    assert_eq!(w.id(alone), block::FIRE, "stone holds fire up");
    run(&mut area, 20 * 60 * 5);
    assert_eq!(area.block(alone).0, block::AIR, "burnt out");
    let planks = [
        by_wood + IVec3::X,
        by_wood + IVec3::NEG_X,
        by_wood + IVec3::Y,
    ]
    .iter()
    .filter(|&&p| area.block(p).0 == block::WOOD)
    .count();
    assert!(planks < 3, "fire burnt some planks away");
}

#[test]
fn saplings_grow_unless_blocked() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let open = IVec3::new(4, 64, 4);
    let blocked = IVec3::new(12, 64, 12);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(5));
    for p in [open, blocked] {
        w.set(p - IVec3::Y, block::GRASS);
        w.set_with_meta(p, block::SAPLING, 8 | 2);
    }
    w.set(blocked + IVec3::Y * 2, block::STONE);
    w.grow_tree(open, 2);
    assert_eq!((w.id(open), w.meta(open)), (block::LOG, 2), "a birch trunk");
    assert_eq!(
        w.id(open - IVec3::Y),
        block::DIRT,
        "trees turn their soil to dirt"
    );
    w.grow_tree(blocked, 2);
    assert_eq!((w.id(blocked), w.meta(blocked)), (block::SAPLING, 2));
}

#[test]
fn farmland_wets_and_dries() {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    floor(&mut area);
    let dry = IVec3::new(4, 63, 4);
    let wet = IVec3::new(20, 63, 20);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(9));
    w.set_with_meta(dry, block::FARMLAND, 2);
    w.set(wet, block::FARMLAND);
    w.set(wet + IVec3::new(4, 0, 0), block::WATER_STILL);
    for _ in 0..200 {
        w.farmland(dry);
        w.farmland(wet);
    }
    assert_eq!(w.id(dry), block::DIRT);
    assert_eq!((w.id(wet), w.meta(wet)), (block::FARMLAND, 7));
}

#[test]
fn chunks_near_two_players_tick_once() {
    with_stack(|| {
        let generator = Generator::new(1);
        let run = |others: &[ChunkKey]| {
            let mut area = Area::new(&generator);
            // Near the first player, near both, and only near one 15 chunks away.
            for key in [(0, 0), (7, 0), (15, 0)] {
                area.load(key);
            }
            let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(7));
            let (mut lcg, mut cave) = (3, 100);
            w.random_ticks(
                ((0, 0), others),
                &mut lcg,
                false,
                &mut JavaRandom::new(1),
                &mut cave,
                &[],
                0,
                None,
            );
            (lcg, w.world_random.long(), cave)
        };
        let alone = run(&[]);
        assert_eq!(alone.2, 99);
        // Beside the first there is nothing more to tick; further out there is one chunk,
        // however many are near it, and the sound's wait still runs down once.
        assert_eq!(run(&[(0, 0), (1, 0)]), alone);
        let apart = run(&[(15, 0)]);
        assert_ne!(apart, alone);
        assert_eq!(run(&[(15, 0), (16, 0), (0, 0)]), apart);
        assert_eq!(apart.2, 99);
    });
}

/// The search from the leaves outwards against Java's grid, over random tangles.
#[test]
fn a_log_is_near_just_when_java_finds_it() {
    const R: i32 = 4;
    let java = |updates: &mut Blocks<Area>, p: IVec3| {
        let index = |d: IVec3| ((d.x + R) * 81 + (d.y + R) * 9 + d.z + R) as usize;
        let cube = || {
            (-R..=R).flat_map(|x| {
                (-R..=R).flat_map(move |y| (-R..=R).map(move |z| IVec3::new(x, y, z)))
            })
        };
        let mut grid = [-1i8; 729];
        for d in cube() {
            grid[index(d)] = match updates.id(p + d) {
                block::LOG => 0,
                block::LEAVES => -2,
                _ => -1,
            };
        }
        for pass in 1..=4 {
            for d in cube() {
                if grid[index(d)] != pass - 1 {
                    continue;
                }
                for s in AROUND {
                    let n = d + s;
                    if n.abs().max_element() <= R && grid[index(n)] == -2 {
                        grid[index(n)] = pass;
                    }
                }
            }
        }
        grid[index(IVec3::ZERO)] >= 0
    };
    with_stack(move || {
        let generator = Generator::new(1);
        let mut area = Area::new(&generator);
        let p = IVec3::new(8, 64, 8);
        let mut random = JavaRandom::new(18);
        let mut found = [0; 2];
        for case in 0..2000 {
            let mut updates = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(0));
            let (leaves, logs) = (random.int(9) + 2, random.int(12) + 1);
            for x in -6..=6 {
                for y in -6..=6 {
                    for z in -6..=6 {
                        let id = match random.int(1000) {
                            n if n < logs => block::LOG,
                            n if n < logs + leaves * 80 => block::LEAVES,
                            _ => block::AIR,
                        };
                        updates.set(p + IVec3::new(x, y, z), id);
                    }
                }
            }
            updates.set(p, block::LEAVES);
            let expected = java(&mut updates, p);
            assert_eq!(updates.log_near(p), expected, "case {case}");
            found[usize::from(expected)] += 1;
        }
        assert!(found.iter().all(|&n| n > 200), "both answers: {found:?}");
    });
}
