use super::*;
use crate::biome::JavaRandom;

const WARM: [f32; 3] = [1., 0.8, 0.3];
const RED: [f32; 3] = [1., 0., 0.];

fn lamps() -> Arc<Lamps> {
    Arc::new(Lamps::new([
        ((block::TORCH, None), WARM),
        ((block::GLOWSTONE, None), [0.9, 0.9, 0.6]),
        ((block::REDSTONE_TORCH_LIT, None), RED),
        ((block::GLOWSTONE, Some(3)), [0., 0., 1.]),
    ]))
}

/// Blocks by place; air where there is none. `chunks` of it are loaded.
#[derive(Clone)]
struct World {
    blocks: HashMap<IVec3, (u8, u8)>,
    chunks: Vec<ChunkPos>,
}

impl World {
    fn new(chunks: impl IntoIterator<Item = ChunkPos>) -> Self {
        Self {
            blocks: HashMap::new(),
            chunks: chunks.into_iter().collect(),
        }
    }
    fn chunk(&self, key: ChunkPos) -> Arc<Chunk> {
        let mut chunk = Chunk::new();
        let made = Arc::make_mut(&mut chunk);
        for (at, (id, state)) in &self.blocks {
            if (at.x >> 4, at.z >> 4) == key {
                made.set_block(*at, *id, *state);
            }
        }
        chunk
    }
    fn field(&self, order: impl Iterator<Item = ChunkPos>) -> Field {
        let mut field = Field::new(lamps());
        for key in order {
            field.set(key, self.chunk(key));
        }
        field
    }
    /// The light of every section, worked out at one go.
    fn lit(&self) -> BTreeMap<SectionKey, Brick> {
        let mut bricks = BTreeMap::new();
        settle(&mut self.field(self.chunks.iter().copied()), &mut bricks);
        bricks
    }
    fn block(&self, at: IVec3) -> u8 {
        self.blocks.get(&at).map_or(block::AIR, |(id, _)| *id)
    }
    fn lets_light_in(&self, at: IVec3) -> bool {
        (0..CHUNK_HEIGHT as i32).contains(&at.y)
            && lighting::properties(self.block(at)).opacity < 15
    }
}

/// Runs a field until nothing waits, over the bricks it gave before.
fn settle(field: &mut Field, bricks: &mut BTreeMap<SectionKey, Brick>) -> usize {
    let mut given = 0;
    while !field.idle() {
        for (key, brick) in field.work((0, 0)) {
            given += 1;
            match brick {
                Some(brick) => bricks.insert(key, brick),
                None => bricks.remove(&key),
            };
        }
    }
    given
}

/// What a brick holds for a cell of the world.
fn cell(bricks: &BTreeMap<SectionKey, Brick>, at: IVec3) -> [u8; 4] {
    let key = ((at.x >> 4, at.z >> 4), (at.y >> 4) as u8);
    bricks.get(&key).map_or([0; 4], |brick| {
        texel(brick, IVec3::new(at.x & 15, at.y & 15, at.z & 15))
    })
}
fn texel(brick: &Brick, local: IVec3) -> [u8; 4] {
    let at = local + 1;
    let index = ((at.z as usize * SIDE + at.y as usize) * SIDE + at.x as usize) * 4;
    brick[index..index + 4].try_into().unwrap()
}

/// A world of caves and walls with all that matters to light in it: solid blocks, water,
/// leaves, slabs, and lamps of several colours.
fn random_world(random: &mut JavaRandom, height: i32) -> World {
    let mut world = World::new((-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))));
    let density = 20 + random.int(50) as i32;
    for x in -16..32 {
        for z in -16..32 {
            for y in 0..height {
                let id = match random.int(1000) as i32 {
                    n if n < density * 10 => block::STONE,
                    n if n < density * 10 + 25 => block::WATER_STILL,
                    n if n < density * 10 + 50 => block::LEAVES,
                    n if n < density * 10 + 70 => block::SLAB,
                    _ => continue,
                };
                world.blocks.insert(IVec3::new(x, y, z), (id, 0));
            }
        }
    }
    for _ in 0..3 + random.int(12) {
        let at = IVec3::new(
            random.int(48) as i32 - 16,
            random.int(height as _) as i32,
            random.int(48) as i32 - 16,
        );
        let lamp = [
            (block::TORCH, 5),
            (block::GLOWSTONE, 0),
            (block::GLOWSTONE, 3),
            (block::REDSTONE_TORCH_LIT, 5),
            (block::LAVA_STILL, 0),
            (block::BROWN_MUSHROOM, 0),
        ][random.int(6) as usize];
        world.blocks.insert(at, lamp);
    }
    world
}

/// The light by its definition alone, nothing of the field's: every cell takes the most any
/// of the 26 around it leaves it, again and again until nothing changes; each colour by
/// itself, and the colours added as light is.
fn by_definition(world: &World, height: i32) -> HashMap<IVec3, [f32; 3]> {
    // With the open air around what is built, which light may go out into and come back from.
    let cells: Vec<IVec3> = (-24..40)
        .flat_map(|x| {
            (0..height + 8).flat_map(move |y| (-24..40).map(move |z| IVec3::new(x, y, z)))
        })
        .collect();
    let lamps = lamps();
    let mut colors: BTreeMap<[u32; 3], Vec<IVec3>> = BTreeMap::new();
    for (at, (id, state)) in &world.blocks {
        if lighting::properties(*id).emission > 0 {
            let color = lamps.color(*id, *state).map(f32::to_bits);
            colors.entry(color).or_default().push(*at);
        }
    }
    let mut sums: HashMap<IVec3, [f32; 3]> = HashMap::new();
    for (color, lit) in colors {
        let mut level: HashMap<IVec3, i32> = HashMap::new();
        for at in lit {
            let emission = lighting::properties(world.block(at)).emission;
            level.insert(at, i32::from(emission) * i32::from(PARTS));
        }
        loop {
            let mut changed = false;
            for &at in &cells {
                if !world.lets_light_in(at) {
                    continue;
                }
                let opacity = i32::from(lighting::properties(world.block(at)).opacity.max(1));
                let mut best = level.get(&at).copied().unwrap_or(0);
                for dx in -1..=1_i32 {
                    for dy in -1..=1_i32 {
                        for dz in -1..=1_i32 {
                            let d = IVec3::new(dx, dy, dz);
                            let axes = (dx.abs() + dy.abs() + dz.abs()) as usize;
                            let Some(have) = level.get(&(at + d)).filter(|_| axes > 0) else {
                                continue;
                            };
                            let left = have - opacity * i32::from(STEPS[axes - 1]);
                            if left <= best {
                                continue;
                            }
                            // Every cell the step passes between lets light in.
                            let open = (0..8).all(|part: i32| {
                                let between =
                                    d * IVec3::new(part & 1, part >> 1 & 1, part >> 2 & 1);
                                between == d
                                    || between == IVec3::ZERO
                                    || world.lets_light_in(at + between)
                            });
                            if open {
                                best = left;
                            }
                        }
                    }
                }
                if best > level.get(&at).copied().unwrap_or(0) {
                    level.insert(at, best);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (at, level) in level {
            let dark = 1. - level as f32 / 180.;
            let bright = (1. - dark) / (dark * 3. + 1.);
            let sum = sums.entry(at).or_default();
            for (sum, channel) in sum.iter_mut().zip(color.map(f32::from_bits)) {
                *sum += (channel * bright).powi(2);
            }
        }
    }
    sums
}

#[test]
fn random_worlds_are_lit_as_the_definition_says() {
    let mut lit = 0;
    for seed in 0..12 {
        let mut random = JavaRandom::new(seed);
        let world = random_world(&mut random, 20);
        let expected = by_definition(&world, 20);
        let bricks = world.lit();
        for x in -16..32 {
            for z in -16..32 {
                for y in 0..20 {
                    let at = IVec3::new(x, y, z);
                    // What is shown in a slab's cell is tested by itself.
                    if world.block(at) == block::SLAB {
                        continue;
                    }
                    let want = expected.get(&at).copied().unwrap_or_default();
                    let want = want.map(|sum| (sum.sqrt().min(1.) * 255. + 0.5) as u8);
                    let have = cell(&bricks, at);
                    assert!(
                        (0..3).all(|c| have[c].abs_diff(want[c]) <= 1),
                        "seed {seed} at {at}: {have:?}, not {want:?}"
                    );
                    lit += usize::from(want != [0; 3]);
                }
            }
        }
    }
    assert!(lit > 50_000, "{lit} lit cells were compared");
}

#[test]
fn light_never_gets_where_no_open_way_leads() {
    for seed in 100..130 {
        let mut random = JavaRandom::new(seed);
        let world = random_world(&mut random, 24);
        // Every cell that can be walked to from a lamp, side by side.
        let mut reached = std::collections::HashSet::new();
        let mut edge: Vec<IVec3> = world
            .blocks
            .iter()
            .filter(|(_, (id, _))| lighting::properties(*id).emission > 0)
            .map(|(at, _)| *at)
            .collect();
        while let Some(at) = edge.pop() {
            if !reached.insert(at) {
                continue;
            }
            for d in [IVec3::X, IVec3::Y, IVec3::Z] {
                for to in [at + d, at - d] {
                    let near = to.cmpge(IVec3::new(-32, 0, -32)).all()
                        && to.cmplt(IVec3::new(48, 48, 48)).all();
                    if near && world.lets_light_in(to) {
                        edge.push(to);
                    }
                }
            }
        }
        let bricks = world.lit();
        for x in -16..32 {
            for z in -16..32 {
                for y in 0..24 {
                    let at = IVec3::new(x, y, z);
                    let lit = cell(&bricks, at)[..3] != [0; 3];
                    assert!(
                        !lit || reached.contains(&at) || world.block(at) == block::SLAB,
                        "seed {seed}: light at {at} came through a wall"
                    );
                }
            }
        }
    }
}

#[test]
fn a_sealed_room_keeps_its_light_even_at_walls_that_meet_on_an_edge() {
    let mut world = World::new((-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))));
    // A room whose walls stand corner to corner, touching along edges alone.
    for x in -8..=8_i32 {
        for z in -8..=8_i32 {
            for y in 60..=66 {
                let away = x.abs() + z.abs();
                if away == 6 || away < 6 && (y == 60 || y == 66) {
                    world
                        .blocks
                        .insert(IVec3::new(x + 8, y, z + 8), (block::STONE, 0));
                }
            }
        }
    }
    world
        .blocks
        .insert(IVec3::new(8, 61, 8), (block::GLOWSTONE, 0));
    let bricks = world.lit();
    assert!(cell(&bricks, IVec3::new(8, 63, 8))[0] > 100);
    for x in -15..31_i32 {
        for z in -15..31_i32 {
            for y in 50..80 {
                let inside = (x - 8).abs() + (z - 8).abs() < 6 && (60..=66).contains(&y);
                if !inside {
                    assert_eq!(
                        cell(&bricks, IVec3::new(x, y, z))[..3],
                        [0; 3],
                        "{x} {y} {z}"
                    );
                }
            }
        }
    }
}

#[test]
fn changes_give_what_a_new_start_would() {
    for seed in 200..206 {
        let mut random = JavaRandom::new(seed);
        let mut world = random_world(&mut random, 24);
        let mut field = world.field(world.chunks.clone().into_iter());
        let mut bricks = BTreeMap::new();
        settle(&mut field, &mut bricks);
        for step in 0..12 {
            // Placing, breaking, and now and then a chunk that goes and comes back.
            for _ in 0..1 + random.int(4) {
                let at = IVec3::new(
                    random.int(48) as i32 - 16,
                    random.int(24) as i32,
                    random.int(48) as i32 - 16,
                );
                match random.int(5) {
                    0 | 1 => world.blocks.insert(at, (block::TORCH, 5)),
                    2 => world.blocks.insert(at, (block::STONE, 0)),
                    _ => {
                        // The nearest lamp goes: breaking one at random would miss them.
                        let lamp = world
                            .blocks
                            .iter()
                            .filter(|(_, (id, _))| lighting::properties(*id).emission > 0)
                            .map(|(at, _)| *at)
                            .min_by_key(|lamp| ((*lamp - at).length_squared(), lamp.to_array()));
                        lamp.and_then(|lamp| world.blocks.remove(&lamp))
                    }
                };
            }
            if step % 4 == 3 {
                let key = (random.int(3) as i32 - 1, random.int(3) as i32 - 1);
                field.remove(key);
                bricks.retain(|(column, _), _| *column != key);
                settle(&mut field, &mut bricks);
            }
            for &key in &world.chunks {
                field.set(key, world.chunk(key));
            }
            settle(&mut field, &mut bricks);
            let fresh = world.lit();
            assert_eq!(
                bricks.keys().collect::<Vec<_>>(),
                fresh.keys().collect::<Vec<_>>(),
                "seed {seed} step {step}"
            );
            assert!(bricks == fresh, "seed {seed} step {step}: other light");
        }
    }
}

#[test]
fn the_order_of_chunks_and_lights_changes_nothing() {
    for seed in 300..306 {
        let mut random = JavaRandom::new(seed);
        let world = random_world(&mut random, 24);
        let first = world.lit();
        let mut order = world.chunks.clone();
        for _ in 0..3 {
            for at in (1..order.len()).rev() {
                order.swap(at, random.int(at as _) as usize);
            }
            let mut field = world.field(std::iter::empty());
            let mut bricks = BTreeMap::new();
            // Half of them lit before the rest are there.
            for (n, &key) in order.iter().enumerate() {
                field.set(key, world.chunk(key));
                if n == order.len() / 2 {
                    settle(&mut field, &mut bricks);
                }
            }
            settle(&mut field, &mut bricks);
            assert!(bricks == first, "seed {seed}: {order:?}");
        }
    }
}

#[test]
fn a_torch_shines_fourteen_blocks_in_a_round() {
    let mut world = World::new((-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))));
    let torch = IVec3::new(8, 64, 8);
    world.blocks.insert(torch, (block::TORCH, 5));
    let bricks = world.lit();
    let red = |d: IVec3| cell(&bricks, torch + d)[0];
    // Along every axis: 13 blocks from the torch's own, dimmer with each, then none.
    for axis in [IVec3::X, IVec3::Y, IVec3::Z, IVec3::NEG_X, IVec3::NEG_Y] {
        let along: Vec<u8> = (0..16).map(|n| red(axis * n)).collect();
        assert!(along[..14].is_sorted_by(|a, b| a > b), "{along:?}");
        assert_eq!(along[14..], [0, 0], "{along:?}");
    }
    // Beta's light is a diamond: (7, 0, 7) gets nothing of it. Here it is as near as it is.
    let (across, along) = (red(IVec3::new(7, 0, 7)), red(IVec3::X * 10));
    assert!(
        across.abs_diff(along) <= 2,
        "{across} across, {along} along"
    );
    // The torch's light is its own colour all the way.
    let near = cell(&bricks, torch + IVec3::X * 3);
    assert!(
        near[0] > near[1] && near[1] > near[2] && near[2] > 0,
        "{near:?}"
    );
    assert_eq!(near[3], 255);
}

#[test]
fn colours_mix_where_they_meet() {
    let mut world = World::new([(0, 0)]);
    let (red, blue) = (IVec3::new(4, 64, 8), IVec3::new(12, 64, 8));
    world.blocks.insert(red, (block::REDSTONE_TORCH_LIT, 5));
    world.blocks.insert(blue, (block::GLOWSTONE, 3));
    let bricks = world.lit();
    let between = cell(&bricks, IVec3::new(8, 64, 8));
    assert!(
        between[0] > 0 && between[1] == 0 && between[2] > 0,
        "{between:?}"
    );
    // Light adds up as light: two colours with red in both are redder than either.
    world.blocks.insert(blue, (block::TORCH, 5));
    let both = cell(&world.lit(), IVec3::new(8, 64, 8));
    world.blocks.remove(&red);
    let one = cell(&world.lit(), IVec3::new(8, 64, 8));
    assert!(both[0] > one[0] && both[1] == one[1], "{both:?}, {one:?}");
}

#[test]
fn a_slab_shows_the_light_above_it_and_lets_none_through() {
    let mut world = World::new([(0, 0)]);
    for x in 0..16 {
        for z in 0..16 {
            world.blocks.insert(IVec3::new(x, 64, z), (block::SLAB, 0));
        }
    }
    world.blocks.insert(IVec3::new(8, 66, 8), (block::TORCH, 5));
    let bricks = world.lit();
    let slab = cell(&bricks, IVec3::new(6, 64, 8));
    assert_eq!(slab, cell(&bricks, IVec3::new(6, 65, 8)));
    assert!(slab[0] > 0);
    assert_eq!(cell(&bricks, IVec3::new(8, 63, 8))[..3], [0; 3]);
}

#[test]
fn borders_are_the_neighbours_own_cells() {
    let mut random = JavaRandom::new(400);
    let world = random_world(&mut random, 40);
    let bricks = world.lit();
    let mut compared = 0;
    for ((key, section), brick) in &bricks {
        if key != &(0, 0) {
            continue;
        }
        let low = IVec3::new(0, i32::from(*section) * 16, 0);
        for x in -1..17 {
            for y in -1..17 {
                for z in -1..17 {
                    let at = low + IVec3::new(x, y, z);
                    if (0..128).contains(&at.y) {
                        let own = texel(brick, IVec3::new(x, y, z));
                        let other = cell(&bricks, at);
                        // A section without light has no brick to say its air is open.
                        if other[3] != 0 || own[..3] != [0; 3] {
                            assert_eq!(own, other, "{at}");
                            compared += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(compared > 4_000, "{compared}");
}

#[test]
fn what_light_does_not_depend_on_works_nothing_out_again() {
    let mut world = World::new((-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))));
    world.blocks.insert(IVec3::new(8, 64, 8), (block::TORCH, 5));
    world.blocks.insert(IVec3::new(3, 64, 3), (block::DIRT, 0));
    let mut field = world.field(world.chunks.clone().into_iter());
    let mut bricks = BTreeMap::new();
    assert_eq!(settle(&mut field, &mut bricks), 9 * SECTIONS, "each once");
    // Dirt to grass, other light, a torch on another wall: the light is what it was.
    world.blocks.insert(IVec3::new(3, 64, 3), (block::GRASS, 0));
    world.blocks.insert(IVec3::new(8, 64, 8), (block::TORCH, 3));
    let mut chunk = world.chunk((0, 0));
    Arc::make_mut(&mut chunk).block_light.inner.fill(0x77);
    field.set((0, 0), chunk);
    assert!(field.idle());
    // A block far from every light: looked at, and nothing to tell.
    world.blocks.insert(IVec3::new(3, 8, 3), (block::STONE, 0));
    field.set((0, 0), world.chunk((0, 0)));
    assert!(!field.idle());
    assert_eq!(settle(&mut field, &mut bricks), 0);
    // The torch gone, what it lit goes dark, and only that is told.
    world.blocks.remove(&IVec3::new(8, 64, 8));
    let lit = bricks.len();
    field.set((0, 0), world.chunk((0, 0)));
    assert_eq!(settle(&mut field, &mut bricks), lit);
    assert!(bricks.is_empty());
}

#[test]
fn the_worker_gives_what_the_field_does() {
    let mut random = JavaRandom::new(500);
    let world = random_world(&mut random, 24);
    let lamps = || {
        Lamps::new([
            ((block::TORCH, None), WARM),
            ((block::GLOWSTONE, None), [0.9, 0.9, 0.6]),
            ((block::REDSTONE_TORCH_LIT, None), RED),
            ((block::GLOWSTONE, Some(3)), [0., 0., 1.]),
        ])
    };
    let mut worker = Worker::new(lamps()).unwrap();
    // A world left behind: nothing of it may turn up in the next.
    worker.chunk((7, 7), Some(world.chunk((0, 0))));
    worker.restart(lamps());
    worker.centre((0, 0));
    for &key in &world.chunks {
        worker.chunk(key, Some(world.chunk(key)));
    }
    let expected = world.lit();
    let mut bricks = BTreeMap::new();
    let started = std::time::Instant::now();
    while bricks != expected {
        assert!(started.elapsed().as_secs() < 30, "the worker is not done");
        while let Some(done) = worker.next_done() {
            for (key, brick) in done.sections {
                assert!(key.0.0.abs() <= 1, "light of the world before: {key:?}");
                match brick {
                    Some(brick) => bricks.insert(key, brick),
                    None => bricks.remove(&key),
                };
            }
        }
        std::thread::yield_now();
    }
}

/// Run with `--release -- --ignored --nocapture glow_benchmark`.
#[test]
#[ignore = "timing"]
fn glow_benchmark() {
    for (name, lamp, every) in [
        ("torches", block::TORCH, 7),
        ("lava sea", block::LAVA_STILL, 1),
    ] {
        let mut world = World::new((-6..=6).flat_map(|x| (-6..=6).map(move |z| (x, z))));
        for x in -96..112_i32 {
            for z in -96..112_i32 {
                for y in 0..30 {
                    world.blocks.insert(IVec3::new(x, y, z), (block::STONE, 0));
                }
                if x % every == 0 && z % every == 0 {
                    world.blocks.insert(IVec3::new(x, 30, z), (lamp, 0));
                }
            }
        }
        let chunks: Vec<_> = world
            .chunks
            .iter()
            .map(|&key| (key, world.chunk(key)))
            .collect();
        let started = std::time::Instant::now();
        let mut field = Field::new(lamps());
        for (key, chunk) in &chunks {
            field.set(*key, chunk.clone());
        }
        let set = started.elapsed();
        let mut bricks = BTreeMap::new();
        settle(&mut field, &mut bricks);
        let all = started.elapsed() - set;
        // One torch placed in the middle of it.
        world.blocks.insert(IVec3::new(5, 40, 5), (block::TORCH, 5));
        let chunk = world.chunk((0, 0));
        let started = std::time::Instant::now();
        field.set((0, 0), chunk);
        settle(&mut field, &mut bricks);
        println!(
            "{name}: {:.1} us a chunk taken, {:.3} ms a column, {} bricks; an edit {:.2} ms",
            set.as_secs_f64() * 1e6 / chunks.len() as f64,
            all.as_secs_f64() * 1e3 / chunks.len() as f64,
            bricks.len(),
            started.elapsed().as_secs_f64() * 1e3,
        );
    }
}

#[test]
fn every_block_is_one_of_four_kinds_to_light() {
    let lamps = lamps();
    for id in 0..=255_u8 {
        let opacity = lighting::properties(id).opacity;
        let cost = COSTS[usize::from(lamps.kind[usize::from(id)])];
        assert_eq!(cost, opacity.clamp(1, CLOSED), "block {id}");
    }
}

#[test]
fn chunks_are_not_held_and_a_change_to_one_is_seen() {
    let mut field = Field::new(lamps());
    let mut chunk = Chunk::new();
    field.set((0, 0), Arc::clone(&chunk));
    settle(&mut field, &mut BTreeMap::new());
    assert_eq!(
        Arc::strong_count(&chunk),
        1,
        "the field keeps the chunk alive"
    );
    field.set((0, 0), Arc::clone(&chunk));
    assert!(field.idle(), "the same chunk");
    Arc::make_mut(&mut chunk).set_block(IVec3::new(5, 64, 5), block::TORCH, 5);
    field.set((0, 0), Arc::clone(&chunk));
    assert!(!field.idle(), "the torch was missed");
}

#[test]
fn a_game_that_takes_nothing_has_nothing_held_for_it() {
    // The game's window is down: it draws no frames and takes no light, but chunks change.
    let mut worker = Worker::new(Lamps::new([((block::TORCH, None), WARM)])).unwrap();
    let mut world = World::new((-5..=5).flat_map(|x| (-5..=5).map(move |z| (x, z))));
    for x in -5..=5 {
        for z in -5..=5 {
            world
                .blocks
                .insert(IVec3::new(x * 16 + 8, 64, z * 16 + 8), (block::TORCH, 5));
        }
    }
    let chunks: Vec<_> = world
        .chunks
        .iter()
        .map(|&key| (key, world.chunk(key)))
        .collect();
    let mut sent = Vec::new();
    for round in 0..30 {
        for (key, chunk) in &chunks {
            // Each round a new chunk, as a change makes one.
            let mut changed = Arc::clone(chunk);
            Arc::make_mut(&mut changed).set_block_light(IVec3::new(0, round, 0), 1);
            sent.push(Arc::downgrade(&changed));
            worker.chunk(*key, Some(changed));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // It has worked out all it may without the game taking any, and let go of every chunk
    // it was told of.
    let started = std::time::Instant::now();
    while sent.iter().any(|chunk| chunk.strong_count() > 0)
        || worker.waiting.load(Ordering::Acquire) < MOST_WAITING
    {
        assert!(started.elapsed().as_secs() < 20, "the worker holds on");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(worker.waiting.load(Ordering::Acquire), MOST_WAITING);
    // Taken again, the light comes, all of it.
    let mut lit = BTreeMap::new();
    let expected = world.lit();
    let started = std::time::Instant::now();
    while lit != expected {
        assert!(started.elapsed().as_secs() < 30, "the light did not come");
        while let Some(done) = worker.next_done() {
            for (key, brick) in done.sections {
                match brick {
                    Some(brick) => lit.insert(key, brick),
                    None => lit.remove(&key),
                };
            }
        }
        worker.centre((0, 0));
        std::thread::yield_now();
    }
}
