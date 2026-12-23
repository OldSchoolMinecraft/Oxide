//! The entity indexes against the scan of every entity they stand in for.
use super::*;

fn at(x: f64, z: f64) -> DVec3 {
    DVec3::new(x, 64., z)
}

/// A falling block: solid, a block across.
fn sand(x: f64, z: f64) -> Entity {
    Entity::falling(at(x, z), block::SAND, 0)
}

fn arrow(x: f64, z: f64) -> Entity {
    Entity::loose_arrow(at(x, z), 0)
}

fn cobble(x: f64, z: f64) -> Entity {
    let stack = ItemStack {
        id: 4,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    Entity::item(
        at(x, z),
        stack,
        Some(DVec3::ZERO),
        0,
        &mut JavaRandom::new(1),
        0,
    )
}

/// A column of the world from one corner to the other.
fn column(x: (f64, f64), z: (f64, f64)) -> BoundingBox {
    BoundingBox {
        min: DVec3::new(x.0, 0., z.0),
        max: DVec3::new(x.1, 128., z.1),
    }
}

/// What a scan of every entity finds touching `area`, as the callers used to look.
fn scan(map: &EntityMap, area: BoundingBox, holds: fn(&Kind) -> bool) -> Vec<i32> {
    map.iter()
        .filter(|(_, e)| holds(&e.kind) && e.bounds().intersects(area))
        .map(|(&id, _)| id)
        .collect()
}

/// What the callers find now: the index's candidates, each asked whether it touches.
fn touching(map: &EntityMap, area: BoundingBox, items: bool) -> Vec<i32> {
    let mut found = Vec::new();
    if items {
        map.dropped_near(area, &mut found);
    } else {
        map.solid_near(area, &mut found);
    }
    assert!(found.is_sorted(), "candidates come in ID order");
    found.retain(|id| map[id].bounds().intersects(area));
    found
}

fn agrees(map: &EntityMap, area: BoundingBox) {
    assert_eq!(touching(map, area, false), scan(map, area, solid));
    assert_eq!(touching(map, area, true), scan(map, area, dropped));
}

#[test]
fn finds_only_what_is_near_and_of_its_sort() {
    let mut map = EntityMap::default();
    map.insert(5, sand(1.5, 1.5));
    map.insert(2, sand(2.5, 1.5));
    map.insert(9, sand(100.5, 100.5));
    map.insert(3, arrow(1.5, 1.5));
    map.insert(4, cobble(1.5, 1.5));
    map.insert(7, cobble(101., 100.5));
    let here = column((1., 3.), (1., 2.));
    let mut found = Vec::new();
    map.solid_near(here, &mut found);
    // In ID order, without the arrow, the item or the sand a hundred blocks off.
    assert_eq!(found, [2, 5]);
    map.dropped_near(here, &mut found);
    assert_eq!(found, [4]);
    // What was in `found` is not kept.
    map.solid_near(column((90., 110.), (90., 110.)), &mut found);
    assert_eq!(found, [9]);
    // A search wider than the cells are walked for takes every entity of the sort.
    let world = column((-500., 500.), (-500., 500.));
    map.solid_near(world, &mut found);
    assert_eq!(found, [2, 5, 9]);
    map.dropped_near(world, &mut found);
    assert_eq!(found, [4, 7]);
    // Told to, every search does.
    map.search_everything();
    map.solid_near(here, &mut found);
    assert_eq!(found, [2, 5, 9]);
    agrees(&map, here);
}

#[test]
fn follows_every_way_an_entity_changes() {
    let mut map = EntityMap::default();
    let home = column((0., 4.), (0., 4.));
    let away = column((40., 44.), (40., 44.));
    for id in 1..=6 {
        map.insert(id, sand(1.5, 1.5));
    }
    assert_eq!(touching(&map, home, false), [1, 2, 3, 4, 5, 6]);
    assert!(touching(&map, away, false).is_empty());
    // Handed out and moved.
    map.get_mut(&1).unwrap().position = at(41.5, 41.5);
    assert_eq!(touching(&map, away, false), [1]);
    assert_eq!(touching(&map, home, false), [2, 3, 4, 5, 6]);
    // Handed out only when wanted.
    assert!(map.get_mut_if(2, |e| e.dead).is_none());
    map.get_mut_if(2, |e| !e.dead).unwrap().position = at(42.5, 41.5);
    assert_eq!(touching(&map, away, false), [1, 2]);
    // Taken out, changed and put back, as an entity is for its own tick.
    let mut taken = map.remove(&3).unwrap();
    assert_eq!(touching(&map, home, false), [4, 5, 6]);
    taken.position = at(43.5, 41.5);
    map.insert(3, taken);
    assert_eq!(touching(&map, away, false), [1, 2, 3]);
    // Every one at once.
    for entity in map.values_mut() {
        entity.position.x += 1000.;
    }
    assert!(touching(&map, home, false).is_empty());
    assert_eq!(
        touching(&map, column((1000., 1004.), (0., 4.)), false),
        [4, 5, 6]
    );
    for (_, entity) in map.iter_mut() {
        entity.position.x -= 1000.;
    }
    for (&id, entity) in &mut map {
        if id == 6 {
            entity.position = at(41.5, 43.5);
        }
    }
    assert_eq!(touching(&map, home, false), [4, 5]);
    assert_eq!(touching(&map, away, false), [1, 2, 3, 6]);
    map.retain(|&id, _| id != 4);
    assert_eq!(touching(&map, home, false), [5]);
    // One sort in another's place under the same ID.
    map.insert(5, cobble(1.5, 1.5));
    assert!(touching(&map, home, false).is_empty());
    assert_eq!(touching(&map, home, true), [5]);
    map.insert(5, sand(1.5, 1.5));
    assert_eq!(touching(&map, home, false), [5]);
    assert!(touching(&map, home, true).is_empty());
    map.clear();
    assert!(touching(&map, away, false).is_empty());
    assert!(map.is_empty());
    // Dead entities stay findable: whether one counts is the caller's to say.
    map.insert(1, sand(1.5, 1.5));
    map.get_mut(&1).unwrap().dead = true;
    assert_eq!(touching(&map, home, false), [1]);
}

#[test]
fn many_changes_between_searches() {
    // More entities changed than the index keeps track of one by one: it is built anew.
    let mut map = EntityMap::default();
    for id in 0..(STALE as i32 + 500) {
        map.insert(id, sand(f64::from(id % 50) + 0.5, 0.5));
    }
    for id in 0..(STALE as i32 + 500) {
        map.get_mut(&id).unwrap().position.z = 200.5;
    }
    assert!(touching(&map, column((0., 50.), (0., 1.)), false).is_empty());
    // One in fifty stands in the first block of the row.
    let moved = touching(&map, column((0., 1.), (200., 201.)), false);
    assert_eq!(moved.len(), (STALE + 500).div_ceil(50));
    assert_eq!(moved, scan(&map, column((0., 1.), (200., 201.)), solid));
    // One entity changed again and again waits to be filed once.
    for _ in 0..3 * STALE {
        map.get_mut(&7).unwrap().position.z = 300.5;
    }
    assert_eq!(touching(&map, column((7., 8.), (300., 301.)), false), [7]);
}

#[test]
fn revision_counts_changes_and_not_reads() {
    let mut map = EntityMap::default();
    let mut last = map.revision();
    let mut changed = |map: &EntityMap, what: &str, expected: bool| {
        assert_eq!(map.revision() != last, expected, "{what}");
        last = map.revision();
    };
    map.insert(1, sand(0.5, 0.5));
    changed(&map, "insert", true);
    map.insert(2, arrow(0.5, 0.5));
    changed(&map, "insert", true);
    let mut found = Vec::new();
    map.solid_near(column((0., 1.), (0., 1.)), &mut found);
    map.dropped_near(column((0., 1.), (0., 1.)), &mut found);
    let _ = (map.get(&1), map.len(), map.values().count(), map[&2].dead);
    changed(&map, "reads and searches", false);
    map.get_mut(&2);
    changed(&map, "get_mut", true);
    map.get_mut(&99);
    changed(&map, "get_mut of nothing", false);
    map.get_mut_if(1, |_| false);
    changed(&map, "get_mut_if, unwanted", false);
    map.get_mut_if(1, |_| true);
    changed(&map, "get_mut_if", true);
    let _ = map.values_mut();
    changed(&map, "values_mut", true);
    let _ = map.iter_mut();
    changed(&map, "iter_mut", true);
    map.retain(|_, _| true);
    changed(&map, "retain", true);
    map.remove(&99);
    changed(&map, "remove of nothing", false);
    map.remove(&1);
    changed(&map, "remove", true);
    map.clear();
    changed(&map, "clear", true);
}

#[test]
fn random_changes_agree_with_a_scan() {
    let mut state = 0x0B7E_1A73_u64;
    let mut roll = |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    // Mostly in a field 48 blocks across, where they share cells; now and then far off, at
    // the edge of what a coordinate holds, or nowhere at all.
    fn place(roll: &mut dyn FnMut(u64) -> u64) -> (f64, f64) {
        let mut spot = || match roll(60) {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => -1e300,
            3 => 3e9,
            4 => -40_000.25,
            _ => roll(4800) as f64 / 100. - 24.,
        };
        (spot(), spot())
    }
    let mut map = EntityMap::default();
    let mut next = 0;
    for step in 0..4000 {
        match roll(10) {
            0..=3 => {
                let (x, z) = place(&mut roll);
                let entity = match roll(5) {
                    0 | 1 => sand(x, z),
                    2 => Entity::boat(at(x, z), 0),
                    3 => arrow(x, z),
                    _ => cobble(x, z),
                };
                map.insert(next, entity);
                next += 1;
            }
            4..=6 if next > 0 => {
                let id = roll(next as u64) as i32;
                let (x, z) = place(&mut roll);
                if let Some(entity) = map.get_mut(&id) {
                    entity.position = at(x, z);
                }
            }
            7 if next > 0 => {
                map.remove(&(roll(next as u64) as i32));
            }
            8 if step % 50 == 0 => {
                for entity in map.values_mut() {
                    entity.position.x += 0.75;
                }
            }
            9 if step % 400 == 0 => map.retain(|id, _| id % 3 != 0),
            _ => {}
        }
        let (x, z) = place(&mut roll);
        let reach = [0.3, 2., 9., 70.][roll(4) as usize];
        let area = column((x - reach, x + reach), (z - reach, z + reach));
        agrees(&map, area);
        // And a box turned inside out, which `intersects` still answers for.
        if step % 97 == 0 {
            agrees(&map, column((x + reach, x - reach), (z + reach, z - reach)));
        }
    }
    assert!(map.len() > 100, "the field filled up");
}
