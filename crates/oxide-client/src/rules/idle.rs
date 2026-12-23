//! Which options say nothing as the rules stand, because another of them has the last word:
//! how often caves start where there are no caves, how many come in a pack of a mob that is
//! off. The World Rules screen tells the player, who would otherwise look for a change that
//! can not come.
use super::catalog;
use serde_json::{Map, Value};

/// Why the option `key` changes nothing in a world of `values` (every option's, by key), or
/// `None` where it does.
pub fn why(key: &str, values: &Map<String, Value>) -> Option<String> {
    let off = |key: &str| values.get(key) == Some(&Value::Bool(false));
    let named = |key: &str| catalog().get(key).map_or("", |entry| entry.label.as_str());
    let layered = || values.get("terrain.generator").and_then(Value::as_str) == Some("layered");
    let needs = |switch: &str| {
        off(switch).then(|| format!("Does nothing while {} is off.", named(switch)))
    };
    // The options of one ore or one mob go by its own switch.
    if let Some((of, part)) = key.rsplit_once('.')
        && (of.starts_with("ores.") || of.starts_with("mobs."))
        && part != "enabled"
        && let switch = format!("{of}.enabled")
        && let Some(entry) = catalog().get(&switch)
        && off(&switch)
    {
        return Some(if of.starts_with("ores.") {
            // Its draws are still made (`decoration::populate_climate`).
            format!(
                "{} is off: this places none, and only moves what comes after it.",
                entry.label
            )
        } else {
            format!("Does nothing while {} is off.", entry.label)
        });
    }
    match key {
        "terrain.cave_frequency" => needs("terrain.caves"),
        "terrain.ravine_rarity" => needs("terrain.ravines"),
        "terrain.water_lake_rarity" => needs("terrain.water_lakes"),
        "terrain.lava_lake_rarity" => needs("terrain.lava_lakes"),
        "structures.dungeon_attempts" => needs("structures.dungeons"),
        "vegetation.tree_density"
        | "vegetation.birch"
        | "vegetation.spruce"
        | "vegetation.big_trees" => needs("vegetation.trees"),
        "mechanics.sprint_knockback" => needs("mechanics.sprinting"),
        // The only way there is through a stronghold's portal.
        "structures.end" => needs("structures.strongholds"),
        "mobs.ender_dragon.enabled" => needs("structures.end"),
        "mechanics.regeneration" => {
            let hunger = values.get(key).and_then(Value::as_str) == Some("hunger");
            (hunger && off("mechanics.hunger"))
                .then(|| "The same as Peaceful while Hunger is off.".to_owned())
        }
        "terrain.beaches" => {
            layered().then(|| "Does nothing in Layered terrain, which has shores of its own.".into())
        }
        "ores.clay.max_height" => layered()
            .then(|| "Does nothing in Layered terrain: clay lies on the bed of its waters.".into()),
        "vegetation.big_mushrooms" => {
            (!layered()).then(|| "Does nothing but in Layered terrain, which has mushroom islands.".into())
        }
        "mobs.spawn_with_chunks" => {
            (!layered()).then(|| "Does nothing in Climate terrain, whose chunks come empty.".into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{RuleSet, preset, resolve_values};
    use serde_json::json;

    #[test]
    fn late_options_that_say_nothing_are_told_of() {
        let values = |changes: &[(&str, Value)]| {
            let mut set = RuleSet::default();
            for (key, value) in changes {
                assert!(catalog().get(key).is_some(), "{key}");
                set.overrides.insert((*key).into(), value.clone());
            }
            resolve_values(&set).unwrap().values
        };
        let plain = values(&[]);
        // Beta 1.7.3 has a word for all but what needs something it lacks, the three mobs of
        // later versions that have numbers among it.
        let idle: Vec<&str> = (catalog().entries().iter())
            .map(|entry| entry.key.as_str())
            .filter(|key| why(key, &plain).is_some())
            .collect();
        assert_eq!(
            idle,
            [
                "mechanics.sprint_knockback",
                "terrain.ravine_rarity",
                "structures.end",
                "vegetation.big_mushrooms",
                "mobs.spawn_with_chunks",
                "mobs.enderman.weight",
                "mobs.enderman.group_min",
                "mobs.enderman.group_max",
                "mobs.enderman.biomes",
                "mobs.magma_cube.weight",
                "mobs.magma_cube.group_min",
                "mobs.magma_cube.group_max",
                "mobs.mooshroom.weight",
                "mobs.mooshroom.group_min",
                "mobs.mooshroom.group_max",
                "mobs.mooshroom.biomes",
                "mobs.ender_dragon.enabled"
            ]
        );
        for (switch, told) in [
            ("terrain.caves", "terrain.cave_frequency"),
            ("terrain.water_lakes", "terrain.water_lake_rarity"),
            ("terrain.lava_lakes", "terrain.lava_lake_rarity"),
            ("structures.dungeons", "structures.dungeon_attempts"),
            ("vegetation.trees", "vegetation.birch"),
            ("ores.iron.enabled", "ores.iron.size"),
            ("mobs.pig.enabled", "mobs.pig.weight"),
        ] {
            let changed = values(&[(switch, json!(false))]);
            assert!(why(told, &changed).is_some(), "{told}");
            assert_eq!(why(switch, &changed), None);
        }
        let layered = values(&[("terrain.generator", json!("layered"))]);
        assert!(why("terrain.beaches", &layered).is_some());
        assert!(why("ores.clay.max_height", &layered).is_some());
        assert_eq!(why("mobs.spawn_with_chunks", &layered), None);
        let fed = values(&[("mechanics.regeneration", json!("hunger"))]);
        assert!(why("mechanics.regeneration", &fed).is_some());
        for preset in preset::presets() {
            let values = resolve_values(&RuleSet::of(&preset.id)).unwrap().values;
            assert_eq!(why("mechanics.regeneration", &values), None, "{}", preset.id);
        }
    }
}
