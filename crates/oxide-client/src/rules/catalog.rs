//! The option catalog: every world rule there is, with its kind, the versions that had it and
//! whether Oxide can do it. It is data, `data/rulesets/catalog.json`, read once.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};

/// The screen an option is listed on. Terrain, structures, ores and vegetation make the land, and are fixed once a
/// world has been made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Mechanics,
    /// Blocks and items.
    Content,
    Terrain,
    Structures,
    Ores,
    Mobs,
    Vegetation,
}

impl Category {
    pub const ALL: [Self; 7] = [
        Self::Mechanics,
        Self::Content,
        Self::Terrain,
        Self::Structures,
        Self::Ores,
        Self::Mobs,
        Self::Vegetation,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Mechanics => "mechanics",
            Self::Content => "content",
            Self::Terrain => "terrain",
            Self::Structures => "structures",
            Self::Ores => "ores",
            Self::Mobs => "mobs",
            Self::Vegetation => "vegetation",
        }
    }

    /// The options of world generation: a rule set's `terrain` version gives these.
    pub fn worldgen(self) -> bool {
        !matches!(self, Self::Mechanics | Self::Content | Self::Mobs)
    }
}

/// What values an option takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool,
    /// One of these names.
    Choice(Vec<String>),
    Int {
        min: i64,
        max: i64,
        step: i64,
    },
    Float {
        min: f64,
        max: f64,
        step: f64,
    },
    /// `"default"`, or a list of the catalog's biome names.
    Biomes,
}

/// The versions something was in, both ends included. `None` is "always" at that end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub since: Option<String>,
    pub until: Option<String>,
}

impl Span {
    /// Whether `version`, a version id, is in it. A version the timeline lacks is in none.
    pub fn holds(&self, version: &str) -> bool {
        let Some(at) = super::preset::position(version) else {
            return false;
        };
        let reached = |id: &Option<String>, order: fn(usize, usize) -> bool| match id {
            None => true,
            Some(id) => super::preset::position(id).is_some_and(|edge| order(at, edge)),
        };
        reached(&self.since, |at, since| at >= since)
            && reached(&self.until, |at, until| at <= until)
    }
}

/// What is known of one name of a choice.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceInfo {
    pub span: Span,
    /// Oxide can do it.
    pub implemented: bool,
}

/// One option.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub category: Category,
    pub label: String,
    pub kind: Kind,
    /// The versions that had it. For a choice, each name may have a span of its own.
    pub span: Span,
    /// Oxide can do it. One that it can't is shown, and can't be turned on.
    pub implemented: bool,
    /// Fixed once the world has been made.
    pub frozen: bool,
    pub hint: String,
    /// For an option fixed at a world's making that was added after worlds were made: the
    /// value that makes the land as it was made before there was the option, which a world
    /// whose file has no value for it is given. `None` is Beta 1.7.3's value.
    pub legacy: Option<Value>,
    choices: BTreeMap<String, ChoiceInfo>,
}

impl Entry {
    /// Why `value` is no value of this option, by the option's key.
    pub fn check(&self, value: &Value) -> Result<()> {
        let key = &self.key;
        match &self.kind {
            Kind::Bool => ensure!(value.is_boolean(), "{key} must be true or false"),
            Kind::Choice(names) => {
                let fits = value
                    .as_str()
                    .is_some_and(|name| names.iter().any(|n| n == name));
                ensure!(fits, "{key} must be one of \"{}\"", names.join("\", \""));
            }
            Kind::Int { min, max, step } => {
                let Some(number) = value.as_i64() else {
                    bail!("{key} must be a whole number");
                };
                ensure!(
                    (*min..=*max).contains(&number),
                    "{key} must be from {min} to {max}"
                );
                ensure!(
                    (number - min) % step == 0,
                    "{key} must be {min} plus a multiple of {step}"
                );
            }
            Kind::Float { min, max, .. } => {
                let Some(number) = value.as_f64() else {
                    bail!("{key} must be a number");
                };
                ensure!(
                    (*min..=*max).contains(&number),
                    "{key} must be from {min} to {max}"
                );
            }
            Kind::Biomes => {
                let known = &catalog().biomes;
                let fits = match value {
                    Value::String(word) => word == "default",
                    Value::Array(names) => names
                        .iter()
                        .all(|name| name.as_str().is_some_and(|n| known.iter().any(|k| k == n))),
                    _ => false,
                };
                ensure!(
                    fits,
                    "{key} must be \"default\" or a list of biomes: {}",
                    known.join(", ")
                );
            }
        }
        Ok(())
    }

    /// Whether the option itself was in `version`, whatever it was set to: a choice was if
    /// any of its names was.
    pub fn exists_in(&self, version: &str) -> bool {
        match &self.kind {
            Kind::Choice(names) => names
                .iter()
                .any(|name| self.available(&Value::String(name.clone()), version)),
            _ => self.span.holds(version),
        }
    }

    /// Whether `version` could have had the option at `value`. Off is in every version.
    pub fn available(&self, value: &Value, version: &str) -> bool {
        match value {
            Value::Bool(false) => super::preset::position(version).is_some(),
            Value::String(name) if matches!(self.kind, Kind::Choice(_)) => {
                self.span.holds(version)
                    && self
                        .choices
                        .get(name)
                        .is_none_or(|choice| choice.span.holds(version))
            }
            _ => self.span.holds(version),
        }
    }

    /// The span that keeps the option at `value` out of `version`, for saying when it came or
    /// went: the option's own, or that of a choice's name. `None` where `available` holds.
    pub fn missing_span(&self, value: &Value, version: &str) -> Option<&Span> {
        if self.available(value, version) {
            return None;
        }
        if !self.span.holds(version) {
            return Some(&self.span);
        }
        match value {
            Value::String(name) => self.choices.get(name).map(|choice| &choice.span),
            _ => Some(&self.span),
        }
    }

    /// Whether Oxide can do the option at `value`. Off it always can.
    pub fn can_be(&self, value: &Value) -> bool {
        match value {
            Value::Bool(false) => true,
            Value::String(name) if matches!(self.kind, Kind::Choice(_)) => {
                self.implemented
                    && self
                        .choices
                        .get(name)
                        .is_none_or(|choice| choice.implemented)
            }
            _ => self.implemented,
        }
    }

    /// What is used in place of a value Oxide can't do: off, or the first name it can.
    /// `None` where nothing stands in, which no option of the catalog is (a test says so).
    pub fn fallback(&self) -> Option<Value> {
        match &self.kind {
            Kind::Bool => Some(Value::Bool(false)),
            Kind::Choice(names) => names
                .iter()
                .map(|name| Value::String(name.clone()))
                .find(|name| self.can_be(name)),
            _ => None,
        }
    }
}

/// Every option, in the order they are listed.
pub struct Catalog {
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
    /// The biome names a `Kind::Biomes` value may hold.
    pub biomes: Vec<String>,
}

impl Catalog {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.index.get(key).map(|at| &self.entries[*at])
    }

    /// The options of one category, in order.
    pub fn of(&self, category: Category) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.category == category)
    }

    fn parse(text: &str) -> Result<Self> {
        let root: Value = serde_json::from_str(text)?;
        ensure!(root["format"] == 1, "Unknown catalog format");
        let biomes = strings(&root["biomes"]).context("biomes")?;
        let mut entries = Vec::new();
        let mut index = HashMap::new();
        for option in root["options"].as_array().context("options")? {
            let entry = entry(option).with_context(|| format!("Option {}", option["key"]))?;
            ensure!(
                index.insert(entry.key.clone(), entries.len()).is_none(),
                "Option {} is listed twice",
                entry.key
            );
            entries.push(entry);
        }
        Ok(Self {
            entries,
            index,
            biomes,
        })
    }
}

fn strings(value: &Value) -> Result<Vec<String>> {
    value
        .as_array()
        .context("Not a list")?
        .iter()
        .map(|name| name.as_str().map(str::to_owned).context("Not a name"))
        .collect()
}

fn span(value: &Value) -> Result<Span> {
    let id = |name: &str| match &value[name] {
        Value::Null => Ok(None),
        Value::String(id) => Ok(Some(id.clone())),
        _ => bail!("{name} must be a version or null"),
    };
    Ok(Span {
        since: id("since")?,
        until: id("until")?,
    })
}

fn entry(option: &Value) -> Result<Entry> {
    let text = |name: &str| {
        option[name]
            .as_str()
            .map(str::to_owned)
            .with_context(|| format!("No {name}"))
    };
    let flag = |name: &str| option[name].as_bool().with_context(|| format!("No {name}"));
    let category = text("category")?;
    let category = Category::ALL
        .into_iter()
        .find(|c| c.id() == category)
        .context("Unknown category")?;
    let kind = match &option["kind"] {
        Value::String(kind) if kind == "bool" => Kind::Bool,
        Value::String(kind) if kind == "biomes" => Kind::Biomes,
        Value::Object(kind) if kind.contains_key("choice") => {
            Kind::Choice(strings(&kind["choice"])?)
        }
        Value::Object(kind) if kind.contains_key("int") => {
            let whole = |name: &str| kind["int"][name].as_i64();
            let (min, max) = (whole("min").context("min")?, whole("max").context("max")?);
            let step = whole("step").unwrap_or(1);
            ensure!(min <= max && step > 0, "An empty range");
            Kind::Int { min, max, step }
        }
        Value::Object(kind) if kind.contains_key("float") => {
            let number = |name: &str| kind["float"][name].as_f64();
            let (min, max) = (number("min").context("min")?, number("max").context("max")?);
            ensure!(min <= max, "An empty range");
            Kind::Float {
                min,
                max,
                step: number("step").unwrap_or(0.),
            }
        }
        _ => bail!("Unknown kind"),
    };
    let mut choices = BTreeMap::new();
    if let Some(listed) = option.get("choices") {
        let Kind::Choice(names) = &kind else {
            bail!("Only a choice has choices");
        };
        for (name, info) in listed.as_object().context("choices")? {
            ensure!(names.contains(name), "{name} is not one of its choices");
            let info = ChoiceInfo {
                span: span(info)?,
                implemented: info.get("implemented").and_then(Value::as_bool) != Some(false),
            };
            choices.insert(name.clone(), info);
        }
    }
    Ok(Entry {
        key: text("key")?,
        category,
        label: text("label")?,
        kind,
        span: span(option)?,
        implemented: flag("implemented")?,
        frozen: flag("frozen")?,
        hint: text("hint")?,
        legacy: option.get("legacy").filter(|value| !value.is_null()).cloned(),
        choices,
    })
}

/// The catalog. It is part of the program, so one that doesn't read is a bug (and a test).
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        Catalog::parse(include_str!("../../../../data/rulesets/catalog.json"))
            .expect("data/rulesets/catalog.json")
    })
}
