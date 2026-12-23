//! That every option does something. Each option Oxide says it can do has a line here: the
//! two values that are tried and a small run that comes out differently under them. One with
//! no line fails `late_every_option_has_its_evidence`, so an option can't be said to work and do
//! nothing.
//!
//! Three kinds of run: a stretch of land made by the generator (`LAND`), a probe in a world
//! (`WORLD`, `simulation::local_world::rule_probes`), and a mob's five options, which are the
//! same for all sixteen.
use super::{catalog, idle, *};
use crate::{
    block::*,
    decoration::tests::{Area, FNV, fnv, with_stack},
    generation::Generator,
    local_world::rule_probes::{ALL, Stage},
    world_mobs::Species,
};
use glam::{DVec3, IVec3};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const SEED: i64 = 173;

/// `base` with `changes` made to it.
fn rules(base: &str, changes: &[(&str, Value)]) -> Rules {
    let mut set = RuleSet::of(base);
    for (key, value) in changes {
        assert!(catalog().get(key).is_some(), "{key} is no option");
        set.overrides.insert((*key).to_owned(), value.clone());
    }
    Rules::resolve(&set).unwrap_or_else(|e| panic!("{changes:?}: {e:#}"))
}

/// What is in a stretch of land.
struct Sum {
    blocks: BTreeMap<(u8, u8), usize>,
    /// The highest of each block.
    top: BTreeMap<u8, i32>,
    /// Air below 40.
    hollow: usize,
    animals: usize,
    villagers: usize,
    hash: u64,
}

impl Sum {
    fn of(&self, ids: &[u8]) -> f64 {
        let of = self.blocks.iter().filter(|((id, _), _)| ids.contains(id));
        of.map(|(_, count)| count).sum::<usize>() as f64
    }
    fn with(&self, id: u8, meta: u8) -> f64 {
        let of = (self.blocks.iter()).filter(|((i, m), _)| (*i, m & 3) == (id, meta));
        of.map(|(_, count)| count).sum::<usize>() as f64
    }
}

/// The `side` by `side` chunks from `(x, z)` on, all but the last row of each way decorated.
fn sum(rules: &Rules, dimension: i8, (x, z): (i32, i32), side: i32) -> Sum {
    let generator =
        Generator::with(SEED, dimension, rules.worldgen.clone()).expect("a dimension");
    let mut area = Area::new(&generator);
    area.rules = rules.clone();
    for cx in x..x + side {
        for cz in z..z + side {
            area.load((cx, cz));
        }
    }
    let mut sum = Sum {
        blocks: BTreeMap::new(),
        top: BTreeMap::new(),
        hollow: 0,
        animals: area.animals.iter().filter(|s| **s != Species::Villager).count(),
        villagers: area.animals.iter().filter(|s| **s == Species::Villager).count(),
        hash: FNV,
    };
    // Only what was asked for: a spring may have run on into chunks past the edge.
    for cx in x..x + side {
        for cz in z..z + side {
            let chunk = &area.chunks[&(cx, cz)];
            sum.hash = fnv(sum.hash, &chunk.block[..]);
            for bx in 0..16 {
                for bz in 0..16 {
                    for y in 0..128 {
                        let at = IVec3::new(cx * 16 + bx, y, cz * 16 + bz);
                        let (id, meta) = chunk.get_block(at);
                        if id == AIR {
                            sum.hollow += usize::from(y < 40);
                            continue;
                        }
                        *sum.blocks.entry((id, meta)).or_default() += 1;
                        let top = sum.top.entry(id).or_insert(y);
                        *top = y.max(*top);
                    }
                }
            }
        }
    }
    sum
}

/// Where to look for what an option does.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Any land will do.
    Any,
    /// The same, for what is rare: one stretch after another until there is some.
    Wide,
    /// Land of this biome, the nearest few of it to the middle of the world.
    In(Biome),
    /// Round the start of a structure of this kind.
    Start(&'static str),
    /// From the corner of the whole of the nearest one.
    Whole(&'static str),
    /// A mushroom island, which only the layered terrain has.
    Island,
}

/// The corners of the places to look in, the likeliest first.
fn places(rules: &Rules, place: Place, dimension: i8) -> Vec<(i32, i32)> {
    let generator = Generator::with(SEED, dimension, rules.worldgen.clone()).expect("one");
    match place {
        Place::Any => vec![(0, 0), (-9, 4)],
        Place::Wide => (0..60).map(|i| (i % 8 * 8 - 32, i / 8 * 8 - 32)).collect(),
        Place::In(biome) => {
            // A close look near the middle, then a wide one: some biomes are far.
            let ring = |step: i32| {
                let mut spots: Vec<(i32, i32)> = (-40..40)
                    .flat_map(|x| (-40..40).map(move |z| (x * step, z * step)))
                    .collect();
                spots.sort_by_key(|(x, z)| (x * x + z * z, *x, *z));
                spots
            };
            let spots = ring(3).into_iter().chain(ring(16));
            let of = |x: i32, z: i32| Biome::of(&generator.climate, x * 16 + 24, z * 16 + 24);
            let inside = |(x, z): &(i32, i32)| of(*x, *z) == biome && of(x + 1, z + 1) == biome;
            let found: Vec<_> = spots.filter(inside).take(12).collect();
            assert!(!found.is_empty(), "no {biome:?}");
            found
        }
        Place::Island => {
            let land = generator.land.as_ref().expect("layered terrain");
            // MushroomIsland's number in BiomeGenBase.
            let isle = |(x, z): &(i32, i32)| land.biome_at(x * 16 + 24, z * 16 + 24) == 14;
            let mut spots: Vec<(i32, i32)> = (-40..40)
                .flat_map(|x| (-40..40).map(move |z| (x * 6, z * 6)))
                .collect();
            spots.sort_by_key(|(x, z)| (x * x + z * z, *x, *z));
            let found: Vec<_> = spots.into_iter().filter(isle).take(6).collect();
            assert!(!found.is_empty(), "no island");
            found
        }
        Place::Start(kind) | Place::Whole(kind) => {
            let reach = if kind == "stronghold" { 8 } else { 48 };
            let starts = crate::worldgen::structures::starts_near(&generator, kind, (0, 0), reach);
            let nearest = starts.into_iter().map(|(_, b)| b).min_by_key(|b| {
                let (x, z) = ((b[0] + b[3]) / 32, (b[2] + b[5]) / 32);
                (x * x + z * z, x, z)
            });
            let b = nearest.unwrap_or_else(|| panic!("no {kind}"));
            if matches!(place, Place::Whole(_)) {
                return vec![((b[0] >> 4) - 1, (b[2] >> 4) - 1)];
            }
            vec![((b[0] + b[3]) / 2 / 16 - 1, (b[2] + b[5]) / 2 / 16 - 1)]
        }
    }
}

type Measure = fn(&Sum) -> f64;

/// An option of the land: the value there is more of the thing under, the one there is less
/// or none under, what else is set for it to show, where, and what is counted.
struct Land {
    key: &'static str,
    more: Value,
    less: Value,
    with: Vec<(&'static str, Value)>,
    place: Place,
    /// With `less` there is none of it at all.
    none: bool,
    count: Measure,
    /// Chunks each way.
    side: i32,
}

fn land(key: &'static str, more: Value, less: Value, place: Place, count: Measure) -> Land {
    let none = less == json!(false);
    Land {
        key,
        more,
        less,
        with: Vec::new(),
        place,
        none,
        count,
        side: 3,
    }
}

impl Land {
    fn with(mut self, with: &[(&'static str, Value)]) -> Self {
        self.with.extend(with.iter().cloned());
        self
    }
    /// The land has some of the counted thing without the option.
    fn some(mut self) -> Self {
        self.none = false;
        self
    }
    fn side(mut self, side: i32) -> Self {
        self.side = side;
        self
    }
}

const ORES: [(&str, u8); 9] = [
    ("dirt", DIRT),
    ("gravel", GRAVEL),
    ("coal", COAL_ORE),
    ("iron", IRON_ORE),
    ("gold", GOLD_ORE),
    ("redstone", REDSTONE_ORE),
    ("diamond", DIAMOND_ORE),
    ("lapis", LAPIS_ORE),
    ("clay", CLAY),
];

fn land_table() -> Vec<Land> {
    use Place::*;
    let (on, off) = (json!(true), json!(false));
    let switch = |key, place, count| land(key, on.clone(), off.clone(), place, count);
    // Water and lava that nothing but the option's own put there.
    let dry = [
        ("terrain.water_springs", json!(0)),
        ("terrain.lava_springs", json!(0)),
        ("terrain.caves", json!(false)),
    ];
    vec![
        land("terrain.sea_level", json!(80), json!(40), Any, |s| {
            f64::from(s.top.get(&WATER_STILL).copied().unwrap_or(0))
        }),
        switch("terrain.caves", Any, |s| s.hollow as f64)
            .with(&[
                ("terrain.water_lakes", json!(false)),
                ("terrain.lava_lakes", json!(false)),
                ("structures.dungeons", json!(false)),
                ("structures.mineshafts", json!(false)),
                ("structures.strongholds", json!(false)),
                ("terrain.ravines", json!(false)),
            ]),
        land("terrain.cave_frequency", json!(100), json!(0), Any, |s| s.hollow as f64),
        switch("terrain.ravines", Any, |s| s.hollow as f64)
            .with(&[("terrain.ravine_rarity", json!(2))])
            .some(),
        land("terrain.ravine_rarity", json!(2), json!(1000), Any, |s| s.hollow as f64)
            .with(&[("terrain.ravines", json!(true))]),
        switch("terrain.sandstone", In(Biome::Desert), |s| s.of(&[SANDSTONE])),
        // The shore the player of this seed's world starts on.
        switch("terrain.beaches", In(Biome::Shrubland), |s| s.of(&[SAND])).some(),
        switch("terrain.bedrock", Any, |s| s.of(&[BEDROCK])),
        switch("terrain.water_lakes", In(Biome::Forest), |s| s.of(&[WATER_STILL]))
            .with(&dry)
            .with(&[("terrain.water_lake_rarity", json!(1))])
            .some(),
        land("terrain.water_lake_rarity", json!(1), json!(1000), In(Biome::Forest), |s| {
            s.of(&[WATER_STILL])
        })
        .with(&dry),
        switch("terrain.lava_lakes", Any, |s| s.of(&[LAVA_STILL]))
            .with(&dry)
            .with(&[("terrain.lava_lake_rarity", json!(1))]),
        land("terrain.lava_lake_rarity", json!(1), json!(1000), Any, |s| s.of(&[LAVA_STILL]))
            .with(&dry),
        land("terrain.water_springs", json!(200), json!(0), Any, |s| s.of(&[WATER_MOVING])),
        land("terrain.lava_springs", json!(200), json!(0), Any, |s| s.of(&[LAVA_MOVING])),
        switch("terrain.snow_and_ice", In(Biome::Tundra), |s| s.of(&[SNOW, ICE])),
        switch("structures.dungeons", Any, |s| s.of(&[SPAWNER]))
            .with(&[
                ("structures.dungeon_attempts", json!(64)),
                ("structures.mineshafts", json!(false)),
            ])
            .side(4),
        land("structures.dungeon_attempts", json!(64), json!(0), Any, |s| s.of(&[SPAWNER]))
            .with(&[("structures.mineshafts", json!(false))])
            .side(4),
        switch("structures.villages", Start("village"), |s| {
            s.of(&[COBBLESTONE, WOOD, WOOD_DOOR, FARMLAND])
        })
        .some()
        .side(4),
        // A stronghold is mossy cobblestone or stone brick, with doors, shelves and torches.
        switch("structures.strongholds", Start("stronghold"), |s| {
            s.of(&[COBBLESTONE, MOSSY_COBBLESTONE, 98])
        })
        .with(&[("structures.dungeons", json!(false))])
        .some()
        .side(4),
        switch("structures.mineshafts", Start("mineshaft"), |s| s.of(&[FENCE, RAIL])).side(4),
        switch("structures.nether_fortresses", Start("fortress"), |s| s.of(&[BRICK, 112])).side(4),
        switch("vegetation.trees", In(Biome::Forest), |s| s.of(&[LOG])),
        land("vegetation.tree_density", json!(20), json!(-20), In(Biome::Forest), |s| s.of(&[LOG])),
        switch("vegetation.birch", In(Biome::Forest), |s| s.with(LOG, 2)),
        switch("vegetation.spruce", In(Biome::Taiga), |s| s.with(LOG, 1)),
        // A small oak is 6 high at the most.
        switch("vegetation.big_trees", In(Biome::Forest), |s| s.of(&[LOG]))
            .with(&[("vegetation.birch", json!(false))])
            .some(),
        switch("vegetation.flowers", In(Biome::Plains), |s| s.of(&[DANDELION, POPPY])),
        switch("vegetation.tall_grass", In(Biome::Plains), |s| s.of(&[TALL_GRASS])),
        switch("vegetation.dead_bush", In(Biome::Desert), |s| s.of(&[DEAD_BUSH])),
        switch("vegetation.mushrooms", In(Biome::Swampland), |s| {
            s.of(&[BROWN_MUSHROOM, RED_MUSHROOM])
        }),
        switch("vegetation.reeds", Wide, |s| s.of(&[SUGAR_CANES])).side(9),
        switch("vegetation.cactus", In(Biome::Desert), |s| s.of(&[CACTUS])),
        switch("vegetation.pumpkins", Wide, |s| s.of(&[PUMPKIN])).side(9),
        switch("mobs.spawn_with_chunks", In(Biome::Plains), |s| s.animals as f64).side(5),
        switch("structures.own_blocks", Start("stronghold"), |s| s.of(&[98]))
            .with(&[("structures.strongholds", json!(true))])
            .side(4),
        // The frames of a stronghold's portal, which are there for the End alone.
        switch("structures.end", Whole("stronghold"), |s| s.of(&[120]))
            .with(&[
                ("structures.strongholds", json!(true)),
                ("structures.own_blocks", json!(false)),
            ])
            .side(14),
        switch("vegetation.vines", In(Biome::Swampland), |s| s.of(&[106])).side(5),
        switch("vegetation.lily_pads", In(Biome::Swampland), |s| s.of(&[111])).side(5),
        switch("vegetation.big_mushrooms", Island, |s| s.of(&[99, 100])).side(5),
        switch("mobs.villager.enabled", Start("village"), |s| s.villagers as f64)
            .with(&[("structures.villages", json!(true))])
            .side(6),
    ]
}

/// The four options of an ore, checked at once: all of them, none by the switch and none by
/// the count, a vein's size, and how high it comes.
fn ore(base: &str, name: &str, id: u8, area: &mut dyn FnMut(&Rules, Place, i32) -> Vec<Sum>) {
    let clay = name == "clay";
    let layered = rules(base, &[]).worldgen.generator == TerrainKind::Layered;
    // Clay is in sand under water, which Beta's land has little of.
    let place = match clay {
        true if layered => Place::Any,
        true => Place::Wide,
        false => Place::In(Biome::Plains),
    };
    let mut run = |part: &str, value: Value| {
        let key = format!("ores.{name}.{part}");
        // Many veins, so that a few chunks show them all; and nothing of the kind that is
        // not a vein: soil, the gravel of shores, and what is under a mineshaft.
        let mut changes = vec![
            (format!("ores.{name}.enabled"), json!(true)),
            (format!("ores.{name}.attempts"), json!(40)),
            ("terrain.beaches".into(), json!(clay)),
            ("structures.villages".into(), json!(false)),
        ];
        changes.retain(|(k, _)| *k != key);
        changes.push((key, value));
        let changes: Vec<(&str, Value)> =
            changes.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        area(&rules(base, &changes), place, 3)
    };
    let total = |sums: &[Sum]| sums.iter().map(|s| s.of(&[id])).sum::<f64>();
    let on = total(&run("enabled", json!(true)));
    let off = total(&run("enabled", json!(false)));
    let none = total(&run("attempts", json!(0)));
    // Soil is dirt, and stays.
    let soil = if name == "dirt" { off } else { 0. };
    assert!(on > off && off == soil, "{base} {name}: {on} on, {off} off");
    assert!(on > none && (none - off).abs() < 0.2 * on, "{base} {name}: {none} of 0 veins");
    let (small, big) = if clay { (3, 9) } else { (4, 40) };
    let small = total(&run("size", json!(small)));
    let big = total(&run("size", json!(big)));
    assert!(big > small, "{base} {name}: {small} in small veins, {big} in big");
    let key = format!("ores.{name}.max_height");
    if clay && layered {
        let mut values = rules_values(base);
        values.insert("ores.clay.enabled".into(), json!(true));
        assert!(idle::why(&key, &values).is_some(), "{key} says nothing, and is not told of");
        return;
    }
    let (low, high) = (run("max_height", json!(8)), run("max_height", json!(120)));
    if clay {
        // So low there is no water for it to lie in.
        assert!(total(&low) == 0. && on > 0., "{base} {key}: {}", total(&low));
    } else if name == "dirt" {
        assert_ne!(low[0].hash, high[0].hash, "{base} {key}");
        assert_ne!(total(&low), total(&high), "{base} {key}");
    } else {
        let top = |sums: &[Sum]| sums.iter().filter_map(|s| s.top.get(&id)).max().copied();
        assert!(top(&low) < top(&high), "{base} {key}: {:?} {:?}", top(&low), top(&high));
    }
}

fn rules_values(base: &str) -> Map<String, Value> {
    resolve_values(&RuleSet::of(base)).unwrap().values
}

/// Every option of the land shows in `base`'s own family of terrain, or the screen says that
/// it does nothing there.
fn land_shows(base: &str) {
    // Release 1.0's own blocks, where the rules have them.
    let _late = crate::late::Opened::new(crate::late::Groups::all());
    with_stack(|| {
        let mut found: HashMap<(u64, String, i8), Vec<(i32, i32)>> = HashMap::new();
        let mut looked = |rules: &Rules, place: Place, dimension: i8| {
            // Where things are hangs on the kind of terrain, not on what grows there.
            let name = match place {
                Place::Any => "any".to_owned(),
                Place::Wide => "wide".to_owned(),
                Place::In(biome) => biome_id(biome).to_owned(),
                Place::Start(kind) => kind.to_owned(),
                Place::Whole(kind) => format!("whole {kind}"),
                Place::Island => "island".to_owned(),
            };
            let kind = rules.worldgen.generator as u64;
            (found.entry((kind, name, dimension)))
                .or_insert_with(|| places(rules, place, dimension))
                .clone()
        };
        for option in land_table() {
            let key = option.key;
            let mut values = rules_values(base);
            for (key, value) in &option.with {
                values.insert((*key).to_owned(), value.clone());
            }
            values.insert(key.to_owned(), option.more.clone());
            if let Some(why) = idle::why(key, &values) {
                println!("{base} {key}: {why}");
                assert!(
                    matches!(
                        key,
                        "terrain.beaches" | "mobs.spawn_with_chunks" | "vegetation.big_mushrooms"
                    ),
                    "{key} is to show in {base}"
                );
                continue;
            }
            let ruled = |value: &Value| {
                let mut changes = option.with.clone();
                changes.push((key, value.clone()));
                rules(base, &changes)
            };
            let (more, less) = (ruled(&option.more), ruled(&option.less));
            let dimension = if key == "structures.nether_fortresses" { -1 } else { 0 };
            let mut said = Vec::new();
            for at in looked(&more, option.place, dimension) {
                let with = (option.count)(&sum(&more, dimension, at, option.side));
                if with == 0. {
                    said.push(format!("none at {at:?}"));
                    continue;
                }
                let without = (option.count)(&sum(&less, dimension, at, option.side));
                said.push(format!("{with} against {without} at {at:?}"));
                assert!(
                    !option.none || without == 0.,
                    "{base} {key}: {}",
                    said.join(", ")
                );
                if with > without {
                    said.clear();
                    break;
                }
            }
            assert!(said.is_empty(), "{base} {key} shows nowhere: {}", said.join(", "));
        }
        // The generator itself is the whole of it.
        let other = if base == "1.0" { "climate" } else { "layered" };
        let other = rules(base, &[("terrain.generator", json!(other))]);
        let own = rules(base, &[]);
        assert_ne!(sum(&own, 0, (0, 0), 2).hash, sum(&other, 0, (0, 0), 2).hash);
        // Where there is clay, once some was found: the same places for all that is asked of it.
        let mut shores: Vec<(i32, i32)> = Vec::new();
        let mut area = |rules: &Rules, place: Place, side: i32| {
            let mut places = looked(rules, place, 0);
            if place == Place::Wide {
                if shores.is_empty() {
                    let mut each = places.iter().flat_map(|&(x, z)| {
                        (0..9).map(move |i| (x + i % 3 * 2, z + i / 3 * 2))
                    });
                    while let Some(at) = each.next().filter(|_| shores.len() < 2) {
                        if sum(rules, 0, at, side).of(&[CLAY]) > 0. {
                            shores.push(at);
                        }
                    }
                    assert!(!shores.is_empty(), "no clay anywhere");
                }
                places = shores.clone();
            }
            let few = places.into_iter().take(2);
            few.map(|at| sum(rules, 0, at, side)).collect()
        };
        for (name, id) in ORES {
            ore(base, name, id, &mut area);
        }
    });
}

#[test]
fn late_the_options_of_the_land_show_in_climate_terrain() {
    land_shows("b1.7.3");
}

#[test]
fn late_the_options_of_the_land_show_in_layered_terrain() {
    land_shows("1.0");
}

/// What is asked of a probe: everything it says must be another thing under each of `values`.
struct World {
    key: &'static str,
    values: Vec<Value>,
    probe: fn(&mut Stage, &Rules) -> String,
}

fn world_table() -> Vec<World> {
    let one = |key: &'static str, probe| World {
        key,
        // A switch both ways, a choice every way there is.
        values: match &catalog().get(key).expect("an option").kind {
            Kind::Choice(names) => names.iter().map(|name| json!(name)).collect(),
            _ => vec![json!(false), json!(true)],
        },
        probe,
    };
    let number = |key, values: [i32; 2], probe| World {
        key,
        values: values.iter().map(|v| json!(v)).collect(),
        probe,
    };
    let mut table = vec![
        one("mechanics.hunger", |s, r| s.hunger(r)),
        one("mechanics.eating", |s, r| s.eating(r)),
        one("mechanics.food_stacking", |_, r| food_stacks(r)),
        one("mechanics.bow", |s, r| s.bow(r)),
        one("mechanics.sprinting", |_, r| run_and_sneak(r).0),
        one("mechanics.sword_blocking", |s, r| s.sword_blocking(r)),
        one("mechanics.sword_damage", |s, r| s.sword_damage(r)),
        one("mechanics.regeneration", |s, r| s.regeneration(r)),
        one("mechanics.critical_hits", |s, r| s.critical_hits(r)),
        one("mechanics.easy_damage", |s, r| s.easy_damage(r)),
        one("mechanics.sprint_knockback", |s, r| s.sprint_knockback(r)),
        one("mechanics.movement", |_, r| run_and_sneak(r).1),
        one("mechanics.mining", |_, r| mined(r)),
        one("mechanics.crafting", |_, r| crafted(r)),
        one("mechanics.recipe_book", |_, r| browsed(r)),
        one("mechanics.beds", |s, r| s.beds(r)),
        one("mechanics.weather", |s, r| s.weather(r).expect("ticks")),
        number("mobs.cap.monster", [0, 70], |s, r| {
            s.cap(r, &["Zombie", "Skeleton", "Spider", "Creeper"]).to_string()
        }),
        number("mobs.cap.creature", [0, 60], |s, r| {
            s.cap(r, &["Sheep", "Pig", "Cow", "Chicken"]).to_string()
        }),
        number("mobs.cap.water", [0, 60], |s, r| s.cap(r, &["Squid"]).to_string()),
        one("mobs.animals_persist", |s, r| s.animals_persist(r)),
        number("mobs.animal_spawn_interval", [1, 400], |s, r| {
            s.animal_interval(r).to_string()
        }),
        one("mechanics.experience", |s, r| s.experience(r)),
        one("mechanics.enchanting", |s, r| s.enchanting(r)),
        one("mechanics.golden_apple", |s, r| s.golden_apple(r)),
        one("mechanics.durability", |s, r| s.wear(r)),
        // What it gives, and nothing a stand does without: that is `brewing::tests`' to show.
        one("mechanics.brewing", |_, r| had(r)),
        one("mobs.breeding", |s, r| s.breeding(r)),
        one("mobs.animals_flee", |s, r| s.flight(r)),
        one("mobs.silverfish.enabled", |s, r| s.silverfish(r)),
        one("mobs.cave_spider.enabled", |s, r| s.caged(r, "CaveSpider")),
        one("mobs.blaze.enabled", |s, r| s.caged(r, "Blaze")),
        one("mobs.snow_golem.enabled", |s, r| s.golem(r)),
        one("mobs.ender_dragon.enabled", |s, r| s.dragon(r)),
    ];
    let content = catalog().entries().iter().map(|entry| entry.key.as_str());
    // The caps of a huge mushroom are in no list: it is bone meal that grows one.
    let grown = "content.huge_mushrooms";
    table.push(one(grown, |s, r| s.bone_meal(r)));
    let content = content.filter(|key| key.starts_with("content.") && *key != grown);
    table.extend(content.map(|key| one(key, |_, r| had(r))));
    table
}

/// What can be had of Release 1.0's in a world of these rules: what Creative's list has, what
/// the furnace makes of ore, and whether a stew's things may lie anywhere in the grid.
fn had(rules: &Rules) -> String {
    use crate::{crafting, creative_inventory::classic, late, registry};
    late::open(rules.late());
    let listed: Vec<(u16, u16)> = (classic::items().iter())
        .filter(|s| late::group_of(s.id).is_some() || s.id == 44 && s.damage > 3)
        .map(|s| (s.id, s.damage))
        .collect();
    let smelted = [16, 21, 56, 73].map(|ore| registry::smelted(ore).map(|made| made.id));
    let mut grid = vec![None; 9];
    for (cell, id) in [(0, 40), (4, 39), (8, 281)] {
        grid[cell] = Some(crate::inventory::ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        });
    }
    let stew = crafting::result(&grid, 3).is_some();
    late::open(Some(late::Groups::all()));
    format!("{listed:?} {smelted:?} {stew}")
}

/// A session over a world of these rules, as the app plays one.
fn session(rules: &Rules) -> crate::network::Session {
    let dir = std::env::temp_dir().join(format!("oxide-evidence-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let world = crate::local_world::LocalWorld::open_seeded(
        &dir,
        "Evidence",
        "173",
        2,
        &Rules::default(),
        &cancel,
        173,
    );
    let mut session = crate::network::Session::singleplayer(world.expect("a world"));
    // As the World Rules screen gives a world that is open new rules.
    session.set_rules(rules.clone());
    assert_eq!(session.rules().mechanics, rules.mechanics);
    session
}

fn food_stacks(rules: &Rules) -> String {
    // Every world of the tests' sets the same switch: once more, if another was in between.
    let stacks = |rules: &Rules| {
        crate::registry::set_food_stacking(rules.mechanics.food_stacking);
        [260, 297, 320, 282].map(crate::registry::max_stack)
    };
    let wanted = if rules.mechanics.food_stacking {
        [64, 64, 64, 1]
    } else {
        [1; 4]
    };
    let got = (0..200).map(|_| stacks(rules)).find(|got| *got == wanted);
    crate::registry::set_food_stacking(false);
    format!("{got:?}")
}

/// A player told of the rules as the app tells them: how far two presses of forward take
/// them, and how low they stand sneaking.
fn run_and_sneak(rules: &Rules) -> (String, String) {
    use crate::player::{Input, Player, TICK};
    let mut terrain = crate::terrain::Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        std::sync::Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 0, z), STONE, 0);
    }
    terrain.chunks.insert((0, 0), chunk);
    let mut player = Player::new(DVec3::new(8.5, 1., 1.5));
    player.on_ground = true;
    player.sprint_rule = rules.mechanics.sprinting;
    player.alpha = rules.mechanics.movement == Style::Alpha;
    let forward = Input {
        forward: 1.,
        ..Input::default()
    };
    for input in [forward, Input::default(), forward, forward, forward, forward] {
        player.advance(TICK, &terrain, input, 0.);
    }
    let ran = format!("{} {:.4}", player.sprinting, player.feet.z);
    let sneak = Input {
        sneak: true,
        ..Input::default()
    };
    player.advance(TICK, &terrain, sneak, 0.);
    (ran, format!("{:.4}", player.y_size))
}

/// The ticks a golden pick takes over stone.
fn mined(rules: &Rules) -> String {
    use crate::{
        interactions::{Command, Controller, InteractionInput},
        targeting::{BlockHit, Target},
    };
    let mut terrain = crate::terrain::Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    let pos = IVec3::new(8, 1, 8);
    std::sync::Arc::make_mut(&mut chunk).set_block(pos, STONE, 0);
    terrain.chunks.insert((0, 0), chunk);
    let mut controller = Controller::default();
    controller.local = true;
    controller.alpha = rules.mechanics.mining == Style::Alpha;
    let input = InteractionInput {
        attack: true,
        target: Some(Target::Block(BlockHit {
            pos,
            face: 1,
            state: (STONE, 0),
            bounds: crate::geometry::BoundingBox::new(8., 1., 8., 9., 2., 9.),
            distance: 2.,
        })),
        held: Some(crate::inventory::ItemStack {
            id: 285,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        }),
        on_ground: true,
        ..Default::default()
    };
    controller.press_attack();
    let broke = (0..400).find(|_| {
        let commands = controller.advance(0.05, input, &terrain);
        (commands.iter()).any(|c| matches!(c, Command::Dig { status: 2, .. }))
    });
    format!("{broke:?}")
}

/// What three stones in a row on the workbench make: slabs, which Alpha has of cobblestone.
fn crafted(rules: &Rules) -> String {
    let mut session = session(rules);
    let inventory = &mut session.inventory;
    inventory.open(1, 1, "Crafting".into(), 9);
    let window = inventory.window.as_mut().expect("a workbench");
    window.slots[37] = Some(crate::inventory::ItemStack {
        id: STONE.into(),
        count: 3,
        damage: 0,
        enchants: Default::default(),
    });
    inventory.click_now(37, 0, false);
    for slot in 1..=3 {
        inventory.click_now(slot, 1, false);
    }
    let window = inventory.window.as_ref().expect("a workbench");
    assert!(window.slots[1..=3].iter().all(Option::is_some));
    format!("{:?}", window.slots[0].map(|made| (made.id, made.count)))
}

fn browsed(rules: &Rules) -> String {
    let session = session(rules);
    let there =
        crate::app::item_browser_context(Some(&session), "Steve", false, [0.; 2], (854, 480));
    there.is_some().to_string()
}

fn mob_name(species: Species) -> &'static str {
    match species {
        Species::PigZombie => "zombie_pigman",
        Species::Pig => "pig",
        Species::Sheep => "sheep",
        Species::Cow => "cow",
        Species::Chicken => "chicken",
        Species::Wolf => "wolf",
        Species::Squid => "squid",
        Species::Zombie => "zombie",
        Species::Skeleton => "skeleton",
        Species::Spider => "spider",
        Species::Creeper => "creeper",
        Species::Slime => "slime",
        Species::Ghast => "ghast",
        Species::Enderman => "enderman",
        Species::Mooshroom => "mooshroom",
        Species::MagmaCube => "magma_cube",
        #[allow(unreachable_patterns)]
        other => unreachable!("{other:?}"),
    }
}
const MOB_PARTS: [&str; 5] = ["enabled", "weight", "group_min", "group_max", "biomes"];
/// The magma cube is the Nether's alone, and has no biomes to choose.
fn mob_parts(species: Species) -> &'static [&'static str] {
    &MOB_PARTS[..if species == Species::MagmaCube { 4 } else { 5 }]
}

#[test]
fn late_the_mechanics_show_in_a_world() -> Result<()> {
    let _late = crate::late::Opened::new(crate::late::Groups::all());
    let mut stage = Stage::new("mechanics")?;
    for option in world_table() {
        let mut said: Vec<(Value, String)> = Vec::new();
        for value in &option.values {
            let rules = rules("b1.7.3", &[(option.key, value.clone())]);
            let now = (option.probe)(&mut stage, &rules);
            for (other, before) in &said {
                assert_ne!(&now, before, "{}: {value} is as {other}", option.key);
            }
            said.push((value.clone(), now));
        }
        println!("{}: {said:?}", option.key);
    }
    Ok(())
}

/// The five options of each mob, by how many of it come.
#[test]
fn late_every_mob_goes_by_its_rules() -> Result<()> {
    let _late = crate::late::Opened::new(crate::late::Groups::all());
    let mut stage = Stage::new("mobs")?;
    for species in ALL {
        let name = mob_name(species);
        let mut run = |part: &str, value: Value, more: &[(&str, Value)]| {
            let own = format!("mobs.{name}.{part}");
            let mut changes = vec![(format!("mobs.{name}.enabled"), json!(true))];
            // Beta's land has no mushroom islands: a mooshroom is let in everywhere.
            if species == Species::Mooshroom {
                changes.push((format!("mobs.{name}.biomes"), json!(catalog().biomes)));
            } else if species != Species::MagmaCube {
                changes.push((format!("mobs.{name}.biomes"), json!("default")));
            }
            changes.extend(more.iter().map(|(p, v)| (format!("mobs.{name}.{p}"), v.clone())));
            changes.retain(|(key, _)| *key != own);
            changes.push((own, value));
            let changes: Vec<(&str, Value)> =
                changes.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            // The rare ones need the longer look.
            let passes = match species {
                Species::Ghast => 40,
                Species::Slime => 400,
                Species::Squid => 60,
                Species::Enderman | Species::MagmaCube => 100,
                _ => 12,
            };
            stage.mob(&rules("b1.7.3", &changes), species, passes)
        };
        let own = run("enabled", json!(true), &[]);
        assert!(own > 0, "no {name} comes by itself");
        assert_eq!(run("enabled", json!(false), &[]), 0, "{name} is off");
        assert_eq!(run("weight", json!(0), &[]), 0, "{name} weighs nothing");
        // Against one other, a squid against none: its share is all it can be.
        let heavy = run("weight", json!(1000), &[]);
        assert!(species == Species::Squid || heavy > own, "{name}: {own}, and {heavy} at 1000");
        // The most first, so that the least may go up to it.
        let crowd = run("group_min", json!(16), &[("group_max", json!(16))]);
        let single = run("group_max", json!(1), &[("group_min", json!(1))]);
        let between = run("group_max", json!(16), &[("group_min", json!(1))]);
        // A ghast is alone in its chunk, whatever was tried.
        assert!(crowd > single, "{name}: {crowd} in packs of 16, {single} alone");
        assert!(
            between != crowd && between != single,
            "{name}: {between} in packs of 1 to 16, {crowd} of 16, {single} of 1"
        );
        println!("{name}: {own}, heavy {heavy}, packs {crowd}, alone {single}");
        if species == Species::MagmaCube {
            continue;
        }
        if matches!(species, Species::Ghast | Species::PigZombie) {
            let key = format!("mobs.{name}.biomes");
            let all = json!(catalog().biomes);
            let mut visit = |value: Value| {
                stage.visitor(&rules("b1.7.3", &[(key.as_str(), value)]), species)
            };
            assert_eq!(visit(json!("default")), 0, "{name} keeps to the Nether");
            assert!(visit(all) > 0, "{name} is let into the Overworld");
        } else {
            assert_eq!(run("biomes", json!([]), &[]), 0, "{name} has no biome");
        }
    }
    Ok(())
}

/// Animals made with a chunk keep to the biomes the rules give them too.
#[test]
fn late_chunk_animals_keep_to_their_biomes() {
    let animals = |changes: &[(&str, Value)]| {
        let rules = rules("1.0", changes);
        let at = places(&rules, Place::In(Biome::Plains), 0);
        let some = at.into_iter().take(4);
        with_stack(|| some.map(|at| sum(&rules, 0, at, 4).animals).sum::<usize>())
    };
    assert!(animals(&[]) > 0);
    let kinds = ["pig", "sheep", "cow", "chicken"].map(|kind| format!("mobs.{kind}.biomes"));
    let changes: Vec<_> = kinds.iter().map(|k| (k.as_str(), json!(["desert"]))).collect();
    assert_eq!(animals(&changes), 0);
}

/// Every option Oxide says it does has its evidence, once, and nothing else has any.
#[test]
fn late_every_option_has_its_evidence() {
    let mut told: Vec<String> = land_table().iter().map(|o| o.key.to_owned()).collect();
    told.push("terrain.generator".into());
    told.extend(world_table().iter().map(|o| o.key.to_owned()));
    for (name, _) in ORES {
        told.extend(
            ["enabled", "attempts", "size", "max_height"].map(|p| format!("ores.{name}.{p}")),
        );
    }
    for species in ALL {
        told.extend((mob_parts(species).iter()).map(|p| format!("mobs.{}.{p}", mob_name(species))));
    }
    let known: BTreeSet<&String> = told.iter().collect();
    assert_eq!(known.len(), told.len(), "an option is told of twice");
    for key in &told {
        let entry = catalog().get(key);
        assert!(entry.is_some_and(|e| e.implemented), "{key} is no option Oxide does");
    }
    let bare: Vec<&str> = (catalog().entries().iter())
        .filter(|entry| entry.implemented && !known.contains(&entry.key))
        .map(|entry| entry.key.as_str())
        .collect();
    assert!(bare.is_empty(), "said to work, with nothing to show for it: {bare:?}");
}
