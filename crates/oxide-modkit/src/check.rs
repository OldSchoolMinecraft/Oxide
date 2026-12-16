//! What can be known of a mod without running it: that the client would load its pack, that
//! its scripts compile, that the functions it names are there, and that what it says of
//! itself in `mod.json` is so.

use std::{collections::BTreeSet, path::Path};

use crate::{
    mod_pack::{API_VERSION, FEATURES, Pack},
    registry,
};

pub struct Report {
    pub pack: Pack,
    /// What keeps the mod from working.
    pub errors: Vec<String>,
    /// What is likely a mistake.
    pub warnings: Vec<String>,
}

impl Report {
    pub fn sound(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn print(&self) {
        let manifest = &self.pack.manifest;
        println!(
            "{} {} ({}), for API {}.{}",
            manifest.name, manifest.version, manifest.id, manifest.api.0, manifest.api.1
        );
        for warning in &self.warnings {
            println!("warning: {warning}");
        }
        for error in &self.errors {
            println!("error: {error}");
        }
        println!(
            "{} scripts, {} images, {} sounds: {}",
            self.scripts().count(),
            self.pack.images.len(),
            self.pack.sounds.len(),
            if self.sound() { "sound" } else { "not sound" }
        );
    }

    /// The pack's scripts; its data files are kept beside them under names with an `@`.
    fn scripts(&self) -> impl Iterator<Item = (&String, &String)> {
        (self.pack.scripts.iter()).filter(|(name, _)| !name.starts_with('@'))
    }
}

/// A script with its comments and the text in its quotes blanked out, line for line: what
/// is left is code. Good enough to find names by; Luau's own compiler judges the rest.
pub fn code_only(source: &str) -> String {
    let bytes: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    // The level of a long bracket opening at `from`, as `[[` or `[==[`.
    let long = |from: usize| -> Option<usize> {
        if bytes.get(from) != Some(&'[') {
            return None;
        }
        let level = (bytes[from + 1..].iter())
            .take_while(|c| **c == '=')
            .count();
        (bytes.get(from + 1 + level) == Some(&'[')).then_some(level)
    };
    let blank = |out: &mut String, from: usize, to: usize| {
        for c in &bytes[from..to.min(bytes.len())] {
            out.push(if *c == '\n' { '\n' } else { ' ' });
        }
    };
    let long_end = |from: usize, level: usize| {
        let close: Vec<char> = format!("]{}]", "=".repeat(level)).chars().collect();
        (from..bytes.len())
            .find(|at| bytes[*at..].starts_with(&close))
            .map_or(bytes.len(), |end| end + close.len())
    };
    while at < bytes.len() {
        let c = bytes[at];
        let end = if c == '-' && bytes.get(at + 1) == Some(&'-') {
            match long(at + 2) {
                Some(level) => long_end(at + 2, level),
                None => (at..bytes.len())
                    .find(|at| bytes[*at] == '\n')
                    .unwrap_or(bytes.len()),
            }
        } else if let Some(level) = long(at) {
            long_end(at, level)
        } else if c == '"' || c == '\'' {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != c && bytes[end] != '\n' {
                end += if bytes[end] == '\\' { 2 } else { 1 };
            }
            end + 1
        } else {
            out.push(c);
            at += 1;
            continue;
        };
        blank(&mut out, at, end);
        at = end.min(bytes.len());
    }
    out
}

/// The functions of the API a script names, `oxide.player.position` as `player.position`,
/// each with its line.
fn named(code: &str) -> Vec<(usize, String)> {
    let mut names = Vec::new();
    for (number, line) in code.lines().enumerate() {
        for (at, _) in line.match_indices("oxide.") {
            // `my_oxide.` and `x.oxide.` are something else.
            if line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.') {
                continue;
            }
            let path: String = line[at + "oxide.".len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                .collect();
            names.push((number + 1, path.trim_end_matches('.').to_owned()));
        }
    }
    names
}

pub fn check(path: &Path) -> anyhow::Result<Report> {
    let pack = Pack::open(path)?;
    let (mut errors, mut warnings) = (Vec::new(), Vec::new());
    let spaces: BTreeSet<&str> = registry::API
        .iter()
        .filter_map(|entry| entry.name.split_once('.').map(|(space, _)| space))
        .chain(["api", "mod"])
        .collect();
    let mut features = BTreeSet::new();
    let compiler = mlua::chunk::Compiler::new();
    for (name, source) in pack
        .scripts
        .iter()
        .filter(|(name, _)| !name.starts_with('@'))
    {
        if let Err(error) = compiler.compile(source) {
            errors.push(format!("scripts/{name}.luau does not compile: {error}"));
            continue;
        }
        for (line, called) in named(&code_only(source)) {
            let mut parts = called.split('.');
            let (space, function) = (parts.next().unwrap_or_default(), parts.next());
            let full = function.map_or_else(|| space.to_owned(), |f| format!("{space}.{f}"));
            if let Some(entry) = registry::API
                .iter()
                .find(|entry| entry.name == full || entry.name == space)
            {
                if !entry.feature.is_empty() {
                    features.insert(entry.feature);
                }
            } else if !spaces.contains(space)
                || function.is_some() && !["api", "mod"].contains(&space)
            {
                errors.push(format!(
                    "scripts/{name}.luau:{line}: there is no oxide.{full} in API {}.{}",
                    API_VERSION.0, API_VERSION.1
                ));
            }
        }
    }
    let uses = &pack.manifest.uses;
    for feature in &features {
        if !uses.iter().any(|used| used == feature) {
            warnings.push(format!(
                "it uses the feature {feature}, which \"uses\" in mod.json does not list"
            ));
        }
    }
    for used in uses {
        if FEATURES.contains(&used.as_str())
            && used != "chat.read"
            && !features.contains(used.as_str())
        {
            warnings.push(format!(
                "\"uses\" in mod.json lists {used}, which no script names a function of"
            ));
        }
    }
    Ok(Report {
        pack,
        errors,
        warnings,
    })
}
