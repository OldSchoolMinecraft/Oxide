//! What the minimap that was built into the game left on the player's disk: its options and
//! keys in `options.txt`, which nothing writes any more, and the waypoints of each world in
//! `waypoints.json`. A map mod reads them once to go on from where that map was
//! (`oxide.client.old_minimap`). Nothing here is ever written.

use std::{collections::BTreeMap, path::Path};

/// Its four keys as `options.txt` numbers them, by what each did.
const KEYS: [(&str, &str); 4] = [
    ("key_13", "menu"),
    ("key_14", "zoom"),
    ("key_15", "large"),
    ("key_16", "waypoint"),
];

#[derive(Debug, Default, PartialEq)]
pub struct OldMinimap {
    /// `minimap` and every `map_...` line, as they were written.
    pub options: BTreeMap<String, String>,
    /// Its keys by Beta's names for them (`M`).
    pub keys: BTreeMap<String, String>,
    pub waypoints: Vec<Waypoint>,
}

#[derive(Debug, PartialEq)]
pub struct Waypoint {
    pub name: String,
    pub position: [i32; 3],
    pub dimension: i8,
}

impl OldMinimap {
    /// What it left for the world named `scope` in `waypoints`; `None` if it left nothing.
    pub fn read(options: &Path, waypoints: &Path, scope: &str) -> Option<Self> {
        let mut old = Self::default();
        for (key, value) in crate::settings::read(options) {
            if key == "minimap" || key.starts_with("map_") {
                old.options.insert(key, value);
            } else if let Some((_, does)) = KEYS.iter().find(|(line, _)| *line == key)
                && let Some(code) = crate::settings::parse_key(&value)
            {
                let name = crate::key_names::name(Some(code));
                old.keys.insert((*does).into(), name.into());
            }
        }
        // Without its options it was never there: the keys' numbers alone say nothing.
        if old.options.is_empty() {
            old.keys.clear();
        }
        let worlds: serde_json::Value = std::fs::read(waypoints)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for point in worlds[scope].as_array().into_iter().flatten().take(128) {
            let (Some(name), Ok(position), Some(Ok(dimension))) = (
                point["name"].as_str(),
                serde_json::from_value(point["position"].clone()),
                point["dimension"].as_i64().map(i8::try_from),
            ) else {
                continue;
            };
            old.waypoints.push(Waypoint {
                name: name
                    .chars()
                    .filter(|c| !c.is_control() && *c != '§')
                    .take(24)
                    .collect(),
                position,
                dimension,
            });
        }
        (old != Self::default()).then_some(old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_built_in_map_left_is_read_and_left_alone() {
        let root = std::env::temp_dir().join(format!("oxide-old-minimap-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (options, waypoints) = (root.join("options.txt"), root.join("waypoints.json"));
        let read = |scope| OldMinimap::read(&options, &waypoints, scope);
        assert_eq!(read("server:a"), None);
        // An installation that never had it: only the other settings.
        std::fs::write(&options, "fancy:true\nkey_13:KeyM\n").unwrap();
        assert_eq!(read("server:a"), None);
        let text = "fancy:true\nkey_13:KeyN\nkey_16:Nonsense\nkey_17:KeyB\nmap_zoom:3\nminimap:true\nusername:Leo\n";
        std::fs::write(&options, text).unwrap();
        let saved = r#"{"server:a":[
            {"name":"Ho§me","position":[-14,65,22],"dimension":0},
            {"name":"broken","position":"here","dimension":0},
            {"name":"Portal","position":[4,60,18],"dimension":-1}]}"#;
        std::fs::write(&waypoints, saved).unwrap();
        let old = read("server:a").unwrap();
        let pairs = |map: &BTreeMap<String, String>| {
            Vec::from_iter(map.iter().map(|(k, v)| format!("{k}={v}")))
        };
        assert_eq!(pairs(&old.options), ["map_zoom=3", "minimap=true"]);
        assert_eq!(pairs(&old.keys), ["menu=N"]);
        let points = Vec::from_iter(
            (old.waypoints.iter()).map(|p| (p.name.as_str(), p.position, p.dimension)),
        );
        assert_eq!(
            points,
            [("Home", [-14, 65, 22], 0), ("Portal", [4, 60, 18], -1)]
        );
        // Another world has the options and none of the waypoints.
        assert_eq!(read("server:b").unwrap().waypoints, []);
        assert_eq!(std::fs::read_to_string(&options).unwrap(), text);
        let _ = std::fs::remove_dir_all(root);
    }
}
