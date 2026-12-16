use super::*;

/// Empty chunks from -64 to 64 each way.
fn world() -> Terrain {
    let mut terrain = Terrain::empty();
    for x in -4..4 {
        for z in -4..4 {
            terrain.chunks.insert((x, z), Chunk::new());
        }
    }
    terrain
}

fn fill(terrain: &mut Terrain, min: [i32; 3], max: [i32; 3], id: u8, meta: u8) {
    for x in min[0]..=max[0] {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                terrain.set_remote_block(IVec3::new(x, y, z), id, meta);
            }
        }
    }
}

/// What the listener at `listener` hears of a sound at `source`.
fn hear(terrain: &Terrain, listener: DVec3, source: DVec3) -> Heard {
    let mut probe = Probe::default();
    probe.update(terrain, listener, 0.);
    probe.hear(terrain, source)
}

const LISTENER: DVec3 = DVec3::new(0.5, 65.5, 0.5);
const SOURCE: DVec3 = DVec3::new(10.5, 65.5, 0.5);

/// A wall across the line from `LISTENER` to `SOURCE`, far wider than any way round.
fn wall(id: u8, meta: u8, thick: i32) -> Heard {
    let mut terrain = world();
    fill(&mut terrain, [5, 40, -40], [4 + thick, 90, 40], id, meta);
    hear(&terrain, LISTENER, SOURCE)
}

#[test]
fn materials_differ_by_kind() {
    // Wool muffles most and rings least; stone is the measure; glass and leaves let more by.
    let [wool, stone, planks, glass, leaves] = [WOOL, STONE, WOOD, GLASS, LEAVES].map(material);
    assert_eq!(stone.absorption, 1.);
    assert!(wool.absorption > stone.absorption);
    assert!(stone.absorption > planks.absorption);
    assert!(planks.absorption > glass.absorption);
    assert!(glass.absorption > leaves.absorption && leaves.absorption > 0.);
    assert!(stone.reflection > planks.reflection && planks.reflection > wool.reflection);
    // Every block that can be stood on or swum in is something to sound.
    for id in [
        COBBLESTONE,
        DIRT,
        SAND,
        GRAVEL,
        LOG,
        SLAB,
        WOOD_DOOR,
        WATER_STILL,
        ICE,
    ] {
        assert!(material(id).absorption > 0., "{id}");
    }
    // What has no shape is nothing: sound goes by it as through air.
    for id in [AIR, TORCH, DANDELION, RAIL, REDSTONE, WALL_SIGN, LEVER, 200] {
        assert_eq!(material(id), Material::default(), "{id}");
    }
    // Shapes are looked up for what does not fill its cell.
    assert!(material(STONE).cube && material(GLASS).cube && material(WATER_STILL).cube);
    assert!(!material(SLAB).cube && !material(WOOD_DOOR).cube && !material(FENCE).cube);
}

#[test]
fn a_ray_is_walked_cell_by_cell() {
    let origin = DVec3::new(0.5, 0.25, -0.75);
    let direction = DVec3::new(1., 0.3, -0.2).normalize();
    let mut cells = Vec::new();
    walk(origin, direction, 10., |cell, enter, exit, axis| {
        cells.push((cell, enter, exit, axis));
        true
    });
    assert_eq!(cells[0].0, IVec3::new(0, 0, -1));
    assert_eq!(cells[0].1, 0.);
    assert_eq!(cells.last().unwrap().2, 10.);
    for pair in cells.windows(2) {
        let ((before, _, exit, _), (after, enter, left, axis)) = (pair[0], pair[1]);
        // One cell on, across the face named, where the last was left.
        let step = after - before;
        assert_eq!(step.abs().element_sum(), 1);
        assert_eq!(step[axis].abs(), 1);
        assert_eq!(exit, enter);
        assert!(left >= enter);
        // The middle of the stretch is in the cell.
        let middle = origin + direction * ((enter + left) / 2.);
        assert_eq!(middle.floor().as_ivec3(), after);
    }
    // It can be stopped.
    let mut count = 0;
    walk(origin, direction, 10., |_, _, _, _| {
        count += 1;
        count < 3
    });
    assert_eq!(count, 3);
    // Straight down an axis, from a cell's own edge.
    let mut down = Vec::new();
    walk(
        DVec3::new(0.5, 3., 0.5),
        DVec3::NEG_Y,
        2.5,
        |cell, _, _, _| {
            down.push(cell.y);
            true
        },
    );
    assert_eq!(down, [3, 2, 1, 0]);
}

#[test]
fn nothing_in_the_way_changes_nothing() {
    // In the open, and over flat ground.
    let mut terrain = world();
    for ground in [false, true] {
        if ground {
            fill(&mut terrain, [-40, 60, -40], [40, 63, 40], STONE, 0);
        }
        let heard = hear(&terrain, LISTENER, SOURCE);
        assert_eq!(heard.gain, 1.);
        assert_eq!(heard.cutoff, OPEN);
        assert_eq!(heard.from, SOURCE);
    }
    // A block's own sound is at its middle: the block itself is not in its way.
    let block = IVec3::new(3, 64, 0);
    terrain.set_remote_block(block, STONE, 0);
    let heard = hear(&terrain, LISTENER, block.as_dvec3() + 0.5);
    assert_eq!((heard.gain, heard.cutoff), (1., OPEN));
    // Nor are torches and flowers in anything's way.
    fill(&mut terrain, [5, 64, -3], [5, 67, 3], TORCH, 5);
    let heard = hear(&terrain, LISTENER, SOURCE);
    assert_eq!((heard.gain, heard.cutoff), (1., OPEN));
}

#[test]
fn a_wall_muffles_by_what_it_is_made_of() {
    let stone = wall(STONE, 0, 1);
    assert!(stone.gain < 0.8 && stone.gain > 0.3, "{stone:?}");
    assert!(stone.cutoff < 4000. && stone.cutoff > DULLEST, "{stone:?}");
    // Quieter and duller in step, from leaves to wool.
    let order = [
        wall(LEAVES, 0, 1),
        wall(GLASS, 0, 1),
        wall(WOOD, 0, 1),
        stone,
        wall(WOOL, 0, 1),
    ];
    for pair in order.windows(2) {
        assert!(pair[0].gain > pair[1].gain, "{pair:?}");
        assert!(pair[0].cutoff > pair[1].cutoff, "{pair:?}");
    }
    assert!(
        order[0].gain > 0.85 && order[0].cutoff > 8000.,
        "{:?}",
        order[0]
    );
    // And by how thick it is, down to next to nothing.
    let (two, six) = (wall(STONE, 0, 2), wall(STONE, 0, 6));
    assert!(two.gain < stone.gain && six.gain < two.gain);
    assert!(two.cutoff < stone.cutoff);
    assert!(six.gain < 0.1 && six.cutoff == DULLEST, "{six:?}");
    // It comes from where it is: a wall has no way round.
    assert!(stone.from.distance(SOURCE) < 0.5, "{stone:?}");
}

#[test]
fn shapes_are_in_the_way_only_where_they_are() {
    // A wall of lower slabs: over their tops nothing is in the way, through them there is.
    let mut terrain = world();
    fill(&mut terrain, [5, 40, -40], [5, 90, 40], SLAB, 0);
    let at = |height: f64| {
        hear(
            &terrain,
            DVec3::new(0.5, height, 0.5),
            DVec3::new(10.5, height, 0.5),
        )
    };
    assert_eq!(at(65.75).gain, 1.);
    let through = at(65.25);
    assert!(through.gain < 1. && through.cutoff < OPEN, "{through:?}");
    // And less than a whole wall would: there is a way over each slab.
    assert!(through.gain > wall(STONE, 0, 1).gain, "{through:?}");
    // A fence hardly muffles at all.
    let fence = wall(FENCE, 0, 1);
    assert!(fence.gain > 0.9 && fence.gain < 1., "{fence:?}");
}

#[test]
fn a_gap_in_the_wall_lets_sound_round() {
    // A stone wall with a doorway well off the straight line, and ground to throw sound
    // back on both sides of it.
    let mut terrain = world();
    fill(&mut terrain, [-40, 60, -40], [40, 63, 40], STONE, 0);
    fill(&mut terrain, [5, 64, -40], [6, 90, 40], STONE, 0);
    let shut = hear(&terrain, LISTENER, SOURCE);
    fill(&mut terrain, [5, 64, 4], [6, 65, 5], AIR, 0);
    let ajar = hear(&terrain, LISTENER, SOURCE);
    assert!(ajar.gain > shut.gain + 0.1, "{ajar:?} {shut:?}");
    assert!(ajar.cutoff > shut.cutoff * 1.5, "{ajar:?} {shut:?}");
    // Still not as clear as with no wall, and it comes from the doorway's side.
    assert!(ajar.gain < 1. && ajar.cutoff < OPEN);
    assert!(shut.from.z - LISTENER.z < 0.5, "{shut:?}");
    assert!(ajar.from.z - LISTENER.z > 1., "{ajar:?}");
    // As far off as the sound is.
    let distance = SOURCE.distance(LISTENER);
    assert!((ajar.from.distance(LISTENER) - distance).abs() < 1e-6);
}

#[test]
fn sound_comes_along_a_tunnel_and_round_its_bend() {
    // Solid stone with a tunnel one wide and two high: 12 blocks east, then 8 south.
    let mut terrain = world();
    fill(&mut terrain, [-6, 58, -6], [20, 72, 16], STONE, 0);
    fill(&mut terrain, [0, 64, 0], [12, 65, 0], AIR, 0);
    fill(&mut terrain, [12, 64, 0], [12, 65, 8], AIR, 0);
    let listener = DVec3::new(2.5, 65.6, 0.5);
    let source = DVec3::new(12.5, 64.5, 6.5);
    let round = hear(&terrain, listener, source);
    // Heard, if not as in the open, and from along the tunnel, not through the rock.
    assert!(round.gain > 0.4 && round.gain < 1., "{round:?}");
    assert!(round.cutoff > 1000. && round.cutoff < OPEN, "{round:?}");
    let toward = (round.from - listener).normalize();
    assert!(toward.x > 0.9, "{toward:?}");
    // With the bend filled in there is only the rock.
    fill(&mut terrain, [12, 64, 2], [12, 65, 3], STONE, 0);
    let blocked = hear(&terrain, listener, source);
    assert!(blocked.gain < round.gain * 0.6, "{blocked:?} {round:?}");
    assert!(blocked.cutoff < round.cutoff * 0.5, "{blocked:?} {round:?}");
    // Along the straight part nothing is in the way at all.
    let ahead = hear(&terrain, listener, DVec3::new(10.5, 64.5, 0.5));
    assert_eq!((ahead.gain, ahead.cutoff), (1., OPEN));
}

/// The listener in the middle of a room whose inside is `size` blocks each way.
fn room_of(id: u8, size: i32) -> Room {
    let mut terrain = world();
    fill(&mut terrain, [-1, 63, -1], [size, 64 + size, size], id, 0);
    fill(
        &mut terrain,
        [0, 64, 0],
        [size - 1, 63 + size, size - 1],
        AIR,
        0,
    );
    let middle = f64::from(size) / 2.;
    let mut probe = Probe::default();
    probe.update(&terrain, DVec3::new(middle, 64. + middle, middle), 0.);
    probe.room()
}

#[test]
fn a_room_rings_by_its_size_and_its_walls() {
    let (stone, wood, wool) = (room_of(STONE, 5), room_of(WOOD, 5), room_of(WOOL, 5));
    // Stone rings loudest and longest; wool is dead.
    assert!(
        stone.wet > wood.wet && wood.wet > wool.wet,
        "{stone:?} {wood:?} {wool:?}"
    );
    assert!(stone.decay > wood.decay && wood.decay > wool.decay);
    assert!(
        stone.wet > 0.2 && stone.decay > 0.3 && stone.decay < 1.5,
        "{stone:?}"
    );
    assert!(wool.wet < 0.03 && wool.decay < 0.15, "{wool:?}");
    // A cavern rings longer than a cell, and its echoes come later.
    let cavern = room_of(STONE, 24);
    assert!(cavern.decay > stone.decay * 2., "{cavern:?} {stone:?}");
    assert!(cavern.size > stone.size * 2.);
    // The open does not ring: over flat grass, and with nothing there at all.
    let mut terrain = world();
    let mut probe = Probe::default();
    probe.update(&terrain, LISTENER, 0.);
    assert!(probe.room().wet < 0.001, "{:?}", probe.room());
    fill(&mut terrain, [-60, 60, -60], [60, 63, 60], GRASS, 0);
    probe.update(&terrain, LISTENER, 0.);
    let field = probe.room();
    assert!(field.wet < 0.05 && field.decay < 0.5, "{field:?}");
    // Before anything is traced there is nothing to ring.
    assert_eq!(Probe::default().room(), Room::NONE);
}

#[test]
fn the_room_is_traced_a_few_rays_at_a_time() {
    // Standing still, walking a few rays again changes nothing.
    let mut terrain = world();
    fill(&mut terrain, [-1, 63, -1], [6, 70, 6], STONE, 0);
    fill(&mut terrain, [0, 64, 0], [5, 69, 5], AIR, 0);
    let listener = DVec3::new(3., 66., 3.);
    let mut probe = Probe::default();
    probe.update(&terrain, listener, 0.);
    let first = probe.room();
    for _ in 0..20 {
        probe.update(&terrain, listener, 0.016);
    }
    assert!((probe.room().wet - first.wet).abs() < 1e-5);
    assert!((probe.room().decay - first.decay).abs() < 1e-4);
    // With a wall gone it takes every ray's turn, and some time, for the room to open.
    fill(&mut terrain, [6, 64, 0], [6, 69, 5], AIR, 0);
    probe.update(&terrain, listener, 0.016);
    let soon = probe.room();
    assert!(
        soon.wet <= first.wet && soon.wet > first.wet * 0.8,
        "{soon:?} {first:?}"
    );
    for _ in 0..120 {
        probe.update(&terrain, listener, 0.016);
    }
    let later = probe.room();
    assert!(later.wet < first.wet * 0.8, "{later:?} {first:?}");
    let mut fresh = Probe::default();
    fresh.update(&terrain, listener, 0.);
    assert!((later.wet - fresh.room().wet).abs() < 0.01);
    // A jump walks them all at once.
    let outside = DVec3::new(30., 66., 30.);
    probe.update(&terrain, outside, 0.016);
    let mut there = Probe::default();
    there.update(&terrain, outside, 0.);
    assert_eq!(probe.room(), there.room());
}

#[test]
fn water_muffles_what_is_heard_from_under_it() {
    let mut terrain = world();
    fill(&mut terrain, [-20, 50, -20], [20, 59, 20], STONE, 0);
    fill(&mut terrain, [-20, 60, -20], [20, 69, 20], WATER_STILL, 0);
    let under = DVec3::new(0.5, 65.5, 0.5);
    // Both in the water: dull, but it carries.
    let beside = hear(&terrain, under, DVec3::new(6.5, 65.5, 0.5));
    assert!(
        beside.cutoff <= 1200. && beside.gain > 0.4 && beside.gain < 1.,
        "{beside:?}"
    );
    // From above the surface less comes through.
    let above = hear(&terrain, under, DVec3::new(0.5, 72.5, 0.5));
    assert!(above.gain < beside.gain, "{above:?} {beside:?}");
    // And out of the water a sound in it is muffled too.
    let dry = hear(&terrain, DVec3::new(0.5, 72.5, 0.5), under);
    assert!(dry.gain < 0.8 && dry.cutoff < OPEN, "{dry:?}");
}

/// Feet in the water and head out of it, a splash is as clear as any sound in the open.
#[test]
fn a_splash_is_heard_from_the_surface() {
    let mut terrain = world();
    fill(&mut terrain, [-20, 50, -20], [20, 59, 20], STONE, 0);
    fill(&mut terrain, [-20, 60, -20], [20, 60, 20], WATER_STILL, 0);
    let (feet, head) = (DVec3::new(0.5, 60., 0.5), DVec3::new(0.5, 61.62, 0.5));
    let muffled = hear(&terrain, head, feet);
    let splash = hear(&terrain, head, surface(&terrain, feet));
    assert!(muffled.cutoff < OPEN, "{muffled:?}");
    assert!(splash.gain == 1. && splash.cutoff == OPEN, "{splash:?}");
    // Someone else's, across the water.
    let across = surface(&terrain, DVec3::new(9.5, 60.2, 0.5));
    let splash = hear(&terrain, head, across);
    assert!(splash.gain == 1. && splash.cutoff == OPEN, "{splash:?}");
    // Under the water it is dull.
    let under = hear(&terrain, DVec3::new(0.5, 60.5, 0.5), feet);
    assert!(under.cutoff <= 1200., "{under:?}");
    // A dry place, and one under a lid, stay where they are.
    assert_eq!(surface(&terrain, head), head);
    fill(&mut terrain, [0, 61, 0], [0, 61, 0], STONE, 0);
    assert_eq!(surface(&terrain, feet), feet);
}

#[test]
fn a_head_over_shallow_water_is_not_under_it() {
    let at = |y| DVec3::new(0.5, y, 0.5);
    assert!(under((WATER_STILL, 0), at(60.95)));
    assert!(under((WATER_MOVING, 8), at(60.95)));
    assert!(!under((WATER_MOVING, 4), at(60.6)));
    assert!(under((WATER_MOVING, 4), at(60.5)));
    assert!(!under((AIR, 0), at(60.)));
}

#[test]
fn a_far_sound_is_more_ringing_than_sound() {
    let mut terrain = world();
    fill(&mut terrain, [-1, 63, -1], [30, 76, 30], STONE, 0);
    fill(&mut terrain, [0, 64, 0], [29, 75, 29], AIR, 0);
    let listener = DVec3::new(4.5, 66.5, 4.5);
    let near = hear(&terrain, listener, DVec3::new(5.5, 66.5, 4.5));
    let far = hear(&terrain, listener, DVec3::new(20.5, 66.5, 4.5));
    assert!(far.wet > near.wet && near.wet > 0., "{far:?} {near:?}");
    assert_eq!(far.decay, near.decay);
}

/// How long the tracing takes, to be read with `--nocapture`: it runs on the game's thread.
#[test]
fn tracing_is_cheap() {
    // A cave of sorts: rock with a few halls and tunnels through it.
    let mut terrain = world();
    fill(&mut terrain, [-40, 40, -40], [40, 90, 40], STONE, 0);
    fill(&mut terrain, [-6, 64, -6], [6, 70, 6], AIR, 0);
    fill(&mut terrain, [6, 64, 0], [30, 65, 0], AIR, 0);
    fill(&mut terrain, [-3, 64, 6], [-3, 66, 30], AIR, 0);
    fill(&mut terrain, [14, 64, -12], [22, 68, -4], AIR, 0);
    let listener = DVec3::new(0.5, 65.6, 0.5);
    let mut probe = Probe::default();
    let started = std::time::Instant::now();
    probe.update(&terrain, listener, 0.);
    let all = started.elapsed();
    let started = std::time::Instant::now();
    for _ in 0..1000 {
        probe.update(&terrain, listener, 0.016);
    }
    let some = started.elapsed() / 1000;
    // One sound in plain view, one round a bend, one in another hall with no way to it.
    let sources = [
        DVec3::new(4.5, 64.5, 3.5),
        DVec3::new(-2.5, 64.5, 12.5),
        DVec3::new(18.5, 64.5, -8.5),
    ];
    let mut each = Vec::new();
    for source in sources {
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(probe.hear(&terrain, source));
        }
        each.push(started.elapsed() / 1000);
    }
    println!("every ray {all:?}, a frame's rays {some:?}, a sound: clear, round, sealed {each:?}");
    // Generous: an unoptimized build on a busy machine must still pass.
    assert!(some.as_micros() < 2000 && each.iter().all(|time| time.as_micros() < 5000));
}

/// A stone wall with a doorway two high, off the straight line, filled with `id`: its lower
/// block with `meta` and its upper with `top`.
fn doorway(id: u8, meta: u8, top: u8) -> Heard {
    let mut terrain = world();
    fill(&mut terrain, [-40, 60, -40], [40, 63, 40], STONE, 0);
    fill(&mut terrain, [5, 64, -40], [5, 90, 40], STONE, 0);
    terrain.set_remote_block(IVec3::new(5, 64, 4), id, meta);
    terrain.set_remote_block(IVec3::new(5, 65, 4), id, top);
    hear(&terrain, LISTENER, SOURCE)
}

#[test]
fn what_fills_a_doorway_decides_what_comes_through_it() {
    let (open, shut) = (doorway(AIR, 0, 0), doorway(STONE, 0, 0));
    assert!(open.gain > shut.gain + 0.1, "{open:?} {shut:?}");
    // Glass shuts it as stone does; torches and a fence do not, and leaves hardly.
    assert_eq!(doorway(GLASS, 0, 0).gain, shut.gain);
    assert_eq!(doorway(TORCH, 5, 5).gain, open.gain);
    assert!(doorway(FENCE, 0, 0).gain > shut.gain + 0.1);
    let leaves = doorway(LEAVES, 0, 0);
    assert!(
        leaves.gain > shut.gain + 0.05 && leaves.gain < open.gain,
        "{leaves:?}"
    );
    // A door shuts it one way and not the other, whichever way it is hung.
    for facing in 0..4 {
        let (a, b) = (
            doorway(WOOD_DOOR, facing, facing | 8),
            doorway(WOOD_DOOR, facing | 4, facing | 12),
        );
        let (shut_door, open_door) = if a.gain < b.gain { (a, b) } else { (b, a) };
        assert_eq!(shut_door.gain, shut.gain, "facing {facing}");
        assert!(
            open_door.gain > shut.gain + 0.1,
            "facing {facing}: {open_door:?}"
        );
    }
}

#[test]
fn a_way_round_is_pulled_straight() {
    // A pillar in the open: the way past it is hardly longer than the straight line, and
    // the sound hardly muffled; and it still comes from near enough where it is.
    let mut terrain = world();
    fill(&mut terrain, [-40, 60, -40], [40, 63, 40], STONE, 0);
    fill(&mut terrain, [5, 64, 0], [5, 70, 0], STONE, 0);
    let heard = hear(&terrain, LISTENER, SOURCE);
    assert!(heard.gain > 0.85 && heard.gain < 1., "{heard:?}");
    assert!(heard.from.distance(SOURCE) < 3., "{heard:?}");
    // No way is found through a wall with none: it is given up on, not searched for ever.
    let shut = wall(STONE, 0, 1);
    assert!(shut.gain < 0.7);
    // Too far apart for a way to be looked for at all.
    let far = hear(&terrain, LISTENER, LISTENER + DVec3::X * 40.);
    assert!(far.gain < 1.);
}

/// A walk in steps of a twentieth of a block: how loud, in decibels, and how dull, in
/// octaves, a sound is heard at each.
fn walk_by(
    terrain: &Terrain,
    from: DVec3,
    along: DVec3,
    blocks: f64,
    source: DVec3,
) -> Vec<(f32, f32)> {
    let mut probe = Probe::default();
    probe.update(terrain, from, 0.);
    (0..=(blocks * 20.) as usize)
        .map(|step| {
            let listener = from + along * (step as f64 / 20.);
            probe.update(terrain, listener, 0.);
            let heard = probe.hear(terrain, source);
            (20. * heard.gain.log10(), heard.cutoff.log2())
        })
        .collect()
}

/// The most a walk changes from one step to the next, and from its first to its last.
fn changes(walk: &[(f32, f32)]) -> [(f32, f32); 2] {
    let most = walk.windows(2).fold((0_f32, 0_f32), |most, pair| {
        (
            most.0.max((pair[1].0 - pair[0].0).abs()),
            most.1.max((pair[1].1 - pair[0].1).abs()),
        )
    });
    let (first, last) = (walk[0], walk[walk.len() - 1]);
    [most, ((last.0 - first.0).abs(), (last.1 - first.1).abs())]
}

/// Out of a sound's sight behind the corner of a long wall, and in under a roof it is on.
fn walks() -> [Vec<(f32, f32)>; 2] {
    let mut corner = world();
    fill(&mut corner, [-40, 60, -40], [40, 63, 40], GRASS, 0);
    fill(&mut corner, [5, 64, -30], [5, 75, 0], STONE, 0);
    let mut roof = world();
    fill(&mut roof, [-40, 60, -40], [40, 63, 40], GRASS, 0);
    fill(&mut roof, [0, 68, -12], [20, 68, 12], WOOD, 0);
    [
        walk_by(
            &corner,
            DVec3::new(0.5, 65.6, 6.),
            DVec3::NEG_Z,
            10.,
            DVec3::new(10.5, 65.2, 0.5),
        ),
        walk_by(
            &roof,
            DVec3::new(-9., 65.6, 0.5),
            DVec3::X,
            14.,
            DVec3::new(1.5, 69.1, 1.2),
        ),
    ]
}

#[test]
fn sounds_are_muffled_by_degrees() {
    for (name, walk) in ["corner", "roof"].into_iter().zip(walks()) {
        let [step, all] = changes(&walk);
        // Out of view it is quieter and duller, and gets there without a jump.
        assert!(all.0 > 1.5 && all.1 > 1., "{name}: {all:?}");
        assert!(step.0 < 0.7 && step.1 < 0.5, "{name}: {step:?}");
    }
}

/// How rain is heard, by band, from a walk in under the middle of a wide roof of `id`.
fn rain_walk(id: u8) -> Vec<[f32; BANDS]> {
    let mut terrain = world();
    fill(&mut terrain, [-60, 60, -60], [60, 63, 60], GRASS, 0);
    fill(&mut terrain, [0, 67, -12], [24, 67, 12], id, 0);
    let mut survey = Survey::default();
    (0..=180)
        .map(|step| {
            let listener = DVec3::new(-6. + f64::from(step) / 10., 65.6, 0.5);
            let view = View::new(&terrain, listener);
            survey.take(&view, listener);
            survey.rain(&view)
        })
        .collect()
}

#[test]
fn rain_is_heard_through_each_roof_as_it_is() {
    let decibels = |loud: f32| 20. * loud.max(1e-4).log10();
    let under = [WOOD, GLASS, STONE, LEAVES, WOOL].map(|id| {
        let walk = rain_walk(id);
        // In the open it is rain on grass, which is what all rain is measured by.
        for band in walk[0] {
            assert!(decibels(band).abs() < 1.5, "{id}: {:?}", walk[0]);
        }
        // Nowhere on the way in, in steps of a tenth of a block, is there a jump.
        for pair in walk.windows(2) {
            let step = (decibels(pair[1][1]) - decibels(pair[0][1])).abs();
            assert!(step < 1., "{id}: {step} dB, {pair:?}");
        }
        walk[walk.len() - 1]
    });
    println!("under boards, glass, stone, leaves, wool: {under:.2?}");
    let [wood, glass, stone, leaves, wool] = under;
    let bright = |heard: [f32; BANDS]| heard[2] / heard[0];
    // Boards drum, dull; panes patter, bright; stone and wool keep the most out.
    assert!(bright(glass) > 1.1 * bright(wood), "{glass:?} {wood:?}");
    assert!(wood[0] > stone[0] && glass[1] > stone[1]);
    assert!(wool[1] < stone[1] && wool[1] < leaves[1]);
    assert!(leaves[1] > stone[1]);
}

#[test]
fn rain_is_muffled_indoors_and_comes_in_at_the_door() {
    let heard = |id: u8, open: bool| {
        let mut terrain = world();
        fill(&mut terrain, [-60, 60, -60], [60, 63, 60], GRASS, 0);
        fill(&mut terrain, [0, 64, 0], [8, 68, 8], id, 0);
        fill(&mut terrain, [1, 64, 1], [7, 67, 7], AIR, 0);
        if open {
            fill(&mut terrain, [0, 64, 4], [0, 65, 4], AIR, 0);
        }
        let listener = DVec3::new(4.5, 65.6, 4.5);
        let view = View::new(&terrain, listener);
        let mut survey = Survey::default();
        survey.take(&view, listener);
        survey.rain(&view)
    };
    let shut = [WOOD, GLASS, STONE, WOOL].map(|id| heard(id, false));
    println!("in a house of boards, glass, stone, wool: {shut:.2?}");
    let [wood, glass, stone, wool] = shut;
    assert!(stone[1] < 0.5 && wool[1] < stone[1]);
    assert!(stone[1] < wood[1] && wood[1] < glass[1]);
    // What comes through is duller than what comes in.
    assert!(stone[2] / stone[0] < 0.6, "{stone:?}");
    let ajar = heard(STONE, true);
    assert!(
        ajar[1] > stone[1] && ajar[2] > stone[2],
        "{ajar:?} {stone:?}"
    );
}

#[test]
fn rain_is_heard_from_under_water_and_dull() {
    let heard = |eye: f64, roofed: bool| {
        let mut terrain = world();
        fill(&mut terrain, [-60, 50, -60], [60, 63, 60], SAND, 0);
        fill(&mut terrain, [-30, 54, -30], [30, 62, 30], WATER_STILL, 0);
        fill(&mut terrain, [-30, 63, -30], [30, 63, 30], AIR, 0);
        if roofed {
            fill(&mut terrain, [-60, 66, -60], [60, 68, 60], STONE, 0);
        }
        let listener = DVec3::new(0.5, eye, 0.5);
        let view = View::new(&terrain, listener);
        let mut survey = Survey::default();
        survey.take(&view, listener);
        survey.rain(&view)
    };
    let (over, under, deep) = (heard(64.6, false), heard(62.2, false), heard(56., false));
    println!("over water {over:.2?}, under {under:.2?}, deep {deep:.2?}");
    for under in [under, deep] {
        // It is there, quieter than above, and its highs are all but gone.
        assert!(under[0] > 0.3 && under[0] < over[0], "{under:?}");
        assert!(under[1] > 0.05 && under[1] < 0.35 * over[1], "{under:?}");
        assert!(under[2] < 0.05 * over[2], "{under:?}");
    }
    // Not where a roof keeps it off the water.
    assert!(heard(62.2, true)[0] < 0.1, "{:?}", heard(62.2, true));
}

#[test]
fn rain_is_not_heard_deep_underground() {
    let mut terrain = world();
    fill(&mut terrain, [-60, 30, -60], [60, 63, 60], STONE, 0);
    fill(&mut terrain, [0, 40, 0], [6, 44, 6], AIR, 0);
    let listener = DVec3::new(3.5, 42., 3.5);
    let view = View::new(&terrain, listener);
    let mut survey = Survey::default();
    survey.take(&view, listener);
    assert_eq!(survey.rain(&view), [0.; BANDS]);
}

/// The player's muffling: none of it, twice of it, and at 1 what it was.
#[test]
fn muffling_is_as_strong_as_the_player_has_it() {
    let heard = Heard {
        gain: 0.5,
        cutoff: 5000.,
        tone: [1.2, 1., 0.8],
        clear: 0.5,
        from: DVec3::ONE,
        wet: 0.1,
        decay: 2.,
    };
    let of = |muffling| {
        Tuning {
            muffling,
            ..Tuning::default()
        }
        .of(heard)
    };
    let (none, same, twice) = (of(0.), of(1.), of(2.));
    assert_eq!((none.gain, none.clear, none.cutoff), (1., 1., OPEN));
    assert_eq!(none.tone, [1.; BANDS]);
    assert!((same.cutoff - heard.cutoff).abs() < 0.01 && same.gain == heard.gain);
    assert!((twice.gain - 0.25).abs() < 1e-6 && (twice.cutoff - 1250.).abs() < 0.1);
}
