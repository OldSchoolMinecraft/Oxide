//! The World Rules screen (Create New World > World Rules..., and the pause menu of a world of
//! one's own) and its list of saved presets. The rules themselves are `crate::rules`: this
//! lists the catalog a category at a time, and keeps the rule set being chosen.
//!
//! An option is shown in one of three ways, never mixed up: with its value, which is marked
//! `(!)` where the chosen version of the game had no such thing; and, for what Oxide can't
//! do, as a button that can't be pressed and says so. A value changed from the version's own
//! starts with `*`.

use super::{layout::Add, *};
use crate::assets::late_textures::JAR_NAME;
use crate::rules::{Category, Entry, Kind, Note, RuleSet, catalog, preset, store};
use serde_json::{Map, Value, json};
use winit::keyboard::KeyCode;

/// The category tabs, in `Category::ALL`'s order, and how wide each is.
const TABS: [(&str, f32); 7] = [
    ("Mechanics", 55.),
    ("Items", 31.),
    ("Terrain", 43.),
    ("Structures", 61.),
    ("Ores", 29.),
    ("Mobs", 28.),
    ("Vegetation", 57.),
];
/// What a button calls an option whose name, with its value, there is no room for: the parts
/// of the name on the left are said as those on the right. The hint has the whole of it.
const SHORT: [(&str, &str); 25] = [
    (": smallest group", " pack min"),
    (": largest group", " pack max"),
    ("Attack cooldown: not in Oxide yet", "Attack cooldown: not yet"),
    ("Armour and bow wear", "Wear"),
    ("Brick stairs and slabs", "Brick stairs"),
    ("Glass panes and iron bars", "Panes and bars"),
    ("Beef, chicken and rotten flesh", "More meats"),
    ("Huge mushrooms from bone meal", "Huge mushrooms"),
    ("Mushroom stew in any order", "Stew any order"),
    ("Monster drops for brewing", "Monster drops"),
    ("Ender pearls and eyes of ender", "Ender items"),
    ("End stone and the dragon egg", "End blocks"),
    ("Terrain generator", "Terrain"),
    ("Zombie pigmen", "Pigmen"),
    ("Magma cubes", "Magma"),
    ("Mooshrooms", "Shrooms"),
    ("Lapis lazuli", "Lapis"),
    ("Structures of their own blocks", "Own blocks"),
    ("Item and recipe browser", "Item browser"),
    ("Animals with new chunks", "Chunk animals"),
    ("Animal spawn interval", "Animal interval"),
    ("Abandoned mineshafts", "Mineshafts"),
    ("Health regeneration", "Regeneration"),
    ("Dungeon attempts", "Dungeon tries"),
    ("Water lake rarity", "Water lakes 1 in"),
];
/// The World Rules screen's arrow keys, and the others it takes from the name field.
pub enum RulesKey {
    /// Not one of them: the field's, or whoever's it was.
    Pass,
    Taken,
    Does(Action),
}
/// One of the places for an option on the screen, two to a row.
enum Cell {
    Option(usize, &'static Entry),
    /// While a mob's biomes are chosen: the biome's place in the catalog's list.
    Biome(usize),
}
/// The top of the options' first row, and how far apart the rows are.
const GRID_TOP: f32 = 60.;
const ROW: f32 = 22.;
/// The top of the preset list's first row.
const LIST_TOP: f32 = 32.;
/// The longest name a preset is saved under: a world's name is as long.
pub(super) const NAME_LENGTH: usize = 32;

/// The rows of options a screen this high has room for: five at the smallest, 240.
fn grid_rows(h: f32) -> usize {
    (((h - 120.) / ROW).floor() as usize).clamp(1, 8)
}

/// The rows of presets a screen this high has room for.
fn list_rows(h: f32) -> usize {
    (((h - 96.) / ROW).floor() as usize).clamp(1, 10)
}

/// Where the lines under the options go: the first one's top, and how many there is room for.
fn note_lines(h: f32) -> (f32, usize) {
    let top = GRID_TOP + grid_rows(h) as f32 * ROW;
    (top + 1., ((h - 50. - top) / 10.).floor().max(0.) as usize)
}

/// The preset name's field: the black of it, inside its border.
fn name_rect(w: f32, h: f32) -> [f32; 4] {
    [(w / 2.).floor() - 154., h - 47., 94., 18.]
}

/// A version's name, or its id where the timeline has no such version.
fn version_name(id: &str) -> &str {
    let known = preset::timeline().iter().find(|version| version.id == id);
    known.map_or(id, |version| &version.name)
}

/// A value as a button shows it.
fn value_text(value: &Value) -> String {
    match value {
        Value::Bool(true) => "ON".into(),
        Value::Bool(false) => "OFF".into(),
        Value::String(name) => {
            let mut letters = name.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            first
                .into_iter()
                .chain(letters.map(|c| if c == '_' { ' ' } else { c }))
                .collect()
        }
        Value::Array(names) => match names.len() {
            0 => "None".into(),
            1 => "1 biome".into(),
            many => format!("{many} biomes"),
        },
        other => other.to_string(),
    }
}

/// `label` in no more than `width`: what comes before its last colon is cut short, so that
/// the value after it stays whole.
fn fit_valued(label: &str, b: &Builder<'_>, width: f32) -> String {
    if b.width(label) <= width {
        return label.into();
    }
    match label.rsplit_once(": ") {
        Some((name, value)) => {
            let rest = format!(": {value}");
            format!("{}{rest}", fit(name, b, width - b.width(&rest)))
        }
        None => fit(label, b, width),
    }
}

/// `fit_valued`, with the option's shorter name where the whole of it has no room.
fn fit_label(label: &str, b: &Builder<'_>, width: f32) -> String {
    let mut short = label.to_owned();
    for (long, said) in SHORT {
        if b.width(&short) <= width {
            break;
        }
        short = short.replace(long, said);
    }
    fit_valued(&short, b, width)
}

/// The biomes of a mob the Nether has: ones of the Overworld it spawns in besides.
fn of_the_nether(entry: &Entry) -> bool {
    matches!(
        entry.key.as_str(),
        "mobs.ghast.biomes" | "mobs.zombie_pigman.biomes"
    )
}

/// What the World Rules screens show: the rule set being chosen, and where the screen is.
pub struct RulesPanel {
    /// The rules being chosen: a new world's, or the running world's.
    pub set: RuleSet,
    /// The running world's rules as they were when the screen opened, while it is that
    /// world's rules that are shown. `None` for a new world's.
    original: Option<RuleSet>,
    /// A new world's rules as they were when the screen opened, which Cancel puts back.
    draft: Option<RuleSet>,
    /// Wheel movement that has not come to a whole notch yet: a trackpad's is in small parts.
    wheel: f32,
    /// The folder of the world being played, which its rules are saved in.
    pub folder: Option<std::path::PathBuf>,
    /// Singleplayer worlds are run on a Java server, which has rules of its own.
    pub server: bool,
    category: usize,
    page: usize,
    /// What the last thing done came to, and whether it failed.
    notice: (String, bool),
    presets: Vec<store::UserPreset>,
    preset_selected: Option<usize>,
    preset_page: usize,
    /// The option whose biomes are being chosen, by its place in the catalog.
    biomes: Option<usize>,
    /// The place on the page the arrow keys have come to, until the pointer moves.
    keyed: Option<usize>,
    /// No Release 1.0 jar was found to take the newer blocks' pictures from.
    pub(crate) no_jar: bool,
    /// What `set` asks of every option, by key, and what it does not get.
    values: Map<String, Value>,
    notes: Vec<Note>,
}

impl Default for RulesPanel {
    fn default() -> Self {
        let mut panel = Self {
            set: RuleSet::default(),
            original: None,
            draft: None,
            wheel: 0.,
            folder: None,
            server: false,
            category: 0,
            page: 0,
            notice: (String::new(), false),
            presets: Vec::new(),
            preset_selected: None,
            preset_page: 0,
            biomes: None,
            keyed: None,
            no_jar: false,
            values: Map::new(),
            notes: Vec::new(),
        };
        panel.refresh();
        panel
    }
}

impl RulesPanel {
    /// The rules shown are a running world's: how its land is made can't be changed.
    pub fn live(&self) -> bool {
        self.original.is_some()
    }

    /// Starts over for a new world: Beta 1.7.3, with nothing changed.
    pub fn start_new(&mut self, server: bool) {
        self.set = RuleSet::default();
        self.original = None;
        self.draft = None;
        self.server = server;
        self.opened();
    }

    /// The World Rules screen is opened on a new world's rules: they are remembered as they
    /// stand, for Cancel.
    pub fn keep_draft(&mut self) {
        self.draft = Some(self.set.clone());
        self.opened();
    }

    /// Cancel on a new world's rules: as they were when the screen opened.
    pub fn drop_draft(&mut self) {
        if let Some(draft) = self.draft.take() {
            self.set = draft;
            self.refresh();
        }
    }

    /// Says `error` in the lines under the options, where there is room for the whole of it.
    pub fn fail(&mut self, error: String) {
        self.notice = (error, true);
    }

    /// Shows the rules of the world being played.
    pub fn start_live(&mut self, set: RuleSet) {
        // What was fixed when the world was made is held as it resolves for the world now,
        // so that nothing done on the screen can come to other land. A file from before
        // such values were written gains them when it is next saved.
        let set = crate::rules::pinned(&set).unwrap_or(set);
        self.original = Some(set.clone());
        self.draft = None;
        self.set = set;
        self.server = false;
        self.opened();
    }

    fn opened(&mut self) {
        self.category = 0;
        self.page = 0;
        (self.biomes, self.keyed) = (None, None);
        self.no_jar = crate::assets::late_textures::sheets().is_none();
        self.notice.0.clear();
        self.refresh();
    }

    /// The running world's rules were changed here. A name typed for a preset is no change
    /// to the world.
    pub fn changed(&self) -> bool {
        // A terrain version named that is the base is the same rules as none named.
        let plain = |set: &RuleSet| {
            let mut set = set.clone();
            if set.terrain.as_deref() == Some(set.base.as_str()) {
                set.terrain = None;
            }
            set.name.clear();
            set
        };
        (self.original.as_ref()).is_some_and(|was| plain(was) != plain(&self.set))
    }

    /// The rule set is Beta 1.7.3 untouched, which a world needs no file for.
    pub fn is_default(&self) -> bool {
        self.set.base == preset::DEFAULT
            && self.set.terrain() == preset::DEFAULT
            && self.set.overrides.is_empty()
    }

    /// What the Create New World screen says of the rules: the version, or that it was
    /// changed.
    pub fn summary(&self) -> &str {
        if self.custom() || self.set.terrain() != self.set.base {
            "Custom"
        } else {
            version_name(&self.set.base)
        }
    }

    /// Something was changed from the versions' own values.
    fn custom(&self) -> bool {
        let known = |key: &String| catalog().get(key).is_some();
        self.set.overrides.keys().any(known)
    }

    /// The version an option starts from: the terrain's, for the options of world generation.
    fn version(&self, entry: &Entry) -> &str {
        if entry.category.worldgen() {
            self.set.terrain()
        } else {
            &self.set.base
        }
    }

    /// The value that version has for an option.
    fn default_value(&self, entry: &Entry) -> Option<&'static Value> {
        preset::find(self.version(entry))?.values.get(&entry.key)
    }

    /// An option of a running world that was fixed when the world was made.
    fn locked(&self, entry: &Entry) -> bool {
        self.live() && (entry.frozen || entry.category.worldgen())
    }

    /// Works out again what the rule set asks for, after any change to it.
    fn refresh(&mut self) {
        let mut values = Map::new();
        for entry in catalog().entries() {
            // A world's fixed value is the one it has, whatever else its rules say.
            let pins = self.set.worldgen.as_ref().filter(|_| entry.frozen);
            let own = match pins {
                Some(pins) => pins.get(&entry.key),
                None => self.set.overrides.get(&entry.key),
            };
            if let Some(value) = own.or_else(|| self.default_value(entry)) {
                values.insert(entry.key.clone(), value.clone());
            }
        }
        self.values = values;
        // The whole of it is resolved, so what only the typed rules refuse is said here too.
        self.notes = match crate::rules::Rules::resolve(&self.set) {
            Ok(rules) => rules.notes().to_vec(),
            Err(error) => vec![Note {
                key: String::new(),
                text: format!("{error:#}"),
            }],
        };
    }

    /// The value an option is played at: what was asked for, or what stands in for it where
    /// Oxide can't do that.
    fn shown(&self, entry: &Entry) -> Option<Value> {
        let value = self.values.get(&entry.key)?;
        if entry.can_be(value) {
            Some(value.clone())
        } else {
            entry.fallback()
        }
    }

    /// An option's button.
    fn label(&self, entry: &Entry) -> String {
        if !entry.implemented {
            return format!("{}: not in Oxide yet", entry.label);
        }
        let Some(value) = self.shown(entry) else {
            return entry.label.clone();
        };
        format!(
            "{}{}: {}{}",
            if self.set.overrides.contains_key(&entry.key) {
                "*"
            } else {
                ""
            },
            entry.label,
            value_text(&value),
            if entry.available(&value, self.version(entry)) {
                ""
            } else {
                " (!)"
            },
        )
    }

    /// Whether a click may change an option at all.
    fn editable(&self, entry: &Entry) -> bool {
        if !entry.implemented || self.locked(entry) {
            return false;
        }
        match &entry.kind {
            Kind::Bool | Kind::Int { .. } | Kind::Float { .. } | Kind::Biomes => true,
            // A choice of one is none.
            Kind::Choice(names) => {
                let possible = |name: &&String| entry.can_be(&Value::String((*name).clone()));
                names.iter().filter(possible).count() > 1
            }
        }
    }

    /// Whether a number is at the least it may be, and at the most.
    fn at_ends(&self, entry: &Entry) -> (bool, bool) {
        let number = self.shown(entry).and_then(|value| value.as_f64());
        let Some(number) = number else {
            return (true, true);
        };
        match entry.kind {
            Kind::Int { min, max, .. } => (number <= min as f64, number >= max as f64),
            Kind::Float { min, max, .. } => (number <= min, number >= max),
            _ => (true, true),
        }
    }

    /// Sets an option. A value that is the version's own is no change, and is not kept as one.
    fn put(&mut self, entry: &Entry, value: Value) {
        if self.default_value(entry) == Some(&value) {
            self.set.overrides.remove(&entry.key);
        } else {
            self.set.overrides.insert(entry.key.clone(), value);
        }
        self.notice.0.clear();
        self.refresh();
    }

    /// A click on an option's button: a switch turns, a choice goes to its next name that
    /// Oxide can do, and a mob's biomes are opened to choose from.
    pub fn change(&mut self, index: usize) {
        self.turn(index, true);
    }

    /// `change`, or a choice's name before in place of its next.
    fn turn(&mut self, index: usize, forward: bool) {
        let Some(entry) = catalog().entries().get(index) else {
            return;
        };
        if !self.editable(entry) {
            return;
        }
        let Some(now) = self.shown(entry) else {
            return;
        };
        let next = match &entry.kind {
            Kind::Bool => Value::Bool(now.as_bool() != Some(true)),
            Kind::Choice(names) => {
                let at = names.iter().position(|name| now.as_str() == Some(name));
                let at = at.unwrap_or(names.len() - 1);
                let next = (1..=names.len())
                    .map(|step| if forward { step } else { names.len() - step })
                    .map(|step| Value::String(names[(at + step) % names.len()].clone()))
                    .find(|name| entry.can_be(name));
                match next {
                    Some(next) => next,
                    None => return,
                }
            }
            Kind::Biomes => {
                (self.biomes, self.keyed, self.page) = (Some(index), None, 0);
                return;
            }
            _ => return,
        };
        self.put(entry, next);
    }

    /// The option whose biomes are being chosen.
    fn choosing(&self) -> Option<&'static Entry> {
        catalog().entries().get(self.biomes?)
    }

    /// Whether the mob being chosen for spawns in a biome. One that is not limited spawns in
    /// all of them, but for the Nether's, which are then in none.
    fn in_biome(&self, entry: &Entry, biome: usize) -> bool {
        match self.values.get(&entry.key) {
            Some(Value::Array(names)) => {
                let name = catalog().biomes.get(biome);
                names.iter().any(|n| n.as_str() == name.map(String::as_str))
            }
            _ => !of_the_nether(entry),
        }
    }

    /// A biome's button: the mob spawns there, or no more. `None` is every biome's: the mob
    /// is limited to none.
    pub fn toggle_biome(&mut self, biome: Option<usize>) {
        let Some(entry) = self.choosing() else {
            return;
        };
        let all = &catalog().biomes;
        let names: Vec<&String> = (all.iter().enumerate())
            .filter(|(at, _)| self.in_biome(entry, *at) != (biome == Some(*at)))
            .map(|(_, name)| name)
            .collect();
        // What is no limit is written as none.
        let whole = if of_the_nether(entry) { 0 } else { all.len() };
        let value = if biome.is_none() || names.len() == whole {
            json!("default")
        } else {
            json!(names)
        };
        self.put(entry, value);
    }

    /// Back from a mob's biomes to the options, at the page it is on.
    pub fn leave_biomes(&mut self, size: (u32, u32)) {
        let was = self.biomes.take();
        self.keyed = None;
        let (_, (_, h)) = gui_size(size);
        let at = self.entries().iter().position(|(at, _)| Some(*at) == was);
        self.page = at.unwrap_or(0) / (grid_rows(h) * 2);
    }

    /// The pointer was moved: it, and not the arrow keys, says what is pointed at.
    pub fn leave_keys(&mut self) {
        self.keyed = None;
    }

    /// A number's - or + button: a step of the catalog's down or up, ten of them with
    /// `fast`, and no further than the option goes.
    pub fn step(&mut self, index: usize, up: bool, fast: bool) {
        let Some(entry) = catalog().entries().get(index) else {
            return;
        };
        if !self.editable(entry) {
            return;
        }
        let Some(now) = self.shown(entry) else {
            return;
        };
        let times = if fast { 10 } else { 1 };
        let next = match entry.kind {
            Kind::Int { min, max, step } => {
                let Some(now) = now.as_i64() else { return };
                let moved = step * times * if up { 1 } else { -1 };
                let next = now.saturating_add(moved).clamp(min, max);
                // The catalog's numbers are its least plus whole steps.
                json!(min + (next - min) / step * step)
            }
            Kind::Float { min, max, step } => {
                let Some(now) = now.as_f64() else { return };
                let step = if step > 0. { step } else { (max - min) / 20. };
                let moved = step * times as f64 * if up { 1. } else { -1. };
                json!((((now + moved).clamp(min, max)) * 10000.).round() / 10000.)
            }
            _ => return,
        };
        self.put(entry, next.clone());
        // A mob's smallest pack is never more than its largest: the other end follows.
        let pair = match entry.key.rsplit_once('.') {
            Some((mob, "group_min")) if up => Some(format!("{mob}.group_max")),
            Some((mob, "group_max")) if !up => Some(format!("{mob}.group_min")),
            _ => None,
        };
        if let Some(other) = pair.and_then(|key| catalog().get(&key))
            && let (Some(moved), Some(end)) = (
                next.as_i64(),
                self.shown(other).and_then(|value| value.as_i64()),
            )
            && (up && end < moved || !up && end > moved)
        {
            self.put(other, json!(moved));
        }
    }

    /// Forgets the changes to the options `gone` is true of. One of a newer build's, which
    /// this one does not know, is kept.
    fn forget(&mut self, gone: impl Fn(&Entry) -> bool) {
        self.set
            .overrides
            .retain(|key, _| catalog().get(key).is_none_or(|entry| !gone(entry)));
    }

    /// The built-in preset after `id`, the first after the last.
    fn next_preset(id: &str) -> Option<&'static preset::Preset> {
        let presets = preset::presets();
        let at = presets.iter().position(|preset| preset.id == id);
        presets.get(at.map_or(0, |at| (at + 1) % presets.len().max(1)))
    }

    /// The Preset button: the next version, as it was. The land stays as it is where it was
    /// chosen apart, and in a world that has been made.
    pub fn cycle_base(&mut self) {
        let Some(next) = Self::next_preset(&self.set.base) else {
            return;
        };
        if self.live() && self.set.terrain.is_none() {
            self.set.terrain = Some(self.set.base.clone());
        }
        let follows = self.set.terrain.is_none();
        self.forget(|entry| follows || !entry.category.worldgen());
        // A name of the player's own is kept; a version's goes with the version.
        let named = preset::presets().iter().any(|p| p.name == self.set.name);
        if named || self.set.name.is_empty() {
            self.set.name = next.name.clone();
        }
        self.set.base = next.id.clone();
        self.notice.0.clear();
        self.refresh();
    }

    /// The Terrain button: the next version's land, as that version made it.
    pub fn cycle_terrain(&mut self) {
        if self.live() {
            return;
        }
        let Some(next) = Self::next_preset(self.set.terrain()) else {
            return;
        };
        self.set.terrain = Some(next.id.clone());
        self.forget(|entry| entry.category.worldgen());
        self.notice.0.clear();
        self.refresh();
    }

    /// Reset: every option back to its version's value, but what a running world can't change.
    pub fn reset(&mut self) {
        let live = self.live();
        self.forget(|entry| !(live && (entry.frozen || entry.category.worldgen())));
        self.notice.0.clear();
        self.refresh();
    }

    /// Whether Reset has anything to put back.
    fn can_reset(&self) -> bool {
        self.set.overrides.keys().any(|key| {
            let entry = catalog().get(key);
            entry.is_some_and(|entry| !self.locked(entry))
        })
    }

    pub fn show_category(&mut self, category: usize) {
        self.category = category.min(Category::ALL.len() - 1);
        self.page = 0;
        (self.biomes, self.keyed) = (None, None);
    }

    /// What is on the page shown, two to a row.
    fn cells(&self, rows: usize) -> Vec<Cell> {
        let page = self.page.min(self.pages(rows) - 1);
        let all: Vec<Cell> = if self.choosing().is_some() {
            (0..catalog().biomes.len()).map(Cell::Biome).collect()
        } else {
            let entries = self.entries().into_iter();
            entries.map(|(at, entry)| Cell::Option(at, entry)).collect()
        };
        all.into_iter().skip(page * rows * 2).take(rows * 2).collect()
    }

    /// The options of the category shown, each with its place in the catalog.
    fn entries(&self) -> Vec<(usize, &'static Entry)> {
        let category = Category::ALL[self.category.min(Category::ALL.len() - 1)];
        let all = catalog().entries().iter().enumerate();
        all.filter(|(_, entry)| entry.category == category)
            .collect()
    }

    /// How many pages the category takes, `rows` rows of two to a page.
    fn pages(&self, rows: usize) -> usize {
        let listed = match self.choosing() {
            Some(_) => catalog().biomes.len(),
            None => self.entries().len(),
        };
        listed.div_ceil(rows * 2).max(1)
    }

    fn turn_page(&mut self, forward: bool, rows: usize) {
        let last = self.pages(rows) - 1;
        let page = self.page.min(last);
        self.page = if forward {
            (page + 1).min(last)
        } else {
            page.saturating_sub(1)
        };
        self.keyed = None;
    }

    /// Save Preset: the rule set, under its name, among the player's presets.
    pub fn save_preset(&mut self) {
        self.set.name = self.set.name.trim().to_owned();
        self.notice = match store::save_preset(&store::presets_root(), &self.set) {
            Ok(path) => {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                (format!("Saved the preset {} as {file}", self.set.name), false)
            }
            Err(error) => (format!("{error:#}"), true),
        };
    }

    /// Reads the list of the player's presets again.
    fn list_presets(&mut self) {
        self.preset_selected = None;
        self.presets = match store::list_presets(&store::presets_root()) {
            Ok(presets) => presets,
            Err(error) => {
                self.notice = (format!("{error:#}"), true);
                Vec::new()
            }
        };
    }

    pub fn pick_preset(&mut self, index: usize) {
        self.preset_selected = (index < self.presets.len()).then_some(index);
    }

    fn preset_pages(&self, rows: usize) -> usize {
        self.presets.len().div_ceil(rows).max(1)
    }

    fn turn_preset_page(&mut self, forward: bool, rows: usize) {
        let last = self.preset_pages(rows) - 1;
        let page = self.preset_page.min(last);
        self.preset_page = if forward {
            (page + 1).min(last)
        } else {
            page.saturating_sub(1)
        };
    }

    /// Takes the chosen preset as the rule set; false where there is none to take. A running
    /// world takes its mechanics and mobs, and keeps how its own land is made.
    pub fn load_preset(&mut self) -> bool {
        let chosen = self.preset_selected.and_then(|at| self.presets.get(at));
        let Some(Ok(mut set)) = chosen.map(|preset| preset.rules.clone()) else {
            return false;
        };
        if self.live() {
            // The world's own file with the preset's version, name and changes of what may
            // change: what the world's file holds that this build does not know stays, and
            // what the preset's does is not brought in.
            let free = |key: &String| {
                let entry = catalog().get(key);
                entry.is_some_and(|entry| !(entry.frozen || entry.category.worldgen()))
            };
            let mut world = self.set.clone();
            world.terrain = Some(self.set.terrain().to_owned());
            world.overrides.retain(|key, _| !free(key));
            let changes = set.overrides.iter().filter(|(key, _)| free(key));
            for (key, value) in changes {
                world.overrides.insert(key.clone(), value.clone());
            }
            world.base = std::mem::take(&mut set.base);
            world.name = std::mem::take(&mut set.name);
            set = world;
        }
        self.notice = (format!("Loaded the preset {}", set.name), false);
        self.set = set;
        self.page = 0;
        self.refresh();
        true
    }

    /// Deletes the chosen preset's file.
    pub fn delete_preset(&mut self) {
        let chosen = self.preset_selected.and_then(|at| self.presets.get(at));
        let Some(path) = chosen.map(|preset| preset.path.clone()) else {
            return;
        };
        let deleted = store::delete_preset(&store::presets_root(), &path);
        self.list_presets();
        if let Err(error) = deleted {
            self.notice = (format!("{error:#}"), true);
        }
    }

    fn preset_label(&self) -> String {
        if self.custom() {
            "Preset: Custom".into()
        } else {
            format!("Preset: {}", version_name(&self.set.base))
        }
    }

    /// The lines under the options, each with whether it is a warning: what was last done,
    /// what the rules can't apply to, and what they asked for and did not get.
    fn lines(&self) -> Vec<(String, bool)> {
        let mut lines = Vec::new();
        if !self.notice.0.is_empty() {
            lines.push(self.notice.clone());
        }
        if self.server {
            lines.push((
                "A Java server runs singleplayer worlds: these rules will not apply".into(),
                true,
            ));
        }
        let fixed = Category::ALL[self.category.min(Category::ALL.len() - 1)].worldgen();
        if self.live() && fixed {
            lines.push(("Fixed when the world was created".into(), false));
        }
        lines.extend(self.notes.iter().map(|note| (note.text.clone(), false)));
        if self.no_jar {
            lines.push((
                format!("Newer blocks' pictures: put {JAR_NAME} in assets"),
                false,
            ));
        }
        lines
    }

    /// What an option's button says while the pointer is on it.
    fn entry_hint(&self, entry: &Entry) -> String {
        let version = self.version(entry);
        let mut lines = Vec::new();
        if !entry.implemented {
            lines.push(format!("{}: not in Oxide yet.", entry.label));
            lines.push(entry.hint.clone());
            return lines.join("\n");
        }
        let shown = self.shown(entry);
        if let Some(value) = &shown {
            lines.push(format!("{}: {}", entry.label, value_text(value)));
            if let Some(span) = entry.missing_span(value, version) {
                let at = preset::position(version);
                let later = |id: &String| preset::position(id) > at;
                let name = version_name(version);
                lines.push(match (&span.since, &span.until) {
                    (Some(since), _) if later(since) => {
                        format!("Not in {name}: added in {}", version_name(since))
                    }
                    (_, Some(until)) => {
                        format!("Not in {name}: last in {}", version_name(until))
                    }
                    _ => format!("Not in {name}"),
                });
            }
        }
        if let Some(note) = self.notes.iter().find(|note| note.key == entry.key) {
            lines.push(note.text.clone());
        }
        lines.extend(crate::rules::idle::why(&entry.key, &self.values));
        lines.push(entry.hint.clone());
        if self.set.overrides.contains_key(&entry.key)
            && let Some(own) = self.default_value(entry)
        {
            lines.push(format!(
                "Changed from {}'s {}.",
                version_name(version),
                value_text(own)
            ));
        }
        if self.locked(entry) {
            lines.push("Fixed when the world was created.".into());
        } else if entry.kind == Kind::Biomes {
            lines.push("A click opens the biomes to choose from.".into());
        } else if matches!(entry.kind, Kind::Int { .. } | Kind::Float { .. }) {
            lines.push("Hold Shift to go ten steps at a time.".into());
        }
        lines.join("\n")
    }

    /// What a preset of the list says while the pointer is on it.
    fn preset_hint(&self, index: usize) -> Option<String> {
        Some(match &self.presets.get(index)?.rules {
            Ok(set) => {
                let changes = set.overrides.len();
                let mut hint = format!(
                    "{}, {changes} {}.",
                    version_name(&set.base),
                    if changes == 1 { "change" } else { "changes" }
                );
                if set.terrain() != set.base {
                    hint.push_str(&format!(" Terrain: {}.", version_name(set.terrain())));
                }
                hint
            }
            Err(error) => error.clone(),
        })
    }
}

pub(super) fn rules_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let panel = &gui.rules;
    let middle = (w / 2.).floor();
    let (left, right) = (middle - 155., middle + 5.);
    add(
        [left, 14., 150., 20.],
        &panel.preset_label(),
        true,
        Action::RulesPreset,
    );
    add(
        [right, 14., 150., 20.],
        &format!("Terrain: {}", version_name(panel.set.terrain())),
        !panel.live(),
        Action::RulesTerrain,
    );
    // The tab shown is the one that can't be pressed. A mob's biomes are in their place.
    let choosing = panel.choosing();
    if let Some(entry) = choosing {
        let limited = matches!(panel.values.get(&entry.key), Some(Value::Array(_)));
        let every = if of_the_nether(entry) {
            "The Nether alone"
        } else {
            "Every biome"
        };
        add([left, 36., 150., 20.], every, limited, Action::RuleBiome(None));
        add([right, 36., 150., 20.], "Back", true, Action::RuleBiomesDone);
    }
    let mut x = middle - 155.;
    let tabs = TABS.into_iter().enumerate();
    for (i, (name, width)) in tabs.filter(|_| choosing.is_none()) {
        add(
            [x, 36., width, 20.],
            name,
            i != panel.category,
            Action::RulesCategory(i as u8),
        );
        x += width + 1.;
    }
    let rows = grid_rows(h);
    let pages = panel.pages(rows);
    let page = panel.page.min(pages - 1);
    for (at, cell) in panel.cells(rows).into_iter().enumerate() {
        let x = if at % 2 == 0 { left } else { right };
        let y = GRID_TOP + (at / 2) as f32 * ROW;
        let (index, entry) = match cell {
            Cell::Option(index, entry) => (index, entry),
            Cell::Biome(biome) => {
                if let Some(entry) = choosing {
                    let label = format!(
                        "{}: {}",
                        value_text(&json!(catalog().biomes[biome])),
                        value_text(&json!(panel.in_biome(entry, biome)))
                    );
                    add(
                        [x, y, 150., 20.],
                        &label,
                        true,
                        Action::RuleBiome(Some(biome as u8)),
                    );
                }
                continue;
            }
        };
        let id = index as u16;
        let label = panel.label(entry);
        let editable = panel.editable(entry);
        if editable && matches!(entry.kind, Kind::Int { .. } | Kind::Float { .. }) {
            // A number: its value between a button down and a button up.
            let (least, most) = panel.at_ends(entry);
            add([x, y, 12., 20.], "-", !least, Action::RuleStep(id, false));
            add([x + 13., y, 124., 20.], &label, false, Action::RuleShow(id));
            add(
                [x + 138., y, 12., 20.],
                "+",
                !most,
                Action::RuleStep(id, true),
            );
        } else {
            add([x, y, 150., 20.], &label, editable, Action::RuleChange(id));
        }
    }
    // The preset's name is typed left of these.
    add(
        [middle - 55., h - 48., 70., 20.],
        "Save Preset",
        !panel.set.name.trim().is_empty(),
        Action::RulesSave,
    );
    add(
        [middle + 19., h - 48., 70., 20.],
        "Load Preset",
        true,
        Action::RulesLoad,
    );
    add(
        [middle + 93., h - 48., 62., 20.],
        "Reset",
        panel.can_reset(),
        Action::RulesReset,
    );
    add(
        [left, h - 24., 20., 20.],
        "<",
        page > 0,
        Action::RulesPage(false),
    );
    add(
        [middle + 135., h - 24., 20., 20.],
        ">",
        page + 1 < pages,
        Action::RulesPage(true),
    );
    // Cancel leaves a running world's rules as they were, and a new world's as they were
    // when the screen opened.
    add(
        [middle - 100., h - 24., 98., 20.],
        "Done",
        true,
        Action::RulesDone,
    );
    add(
        [middle + 2., h - 24., 98., 20.],
        "Cancel",
        true,
        Action::RulesCancel,
    );
}

pub(super) fn rule_presets_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let panel = &gui.rules;
    let middle = (w / 2.).floor();
    let rows = list_rows(h);
    let pages = panel.preset_pages(rows);
    let page = panel.preset_page.min(pages - 1);
    let listed = panel.presets.iter().enumerate().skip(page * rows);
    for (row, (index, preset)) in listed.take(rows).enumerate() {
        let name = match &preset.rules {
            Ok(_) => preset.name(),
            Err(_) => format!("{} (can't be read)", preset.name()),
        };
        let label = if panel.preset_selected == Some(index) {
            format!("> {name} <")
        } else {
            name
        };
        add(
            [middle - 100., LIST_TOP + row as f32 * ROW, 200., 20.],
            &label,
            true,
            Action::RulePresetPick(index),
        );
    }
    let chosen = panel.preset_selected.and_then(|at| panel.presets.get(at));
    add(
        [middle - 100., h - 52., 98., 20.],
        "Load",
        chosen.is_some_and(|preset| preset.rules.is_ok()),
        Action::RulePresetLoad,
    );
    add(
        [middle + 2., h - 52., 98., 20.],
        "Delete",
        chosen.is_some(),
        Action::RulePresetDelete,
    );
    add(
        [middle - 100., h - 28., 20., 20.],
        "<",
        page > 0,
        Action::RulePresetPage(false),
    );
    add(
        [middle - 76., h - 28., 152., 20.],
        "Cancel",
        true,
        Action::RulePresetsBack,
    );
    add(
        [middle + 80., h - 28., 20., 20.],
        ">",
        page + 1 < pages,
        Action::RulePresetPage(true),
    );
}

/// A button of the World Rules screens: its label cut to fit it, and a number's value as a
/// dark field between its two buttons.
pub(super) fn draw_rule_button(b: &mut Builder<'_>, button: &Button, mouse: [f32; 2]) {
    let [x, y, width, _] = button.rect;
    let label = fit_label(&button.label, b, width - 4.);
    if matches!(button.action, Action::RuleShow(_)) {
        b.solid(button.rect, [0.; 3]);
        b.center(&label, x + width / 2., y + 6., [224. / 255.; 3]);
        return;
    }
    let fitted = Button {
        rect: button.rect,
        label,
        enabled: button.enabled,
        action: button.action,
    };
    draw_button(b, &fitted, mouse, None, None);
}

/// What the World Rules screens say of what the pointer is on.
pub(super) fn rules_hint(gui: &Gui, w: f32, h: f32, mouse: [f32; 2]) -> Option<String> {
    let panel = &gui.rules;
    let entry = |id: u16| catalog().entries().get(id as usize);
    let on = buttons(gui, w, h)
        .into_iter()
        .find(|button| inside(mouse, button.rect));
    if let Some(button) = on {
        return match button.action {
            Action::RuleChange(id) | Action::RuleShow(id) | Action::RuleStep(id, _) => {
                Some(panel.entry_hint(entry(id)?))
            }
            Action::RulesPreset => {
                let version = preset::find(&panel.set.base)?;
                let mut hint = version.description.clone();
                if version.approximate {
                    hint.push_str("\nIts numbers were not checked against that version's source.");
                }
                hint.push_str(if panel.custom() {
                    "\nA click goes to the next version, and forgets what was changed."
                } else {
                    "\nA click goes to the next version."
                });
                Some(hint.trim_start().to_owned())
            }
            Action::RulesTerrain => Some(if panel.live() {
                "The version the land was made as. Fixed when the world was created.".into()
            } else {
                "The version the land is made as: its terrain, structures, ores and \
                 vegetation. A click puts those back to the next version's."
                    .into()
            }),
            Action::RulesSave => {
                Some("Saves these rules under the name on the left, for other worlds.".into())
            }
            Action::RulesReset => Some("Puts every option back to its version's value.".into()),
            Action::RulePresetPick(index) => panel.preset_hint(index),
            Action::RuleBiome(_) => Some(panel.entry_hint(panel.choosing()?)),
            _ => None,
        };
    }
    // Every line there was no room for, while the pointer is on those there was.
    if gui.screen != Screen::WorldRules {
        return None;
    }
    let (top, room) = note_lines(h);
    let lines = panel.lines();
    if lines.len() <= room && !panel.no_jar || !inside(mouse, [0., top, w, room as f32 * 10.]) {
        return None;
    }
    let most = ((h - 8.) / 20.).floor().max(1.) as usize;
    let mut all: Vec<_> = lines.into_iter().map(|(line, _)| line).collect();
    if panel.no_jar {
        // The last line is the jar's: here with the whole of where it goes.
        all.pop();
        let assets = crate::settings::root().join("assets");
        all.push(format!(
            "The pictures of what came after Beta 1.7.3 are painted from Beta's: no Release 1.0 \
             client jar was found. Put one at {} and start Oxide again.",
            assets.join(JAR_NAME).display()
        ));
    }
    if all.len() > most {
        let more = all.len() - most + 1;
        all.truncate(most - 1);
        all.push(format!("...and {more} more"));
    }
    Some(all.join("\n"))
}

impl Gui {
    /// Opens the World Rules screen on `rules`, which the caller has set up.
    pub fn open_world_rules(&mut self) {
        self.screen = Screen::WorldRules;
        self.focus(false);
    }

    /// Leaves the World Rules screen for the one it was opened from.
    pub fn close_world_rules(&mut self) {
        self.rules.wheel = 0.;
        if self.rules.live() {
            self.screen = Screen::Pause;
        } else {
            self.screen = Screen::CreateWorld;
            self.focus(true);
        }
    }

    /// A key on the World Rules screen. The arrows and Tab go over the options, on to the
    /// next page and back; on one, Left and Right change it (Shift by ten steps) and Enter or
    /// Space clicks it. Page Up and Page Down turn the page, and Control with Tab goes to the
    /// next category. Any other key is the name field's.
    pub fn rules_key(&mut self, key: KeyCode, ctrl: bool, shift: bool, size: (u32, u32)) -> RulesKey {
        let (_, (_, h)) = gui_size(size);
        let rows = grid_rows(h);
        let panel = &mut self.rules;
        let count = panel.cells(rows).len();
        let pages = panel.pages(rows);
        let page = panel.page.min(pages - 1);
        let on = panel.keyed.filter(|at| *at < count);
        // From one place to the next by `step`, over the pages' ends.
        let walk = |panel: &mut RulesPanel, step: isize| {
            let Some(at) = on else {
                panel.keyed = Some(if step > 0 { 0 } else { count.saturating_sub(1) });
                return;
            };
            let to = at as isize + step;
            if to >= 0 && (to as usize) < count {
                panel.keyed = Some(to as usize);
            } else if to >= 0 && page + 1 < pages {
                panel.page = page + 1;
                let last = panel.cells(rows).len() - 1;
                panel.keyed = Some((to as usize - count).min(last));
            } else if to < 0 && page > 0 {
                panel.page = page - 1;
                panel.keyed = Some((rows as isize * 2 + to) as usize);
            }
        };
        match key {
            KeyCode::Escape if panel.biomes.is_some() => {
                return RulesKey::Does(Action::RuleBiomesDone);
            }
            KeyCode::Tab if ctrl => {
                let all = Category::ALL.len();
                let next = panel.category + if shift { all - 1 } else { 1 };
                panel.show_category(next % all);
            }
            KeyCode::Tab => walk(panel, if shift { -1 } else { 1 }),
            KeyCode::ArrowDown => walk(panel, if on.is_some() { 2 } else { 1 }),
            KeyCode::ArrowUp => walk(panel, if on.is_some() { -2 } else { -1 }),
            KeyCode::PageUp => panel.turn_page(false, rows),
            KeyCode::PageDown => panel.turn_page(true, rows),
            KeyCode::ArrowLeft
            | KeyCode::ArrowRight
            | KeyCode::Enter
            | KeyCode::NumpadEnter
            | KeyCode::Space => {
                let Some(at) = on else {
                    return RulesKey::Pass;
                };
                let arrow = matches!(key, KeyCode::ArrowLeft | KeyCode::ArrowRight);
                let forward = key != KeyCode::ArrowLeft;
                match panel.cells(rows).get(at) {
                    Some(Cell::Biome(biome)) => {
                        return RulesKey::Does(Action::RuleBiome(Some(*biome as u8)));
                    }
                    Some(Cell::Option(index, entry)) => match entry.kind {
                        Kind::Int { .. } | Kind::Float { .. } if arrow => {
                            panel.step(*index, forward, shift);
                        }
                        Kind::Int { .. } | Kind::Float { .. } => {}
                        Kind::Biomes if arrow => {}
                        _ => panel.turn(*index, forward),
                    },
                    None => {}
                }
            }
            _ => {
                // What is typed goes in the name, which the arrows are then the field's in.
                panel.keyed = None;
                return RulesKey::Pass;
            }
        }
        RulesKey::Taken
    }

    /// Where the arrow keys have the pointer on the World Rules screen, in GUI pixels.
    pub(super) fn rules_pointer(&self, w: f32) -> Option<[f32; 2]> {
        let at = (self.rules.keyed).filter(|_| self.screen == Screen::WorldRules)?;
        let middle = (w / 2.).floor();
        let x = if at % 2 == 0 { middle - 80. } else { middle + 80. };
        Some([x, GRID_TOP + (at / 2) as f32 * ROW + 10.])
    }

    /// The wheel on the rules' options and presets, which are in pages: a whole notch turns
    /// one, and less than a notch is kept until the rest of it comes.
    pub(super) fn rules_wheel(&mut self, notches: f32, size: (u32, u32)) {
        // A turn the other way starts over.
        if self.rules.wheel * notches < 0. {
            self.rules.wheel = 0.;
        }
        self.rules.wheel += notches;
        while self.rules.wheel.abs() >= 1. {
            let forward = self.rules.wheel < 0.;
            self.rules.wheel -= self.rules.wheel.signum();
            self.rules_page(forward, size);
        }
    }

    /// Save Preset. The name is saved without the spaces around it, so the cursor goes to
    /// its end: where it was may be no place in the name any more.
    pub fn save_rules_preset(&mut self) {
        self.rules.save_preset();
        self.edit_cursor = self.rules.set.name.len();
        self.selection = None;
    }

    /// The next page of the options or of the presets, or the one before.
    pub fn rules_page(&mut self, forward: bool, size: (u32, u32)) {
        let (_, (_, h)) = gui_size(size);
        if self.screen == Screen::RulePresets {
            self.rules.turn_preset_page(forward, list_rows(h));
        } else {
            self.rules.turn_page(forward, grid_rows(h));
        }
    }

    /// Opens the list of saved presets over the World Rules screen.
    pub fn open_rule_presets(&mut self) {
        self.rules.notice.0.clear();
        self.rules.preset_page = 0;
        self.rules.list_presets();
        self.screen = Screen::RulePresets;
    }

    /// Back from the list of presets, with or without one.
    pub fn close_rule_presets(&mut self) {
        self.open_world_rules();
    }

    pub(super) fn draw_world_rules(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let panel = &self.rules;
        let middle = (w / 2.).floor();
        let pages = panel.pages(grid_rows(h));
        let title = panel.choosing().map_or("World Rules", |entry| &entry.label);
        let title = if pages > 1 {
            format!("{title} ({}/{pages})", panel.page.min(pages - 1) + 1)
        } else {
            title.to_owned()
        };
        b.center(&title, middle, 3., [1.; 3]);
        // The preset's name: a GuiTextField, less wide.
        let [x, y, width, height] = name_rect(w, h);
        b.solid(
            [x - 1., y - 1., width + 2., height + 2.],
            [160. / 255.; 3],
        );
        b.solid([x, y, width, height], [0.; 3]);
        let blink = (self.opened.elapsed().as_millis() / 300).is_multiple_of(2);
        let name = self.shown_field(&panel.set.name, 13, blink);
        b.text(&name, x + 4., y + 5., [224. / 255.; 3]);
        let (top, room) = note_lines(h);
        let lines = panel.lines();
        for (row, (line, warning)) in lines.iter().take(room).enumerate() {
            // The last line there is room for says how many there is none for.
            let line = if row + 1 == room && lines.len() > room {
                format!("{line} (+{} more)", lines.len() - room)
            } else {
                line.clone()
            };
            let color = if *warning {
                [1., 0.35, 0.35]
            } else {
                [0.75; 3]
            };
            b.center(
                &fit(&line, b, w - 10.),
                middle,
                top + row as f32 * 10.,
                color,
            );
        }
    }

    pub(super) fn draw_rule_presets(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let panel = &self.rules;
        let middle = (w / 2.).floor();
        let pages = panel.preset_pages(list_rows(h));
        let title = if pages > 1 {
            let page = panel.preset_page.min(pages - 1) + 1;
            format!("Load Preset ({page}/{pages})")
        } else {
            "Load Preset".to_owned()
        };
        b.center(&title, middle, 12., [1.; 3]);
        if panel.presets.is_empty() {
            b.center("No presets have been saved", middle, 72., [0.75; 3]);
        }
        if !panel.notice.0.is_empty() {
            let color = if panel.notice.1 {
                [1., 0.35, 0.35]
            } else {
                [0.75; 3]
            };
            b.center(&fit(&panel.notice.0, b, w - 10.), middle, h - 64., color);
        }
    }
}

#[cfg(test)]
mod tests;
