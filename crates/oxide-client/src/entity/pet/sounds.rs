//! The pets' own sounds: what a patted pet says that Beta has no sound for.
//!
//! Beta has neither cats nor endermen, and its ghast is not a happy one. A patted cat purrs,
//! a patted mini enderman makes an enderman's idle sound, and a mini ghast that a pat has made
//! a happy ghast makes a happy ghast's, or a ghastling's when it is young. The sounds are a
//! later Minecraft's and are not in the source tree: they are read from `pets/sounds` in the
//! data folder (`cat/purr1.ogg`, `enderman/idle1.ogg`, `happy_ghast/ambient1.ogg`,
//! `ghastling/ambient1.ogg`), where they are downloaded with the pets' textures (`download`)
//! or copied from a launcher's assets (`import_beside`). A sound that is not there is not
//! heard: the cat and the enderman are patted in silence, and the ghast moans as Beta's does.
//!
//! The game plays one by a name that begins `pet.` (`CAT_PURR`), which it looks for under
//! `root` rather than among Beta's own sounds.

// The browser brings nothing in: it has only the names to play a sound by.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

/// What begins the name of every sound that is a pet's own.
pub const PREFIX: &str = "pet.";
pub const CAT_PURR: &str = "pet.cat.purr";
pub const ENDERMAN_IDLE: &str = "pet.enderman.idle";
pub const HAPPY_GHAST: &str = "pet.happy_ghast.ambient";
pub const GHASTLING: &str = "pet.ghastling.ambient";

/// The folder under `pets` the sounds are in, which is also what their place in the
/// downloaded archive begins with.
pub const FOLDER: &str = "sounds";

/// A sound and its files: `<folder>/<stem><n>.ogg` for `n` from 1 to `count`, which a
/// launcher's assets keep as `minecraft/sounds/<source><n>.ogg`.
struct Set {
    folder: &'static str,
    stem: &'static str,
    count: u8,
    source: &'static str,
}

const SETS: [Set; 4] = [
    Set {
        folder: "cat",
        stem: "purr",
        count: 3,
        source: "mob/cat/purr",
    },
    Set {
        folder: "enderman",
        stem: "idle",
        count: 5,
        source: "mob/endermen/idle",
    },
    Set {
        folder: "happy_ghast",
        stem: "ambient",
        count: 14,
        source: "mob/happy_ghast/ambient",
    },
    Set {
        folder: "ghastling",
        stem: "ambient",
        count: 7,
        source: "mob/ghastling/ghastling",
    },
];

/// Where the sounds are read from: a sound named `pet.cat.purr` is `cat/purr<n>.ogg` there.
pub fn root() -> PathBuf {
    super::folder().join(FOLDER)
}

/// Every sound file, as its folder under `pets` (`sounds/cat`), its name there
/// (`purr1.ogg`) and where a launcher's assets keep it (`mob/cat/purr1.ogg`).
pub fn files() -> impl Iterator<Item = (&'static str, &'static str, String)> {
    SETS.iter().flat_map(|set| {
        (1..=set.count).map(move |n| {
            (
                super::dog::intern(format!("{FOLDER}/{}", set.folder)),
                super::dog::intern(format!("{}{n}.ogg", set.stem)),
                format!("{}{n}.ogg", set.source),
            )
        })
    })
}

/// Whether a file is a sound the game can play: an Ogg, by how it begins.
pub fn check(bytes: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(bytes.starts_with(b"OggS"), "not an Ogg sound");
    Ok(())
}

static CHANGED: AtomicU64 = AtomicU64::new(0);

/// The sounds in the folder may be others than they were: the game reads them again.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // nothing is brought in there
pub fn changed() {
    CHANGED.fetch_add(1, Ordering::Relaxed);
}

/// How many times the sounds have changed: what was read at another count is stale.
pub fn generation() -> u64 {
    CHANGED.load(Ordering::Relaxed)
}

/// Copies the pets' sounds from the assets a launcher keeps beside `source`, a Minecraft jar
/// in its `versions` or `libraries`, into `pets`' `sounds`. A launcher's assets are an index
/// that names each file's digest (`assets/indexes/<version>.json`) and the files under their
/// digests (`assets/objects/ab/abcdef...`). Returns how many sounds were copied: none where
/// there are no such assets, or none with these sounds in them.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn import_beside(source: &std::path::Path, pets: &std::path::Path) -> usize {
    let Some(assets) = source
        .ancestors()
        .skip(1)
        .take(8)
        .map(|folder| folder.join("assets"))
        .find(|assets| assets.join("indexes").is_dir() && assets.join("objects").is_dir())
    else {
        return 0;
    };
    import_from(&assets, pets)
}

/// The largest index read, and the largest sound copied.
#[cfg(not(target_arch = "wasm32"))]
const MAX_INDEX: u64 = 8 << 20;
#[cfg(not(target_arch = "wasm32"))]
const MAX_SOUND: u64 = 2 << 20;

/// `import_beside` from an assets folder: every index is looked in, the newest first, until
/// each sound is found.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn import_from(assets: &std::path::Path, pets: &std::path::Path) -> usize {
    use std::io::Read;
    let read = |path: &std::path::Path, limit: u64| -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path).ok()?;
        file.take(limit + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= limit).then_some(bytes)
    };
    let mut indexes: Vec<(std::time::SystemTime, PathBuf)> =
        std::fs::read_dir(assets.join("indexes"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .collect();
    indexes.sort();
    indexes.reverse();
    let mut wanted: Vec<_> = files().collect();
    let mut copied = 0;
    for (_, index) in indexes.into_iter().take(64) {
        if wanted.is_empty() {
            break;
        }
        let Some(objects) = read(&index, MAX_INDEX)
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            continue;
        };
        wanted.retain(|(folder, file, source)| {
            // Since release 1.7 a sound is filed under its namespace; before, bare.
            let digest = [
                format!("minecraft/sounds/{source}"),
                format!("sounds/{source}"),
            ]
            .iter()
            .find_map(|key| objects["objects"][key]["hash"].as_str())
            .filter(|digest| digest.len() == 40 && digest.bytes().all(|b| b.is_ascii_hexdigit()));
            let Some(digest) = digest else {
                return true;
            };
            let object = assets.join("objects").join(&digest[..2]).join(digest);
            let Some(bytes) = read(&object, MAX_SOUND).filter(|bytes| check(bytes).is_ok()) else {
                return true;
            };
            let folder = pets.join(folder);
            if std::fs::create_dir_all(&folder).is_err()
                || std::fs::write(folder.join(file), bytes).is_err()
            {
                return true;
            }
            copied += 1;
            false
        });
    }
    copied
}

#[cfg(test)]
mod tests;
