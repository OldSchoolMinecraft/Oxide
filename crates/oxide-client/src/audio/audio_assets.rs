//! Locate user-owned legacy audio independently of the Windows audio device.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

const SOUND_FOLDERS: [&str; 5] = ["newsound", "sound", "sounds", "sound3", ""];
const MUSIC_FOLDERS: [&str; 2] = ["music", "newmusic"];

pub fn discover(explicit: Option<&Path>, installation: Option<&Path>) -> Vec<PathBuf> {
    if explicit.is_some() {
        return discover_with(explicit, None, |_| None);
    }
    let executable = std::env::current_exe().ok();
    let portable = executable
        .as_deref()
        .and_then(Path::parent)
        .map(|p| p.join("audio/resources"));
    let saved = std::fs::read_to_string(crate::settings::root().join("audio-path.txt"))
        .ok()
        .map(|s| PathBuf::from(s.trim().trim_start_matches('\u{feff}')));
    if let Some(roots) = preferred_roots(portable.as_deref(), saved.as_deref()) {
        return roots;
    }
    discover_with(explicit, installation, |name| std::env::var_os(name))
}
fn preferred_roots(portable: Option<&Path>, saved: Option<&Path>) -> Option<Vec<PathBuf>> {
    for location in [portable, saved].into_iter().flatten() {
        let roots = discover_with(Some(location), None, |_| None);
        if !roots.is_empty() {
            return Some(roots);
        }
    }
    None
}

fn discover_with(
    explicit: Option<&Path>,
    installation: Option<&Path>,
    env: impl Fn(&str) -> Option<OsString>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = explicit {
        add_location(&mut candidates, path);
    }
    // A configured MultiMC/Prism game directory or JAR can live on any drive.
    // Check only recognized game/launcher ancestors, never unrelated folders.
    if let Some(path) = installation {
        add_location(&mut candidates, path);
        for ancestor in path.ancestors().skip(1).take(8) {
            if ancestor
                .file_name()
                .is_some_and(|name| name == ".minecraft" || name == "minecraft")
                || ancestor.join("mmc-pack.json").is_file()
            {
                add_location(&mut candidates, ancestor);
            }
            let shared = ancestor.join("assets/virtual/legacy");
            if shared.is_dir() && !candidates.contains(&shared) {
                candidates.push(shared);
            }
        }
    }
    if let Some(appdata) = env("APPDATA").map(PathBuf::from) {
        add_location(&mut candidates, &appdata.join(".minecraft"));
        for launcher in ["PrismLauncher", "MultiMC", "UltimMC"] {
            add_location(&mut candidates, &appdata.join(launcher));
        }
        // Sounds missing above can come from a launcher's own instances, b1.7.3 first.
        add_location(
            &mut candidates,
            &appdata.join(".betacraft/default instance"),
        );
        for launcher in [".betacraft", "PrismLauncher", "MultiMC", "UltimMC"] {
            add_instances(&mut candidates, &appdata.join(launcher).join("instances"));
        }
    }
    for home in [env("USERPROFILE"), env("HOME")].into_iter().flatten() {
        let home = PathBuf::from(home);
        add_location(&mut candidates, &home.join(".minecraft"));
        for launcher in ["PrismLauncher", "MultiMC", "UltimMC"] {
            add_location(&mut candidates, &home.join(".local/share").join(launcher));
        }
    }
    candidates.retain(|root| {
        SOUND_FOLDERS[..4]
            .iter()
            .chain(MUSIC_FOLDERS.iter())
            .any(|folder| root.join(folder).is_dir())
            || root.join("step").is_dir()
            || root.join("random").is_dir()
    });
    candidates
}

fn add_instances(roots: &mut Vec<PathBuf>, instances: &Path) {
    let Ok(entries) = std::fs::read_dir(instances) else {
        return;
    };
    let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    found.sort_by_key(|p| (!p.to_string_lossy().contains("b1.7.3"), p.clone()));
    for instance in found {
        add_location(roots, &instance);
    }
}

fn add_location(roots: &mut Vec<PathBuf>, path: &Path) {
    for candidate in [
        path.to_path_buf(),
        path.join("resources"),
        path.join(".minecraft/resources"),
        path.join("minecraft/resources"),
        path.join("assets/virtual/legacy"),
        path.join("virtual/legacy"),
    ] {
        if !roots.contains(&candidate) {
            roots.push(candidate);
        }
    }
}

pub fn clips(roots: &[PathBuf], name: &str) -> Vec<Vec<u8>> {
    let path = name.replace('.', "/");
    let relative = Path::new(&path);
    let Some(stem) = relative.file_name().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    for root in roots {
        let mut clips = Vec::new();
        // Minecraft.installResource only registers sound/ and newsound/.
        // Other generations can coexist in the same launcher resource tree;
        // mixing them changes both the recordings and the variant probability.
        // Keep alternate layouts as a fallback for explicitly supplied packs.
        let folders: &[&str] = if root.join("newsound").is_dir() || root.join("sound").is_dir() {
            &SOUND_FOLDERS[..2]
        } else {
            &SOUND_FOLDERS[2..]
        };
        for folder in folders {
            let directory = root
                .join(folder)
                .join(relative.parent().unwrap_or(Path::new("")));
            if let Ok(entries) = std::fs::read_dir(directory) {
                let mut files: Vec<_> = entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.extension().is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("ogg") || ext.eq_ignore_ascii_case("wav")
                        }) && path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
                            s.trim_end_matches(|c: char| c.is_ascii_digit()) == stem
                        })
                    })
                    .collect();
                files.sort();
                for file in files {
                    if let Ok(data) = std::fs::read(file) {
                        clips.push(data);
                    }
                }
            }
        }
        if !clips.is_empty() {
            return clips;
        }
    }
    Vec::new()
}

pub fn music(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for folder in MUSIC_FOLDERS {
        if let Ok(entries) = std::fs::read_dir(root.join(folder)) {
            for entry in entries.flatten().take(256) {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("ogg"))
                {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    files
}

/// ItemRecord.recordName: the track a disc's item ID plays.
pub fn record_name(item: i32) -> Option<&'static str> {
    match item {
        2256 => Some("13"),
        2257 => Some("cat"),
        _ => (u16::try_from(item).ok()).and_then(crate::local_world::late_blocks::record),
    }
}

pub fn record(roots: &[PathBuf], name: &str) -> Option<PathBuf> {
    roots
        .iter()
        .flat_map(|root| [root.join("streaming"), root.join("records")])
        .map(|folder| folder.join(format!("{name}.ogg")))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests;
