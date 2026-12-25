//! The worker's chunks against the game thread's own: `install_chunk`, which is what settled
//! every chunk before there was a worker, and the light queue run dry after each.
use super::*;
use crate::content::{BlockKind, Content, Installing, WorldEvent};
use crate::dimension::{Dimension, Feature, Land};
use std::sync::atomic::AtomicU32;

pub(in crate::simulation::local_world) fn open(
    seed: &str,
    dimension: i8,
) -> Result<(LocalWorld, std::path::PathBuf)> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oxide-settling-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open_seeded(&dir, "Settling", seed, 2, &AtomicBool::new(false), 7)?;
    // Far from what opening it built, which is let go.
    world.leave_to(dimension, DVec3::new(6400.5, 100., -4800.5))?;
    world.chunk_limit = 60;
    world.changed.clear();
    world.edited.clear();
    world.mod_events.clear();
    Ok((world, dir))
}

pub(in crate::simulation::local_world) fn close(worlds: [(LocalWorld, std::path::PathBuf); 2]) {
    for (world, dir) in worlds {
        drop(world);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Settles `keys` through the worker, `meddle` having its way with the world while the first
/// job is out.
fn by_worker(world: &mut LocalWorld, keys: &[ChunkKey], meddle: impl FnOnce(&mut LocalWorld)) {
    let mut meddle = Some(meddle);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        world.generating.collect();
        world.take_settled(Instant::now(), Duration::ZERO);
        let left: Vec<_> = (keys.iter().copied())
            .filter(|key| !world.terrain.chunks.contains_key(key))
            .collect();
        if left.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "{left:?} never settled");
        for &key in &left {
            if !world.settling.has(key) {
                world.ask_for_chunk(key).unwrap();
            }
        }
        let next: Vec<_> = (left.iter().copied())
            .filter(|&key| !world.settling.has(key))
            .collect();
        assert!(world.settle_next(&next).is_some(), "there are workers");
        light_queue::drain(world);
        if world.settling.busy()
            && let Some(meddle) = meddle.take()
        {
            world.settling.wait_for_first();
            meddle(world);
        }
        std::thread::yield_now();
    }
}

pub(in crate::simulation::local_world) fn by_hand(world: &mut LocalWorld, keys: &[ChunkKey]) {
    for &key in keys {
        world.load(key).unwrap();
        light_queue::drain(world);
    }
}

fn told(world: &LocalWorld) -> Vec<(ChunkKey, i8, u32)> {
    (world.mod_events.iter())
        .filter_map(|event| match *event {
            WorldEvent::ChunkGenerated {
                chunk,
                dimension,
                seed,
            } => Some((chunk, dimension, seed)),
            _ => None,
        })
        .collect()
}

/// Everything settling a chunk can touch is the same in both.
pub(in crate::simulation::local_world) fn assert_same(a: &LocalWorld, b: &LocalWorld, what: &str) {
    let keys = |w: &LocalWorld| w.terrain.chunks.keys().copied().collect::<Vec<_>>();
    assert_eq!(keys(a), keys(b), "{what}: chunks");
    for (key, one) in &a.terrain.chunks {
        let two = &b.terrain.chunks[key];
        assert!(one.block == two.block, "{what}: blocks of {key:?}");
        assert!(
            one.metadata.inner == two.metadata.inner,
            "{what}: metadata of {key:?}"
        );
        assert!(
            one.sky_light.inner == two.sky_light.inner,
            "{what}: sky light of {key:?}"
        );
        assert!(
            one.block_light.inner == two.block_light.inner,
            "{what}: block light of {key:?}"
        );
        assert_eq!(one.spawners, two.spawners, "{what}: {key:?}");
        assert_eq!(one.portals, two.portals, "{what}: {key:?}");
    }
    assert_eq!(a.lights.len(), 0, "{what}: light left over");
    assert_eq!(b.lights.len(), 0, "{what}: light left over");
    let tiles = |w: &LocalWorld| -> Vec<_> {
        (w.tiles.iter())
            .map(|(&(x, y, z), tile)| format!("{:?}", tile.to_nbt(IVec3::new(x, y, z))))
            .collect()
    };
    assert_eq!(tiles(a), tiles(b), "{what}: tile entities");
    assert_eq!(a.serials, b.serials, "{what}: serials");
    assert_eq!(
        format!("{:?}", a.extra),
        format!("{:?}", b.extra),
        "{what}: saved extras"
    );
    let ticks = |w: &LocalWorld| -> Vec<_> {
        (w.ticks.scheduled().into_iter())
            .map(|((time, _), what)| (time, what))
            .collect()
    };
    assert!(ticks(a) == ticks(b), "{what}: scheduled ticks");
    assert!(
        a.ticks.pending_matches() && b.ticks.pending_matches(),
        "{what}: pending ticks"
    );
    assert_eq!(a.modified, b.modified, "{what}: chunks to save");
    assert_eq!(told(a), told(b), "{what}: what mods are told");
    for (one, two) in [
        (&a.random, &b.random),
        (&a.math, &b.math),
        (&a.entity_seeds, &b.entity_seeds),
        (&a.block_random, &b.block_random),
    ] {
        assert_eq!(one, two, "{what}: randoms");
    }
    let hell = |w: &LocalWorld| w.generator.hell.as_ref().map(|hell| hell.random());
    assert_eq!(hell(a), hell(b), "{what}: hellRNG");
    let entities = |w: &LocalWorld| -> Vec<_> {
        (w.entities.iter())
            .map(|(id, e)| format!("{id} {:?}", e.to_nbt()))
            .collect()
    };
    assert_eq!(entities(a), entities(b), "{what}: entities");
}

/// The chunks within `radius` of the player: nearest first, in rows, or shuffled.
pub(in crate::simulation::local_world) fn order(
    centre: ChunkKey,
    radius: i32,
    kind: u32,
) -> Vec<ChunkKey> {
    let mut keys: Vec<_> = (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |z| (centre.0 + x, centre.1 + z)))
        .collect();
    match kind {
        0 => keys.sort_by_key(|k| (k.0 - centre.0).pow(2) + (k.1 - centre.1).pow(2)),
        1 => {}
        _ => {
            let mut random = JavaRandom::new(i64::from(kind));
            for i in (1..keys.len()).rev() {
                keys.swap(i, random.int(i as u32 + 1) as usize);
            }
        }
    }
    keys
}

fn compare(seed: &str, dimension: i8, kind: u32, radius: i32) -> usize {
    let what = format!("seed {seed}, dimension {dimension}, order {kind}");
    let mut hand = open(seed, dimension).unwrap();
    let mut worker = open(seed, dimension).unwrap();
    let keys = order(hand.0.centre, radius, kind);
    by_hand(&mut hand.0, &keys);
    by_worker(&mut worker.0, &keys, |_| {});
    let done = &worker.0.settling;
    println!(
        "{what}: {} taken, {} stale, {} lost",
        done.taken, done.stale, done.lost
    );
    assert_eq!(done.taken, keys.len() as u64, "{what}");
    assert_same(&hand.0, &worker.0, &what);
    close([hand, worker]);
    keys.len()
}

fn sky() -> Content {
    let mut content = Content::default();
    for id in [210, 211, 212, 213] {
        content.blocks.insert(id, BlockKind::default());
    }
    content.dimensions.insert(
        3,
        Dimension {
            name: "the Sky".into(),
            land: Land {
                stone: 210,
                top: 211,
                filler: 212,
            },
            features: vec![Feature::Vein {
                block: (213, 0),
                size: 16,
                count: 20,
                below: 128,
            }],
            ..Dimension::default()
        },
    );
    content
}

/// 1,700 chunks: the Overworld and the Nether from several seeds in several orders.
#[test]
fn a_worker_settles_chunks_as_the_game_thread_does() {
    // No other test changes the content meanwhile, which would spoil a result.
    let _content = Installing::new(Content::default());
    let cases = [
        ("173", 0, 0),
        ("glacier", 0, 1),
        ("-4", 0, 2),
        ("gargamel", 0, 3),
        ("173", -1, 0),
        ("404", -1, 4),
    ];
    let count: usize = std::thread::scope(|s| {
        let runs: Vec<_> = (cases.into_iter())
            .map(|(seed, dimension, kind)| s.spawn(move || compare(seed, dimension, kind, 8)))
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).sum()
    });
    assert_eq!(count, 6 * 17 * 17);
}

#[test]
fn a_mods_dimension_settles_alike() {
    let _installed = Installing::new(sky());
    compare("99", 3, 0, 5);
}

/// A block changed under the worker: its result is not taken, and what comes in its place is
/// what the game thread makes of the changed world.
#[test]
fn a_result_for_a_changed_world_is_not_taken() {
    let mut hand = open("173", 0).unwrap();
    let mut worker = open("173", 0).unwrap();
    let (x, z) = hand.0.centre;
    let first = order((x, z), 2, 0);
    by_hand(&mut hand.0, &first);
    by_worker(&mut worker.0, &first, |_| {});
    for round in 0..6 {
        let next = [(x + 3 + round, z), (x + 3 + round, z + 1)];
        // Right by the arrivals, on the ground, where decoration and light both look.
        let change = |w: &mut LocalWorld| {
            let at = IVec3::new((x + 3 + round) * 16 - 1, 100, z * 16 + 8);
            w.set_block(at, block::GLOWSTONE, 0);
            light_queue::drain(w);
        };
        change(&mut hand.0);
        by_hand(&mut hand.0, &next);
        let stale = worker.0.settling.stale;
        by_worker(&mut worker.0, &next, change);
        assert!(worker.0.settling.stale > stale, "round {round} was taken");
        assert_same(&hand.0, &worker.0, &format!("round {round}"));
    }
    close([hand, worker]);
}

/// A chunk far from the arrivals changing is nothing to them.
#[test]
fn a_change_out_of_reach_spoils_nothing() {
    // No other test changes the content meanwhile, which would spoil a result.
    let _content = Installing::new(Content::default());
    let mut hand = open("173", 0).unwrap();
    let mut worker = open("173", 0).unwrap();
    let (x, z) = hand.0.centre;
    let first = order((x, z), 3, 0);
    by_hand(&mut hand.0, &first);
    by_worker(&mut worker.0, &first, |_| {});
    let next = [(x + 8, z), (x + 8, z + 1)];
    let change = |w: &mut LocalWorld| {
        w.set_block(IVec3::new(x * 16, 100, z * 16), block::GLOWSTONE, 0);
        light_queue::drain(w);
    };
    change(&mut hand.0);
    by_hand(&mut hand.0, &next);
    by_worker(&mut worker.0, &next, change);
    assert_eq!(worker.0.settling.stale, 0);
    assert_same(&hand.0, &worker.0, "out of reach");
    close([hand, worker]);
}

/// Chunks saved, let go and read again settle alike too, with what was kept in them.
#[test]
fn saved_chunks_settle_alike() {
    let mut hand = open("173", 0).unwrap();
    let mut worker = open("173", 0).unwrap();
    let keys = order(hand.0.centre, 4, 0);
    for world in [&mut hand.0, &mut worker.0] {
        by_hand(world, &keys);
        let feet = world.player.feet;
        // There and back: everything is saved, and read again.
        world.leave_to(-1, feet).unwrap();
        world.leave_to(0, feet).unwrap();
        world.chunk_limit = 60;
        world.mod_events.clear();
    }
    by_hand(&mut hand.0, &keys);
    by_worker(&mut worker.0, &keys, |_| {});
    assert_same(&hand.0, &worker.0, "saved");
    close([hand, worker]);
}
