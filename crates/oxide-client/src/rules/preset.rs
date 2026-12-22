//! The versions of the game the rules know, each one's values (the built-in presets), and
//! `RuleSet`: what is saved for a world or as a preset of the user's. All of it is data in
//! `data/rulesets`: `versions.json` and a file of values for each version that is a preset.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

/// The version a world with no rules is played as.
pub const DEFAULT: &str = "b1.7.3";
/// The format of a values file and of a rule set.
const FORMAT: i64 = 1;

/// The values files. A version added later is a line of `versions.json`, its file and its
/// line here.
const FILES: [(&str, &str); 4] = [
    (
        "a1.2.6",
        include_str!("../../../../data/rulesets/a1.2.6.json"),
    ),
    (
        "b1.7.3",
        include_str!("../../../../data/rulesets/b1.7.3.json"),
    ),
    (
        "b1.8.1",
        include_str!("../../../../data/rulesets/b1.8.1.json"),
    ),
    ("1.0", include_str!("../../../../data/rulesets/1.0.json")),
];

/// A version of the game, in the timeline `since` and `until` are measured on.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub id: String,
    pub name: String,
    /// What is said of it was not checked against its source.
    pub approximate: bool,
    /// It has values of its own, and can be the base of a rule set. The others only date
    /// an option.
    pub preset: bool,
}

/// A version's value for every option of the catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Its numbers were not checked against that version's source.
    pub approximate: bool,
    pub values: Map<String, Value>,
}

struct Data {
    timeline: Vec<Version>,
    presets: Vec<Preset>,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| read().expect("data/rulesets"))
}

fn read() -> Result<Data> {
    let listed: Value =
        serde_json::from_str(include_str!("../../../../data/rulesets/versions.json"))?;
    let mut timeline = Vec::new();
    let mut presets = Vec::new();
    for version in listed.as_array().context("versions.json is not a list")? {
        let text = |name: &str| {
            version[name]
                .as_str()
                .map(str::to_owned)
                .with_context(|| format!("A version has no {name}"))
        };
        let version = Version {
            id: text("id")?,
            name: text("name")?,
            approximate: version["approximate"].as_bool().unwrap_or(false),
            preset: version["preset"].as_bool().unwrap_or(true),
        };
        ensure!(
            timeline.iter().all(|v: &Version| v.id != version.id),
            "{} is listed twice",
            version.id
        );
        if version.preset {
            let (_, file) = FILES
                .iter()
                .find(|(id, _)| *id == version.id)
                .with_context(|| format!("{} has no values file", version.id))?;
            presets.push(preset(&version, file).with_context(|| version.id.clone())?);
        }
        timeline.push(version);
    }
    Ok(Data { timeline, presets })
}

fn preset(version: &Version, file: &str) -> Result<Preset> {
    let root: Value = serde_json::from_str(file)?;
    ensure!(root["format"] == FORMAT, "Unknown format");
    ensure!(
        root["id"] == version.id.as_str(),
        "The file is of another id"
    );
    Ok(Preset {
        id: version.id.clone(),
        name: root["name"].as_str().context("No name")?.into(),
        description: root["description"].as_str().unwrap_or("").into(),
        approximate: root["approximate"].as_bool().unwrap_or(version.approximate),
        values: root["values"].as_object().context("No values")?.clone(),
    })
}

/// Every version, oldest first.
pub fn timeline() -> &'static [Version] {
    &data().timeline
}

/// Where a version is in the timeline.
pub fn position(id: &str) -> Option<usize> {
    timeline().iter().position(|version| version.id == id)
}

/// The built-in presets, oldest first.
pub fn presets() -> &'static [Preset] {
    &data().presets
}

pub fn find(id: &str) -> Option<&'static Preset> {
    presets().iter().find(|preset| preset.id == id)
}

/// What is saved: a version to start from, another for the land if it is to differ, and
/// what was changed from them.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleSet {
    pub name: String,
    /// The version every option starts from.
    pub base: String,
    /// The version the options of world generation start from instead, if not `base`.
    pub terrain: Option<String>,
    /// Changed options by key. One this build does not know is kept, and written back.
    pub overrides: Map<String, Value>,
    /// A world's own: the value of every option that was fixed when it was made, as they
    /// resolved then (`Rules::pinned`). Where it is there, the land is made by these and not
    /// by `base`, `terrain` and `overrides`, so that a preset or an Oxide that changes later
    /// changes no world that exists. A preset has none.
    pub worldgen: Option<Map<String, Value>>,
    /// What else the file held, which a newer build may have written: kept too.
    extra: Map<String, Value>,
}

impl Default for RuleSet {
    fn default() -> Self {
        Self::of(DEFAULT)
    }
}

impl RuleSet {
    /// A version as it is, named after it.
    pub fn of(version: &str) -> Self {
        Self {
            name: find(version).map_or(version, |preset| &preset.name).into(),
            base: version.into(),
            terrain: None,
            overrides: Map::new(),
            worldgen: None,
            extra: Map::new(),
        }
    }

    /// The rule set as a preset keeps it: a start and what was changed from it, with no
    /// world's fixed values.
    pub fn unpinned(&self) -> Self {
        Self {
            worldgen: None,
            ..self.clone()
        }
    }

    /// The version the options of world generation start from.
    pub fn terrain(&self) -> &str {
        self.terrain.as_deref().unwrap_or(&self.base)
    }

    /// Reads a file's text. The values of `overrides` are checked when the set is resolved,
    /// so that a key of a newer build is no error here.
    pub fn parse(text: &str) -> Result<Self> {
        Self::from_json(serde_json::from_str(text).context("Not JSON")?)
    }

    pub fn from_json(value: Value) -> Result<Self> {
        let Value::Object(mut fields) = value else {
            bail!("Not a set of rules");
        };
        match fields.remove("format") {
            None => {}
            Some(format) => {
                let format = format.as_i64().context("format must be a number")?;
                ensure!(
                    (1..=FORMAT).contains(&format),
                    "Format {format} is of a newer version of Oxide"
                );
            }
        }
        let mut text = |name: &str| match fields.remove(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => bail!("{name} must be text"),
        };
        let name = text("name")?.unwrap_or_default();
        let base = text("base")?.context("No base version")?;
        let terrain = text("terrain")?;
        let overrides = match fields.remove("overrides") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(overrides)) => overrides,
            Some(_) => bail!("overrides must be a set of options"),
        };
        let worldgen = match fields.remove("worldgen") {
            None | Some(Value::Null) => None,
            Some(Value::Object(values)) => Some(values),
            Some(_) => bail!("worldgen must be a set of options"),
        };
        Ok(Self {
            name,
            base,
            terrain,
            overrides,
            worldgen,
            extra: fields,
        })
    }

    pub fn to_json(&self) -> Value {
        let mut fields = self.extra.clone();
        fields.insert("format".into(), json!(FORMAT));
        fields.insert("name".into(), json!(self.name));
        fields.insert("base".into(), json!(self.base));
        if let Some(terrain) = &self.terrain {
            fields.insert("terrain".into(), json!(terrain));
        }
        fields.insert("overrides".into(), Value::Object(self.overrides.clone()));
        if let Some(worldgen) = &self.worldgen {
            fields.insert("worldgen".into(), Value::Object(worldgen.clone()));
        }
        Value::Object(fields)
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(&self.to_json()).unwrap_or_default();
        text.push('\n');
        text
    }
}
