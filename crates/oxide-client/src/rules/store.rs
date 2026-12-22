//! Where rules are kept: a world's own beside its `oxide-world.json`, and the presets the
//! user saved in the game's data folder. Both are a `RuleSet` as JSON.
use super::{RuleSet, Rules};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

/// A world's rules, in its folder of the saves: beside `oxide-world.json`, or beside
/// `level.dat` in a Java level that was dropped there bare.
pub const WORLD_FILE: &str = "oxide-rules.json";

pub fn world_file(folder: &Path) -> PathBuf {
    folder.join(WORLD_FILE)
}

/// The rule set saved for the world in `folder`: `None` for a world with none, which every
/// world from before there were rules is. A file that can't be read is an error, never a
/// silent default: the land it would make is not the land the world has.
pub fn load(folder: &Path) -> Result<Option<RuleSet>> {
    let path = world_file(folder);
    if !crate::fs::is_file(&path) {
        return Ok(None);
    }
    let text =
        crate::fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;
    let set = RuleSet::parse(&text).with_context(|| format!("Reading {}", path.display()))?;
    Ok(Some(set))
}

/// What the world in `folder` plays by: Beta 1.7.3 where it has no rules. Nothing is written.
pub fn rules(folder: &Path) -> Result<Rules> {
    match load(folder)? {
        None => Ok(Rules::default()),
        Some(set) => Rules::resolve(&set)
            .with_context(|| format!("Reading {}", world_file(folder).display())),
    }
}

/// Saves `set` as the rules of the world in `folder`: for a new world, before it is first
/// opened, since the land is made by them from then on. The file holds the value of every
/// option fixed at the world's making (`rules::pinned`), so the world's land stays the same
/// whatever becomes of the presets; a set from before that was done gains them here.
pub fn save(folder: &Path, set: &RuleSet) -> Result<()> {
    let set = super::pinned(set)?;
    Rules::resolve(&set)?;
    write(&world_file(folder), &set)
}

/// A file is whole or as it was: written beside itself, then moved into place.
fn write(path: &Path, set: &RuleSet) -> Result<()> {
    if let Some(parent) = path.parent() {
        crate::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    crate::fs::write(&tmp, set.to_text()).with_context(|| format!("Writing {}", tmp.display()))?;
    crate::fs::rename(&tmp, path).with_context(|| format!("Saving {}", path.display()))
}

/// The folder of the user's presets.
pub fn presets_root() -> PathBuf {
    crate::settings::root().join("rulesets")
}

/// A preset of the user's.
#[derive(Clone, Debug)]
pub struct UserPreset {
    pub path: PathBuf,
    /// Its rule set, or why its file can't be used: it is listed either way.
    pub rules: Result<RuleSet, String>,
}

impl UserPreset {
    /// The name it is listed by: the rule set's own, or the file's where that can't be read.
    pub fn name(&self) -> String {
        match &self.rules {
            Ok(set) if !set.name.is_empty() => set.name.clone(),
            _ => self
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        }
    }
}

/// The presets saved in `root`, by name.
pub fn list_presets(root: &Path) -> Result<Vec<UserPreset>> {
    let mut presets = Vec::new();
    if !crate::fs::exists(root) {
        return Ok(presets);
    }
    for entry in crate::fs::read_dir(root)?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") || !crate::fs::is_file(&path) {
            continue;
        }
        let rules = load_preset(&path).map_err(|error| format!("{error:#}"));
        presets.push(UserPreset { path, rules });
    }
    presets.sort_by(|a, b| a.name().cmp(&b.name()).then(a.path.cmp(&b.path)));
    Ok(presets)
}

/// The file a preset of this name is saved in. It is named as a world's folder is
/// (`singleplayer::file_name`), so two names may come to one file: `save_preset` gives the
/// later one a file of its own.
pub fn preset_file(root: &Path, name: &str) -> PathBuf {
    let mut stem = crate::singleplayer::file_name(name);
    // The names Windows keeps for its devices, whatever follows their first dot.
    let device = stem.split('.').next().unwrap_or_default().trim_end();
    let numbered = |word: &str| {
        let digit = device.get(3..).is_some_and(|rest| {
            rest.len() == 1 && rest.bytes().all(|b| b.is_ascii_digit() && b != b'0')
        });
        digit && device.is_char_boundary(3) && device[..3].eq_ignore_ascii_case(word)
    };
    if ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|word| device.eq_ignore_ascii_case(word))
        || numbered("COM")
        || numbered("LPT")
    {
        stem.insert(0, '_');
    }
    root.join(format!("{stem}.json"))
}

/// The file `set` is saved in as a preset: the one of its name, or, where that file is
/// another preset's (another name that comes to the same file, or one this can't read),
/// the first with dashes added that is free or its own.
fn own_preset_file(root: &Path, set: &RuleSet) -> PathBuf {
    let mut path = preset_file(root, &set.name);
    loop {
        let other = crate::fs::is_file(&path)
            && crate::fs::read_to_string(&path)
                .ok()
                .and_then(|text| RuleSet::parse(&text).ok())
                .is_none_or(|kept| kept.name != set.name);
        if !other {
            return path;
        }
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        path = root.join(format!("{stem}-.json"));
    }
}

/// Saves `set` as a preset under its name, in place of one of that name.
pub fn save_preset(root: &Path, set: &RuleSet) -> Result<PathBuf> {
    ensure!(!set.name.trim().is_empty(), "Enter a name for the preset");
    // A preset is a start and what was changed from it: no world's fixed values go with it.
    let set = set.unpinned();
    Rules::resolve(&set)?;
    let path = own_preset_file(root, &set);
    write(&path, &set)?;
    Ok(path)
}

/// Reads a preset, and checks that its rules resolve.
pub fn load_preset(path: &Path) -> Result<RuleSet> {
    let text =
        crate::fs::read_to_string(path).with_context(|| format!("Reading {}", path.display()))?;
    let set = RuleSet::parse(&text).with_context(|| format!("Reading {}", path.display()))?;
    // A world's rules file copied here is taken as a preset: its fixed values are its own.
    let set = set.unpinned();
    Rules::resolve(&set).with_context(|| format!("Reading {}", path.display()))?;
    Ok(set)
}

/// Deletes a preset of `root`'s, and nothing that is anywhere else.
pub fn delete_preset(root: &Path, path: &Path) -> Result<()> {
    ensure!(
        path.parent() == Some(root) && path.extension().is_some_and(|e| e == "json"),
        "Not a preset"
    );
    crate::fs::remove_file(path).with_context(|| format!("Deleting {}", path.display()))
}
