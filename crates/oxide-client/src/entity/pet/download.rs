//! The pets' textures, downloaded into the data folder as the default textures are.
//!
//! `pets.json` names the SHA-256 of `pets.zip` (`bundle_sha256`). The archive keeps each
//! texture where the data folder does: `cat/black.png`, `aether/sheepuff.png`,
//! `dragon/dragon.png`, `rabbit/brown.png`. A texture the
//! folder already has is left alone, so the player's own stay; the others are copied out of
//! the archive, which is kept beside them as `pets/textures.zip` and `pets/textures.json`.
//!
//! The network is asked only when a texture is missing that the kept archive cannot supply:
//! first for `pets.json`, and for `pets.zip` only if it names another archive than the one
//! kept. Offline mode never asks.
//!
//! The manifest of the archive the client was built with is compiled in
//! (`assets/pets/pets.json`), and is the one followed when the server has none to give: the
//! archive alone on the server is enough.
use super::{Coat, Fur, Plumage, Sheet, dragon, sounds, upright, valid_texture};
use crate::assets::default_textures::{agent, get, sha256, write};
use anyhow::{Context, Result, ensure};
use std::{
    io::{Cursor, Read},
    path::Path,
};

pub const ZIP_URL: &str = "https://os-mc.net/files/oxide/assets/pets.zip";
pub const JSON_URL: &str = "https://os-mc.net/files/oxide/assets/pets.json";
const MAX_ZIP: u64 = 16 * 1024 * 1024;
const MAX_JSON: u64 = 1024 * 1024;
/// The manifest of the archive this client was built with, which
/// `scripts/build-pet-textures.py` writes: followed when the server's cannot be had.
const BUILT_IN_JSON: &[u8] = include_bytes!("../../../../../assets/pets/pets.json");
/// A sheet is a few kilobytes; nothing much larger is one.
const MAX_TEXTURE: u64 = 4 * 1024 * 1024;

/// One of the two files on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum File {
    Manifest,
    Archive,
}

/// A texture: its folder under `pets` and its name there. The archive names it the same way.
type Wanted = (&'static str, &'static str);

fn wanted() -> impl Iterator<Item = Wanted> {
    // Every cat's, Mr Chonks's too: his coat is in no jar, so the archive is where it is had.
    Coat::ALL
        .map(|coat| ("cat", coat.file()))
        .into_iter()
        .chain(Sheet::ALL.map(|sheet| ("aether", sheet.file())))
        .chain(dragon::FILES.map(|file| ("dragon", file)))
        .chain(Fur::ALL.map(|fur| ("rabbit", fur.file())))
        .chain(upright::ENDERMAN_FILES.map(|file| ("enderman", file)))
        .chain([("herobrine", upright::HEROBRINE_FILE)])
        .chain(Plumage::ALL.map(|plumage| ("parrot", plumage.file())))
        // What the patted say that Beta has no sound for: filed with the textures, and
        // fetched with them.
        .chain(sounds::files().map(|(folder, file, _)| (folder, file)))
}

/// The textures `folder` does not have.
fn missing(folder: &Path) -> Vec<Wanted> {
    wanted()
        .filter(|(kind, file)| !folder.join(kind).join(file).is_file())
        .collect()
}

/// The digest `pets.json` gives for the archive.
fn bundle_hash(json: &[u8]) -> Result<String> {
    let manifest: serde_json::Value =
        serde_json::from_slice(json).context("pets.json is not JSON")?;
    let hash = manifest["bundle_sha256"]
        .as_str()
        .context("pets.json names no bundle_sha256")?;
    Ok(hash.to_ascii_lowercase())
}

/// The archive is the one the manifest names, and has a pet's texture in it.
fn check(zip: &[u8], json: &[u8]) -> Result<()> {
    ensure!(
        sha256(zip) == bundle_hash(json)?,
        "pets.zip does not match pets.json"
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).context("pets.zip is not a ZIP")?;
    ensure!(
        wanted().any(|(kind, file)| archive.by_name(&format!("{kind}/{file}")).is_ok()),
        "pets.zip has no pet textures"
    );
    Ok(())
}

/// Copies those of `missing` the archive has into `folder`, and returns the ones it lacks.
/// Only the textures' own names are looked for, so nothing else in the archive is written.
fn extract(zip: &[u8], folder: &Path, missing: &[Wanted]) -> Result<Vec<Wanted>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).context("pets.zip is not a ZIP")?;
    let mut lacking = Vec::new();
    for &(kind, file) in missing {
        let name = format!("{kind}/{file}");
        let mut bytes = Vec::new();
        let read = archive
            .by_name(&name)
            .is_ok_and(|entry| entry.take(MAX_TEXTURE).read_to_end(&mut bytes).is_ok());
        if !read {
            lacking.push((kind, file));
            continue;
        }
        if let Err(error) = valid_texture(kind, &bytes) {
            eprintln!("Pet texture skipped ({name} in pets.zip): {error:#}");
            lacking.push((kind, file));
            continue;
        }
        std::fs::create_dir_all(folder.join(kind))?;
        write(&folder.join(kind).join(file), &bytes)?;
    }
    Ok(lacking)
}

/// Fills in the textures `folder` lacks: from the archive kept there, and from the server's
/// when that one cannot supply them. `fetch` asks the server; without it, nothing does.
/// `built_in` is the manifest followed when the server gives none that names an archive.
fn sync(
    folder: &Path,
    fetch: Option<&dyn Fn(File) -> Result<Vec<u8>>>,
    built_in: &[u8],
) -> Result<()> {
    let mut missing = missing(folder);
    if missing.is_empty() {
        return Ok(());
    }
    let zip_path = folder.join("textures.zip");
    let json_path = folder.join("textures.json");
    let kept = match (std::fs::read(&zip_path), std::fs::read(&json_path)) {
        (Ok(zip), Ok(json)) if check(&zip, &json).is_ok() => Some(zip),
        _ => None,
    };
    if let Some(zip) = &kept {
        missing = extract(zip, folder, &missing)?;
    }
    let Some(fetch) = fetch.filter(|_| !missing.is_empty()) else {
        return Ok(());
    };
    let server = fetch(File::Manifest).and_then(|json| bundle_hash(&json).map(|_| json));
    let json = server.unwrap_or_else(|error| {
        eprintln!(
            "Pet textures: the server gave no pets.json, the client's own is used: {error:#}"
        );
        built_in.to_vec()
    });
    let hash = bundle_hash(&json).context("the client's own")?;
    if kept.is_some_and(|zip| sha256(&zip) == hash) {
        // The server has nothing the kept archive does not.
        return Ok(());
    }
    let zip = fetch(File::Archive).context("pets.zip")?;
    check(&zip, &json)?;
    std::fs::create_dir_all(folder)?;
    // The zip first: a pair interrupted between the two fails `check` and is fetched again.
    write(&zip_path, &zip)?;
    write(&json_path, &json)?;
    extract(&zip, folder, &missing)?;
    Ok(())
}

/// Fetches the textures the data folder lacks, on a thread of its own, and has the pets'
/// textures read again once they are there. With all of them present it does nothing.
pub fn start() {
    let folder = super::folder();
    let before = missing(&folder).len();
    if before == 0 {
        return;
    }
    let offline = crate::settings::offline();
    let job = move || {
        let agent = agent();
        let fetch = |file| match file {
            File::Manifest => get(&agent, JSON_URL, MAX_JSON),
            File::Archive => get(&agent, ZIP_URL, MAX_ZIP),
        };
        let result = sync(&folder, (!offline).then_some(&fetch), BUILT_IN_JSON);
        let added = before.saturating_sub(missing(&folder).len());
        if added > 0 {
            println!("Pet textures: {added} added to {}", folder.display());
            super::reload_textures();
        }
        if let Err(error) = result {
            eprintln!("Pet textures not downloaded from {ZIP_URL}: {error:#}");
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("pet-textures".into())
        .spawn(job)
    {
        eprintln!("Pet textures not downloaded: {error}");
    }
}

#[cfg(test)]
mod tests;
