//! Rules mixed every way: each option turned to another value over each version, and a set of
//! mixtures in which every value of every option meets every value of every other at least
//! once. Each is asked for, saved, read back, given land and lived in for a moment. What is
//! looked for is a panic, a hang, a rule that is lost on the way, or one that is dropped
//! without a word.
use super::{catalog, store, *};
use crate::{
    decoration::tests::{Area, FNV, fnv, with_stack},
    generation::Generator,
    local_world::{LocalWorld, rule_probes::Stage},
};
use std::{collections::BTreeSet, path::PathBuf, sync::atomic::AtomicBool};

const VERSIONS: [&str; 4] = ["a1.2.6", "b1.7.3", "b1.8.1", "1.0"];

/// A folder of a test's own, gone with it.
struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("oxide-mix-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a folder");
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The values of an option worth trying: both ways of a switch, every name, a number's
/// ends and Beta 1.7.3's own, and for biomes no limit, none at all and one.
fn values(entry: &Entry) -> Vec<Value> {
    let own = &preset::find(preset::DEFAULT).unwrap().values[&entry.key];
    let mut values = match &entry.kind {
        Kind::Bool => vec![json!(false), json!(true)],
        Kind::Choice(names) => names.iter().map(|name| json!(name)).collect(),
        Kind::Int { min, max, .. } => vec![own.clone(), json!(min), json!(max)],
        Kind::Float { min, max, .. } => vec![own.clone(), json!(min), json!(max)],
        Kind::Biomes => vec![json!("default"), json!([]), json!(["plains"])],
    };
    values.retain(|value| entry.can_be(value));
    let mut seen = Vec::new();
    values.retain(|value| {
        let new = !seen.contains(value);
        seen.push(value.clone());
        new
    });
    values
}

/// The options Oxide can do something with.
fn options() -> Vec<&'static Entry> {
    let all = catalog().entries().iter();
    all.filter(|entry| values(entry).len() > 1).collect()
}

/// The other end of a pack goes along where it must, as on the screen.
fn mend(set: &mut RuleSet) {
    let values = resolve_values(set).expect("each value is one of its option's").values;
    for (key, most) in &values {
        let Some(mob) = key.strip_suffix(".group_max") else {
            continue;
        };
        let least = &values[&format!("{mob}.group_min")];
        if least.as_i64() > most.as_i64() {
            set.overrides.insert(key.clone(), least.clone());
        }
    }
}

/// The blocks of two by two chunks of a dimension, one of them decorated, summed.
fn land(rules: &Rules, dimension: i8, at: i32) -> u64 {
    let generator = Generator::with(173, dimension, rules.worldgen.clone()).expect("one");
    let mut area = Area::new(&generator);
    area.rules = rules.clone();
    for (x, z) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        area.load((at + x, z));
    }
    let chunks = area.chunks.values();
    chunks.fold(FNV, |hash, chunk| fnv(fnv(hash, &chunk.block[..]), &chunk.metadata.inner[..]))
}

/// A set asked for, saved and read back: its rules, with every value as it was asked for.
fn asked(set: &RuleSet, folder: &Scratch, what: &str) -> Rules {
    let rules = Rules::resolve(set).unwrap_or_else(|e| panic!("{what}: {e:#}"));
    assert!(rules.notes().is_empty(), "{what}: {:?}", rules.notes());
    let values = resolve_values(set).unwrap().values;
    for (key, value) in &set.overrides {
        assert_eq!(&values[key], value, "{what}: {key} is not what was asked for");
    }
    store::save(&folder.0, set).unwrap_or_else(|e| panic!("{what}: {e:#}"));
    let read = store::rules(&folder.0).unwrap_or_else(|e| panic!("{what}: {e:#}"));
    assert_eq!(read.mechanics, rules.mechanics, "{what}");
    assert_eq!(read.worldgen, rules.worldgen, "{what}");
    assert_eq!(read.mobs, rules.mobs, "{what}");
    assert_eq!(read.late(), rules.late(), "{what}");
    read
}

/// The layer of newer blocks, held as a world of these rules has it.
fn held(rules: &Rules) -> Option<crate::late::Opened> {
    rules.late().map(crate::late::Opened::new)
}

/// Ticks of a world by these rules, by day and by night.
fn live(stage: &mut Stage, rules: &Rules, ticks: usize, what: &str) {
    let world = stage.set(rules);
    for tick in 0..ticks {
        if tick == ticks / 2 {
            world.time = 18000;
        }
        world.tick().unwrap_or_else(|e| panic!("{what}: {e:#}"));
    }
}

#[test]
fn late_every_option_turned_over_every_version() {
    with_stack(|| {
        let folder = Scratch::new("each");
        let mut stage = Stage::new("each").expect("a world");
        for version in VERSIONS {
            let own = Rules::resolve(&RuleSet::of(version)).unwrap();
            let base = resolve_values(&RuleSet::of(version)).unwrap().values;
            for (n, entry) in options().into_iter().enumerate() {
                let what = format!("{version} {}", entry.key);
                let others = values(entry).into_iter();
                let others: Vec<Value> = others.filter(|v| *v != base[&entry.key]).collect();
                for (i, value) in others.into_iter().enumerate() {
                    let mut set = RuleSet::of(version);
                    if let Some(mob) = entry.key.strip_suffix(".group_max") {
                        let least = format!("{mob}.group_min");
                        if value.as_i64() < base[&least].as_i64() {
                            set.overrides.insert(least, value.clone());
                        }
                    }
                    set.overrides.insert(entry.key.clone(), value);
                    mend(&mut set);
                    let rules = asked(&set, &folder, &what);
                    assert!(
                        rules.mechanics != own.mechanics
                            || rules.worldgen != own.worldgen
                            || rules.mobs != own.mobs,
                        "{what}: no rule of the world's is another for it"
                    );
                    // A run for one other value of each: the ends meet in the mixtures.
                    if i > 0 {
                        continue;
                    }
                    let _late = held(&rules);
                    if entry.frozen {
                        let made = land(&rules, 0, n as i32 % 5);
                        if n % 8 == 0 {
                            assert_eq!(made, land(&rules, 0, n as i32 % 5), "{what}");
                        }
                    } else {
                        live(&mut stage, &rules, 4, &what);
                    }
                }
            }
        }
    });
}

/// Sets of values in which any two values of any two options are together somewhere: each row
/// is the best of a few, by how many new pairs it has. The same rows every time.
fn pairwise() -> Vec<RuleSet> {
    let options = options();
    // The version, and the land's, are options as the others are.
    let mut levels: Vec<Vec<Value>> = vec![VERSIONS.map(|v| json!(v)).to_vec(); 2];
    levels.extend(options.iter().map(|entry| values(entry)));
    let start: Vec<usize> = (levels.iter())
        .scan(0, |next, values| {
            let at = *next;
            *next += values.len();
            Some(at)
        })
        .collect();
    let all: usize = levels.iter().map(Vec::len).sum();
    let mut met = vec![false; all * all];
    let mut left: usize = (0..levels.len())
        .flat_map(|a| (0..a).map(move |b| (a, b)))
        .map(|(a, b)| levels[a].len() * levels[b].len())
        .sum();
    let mut state = 0x173_u64;
    let mut below = |bound: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
        (state >> 33) as usize % bound
    };
    let mut rows = Vec::new();
    while left > 0 {
        assert!(rows.len() < 200, "{left} pairs never meet");
        // The options in a new order each time, each at the value that brings the most.
        let mut order: Vec<usize> = (0..levels.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, below(i + 1));
        }
        let mut row = vec![usize::MAX; levels.len()];
        let mut chosen: Vec<usize> = Vec::new();
        for option in order {
            let shift = below(levels[option].len());
            let best = (0..levels[option].len())
                .map(|i| (i + shift) % levels[option].len())
                .max_by_key(|value| {
                    let at = start[option] + value;
                    chosen.iter().filter(|other| !met[at * all + **other]).count()
                })
                .unwrap();
            row[option] = best;
            chosen.push(start[option] + best);
        }
        for a in &chosen {
            for b in &chosen {
                if a != b && !std::mem::replace(&mut met[a * all + b], true) {
                    met[b * all + a] = true;
                    left -= 1;
                }
            }
        }
        let mut set = RuleSet::of(levels[0][row[0]].as_str().unwrap());
        set.terrain = levels[1][row[1]].as_str().map(str::to_owned);
        for (i, entry) in options.iter().enumerate() {
            let value = levels[i + 2][row[i + 2]].clone();
            set.overrides.insert(entry.key.clone(), value);
        }
        mend(&mut set);
        rows.push(set);
    }
    rows
}

/// A whole world of `set`: opened, lived in, saved, and the same when it is opened again.
fn whole(set: &RuleSet, tag: &str, ticks: usize) -> Result<()> {
    let folder = Scratch::new(tag);
    let rules = asked(set, &folder, tag);
    let _late = held(&rules);
    let level = folder.0.join("world");
    let cancel = AtomicBool::new(false);
    let open = |rules: &Rules| LocalWorld::open_seeded(&level, tag, "173", 2, rules, &cancel, 7);
    let mut world = open(&rules)?;
    for _ in 0..ticks {
        world.tick()?;
    }
    world.save(true)?;
    let was = world.terrain.chunks.clone();
    drop(world);
    // As the game opens it again: by the file beside it.
    let read = store::rules(&folder.0)?;
    assert_eq!((&read.worldgen, &read.mobs), (&rules.worldgen, &rules.mobs), "{tag}");
    let world = open(&read)?;
    let mut same = 0;
    for (key, chunk) in &world.terrain.chunks {
        let Some(before) = was.get(key) else {
            continue;
        };
        assert!(before.block[..] == chunk.block[..], "{tag}: chunk {key:?} is another");
        assert!(before.metadata.inner[..] == chunk.metadata.inner[..], "{tag}: chunk {key:?}");
        same += 1;
    }
    assert!(same > 100, "{tag}: {same} chunks");
    Ok(())
}

#[test]
fn late_every_pair_of_options_meets() -> Result<()> {
    let rows = pairwise();
    println!("{} mixtures", rows.len());
    let distinct: BTreeSet<String> = rows.iter().map(RuleSet::to_text).collect();
    assert_eq!(distinct.len(), rows.len());
    let folder = Scratch::new("pairs");
    let mut stage = Stage::new("pairs")?;
    with_stack(|| {
        for (n, set) in rows.iter().enumerate() {
            let what = format!("mixture {n}");
            let rules = asked(set, &folder, &what);
            let _late = held(&rules);
            let made = land(&rules, 0, n as i32 % 7);
            if n % 4 == 0 {
                assert_eq!(made, land(&rules, 0, n as i32 % 7), "{what} makes other land");
                land(&rules, -1, n as i32 % 7);
            }
            live(&mut stage, &rules, 10, &what);
        }
    });
    // The whole of it for a few, the first of which are the most mixed.
    for n in [0, 1] {
        whole(&rows[n], &format!("whole-{n}"), 40)?;
    }
    Ok(())
}

#[test]
#[ignore = "Minutes: every mixture as a whole world, lived in, saved and opened again"]
fn late_every_mixture_is_a_whole_world() -> Result<()> {
    for (n, set) in pairwise().iter().enumerate() {
        println!("mixture {n}");
        whole(set, &format!("full-{n}"), 400)?;
    }
    Ok(())
}
