//! The World Rules screen (Create New World > World Rules..., and the pause menu of a world of
//! one's own) and its list of saved presets. The rules themselves are `crate::rules`: this
//! lists the catalog a category at a time, and keeps the rule set being chosen.
//!
//! An option is shown in one of three ways, never mixed up: with its value, which is marked
//! `(!)` where the chosen version of the game had no such thing; and, for what Oxide can't
//! do, as a button that can't be pressed and says so. A value changed from the version's own
//! starts with `*`.

use super::{layout::Add, *};
use crate::rules::{Category, Entry, Kind, Note, RuleSet, catalog, preset, store};
use serde_json::{Map, Value, json};

/// The category tabs, in `Category::ALL`'s order, and how wide each is.
const TABS: [(&str, f32); 6] = [
    ("Mechanics", 56.),
    ("Terrain", 44.),
    ("Structures", 62.),
    ("Ores", 30.),
    ("Mobs", 36.),
    ("Vegetation", 58.),
];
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
        Value::Array(names) => format!("{} biomes", names.len()),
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
            Kind::Bool | Kind::Int { .. } | Kind::Float { .. } => true,
            // A choice of one is none.
            Kind::Choice(names) => {
                let possible = |name: &&String| entry.can_be(&Value::String((*name).clone()));
                names.iter().filter(possible).count() > 1
            }
            Kind::Biomes => false,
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
    /// Oxide can do.
    pub fn change(&mut self, index: usize) {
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
                let after = at.map_or(0, |at| at + 1);
                let next = (0..names.len())
                    .map(|step| Value::String(names[(after + step) % names.len()].clone()))
                    .find(|name| entry.can_be(name));
                match next {
                    Some(next) => next,
                    None => return,
                }
            }
            _ => return,
        };
        self.put(entry, next);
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
        self.entries().len().div_ceil(rows * 2).max(1)
    }

    fn turn_page(&mut self, forward: bool, rows: usize) {
        let last = self.pages(rows) - 1;
        let page = self.page.min(last);
        self.page = if forward {
            (page + 1).min(last)
        } else {
            page.saturating_sub(1)
        };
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
            lines.push("For now this is changed in the world's rules file only.".into());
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
    // The tab shown is the one that can't be pressed.
    let mut x = middle - 148.;
    for (i, (name, width)) in TABS.into_iter().enumerate() {
        add(
            [x, 36., width, 20.],
            name,
            i != panel.category,
            Action::RulesCategory(i as u8),
        );
        x += width + 2.;
    }
    let rows = grid_rows(h);
    let pages = panel.pages(rows);
    let page = panel.page.min(pages - 1);
    let shown = panel.entries().into_iter().skip(page * rows * 2);
    for (cell, (index, entry)) in shown.take(rows * 2).enumerate() {
        let x = if cell % 2 == 0 { left } else { right };
        let y = GRID_TOP + (cell / 2) as f32 * ROW;
        let id = index as u16;
        let label = panel.label(entry);
        let editable = panel.editable(entry);
        if editable && matches!(entry.kind, Kind::Int { .. } | Kind::Float { .. }) {
            // A number: its value between a button down and a button up.
            let (least, most) = panel.at_ends(entry);
            add([x, y, 14., 20.], "-", !least, Action::RuleStep(id, false));
            add([x + 15., y, 120., 20.], &label, false, Action::RuleShow(id));
            add(
                [x + 136., y, 14., 20.],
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
    let label = fit_valued(&button.label, b, width - 6.);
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
            _ => None,
        };
    }
    // Every line there was no room for, while the pointer is on those there was.
    if gui.screen != Screen::WorldRules {
        return None;
    }
    let (top, room) = note_lines(h);
    let lines = panel.lines();
    if lines.len() <= room || !inside(mouse, [0., top, w, room as f32 * 10.]) {
        return None;
    }
    let most = ((h - 8.) / 20.).floor().max(1.) as usize;
    let mut all: Vec<_> = lines.into_iter().map(|(line, _)| line).collect();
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
        let title = if pages > 1 {
            format!("World Rules ({}/{pages})", panel.page.min(pages - 1) + 1)
        } else {
            "World Rules".to_owned()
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
