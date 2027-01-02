use super::*;
pub(crate) mod engines;

use crate::{interactions::Command, network::Session};

/// Reproducible CPU-side workload, without a renderer or a real save.
/// cargo test --release -p oxide-client profile_local_stream -- --ignored --nocapture
#[test]
#[ignore]
fn profile_local_stream() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-stream-{}-{}", std::process::id(), clock()));
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let mut world = LocalWorld::open_seeded(&dir, "Streaming", "173", 2, &cancel, 173)?;
    let opened = start.elapsed();
    let timing = world.generation_timing();
    println!(
        "open {opened:?}, generated on opening thread {}, workers {}",
        timing.generated_main.0, timing.generated_worker.0
    );
    let radius = std::env::var("OXIDE_PROFILE_RADIUS").map_or(15, |v| v.parse().unwrap());
    let budget = std::env::var("OXIDE_PROFILE_BUDGET_MS").map_or(2, |v| v.parse().unwrap());
    world.set_view(radius, radius);
    let mut samples = Vec::new();
    let start = Instant::now();
    loop {
        let frame = Instant::now();
        world.stream(Duration::from_millis(budget))?;
        samples.push(frame.elapsed());
        world.light(Duration::from_millis(3));
        if world.streamed() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::yield_now();
    }
    light_queue::drain(&mut world);
    let elapsed = start.elapsed();
    samples.sort_unstable();
    println!(
        "radius {radius}, budget {budget} ms, {} columns, fill + light {elapsed:?}, stream p99 {:?}, max {:?}",
        world.terrain.chunks.len(),
        samples[samples.len() * 99 / 100],
        samples.last().unwrap()
    );
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A tick over many frames does what a whole one does, whatever the client says of the
/// player in between, and what it said is not forgotten.
#[test]
fn a_tick_in_parts_is_the_whole_tick() {
    use settling::tests::{assert_same, by_hand, close, open, order};
    for (seed, dimension) in [("173", 0), ("glacier", 0), ("404", -1)] {
        let mut whole = open(seed, dimension).unwrap();
        let mut parts = open(seed, dimension).unwrap();
        let keys = order(whole.0.centre, 6, 0);
        by_hand(&mut whole.0, &keys);
        by_hand(&mut parts.0, &keys);
        let from = whole.0.player.feet;
        for tick in 0..150 {
            let at = |frame: i32| from + DVec3::X * f64::from(tick * 3 + frame) * 0.1;
            let world = &mut whole.0;
            world.player.feet = at(0);
            world.tick().unwrap();
            light_queue::drain(world);
            let world = &mut parts.0;
            world.player.feet = at(0);
            let mut frame = 0;
            loop {
                // No time at all, now and then a little, and once in a while the rest of it.
                let until = match (tick + frame) % 7 {
                    6 if frame > 20 => None,
                    n => Some(Instant::now() + Duration::from_micros(n as u64 / 3 * 20)),
                };
                let more = world.tick_until(until).unwrap();
                assert_eq!(more, world.mid_tick());
                frame += 1;
                world.player.feet = at(frame.min(3));
                world.player.yaw = frame as f32;
                if !more {
                    break;
                }
            }
            assert!(frame > 3, "it was cut in parts");
            light_queue::drain(world);
            assert_eq!(world.player.feet, at(3), "the newer place is kept");
        }
        for world in [&mut whole.0, &mut parts.0] {
            // How far the saving has come is up to its thread.
            world.save(true).unwrap();
            world.modified.clear();
            world.occupied.clear();
        }
        assert!(whole.0.ticks.scheduled().len() + whole.0.entities.len() > 0);
        assert_same(
            &whole.0,
            &parts.0,
            &format!("ticks of {seed} in {dimension}"),
        );
        close([whole, parts]);
    }
}

/// What each stage of a chunk's way into view costs one thread, and what the threads of this
/// machine come to together: the floor under any loading time.
/// cargo test --release -p oxide-client stage_costs -- --ignored --nocapture
#[test]
#[ignore]
fn stage_costs() -> Result<()> {
    use settling::tests::{by_hand, open, order};
    let (mut world, dir) = open("173", 0)?;
    let radius = 14;
    let keys = order(world.centre, radius, 0);
    let count = keys.len() as f64;
    let ms = |t: Duration| t.as_secs_f64() * 1000. / count;
    let start = Instant::now();
    let made: Vec<_> = keys
        .iter()
        .map(|&(x, z)| world.generator.chunk(x, z))
        .collect();
    println!("generate {:.3} ms a chunk", ms(start.elapsed()));
    let start = Instant::now();
    by_hand(&mut world, &keys);
    println!(
        "generate + settle {:.3} ms a chunk, on the game thread",
        ms(start.elapsed())
    );
    drop(made);
    let start = Instant::now();
    let mut quads = 0;
    let mut bytes = 0;
    for &key in &keys {
        let snapshot = world.terrain.meshing_snapshot(key);
        let mesh =
            crate::mesh::mesh_sections(&snapshot, key, crate::terrain::ALL_SECTIONS, || false);
        for section in mesh.unwrap() {
            quads += section.greedy.quads;
            bytes += section.prepared.bytes();
        }
    }
    println!(
        "mesh {:.3} ms a chunk ({} quads, {} KB)",
        ms(start.elapsed()),
        quads as f64 / count,
        bytes / 1024 / keys.len()
    );
    for threads in [1, 2, 4, 6, 8, 10, 12] {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let (terrain, generator) = (&world.terrain, &world.generator);
        let start = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    while let Some(&key) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
                        std::hint::black_box(generator.chunk(key.0, key.1));
                        std::hint::black_box(crate::mesh::mesh_sections(
                            &terrain.meshing_snapshot(key),
                            key,
                            crate::terrain::ALL_SECTIONS,
                            || false,
                        ));
                    }
                });
            }
        });
        println!(
            "{threads} threads: generate + mesh {:.3} ms a chunk",
            ms(start.elapsed())
        );
    }
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Leaving a loaded world of many chests and dropped items behind all at once: how long each
/// frame is kept by the chunks that go.
/// cargo test --release -p oxide-client profile_unloading -- --ignored --nocapture
#[test]
#[ignore]
fn profile_unloading() -> Result<()> {
    let dir =
        std::env::temp_dir().join(format!("oxide-leaving-{}-{}", std::process::id(), clock()));
    let radius = std::env::var("OXIDE_PROFILE_RADIUS").map_or(16, |v| v.parse().unwrap());
    let mut world =
        LocalWorld::open_seeded(&dir, "Leaving", "173", 0, &AtomicBool::new(false), 173)?;
    world.set_view(radius, radius);
    while !world.streamed() {
        world.stream(Duration::from_millis(5))?;
        world.light(Duration::from_millis(5));
    }
    let keys: Vec<_> = world.terrain.chunks.keys().copied().collect();
    for &(x, z) in &keys {
        for n in 0..4 {
            let p = IVec3::new(x * 16 + 2 + n * 3, 126, z * 16 + 5);
            world.set_block(p, block::CHEST, 0);
            let stack = ItemStack {
                id: 4,
                count: 1,
                damage: 0,
            };
            world.new_item(p.as_dvec3() + DVec3::Y, stack, None, 10);
        }
    }
    light_queue::drain(&mut world);
    let (tiles, entities) = (world.tiles.len(), world.entities.len());
    world.player.feet.x += 16. * f64::from(4 * radius);
    let left = |world: &LocalWorld| {
        (keys.iter())
            .filter(|key| world.terrain.chunks.contains_key(key))
            .count()
    };
    let mut frames = Vec::new();
    let start = Instant::now();
    while left(&world) > 0 {
        let frame = Instant::now();
        world.collect_unloads()?;
        world.centre = current_chunk(world.player.feet);
        world.plan_stream();
        world.unload_some(frame, Duration::from_millis(1))?;
        frames.push(frame.elapsed());
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_micros(700));
    }
    let spent: Duration = frames.iter().sum();
    frames.sort_unstable();
    println!(
        "{} chunks, {tiles} chests, {entities} entities gone in {:?}: {} frames, {:.1} us a chunk, p50 {:?}, p99 {:?}, max {:?}",
        keys.len(),
        start.elapsed(),
        frames.len(),
        spent.as_secs_f64() * 1e6 / keys.len() as f64,
        frames[frames.len() / 2],
        frames[(frames.len() - 1) * 99 / 100],
        frames.last().unwrap(),
    );
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A flight at 32 blocks a second in a new world, without a renderer: how long the world's
/// ticks, and what loads around it, keep the game thread each time.
/// cargo test --release -p oxide-client profile_flight -- --ignored --nocapture
#[test]
#[ignore]
fn profile_flight() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-flight-{}-{}", std::process::id(), clock()));
    let view = std::env::var("OXIDE_PROFILE_RADIUS").map_or(16, |v| v.parse().unwrap());
    let mut world =
        LocalWorld::open_seeded(&dir, "Flight", "173", 0, &AtomicBool::new(false), 173)?;
    world.set_view(view, view + 2);
    world.player.feet.y = 120.;
    let from = world.player.feet;
    let (mut ticks, mut frames) = (Vec::new(), Vec::new());
    let start = Instant::now();
    let mut next = start;
    while start.elapsed() < Duration::from_secs(20) {
        world.player.feet = from + DVec3::X * 32. * start.elapsed().as_secs_f64();
        world.motion = DVec3::ZERO;
        let frame = Instant::now();
        if frame >= next {
            world.tick()?;
            ticks.push(frame.elapsed());
            next += Duration::from_millis(50);
        } else {
            world.stream(Duration::from_millis(2))?;
            world.light(Duration::from_millis(3).saturating_sub(frame.elapsed()));
            frames.push(frame.elapsed());
        }
        world.changed.clear();
        world.edited.clear();
        world.mod_events.clear();
        std::thread::sleep(Duration::from_micros(700));
    }
    for (what, mut times) in [("ticks", ticks), ("other frames", frames)] {
        times.sort_unstable();
        let at = |q: usize| times[(times.len() - 1) * q / 1000];
        println!(
            "{what}: {}, p50 {:?}, p90 {:?}, p99 {:?}, p99.9 {:?}, max {:?}",
            times.len(),
            at(500),
            at(900),
            at(990),
            at(999),
            at(1000)
        );
    }
    let done = &world.settling;
    println!(
        "{} chunks held, {} settled by the worker, {} stale, {} lost, {} still wanted",
        world.terrain.chunks.len(),
        done.taken,
        done.stale,
        done.lost,
        world.stream_wanted.len()
    );
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn extended_stream_tracks_movement_and_cancels_evictions() -> Result<()> {
    let dir =
        std::env::temp_dir().join(format!("oxide-extended-{}-{}", std::process::id(), clock()));
    let mut world =
        LocalWorld::open_seeded(&dir, "Extended", "173", 2, &AtomicBool::new(false), 173)?;
    let (x, z) = current_chunk(world.player.feet);
    let edge = (x - 32, z);
    world.set_view(32, 34);
    world.stream(Duration::ZERO)?;
    assert!(world.stream_wanted.contains(&(1024, edge)));
    assert!(!world.stream_wanted.contains(&(2048, (x + 32, z + 32))));
    assert_eq!(world.stream_wanted.first().unwrap().0, 81);
    assert!(world.prefetch.len() <= saving::PREFETCH);
    world.terrain.chunks.insert(edge, Chunk::new());
    let feet = world.player.feet;
    world.player.feet.x = f64::from((x + 2) * 16);
    world.stream(Duration::ZERO)?;
    assert!(!world.stream_departures.contains(&edge));
    world.player.feet.x += 16.;
    world.stream(Duration::ZERO)?;
    assert!(world.stream_departures.contains(&edge));
    world.player.feet = feet;
    world.stream(Duration::from_millis(2))?;
    assert!(world.terrain.chunks.contains_key(&edge));
    assert!(!world.stream_departures.contains(&edge));
    world.set_view(32, 9);
    world.stream(Duration::from_secs(1))?;
    assert!(!world.terrain.chunks.contains_key(&edge));
    assert_eq!(world.stream_origin, Some(((x, z), TICKED)));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn reopening_builds_around_the_saved_player() -> Result<()> {
    let dir =
        std::env::temp_dir().join(format!("oxide-arrival-{}-{}", std::process::id(), clock()));
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open_seeded(&dir, "Arrival", "173", 2, &cancel, 173)?;
    let spawn = chunk_of(world.spawn);
    let feet = DVec3::new(-1600.5, 100., 800.25);
    world.player.feet = feet;
    world.save(true)?;
    drop(world);
    let world = LocalWorld::open(&dir, "Arrival", "173", 2, &cancel)?;
    assert_eq!(world.player.feet, feet);
    assert!(!world.terrain.chunks.contains_key(&spawn));
    assert!(
        (0..BUILT)
            .map(build_key(feet))
            .all(|key| world.terrain.chunks.contains_key(&key))
    );
    assert!(world.prefetch.is_empty());
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn shrinking_budget_evicts_outer_chunks() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-chunk-budget-{}", std::process::id()));
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Chunk budget", "173", 2, &cancel)?;
    let (cx, cz) = current_chunk(world.player.feet);
    let inner = (cx + TICKED, cz);
    let outer = (cx + TICKED + 1, cz);
    for key in [inner, outer] {
        world
            .terrain
            .chunks
            .get_or_insert_with(key, crate::chunk::Chunk::new);
    }
    world.set_view(TICKED, WINDOW);
    world.stream(Duration::from_secs(1))?;
    assert!(world.terrain.chunks.contains_key(&outer));
    world.set_view(TICKED, TICKED);
    world.stream(Duration::from_secs(1))?;
    assert!(world.terrain.chunks.contains_key(&inner));
    assert!(!world.terrain.chunks.contains_key(&outer));
    assert!(world.changed.contains(&outer));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn autosave_keeps_newer_edits_dirty() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-local-autosave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Autosave", "173", 2, &cancel)?;
    let original_feet = world.player.feet;
    let key = current_chunk(original_feet);
    let pos = IVec3::new(key.0 * 16 + 8, 120, key.1 * 16 + 8);
    assert!(world.set_block(pos, block::STONE, 0));
    world.save(false)?;
    assert!(
        world
            .autosave
            .as_ref()
            .is_some_and(|save| save.keys.contains(&key))
    );

    assert!(world.set_block(pos, block::GLASS, 0));
    assert_eq!(
        world.saving.read(key)?.unwrap().chunk.get_block(pos).0,
        block::STONE
    );
    world.collect_autosave();
    assert!(world.modified.contains(&key));

    world.player.feet.x += 32. * 16.;
    let deadline = Instant::now() + Duration::from_secs(10);
    while world.terrain.chunks.contains_key(&key) {
        assert!(
            Instant::now() < deadline,
            "outgoing chunk was never unloaded"
        );
        world.stream(Duration::from_millis(10))?;
        std::thread::yield_now();
    }
    assert_eq!(
        world.saving.read(key)?.unwrap().chunk.get_block(pos).0,
        block::GLASS
    );
    world.player.feet = original_feet;
    while !world.terrain.chunks.contains_key(&key) {
        assert!(Instant::now() < deadline, "saved chunk was never reloaded");
        world.stream(Duration::from_millis(10))?;
        std::thread::yield_now();
    }
    assert_eq!(world.terrain.block(pos), block::GLASS);
    world.save(true)?;
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn new_world_is_built_mined_and_saved() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-local-world-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    let feet = world.player.feet;
    assert!(!world.colliding(feet) && world.player.yaw == -180.);
    // A new world's spawn is on sand, and the player starts above it.
    let spawn = world.spawn;
    assert_eq!(world.first_uncovered_loaded(spawn.x, spawn.z), block::SAND);
    let mut session = Session::singleplayer(world);
    assert!(session.terrain.chunks.len() >= 17 * 17);
    let mut top = feet.floor().as_ivec3();
    while session.terrain.block(top) == block::AIR {
        top.y -= 1;
    }
    let hit = |session: &Session, pos: IVec3| BlockHit {
        pos,
        face: 1,
        state: session.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    let state = session.terrain.block_state(top);
    session.interact(Command::Dig {
        status: 2,
        hit: hit(&session, top),
    })?;
    assert_eq!(session.terrain.block(top), block::AIR);
    assert_eq!(session.changes.last(), Some(&(top, state, (0, 0))));
    session.inventory.slots[36] = Some(ItemStack {
        id: block::STONE.into(),
        count: 2,
        damage: 0,
    });
    session.interact(Command::Use(Some(hit(&session, top - IVec3::Y))))?;
    assert_eq!(session.terrain.block(top), block::STONE);
    assert_eq!(session.inventory.slots[36].map(|s| s.count), Some(1));
    // A fall, the breath left and the speed are the movement code's, and are saved.
    let fall = DVec3::new(0., -1.5, 0.);
    session.set_motion(fall);
    session.set_falling(12.5, 40);
    session.save_local()?;
    drop(session);
    // With level.dat lost mid-save, level.dat_old opens the same world, not a new one.
    std::fs::rename(dir.join("level.dat"), dir.join("level.dat_kept"))?;
    let old = LocalWorld::open(&dir, "Test", "174", 2, &cancel)?;
    assert_eq!(
        (old.seed(), old.spawn),
        (world_save::java_seed("173"), spawn)
    );
    drop(old);
    std::fs::rename(dir.join("level.dat_kept"), dir.join("level.dat"))?;
    let world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    assert_eq!(world.terrain.block(top), block::STONE);
    assert_eq!(world.player.slots[36].map(|s| s.count), Some(1));
    assert!((world.player.feet - feet).length() < 1e-9);
    let session = Session::singleplayer(world);
    assert_eq!(session.saved_movement(), Some((12.5, 40, fall)));
    drop(session);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    (world.motion, world.player.fall_distance, world.player.air) = (DVec3::ZERO, 0., 300);
    use block_update::Level;
    // Chunk.needsSaving: a chunk with entities waits 600 ticks, a modified one doesn't.
    let key = chunk_of(top);
    world.modified.remove(&key);
    world.occupied.insert(key);
    world.saved_at.insert(key, world.time);
    assert!(!world.needs_saving(key, false) && !world.needs_saving(key, true));
    world.time += 600;
    assert!(world.needs_saving(key, false));
    world.time -= 600;
    world.modified.insert(key);
    assert!(world.needs_saving(key, false));
    // Lava beside water hardens with a fizz (BlockFluid.triggerLavaMixEffects).
    let pool = top + IVec3::new(0, 6, 0);
    world.set_block(pool + IVec3::X, block::WATER_STILL, 0);
    world.sounds.clear();
    world.set_block(pool, block::LAVA_MOVING, 0);
    assert_eq!(world.terrain.block(pool), block::OBSIDIAN);
    assert!(world.sounds.iter().any(|s| s.name == "random.fizz"));
    // Snow rests on Fast leaves, not on Fancy ones (BlockSnow.canPlaceBlockAt).
    world.set_block(pool, block::LEAVES, 0);
    assert!(world.blocks(|b| b.can_stay(pool + IVec3::Y, block::SNOW)));
    world.fancy = true;
    assert!(!world.blocks(|b| b.can_stay(pool + IVec3::Y, block::SNOW)));
    world.fancy = false;
    world.set_block(pool, block::AIR, 0);
    world.set_block(pool + IVec3::X, block::AIR, 0);
    // An item at the player's feet is picked up once its delay is over.
    let cobble = ItemStack {
        id: block::COBBLESTONE.into(),
        count: 3,
        damage: 0,
    };
    world.spawn_item(feet + DVec3::Y * 0.5, cobble, Some(DVec3::ZERO), 10);
    let item = *world.entities.keys().last().expect("joined");
    for _ in 0..12 {
        world.tick()?;
    }
    assert!(world.gone.contains(&(item, Some(1))));
    let held = |w: &LocalWorld| {
        w.player
            .slots
            .iter()
            .flatten()
            .filter(|s| s.id == cobble.id)
            .map(|s| s.count)
            .sum::<u8>()
    };
    assert_eq!(held(&world), 3);
    // Sand over air falls as an entity and lands as sand.
    let p = IVec3::new(feet.x as i32 + 5, 100, feet.z as i32);
    world.set_block(p, block::STONE, 0);
    world.set_block(p + IVec3::Y, block::AIR, 0);
    world.set_block(p + IVec3::Y * 2, block::AIR, 0);
    world.set_block(p + IVec3::Y * 3, block::SAND, 0);
    let mut fell = false;
    for _ in 0..40 {
        world.tick()?;
        fell |= world
            .entities
            .values()
            .any(|e| matches!(e.kind, Kind::Falling { .. }));
    }
    assert!(fell);
    assert_eq!(world.terrain.block(p + IVec3::Y), block::SAND);
    assert_eq!(world.terrain.block(p + IVec3::Y * 3), block::AIR);
    // A thrown item is saved with its chunk.
    world.throw(cobble);
    world.save(true)?;
    drop(world);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    assert!(world.entities.values().any(|e| matches!(
        e.kind,
        Kind::Item { stack, .. } if stack == cobble
    )));
    // A second hit within the first's invulnerability deals only what it adds.
    world.player.health = 20;
    assert!(world.attack(4) && !world.attack(3) && world.attack(6));
    assert_eq!(world.player.health, 14);
    assert_eq!(world.player_events, [PlayerEvent::Hurt]);
    // Full diamond armour takes 20 of 25 parts and wears by the whole hit.
    for (slot, id) in (5..9).zip(310..314) {
        world.player.slots[slot] = Some(ItemStack {
            id,
            count: 1,
            damage: 0,
        });
    }
    world.life.hearts = 0;
    world.attack(10);
    assert_eq!(world.player.health, 12);
    assert!(
        world.player.slots[5..9]
            .iter()
            .all(|s| s.unwrap().damage == 10)
    );
    // Standing in lava burns.
    world.player.slots[5..9].fill(None);
    let head = (world.player.feet + DVec3::Y).floor().as_ivec3();
    world.set_block(head, block::LAVA_STILL, 0);
    world.life.hearts = 0;
    world.tick()?;
    assert!(world.player.fire > 500 && world.player.health < 12);
    world.set_block(head, block::AIR, 0);
    // Death scatters everything carried; respawning starts afresh at the spawn.
    world.player.slots[36] = Some(cobble);
    let carried = world.entities.len() + world.player.slots.iter().flatten().count();
    world.life.hearts = 0;
    world.player.yaw = 0.;
    let at = world.player.feet + DVec3::X;
    world.attack_by(Some(Attacker { at, who: None }), 100, false);
    assert!(world.player.health <= 0 && world.player_events.ends_with(&[PlayerEvent::Died]));
    // onDeath: the body hops up and away from its killer, in a 0.2 box, eyes 0.1 up.
    let hop = world.knocked.take().expect("knocked");
    assert!(
        (hop - DVec3::new(-0.1, 0.1, 0.)).abs().max_element() < 1e-6,
        "{hop}"
    );
    let body = world.player_box();
    assert!(
        (body.max - body.min - DVec3::splat(0.2))
            .abs()
            .max_element()
            < 1e-6
    );
    assert!((world.eyes().y - world.player.feet.y - 0.1).abs() < 1e-6);
    assert!(world.player.slots.iter().all(Option::is_none));
    assert_eq!(world.entities.len(), carried);
    world.respawn()?;
    assert_eq!(world.building(), Some(("Respawning", 0)));
    while world.building().is_some() {
        world.build_some(Duration::from_secs(60))?;
    }
    assert_eq!(world.player.health, 20);
    assert!(!world.colliding(world.player.feet));
    let spawn = world.spawn.as_dvec3();
    assert!((world.player.feet.x - spawn.x - 0.5).abs() < 1e-9);
    // A chest holds what its window is given, and scatters it when broken.
    let chest = world.player.feet.floor().as_ivec3() + IVec3::new(2, 0, 0);
    world.set_block(chest + IVec3::Y, block::AIR, 0);
    world.set_block(chest, block::CHEST, 0);
    let mut inventory = Inventory::default();
    let on = |pos| BlockHit {
        pos,
        face: 1,
        state: (block::CHEST, 0),
        bounds: Default::default(),
        distance: 0.,
    };
    world.place(on(chest), &mut inventory);
    let window = inventory.window.as_mut().expect("chest opened");
    assert_eq!((window.kind, window.slots.len()), (0, 27 + 36));
    window.slots[4] = Some(cobble);
    world.close_window(&inventory);
    assert_eq!(world.tiles[&tile_key(chest)].items()[4], Some(cobble));
    let before = world.entities.len();
    world.set_block(chest, block::AIR, 0);
    assert!(!world.tiles.contains_key(&tile_key(chest)));
    assert_eq!(world.entities.len(), before + 1);
    // Spilled contents have no pickup delay.
    let spilled = world.entities.values().last().expect("spilled");
    assert!(matches!(spilled.kind, Kind::Item { delay: 0, .. }));
    // A chest replaced under its window closes it, and the window can't fill the new one.
    world.set_block(chest, block::CHEST, 0);
    world.place(on(chest), &mut inventory);
    world.set_block(chest, block::AIR, 0);
    world.set_block(chest, block::CHEST, 0);
    inventory.window.as_mut().expect("open").slots[0] = Some(cobble);
    world.tick()?;
    assert!(world.must_close);
    world.close_window(&inventory);
    assert_eq!(world.tiles[&tile_key(chest)].items()[0], None);
    world.set_block(chest, block::AIR, 0);
    // Unlit TNT broken by the player drops itself.
    world.set_block(chest, block::TNT, 0);
    let before = world.entities.len();
    world.remove(chest, &mut inventory);
    assert_eq!(world.entities.len(), before + 1);
    // A furnace that lights swaps its block and keeps its contents.
    world.set_block(chest, block::FURNACE, 2);
    world.blocks(|b| b.set_meta_notify(chest, 2));
    let Some(Tile::Furnace(furnace)) = world.tiles.get_mut(&tile_key(chest)) else {
        panic!("furnace tile");
    };
    let one = |id| {
        Some(ItemStack {
            id,
            count: 1,
            damage: 0,
        })
    };
    furnace.items = [one(4), one(263), None];
    world.tick()?;
    assert_eq!(world.terrain.block_state(chest), (block::FURNACE_LIT, 2));
    let Some(Tile::Furnace(furnace)) = world.tiles.get(&tile_key(chest)) else {
        panic!("furnace kept");
    };
    assert_eq!((furnace.items[0], furnace.burn), (one(4), 1600));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn items_used_on_blocks_and_air() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-item-use-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let mut inventory = Inventory::default();
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 100, at.z);
    let stack = |id, damage| {
        Some(ItemStack {
            id,
            count: 2,
            damage,
        })
    };
    let hit = |w: &LocalWorld, pos: IVec3, face| BlockHit {
        pos,
        face,
        state: w.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    // Flint and steel lights the air above and wears.
    world.set_block(base, block::STONE, 0);
    inventory.slots[36] = stack(259, 0);
    world.place(hit(&world, base, 1), &mut inventory);
    assert_eq!(world.terrain.block(base + IVec3::Y), block::FIRE);
    assert_eq!(inventory.slots[36].unwrap().damage, 1);
    // A hoe tills dirt, but not grass from below.
    let p = base + IVec3::X * 3;
    world.set_block(p, block::GRASS, 0);
    inventory.slots[36] = stack(290, 0);
    world.place(hit(&world, p, 0), &mut inventory);
    assert_eq!(world.terrain.block(p), block::GRASS);
    world.place(hit(&world, p, 1), &mut inventory);
    assert_eq!(world.terrain.block(p), block::FARMLAND);
    // Bone meal ripens wheat.
    world.set_block(p + IVec3::Y, block::WHEAT, 0);
    inventory.slots[36] = stack(351, 15);
    world.place(hit(&world, p + IVec3::Y, 1), &mut inventory);
    assert_eq!(world.terrain.block_state(p + IVec3::Y), (block::WHEAT, 7));
    assert_eq!(inventory.slots[36].unwrap().count, 1);
    // A record goes in and comes back out, and breaking the jukebox throws it too.
    let j = base + IVec3::Z * 3;
    world.set_block(j, block::JUKEBOX, 0);
    inventory.slots[36] = stack(2256, 0);
    world.place(hit(&world, j, 1), &mut inventory);
    assert_eq!(world.terrain.block_state(j), (block::JUKEBOX, 1));
    assert_eq!(world.effects.last(), Some(&(1005, j, 2256)));
    let records = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == 2256))
            .count()
    };
    world.place(hit(&world, j, 1), &mut inventory);
    assert_eq!(world.terrain.block_state(j), (block::JUKEBOX, 0));
    assert_eq!(world.effects.last(), Some(&(1005, j, 0)));
    assert_eq!(records(&world), 1);
    world.place(hit(&world, j, 1), &mut inventory);
    assert!(inventory.slots[36].is_none());
    world.set_block(j, block::AIR, 0);
    assert_eq!(records(&world), 2);
    // Food heals; soup leaves a bowl.
    world.player.health = 10;
    inventory.slots[36] = stack(260, 0);
    world.use_item(&mut inventory);
    assert_eq!(
        (world.player.health, inventory.slots[36].unwrap().count),
        (14, 1)
    );
    inventory.slots[36] = stack(282, 0);
    world.use_item(&mut inventory);
    assert_eq!(world.player.health, 20);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(281));
    // Looking down, an empty bucket takes a water source and pours it back.
    let w = base + IVec3::X * 6;
    world.set_block(w - IVec3::Y, block::STONE, 0);
    world.set_block(w, block::WATER_STILL, 0);
    world.player.feet = w.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.pitch = 90.;
    inventory.slots[36] = Some(ItemStack {
        id: 325,
        count: 1,
        damage: 0,
    });
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(326));
    assert_eq!(world.terrain.block(w), block::AIR);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(325));
    assert_eq!(world.terrain.block_state(w), (block::WATER_MOVING, 0));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn lit_tnt_chain_reacts() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-tnt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let t = IVec3::new(at.x + 10, 100, at.z);
    world.set_block(t - IVec3::Y, block::STONE, 0);
    world.set_block(t, block::TNT, 0);
    world.set_block(t + IVec3::X * 2, block::TNT, 0);
    world.set_block(t + IVec3::Z * 2, block::OBSIDIAN, 0);
    // Clicked with flint and steel, TNT breaks at once and is primed.
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id: 259,
        count: 1,
        damage: 0,
    });
    let hit = BlockHit {
        pos: t,
        face: 1,
        state: world.terrain.block_state(t),
        bounds: Default::default(),
        distance: 0.,
    };
    world.dig(0, hit, &mut inventory);
    assert_eq!(world.terrain.block(t), block::AIR);
    let tnt = |w: &LocalWorld| {
        w.entities
            .values()
            .filter_map(|e| match e.kind {
                Kind::Tnt { fuse } => Some(fuse),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(tnt(&world), [80]);
    let saved = world.entities.values().last().unwrap().to_nbt();
    assert!(matches!(
        Entity::from_nbt(&saved, 0).map(|e| e.kind),
        Some(Kind::Tnt { fuse: 80 })
    ));
    // The player stands three blocks away in the open.
    world.player.feet = t.as_dvec3() + DVec3::new(0.5, 0., -2.5);
    world.player.health = 20;
    for _ in 0..80 {
        world.tick()?;
    }
    assert!(world.explosions.is_empty() && tnt(&world).len() == 1);
    world.tick()?;
    assert_eq!(world.explosions.len(), 1);
    // The neighbour is lit with a fuse of 10 to 29 (and may tick once the same tick);
    // obsidian holds.
    assert_eq!(world.terrain.block(t + IVec3::X * 2), block::AIR);
    let fuses = tnt(&world);
    assert!(fuses.len() == 1 && (9..30).contains(&fuses[0]), "{fuses:?}");
    assert_eq!(world.terrain.block(t + IVec3::Z * 2), block::OBSIDIAN);
    assert!(world.player.health < 20 && world.push.z < 0.);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn lever_fires_dispenser() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-dispenser-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    world.ticks = Ticks::default();
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -1..=3 {
        for z in -1..=1 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    let dispenser = base + IVec3::Y;
    let lever = dispenser + IVec3::Z;
    world.set_block(dispenser, block::DISPENSER, 5);
    world.blocks(|b| b.set_meta_notify(dispenser, 5));
    world.set_block(lever, block::LEVER, 5);
    let stack = |id, count| {
        Some(ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    world.tile(dispenser).expect("dispenser").items_mut()[4] = stack(262, 1);
    world.entities.clear();
    world.effects.clear();
    let flip = |world: &mut LocalWorld| {
        world.blocks(|b| b.use_block(lever));
        for _ in 0..5 {
            world.tick().unwrap();
        }
    };
    // On: four ticks later an arrow flies out of the front, east.
    flip(&mut world);
    let arrows: Vec<_> = world
        .entities
        .values()
        .filter(|e| matches!(e.kind, Kind::Arrow(_)))
        .collect();
    assert_eq!(arrows.len(), 1);
    assert!(arrows[0].motion.velocity.x > 0.5);
    assert!(world.effects.iter().any(|e| e.0 == 1002));
    assert!(world.effects.contains(&(2000, dispenser, 2 + 3)));
    assert_eq!(world.tiles[&tile_key(dispenser)].items()[4], None);
    // Off, then on with cobblestone: it falls out. Empty, it clicks.
    flip(&mut world);
    world.tile(dispenser).expect("dispenser").items_mut()[0] = stack(4, 2);
    flip(&mut world);
    let item = |e: &Entity| matches!(e.kind, Kind::Item { stack, .. } if stack.id == 4);
    assert_eq!(world.entities.values().filter(|e| item(e)).count(), 1);
    assert_eq!(world.tiles[&tile_key(dispenser)].items()[0], stack(4, 1));
    world.tile(dispenser).expect("dispenser").items_mut()[0] = None;
    world.effects.clear();
    flip(&mut world);
    flip(&mut world);
    assert!(world.effects.iter().any(|e| e.0 == 1001));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn pistons_push_pull_and_carry() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-piston-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    world.ticks = Ticks::default();
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -1..=5 {
        for z in -1..=1 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.entities.clear();
    let state = |w: &LocalWorld, p: IVec3| w.terrain.block_state(p);
    let ticks = |w: &mut LocalWorld, n| {
        for _ in 0..n {
            w.tick().unwrap();
        }
    };
    // A sticky piston facing east pushes two blocks, then pulls the first back.
    let piston = base + IVec3::Y;
    let lever = piston - IVec3::Z;
    world.set_block(piston, block::STICKY_PISTON, 5);
    world.set_block(piston + IVec3::X, block::COBBLESTONE, 0);
    world.set_block(piston + IVec3::X * 2, block::DIRT, 0);
    world.set_block(lever, block::LEVER, 5);
    world.blocks(|b| b.use_block(lever));
    assert_eq!(state(&world, piston), (block::STICKY_PISTON, 13));
    for x in 1..=3 {
        assert_eq!(state(&world, piston + IVec3::X * x).0, block::PISTON_MOVING);
    }
    assert_eq!(world.terrain.pistons.len(), 3);
    // A moving block collides where the tick left it (lastProgress), not the frame.
    ticks(&mut world, 2);
    let moved = piston + IVec3::X * 2;
    let bb = world.terrain.collision(moved).next().expect("a box");
    assert!(
        (bb.min.x - (f64::from(moved.x) - 0.5)).abs() < 1e-6,
        "{bb:?}"
    );
    ticks(&mut world, 1);
    assert_eq!(state(&world, piston + IVec3::X), (block::PISTON_EXT, 13));
    assert_eq!(state(&world, piston + IVec3::X * 2).0, block::COBBLESTONE);
    assert_eq!(state(&world, piston + IVec3::X * 3).0, block::DIRT);
    assert!(world.terrain.pistons.is_empty());
    world.blocks(|b| b.use_block(lever));
    ticks(&mut world, 3);
    assert_eq!(state(&world, piston), (block::STICKY_PISTON, 5));
    assert_eq!(state(&world, piston + IVec3::X).0, block::COBBLESTONE);
    assert_eq!(state(&world, piston + IVec3::X * 2).0, block::AIR);
    assert_eq!(state(&world, piston + IVec3::X * 3).0, block::DIRT);
    // A piston facing up lifts an item lying on it; pulling back leaves the block.
    let up = base + IVec3::new(4, 1, 0);
    let switch = up + IVec3::X;
    world.set_block(up, block::PISTON, 1);
    world.set_block(switch, block::LEVER, 5);
    let cobble = ItemStack {
        id: 4,
        count: 1,
        damage: 0,
    };
    let rest = up.as_dvec3() + DVec3::new(0.5, 1.125, 0.5);
    let id = world
        .new_item(rest, cobble, Some(DVec3::ZERO), 0)
        .expect("item");
    ticks(&mut world, 2);
    world.blocks(|b| b.use_block(switch));
    ticks(&mut world, 5);
    assert_eq!(state(&world, up + IVec3::Y), (block::PISTON_EXT, 1));
    assert!(world.entities[&id].position.y > f64::from(up.y) + 1.9);
    world.blocks(|b| b.use_block(switch));
    ticks(&mut world, 3);
    assert_eq!(state(&world, up), (block::PISTON, 1));
    assert_eq!(state(&world, up + IVec3::Y).0, block::AIR);
    // Breaking the head of an extended piston breaks the base.
    world.blocks(|b| b.use_block(switch));
    ticks(&mut world, 3);
    world.blocks(|b| b.set_notify(up + IVec3::Y, block::AIR));
    assert_eq!(state(&world, up).0, block::AIR);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn pressure_plate_plays_note_block() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-plate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -3..=5 {
        world.set_block(base + IVec3::new(x, 0, 0), block::STONE, 0);
    }
    let plate = base + IVec3::Y;
    world.set_block(plate, block::STONE_PRESSURE_PLATE, 0);
    world.set_block(plate + IVec3::X, block::REDSTONE, 0);
    world.set_block(plate + IVec3::X * 2, block::REDSTONE, 0);
    world.set_block(plate + IVec3::X * 3, block::NOTE_BLOCK, 0);
    world.entities.retain(|_, e| e.living().is_none());
    // A new world queues a tick for every gravel vein, worked through 1000 a tick as in
    // Beta; skip that wait.
    world.ticks = Ticks::default();
    world.player.feet = plate.as_dvec3() + DVec3::new(0.5, 0., 0.5);
    world.notes.clear();
    world.sounds.clear();
    world.tick()?;
    let meta = |w: &LocalWorld, p: IVec3| w.terrain.block_state(p).1;
    assert_eq!(meta(&world, plate), 1);
    assert_eq!(meta(&world, plate + IVec3::X), 15);
    assert_eq!(world.notes.len(), 1);
    assert!(world.sounds.iter().any(|s| s.name == "random.click"));
    // Off the plate it lifts at its next check, and the note can play again.
    world.player.feet = base.as_dvec3() + DVec3::new(-2.5, 1., 0.5);
    for _ in 0..21 {
        world.tick()?;
    }
    assert_eq!(meta(&world, plate), 0);
    assert_eq!(meta(&world, plate + IVec3::X), 0);
    world.player.feet = plate.as_dvec3() + DVec3::new(0.5, 0., 0.5);
    world.tick()?;
    assert_eq!(world.notes.len(), 2);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn sleeping_skips_night_and_sets_spawn() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-bed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let foot = IVec3::new(at.x + 5, 100, at.z);
    let head = foot + IVec3::Z;
    for x in -3..=3 {
        for z in -3..=4 {
            for y in 99..=102 {
                let id = if y == 99 { block::STONE } else { block::AIR };
                world.set_block(IVec3::new(foot.x + x, y, foot.z + z), id, 0);
            }
        }
    }
    world.set_block(foot, block::BED, 0);
    world.set_block(head, block::BED, 8);
    world.player.feet = foot.as_dvec3() + DVec3::new(1.5, 0., 0.5);
    world.player.health = 20;
    // In Peaceful no monster comes for the sleeper.
    world.difficulty = 0;
    let mut inventory = Inventory::default();
    // By day the bed refuses.
    world.time = 6000;
    world.tick()?;
    world.activate(foot, &mut inventory);
    assert!(!world.player.sleeping);
    assert_eq!(world.messages, ["You can only sleep at night"]);
    world.time = 18000;
    world.tick()?;
    world.activate(foot, &mut inventory);
    assert!(world.player.sleeping);
    assert_eq!(world.bed, Some(head));
    assert_eq!(world.terrain.block_state(head).1, 8 | 4);
    // sleepInBedAt lays the player at the bed's foot end, eyes 0.2 up.
    let lying = DVec3::new(
        f64::from(head.x as f32 + 0.5),
        f64::from(head.y as f32 + 15. / 16.),
        f64::from(head.z as f32 + 0.9),
    );
    assert_eq!(world.eyes(), lying);
    assert_eq!(world.moved.take(), Some(world.player.feet));
    let lying_box = world.player_box();
    assert!(
        (lying_box.max - lying_box.min - DVec3::splat(0.2))
            .abs()
            .max_element()
            < 1e-6
    );
    assert!(
        (lying_box.max.y - lying.y).abs() < 1e-9,
        "the box tops out at posY"
    );
    // Saved asleep, Pos is the lying posY, and the player loads standing beside the bed.
    world.save(true)?;
    drop(world);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    assert!(!world.player.sleeping);
    assert_eq!(
        world.player.feet.floor().as_ivec3(),
        IVec3::new(foot.x - 1, 100, foot.z)
    );
    assert_eq!(world.terrain.block_state(head).1, 8);
    world.difficulty = 0;
    world.tick()?;
    world.activate(foot, &mut inventory);
    assert!(world.player.sleeping);
    world.moved = None;
    world.weather.raining = true;
    for _ in 0..101 {
        world.tick()?;
        if !world.player.sleeping {
            break;
        }
    }
    assert!(!world.player.sleeping);
    assert_eq!(world.time % 24000, 1);
    assert!(!world.weather.raining);
    assert_eq!(world.player.sleep_timer, 100);
    assert_eq!(world.player.spawn_bed, Some(head));
    assert_eq!(world.terrain.block_state(head).1, 8);
    // Up beside the bed: the first free place round the head.
    let feet = world.moved.take().expect("moved");
    assert_eq!(feet.floor().as_ivec3(), IVec3::new(foot.x - 1, 100, foot.z));
    // Dying, the player comes back to the bed.
    world.player.health = 0;
    world.respawn()?;
    assert_eq!(
        world.player.feet.floor().as_ivec3(),
        IVec3::new(foot.x - 1, 100, foot.z)
    );
    assert_eq!(world.player.spawn_bed, Some(head));
    // With the bed gone, to the world's spawn.
    world.set_block(head, block::AIR, 0);
    world.player.health = 0;
    world.respawn()?;
    assert_eq!(
        world.messages.last(),
        Some(&"Your home bed was missing or obstructed")
    );
    assert_eq!(world.player.spawn_bed, None);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn monsters_fight_and_leave_in_peaceful() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-monsters-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    world.time = 18000;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -12..=12 {
        for z in -12..=12 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.health = 20;
    let monsters = |w: &mut LocalWorld| {
        w.entities
            .retain(|_, e| !e.living().is_some_and(|l| l.species.hostile()));
    };
    let place = |w: &mut LocalWorld, species, offset: DVec3| {
        let seed = w.seed_entity();
        let feet = w.player.feet + offset;
        let mob = new_mob(species, feet, seed, w);
        w.add_entity(mob).expect("loaded")
    };
    // A zombie walks up and hits for 5 at Normal, knocking the player back.
    monsters(&mut world);
    let zombie = place(&mut world, Species::Zombie, DVec3::new(0., 0., 6.));
    let mut knocked = false;
    for _ in 0..200 {
        world.tick()?;
        knocked |= world.knocked.take().is_some();
        if world.player.health < 20 {
            break;
        }
    }
    assert_eq!(world.player.health, 15);
    assert!(knocked);
    assert_eq!(
        world.entities[&zombie].living().unwrap().target,
        Some(Target::Player(1))
    );
    // A skeleton shoots from a distance; its arrow flies and hurts or sticks.
    monsters(&mut world);
    world.player.health = 20;
    let skeleton = place(&mut world, Species::Skeleton, DVec3::new(0., 0., 8.));
    let arrows = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Arrow(_)))
            .count()
    };
    let mut shot = false;
    for _ in 0..100 {
        world.tick()?;
        shot |= arrows(&world) > 0;
    }
    assert!(shot, "no arrow");
    assert!(world.entities.contains_key(&skeleton));
    // A creeper swells for 30 ticks and blows up, leaving a crater.
    monsters(&mut world);
    world
        .entities
        .retain(|_, e| !matches!(e.kind, Kind::Arrow(_)));
    world.player.health = 20;
    let creeper = place(&mut world, Species::Creeper, DVec3::new(0., 0., 2.5));
    let holes = |w: &LocalWorld| {
        (-12..=12)
            .flat_map(|x| (-12..=12).map(move |z| base + IVec3::new(x, 0, z)))
            .filter(|&p| w.terrain.block(p) == block::AIR)
            .count()
    };
    assert_eq!(holes(&world), 0);
    for _ in 0..60 {
        world.tick()?;
        if !world.entities.contains_key(&creeper) {
            break;
        }
    }
    assert!(!world.entities.contains_key(&creeper));
    assert!(world.player.health < 20);
    assert!(holes(&world) > 0);
    // The player's bow takes an arrow and fires it.
    world.player.health = 20;
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id: 261,
        count: 1,
        damage: 0,
    });
    inventory.slots[20] = Some(ItemStack {
        id: 262,
        count: 2,
        damage: 0,
    });
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[20].unwrap().count, 1);
    let (&arrow, shot) = world
        .entities
        .iter()
        .find(|(_, e)| matches!(e.kind, Kind::Arrow(_)))
        .expect("fired");
    let saved = shot.to_nbt();
    assert!(matches!(
        Entity::from_nbt(&saved, 0).map(|e| e.kind),
        Some(Kind::Arrow(a)) if a.player
    ));
    world.entities.remove(&arrow);
    // Peaceful sends monsters away.
    let spider = place(&mut world, Species::Spider, DVec3::new(0., 0., 4.));
    world.difficulty = 0;
    world.tick()?;
    assert!(!world.entities.contains_key(&spider));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn snowballs_knock_and_eggs_break() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-snowball-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -4..=4 {
        for z in -4..=8 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.entities.clear();
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    (world.player.yaw, world.player.pitch) = (0., 20.);
    let seed = world.seed_entity();
    let feet = world.player.feet + DVec3::new(0., 0., 3.);
    let pig = new_mob(Species::Pig, feet, seed, &mut world);
    let pig = world.add_entity(pig).expect("loaded");
    let mut inventory = Inventory::default();
    let stack = |id, count| {
        Some(ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    inventory.slots[36] = stack(332, 2);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36], stack(332, 1));
    let thrown = |w: &LocalWorld| {
        w.entities
            .iter()
            .find(|(_, e)| matches!(e.kind, Kind::Thrown { .. }))
            .map(|(&id, _)| id)
    };
    let snowball = thrown(&world).expect("thrown");
    let saved = world.entities[&snowball].to_nbt();
    assert!(matches!(
        Entity::from_nbt(&saved, 0).map(|e| e.kind),
        Some(Kind::Thrown { egg: false, .. })
    ));
    // It hits the pig for nothing, but the pig flinches.
    for _ in 0..5 {
        world.tick()?;
    }
    assert!(thrown(&world).is_none());
    let l = world.entities[&pig].living().expect("a pig");
    assert_eq!(l.health, 10);
    assert!(l.hurt_time > 0);
    let poofs = |w: &LocalWorld| {
        let poof = crate::ambient_particles::Spawned::SnowballPoof;
        w.particles.iter().filter(|p| p.0 == poof).count()
    };
    assert_eq!(poofs(&world), 8);
    world.particles.clear();
    // An egg breaks on the floor and isn't saved.
    world.entities.clear();
    world.player.pitch = 80.;
    inventory.slots[36] = stack(344, 1);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36], None);
    let egg = thrown(&world).expect("thrown");
    assert!(!world.entities[&egg].saved());
    for _ in 0..5 {
        world.tick()?;
    }
    assert!(thrown(&world).is_none());
    assert_eq!(poofs(&world), 8);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn paintings_hang_and_fall() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-painting-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -4..=4 {
        for z in -6..=4 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    let wall = |x: i32, y: i32| base + IVec3::new(x, y, 3);
    for x in -2..=2 {
        for y in 1..=4 {
            world.set_block(wall(x, y), block::STONE, 0);
        }
    }
    world.entities.clear();
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., -5.5);
    let mut inventory = Inventory::default();
    let paintings = |stack| {
        Some(ItemStack {
            id: 321,
            count: stack,
            damage: 0,
        })
    };
    inventory.slots[36] = paintings(3);
    let on = |w: &LocalWorld, pos: IVec3, face| BlockHit {
        pos,
        face,
        state: w.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    let hung = |w: &LocalWorld| -> Vec<i32> {
        w.entities
            .iter()
            .filter(|(_, e)| matches!(e.kind, Kind::Painting { .. }) && !e.dead)
            .map(|(&id, _)| id)
            .collect()
    };
    // Not on top of a block.
    world.place(on(&world, wall(0, 4), 1), &mut inventory);
    assert!(hung(&world).is_empty());
    assert_eq!(inventory.slots[36], paintings(3));
    // On the north side: it faces north, a sixteenth out from the wall.
    world.place(on(&world, wall(0, 2), 2), &mut inventory);
    assert_eq!(inventory.slots[36], paintings(2));
    let id = hung(&world)[0];
    let Kind::Painting { art, direction, .. } = world.entities[&id].kind else {
        unreachable!()
    };
    assert_eq!(direction, 0);
    assert!(world.painting_fits(Some(id), wall(0, 2), 0, art));
    let painting = &world.entities[&id];
    assert!((painting.position.z - (f64::from(wall(0, 2).z) - 0.0625)).abs() < 1e-6);
    // Nothing else fits over it, and the item isn't used.
    world.place(on(&world, wall(0, 2), 2), &mut inventory);
    assert_eq!(hung(&world).len(), 1);
    assert_eq!(inventory.slots[36], paintings(2));
    // It's saved as Beta saves it.
    let saved = world.entities[&id].to_nbt();
    assert_eq!(
        saved.string("Motive"),
        crate::object_mesh::arts()[usize::from(art)].0
    );
    let loaded = Entity::from_nbt(&saved, 0).expect("a painting");
    assert_eq!(loaded.position, world.entities[&id].position);
    assert_eq!(loaded.bounds(), world.entities[&id].bounds());
    // Without its wall it comes off within a hundred ticks.
    for x in -2..=2 {
        for y in 1..=4 {
            world.set_block(wall(x, y), block::AIR, 0);
        }
    }
    for _ in 0..101 {
        world.tick()?;
    }
    assert!(hung(&world).is_empty());
    let dropped = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == 321))
            .count()
    };
    assert_eq!(dropped(&world), 1);
    // A punch takes one down at once.
    world.set_block(wall(0, 2), block::STONE, 0);
    world.place(on(&world, wall(0, 2), 3), &mut inventory);
    let id = hung(&world)[0];
    assert!(matches!(
        world.entities[&id].kind,
        Kind::Painting { direction: 2, .. }
    ));
    world.attack_entity(id, &mut inventory);
    assert!(hung(&world).is_empty());
    assert_eq!(dropped(&world), 2);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn boats_float_carry_and_break() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-boat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -4..=4 {
        for z in -4..=14 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
            let edge = x.abs() == 3 || z == -1 || z == 13;
            let inside = x.abs() < 3 && (0..13).contains(&z);
            let id = if inside {
                block::WATER_STILL
            } else if edge {
                block::STONE
            } else {
                block::AIR
            };
            world.set_block(base + IVec3::new(x, 1, z), id, 0);
        }
    }
    world.entities.clear();
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 2., -0.5);
    (world.player.yaw, world.player.pitch) = (0., 60.);
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id: 333,
        count: 1,
        damage: 0,
    });
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36], None);
    let boats = |w: &LocalWorld| -> Vec<i32> {
        w.entities
            .iter()
            .filter(|(_, e)| matches!(e.kind, Kind::Boat(_)))
            .map(|(&id, _)| id)
            .collect()
    };
    let boat = boats(&world)[0];
    assert_eq!(world.entities[&boat].to_nbt().string("id"), "Boat");
    // It floats at the surface.
    for _ in 0..60 {
        world.tick()?;
    }
    let y = world.entities[&boat].position.y;
    assert!((101.5..102.5).contains(&y), "{y}");
    // The player gets in, sits 0.4 along its heading, and steers it along the wall.
    world.use_on_entity(boat, &mut inventory);
    assert_eq!(world.vehicle, Some(boat));
    world.tick()?;
    let seat = world.entities[&boat].position + DVec3::new(0., -0.3 - 0.5, 0.);
    assert!((world.player.feet.y - seat.y).abs() < 1e-6);
    // Head on it only stops, as moveEntity zeroes the speed it hit with: it breaks
    // scraping along the side at speed.
    world.riding_input = DVec3::new(0.006, 0., 0.019);
    let mut fastest = 0_f64;
    for _ in 0..300 {
        if boats(&world).is_empty() {
            break;
        }
        let v = world.entities[&boat].motion.velocity;
        fastest = fastest.max(v.x.hypot(v.z));
        world.tick()?;
    }
    assert!(boats(&world).is_empty(), "it crashed");
    assert!(fastest > 0.15);
    assert_eq!(world.vehicle, None);
    let dropped = |w: &LocalWorld, id| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == id))
            .count()
    };
    assert_eq!(dropped(&world, u16::from(block::WOOD)), 3);
    assert_eq!(dropped(&world, 280), 2);
    // Bare hands break one in five hits.
    world.riding_input = DVec3::ZERO;
    let seed = world.seed_entity();
    let on_land = base.as_dvec3() + DVec3::new(0.5, 1., -3.5);
    let boat = world
        .add_entity(Entity::boat(on_land, seed))
        .expect("loaded");
    // An item dropped on it rests on top, as World.getCollidingBoundingBoxes counts boats.
    let stick = ItemStack {
        id: 280,
        count: 1,
        damage: 0,
    };
    let item = world
        .new_item(on_land + DVec3::Y * 2., stick, Some(DVec3::ZERO), 0)
        .expect("dropped");
    for _ in 0..40 {
        world.tick()?;
    }
    let top = world.entities[&boat].bounds().max.y;
    assert!((world.entities[&item].position.y - 0.125 - top).abs() < 0.01);
    world.entities.remove(&item);
    let sticks = dropped(&world, 280);
    for _ in 0..4 {
        world.attack_entity(boat, &mut inventory);
    }
    assert_eq!(boats(&world), vec![boat]);
    world.attack_entity(boat, &mut inventory);
    assert!(world.entities[&boat].dead);
    assert_eq!(dropped(&world, 280), sticks + 2);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn carts_roll_and_ride_rails() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-carts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    // Generation queued thousands of sand and gravel checks; at 1000 a tick the detector
    // rail's would wait behind them.
    world.ticks = Ticks::default();
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 4, 100, at.z);
    for x in -2..=8 {
        for z in -2..=14 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
            world.set_block(base + IVec3::new(x, 1, z), block::AIR, 0);
            world.set_block(base + IVec3::new(x, 2, z), block::AIR, 0);
        }
    }
    world.entities.clear();
    world.player.feet = base.as_dvec3() + DVec3::new(-1.5, 1., -1.5);
    let meta = |w: &LocalWorld, p: IVec3| w.terrain.block_state(p).1;
    let rail = |x, z| base + IVec3::new(x, 1, z);
    // A rail turns to meet the next one laid: the corner bends.
    world.set_block(rail(0, 0), block::RAIL, 0);
    world.set_block(rail(1, 0), block::RAIL, 0);
    assert_eq!((meta(&world, rail(0, 0)), meta(&world, rail(1, 0))), (1, 1));
    world.set_block(rail(0, 1), block::RAIL, 0);
    assert_eq!(meta(&world, rail(0, 0)), 6);
    assert_eq!(meta(&world, rail(0, 1)), 0);
    // A straight run along z with two powered rails a torch powers, and a detector.
    for z in 0..=10 {
        let id = match z {
            3 | 4 => block::POWERED_RAIL,
            7 => block::DETECTOR_RAIL,
            _ => block::RAIL,
        };
        world.set_block(rail(5, z), id, 0);
    }
    world.set_block(rail(5, 11), block::STONE, 0);
    assert_eq!(meta(&world, rail(5, 3)) & 8, 0);
    world.set_block(rail(6, 3), block::REDSTONE_TORCH_LIT, 5);
    assert_eq!(meta(&world, rail(5, 3)), 8, "powered by the torch");
    assert_eq!(meta(&world, rail(5, 4)), 8, "powered along the line");
    // A cart set on the rail is pushed along it, sped up by the powered rails, presses the
    // detector, and stops at the wall.
    let mut inventory = Inventory::default();
    let hit = |w: &LocalWorld, pos: IVec3| BlockHit {
        pos,
        face: 1,
        state: w.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    let mut slot = Some(ItemStack {
        id: 328,
        count: 1,
        damage: 0,
    });
    assert!(!world.use_on(hit(&world, rail(5, 11)), &mut slot));
    assert!(world.use_on(hit(&world, rail(5, 0)), &mut slot));
    assert_eq!(slot, None);
    let carts = |w: &LocalWorld| -> Vec<i32> {
        w.entities
            .iter()
            .filter(|(_, e)| matches!(e.kind, Kind::Minecart(_)))
            .map(|(&id, _)| id)
            .collect()
    };
    let cart = carts(&world)[0];
    assert_eq!(world.entities[&cart].to_nbt().string("id"), "Minecart");
    world
        .entities
        .get_mut(&cart)
        .expect("placed")
        .motion
        .velocity
        .z = 0.2;
    let (mut fastest, mut detected) = (0_f64, false);
    for _ in 0..80 {
        world.tick()?;
        let v = world.entities[&cart].motion.velocity;
        fastest = fastest.max(v.x.hypot(v.z));
        detected |= meta(&world, rail(5, 7)) & 8 != 0;
    }
    assert!(fastest > 0.3, "{fastest}");
    assert!(detected, "the detector rail switched on");
    let p = world.entities[&cart].position;
    assert!(
        (p.x - (f64::from(base.x) + 5.5)).abs() < 1e-9,
        "held to the rail"
    );
    assert_eq!(p.floor().as_ivec3().z, rail(5, 10).z, "stopped at the wall");
    for _ in 0..30 {
        world.tick()?;
    }
    assert_eq!(meta(&world, rail(5, 7)) & 8, 0, "and off once it left");
    // The player rides it, sitting 0.3 down from its middle.
    world.use_on_entity(cart, &mut inventory);
    assert_eq!(world.vehicle, Some(cart));
    world.tick()?;
    let seat = world.entities[&cart].position.y - 0.3 - 0.5;
    assert!((world.player.feet.y - seat).abs() < 1e-6);
    world.use_on_entity(cart, &mut inventory);
    assert_eq!(world.vehicle, None);
    // Five bare-handed hits break it into its item.
    for _ in 0..5 {
        world.attack_entity(cart, &mut inventory);
    }
    assert!(world.entities[&cart].dead);
    let dropped = |w: &LocalWorld, id| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == id))
            .count()
    };
    assert_eq!(dropped(&world, 328), 1);
    // A chest cart opens on its own slots, saves them, and spills them when it breaks.
    let seed = world.seed_entity();
    let chest = world
        .add_entity(Entity::minecart(rail(5, 1), 1, seed))
        .expect("loaded");
    world.use_on_entity(chest, &mut inventory);
    let window = inventory.window.as_ref().expect("opened");
    assert_eq!((window.title.as_str(), window.top_slots), ("Minecart", 27));
    let dirt = ItemStack {
        id: block::DIRT.into(),
        count: 40,
        damage: 0,
    };
    inventory.window.as_mut().expect("opened").slots[4] = Some(dirt);
    world.store_window(&inventory);
    world.close_window(&inventory);
    let saved = Entity::from_nbt(&world.entities[&chest].to_nbt(), 1).expect("read");
    assert!(matches!(&saved.kind, Kind::Minecart(m) if m.cart == 1 && m.cargo[4] == Some(dirt)));
    for _ in 0..5 {
        world.attack_entity(chest, &mut inventory);
    }
    let dirt_out: u32 = world
        .entities
        .values()
        .filter_map(|e| match e.kind {
            Kind::Item { stack, .. } if stack.id == u16::from(block::DIRT) => {
                Some(u32::from(stack.count))
            }
            _ => None,
        })
        .sum();
    assert_eq!(dirt_out, 40);
    assert_eq!(dropped(&world, u16::from(block::CHEST)), 1);
    // A furnace cart takes coal and drives away from the player.
    let seed = world.seed_entity();
    let furnace = world
        .add_entity(Entity::minecart(rail(5, 2), 2, seed))
        .expect("loaded");
    world.player.feet = rail(5, 0).as_dvec3() + DVec3::new(0.5, 0., 0.5);
    inventory.slots[36] = Some(ItemStack {
        id: 263,
        count: 1,
        damage: 0,
    });
    world.use_on_entity(furnace, &mut inventory);
    assert_eq!(inventory.slots[36], None);
    assert!(matches!(&world.entities[&furnace].kind, Kind::Minecart(m) if m.fuel == 1200));
    let start = world.entities[&furnace].position.z;
    for _ in 0..20 {
        world.tick()?;
    }
    assert!(
        world.entities[&furnace].position.z > start + 1.,
        "driven along"
    );
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn fishing_rods_cast_and_catch() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-fishing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 4, 100, at.z);
    // A pool from z 2 to 13, three deep, with the player on its south edge.
    for x in -4_i32..=4 {
        for z in -4..=15 {
            for y in -3..=0 {
                let pool = x.abs() < 4 && (2..14).contains(&z) && y > -3;
                let id = if pool {
                    block::WATER_STILL
                } else {
                    block::STONE
                };
                world.set_block(base + IVec3::new(x, y, z), id, 0);
            }
            for y in 1..=4 {
                world.set_block(base + IVec3::new(x, y, z), block::AIR, 0);
            }
        }
    }
    world.entities.clear();
    world.ticks = Ticks::default();
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    (world.player.yaw, world.player.pitch) = (0., 10.);
    let rod = Some(ItemStack {
        id: 346,
        count: 1,
        damage: 0,
    });
    let mut inventory = Inventory::default();
    inventory.slots[36] = rod;
    world.player.slots[36] = rod;
    let hooks = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Fish { .. }))
            .count()
    };
    // Cast, it lands in the water and floats until a fish bites.
    world.use_item(&mut inventory);
    let hook = world.hook.expect("cast");
    assert!(matches!(
        world.entities[&hook].shown(),
        crate::entities::Kind::Object { kind: 90 }
    ));
    let mut bit = false;
    for _ in 0..5000 {
        world.tick()?;
        if matches!(world.entities[&hook].kind, Kind::Fish { catchable, .. } if catchable > 0) {
            bit = true;
            break;
        }
    }
    assert!(bit, "a fish bit");
    let p = world.entities[&hook].position;
    assert!(
        (2. ..14.).contains(&(p.z - f64::from(base.z))),
        "in the pool: {p}"
    );
    // Reeled in then, a fish flies out at the player and the rod wears by one.
    world.use_item(&mut inventory);
    assert_eq!(world.hook, None);
    assert_eq!(inventory.slots[36].map(|s| s.damage), Some(1));
    let fish = world
        .entities
        .values()
        .find(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == 349))
        .expect("caught");
    assert!(fish.motion.velocity.z < 0., "toward the player");
    world.tick()?;
    assert_eq!(hooks(&world), 0);
    // Cast at a pig, the hook catches on it and reeling in pulls it, wearing the rod by 3.
    world.entities.clear();
    let seed = world.seed_entity();
    let species = crate::world_mobs::Species::Pig;
    let pig_at = base.as_dvec3() + DVec3::new(0.5, 1., 4.5);
    world.set_block(base + IVec3::new(0, 0, 4), block::STONE, 0);
    let pig = crate::world_mobs::new_mob(species, pig_at, seed, &mut world);
    let pig = world.add_entity(pig).expect("loaded");
    (world.player.yaw, world.player.pitch) = (0., 10.);
    world.use_item(&mut inventory);
    let hook = world.hook.expect("cast");
    for _ in 0..20 {
        world.tick()?;
    }
    assert!(
        matches!(world.entities[&hook].kind, Kind::Fish { bobber, .. } if bobber == Some(Target::Entity(pig)))
    );
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.damage), Some(4));
    assert!(world.entities[&pig].motion.velocity.z < 0., "pulled in");
    // Cast at the floor it sticks, and costs two.
    world.entities.clear();
    world.player.pitch = 80.;
    world.use_item(&mut inventory);
    let hook = world.hook.expect("cast");
    for _ in 0..10 {
        world.tick()?;
    }
    assert!(matches!(&world.entities[&hook].kind, Kind::Fish { flight, .. } if flight.in_ground));
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.damage), Some(6));
    // Without the rod in hand the hook goes.
    world.use_item(&mut inventory);
    assert!(world.hook.is_some());
    world.selected = 1;
    world.tick()?;
    world.tick()?;
    assert_eq!((world.hook, hooks(&world)), (None, 0));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn cave_sounds_play_in_dark() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-caves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    // A sealed room underground, the player in the middle.
    let at = world.player.feet.floor().as_ivec3();
    let middle = IVec3::new(at.x, 12, at.z);
    for x in -6..=6 {
        for y in -6..=6 {
            for z in -6..=6 {
                let p = middle + IVec3::new(x, y, z);
                let wall = [x, y, z].iter().any(|c: &i32| c.abs() == 6);
                world.set_block(p, if wall { block::STONE } else { block::AIR }, 0);
            }
        }
    }
    light_queue::drain(&mut world);
    world.entities.clear();
    world.ticks = Ticks::default();
    world.player.feet = middle.as_dvec3() + DVec3::new(0.5, -5., 0.5);
    world.cave = 1;
    let mut heard = None;
    for _ in 0..3000 {
        world.sounds.clear();
        world.tick()?;
        if let Some(s) = world.sounds.iter().find(|s| s.name == "ambient.cave.cave") {
            heard = Some((s.position, s.volume, s.pitch));
            break;
        }
    }
    let (position, volume, pitch) = heard.expect("a cave sound");
    let eyes = world.player.feet + DVec3::Y * f64::from(1.62_f32);
    let d = position.distance_squared(eyes);
    assert!((4. ..64.).contains(&d), "{d}");
    assert_eq!(volume, 0.7);
    assert!((0.8..=1.).contains(&pitch));
    assert!(world.cave >= 6000 - 1, "{}", world.cave);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn ghasts_spit_and_pigmen_anger() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-ghasts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -12..=12 {
        for z in -12..=12 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.health = 20;
    world.entities.clear();
    let place = |w: &mut LocalWorld, species, offset: DVec3| {
        let seed = w.seed_entity();
        let feet = w.player.feet + offset;
        let mob = new_mob(species, feet, seed, w);
        w.add_entity(mob).expect("loaded")
    };
    let fireball = |w: &LocalWorld| {
        w.entities
            .iter()
            .find(|(_, e)| matches!(e.kind, Kind::Fireball { .. }))
            .map(|(&id, _)| id)
    };
    // A ghast in sight charges for 20 ticks and spits a fireball from 4 blocks ahead.
    let ghast = place(&mut world, Species::Ghast, DVec3::new(0., 5., 20.));
    let mut glowed = false;
    let mut ticks = 0;
    while fireball(&world).is_none() && ticks < 100 {
        world.tick()?;
        glowed |= world.entities[&ghast].living().unwrap().flags == 1;
        ticks += 1;
    }
    assert!(glowed);
    let shot = fireball(&world).expect("no fireball");
    assert!((world.entities[&ghast].position - world.entities[&shot].position).length() > 3.);
    assert!(!world.entities[&shot].saved());
    world.entities.remove(&ghast);
    // Hit, it flies where the player looks; pointed at the floor it bursts there.
    let mut inventory = Inventory::default();
    (world.player.yaw, world.player.pitch) = (0., 90.);
    world.attack_entity(shot, &mut inventory);
    let v = world.entities[&shot].motion.velocity;
    assert!(v.y < -0.99, "{v}");
    let mut burst = false;
    for _ in 0..40 {
        world.tick()?;
        if !world.entities.contains_key(&shot) {
            burst = true;
            break;
        }
    }
    assert!(burst);
    // Hitting a zombie pigman angers it and any within 32 blocks, not those further off.
    world.entities.clear();
    world.player.health = 20;
    let hit = place(&mut world, Species::PigZombie, DVec3::new(2., 0., 0.));
    let near = place(&mut world, Species::PigZombie, DVec3::new(-4., 0., 8.));
    let far = place(&mut world, Species::PigZombie, DVec3::new(0., 0., 40.));
    let anger = |w: &LocalWorld, id| w.entities[&id].living().unwrap().anger;
    assert_eq!(anger(&world, hit), 0);
    world.attack_entity(hit, &mut inventory);
    for id in [hit, near] {
        assert!((400..800).contains(&anger(&world, id)));
        assert_eq!(
            world.entities[&id].living().unwrap().target,
            Some(Target::Player(1))
        );
    }
    assert_eq!(anger(&world, far), 0);
    assert_eq!(
        world.entities[&near].to_nbt().short("Anger") as i32,
        anger(&world, near)
    );
    // Angry, they come for the player and hit for 5 at Normal.
    for _ in 0..100 {
        world.tick()?;
        if world.player.health < 20 {
            break;
        }
    }
    assert_eq!(world.player.health, 15);
    // The Nether spawns ghasts and zombie pigmen, nothing else.
    world.entities.clear();
    world.player.dimension = -1;
    for _ in 0..200 {
        world.spawn_mobs();
    }
    assert!(!world.entities.is_empty());
    assert!(world.entities.values().all(|e| {
        e.living()
            .is_some_and(|l| matches!(l.species, Species::Ghast | Species::PigZombie))
    }));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn lightning_transforms_mobs() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-bolts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -8..=8 {
        for z in -8..=8 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 7.5);
    world.entities.clear();
    let mut place = |species| {
        let seed = world.seed_entity();
        let feet = base.as_dvec3() + DVec3::new(1.5, 1., 0.5);
        let mob = new_mob(species, feet, seed, &mut world);
        world.add_entity(mob).expect("loaded")
    };
    let pig = place(Species::Pig);
    let creeper = place(Species::Creeper);
    // Moved once, they aren't burning (Entity.fire at -1).
    world.tick()?;
    let strike = base + IVec3::Y;
    world.bolts.push(world_tick::Bolt {
        at: strike,
        seed: 1,
        rand: JavaRandom::new(1),
        flash: 2,
        left: 1,
    });
    world.tick()?;
    assert!(!world.entities.contains_key(&pig));
    let pigmen: Vec<_> = world
        .entities
        .values()
        .filter(|e| e.living().is_some_and(|l| l.species == Species::PigZombie))
        .collect();
    assert_eq!(pigmen.len(), 1);
    let l = world.entities[&creeper].living().unwrap();
    assert!(l.powered && l.health == 15, "{}", l.health);
    assert!(world.entities[&creeper].fire > 0);
    // Out of reach, the player isn't struck.
    assert_eq!(world.player.health, 20);
    // Its one more flash sets fire where it struck, at any difficulty.
    world.difficulty = 0;
    let mut ticks = 0;
    while world.bolts.first().is_some_and(|b| b.left > 0) && ticks < 20 {
        world.tick()?;
        ticks += 1;
    }
    assert_eq!(world.terrain.block(strike), block::FIRE);
    for _ in 0..20 {
        world.tick()?;
    }
    assert!(world.bolts.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn broken_sign_drops_text() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-sign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let p = world.player.feet.floor().as_ivec3() + IVec3::new(3, 0, 0);
    world.set_block(p - IVec3::Y, block::STONE, 0);
    world.set_block(p, block::SIGN, 0);
    world.sign(
        p,
        ["Hi".into(), String::new(), String::new(), String::new()],
    );
    let key = (p.x.div_euclid(16), p.z.div_euclid(16));
    let drawn = world.terrain.sign_revisions[&key];
    world.set_block(p, block::AIR, 0);
    assert!(world.terrain.all_signs().next().is_none());
    // The renderer redraws the chunk's signs without it.
    assert_ne!(world.terrain.sign_revisions[&key], drawn);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn portal_leads_to_nether() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-portal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    // Equal distances prefer ascending X/Z, then the higher run in a column.
    let low = base + IVec3::Y * 10;
    let high = low + IVec3::Y * 2;
    let candidates = [high + IVec3::Y, low + IVec3::X * 2, low, high];
    for pos in candidates {
        assert!(world.terrain.set_remote_block(pos, block::PORTAL, 0));
    }
    let middle = low.as_dvec3() + DVec3::new(1.5, 1.5, 0.5);
    assert_eq!(
        world.blocks(|blocks| blocks.find_portal(middle)),
        Some(high.as_dvec3() + DVec3::splat(0.5))
    );
    for pos in candidates {
        assert!(world.terrain.set_remote_block(pos, block::AIR, 0));
    }
    // A frame four wide and five high along X, lit inside.
    for x in 0..4 {
        for y in 0..5 {
            let edge = x == 0 || x == 3 || y == 0 || y == 4;
            let id = if edge { block::OBSIDIAN } else { block::AIR };
            world.set_block(base + IVec3::new(x, y, 0), id, 0);
        }
    }
    world.set_block(base + IVec3::new(1, 1, 0), block::FIRE, 0);
    for x in 1..3 {
        for y in 1..4 {
            assert_eq!(
                world.terrain.block(base + IVec3::new(x, y, 0)),
                block::PORTAL
            );
        }
    }
    // Breaking the frame puts it out.
    world.set_block(base + IVec3::new(0, 2, 0), block::AIR, 0);
    assert_eq!(world.terrain.block(base + IVec3::new(1, 2, 0)), block::AIR);
    world.set_block(base + IVec3::new(0, 2, 0), block::OBSIDIAN, 0);
    world.set_block(base + IVec3::new(1, 1, 0), block::FIRE, 0);
    world.entities.clear();
    let feet = base.as_dvec3() + DVec3::new(1.5, 1., 0.5);
    world.player.feet = feet;
    // A tick to step in, then 0.0125 a tick up to 1.
    let mut ticks = 0;
    while !world.in_nether() && ticks < 100 {
        world.player.feet = feet;
        world.tick()?;
        ticks += 1;
    }
    assert!(world.in_nether());
    assert!((81..=82).contains(&ticks), "{ticks}");
    // The terrain is built behind the loading screen before the Teleporter runs.
    assert_eq!(world.building(), Some(("Entering the Nether", 0)));
    assert!(world.moved.is_none());
    let mut last = 0;
    while let Some((_, percent)) = world.building() {
        assert!(percent >= last);
        last = percent;
        // As a frame does: the chunks round the player streamed in, then the building.
        world.stream(Duration::from_millis(8))?;
        world.build_some(Duration::from_millis(50))?;
    }
    let arrived = world.moved.take().expect("moved");
    assert_eq!(arrived, world.player.feet);
    assert!((arrived.x - feet.x / 8.).abs() <= 17. && (arrived.z - feet.z / 8.).abs() <= 17.);
    assert_eq!(
        world.terrain.block(arrived.floor().as_ivec3()),
        block::PORTAL
    );
    // Standing in the portal it came out of doesn't take it back.
    for _ in 0..100 {
        world.player.feet = arrived;
        world.tick()?;
    }
    assert!(world.in_nether());
    // The Nether has no height map, so a plant under its roof counts as under the sky.
    assert!(world.blocks(|b| b.sees_sky(arrived.floor().as_ivec3())));
    // It opens in the Nether again.
    world.save(true)?;
    drop(world);
    assert!(dir.join("DIM-1").join("region").is_dir());
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    assert!(world.in_nether());
    assert_eq!(world.terrain.lighting.dimension, -1);
    assert_eq!(world.player.feet, arrived);
    // Dying there, the player respawns in the Overworld behind two loading screens.
    world.player.health = 0;
    world.respawn()?;
    assert!(!world.in_nether());
    assert_eq!(world.player.health, 20);
    let mut screens = Vec::new();
    while let Some((title, _)) = world.building() {
        if screens.last() != Some(&title) {
            screens.push(title);
        }
        world.build_some(Duration::from_millis(50))?;
    }
    assert_eq!(screens, ["Leaving the Nether", "Respawning"]);
    assert!(!world.colliding(world.player.feet));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn riding_pigs_and_spider_jockeys() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-riding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -4..=4 {
        for z in -4..=8 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.entities.clear();
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    let seed = world.seed_entity();
    let up = base.as_dvec3() + DVec3::new(0.5, 11., 3.5);
    let mob = new_mob(Species::Pig, up, seed, &mut world);
    let pig = world.add_entity(mob).expect("loaded");
    let mut inventory = Inventory::default();
    // Only a saddled pig takes the player on.
    world.use_on_entity(pig, &mut inventory);
    assert_eq!(world.vehicle, None);
    world
        .entities
        .get_mut(&pig)
        .expect("a pig")
        .living_mut()
        .flags = 1;
    world.use_on_entity(pig, &mut inventory);
    assert_eq!(world.vehicle, Some(pig));
    // It falls ten blocks with the player on its back, and both are hurt.
    let health = world.player.health;
    for _ in 0..40 {
        world.tick()?;
    }
    let e = &world.entities[&pig];
    let seat = e.position + DVec3::Y * (0.9 * 0.75 + 1.12 - 1.62);
    assert!(
        (world.player.feet - seat).length() < 1e-4,
        "{:?}",
        world.player.feet
    );
    assert!(e.living().expect("a pig").health < 10);
    assert!(world.player.health < health);
    assert!(world.flew_pig);
    // Off again, on top of it.
    world.use_on_entity(pig, &mut inventory);
    assert_eq!(world.vehicle, None);
    let top = world.entities[&pig].bounds().max.y;
    assert_eq!(world.moved.map(|f| f.y), Some(top));
    // A skeleton on a spider sits on its back until the spider is gone.
    world.entities.clear();
    let low = base.as_dvec3() + DVec3::new(0.5, 1., 6.5);
    let seed = world.seed_entity();
    let mob = new_mob(Species::Spider, low, seed, &mut world);
    let spider = world.add_entity(mob).expect("loaded");
    let seed = world.seed_entity();
    let mut mob = new_mob(Species::Skeleton, low, seed, &mut world);
    mob.riding = Some(spider);
    let skeleton = world.add_entity(mob).expect("loaded");
    world.entities.get_mut(&spider).expect("a spider").rider = Some(Target::Entity(skeleton));
    for _ in 0..5 {
        world.tick()?;
    }
    let (s, k) = (&world.entities[&spider], &world.entities[&skeleton]);
    assert!((k.position - (s.position + DVec3::Y * (0.9 * 0.75 - 0.5))).length() < 1e-4);
    world.entities.get_mut(&spider).expect("a spider").dead = true;
    world.tick()?;
    assert_eq!(world.entities[&skeleton].riding, None);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn slimes_split_and_squid_swim() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-slimes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -8..=8 {
        for z in -8..=8 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.health = 20;
    world.entities.retain(|_, e| e.living().is_none());
    let seed = world.seed_entity();
    let feet = world.player.feet + DVec3::new(0., 0., 4.);
    let mut slime = new_mob(Species::Slime, feet, seed, &mut world);
    slime.living_mut().health = 16;
    slime.living_mut().flags = 4;
    let saved = slime.to_nbt();
    assert_eq!(saved.int("Size"), 3);
    let id = world.add_entity(slime).expect("loaded");
    // It hops at the player and hurts by its size, with no difficulty scaling.
    let mut hopped = false;
    for _ in 0..300 {
        world.tick()?;
        hopped |= world.entities[&id].motion.velocity.y > 0.3;
        if world.player.health < 20 {
            break;
        }
    }
    assert!(hopped);
    assert_eq!(world.player.health, 16);
    // Killed at exactly no health it splits in four of size 2.
    world.player.health = 0;
    let mut slime = world.entities.remove(&id).unwrap();
    slime.living_mut().hearts_reset();
    slime.attack_mob(None, 16, &mut world);
    world.entities.insert(id, slime);
    for _ in 0..22 {
        world.tick()?;
    }
    // Only those from the split: World.rand is unseeded, so others may have spawned.
    let sizes: Vec<u8> = world
        .entities
        .values()
        .filter(|e| (e.position - feet).length() < 8.)
        .filter_map(|e| e.living().filter(|l| l.species == Species::Slime))
        .map(|l| l.flags)
        .collect();
    assert_eq!(sizes, [2, 2, 2, 2]);
    // A squid in a pool swims and stays wet; dead, it drops ink.
    world.entities.clear();
    // Walled, so the water can't carry it off the floor.
    for x in -3_i32..=3 {
        for z in -3_i32..=3 {
            for y in 1..=4 {
                let id = if x.abs() == 3 || z.abs() == 3 {
                    block::STONE
                } else if y < 4 {
                    block::WATER_STILL
                } else {
                    continue;
                };
                world.set_block(base + IVec3::new(x, y, z - 5), id, 0);
            }
        }
    }
    let seed = world.seed_entity();
    let at = (base + IVec3::new(0, 2, -5)).as_dvec3() + DVec3::new(0.5, 0., 0.5);
    let squid = new_mob(Species::Squid, at, seed, &mut world);
    let id = world.add_entity(squid).expect("loaded");
    for _ in 0..100 {
        world.tick()?;
    }
    let squid = &world.entities[&id];
    assert!(squid.alive() && squid.air == 300);
    assert!(squid.motion.velocity.length() > 0.);
    let mut squid = world.entities.remove(&id).unwrap();
    squid.attack_mob(None, 10, &mut world);
    world.entities.insert(id, squid);
    let ink = world
        .entities
        .values()
        .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == 351))
        .count();
    assert!((1..=3).contains(&ink));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn wolves_tame_and_turn_hostile() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-wolves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    // World.rand is seeded from the clock; the follow below wandered off ~1 run in 10.
    world.random = JavaRandom::new(173);
    world.entity_seeds = JavaRandom::new(174);
    world.username = "Steve".into();
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -10..=10 {
        for z in -10..=10 {
            world.set_block(base + IVec3::new(x, 0, z), block::GRASS, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.health = 20;
    let place = |w: &mut LocalWorld, offset: DVec3| {
        let seed = w.seed_entity();
        let feet = w.player.feet + offset;
        let wolf = new_mob(Species::Wolf, feet, seed, w);
        w.add_entity(wolf).expect("loaded")
    };
    // Bones tame it one time in three; it sits, heals to 20 and is the player's.
    let id = place(&mut world, DVec3::new(0., 0., 2.));
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id: 352,
        count: 64,
        damage: 0,
    });
    while world.entities[&id].living().unwrap().flags & 4 == 0 {
        world.use_on_entity(id, &mut inventory);
    }
    assert!(inventory.slots[36].unwrap().count < 64);
    let wolf = world.entities[&id].living().unwrap();
    assert_eq!((wolf.flags, wolf.health), (5, 20));
    let saved = world.entities[&id].to_nbt();
    assert_eq!(saved.string("Owner"), "Steve");
    assert_eq!(saved.byte("Sitting"), 1);
    // Its owner makes it stand, and it comes along when the owner walks off.
    inventory.slots[36] = None;
    world.use_on_entity(id, &mut inventory);
    assert_eq!(world.entities[&id].living().unwrap().flags & 1, 0);
    world.player.feet += DVec3::new(0., 0., -8.);
    let far = |w: &LocalWorld| (w.entities[&id].position - w.player.feet).length();
    let start = far(&world);
    for _ in 0..200 {
        world.tick()?;
    }
    assert!(far(&world) < start - 2., "it didn't follow");
    assert_eq!(world.entities[&id].living().unwrap().target, None);
    // Hitting a wild wolf angers it and its pack.
    let wild = place(&mut world, DVec3::new(3., 0., 0.));
    let other = place(&mut world, DVec3::new(-3., 0., 0.));
    inventory.slots[36] = None;
    world.attack_entity(wild, &mut inventory);
    for wolf in [wild, other] {
        let l = world.entities[&wolf].living().unwrap();
        assert_eq!(l.flags & 2, 2);
        assert_eq!(l.target, Some(Target::Player(1)));
    }
    // The player's own wolf joins in (EntityPlayer.alertWolves).
    assert_eq!(
        world.entities[&id].living().unwrap().target,
        Some(Target::Entity(wild))
    );
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn animals_spawn_wander_and_drop() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-mobs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    // Animals come on their own in daylight on grass, away from the player.
    for _ in 0..400 {
        world.spawn_mobs();
    }
    let animals = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Mob(_)))
            .count()
    };
    assert!(animals(&world) > 0, "nothing spawned");
    world
        .entities
        .retain(|_, e| !matches!(e.kind, Kind::Mob(_)));
    // A grass field up in the air, and a pig dropped onto it.
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -6..=6 {
        for z in -6..=6 {
            world.set_block(base + IVec3::new(x, 0, z), block::GRASS, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 5.5);
    let seed = world.seed_entity();
    let pig = new_mob(
        Species::Pig,
        base.as_dvec3() + DVec3::new(0.5, 3., 0.5),
        seed,
        &mut world,
    );
    let id = world.add_entity(pig).expect("loaded");
    let mut landed = false;
    for _ in 0..200 {
        world.tick()?;
        let pig = &world.entities[&id];
        landed |= pig.motion.grounded;
        assert!(pig.alive());
    }
    assert!(landed);
    // A diamond sword does 10, one more while falling: the pig dies, drops and goes.
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id: 276,
        count: 1,
        damage: 0,
    });
    world.falling = true;
    world.attack_entity(id, &mut inventory);
    assert_eq!(inventory.slots[36].unwrap().damage, 1);
    assert!(!world.entities[&id].alive());
    for _ in 0..20 {
        world.tick()?;
    }
    assert!(world.entities.contains_key(&id));
    world.tick()?;
    assert!(!world.entities.contains_key(&id));
    // Shears take 2 to 4 wool off a sheep; dye then doesn't take.
    let seed = world.seed_entity();
    let mut sheep = new_mob(
        Species::Sheep,
        base.as_dvec3() + DVec3::new(0.5, 1., 0.5),
        seed,
        &mut world,
    );
    sheep.living_mut().flags = 14;
    let id = world.add_entity(sheep).expect("loaded");
    let wool = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == 35 && stack.damage == 14))
            .count()
    };
    inventory.slots[36] = Some(ItemStack {
        id: 359,
        count: 1,
        damage: 0,
    });
    world.use_on_entity(id, &mut inventory);
    assert!((2..=4).contains(&wool(&world)));
    assert_eq!(world.entities[&id].living().unwrap().flags, 30);
    inventory.slots[36] = Some(ItemStack {
        id: 351,
        count: 1,
        damage: 4,
    });
    world.use_on_entity(id, &mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(1));
    // It saves and loads with its colour and shorn.
    let tag = world.entities[&id].to_nbt();
    let loaded = Entity::from_nbt(&tag, 0).expect("a sheep");
    assert_eq!(loaded.living().unwrap().flags, 30);
    // A cow fills an empty bucket with milk.
    let seed = world.seed_entity();
    let cow = new_mob(
        Species::Cow,
        base.as_dvec3() + DVec3::new(-3.5, 1., 0.5),
        seed,
        &mut world,
    );
    let id = world.add_entity(cow).expect("loaded");
    inventory.slots[36] = Some(ItemStack {
        id: 325,
        count: 1,
        damage: 0,
    });
    world.use_on_entity(id, &mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(335));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn nearby_drops_merge() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-item-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 0, &AtomicBool::new(false))?;
    world.ticks = Ticks::default();
    let at = world.player.feet.floor().as_ivec3();
    let floor = IVec3::new(at.x + 8, 100, at.z);
    for x in -2..=4 {
        for z in -2..=2 {
            world.set_block(floor + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.entities.clear();
    let stack = |id, count| ItemStack {
        id,
        count,
        damage: 0,
    };
    let on = |dx: f64| floor.as_dvec3() + DVec3::new(0.5 + dx, 1.2, 0.5);
    // Three heaps of cobblestone close together, two shovels that can't stack, and dirt
    // apart. Whole items join only while the total fits a stack, so 3 + 5 can't take 60.
    for (dx, item) in [
        (0., stack(4, 3)),
        (0.3, stack(4, 5)),
        (0.5, stack(4, 60)),
        (0.2, stack(269, 1)),
        (0.1, stack(269, 1)),
        (3., stack(3, 2)),
    ] {
        world.new_item(on(dx), item, Some(DVec3::ZERO), 10);
    }
    for _ in 0..30 {
        world.tick()?;
    }
    // Only the drops lying on the floor count. The world around it keeps ticking on a clock
    // seed, and tall grass a random tick pops there now and then leaves seeds.
    let on_floor = |position: DVec3| {
        let from = position - floor.as_dvec3();
        (-2. ..5.).contains(&from.x) && (1. ..3.).contains(&from.y) && (-2. ..3.).contains(&from.z)
    };
    let mut counts: Vec<(u16, u8)> = world
        .entities
        .values()
        .filter_map(|e| match e.kind {
            Kind::Item { stack, .. } if on_floor(e.position) => Some((stack.id, stack.count)),
            _ => None,
        })
        .collect();
    counts.sort();
    assert_eq!(counts, [(3, 2), (4, 8), (4, 60), (269, 1), (269, 1)]);
    // The merged ones went from the session's view as plain removals, not pickups.
    assert!(world.gone.iter().all(|(_, picked)| picked.is_none()));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn spc_settings_change_world() -> Result<()> {
    use crate::world_mobs::Species;
    let dir = std::env::temp_dir().join(format!("oxide-spc-world-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "SPC", "173", 2, &cancel)?;
    let stone = ItemStack {
        id: block::STONE.into(),
        count: 10,
        damage: 0,
    };
    let spawn = |world: &mut LocalWorld, species, offset: DVec3| {
        let before: std::collections::BTreeSet<i32> = world.entities.keys().copied().collect();
        let feet = world.player.feet + offset;
        assert!(world.spawn_mob(species, feet, 0.));
        *world
            .entities
            .keys()
            .find(|id| !before.contains(id))
            .expect("spawned")
    };
    let health = |world: &LocalWorld, id: i32| match &world.entities[&id].kind {
        Kind::Mob(l) => l.health,
        _ => unreachable!(),
    };

    // Without damage a hit does nothing and makes no sound, and kill can't kill.
    world.cheats.damage = false;
    world.player.health = 20;
    world.player_events.clear();
    world.attack(5);
    world.kill_player();
    assert_eq!(world.player.health, 20);
    assert!(world.player_events.is_empty());
    world.cheats.damage = true;
    // Falls and drowning hurt only with their settings on.
    (world.cheats.fall_damage, world.cheats.water_damage) = (false, false);
    world.life.hearts = 0;
    world.queue_movement_damage(6, true);
    world.queue_movement_damage(2, false);
    world.tick()?;
    assert_eq!(world.player.health, 20);
    (world.cheats.fall_damage, world.cheats.water_damage) = (true, true);
    // The fireproof burn out four times as fast and aren't hurt.
    world.cheats.fire_immune = true;
    world.player.fire = 100;
    world.tick()?;
    assert_eq!((world.player.fire, world.player.health), (96, 20));
    world.cheats.fire_immune = false;
    world.player.fire = 0;

    // The clock runs time_speed ticks more each tick.
    world.cheats.time_speed = 3;
    let time = world.time;
    world.cheat_tick();
    assert_eq!(world.time, time + 3);
    world.cheats.time_speed = 0;
    // Infinite items keep every main stack full.
    world.player.slots[9] = Some(stone);
    world.cheats.infinite_items = true;
    world.cheat_tick();
    assert_eq!(world.player.slots[9].map(|s| s.count), Some(64));
    world.cheats.infinite_items = false;
    // Without drops the world's items go, but the player's own throws stay.
    world.cheats.drops = false;
    let at = world.player.feet + DVec3::new(1., 1., 0.);
    let dropped = world.new_item(at, stone, None, 10).expect("dropped");
    world.throw(stone);
    world.cheat_tick();
    assert!(world.entities[&dropped].dead);
    assert!(
        world.entities.values().any(|e| !e.dead
            && matches!(e.kind, Kind::Item { age, stack, .. } if age < 0 && stack == stone))
    );
    world.cheats.drops = true;
    world.entities.clear();

    // Frozen mobs stay put and don't attack; without mob damage they still move.
    let creeper = spawn(&mut world, Species::Creeper, DVec3::new(3., 4., 0.));
    let push = |world: &mut LocalWorld| {
        let mob = world.entities.get_mut(&creeper).expect("creeper");
        mob.motion.velocity = DVec3::new(0.3, 0.3, 0.);
    };
    world.cheats.mobs_frozen = true;
    let held = world.entities[&creeper].position;
    for _ in 0..5 {
        push(&mut world);
        world.tick()?;
    }
    let mob = &world.entities[&creeper];
    assert_eq!(mob.position, held);
    assert_eq!(mob.motion.velocity, DVec3::ZERO);
    assert!(matches!(&mob.kind, Kind::Mob(l) if l.attack_time == 20 && l.fuse == -1));
    world.cheats.mobs_frozen = false;
    world.cheats.mob_damage = false;
    push(&mut world);
    world.tick()?;
    assert_ne!(world.entities[&creeper].position, held, "it moves again");
    world.cheats.mob_damage = true;
    world.entities.clear();

    // Instant kill: one punch kills any mob.
    let pig = spawn(&mut world, Species::Pig, DVec3::new(1., 0., 0.));
    world.cheats.instant_kill = true;
    let mut inventory = Inventory::default();
    world.attack_entity(pig, &mut inventory);
    assert!(health(&world, pig) <= 0);
    world.cheats.instant_kill = false;
    // killnpc picks animals or monsters near the eyes and gives no loot; killall a class.
    let cow = spawn(&mut world, Species::Cow, DVec3::new(2., 0., 2.));
    let zombie = spawn(&mut world, Species::Zombie, DVec3::new(-2., 0., 2.));
    let far = spawn(&mut world, Species::Cow, DVec3::new(40., 0., 0.));
    world.kill_npcs(16., Npcs::Animals);
    assert!(health(&world, cow) <= 0);
    assert!(health(&world, zombie) > 0 && health(&world, far) > 0);
    world.kill_npcs(1024., Npcs::Monsters);
    assert!(health(&world, zombie) <= 0 && health(&world, far) > 0);
    assert_eq!(world.kill_all(Class::named("cow").expect("class")), 2);
    assert!(world.entities[&far].dead);
    assert_eq!(Class::named("Giant").map(|c| world.kill_all(c)), Some(0));
    world.entities.clear();

    // keepitems: death drops nothing, and the next player has it all back.
    world.player.slots[36] = Some(stone);
    world.player.slots[5] = Some(ItemStack {
        id: 310,
        count: 1,
        damage: 0,
    });
    world.cheats.keep_items = true;
    world.life.hearts = 0;
    world.kill_player();
    assert!(world.player.health <= 0);
    assert!(world.player.slots.iter().all(Option::is_none));
    assert!(
        world
            .entities
            .values()
            .all(|e| !matches!(e.kind, Kind::Item { .. }))
    );
    world.respawn()?;
    while world.building().is_some() {
        world.build_some(Duration::from_secs(60))?;
    }
    assert_eq!(world.player.slots[36], Some(stone));
    assert_eq!(world.player.slots[5].map(|s| s.id), Some(310));
    world.cheats.keep_items = false;

    // home: back to the spawn, standing, facing south and level.
    world.put_player(world.player.feet + DVec3::new(30., 20., 0.));
    (world.player.yaw, world.player.pitch) = (90., 45.);
    world.go_home();
    let spawn_at = world.spawn.as_dvec3();
    assert!((world.player.feet.x - spawn_at.x - 0.5).abs() < 1e-9);
    assert!((world.player.feet.z - spawn_at.z - 0.5).abs() < 1e-9);
    assert!(world.player_fits(world.eye_position()));
    assert_eq!((world.player.yaw, world.player.pitch), (0., 0.));
    // setspawn moves where the next player starts, and level.dat keeps it.
    let new_spawn = world.spawn + IVec3::new(5, 0, 5);
    world.set_spawn_point(new_spawn);
    assert_eq!(world.spawn, new_spawn);
    // platform: glass two blocks under the eyes' block.
    world.put_player(world.player.feet + DVec3::Y * 10.);
    world.platform();
    let under = world.eye_position().floor().as_ivec3() - IVec3::Y * 2;
    assert_eq!(world.terrain.block(under), block::GLASS);
    // extinguish: fire round the player goes out, the player's too.
    let fire = world.eye_position().floor().as_ivec3() + IVec3::new(2, 0, 1);
    world.set_block(fire, block::FIRE, 0);
    world.player.fire = 50;
    world.extinguish(16);
    assert_eq!(world.terrain.block(fire), block::AIR);
    assert_eq!(world.player.fire, 0);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Caves that open onto a cliff or sit under an overhang are lit from the side once generated.
/// Beta's generateSkylightMap dropped that light, leaving them black until a nearby block
/// changed; these seeds had such caves in the starting area, some across chunk borders.
#[test]
fn generated_caves_lit_from_side() -> Result<()> {
    use crate::block_update::Level;
    for seed in ["173", "42"] {
        let dir =
            std::env::temp_dir().join(format!("oxide-side-light-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut world = LocalWorld::open(&dir, "Test", seed, 0, &AtomicBool::new(false))?;
        light_queue::drain(&mut world);
        let sky = |w: &mut LocalWorld, q: IVec3| w.chunk(chunk_of(q)).get_sky_light(q);
        let keys: Vec<_> = world.terrain.chunks.keys().copied().collect();
        for (cx, cz) in keys {
            // Only chunks with all their neighbours, since edge columns wait for those.
            if !(-1..=1).all(|dx| (-1..=1).all(|dz| world.loaded((cx + dx, cz + dz)))) {
                continue;
            }
            for x in cx * 16..cx * 16 + 16 {
                for z in cz * 16..cz * 16 + 16 {
                    let column = IVec3::new(x, 0, z);
                    let top = light_queue::column_height(world.chunk(chunk_of(column)), column);
                    for y in 1..top.min(127) {
                        let p = IVec3::new(x, y, z);
                        if world.terrain.block(p) != block::AIR {
                            continue;
                        }
                        let brightest = [
                            IVec3::X,
                            IVec3::NEG_X,
                            IVec3::Y,
                            IVec3::NEG_Y,
                            IVec3::Z,
                            IVec3::NEG_Z,
                        ]
                        .into_iter()
                        .map(|d| sky(&mut world, p + d))
                        .max()
                        .unwrap();
                        let own = sky(&mut world, p);
                        assert!(
                            own + 1 >= brightest,
                            "seed {seed}: sky light {own} at {p} beside {brightest}"
                        );
                    }
                }
            }
        }
        drop(world);
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

#[test]
fn placed_spawner_makes_pigs() -> Result<()> {
    use crate::world_mobs::Species;
    let dir = std::env::temp_dir().join(format!("oxide-spawner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Spawner", "173", 2, &AtomicBool::new(false))?;
    // A grass field up in the daylight, the player at its edge and a spawner in the middle.
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x + 6, 100, at.z);
    for x in -6..=6 {
        for z in -6..=6 {
            world.set_block(base + IVec3::new(x, 0, z), block::GRASS, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 5.5);
    let spawner = base + IVec3::Y;
    let key = tile_key(spawner);
    assert!(world.set_block(spawner, block::SPAWNER, 0));
    let state = |w: &LocalWorld| match w.tiles.get(&key) {
        Some(Tile::Spawner(s)) => Some((s.mob.clone(), s.delay)),
        _ => None,
    };
    // Its pigs are the ones within its own count's reach: 8 blocks, 4 up and down.
    let area = BoundingBox {
        min: spawner.as_dvec3(),
        max: spawner.as_dvec3() + DVec3::ONE,
    }
    .inflate(DVec3::new(8., 4., 8.));
    let pigs = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| {
                e.living().is_some_and(|l| l.species == Species::Pig) && e.bounds().intersects(area)
            })
            .count()
    };
    // Placing it makes a pig spawner, as BlockContainer.onBlockAdded does, 20 ticks from
    // its first try; the cage shows a pig, turning.
    world.tick()?;
    assert_eq!(state(&world), Some(("Pig".into(), 19)));
    let caged = world.terrain.spawners[&key];
    assert_eq!(caged.mob, Some(90));
    assert!(caged.yaw > caged.last_yaw);
    for _ in 0..19 {
        world.tick()?;
    }
    assert_eq!(state(&world), Some(("Pig".into(), 0)));
    assert_eq!(pigs(&world), 0);
    // Out of delay, it tries every tick until a pig fits on the grass; then it waits 200
    // to 799 ticks, having puffed where the pig appeared.
    world.particles.clear();
    let mut tries = 0;
    while pigs(&world) == 0 {
        tries += 1;
        assert!(tries < 200, "the spawner never made a pig");
        world.tick()?;
    }
    let delay = state(&world).unwrap().1;
    assert!((200..800).contains(&delay), "delay {delay}");
    let puffs = world
        .particles
        .iter()
        .filter(|p| p.0 == crate::ambient_particles::Spawned::Explode)
        .count();
    assert!(puffs >= 20, "{puffs} puffs");
    // With six pigs about it makes no more, and waits again.
    for _ in 0..40 {
        if let Some(Tile::Spawner(s)) = world.tiles.get_mut(&key) {
            s.delay = 0;
        }
        world.tick()?;
        assert!(pigs(&world) <= 6, "{} pigs", pigs(&world));
    }
    assert_eq!(pigs(&world), 6);
    assert!(state(&world).unwrap().1 >= 200);
    // It keeps its mob and delay through a save, and does nothing with nobody within 16
    // blocks.
    world.save(true)?;
    let saved = world.saving.read(chunk_of(spawner))?.unwrap();
    let tag = saved
        .extra
        .list("TileEntities")
        .iter()
        .find(|t| t.string("id") == "MobSpawner")
        .cloned()
        .expect("the spawner is saved");
    assert_eq!(tag.string("EntityId"), "Pig");
    assert_eq!(
        IVec3::new(tag.int("x"), tag.int("y"), tag.int("z")),
        spawner
    );
    world
        .entities
        .retain(|_, e| !matches!(e.kind, Kind::Mob(_)));
    if let Some(Tile::Spawner(s)) = world.tiles.get_mut(&key) {
        s.delay = 0;
    }
    world.player.feet = spawner.as_dvec3() + DVec3::new(0.5, 0., 20.5);
    for _ in 0..20 {
        world.tick()?;
    }
    assert_eq!(state(&world), Some(("Pig".into(), 0)));
    assert_eq!(pigs(&world), 0);
    // Breaking it takes the tile entity and the caged pig with it.
    assert!(world.set_block(spawner, block::AIR, 0));
    assert!(state(&world).is_none());
    assert!(!world.terrain.spawners.contains_key(&key));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn creative_mode_spares_player_and_items() -> Result<()> {
    use crate::world_mobs::{Species, Surroundings, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-creative-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Creative", "173", 2, &cancel)?;
    // A world is Survival until it is told otherwise.
    assert!(!world.creative);
    // A stone floor up in the air to work on.
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 100, at.z);
    for x in -4..=4 {
        for z in -4..=4 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    let items = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Item { .. }))
            .count()
    };
    let hit = |w: &LocalWorld, pos: IVec3, face| BlockHit {
        pos,
        face,
        state: w.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    let stack = |id: u16, count| {
        Some(ItemStack {
            id,
            count,
            damage: 0,
        })
    };
    // In Survival a hit hurts.
    assert!(world.attack(3));
    assert_eq!(world.player.health, 17);
    world.life.hearts = 0;
    // A zombie beside the player comes for it.
    let seed = world.seed_entity();
    let beside = base.as_dvec3() + DVec3::new(3.5, 1., 0.5);
    let zombie = new_mob(Species::Zombie, beside, seed, &mut world);
    let zombie = world.add_entity(zombie).expect("loaded");
    let hunted = |w: &LocalWorld| w.entities[&zombie].living().unwrap().target;
    for _ in 0..40 {
        if hunted(&world).is_some() {
            break;
        }
        world.update_entities();
    }
    assert_eq!(hunted(&world), Some(Target::Player(1)));
    world.set_creative(true);
    // In Creative nothing hunts the player: the zombie forgets it and finds nobody.
    assert!(Surroundings::nearest_player(&world, beside).is_some());
    assert!(Surroundings::prey(&world, beside).is_none());
    world.entities.get_mut(&zombie).unwrap().living_mut().target = None;
    let health = world.player.health;
    for _ in 0..60 {
        world.update_entities();
        assert_eq!(hunted(&world), None);
    }
    world.entities.remove(&zombie);
    // Nothing hurts either: a hit, a fall, drowning.
    assert!(!world.attack(5));
    world.queue_movement_damage(8, true);
    world.queue_movement_damage(2, false);
    world.update_entities();
    assert_eq!(world.player.health, health);
    // The void and the kill command still do.
    world.life.hearts = 0;
    assert!(world.attack_unstoppably(None, 2));
    assert_eq!(world.player.health, health - 2);
    // A block breaks at the click, drops nothing and wears nothing.
    let mut inventory = Inventory::default();
    inventory.slots[36] = stack(278, 1);
    let stone = base + IVec3::new(2, 0, 2);
    let before = items(&world);
    let broken = world.dig(0, hit(&world, stone, 1), &mut inventory);
    assert_eq!(broken, Some((block::STONE, 0)));
    assert_eq!(world.terrain.block(stone), block::AIR);
    assert_eq!(items(&world), before);
    assert_eq!(inventory.slots[36], stack(278, 1));
    // Obsidian is no harder.
    let obsidian = base + IVec3::new(2, 0, -2);
    world.set_block(obsidian, block::OBSIDIAN, 0);
    inventory.slots[36] = None;
    assert!(
        world
            .dig(0, hit(&world, obsidian, 1), &mut inventory)
            .is_some()
    );
    assert_eq!(world.terrain.block(obsidian), block::AIR);
    // A sword in the hand breaks nothing.
    inventory.slots[36] = stack(276, 1);
    let kept = base + IVec3::new(-2, 0, 2);
    assert_eq!(world.dig(0, hit(&world, kept, 1), &mut inventory), None);
    assert_eq!(world.terrain.block(kept), block::STONE);
    inventory.slots[36] = None;
    // A click that puts out fire does only that.
    world.set_block(kept + IVec3::Y, block::FIRE, 0);
    assert_eq!(world.dig(0, hit(&world, kept, 1), &mut inventory), None);
    assert_eq!(world.terrain.block(kept + IVec3::Y), block::AIR);
    assert_eq!(world.terrain.block(kept), block::STONE);
    // A door goes whole from either half, and leaves no door behind.
    let door = base + IVec3::new(-2, 1, -2);
    for upper in [true, false] {
        world.set_block(door, block::WOOD_DOOR, 0);
        world.set_block(door + IVec3::Y, block::WOOD_DOOR, 8);
        let half = if upper { door + IVec3::Y } else { door };
        let before = items(&world);
        assert!(world.dig(0, hit(&world, half, 2), &mut inventory).is_some());
        assert_eq!(world.terrain.block(door), block::AIR);
        assert_eq!(world.terrain.block(door + IVec3::Y), block::AIR);
        assert_eq!(items(&world), before, "upper half: {upper}");
    }
    // The bow needs no arrow, and its arrow is not one to pick up.
    inventory.slots = [None; 45];
    inventory.slots[36] = stack(261, 1);
    let arrows = |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Arrow(_)))
            .count()
    };
    world.use_item(&mut inventory);
    assert_eq!(arrows(&world), 1);
    world.set_creative(false);
    world.use_item(&mut inventory);
    assert_eq!(arrows(&world), 1, "Survival needs an arrow");
    world.set_creative(true);
    // The mode is the level's: it is there when the world opens again.
    world.save(true)?;
    drop(world);
    let world = LocalWorld::open(&dir, "Creative", "173", 2, &cancel)?;
    assert!(world.creative);
    // Through the session, what is used is not used up: a block placed, a tool worn.
    let floor = world.player.feet.floor().as_ivec3() - IVec3::Y;
    let mut session = Session::singleplayer(world);
    assert!(session.creative());
    let on = |session: &Session, pos: IVec3| BlockHit {
        pos,
        face: 1,
        state: session.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    let (first, second) = (floor + IVec3::new(3, 0, 0), floor + IVec3::new(3, 0, 2));
    assert_eq!(session.terrain.block(first), block::STONE);
    session.inventory.slots[36] = stack(block::GLASS.into(), 3);
    session.interact(Command::Use(Some(on(&session, first))))?;
    assert_eq!(session.terrain.block(first + IVec3::Y), block::GLASS);
    assert_eq!(session.inventory.slots[36], stack(block::GLASS.into(), 3));
    // Flint and steel lights without wearing.
    session.inventory.slots[36] = stack(259, 1);
    session.interact(Command::Use(Some(on(&session, second))))?;
    assert_eq!(session.terrain.block(second + IVec3::Y), block::FIRE);
    assert_eq!(session.inventory.slots[36], stack(259, 1));
    // Back in Survival the same block is used up as it is placed.
    session.set_creative(false);
    assert!(!session.creative());
    let third = floor + IVec3::new(3, 0, -2);
    session.inventory.slots[36] = stack(block::GLASS.into(), 3);
    session.interact(Command::Use(Some(on(&session, third))))?;
    assert_eq!(session.terrain.block(third + IVec3::Y), block::GLASS);
    assert_eq!(session.inventory.slots[36], stack(block::GLASS.into(), 2));
    drop(session);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Sand that is to fall past where entities move, in land drawn further out than Beta had it
/// loaded, lands at once: no entity hangs there with its block still in place. The entities
/// earlier versions saved so are blocks again when their chunk is loaded.
#[test]
fn sand_far_from_the_player_falls_without_an_entity() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-far-sand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Sand", "173", 2, &AtomicBool::new(false))?;
    let at = world.player.feet.floor().as_ivec3();
    let floor = IVec3::new(at.x, 90, at.z);
    let high = floor + IVec3::Y * 5;
    let falling = |w: &LocalWorld| {
        (w.entities.values())
            .filter(|e| {
                matches!(e.kind, Kind::Falling { .. }) && e.position.distance(high.as_dvec3()) < 8.
            })
            .count()
    };
    world.set_block(floor, block::STONE, 0);
    let home = world.centre;
    for (centre, entities) in [(home, 1), ((home.0 + 14, home.1), 0)] {
        world.centre = centre;
        for y in 1..=5 {
            world.set_block(floor + IVec3::Y * y, block::AIR, 0);
        }
        world.set_block(high, block::SAND, 0);
        world.blocks(|b| b.fall(high, block::SAND));
        assert_eq!(falling(&world), entities);
        let landed = world.terrain.block(floor + IVec3::Y) == block::SAND;
        assert_eq!(landed, entities == 0);
        world.entities.clear();
    }
    // One an earlier version left, and one that was on its way.
    world.centre = home;
    world.set_block(high, block::SAND, 0);
    let middle = high.as_dvec3() + DVec3::splat(0.5);
    let stuck = Entity::falling(middle, block::SAND, 1);
    let mut moving = Entity::falling(middle - DVec3::Y, block::SAND, 1);
    moving.motion.velocity.y = -0.2;
    let key = chunk_of(high);
    let mut extra = Tag::Compound(Vec::new());
    extra.set(
        "Entities",
        Tag::List(10, vec![stuck.to_nbt(), stuck.to_nbt(), moving.to_nbt()]),
    );
    let chunk = world.terrain.chunks.get(&key).expect("loaded").clone();
    let waiting = world.ticks.waiting();
    world.join_loaded(
        key,
        LoadedChunk {
            chunk,
            extra,
            signs: Vec::new(),
        },
    );
    assert_eq!(falling(&world), 1, "only the one that was falling");
    assert!(
        world.ticks.waiting() <= waiting + 1,
        "one tick for them all"
    );
    assert!((world.ticks.scheduled().iter()).any(|(_, tick)| *tick == (high, block::SAND)));
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

/// Sand placed in the air again and again, as a held button places it: each block falls and
/// lands on the last, and none is placed into the one still falling (World.
/// canBlockBePlacedAt keeps a block out of a falling block, a mob, a boat, a minecart or
/// lit TNT). Placed into it, the new block was taken by the falling one, which then dropped
/// as an item.
#[test]
fn sand_placed_over_falling_sand_waits_for_it() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let dir = std::env::temp_dir().join(format!("oxide-sand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Sand", "173", 2, &cancel)?;
    world.set_creative(true);
    // A stone floor in the air, the player at one end and a pillar to build off at the other.
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 90, at.z);
    for x in -4..=4 {
        for z in -4..=4 {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(-3.5, 1., 0.5);
    let pillar = base + IVec3::new(2, 0, 0);
    for y in 1..=8 {
        world.set_block(pillar + IVec3::Y * y, block::STONE, 0);
    }
    let sand = Some(ItemStack {
        id: block::SAND.into(),
        count: 64,
        damage: 0,
    });
    let count = |w: &LocalWorld, wanted: fn(&Kind) -> bool| {
        w.entities.values().filter(|e| wanted(&e.kind)).count()
    };
    let items = |w: &LocalWorld| {
        count(
            w,
            |k| matches!(k, Kind::Item { stack, .. } if stack.id == u16::from(block::SAND)),
        )
    };
    // The world's own gravel and sand fall elsewhere: only what is over the floor counts.
    let centre = base.as_dvec3();
    let falling = move |w: &LocalWorld| {
        w.entities
            .values()
            .filter(|e| matches!(e.kind, Kind::Falling { .. }) && e.position.distance(centre) < 16.)
            .count()
    };
    // The west face of the pillar's top: the block beside it has seven of air under it.
    let top = pillar + IVec3::Y * 8;
    let spot = top - IVec3::X;
    let hit = |w: &LocalWorld| BlockHit {
        pos: top,
        face: 4,
        state: w.terrain.block_state(top),
        bounds: Default::default(),
        distance: 0.,
    };
    let mut inventory = Inventory::default();
    let mut placed = 0;
    // A new world has a tick waiting for every block of gravel it generated, which must not
    // keep the sand waiting: nearly all of them have nothing to do.
    assert!(world.ticks.waiting() > 50_000, "{}", world.ticks.waiting());
    let mut fell_after = None;
    for tick in 0..120 {
        // Every fourth tick, as release 1.6.4's Creative mode repeats a held use.
        if tick % 4 == 0 && tick < 80 {
            inventory.slots[36] = sand;
            let before = world.terrain.block(spot);
            world.place(hit(&world), &mut inventory);
            if before == block::AIR && world.terrain.block(spot) == block::SAND {
                placed += 1;
            }
        }
        if placed == 1 && fell_after.is_none() && falling(&world) > 0 {
            fell_after = Some(tick);
        }
        world.update_entities();
        world.blocks(|b| b.run_ticks());
        world.time += 1;
        assert_eq!(items(&world), 0, "sand dropped as an item at tick {tick}");
    }
    // BlockSand's tick is three ticks after it is placed; in a world a moment old the
    // gravel's are passed over first, a hundred thousand a tick, and it falls a few later.
    // (Counted among the thousand, they kept it hanging for over a hundred.)
    assert!(
        fell_after.is_some_and(|tick| (3..=10).contains(&tick)),
        "{fell_after:?}"
    );
    assert!(world.ticks.waiting() < 2000, "{}", world.ticks.waiting());
    assert_eq!(falling(&world), 0);
    // Every block that was placed is in the column under the spot, and the column is whole.
    let column = (1..=8)
        .take_while(|&y| world.terrain.block(base + IVec3::new(1, y, 0)) == block::SAND)
        .count();
    assert!(placed >= 4, "{placed} placed");
    assert_eq!(column, placed.min(8));
    // A mob standing in the way keeps a block out too.
    let seed = world.seed_entity();
    let pig = new_mob(
        Species::Pig,
        base.as_dvec3() + DVec3::new(-1.5, 1., 2.5),
        seed,
        &mut world,
    );
    world.add_entity(pig).expect("loaded");
    let under_pig = base + IVec3::new(-2, 0, 2);
    let on_floor = BlockHit {
        pos: under_pig,
        face: 1,
        state: world.terrain.block_state(under_pig),
        bounds: Default::default(),
        distance: 0.,
    };
    inventory.slots[36] = sand;
    world.place(on_floor, &mut inventory);
    assert_eq!(world.terrain.block(under_pig + IVec3::Y), block::AIR);
    assert_eq!(inventory.slots[36], sand, "nothing placed, nothing used");
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn chunks_wait_for_a_light_backlog() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-light-stall-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Light stall", "173", 2, &cancel)?;
    // Boxes two apart never merge, and block light deep in the bedrock changes nothing.
    let (cx, cz) = current_chunk(world.player.feet);
    let base = IVec3::new(cx * 16, 0, cz * 16);
    for n in 0..=LIGHT_STALL as i32 {
        let p = base + IVec3::new(n % 8 * 2, 0, n / 8 % 8 * 2);
        light_queue::schedule(&mut world, light_queue::Kind::Block, p, p);
    }
    assert!(world.lights.len() > LIGHT_STALL);
    world.player.feet.x += 64. * 16.;
    let stalled = Instant::now();
    while stalled.elapsed() < Duration::from_millis(300) {
        world.stream(Duration::from_millis(8))?;
        std::thread::yield_now();
    }
    assert!(
        world.terrain.chunks.is_empty(),
        "installed past the backlog"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while world.terrain.chunks.is_empty() {
        assert!(Instant::now() < deadline, "never caught up");
        world.light(Duration::from_millis(3));
        world.stream(Duration::from_millis(8))?;
        std::thread::yield_now();
    }
    assert!(world.lights.len() <= LIGHT_STALL);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A new world with a lit stone floor up in the sky, `radius` blocks out from the player
/// standing at its middle, and nothing else on it. `clock` seeds its randoms, so two worlds
/// opened with the same one go the same way. Returns the floor's middle block and the folder.
pub(crate) fn sky_floor(
    tag: &str,
    radius: i32,
    clock: i64,
) -> Result<(LocalWorld, IVec3, std::path::PathBuf)> {
    let dir = std::env::temp_dir().join(format!("oxide-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open_seeded(&dir, "Test", "173", 2, &cancel, clock)?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 100, at.z);
    for x in -radius..=radius {
        for z in -radius..=radius {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
    }
    light_queue::drain(&mut world);
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.health = 20;
    world.weather = Weather::default();
    world.entities.clear();
    world.gone.clear();
    Ok((world, base, dir))
}

/// `count` of `species` kept standing around the player, 4 to 14 blocks off: those that died
/// are made up for, each where `spots` next says.
fn keep_crowd(
    world: &mut LocalWorld,
    species: crate::world_mobs::Species,
    count: usize,
    spots: &mut JavaRandom,
) {
    let alive = world
        .entities
        .values()
        .filter(|e| e.living().is_some_and(|l| l.species == species))
        .count();
    for _ in alive..count {
        let (angle, far) = (
            spots.double() * std::f64::consts::TAU,
            4. + spots.double() * 10.,
        );
        let feet = world.player.feet + DVec3::new(angle.cos() * far, 0., angle.sin() * far);
        let seed = world.seed_entity();
        let mob = crate::world_mobs::new_mob(species, feet, seed, world);
        world.add_entity(mob);
    }
}

#[test]
fn stuck_arrows_wait_where_they_are() -> Result<()> {
    let (mut world, base, dir) = sky_floor("stuck-arrow", 6, 173)?;
    // A second floor three blocks down, for the arrow to fall to.
    let spot = base + IVec3::new(2, 0, 2);
    world.set_block(spot - IVec3::Y * 3, block::STONE, 0);
    let seed = world.seed_entity();
    let mut arrow = Entity::loose_arrow(spot.as_dvec3() + DVec3::new(0.5, 3., 0.5), seed);
    arrow.motion.velocity = DVec3::new(0., -1., 0.);
    let id = world.add_entity(arrow).expect("loaded");
    let stuck = |w: &LocalWorld| match &w.entities[&id].kind {
        Kind::Arrow(a) => (a.in_ground, a.ground_ticks, a.shake),
        _ => unreachable!("an arrow"),
    };
    for _ in 0..20 {
        world.tick()?;
    }
    let (in_ground, waited, shake) = stuck(&world);
    assert!(in_ground && waited > 0 && shake == 0);
    // Stuck, each tick it has waited one more, where it is, still in the world's list.
    let at = world.entities[&id].position;
    assert_eq!(at.floor().as_ivec3(), spot + IVec3::Y);
    world.tick()?;
    assert_eq!(stuck(&world), (true, waited + 1, 0));
    let arrow = &world.entities[&id];
    assert_eq!((arrow.position, arrow.previous), (at, at));
    // Its block gone, it comes loose, falls, and sticks in the floor below.
    world.set_block(spot, block::AIR, 0);
    world.tick()?;
    assert_eq!(stuck(&world), (false, 0, 0));
    for _ in 0..40 {
        world.tick()?;
    }
    assert!(stuck(&world).0);
    let lower = world.entities[&id].position.floor().as_ivec3();
    assert_eq!(lower, spot - IVec3::Y * 2);
    // Water over it puts it out and pushes at it, though it stays put.
    world.entities.get_mut(&id).expect("the arrow").fire = 40;
    world.set_block(lower, block::WATER_STILL, 0);
    world.tick()?;
    let arrow = &world.entities[&id];
    assert_eq!(arrow.fire, 0);
    assert!(matches!(&arrow.kind, Kind::Arrow(a) if a.in_water && a.in_ground));
    assert_eq!(arrow.position.floor().as_ivec3(), lower);
    // After 1200 ticks in the ground it is gone.
    if let Kind::Arrow(a) = &mut world.entities.get_mut(&id).expect("the arrow").kind {
        a.ground_ticks = 1198;
    }
    world.tick()?;
    assert!(world.entities.contains_key(&id));
    assert!(!world.gone.contains(&(id, None)));
    world.tick()?;
    assert!(!world.entities.contains_key(&id));
    assert!(world.gone.contains(&(id, None)));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn entities_wait_for_the_chunks_around_them() -> Result<()> {
    let (mut world, base, dir) = sky_floor("unloaded", 2, 173)?;
    // An item falling from high above the floor moves every tick.
    let stack = ItemStack {
        id: 4,
        count: 1,
        damage: 0,
    };
    let start = base.as_dvec3() + DVec3::new(0.5, 25., 0.5);
    let id = world
        .new_item(start, stack, Some(DVec3::ZERO), 10)
        .expect("loaded");
    let height = |w: &LocalWorld| w.entities[&id].position.y;
    world.tick()?;
    world.tick()?;
    let falling = height(&world);
    assert!(falling < start.y);
    // With a chunk within 32 blocks of it gone it waits (World.updateEntityWithOptionalForce),
    // though the pass before found them all loaded.
    let (cx, cz) = chunk_of(base);
    let key = (cx + 2, cz);
    let chunk = world.terrain.chunks.remove(&key).expect("loaded");
    for _ in 0..3 {
        world.tick()?;
    }
    assert_eq!(height(&world), falling);
    assert_eq!(world.entities[&id].previous.y, falling);
    // The chunk back, it falls on.
    world.terrain.chunks.insert(key, chunk);
    world.tick()?;
    assert!(height(&world) < falling);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A crowd fighting on a floor in the sun for `ticks`: skeletons and zombies that burn, shoot
/// and jostle around the player, with boats, falling sand, lit TNT and dropped items among
/// them. Returns every entity as the last tick left it, and what the player was pushed by.
fn crowd_fight(tag: &str, ticks: usize, scan_everything: bool) -> Result<(Vec<String>, DVec3)> {
    use crate::world_mobs::Species;
    let (mut world, base, dir) = sky_floor(tag, 18, 0x0B7E_1A73)?;
    world.cheats.damage = false;
    if scan_everything {
        world.entities.search_everything();
    }
    let floor = base.as_dvec3() + DVec3::Y;
    let mut spots = JavaRandom::new(42);
    for i in 0..12 {
        let offset = DVec3::new(
            f64::from(i % 4) * 1.3 - 6.,
            0.2,
            f64::from(i / 4) * 1.3 + 5.,
        );
        let seed = world.seed_entity();
        world.add_entity(Entity::boat(floor + offset, seed));
        let stack = ItemStack {
            id: if i % 2 == 0 { 4 } else { 262 },
            count: 3,
            damage: 0,
        };
        world.new_item(floor + offset + DVec3::new(9., 0.5, -9.), stack, None, 10);
        let seed = world.seed_entity();
        let above = floor + DVec3::new(f64::from(i) - 6., 12. + f64::from(i), -6.5);
        world.add_entity(Entity::falling(above, block::SAND, seed));
    }
    let tnt = world.primed(base + IVec3::new(-9, 1, 9));
    world.add_entity(tnt);
    let mut push = DVec3::ZERO;
    for _ in 0..ticks {
        world.time = 6000;
        keep_crowd(&mut world, Species::Skeleton, 45, &mut spots);
        keep_crowd(&mut world, Species::Zombie, 30, &mut spots);
        world.tick()?;
        push += std::mem::take(&mut world.push);
        world.player.health = 20;
    }
    let state = world
        .entities
        .iter()
        .map(|(id, e)| {
            let living = e.living().map(|l| (l.species, l.health, l.hurt_time));
            let arrow = match &e.kind {
                Kind::Arrow(a) => Some((a.in_ground, a.ground_ticks, a.air_ticks)),
                _ => None,
            };
            let item = match e.kind {
                Kind::Item { stack, age, .. } => Some((stack.id, stack.count, age)),
                _ => None,
            };
            format!(
                "{id} {:?} {:?} {} {} {} {} {living:?} {arrow:?} {item:?}",
                e.position.to_array().map(f64::to_bits),
                e.motion.velocity.to_array().map(f64::to_bits),
                e.yaw.to_bits(),
                e.pitch.to_bits(),
                e.fire,
                e.dead,
            )
        })
        .collect();
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok((state, push))
}

#[test]
fn index_finds_what_a_scan_of_every_entity_would() -> Result<()> {
    // The same fight twice: once asking the index what is near, once taking every entity as
    // the scans before it did. Every search in the first is also checked against a scan as it
    // is made (`EntityMap`).
    let indexed = crowd_fight("crowd-indexed", 260, false)?;
    let scanned = crowd_fight("crowd-scanned", 260, true)?;
    let count = |what: &str| indexed.0.iter().filter(|e| e.contains(what)).count();
    // It was a fight: mobs burning and hurt, arrows flying and stuck, drops lying about.
    assert!(count("Skeleton") >= 40 && count("Zombie") >= 25);
    assert!(count("Some((true, ") > 50, "arrows in the ground");
    assert!(count("Some((false, ") > 0, "arrows in the air");
    assert!(count("Some((262, ") + count("Some((352, ") + count("Some((288, ") > 10);
    assert!(indexed.1 != DVec3::ZERO, "the crowd pushed the player");
    assert_eq!(
        indexed.1.to_array().map(f64::to_bits),
        scanned.1.to_array().map(f64::to_bits)
    );
    assert_eq!(indexed.0.len(), scanned.0.len());
    for (a, b) in indexed.0.iter().zip(&scanned.0) {
        assert_eq!(a, b);
    }
    Ok(())
}

#[test]
fn index_keeps_an_entity_wider_than_its_cells() -> Result<()> {
    use crate::world_mobs::{Species, new_mob};
    let (mut world, base, dir) = sky_floor("wide-slime", 8, 173)?;
    world.time = 18000;
    let floor = base.as_dvec3() + DVec3::Y;
    let seed = world.seed_entity();
    let zombie = new_mob(
        Species::Zombie,
        floor + DVec3::new(7., 0., 0.),
        seed,
        &mut world,
    );
    let zombie = world.add_entity(zombie).expect("loaded");
    let seed = world.seed_entity();
    let slime = new_mob(
        Species::Slime,
        floor + DVec3::new(0., 0., 3.),
        seed,
        &mut world,
    );
    let slime = world.add_entity(slime).expect("loaded");
    let mut found = Vec::new();
    let near = world.entities[&zombie].bounds();
    world.entities.solid_near(near, &mut found);
    assert_eq!(found, [zombie], "the slime is cells away");
    // Grown where it is to 72 blocks across (EntitySlime.setSlimeSize), far past the cells it
    // was filed under and too wide to be filed under cells at all: the zombie is inside it.
    let l = world
        .entities
        .get_mut(&slime)
        .expect("the slime")
        .living_mut();
    (l.flags, l.health) = (120, 120 * 120);
    assert!(
        world.entities[&slime]
            .bounds()
            .intersects(world.entities[&zombie].bounds())
    );
    world.entities.solid_near(near, &mut found);
    assert_eq!(found, [zombie, slime]);
    // Their ticks ask the index what they touch, each search checked against a scan.
    for _ in 0..5 {
        world.tick()?;
    }
    // Small again, it is filed under cells once more.
    let l = world
        .entities
        .get_mut(&slime)
        .expect("the slime")
        .living_mut();
    l.flags = 1;
    world.tick()?;
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// What a crowd around the player costs, a skeleton crowd against a zombie one: the world's
/// tick once the arrows have piled up, then a frame's work on the client. Run it in release:
/// `cargo test --release -p oxide-client crowd_timings -- --ignored --nocapture`, with the
/// number of mobs in `CROWD` (400 without).
#[test]
#[ignore = "prints timings; run on purpose, in release"]
fn crowd_timings() -> Result<()> {
    use crate::world_mobs::Species;
    let count = std::env::var("CROWD")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);
    // The best of several runs of 20, in milliseconds each.
    let time = |f: &mut dyn FnMut()| {
        (0..6)
            .map(|_| {
                let started = Instant::now();
                for _ in 0..20 {
                    f();
                }
                started.elapsed().as_secs_f64() * 1000. / 20.
            })
            .fold(f64::MAX, f64::min)
    };
    for species in [Species::Skeleton, Species::Zombie] {
        let (mut world, _, dir) = sky_floor("crowd-timings", 24, 0x0B7E_1A73)?;
        world.cheats.damage = false;
        let mut spots = JavaRandom::new(42);
        // Arrows last 1200 ticks in the ground: by 1400 as many go as come.
        let (mut total, mut slowest) = (0., 0_f64);
        for tick in 0..1400 {
            world.time = 6000;
            keep_crowd(&mut world, species, count, &mut spots);
            let started = Instant::now();
            world.tick()?;
            let took = started.elapsed().as_secs_f64() * 1000.;
            if tick >= 1200 {
                total += took;
                slowest = slowest.max(took);
            }
            world.gone.clear();
            world.sounds.clear();
            world.particles.clear();
            world.player.health = 20;
        }
        let of = |wanted: &dyn Fn(&Entity) -> bool| {
            world.entities.values().filter(|e| wanted(e)).count()
        };
        println!(
            "{count} of {species:?}: {} mobs, {} arrows, {} items",
            of(&|e| e.living().is_some()),
            of(&|e| matches!(e.kind, Kind::Arrow(_))),
            of(&|e| matches!(e.kind, Kind::Item { .. })),
        );
        println!("  tick {:.2} ms, slowest {slowest:.2} ms", total / 200.);
        // The client's frame: the store's bookkeeping, the entities' mesh as the frame builds
        // and hands it back, and their shadows, seen from where the whole crowd is in view.
        let feet = world.player.feet;
        let mut session = Session::singleplayer(world);
        session.terrain.lighting.fancy = true;
        session.poll()?;
        let now = Instant::now();
        let advance = time(&mut || session.entities.advance(now, &session.terrain));
        let mut camera = crate::camera::Camera::new(&session.terrain);
        camera.set_remote(crate::protocol::Pose {
            feet: feet + DVec3::new(0., 6., 22.),
            yaw: 180.,
            pitch: 15.,
        });
        let (mut vertices, mut visible) = (0, 0);
        let mesh = time(&mut || {
            let (mesh, seen) = crate::entity_mesh::build_visible_world(
                &session.entities,
                now,
                0.,
                Some(&session.terrain),
                &camera,
                (1280, 720),
                1.,
                None,
            );
            (vertices, visible) = (mesh.vertices.len(), seen);
            crate::entity_mesh::recycle(mesh);
        });
        let origin = camera.precise_position();
        let shadows = time(&mut || {
            crate::entity_shadows::build(&session.entities, &session.terrain, now, origin, feet);
        });
        println!(
            "  frame: advance {advance:.2} ms, mesh {mesh:.2} ms ({visible} entities, {vertices} vertices), shadows {shadows:.2} ms"
        );
        drop(session);
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

#[test]
fn writes_that_do_not_show_are_saved_and_not_meshed() -> Result<()> {
    let (mut world, base, dir) = sky_floor("unseen", 4, 1)?;
    // Lava in a stone basin, so it has nowhere to run, and a leaf on a log beside it.
    let lava = base + IVec3::Y;
    for side in block_update::SIDES {
        world.set_block(lava + side, block::STONE, 0);
    }
    world.set_block(lava, block::LAVA_MOVING, 0);
    let log = base + IVec3::new(-3, 1, 0);
    let leaf = log + IVec3::Y;
    world.set_block(log, block::LOG, 0);
    world.set_block(leaf, block::LEAVES, 9);
    let (key, leaf_key) = (chunk_of(lava), chunk_of(leaf));
    let settle = |world: &mut LocalWorld| {
        light_queue::drain(world);
        world.modified.clear();
        std::mem::take(&mut world.edited)
    };
    assert!(settle(&mut world).contains(&key));

    // BlockFlowing.updateTick: a source at rest becomes the still block.
    world.blocks(|b| b.flow(lava, block::LAVA_MOVING, true));
    assert_eq!(world.terrain.block_state(lava), (block::LAVA_STILL, 0));
    assert!(world.modified.contains(&key), "the chunk is saved with it");
    let edited = settle(&mut world);
    assert!(edited.is_empty(), "no section is meshed again");

    // BlockLeaves.updateTick clears the flag that asked for a decay check.
    world.blocks(|b| b.set_meta(leaf, 1));
    assert_eq!(world.terrain.block_state(leaf), (block::LEAVES, 1));
    assert!(world.modified.contains(&leaf_key));
    assert!(settle(&mut world).is_empty());

    // What does show is meshed as before: another kind of leaf, and the lava's level.
    world.blocks(|b| b.set_meta(leaf, 2));
    let sections = settle(&mut world).sections(&leaf_key);
    assert_ne!(sections, 0);
    assert_ne!(sections, crate::terrain::ALL_SECTIONS);
    world.blocks(|b| b.set_meta(lava, 2));
    assert_ne!(settle(&mut world).sections(&key), 0);
    world.blocks(|b| b.set_with_meta(lava, block::LAVA_MOVING, 0));
    assert_ne!(settle(&mut world).sections(&key), 0);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn work_waits_for_another_frame_only_while_there_are_many() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-frames-{}-{}", std::process::id(), clock()));
    let mut world =
        LocalWorld::open_seeded(&dir, "Frames", "173", 0, &AtomicBool::new(false), 173)?;
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    // The first has none before it to go by.
    assert!(!world.frames_are_many(at(0)));
    assert!(world.frames_are_many(at(1)) && world.frames_are_many(at(4)));
    // At 60 a second every frame does its share of everything.
    assert!(!world.frames_are_many(at(21)) && !world.frames_are_many(at(38)));
    // With no time left at all a batch of light is still done.
    light_queue::drain(&mut world);
    let (x, z) = world.centre;
    world.chunk_limit = 20;
    world.load((x + 15, z))?;
    assert!(world.lights.len() > 0, "a chunk brings light with it");
    let waiting = world.lights.len();
    for _ in 0..waiting + 10_000 {
        if world.lights.len() == 0 {
            break;
        }
        world.light(Duration::ZERO);
    }
    assert_eq!(world.lights.len(), 0);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn the_benchmark_scene_of_lamps_is_built() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-lamps-{}-{}", std::process::id(), clock()));
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open_seeded(
        &dir,
        crate::benchmark::WORLD_NAME,
        crate::benchmark::WORLD_SEED,
        crate::benchmark::DIFFICULTY,
        &cancel,
        crate::benchmark::RANDOM_SEED,
    )?;
    while world.building().is_some() {
        world.build_some(Duration::from_millis(50))?;
    }
    let centre = world.player.feet.floor().as_ivec3();
    // As the game holds it: the session has the world's terrain between ticks.
    let mut session = crate::network::Session::singleplayer(world);
    session.build_benchmark_lights();
    let reach = crate::benchmark::lights::REACH;
    let mut lamps = 0;
    for x in -reach..=reach {
        for z in -reach..=reach {
            for y in 1..127 {
                let id = session
                    .terrain
                    .block(IVec3::new(centre.x + x, y, centre.z + z));
                lamps += usize::from(matches!(
                    id,
                    block::TORCH
                        | block::GLOWSTONE
                        | block::PUMPKIN_LIT
                        | block::REDSTONE_TORCH_LIT
                ));
            }
        }
    }
    assert!(lamps > 300, "{lamps} lamps about {centre}");
    // And the land about them is to be drawn again.
    assert!(!session.dirty.is_empty());
    drop(session);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A dimension, blocks and items a mod added, in a world: the journey there and the land
/// built about where the player comes out, its chunks kept in a folder of its own, the
/// rules of the mod's blocks, what the mods are told and what they may ask, falling out of
/// the bottom, and a world left there that opens there again only while the mod runs.
#[test]
fn a_mods_dimension_is_travelled_to_lived_in_and_fallen_out_of() -> Result<()> {
    use crate::{
        content::{
            BlockKind, Content, Installing, ItemKind, Shape, Tool, ToolKind, WorldEvent, WorldOrder,
        },
        dimension::{Dimension, Feature, Land, Tree},
    };
    const STONE: u8 = 220;
    const TURF: u8 = 221;
    const SOIL: u8 = 222;
    const FLOWER: u8 = 223;
    const TORCH: u8 = 224;
    const SAPLING: u8 = 225;
    const LOG: u8 = 226;
    const LEAVES: u8 = 227;
    const PICK: u16 = 5000;
    const WAND: u16 = 5001;
    let mut content = Content::default();
    content.blocks.insert(
        STONE,
        BlockKind {
            tool: Some((Tool::Pickaxe, 0)),
            needs_tool: true,
            placed: 1,
            ..BlockKind::default()
        },
    );
    for id in [TURF, SOIL, LOG] {
        content.blocks.insert(id, BlockKind::default());
    }
    content.blocks.insert(
        LEAVES,
        BlockKind {
            shape: Shape::Cutout,
            opacity: 1,
            ..BlockKind::default()
        },
    );
    content.blocks.insert(
        FLOWER,
        BlockKind {
            shape: Shape::Cross,
            solid: false,
            opacity: 0,
            hardness: 0.,
            stands_on: vec![TURF, SOIL],
            ..BlockKind::default()
        },
    );
    content.blocks.insert(
        SAPLING,
        BlockKind {
            shape: Shape::Cross,
            solid: false,
            opacity: 0,
            hardness: 0.,
            stands_on: vec![TURF, SOIL],
            ticks: true,
            usable: u16::MAX,
            ..BlockKind::default()
        },
    );
    content.blocks.insert(
        TORCH,
        BlockKind {
            shape: Shape::Torch,
            solid: false,
            opacity: 0,
            hardness: 0.,
            emission: 14,
            ..BlockKind::default()
        },
    );
    content.items.insert(
        PICK,
        ItemKind {
            max_stack: 1,
            max_damage: 59,
            tool: Some(ToolKind {
                tool: Tool::Pickaxe,
                speed: 2.,
                level: 0,
            }),
            ..ItemKind::default()
        },
    );
    content.items.insert(
        WAND,
        ItemKind {
            usable: true,
            ..ItemKind::default()
        },
    );
    content.claims.push((326, Some(block::GLOWSTONE)));
    content.dimensions.insert(
        7,
        Dimension {
            name: "the Sky".into(),
            land: Land {
                stone: STONE,
                top: TURF,
                filler: SOIL,
            },
            features: vec![Feature::Plants {
                block: FLOWER,
                count: 2,
                chance: 1,
            }],
            time: Some(6000),
            weather: false,
            below: Some((0, 127.)),
            ..Dimension::default()
        },
    );
    let _installed = Installing::new(content);

    let dir = std::env::temp_dir().join(format!("oxide-mod-dimension-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let mut inventory = Inventory::default();
    let home = world.player.feet;
    let build = |world: &mut LocalWorld| -> Result<Vec<&'static str>> {
        let mut screens = Vec::new();
        while let Some((title, _)) = world.building() {
            if screens.last() != Some(&title) {
                screens.push(title);
            }
            world.stream(Duration::from_millis(8))?;
            world.build_some(Duration::from_millis(50))?;
        }
        Ok(screens)
    };
    let travel = |to| WorldOrder::Travel {
        to,
        x: None,
        y: None,
        z: None,
    };

    // A dimension no mod added is nowhere to go; the one that was added is.
    world.order(travel(9), &mut inventory);
    world.tick()?;
    assert_eq!(world.player.dimension, 0);
    assert!(world.building().is_none());
    world.order(travel(7), &mut inventory);
    world.tick()?;
    assert_eq!(world.player.dimension, 7);
    assert_eq!(world.terrain.lighting.dimension, 7);
    assert_eq!(build(&mut world)?, ["Entering the Sky"]);
    // The player stands on the land, near where they left, and the mods are told.
    let feet = world.player.feet;
    assert_eq!(world.moved.take(), Some(feet));
    assert!((feet.x - home.x).abs() <= 121. && (feet.z - home.z).abs() <= 121.);
    let under = feet.floor().as_ivec3() - IVec3::Y;
    assert!(
        [TURF, SOIL, STONE].contains(&world.terrain.block(under)),
        "standing on {}",
        world.terrain.block(under)
    );
    assert!(!world.colliding(feet));
    let arrived = std::mem::take(&mut world.mod_events);
    assert!(
        arrived.contains(&WorldEvent::Arrived {
            dimension: 7,
            at: feet.to_array()
        }),
        "{arrived:?}"
    );
    // It is always noon there, it never rains, and none of Beta's creatures come.
    world.time = 18_000;
    world.weather.raining = true;
    for _ in 0..40 {
        world.player.feet = feet;
        world.tick()?;
    }
    assert_eq!(world.sky_time(), 6000);
    assert!(!world.has_weather());
    assert_eq!(world.sky_subtracted, 0);
    assert!(
        !world
            .entities
            .values()
            .any(|e| matches!(e.kind, Kind::Mob(_)))
    );
    assert!(dir.join("DIM7").is_dir());

    // The rules of the mod's blocks. A clear patch of turf to work on:
    let base = under + IVec3::new(0, 0, 0);
    for x in -2..=2 {
        for z in -2..=2 {
            world.set_block(base + IVec3::new(x, 0, z), TURF, 0);
            for y in 1..=6 {
                world.set_block(base + IVec3::new(x, y, z), block::AIR, 0);
            }
        }
    }
    world.entities.clear();
    world.mod_events.clear();
    let hit = |world: &LocalWorld, pos: IVec3, face: u8| BlockHit {
        pos,
        face,
        state: world.terrain.block_state(pos),
        bounds: Default::default(),
        distance: 0.,
    };
    let hold = |inventory: &mut Inventory, id: u16, count: u8| {
        inventory.selected = 0;
        inventory.slots[36] = Some(ItemStack {
            id,
            count,
            damage: 0,
        });
    };
    // A flower stands on turf, and comes away when the turf does.
    let beside = base + IVec3::new(2, 0, 0);
    hold(&mut inventory, FLOWER.into(), 2);
    world.place(hit(&world, beside, 1), &mut inventory);
    assert_eq!(world.terrain.block(beside + IVec3::Y), FLOWER);
    world.set_block(beside, block::AIR, 0);
    assert_eq!(world.terrain.block(beside + IVec3::Y), block::AIR);
    // It is not put on stone, which it cannot stand on.
    world.set_block(beside, STONE, 0);
    world.place(hit(&world, beside, 1), &mut inventory);
    assert_eq!(world.terrain.block(beside + IVec3::Y), block::AIR);
    // A torch leans from the wall it is put on, lights the place, and falls with the wall.
    world.set_block(beside + IVec3::Y, STONE, 0);
    hold(&mut inventory, TORCH.into(), 1);
    world.place(hit(&world, beside + IVec3::Y, 4), &mut inventory);
    let torch = beside + IVec3::new(-1, 1, 0);
    assert_eq!(world.terrain.block_state(torch), (TORCH, 2));
    light_queue::drain(&mut world);
    assert_eq!(
        world.terrain.chunks[&chunk_of(torch)].get_block_light(torch),
        14
    );
    world.set_block(beside + IVec3::Y, block::AIR, 0);
    assert_eq!(world.terrain.block(torch), block::AIR);
    // The stone a player puts down is marked; bare hands leave nothing of it, a pickaxe of
    // the mod's leaves the stone and wears, and the mods are told of both.
    for (tool, left) in [(0, 0), (PICK, 1)] {
        world.set_block(beside + IVec3::Y, block::AIR, 0);
        hold(&mut inventory, STONE.into(), 1);
        world.place(hit(&world, beside, 1), &mut inventory);
        assert_eq!(world.terrain.block_state(beside + IVec3::Y), (STONE, 1));
        inventory.slots[36] = (tool != 0).then_some(ItemStack {
            id: tool,
            count: 1,
            damage: 0,
        });
        world.entities.clear();
        world.mod_events.clear();
        assert_eq!(
            world.remove(beside + IVec3::Y, &mut inventory),
            Some((STONE, 1))
        );
        let items: Vec<ItemStack> = world
            .entities
            .values()
            .filter_map(|e| match e.kind {
                Kind::Item { stack, .. } => Some(stack),
                _ => None,
            })
            .collect();
        assert_eq!(items.len(), left, "with tool {tool}: {items:?}");
        assert_eq!(
            world.mod_events,
            [WorldEvent::Broken {
                at: (beside + IVec3::Y).to_array(),
                block: (STONE, 1),
                tool,
            }]
        );
        if tool != 0 {
            assert_eq!(items[0].id, u16::from(STONE));
            assert_eq!(inventory.slots[36].map(|s| s.damage), Some(1));
        }
    }
    // A block that is used and an item that is: the mods are told, and nothing else happens.
    world.set_block(base + IVec3::new(-2, 1, 0), SAPLING, 0);
    world.mod_events.clear();
    hold(&mut inventory, block::STONE.into(), 5);
    world.place(hit(&world, base + IVec3::new(-2, 1, 0), 1), &mut inventory);
    hold(&mut inventory, WAND, 1);
    world.place(hit(&world, base, 1), &mut inventory);
    world.use_item(&mut inventory);
    // Beta's own item on the block a mod claimed it for, and on any other.
    world.set_block(base + IVec3::new(-2, 0, 2), block::GLOWSTONE, 0);
    hold(&mut inventory, 326, 1);
    world.place(hit(&world, base + IVec3::new(-2, 0, 2), 1), &mut inventory);
    assert_eq!(
        inventory.slots[36].map(|s| s.id),
        Some(326),
        "the water stays in the bucket"
    );
    let told: Vec<&'static str> = world
        .mod_events
        .iter()
        .map(|event| match event {
            WorldEvent::Used { .. } => "used",
            WorldEvent::ItemUsed { on: Some(_), .. } => "item on a block",
            WorldEvent::ItemUsed { on: None, .. } => "item",
            _ => "other",
        })
        .collect();
    assert_eq!(told, ["used", "item on a block", "item", "item on a block"]);
    assert_eq!(world.terrain.block(base + IVec3::new(-2, 2, 0)), block::AIR);
    assert_eq!(world.terrain.block(base + IVec3::Y), block::AIR);

    // What a mod may ask of the world: blocks, a tree in a sapling's place, a drop, a gift.
    world.order(
        WorldOrder::Fill {
            from: (base + IVec3::new(-1, 1, -2)).to_array(),
            to: (base + IVec3::new(1, 1, -2)).to_array(),
            block: (STONE, 0),
        },
        &mut inventory,
    );
    assert!((-1..=1).all(|x| world.terrain.block(base + IVec3::new(x, 1, -2)) == STONE));
    let tree = Tree {
        log: (LOG, 0),
        leaves: (LEAVES, 0),
        tall: false,
    };
    let soil = Land {
        stone: SOIL,
        top: TURF,
        filler: SOIL,
    };
    let sapling = base + IVec3::new(-2, 1, 0);
    // No room under a roof: the sapling stays.
    world.set_block(sapling + IVec3::Y * 3, STONE, 0);
    world.order(
        WorldOrder::Grow {
            at: sapling.to_array(),
            tree,
            soil,
        },
        &mut inventory,
    );
    assert_eq!(world.terrain.block(sapling), SAPLING);
    world.set_block(sapling + IVec3::Y * 3, block::AIR, 0);
    for y in 1..12 {
        for x in -4..=0 {
            for z in -2..=2 {
                let at = base + IVec3::new(x, y, z);
                if at != sapling {
                    world.set_block(at, block::AIR, 0);
                }
            }
        }
    }
    world.order(
        WorldOrder::Grow {
            at: sapling.to_array(),
            tree,
            soil,
        },
        &mut inventory,
    );
    assert_eq!(world.terrain.block(sapling), LOG);
    assert_eq!(world.terrain.block(sapling - IVec3::Y), SOIL);
    assert!((3..8).any(|y| world.terrain.block(sapling + IVec3::new(1, y, 0)) == LEAVES));
    inventory.slots = [None; 45];
    world.order(
        WorldOrder::Give(ItemStack {
            id: WAND,
            count: 3,
            damage: 0,
        }),
        &mut inventory,
    );
    assert_eq!(
        inventory.slots[36].map(|s| (s.id, s.count)),
        Some((WAND, 3))
    );
    world.order(
        WorldOrder::SetSlot {
            slot: 37,
            stack: Some(ItemStack {
                id: PICK,
                count: 1,
                damage: 0,
            }),
        },
        &mut inventory,
    );
    assert_eq!(inventory.slots[37].map(|s| s.id), Some(PICK));
    world.order(WorldOrder::Launch([0., 2., 0.]), &mut inventory);
    assert_eq!(world.knocked, Some(DVec3::new(0., 2., 0.)));
    assert!(world.softened);

    // Left there, the world opens there again, the land as it was left.
    world.player.feet = feet;
    world.save(true)?;
    drop(world);
    assert!(dir.join("DIM7").join("region").is_dir());
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    assert_eq!(world.player.dimension, 7);
    assert_eq!(world.terrain.block(sapling), LOG);
    assert_eq!(world.terrain.block(base + IVec3::new(1, 1, -2)), STONE);

    // Out of the bottom of it, the player falls out of the Overworld's sky.
    world.player.feet = DVec3::new(feet.x, -3., feet.z);
    world.tick()?;
    assert_eq!(world.player.dimension, 0);
    assert_eq!(build(&mut world)?, ["Leaving the Sky"]);
    assert_eq!(world.player.feet, DVec3::new(feet.x, 127., feet.z));
    assert_eq!(world.moved.take(), Some(world.player.feet));
    assert!(world.has_weather());
    // And a journey within the Overworld only sets them down elsewhere.
    world.order(
        WorldOrder::Travel {
            to: 0,
            x: Some(feet.x + 3.),
            y: Some(90.),
            z: None,
        },
        &mut inventory,
    );
    world.tick()?;
    assert!(world.building().is_none());
    assert_eq!(
        world.moved.take(),
        Some(DVec3::new(feet.x + 3., 90., feet.z))
    );

    // Dying in the mod's dimension, the player is back in the Overworld.
    world.order(travel(7), &mut inventory);
    world.tick()?;
    build(&mut world)?;
    assert_eq!(world.player.dimension, 7);
    world.player.health = 0;
    world.respawn()?;
    assert_eq!(world.player.dimension, 0);
    build(&mut world)?;
    assert_eq!(world.player.health, 20);
    world.save(true)?;
    drop(world);

    // Without the mod, a world left in its dimension does not open as something else.
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    world.order(travel(7), &mut inventory);
    world.tick()?;
    build(&mut world)?;
    world.save(true)?;
    drop(world);
    drop(_installed);
    let refused = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false));
    assert!(
        refused.is_err_and(|error| error.to_string().contains("dimension 7")),
        "a world in a dimension no mod adds must not open"
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn a_mods_data_is_kept_with_its_block_saved_and_told() -> Result<()> {
    use crate::content::{BlockKind, Content, Installing, ModTile, WorldEvent, WorldOrder};
    const PIPE: u8 = 210;
    let mut content = Content::default();
    content.blocks.insert(
        PIPE,
        BlockKind {
            name: "Pipe".into(),
            ..BlockKind::default()
        },
    );
    let _installed = Installing::new(content);
    let dir = std::env::temp_dir().join(format!("oxide-mod-tiles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    let mut inventory = Inventory::default();
    let at = world.player.feet.floor().as_ivec3() + IVec3::new(2, 3, 0);
    let data = serde_json::json!({ "items": [[4, 12, 0]], "speed": 0.25 });
    let set = |data: Option<serde_json::Value>| WorldOrder::SetTile {
        at: at.to_array(),
        owner: "buildcraft".into(),
        data,
    };

    // Only a mod's block keeps data.
    world.order(set(Some(data.clone())), &mut inventory);
    assert!(world.mod_tiles.is_empty());
    world.set_block(at, PIPE, 0);
    world.order(set(Some(data.clone())), &mut inventory);
    assert_eq!(
        world.mod_tiles.get(&tile_key(at)),
        Some(&ModTile {
            owner: "buildcraft".into(),
            data: Arc::new(data.clone()),
        })
    );
    // Another mod cannot change it.
    world.order(
        WorldOrder::SetTile {
            at: at.to_array(),
            owner: "other".into(),
            data: None,
        },
        &mut inventory,
    );
    assert_eq!(world.mod_tiles.len(), 1);
    // A change of metadata keeps it.
    world.set_block(at, PIPE, 3);
    assert_eq!(world.mod_tiles.len(), 1);

    // It is saved with the chunk and told again when the world is opened.
    world.save(true)?;
    drop(world);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    let told: Vec<_> = std::mem::take(&mut world.mod_events);
    assert!(
        told.contains(&WorldEvent::TileLoaded {
            at: at.to_array(),
            owner: "buildcraft".into(),
            block: (PIPE, 3),
            data: Arc::new(data.clone()),
        }),
        "{told:?}"
    );
    // Told again to a mod that starts now.
    world.order(
        WorldOrder::ReplayTiles {
            owner: "buildcraft".into(),
        },
        &mut inventory,
    );
    assert_eq!(world.mod_events.len(), 1);
    world.mod_events.clear();

    // The world tells its ticks only while a mod listens.
    world.tick()?;
    assert!(
        !world
            .mod_events
            .iter()
            .any(|e| matches!(e, WorldEvent::WorldTick { .. }))
    );
    world.mod_ticks = true;
    world.tick()?;
    assert!(
        world
            .mod_events
            .contains(&WorldEvent::WorldTick { time: world.time })
    );
    world.mod_events.clear();

    // Another block in its place takes the data away, and the mod is told what was there.
    world.set_block(at, block::STONE, 0);
    assert!(world.mod_tiles.is_empty());
    assert_eq!(
        world.mod_events,
        [WorldEvent::TileRemoved {
            at: at.to_array(),
            owner: "buildcraft".into(),
            block: (PIPE, 3),
            data: Arc::new(data),
        }]
    );
    world.save(true)?;
    drop(world);
    let world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    assert!(world.mod_tiles.is_empty());
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// What a mod does with the world lent to it (`mod_live`) is done at once: containers,
/// harvesting, loose items and a mod block's redstone power.
#[test]
fn a_lent_world_is_changed_at_once() -> Result<()> {
    use crate::content::{BlockKind, Content, Installing};
    use crate::modding::mod_live;
    const ENGINE: u8 = 211;
    let mut content = Content::default();
    content.blocks.insert(
        ENGINE,
        BlockKind {
            name: "Engine".into(),
            redstone: true,
            ..BlockKind::default()
        },
    );
    let _installed = Installing::new(content);
    let dir = std::env::temp_dir().join(format!("oxide-mod-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    let mut inventory = Inventory::default();
    let at = world.player.feet.floor().as_ivec3() + IVec3::new(3, 2, 0);
    let mut live = Live::new(&mut world, &mut inventory);
    let _lent = mod_live::lend(&mut live);
    let cobble = ItemStack {
        id: 4,
        count: 12,
        damage: 0,
    };
    mod_live::with(|w| -> Result<()> {
        // A chest takes a stack and gives it back.
        w.order(crate::content::WorldOrder::SetBlock {
            at: at.to_array(),
            block: (block::CHEST, 0),
        });
        assert_eq!(w.block(at), Some((block::CHEST, 0)));
        assert!(w.set_slot(at, 5, Some(cobble)));
        assert!(!w.set_slot(at, 27, Some(cobble)));
        let chest = w.container(at).expect("a chest");
        assert_eq!((chest.kind, chest.slots.len()), ("chest", 27));
        assert_eq!(chest.slots[5], Some(cobble));
        assert!(w.container(at + IVec3::Y).is_none());

        // Stone breaks into cobblestone, given back rather than dropped; bedrock does not.
        let stone = at + IVec3::new(0, 0, 2);
        w.order(crate::content::WorldOrder::SetBlock {
            at: stone.to_array(),
            block: (block::STONE, 0),
        });
        let drops = w.harvest(stone, false).expect("broken");
        assert_eq!(
            drops.iter().map(|d| (d.id, d.count)).collect::<Vec<_>>(),
            [(4, 1)]
        );
        assert_eq!(w.block(stone), Some((block::AIR, 0)));
        assert!(
            w.loose_items(stone.as_dvec3() - 2., stone.as_dvec3() + 3.)
                .is_empty()
        );
        w.order(crate::content::WorldOrder::SetBlock {
            at: stone.to_array(),
            block: (block::BEDROCK, 0),
        });
        assert!(w.harvest(stone, false).is_none());
        assert!(w.harvest(stone + IVec3::Y, false).is_none());

        // A dropped item is found and taken.
        let place = (at + IVec3::new(0, 1, -2)).as_dvec3() + 0.5;
        w.order(crate::content::WorldOrder::Drop {
            at: place.to_array(),
            stack: cobble,
            motion: None,
            delay: 10,
        });
        let found = w.loose_items(place - 1., place + 1.);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].stack, cobble);
        assert_eq!(w.take(found[0].id), Some(cobble));
        assert_eq!(w.take(found[0].id), None);
        assert!(w.loose_items(place - 1., place + 1.).is_empty());
        // Thrown at a speed, it keeps it and the delay it was given.
        w.order(crate::content::WorldOrder::Drop {
            at: place.to_array(),
            stack: cobble,
            motion: Some([0.25, 0.1, -0.125]),
            delay: 3,
        });
        let thrown = w.loose_items(place - 1., place + 1.);
        assert_eq!(thrown.len(), 1);
        assert_eq!(thrown[0].motion, [0.25, 0.1, -0.125]);
        assert_eq!(thrown[0].delay, 3);
        assert_eq!(w.take(thrown[0].id), Some(cobble));

        // A mod's redstone block powers the wire beside it, and stops.
        let engine = at + IVec3::new(2, 0, 0);
        let wire = engine + IVec3::X;
        let floor = wire - IVec3::Y;
        for (p, b) in [(floor, block::STONE), (engine - IVec3::Y, block::STONE)] {
            w.order(crate::content::WorldOrder::SetBlock {
                at: p.to_array(),
                block: (b, 0),
            });
        }
        w.order(crate::content::WorldOrder::SetBlock {
            at: engine.to_array(),
            block: (ENGINE, 0),
        });
        w.order(crate::content::WorldOrder::SetBlock {
            at: wire.to_array(),
            block: (block::REDSTONE, 0),
        });
        assert_eq!(w.block(wire), Some((block::REDSTONE, 0)));
        assert!(!w.set_power(at, true), "a chest gives no power");
        assert!(w.set_power(engine, true));
        assert_eq!(w.block(wire), Some((block::REDSTONE, 15)));
        assert_eq!(w.powered(wire + IVec3::Y), Some((false, false)));
        assert!(w.set_power(engine, false));
        assert_eq!(w.block(wire), Some((block::REDSTONE, 0)));
        Ok(())
    })
    .expect("lent")?;
    drop(_lent);
    assert!(!mod_live::lent());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// A look a mod gives its block where it stands is drawn, bumped into and pointed at, saved
/// with the block's tile, and goes when the block does.
#[test]
fn a_mods_look_where_a_block_stands_is_kept_with_it() -> Result<()> {
    use crate::chunk::PlaceLook;
    use crate::content::{BlockKind, Content, Installing, Shape, WorldOrder};
    use crate::mesh::{NO_FACE, ShapeBox};
    const PIPE: u8 = 212;
    let mut content = Content::default();
    content.blocks.insert(
        PIPE,
        BlockKind {
            name: "Pipe".into(),
            shape: Shape::Cutout,
            ..BlockKind::default()
        },
    );
    let _installed = Installing::new(content);
    let dir = std::env::temp_dir().join(format!("oxide-mod-looks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    let mut inventory = Inventory::default();
    let at = world.player.feet.floor().as_ivec3() + IVec3::new(2, 4, 0);
    let centre = ShapeBox {
        low: [0.25; 3],
        high: [0.75; 3],
        tiles: [Some(300), None, Some(NO_FACE), None, None, None],
    };
    let arm = ShapeBox {
        low: [0.75, 0.25, 0.25],
        high: [1., 0.75, 0.75],
        tiles: [None; 6],
    };
    let look = Arc::new(PlaceLook {
        boxes: vec![centre, arm],
        solid: true,
    });
    let set = |look: Option<Arc<PlaceLook>>, owner: &str| WorldOrder::SetLook {
        at: at.to_array(),
        owner: owner.into(),
        look,
    };
    // Only a mod's block has one.
    world.order(set(Some(look.clone()), "buildcraft"), &mut inventory);
    assert!(world.terrain.look(at).is_none());
    world.set_block(at, PIPE, 0);
    world.order(set(Some(look.clone()), "buildcraft"), &mut inventory);
    assert_eq!(world.terrain.look(at), Some(&look));
    // Its tile was made for it, with no data; another mod cannot change it.
    assert_eq!(world.mod_tiles[&tile_key(at)].owner, "buildcraft");
    world.order(set(None, "other"), &mut inventory);
    assert!(world.terrain.look(at).is_some());

    // What bumps into it, and what the player points at: the box the ray meets first.
    let boxes: Vec<_> = world.terrain.collision(at).collect();
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].min, at.as_dvec3() + 0.25);
    let from = at.as_dvec3() + DVec3::new(3., 0.5, 0.5);
    let hit = crate::targeting::trace(&world.terrain, from, from - DVec3::X * 4., false)
        .expect("the arm");
    assert_eq!((hit.pos, hit.bounds.max.x), (at, f64::from(at.x) + 1.));
    // Past the arm, through the gap beside the centre.
    let beside = at.as_dvec3() + DVec3::new(3., 0.1, 0.5);
    assert!(
        crate::targeting::trace(&world.terrain, beside, beside - DVec3::X * 3.5, false)
            .is_none_or(|hit| hit.pos != at)
    );
    // The mesh draws its boxes, the top of the centre left out: 5 + 6 faces.
    let key = (at.x.div_euclid(16), at.z.div_euclid(16));
    let mesh = crate::mesh::Mesh::build_chunk(&world.terrain, key);
    let drawn = mesh
        .vertices
        .iter()
        .filter(|v| {
            let place = DVec3::from_array(v.position.map(f64::from))
                + DVec3::from_array(v.position_low.map(f64::from));
            (place - at.as_dvec3()).cmpge(DVec3::ZERO).all()
                && (place - at.as_dvec3()).cmple(DVec3::ONE).all()
                && v.position == at.as_vec3().to_array()
        })
        .count();
    assert_eq!(drawn, 4 * 11);
    assert!(mesh.vertices.iter().any(|v| v.atlas_tile() == 300));

    // Saved with the tile, and there from the chunk's first mesh when it is opened again.
    world.save(true)?;
    drop(world);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &cancel)?;
    assert_eq!(world.terrain.look(at), Some(&look));
    // Another block in its place has no look; nor does the tile.
    world.set_block(at, block::STONE, 0);
    assert!(world.terrain.look(at).is_none());
    assert!(!world.mod_tiles.contains_key(&tile_key(at)));
    world.set_block(at, PIPE, 0);
    assert!(world.terrain.look(at).is_none());
    // Putting one down tells the mods, with the item and where the player looked.
    world.mod_events.clear();
    let base = at + IVec3::new(0, 3, 0);
    world.set_block(base, block::STONE, 0);
    (world.player.yaw, world.player.pitch) = (90., 30.);
    inventory.slots[36] = Some(ItemStack {
        id: u16::from(PIPE),
        count: 2,
        damage: 0,
    });
    let hit = BlockHit {
        pos: base,
        face: 1,
        state: world.terrain.block_state(base),
        bounds: Default::default(),
        distance: 0.,
    };
    world.place(hit, &mut inventory);
    assert_eq!(
        world.mod_events,
        [crate::content::WorldEvent::Placed {
            at: (base + IVec3::Y).to_array(),
            block: (PIPE, 0),
            face: 1,
            item: ItemStack {
                id: u16::from(PIPE),
                count: 2,
                damage: 0
            },
            yaw: 90.,
            pitch: 30.,
        }]
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_new_chunk_is_told_once_its_decorations_are_on() -> Result<()> {
    use crate::{block_update::Level, content::WorldEvent};
    let dir = std::env::temp_dir().join(format!(
        "oxide-generated-{}-{}",
        std::process::id(),
        clock()
    ));
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open_seeded(&dir, "Generated", "173", 2, &cancel, 173)?;
    let told: Vec<((i32, i32), i8, u32)> = (world.mod_events.iter())
        .filter_map(|event| match *event {
            WorldEvent::ChunkGenerated {
                chunk,
                dimension,
                seed,
            } => Some((chunk, dimension, seed)),
            _ => None,
        })
        .collect();
    assert!(!told.is_empty());
    for &(chunk, dimension, seed) in &told {
        assert_eq!(dimension, 0);
        assert!(world.populated(chunk));
        // Its neighbours east, south and south-east are loaded with it.
        for (dx, dz) in [(1, 0), (0, 1), (1, 1)] {
            assert!(
                world
                    .terrain
                    .chunks
                    .contains_key(&(chunk.0 + dx, chunk.1 + dz))
            );
        }
        assert_eq!(seed, level::chunk_seed(173, chunk));
    }
    // Each once, and a seed of its own.
    let mut chunks: Vec<_> = told.iter().map(|t| t.0).collect();
    chunks.sort_unstable();
    chunks.dedup();
    assert_eq!(chunks.len(), told.len());
    assert_ne!(
        level::chunk_seed(173, (0, 0)),
        level::chunk_seed(173, (1, 0))
    );
    assert_ne!(
        level::chunk_seed(173, (0, 0)),
        level::chunk_seed(174, (0, 0))
    );
    // Opened again, nothing is new.
    world.save(true)?;
    drop(world);
    let world = LocalWorld::open(&dir, "Generated", "173", 2, &cancel)?;
    assert!(
        !world
            .mod_events
            .iter()
            .any(|event| matches!(event, WorldEvent::ChunkGenerated { .. }))
    );
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A mod's liquid goes into its own bucket, and that bucket pours it; one without a bucket
/// stays where it is.
#[test]
fn a_mods_liquid_goes_in_its_own_bucket() -> Result<()> {
    use crate::content::{BlockKind, Content, Installing, LiquidKind, Shape};
    const OIL: u8 = 150;
    const MUD: u8 = 152;
    const OIL_BUCKET: u16 = 4002;
    let mut content = Content::default();
    let block = BlockKind {
        shape: Shape::Liquid,
        solid: false,
        opacity: 3,
        ..BlockKind::default()
    };
    for id in OIL..=MUD + 1 {
        content.blocks.insert(id, block.clone());
    }
    let liquid = LiquidKind {
        lava: false,
        still: 300,
        flowing: 301,
        rate: 20,
        step: 2,
        bucket: Some(OIL_BUCKET),
        infinite: false,
    };
    content.liquids.insert(OIL, liquid.clone());
    content.liquids.insert(
        MUD,
        LiquidKind {
            bucket: None,
            ..liquid
        },
    );
    content.items.insert(
        OIL_BUCKET,
        crate::content::ItemKind {
            max_stack: 1,
            ..Default::default()
        },
    );
    let _installed = Installing::new(content);
    let dir = std::env::temp_dir().join(format!("oxide-mod-bucket-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = LocalWorld::open(&dir, "Test", "173", 2, &AtomicBool::new(false))?;
    let mut inventory = Inventory::default();
    let at = world.player.feet.floor().as_ivec3();
    let w = IVec3::new(at.x, 100, at.z);
    world.set_block(w - IVec3::Y, block::STONE, 0);
    world.set_block(w, OIL + 1, 0);
    world.player.feet = w.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.pitch = 90.;
    let bucket = |id| {
        Some(ItemStack {
            id,
            count: 1,
            damage: 0,
        })
    };
    inventory.slots[36] = bucket(325);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(OIL_BUCKET));
    assert_eq!(world.terrain.block(w), block::AIR);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(325));
    assert_eq!(world.terrain.block_state(w), (OIL, 0));
    // Mud has no bucket: the empty one takes none of it.
    world.set_block(w, MUD + 1, 0);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.id), Some(325));
    assert_eq!(world.terrain.block(w), MUD + 1);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// The BuildCraft port in `mods/buildcraft`, run by the real mod host against a world, as the
/// game runs it: a steam engine burning coal drives a mining well that digs into a chest,
/// another drives a pump that draws a pool of oil into a tank, and a third drives a refinery
/// whose fuel goes into a tank beside it.
#[test]
fn buildcraft_machines_work_in_a_world() -> Result<()> {
    use crate::content::{Installing, WorldEvent};
    use crate::modding::{mod_events::HostView, mod_host::ModHost};
    const ENGINE: u8 = 231;
    const OIL: u8 = 232;
    const TANK: u8 = 236;
    const PUMP: u8 = 237;
    const MINING_WELL: u8 = 238;
    const PLAIN_PIPE: u8 = 239;
    const REFINERY: u8 = 240;
    const BUCKET_OIL: u16 = 19107 + 256;
    const COAL: u16 = 263;
    const ITEM_PIPE: u8 = 230;
    const FLUID_PIPE: u8 = 241;
    const POWER_PIPE: u8 = 242;
    const QUARRY: u8 = 243;
    const FRAME: u8 = 244;
    const HOPPER: u8 = 246;
    const FLOOD_GATE: u8 = 247;
    const GATE: u16 = 19111 + 256;
    const RED_WIRE: u16 = 19113 + 256;
    const WATER_BUCKET: u16 = 326;
    const AUTO_WORKBENCH: u8 = 245;
    const LASER: u8 = 248;
    const ASSEMBLY_TABLE: u8 = 249;

    fn copy(source: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    let root = std::env::temp_dir().join(format!("oxide-buildcraft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/buildcraft"),
        &root.join("mods/local/buildcraft"),
    )?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let content = host
        .take_content()
        .unwrap_or_else(|| panic!("BuildCraft added nothing: {:#?}", host.log(40)));
    assert!(content.liquids.contains_key(&OIL), "{:#?}", host.log(40));
    let _installed = Installing::new(content);
    assert_eq!(crate::content::liquid(OIL + 1).map(|(f, _)| f), Some(OIL));
    assert_eq!(crate::content::bucket_liquid(BUCKET_OIL), Some(OIL));

    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&root.join("world"), "Test", "173", 2, &cancel)?;
    world.mod_ticks = true;
    let mut inventory = Inventory::default();
    let view = HostView {
        in_world: true,
        singleplayer: true,
        ..HostView::default()
    };
    // A floor of stone four deep with air over it, by the player, and room for the
    // quarry's box beyond it.
    let base = world.player.feet.floor().as_ivec3() + IVec3::new(0, 8, 0);
    for x in -6..=6 {
        for z in -6..=19 {
            for y in -4..=6 {
                let id = if y < 0 { block::STONE } else { 0 };
                world.set_block(base + IVec3::new(x, y, z), id, 0);
            }
        }
    }
    // The chunks made as the world opened go to the oil wells' generator; the rest is news
    // of the floor.
    let generated = world
        .mod_events
        .iter()
        .filter(|event| matches!(event, WorldEvent::ChunkGenerated { .. }))
        .count();
    assert!(generated > 0);
    world
        .mod_events
        .retain(|event| matches!(event, WorldEvent::ChunkGenerated { .. }));

    // The game's turn: the world's news to the mods, their turn with the world lent, and
    // what they ask of it.
    let turn = |world: &mut LocalWorld, host: &mut ModHost, inventory: &mut Inventory| {
        host.world_events(std::mem::take(&mut world.mod_events));
        {
            let mut live = Live::new(world, inventory);
            let _lent = crate::modding::mod_live::lend(&mut live);
            host.advance(view.clone(), false, Vec::new(), &[], 0.05);
        }
        for order in host.take_world_orders() {
            world.order(order, inventory);
        }
    };
    let place = |world: &mut LocalWorld, at: IVec3, id: u8, meta: u8| {
        world.set_block(at, id, meta);
        world.mod_events.push(WorldEvent::Placed {
            at: at.to_array(),
            block: (id, meta),
            face: 1,
            item: ItemStack {
                id: u16::from(id),
                count: 1,
                damage: u16::from(meta),
            },
            yaw: 0.,
            pitch: 0.,
        });
    };
    let used = |world: &mut LocalWorld, at: IVec3, item: ItemStack| {
        let block = world.terrain.block_state(at);
        world.mod_events.push(WorldEvent::Used {
            at: at.to_array(),
            face: 1,
            block,
            item: Some(item),
        });
    };
    // A machine's data as though it had been saved so: its grid, its slots, what it holds.
    let seed = |world: &mut LocalWorld, at: IVec3, data: serde_json::Value| {
        let block = world.terrain.block_state(at);
        world
            .mod_events
            .push(crate::content::WorldEvent::TileLoaded {
                at: at.to_array(),
                owner: "buildcraft".into(),
                block,
                data: std::sync::Arc::new(data),
            });
    };
    let items_in = |world: &mut LocalWorld, at: IVec3, id: u16| -> u32 {
        world.tile(at).map_or(0, |tile| {
            (tile.items().iter().flatten())
                .filter(|s| s.id == id)
                .map(|s| u32::from(s.count))
                .sum()
        })
    };
    // A steam engine at a place, burning coal while a redstone torch under it powers it.
    let steam_engine =
        |world: &mut LocalWorld, host: &mut ModHost, inventory: &mut Inventory, at: IVec3| {
            world.set_block(at - IVec3::Y, block::REDSTONE_TORCH_LIT, 5);
            place(world, at, ENGINE, 1);
            turn(world, host, inventory);
            let coal = ItemStack {
                id: COAL,
                count: 16,
                damage: 0,
            };
            inventory.slots[36] = Some(coal);
            used(world, at, coal);
            turn(world, host, inventory);
            assert_eq!(inventory.slots[36], None, "{:#?}", host.log(40));
        };

    // The mining well, its chest, and the engine to the west of it.
    let well = base + IVec3::new(-3, 1, -3);
    place(&mut world, well, MINING_WELL, 0);
    world.set_block(well + IVec3::Z, block::CHEST, 0);
    turn(&mut world, &mut host, &mut inventory);
    steam_engine(&mut world, &mut host, &mut inventory, well - IVec3::X);

    // The pool of oil, the pump over it, its tank and its engine.
    let pump = base + IVec3::new(3, 1, 3);
    for x in -1..=1 {
        for z in -1..=1 {
            let at = pump + IVec3::new(x, -3, z);
            world.set_block(at - IVec3::Y, block::STONE, 0);
            world.set_block(at, OIL + 1, 0);
        }
    }
    for y in -2..0 {
        world.set_block(pump + IVec3::new(0, y, 0), 0, 0);
    }
    place(&mut world, pump, PUMP, 0);
    place(&mut world, pump + IVec3::Z, TANK, 0);
    turn(&mut world, &mut host, &mut inventory);
    steam_engine(&mut world, &mut host, &mut inventory, pump + IVec3::X);

    // The refinery, a bucket of oil poured in, and its engine; a wooden waterproof pipe
    // with an engine of its own draws the fuel off into a tank.
    let refinery = base + IVec3::new(3, 1, -3);
    place(&mut world, refinery, REFINERY, 0);
    place(&mut world, refinery + IVec3::Z, FLUID_PIPE, 0);
    place(&mut world, refinery + IVec3::Z * 2, TANK, 0);
    turn(&mut world, &mut host, &mut inventory);
    steam_engine(
        &mut world,
        &mut host,
        &mut inventory,
        refinery + IVec3::Z + IVec3::X,
    );
    let oil = ItemStack {
        id: BUCKET_OIL,
        count: 1,
        damage: 0,
    };
    inventory.slots[36] = Some(oil);
    used(&mut world, refinery, oil);
    turn(&mut world, &mut host, &mut inventory);
    assert_eq!(
        inventory.slots[36].map(|s| s.id),
        Some(325),
        "{:#?}",
        host.log(40)
    );
    steam_engine(&mut world, &mut host, &mut inventory, refinery - IVec3::X);

    // A second well, powered through kinesis pipes, giving into a hopper over a chest.
    let well2 = base + IVec3::new(-3, 1, 3);
    place(&mut world, well2, MINING_WELL, 0);
    world.set_block(well2 + IVec3::Z - IVec3::Y, block::CHEST, 0);
    place(&mut world, well2 + IVec3::Z, HOPPER, 0);
    place(&mut world, well2 - IVec3::X, POWER_PIPE, 1);
    place(&mut world, well2 - IVec3::X * 2, POWER_PIPE, 0);
    turn(&mut world, &mut host, &mut inventory);
    // One steam engine's trickle no more than keeps up with the well's loss: two.
    steam_engine(&mut world, &mut host, &mut inventory, well2 - IVec3::X * 3);
    steam_engine(
        &mut world,
        &mut host,
        &mut inventory,
        well2 - IVec3::X * 2 + IVec3::Z,
    );

    // A gate and a red wire put on an item pipe.
    let gated = base + IVec3::new(0, 1, 0);
    place(&mut world, gated, ITEM_PIPE, 1);
    turn(&mut world, &mut host, &mut inventory);
    for id in [GATE, RED_WIRE] {
        let stack = ItemStack {
            id,
            count: 1,
            damage: 0,
        };
        inventory.slots[36] = Some(stack);
        used(&mut world, gated, stack);
        turn(&mut world, &mut host, &mut inventory);
        assert_eq!(inventory.slots[36], None, "{:#?}", host.log(40));
    }

    // A flood gate over a hole, a bucket of water poured in.
    let flood = base + IVec3::new(6, 0, 6);
    world.set_block(flood - IVec3::Y, 0, 0);
    place(&mut world, flood, FLOOD_GATE, 0);
    turn(&mut world, &mut host, &mut inventory);
    let water = ItemStack {
        id: WATER_BUCKET,
        count: 1,
        damage: 0,
    };
    inventory.slots[36] = Some(water);
    used(&mut world, flood, water);
    turn(&mut world, &mut host, &mut inventory);
    assert_eq!(
        inventory.slots[36].map(|s| s.id),
        Some(325),
        "{:#?}",
        host.log(40)
    );

    // An auto workbench with four planks in each square of a two by two grid.
    let bench = base + IVec3::new(-6, 1, -6);
    place(&mut world, bench, AUTO_WORKBENCH, 0);
    turn(&mut world, &mut host, &mut inventory);
    let planks = serde_json::json!([5, 4, 0]);
    seed(
        &mut world,
        bench,
        serde_json::json!({ "slots": [planks, planks, false, planks, planks, false, false, false, false] }),
    );
    turn(&mut world, &mut host, &mut inventory);

    // A laser facing up, an engine beside it, and over it an assembly table holding a red
    // wire's makings with that recipe (the twentieth) planned, a chest beside the table.
    let laser = base + IVec3::new(6, 1, -6);
    let table = laser + IVec3::Y * 2;
    place(&mut world, laser, LASER, 0);
    place(&mut world, table, ASSEMBLY_TABLE, 0);
    world.set_block(table - IVec3::X, block::CHEST, 0);
    turn(&mut world, &mut host, &mut inventory);
    seed(
        &mut world,
        table,
        serde_json::json!({
            "slots": [[351, 1, 1], [331, 1, 0], [265, 1, 0]],
            "planned": [20],
            "current": 20,
            "energy": 0,
        }),
    );
    turn(&mut world, &mut host, &mut inventory);
    steam_engine(&mut world, &mut host, &mut inventory, laser - IVec3::X);

    // The quarry, facing north, its box to the south; two engines beside it, a chest in
    // front, and as much power in it as it holds, so that it frames its box and digs.
    let quarry = base + IVec3::new(0, 0, 7);
    place(&mut world, quarry, QUARRY, 0);
    // What it digs goes by a cobblestone pipe into the chest.
    place(&mut world, quarry - IVec3::Z, ITEM_PIPE, 1);
    world.set_block(quarry - IVec3::Z * 2, block::CHEST, 0);
    turn(&mut world, &mut host, &mut inventory);
    seed(&mut world, quarry, serde_json::json!({ "stored": 15000 }));
    turn(&mut world, &mut host, &mut inventory);
    steam_engine(&mut world, &mut host, &mut inventory, quarry - IVec3::X);
    steam_engine(&mut world, &mut host, &mut inventory, quarry + IVec3::X);

    // A second quarry, empty, fed only through kinesis pipes: four steam engines, each
    // giving into a wooden kinesis pipe over a golden line that runs into the quarry.
    let fed = base + IVec3::new(16, 12, -16);
    place(&mut world, fed, QUARRY, 0);
    for n in 1..=7 {
        place(&mut world, fed - IVec3::X * n, POWER_PIPE, 4);
    }
    let mut fed_engines = Vec::new();
    for n in [1, 3, 5, 7] {
        let pipe = fed - IVec3::X * n + IVec3::Y;
        place(&mut world, pipe, POWER_PIPE, 0);
        world.set_block(pipe - IVec3::Z - IVec3::Y * 2, block::STONE, 0);
        fed_engines.push(pipe - IVec3::Z);
    }
    turn(&mut world, &mut host, &mut inventory);
    for at in fed_engines {
        steam_engine(&mut world, &mut host, &mut inventory, at);
    }

    // Redstone engines powered each a way (TileEngine.checkRedstonePower takes any), each
    // put down before the wooden pipe north of it: it turns to the pipe once there.
    let row = base + IVec3::new(-6, 8, 0);
    let mut redstone_engines = Vec::new();
    for way in 0..4 {
        let at = row + IVec3::new(0, 0, way * 3);
        for x in -1..=4 {
            for z in -1..=1 {
                world.set_block(at + IVec3::new(x, -1, z), block::STONE, 0);
            }
        }
        place(&mut world, at, ENGINE, 0);
        turn(&mut world, &mut host, &mut inventory);
        place(&mut world, at - IVec3::Z, ITEM_PIPE, 0);
        match way {
            // A lever on the floor beside it.
            0 => {
                world.set_block(at + IVec3::X, block::LEVER, 5 | 8);
            }
            // Wire leading in from a lever.
            1 => {
                world.set_block(at + IVec3::X, block::REDSTONE, 14);
                world.set_block(at + IVec3::X * 2, block::REDSTONE, 15);
                world.set_block(at + IVec3::X * 3, block::LEVER, 5 | 8);
            }
            // A torch standing beside it.
            2 => {
                world.set_block(at + IVec3::X, block::REDSTONE_TORCH_LIT, 5);
            }
            // A stone block beside it, a lever on its far side.
            _ => {
                world.set_block(at + IVec3::X, block::STONE, 0);
                world.set_block(at + IVec3::X * 2, block::LEVER, 1 | 8);
            }
        }
        redstone_engines.push(at);
    }
    turn(&mut world, &mut host, &mut inventory);
    for _ in 0..1600 {
        world.tick()?;
        turn(&mut world, &mut host, &mut inventory);
    }
    let errors: Vec<_> = host
        .log(200)
        .into_iter()
        .filter(|line| line.contains("rror"))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let tank_of = |world: &LocalWorld, at: IVec3| -> (String, f64) {
        let tile = world
            .mod_tiles
            .get(&tile_key(at))
            .unwrap_or_else(|| panic!("no tank at {at}"));
        let tank = &tile.data["tank"];
        (
            tank[0].as_str().unwrap_or("").to_owned(),
            tank[1].as_f64().unwrap_or(0.),
        )
    };

    // The well dug down through the stone and put it in the chest.
    assert_eq!(
        world.terrain.block(well - IVec3::Y),
        PLAIN_PIPE,
        "{:#?}",
        host.log(40)
    );
    let chest = world
        .tile(well + IVec3::Z)
        .expect("the chest")
        .items()
        .to_vec();
    let dug: u32 = chest
        .iter()
        .flatten()
        .filter(|s| s.id == u16::from(block::COBBLESTONE))
        .map(|s| u32::from(s.count))
        .sum();
    assert!(dug >= 2, "the well dug {dug}: {:#?}", host.log(40));
    // The pump drew oil into its tank.
    let (liquid, pumped) = tank_of(&world, pump + IVec3::Z);
    assert!(
        liquid == "oil" && pumped >= 1000.,
        "{liquid} {pumped}: {:#?}",
        host.log(40)
    );
    // The refinery made fuel of its oil, drawn through the pipe into the tank.
    let (liquid, refined) = tank_of(&world, refinery + IVec3::Z * 2);
    assert!(
        liquid == "fuel" && refined > 0.,
        "{liquid} {refined}: {:#?}",
        host.log(40)
    );
    // Each faces its pipe and strokes, giving away what it makes: one that never found the
    // pipe fills to its 100 and stops.
    for at in &redstone_engines {
        let data = &world.mod_tiles[&tile_key(*at)].data;
        let energy = data["energy"].as_f64().unwrap_or(0.);
        assert!(
            data["orientation"] == 2 && energy > 0. && energy < 100.,
            "the engine at {at}: {data}"
        );
    }
    // The second well dug, and the hopper let what it dug down into the chest.
    assert_eq!(
        world.terrain.block(well2 - IVec3::Y),
        PLAIN_PIPE,
        "{:#?}",
        host.log(40)
    );
    let hopped: u32 = world
        .tile(well2 + IVec3::Z - IVec3::Y)
        .expect("the hopper's chest")
        .items()
        .iter()
        .flatten()
        .filter(|s| s.id == u16::from(block::COBBLESTONE))
        .map(|s| u32::from(s.count))
        .sum();
    assert!(hopped >= 1, "the hopper gave {hopped}: {:#?}", host.log(40));
    // The pipe keeps its gate and its wire.
    let pipe = &world
        .mod_tiles
        .get(&tile_key(gated))
        .expect("the gated pipe")
        .data;
    assert_eq!(pipe["gate"]["kind"].as_f64(), Some(1.), "{pipe}");
    assert_eq!(pipe["wires"][0].as_bool(), Some(true), "{pipe}");
    // The flood gate let its water into the hole.
    let below = world.terrain.block(flood - IVec3::Y);
    assert!(below == 8 || below == 9, "under the flood gate: {below}");
    // The quarry has begun its frame.
    let mut frames = 0;
    for x in -6..=6 {
        for y in 0..=4 {
            for z in 7..=19 {
                if world.terrain.block(base + IVec3::new(x, y, z)) == FRAME {
                    frames += 1;
                }
            }
        }
    }
    assert_eq!(frames, 92, "{:#?}", host.log(40));
    // It has dug: what it dug is in the chest, and its data says it framed its box.
    let quarried = items_in(
        &mut world,
        quarry - IVec3::Z * 2,
        u16::from(block::COBBLESTONE),
    );
    assert!(
        quarried >= 1,
        "the quarry dug {quarried}: {:#?}",
        host.log(40)
    );
    let saved = &world
        .mod_tiles
        .get(&tile_key(quarry))
        .expect("the quarry")
        .data;
    assert_eq!(saved["built"].as_bool(), Some(true), "{saved}");
    // The kinesis-fed quarry has framed some of its box with what came down the pipes.
    let fed_frames = (-6..=6)
        .flat_map(|x| (0..=4).flat_map(move |y| (1..=11).map(move |z| IVec3::new(x, y, z))))
        .filter(|&o| world.terrain.block(fed + o) == FRAME)
        .count();
    let fed_saved = &world.mod_tiles[&tile_key(fed)].data;
    println!("fed quarry: {fed_frames} frames, {fed_saved}");
    assert!(fed_frames >= 10, "{fed_frames} frames: {fed_saved}");
    // The workbench made a crafting table of a plank from each stack, and waits for a pipe
    // to take it before it makes the next.
    let saved = &world
        .mod_tiles
        .get(&tile_key(bench))
        .expect("the workbench")
        .data;
    assert_eq!(saved["result"][0], serde_json::json!([58, 1, 0]), "{saved}");
    assert_eq!(saved["slots"][0], serde_json::json!([5, 3, 0]), "{saved}");
    // The laser's power made eight red wires, into the chest.
    let wires = items_in(&mut world, table - IVec3::X, RED_WIRE);
    assert_eq!(wires, 8, "{:#?}", host.log(40));
    println!(
        "dug {dug}, pumped {pumped}, refined {refined}, hopped {hopped}, frames {frames}, quarried {quarried}"
    );
    drop(host);
    drop(world);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// A creature of a mod's own (`oxide.entities`), through the real mod host against a world:
/// the mod adds two kinds, puts one of each down, steers the one that walks and decides what
/// hurts the one nothing else can; the game moves them, tells of hits, deaths and uses, drops
/// what the kind leaves, mounts the player, and saves the creature with what the mod kept.
#[test]
fn a_mods_creatures_live_in_a_world() -> Result<()> {
    use crate::content::{Installing, WorldEvent};
    use crate::modding::{mod_events::HostView, mod_host::ModHost};
    use crate::world_mobs::Species;
    const MANIFEST: &str = r#"{"format":1,"id":"creatures","name":"Creatures","version":"1.0.0",
        "api":"0.12","entry":"scripts/main.luau",
        "uses":["content","world.read","world.write","player.move","player.read","storage"]}"#;
    const SCRIPT: &str = r#"
local mod = {}
function mod.init()
    oxide.entities.add("walker", {
        width = 0.9, height = 1.3, health = 8, speed = 0.7,
        drops = { item = 288, count = 2 },
    })
    oxide.entities.add("guard", {
        invulnerable = true, knockback = false, gait = "drift", despawns = false, health = 10,
    })
    oxide.events.on("arrived", function(dimension, x, y, z)
        local walker = oxide.entities.spawn("walker", x + 0.5, y, z + 0.5, { yaw = 0, data = { tame = true } })
        local guard = oxide.entities.spawn("creatures:guard", x + 3.5, y, z + 0.5)
        local pig = oxide.entities.spawn("Pig", x - 3.5, y, z + 0.5)
        print("spawned", walker ~= nil, guard ~= nil, pig ~= nil, #oxide.entities.mine())
    end)
    oxide.events.on("world_tick", function()
        for _, e in oxide.entities.mine() do
            if e.name == "creatures:walker" then
                oxide.entities.set(e.id, { forward = 1, yaw = 0, shown = { [1] = e.ticks, [8] = 0.5 } })
            end
        end
    end)
    oxide.events.on("entity_hurt", function(id, name, amount, by, health)
        print("hurt", name, amount, by, health)
    end)
    oxide.events.on("entity_attacked", function(id, name, amount, by)
        print("attacked", name, amount, by)
        oxide.entities.hurt(id, 3)
    end)
    oxide.events.on("entity_died", function(id, name, x, y, z, by, data)
        print("died", name, by, data and data.tame)
    end)
    oxide.events.on("entity_used", function(id, name, item)
        print("used", name, item and item.id, oxide.player.mount(id), oxide.player.mounted() == id)
    end)
    oxide.events.on("player_hurt", function(amount, by, health)
        print("player hurt", amount, by, health)
    end)
    oxide.events.on("attack", function(id, name, item, health)
        -- A mod logs twenty lines a second: the walker's last hits are not all told.
        if health >= 7 then
            print("attack", name, item and item.id, health)
        end
        if name == "Pig" then
            print("burning", oxide.entities.set(id, { fire = 100 }), oxide.player.hurt(3), oxide.player.heal(1))
        end
    end)
    oxide.items.add(5000, { name = "Sky Helmet", tile = 1, stack = 1, durability = 100, armor = { slot = "head", points = 3, like = "gold" } })
end
return mod
"#;
    let root = std::env::temp_dir().join(format!("oxide-creatures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let pack = root.join("mods/local/creatures");
    std::fs::create_dir_all(pack.join("scripts"))?;
    std::fs::write(pack.join("mod.json"), MANIFEST)?;
    std::fs::write(pack.join("scripts/main.luau"), SCRIPT)?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let content = host
        .take_content()
        .unwrap_or_else(|| panic!("the mod added nothing: {:#?}", host.log(40)));
    assert_eq!(content.mobs.len(), 2, "{:#?}", host.log(40));
    let _installed = Installing::new(content);
    let walker = Species::from_name("creatures:walker").expect("a kind with a number");
    assert_eq!(walker.size(), (0.9, 1.3));

    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&root.join("world"), "Test", "173", 2, &cancel)?;
    world.mod_ticks = true;
    let mut inventory = Inventory::default();
    let view = HostView {
        in_world: true,
        singleplayer: true,
        ..HostView::default()
    };
    let base = world.player.feet.floor().as_ivec3() + IVec3::new(0, 8, 0);
    for x in -8..=8 {
        for z in -8..=24 {
            for y in -2..=5 {
                let id = if y < 0 { block::STONE } else { 0 };
                world.set_block(base + IVec3::new(x, y, z), id, 0);
            }
        }
    }
    world.mod_events.clear();
    let turn = |world: &mut LocalWorld, host: &mut ModHost, inventory: &mut Inventory| {
        host.world_events(std::mem::take(&mut world.mod_events));
        {
            let mut live = Live::new(&mut *world, &mut *inventory);
            let _lent = crate::modding::mod_live::lend(&mut live);
            host.advance(view.clone(), false, Vec::new(), &[], 0.05);
        }
        for order in host.take_world_orders() {
            world.order(order, inventory);
        }
    };
    world.mod_events.push(WorldEvent::Arrived {
        dimension: 0,
        at: base.as_dvec3().to_array(),
    });
    turn(&mut world, &mut host, &mut inventory);
    let log = host.log(40).join("\n");
    assert!(log.contains("spawned true true true 2"), "{log}");
    let find = |world: &LocalWorld, name: &str| {
        world
            .entities
            .iter()
            .find(|(_, e)| e.living().is_some_and(|l| l.species.saved_name() == name))
            .map(|(&id, _)| id)
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let (walker, guard) = (
        find(&world, "creatures:walker"),
        find(&world, "creatures:guard"),
    );
    find(&world, "Pig");
    // It is shown to the client as a mod's creature of its size, which the player can point at.
    assert_eq!(
        world.entities[&walker].shown(),
        crate::entities::Kind::Modded {
            number: match Species::from_name("creatures:walker") {
                Some(Species::Mod(number)) => number,
                _ => unreachable!(),
            },
            width: 230,
            height: 332,
            body: true,
        }
    );
    // Steered forward at yaw 0 it walks south over the floor, and the guard, with no weight
    // and no mind, stays where it was put.
    let (start, post) = (
        world.entities[&walker].position,
        world.entities[&guard].position,
    );
    for _ in 0..40 {
        world.tick()?;
        turn(&mut world, &mut host, &mut inventory);
    }
    let walked = world.entities[&walker].position - start;
    assert!(walked.z > 2. && walked.x.abs() < 0.5, "{walked}");
    assert!(world.entities[&walker].motion.grounded);
    assert_eq!(world.entities[&guard].position, post);
    let shown = world.entities[&walker].living().expect("a mob").shown;
    assert!(shown[0] >= 39. && shown[7] == 0.5, "{shown:?}");

    // The player's hit: the walker takes it and is told; the guard takes only what its mod
    // decides, with no knockback.
    world.player.feet = world.entities[&walker].position - DVec3::new(0., 0., 1.5);
    world.attack_entity(walker, &mut inventory);
    world.attack_entity(guard, &mut inventory);
    // The mod hears of the hit, and of its own hit on the guard a turn later.
    turn(&mut world, &mut host, &mut inventory);
    turn(&mut world, &mut host, &mut inventory);
    let log = host.log(40).join("\n");
    assert!(log.contains("hurt creatures:walker 1 player 7"), "{log}");
    assert!(log.contains("attacked creatures:guard 1 player"), "{log}");
    assert!(log.contains("hurt creatures:guard 3 nil 7"), "{log}");
    assert!(log.contains("attack creatures:walker nil 7"), "{log}");
    // A hit on one of Beta's own is told too, and what the mod does about it is done: the
    // pig set alight, the player hurt by three and healed by one.
    let pig = find(&world, "Pig");
    world.attack_entity(pig, &mut inventory);
    turn(&mut world, &mut host, &mut inventory);
    let log = host.log(40).join("\n");
    assert!(log.contains("attack Pig nil 9"), "{log}");
    assert!(log.contains("burning true true true"), "{log}");
    assert_eq!(world.entities[&pig].fire, 100);
    assert_eq!(world.player.health, 18);
    // The mod's helmet is armour: worn, it keeps off what a helmet of Beta's does, and it
    // goes in the head's slot alone.
    let helmet = |id| {
        let mut slots = [None; 45];
        slots[5] = Some(ItemStack {
            id,
            count: 1,
            damage: 0,
        });
        crate::inventory::armor(&slots)
    };
    assert_eq!(helmet(5000), helmet(314));
    assert!(helmet(5000) > 0);
    assert_eq!(world.entities[&guard].living().expect("a mob").health, 7);
    assert_eq!(world.entities[&guard].motion.velocity, DVec3::ZERO);

    // Used, it takes the player on its back.
    world.use_on_entity(walker, &mut inventory);
    turn(&mut world, &mut host, &mut inventory);
    let log = host.log(40).join("\n");
    assert!(log.contains("used creatures:walker nil true true"), "{log}");
    assert_eq!(world.vehicle, Some(walker));

    // Saved and read back, it is the same kind with what the mod kept.
    let saved = world.entities[&walker].to_nbt();
    let read = Entity::from_nbt(&saved, 7).expect("a creature");
    let l = read.living().expect("a mob");
    assert_eq!(l.species.saved_name(), "creatures:walker");
    assert_eq!(
        l.data.as_deref(),
        Some(&serde_json::json!({ "tame": true }))
    );
    assert_eq!(l.shown[7], 0.5);

    // Killed, it tells its mod and leaves what its kind drops.
    for _ in 0..12 {
        world
            .entities
            .get_mut(&walker)
            .expect("alive or dying")
            .living_mut()
            .hearts_reset();
        world.attack_entity(walker, &mut inventory);
    }
    turn(&mut world, &mut host, &mut inventory);
    let log = host.log(60).join("\n");
    assert!(log.contains("died creatures:walker player true"), "{log}");
    let feathers: u32 = world
        .entities
        .values()
        .filter_map(|e| match e.kind {
            Kind::Item { stack, .. } if stack.id == 288 => Some(u32::from(stack.count)),
            _ => None,
        })
        .sum();
    assert_eq!(feathers, 2);
    for _ in 0..30 {
        world.tick()?;
        turn(&mut world, &mut host, &mut inventory);
    }
    assert!(!world.entities.contains_key(&walker));
    assert_eq!(world.vehicle, None);
    drop(host);
    drop(world);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// A mod kept outside the repository, run by the real mod host against a world for a while:
/// `OXIDE_TEST_MOD` names its folder, `OXIDE_TEST_MOD_TICKS` how long (400 ticks if left
/// out), and `OXIDE_TEST_MOD_DIMENSION` a dimension of its own to go to first. It fails if the
/// mod adds nothing or logs an error; what the mod logs is printed. With
/// `OXIDE_TEST_MOD_SCRIPT`, a Luau file is run in the mod as an extra script named `test`,
/// which the mod's own scripts need not know of: it is required after the mod has started.
///
/// That script can act as the player would, by printing a line `TEST <n> <what> ...` with
/// `n` counting up from 1; each is done once, after the turn it was printed in:
/// `use <entity>` (the right button on a creature, then the held item's use),
/// `attack <entity>`, `hold <item> <count> <damage>` (into the hand), `empty` (the hand),
/// `give <slot> <item> <count> <damage>` (a slot from 5 to 44), `use_item` (the right button
/// at nothing), `use_block <x> <y> <z>` (a mod's usable block used on its top), `place <x>
/// <y> <z> <id> <metadata>` (a block put down as the player's), `move <x> <y> <z>` (the
/// feet), `ground` (the feet onto the land under them), `look <yaw> <pitch>`, `keys
/// <control> ...` (the controls held from then on: forward, back, left, right, jump, sneak;
/// none to let go) and `hurt <amount>` (the player, as from a fall).
#[test]
#[ignore = "needs OXIDE_TEST_MOD, the folder of a mod to run"]
fn a_mod_from_a_folder_runs_in_a_world() -> Result<()> {
    use crate::content::{Installing, WorldEvent};
    use crate::modding::{mod_events::HostView, mod_host::ModHost};
    let Some(source) = std::env::var_os("OXIDE_TEST_MOD") else {
        return Ok(());
    };
    fn copy(source: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    let root = std::env::temp_dir().join(format!("oxide-mod-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let pack = root.join("mods/local/tested");
    copy(Path::new(&source), &pack)?;
    if let Some(script) = std::env::var_os("OXIDE_TEST_MOD_SCRIPT") {
        std::fs::copy(script, pack.join("scripts/test.luau"))?;
        let main = pack.join("scripts/main.luau");
        let text = std::fs::read_to_string(&main)?;
        // The test's script starts after the mod's own `init`.
        let text = text.replacen(
            "return mod",
            "local started = mod.init\nfunction mod.init()\n\tstarted()\n\trequire(\"test\")\nend\nreturn mod",
            1,
        );
        std::fs::write(main, text)?;
    }
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let content = host
        .take_content()
        .unwrap_or_else(|| panic!("the mod added nothing: {:#?}", host.log(80)));
    println!(
        "{} blocks, {} items, {} recipes, {} kinds of creature, {} dimensions; {:?} terrain tiles, {:?} item tiles",
        content.blocks.len(),
        content.items.len(),
        content.recipes.len(),
        content.mobs.len(),
        content.dimensions.len(),
        host.take_tiles().map(|tiles| tiles.len()),
        host.take_item_tiles().map(|tiles| tiles.len()),
    );
    let dimension = std::env::var("OXIDE_TEST_MOD_DIMENSION")
        .ok()
        .and_then(|number| number.parse::<i8>().ok());
    let _installed = Installing::new(content);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&root.join("world"), "Test", "173", 2, &cancel)?;
    world.mod_ticks = true;
    let mut inventory = Inventory::default();
    let ticks = std::env::var("OXIDE_TEST_MOD_TICKS")
        .ok()
        .and_then(|ticks| ticks.parse::<u32>().ok())
        .unwrap_or(400);
    if let Some(to) = dimension {
        world.order(
            crate::content::WorldOrder::Travel {
                to,
                x: None,
                y: None,
                z: None,
            },
            &mut inventory,
        );
    }
    let mut slowest = Duration::ZERO;
    let mut most_drawn = 0;
    let (mut done, mut controls) = (0_u32, [false; 6]);
    // The feet onto the highest block of the column they are in.
    let ground = |world: &mut LocalWorld| {
        let feet = world.player.feet.floor().as_ivec3();
        if let Some(top) = (1..127)
            .rev()
            .find(|&y| world.terrain.block(IVec3::new(feet.x, y, feet.z)) != block::AIR)
        {
            world.player.feet.y = f64::from(top + 1);
            world.on_ground = true;
        }
    };
    for tick in 0..ticks {
        world.tick()?;
        while world.building().is_some() {
            world.build_some(Duration::from_secs(60))?;
        }
        if tick == 0 {
            ground(&mut world);
        }
        let feet = world.player.feet;
        // The chunks near the player, as the game shares them with the mods.
        let centre = chunk_of(feet.floor().as_ivec3());
        let mut chunks = crate::chunk_map::ChunkMap::default();
        for x in centre.0 - 6..=centre.0 + 6 {
            for z in centre.1 - 6..=centre.1 + 6 {
                if let Some(chunk) = world.terrain.chunks.get(&(x, z)) {
                    chunks.insert((x, z), Arc::clone(chunk));
                }
            }
        }
        let view = HostView {
            in_world: true,
            singleplayer: true,
            world: "Test".into(),
            now: f64::from(tick) * 0.05,
            time: Some(world.time as f64),
            blocks: Some(Arc::new(crate::modding::mod_events::WorldView {
                chunks,
                rain: 0.,
                thunder: 0.,
            })),
            player: crate::modding::mod_events::PlayerView {
                position: feet.to_array(),
                yaw: world.player.yaw,
                pitch: world.player.pitch,
                velocity: world.motion.to_array(),
                on_ground: world.on_ground,
                health: world.player.health,
                dimension: world.player.dimension,
                ..Default::default()
            },
            inventory: crate::modding::mod_events::InventoryView {
                slots: inventory.slots,
                selected: inventory.selected,
                cursor: None,
                window: None,
            },
            controls,
            ..HostView::default()
        };
        if tick == 0 {
            world.mod_events.push(WorldEvent::Arrived {
                dimension: world.player.dimension,
                at: feet.to_array(),
            });
        }
        host.world_events(std::mem::take(&mut world.mod_events));
        let began = Instant::now();
        {
            let mut live = Live::new(&mut world, &mut inventory);
            let _lent = crate::modding::mod_live::lend(&mut live);
            host.advance(view.clone(), false, Vec::new(), &[], 0.05);
        }
        slowest = slowest.max(began.elapsed());
        for order in host.take_world_orders() {
            world.order(order, &mut inventory);
        }
        // What the test's script asks to have done as the player would do it.
        for line in host.log(400) {
            let Some(rest) = line.split("TEST ").nth(1) else {
                continue;
            };
            let mut words = rest.split_whitespace();
            let Some(number) = words.next().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            if number <= done {
                continue;
            }
            done = number;
            let words: Vec<&str> = words.collect();
            let num = |at: usize| {
                words
                    .get(at)
                    .and_then(|word| word.parse::<f64>().ok())
                    .unwrap_or(0.)
            };
            let hand = 36 + usize::from(inventory.selected);
            let stack = |from: usize| ItemStack {
                id: num(from) as u16,
                count: (num(from + 1) as u8).max(1),
                damage: num(from + 2) as u16,
            };
            let at = IVec3::new(num(1) as i32, num(2) as i32, num(3) as i32);
            match words.first().copied() {
                Some("use") => {
                    world.use_on_entity(num(1) as i32, &mut inventory);
                    world.use_item(&mut inventory);
                }
                Some("attack") => world.attack_entity(num(1) as i32, &mut inventory),
                Some("hold") => inventory.slots[hand] = Some(stack(1)),
                Some("empty") => inventory.slots[hand] = None,
                Some("give") => {
                    let slot = (num(1) as usize).clamp(5, 44);
                    inventory.slots[slot] = Some(stack(2));
                }
                Some("use_item") => world.use_item(&mut inventory),
                Some("use_block") => {
                    let block = world.terrain.block_state(at);
                    world.mod_events.push(WorldEvent::Used {
                        at: at.to_array(),
                        face: 1,
                        block,
                        item: inventory.slots[hand],
                    });
                }
                Some("place") => {
                    let (id, meta) = (num(4) as u8, num(5) as u8);
                    world.set_block(at, id, meta);
                    world.mod_events.push(WorldEvent::Placed {
                        at: at.to_array(),
                        block: (id, meta),
                        face: 1,
                        item: ItemStack {
                            id: u16::from(id),
                            count: 1,
                            damage: u16::from(meta),
                        },
                        yaw: 0.,
                        pitch: 0.,
                    });
                }
                Some("move") => {
                    world.player.feet = DVec3::new(num(1), num(2), num(3));
                }
                Some("ground") => ground(&mut world),
                Some("look") => {
                    world.player.yaw = num(1) as f32;
                    world.player.pitch = num(2) as f32;
                }
                Some("keys") => {
                    controls = crate::modding::mod_events::CONTROLS
                        .map(|control| words[1..].contains(&control));
                }
                Some("hurt") => {
                    world.attack(num(1) as i32);
                }
                _ => {}
            }
        }
        // A frame, drawn from behind the player: the mod's creatures as the game would
        // list them, so that what draws them runs too.
        let mut drawn = view;
        drawn.camera = Some(crate::modding::mod_events::CameraView {
            matrix: glam::Mat4::IDENTITY,
            eye: feet + DVec3::new(0., 1.62, 0.),
        });
        drawn.entities = world
            .entities
            .iter()
            .filter_map(|(&id, e)| {
                let l = e.living()?;
                let crate::world_mobs::Species::Mod(_) = l.species else {
                    return None;
                };
                Some(crate::modding::mod_events::EntityView {
                    id,
                    kind: "mod",
                    species: 0,
                    name: l.species.saved_name(),
                    position: e.position.to_array(),
                    yaw: e.yaw,
                    invisible: false,
                    pose: Some(crate::modding::mod_events::PoseView {
                        body_yaw: l.body_yaw,
                        head_turn: e.yaw - l.body_yaw,
                        pitch: e.pitch,
                        limb_phase: l.limb_phase,
                        limb_amount: l.limb_amount,
                        hurt: l.hurt_time.clamp(0, 255) as u8,
                        death: (l.health <= 0).then_some(l.death_time.clamp(0, 255) as u8),
                        health: l.health.clamp(0, 255) as u8,
                        flags: l.flags,
                        burning: e.fire > 0,
                        partial: 0.5,
                        shown: (l.previous_shown, l.shown),
                    }),
                })
            })
            .collect::<Vec<_>>()
            .into();
        host.frame(Some(drawn), 0.05, true);
        let mut composite = crate::modding::mod_world::WorldComposite::default();
        host.compose_world(&mut composite);
        most_drawn = most_drawn.max(composite.vertices.len());
    }
    println!("the most corners drawn in the world in a frame: {most_drawn}");
    let log = host.log(400);
    for line in &log {
        println!("{line}");
    }
    let creatures = world
        .entities
        .values()
        .filter_map(|e| e.living())
        .filter(|l| matches!(l.species, crate::world_mobs::Species::Mod(_)))
        .count();
    println!(
        "after {ticks} ticks: {creatures} creatures of the mod's, the slowest turn {slowest:?}, the player at {:?} in dimension {}",
        world.player.feet, world.player.dimension
    );
    let wrong: Vec<&String> = log
        .iter()
        .filter(|line| {
            let line = line.to_lowercase();
            line.contains("error") || line.contains("stopped") || line.contains("time limit")
        })
        .collect();
    assert!(wrong.is_empty(), "the mod logged errors: {wrong:#?}");
    drop(host);
    drop(world);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// A mod's kind of creature walks up as high a step as its kind says (Entity.stepHeight):
/// one of a whole block walks over a block in its way, and one of Beta's half is stopped.
#[test]
fn a_mods_creature_steps_as_high_as_its_kind_says() -> Result<()> {
    use crate::content::{Content, Installing, MobKind};
    use crate::modding::mod_live::{CreatureChange, LiveWorld};
    let mut content = Content::default();
    for (name, step) in [("steps:high", 1.), ("steps:low", 0.5)] {
        content.mobs.insert(
            name.into(),
            MobKind {
                name: name.into(),
                owner: "steps".into(),
                step,
                ..MobKind::default()
            },
        );
    }
    let _installed = Installing::new(content);
    let root = std::env::temp_dir().join(format!("oxide-steps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open(&root.join("world"), "Test", "173", 2, &cancel)?;
    let mut inventory = Inventory::default();
    // A floor with a wall one block high across it, four blocks south.
    let base = world.player.feet.floor().as_ivec3() + IVec3::new(0, 8, 0);
    for x in -4..=4 {
        for z in -4..=12 {
            for y in -2..=5 {
                let id = if y < 0 || (y == 0 && z == 4) {
                    block::STONE
                } else {
                    0
                };
                world.set_block(base + IVec3::new(x, y, z), id, 0);
            }
        }
    }
    let mut spawn = |name: &str, x: f64| {
        Live::new(&mut world, &mut inventory)
            .spawn_creature(name, base.as_dvec3() + DVec3::new(x, 0., 0.5), 0., None)
            .unwrap_or_else(|| panic!("no {name}"))
    };
    let (high, low) = (spawn("steps:high", -1.5), spawn("steps:low", 2.5));
    for _ in 0..80 {
        for id in [high, low] {
            let walk = CreatureChange {
                forward: Some(1.),
                yaw: Some(0.),
                ..CreatureChange::default()
            };
            Live::new(&mut world, &mut inventory).change_creature(id, walk);
        }
        world.tick()?;
    }
    let wall = f64::from(base.z) + 4.;
    let (high, low) = (
        world.entities[&high].position,
        world.entities[&low].position,
    );
    assert!(high.z > wall + 1., "the high stepper was stopped: {high}");
    assert!(low.z < wall, "the low stepper got over: {low}");
    drop(world);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
