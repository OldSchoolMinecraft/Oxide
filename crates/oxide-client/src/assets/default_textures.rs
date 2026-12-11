//! The "Default" texture pack, downloaded into the data folder rather than built in.
//!
//! `textures.json` names the SHA-256 of `textures.zip` (`bundle_sha256`). A cached pair that
//! still matches is used without touching the network, so only the first launch needs it.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    time::Duration,
};

pub const ZIP_URL: &str = "https://os-mc.net/files/oxide/assets/textures.zip";
pub const JSON_URL: &str = "https://os-mc.net/files/oxide/assets/textures.json";
const MAX_ZIP: u64 = 64 * 1024 * 1024;
const MAX_JSON: u64 = 1024 * 1024;

/// `assets` in the data folder.
pub fn folder() -> PathBuf {
    crate::settings::root().join("assets")
}

pub fn zip_path() -> PathBuf {
    folder().join("textures.zip")
}

fn json_path() -> PathBuf {
    folder().join("textures.json")
}

/// Whether the cached pack is present and matches its manifest.
pub fn ready() -> bool {
    matches!(
        (std::fs::read(zip_path()), std::fs::read(json_path())),
        (Ok(zip), Ok(json)) if check(&zip, &json).is_ok()
    )
}

/// Make the default pack available, downloading it unless a good copy is cached.
/// Offline mode never touches the network.
pub fn ensure(offline: bool) -> Result<()> {
    if ready() {
        return Ok(());
    }
    ensure!(!offline, "offline mode is on, so they were not downloaded");
    download(&folder()).context("could not download the default textures")
}

fn download(folder: &Path) -> Result<()> {
    println!("Downloading the default textures from {ZIP_URL}");
    let agent = agent();
    let json = get(&agent, JSON_URL, MAX_JSON).context("textures.json")?;
    let zip = get(&agent, ZIP_URL, MAX_ZIP).context("textures.zip")?;
    check(&zip, &json)?;
    std::fs::create_dir_all(folder)?;
    // The zip first: a pair interrupted between the two fails `ready` and is fetched again.
    write(&folder.join("textures.zip"), &zip)?;
    write(&folder.join("textures.json"), &json)?;
    println!("Default textures ready in {}", folder.display());
    Ok(())
}

/// The client the textures are fetched with: ten seconds to connect, two minutes in all.
pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

/// What `url` serves, refused if it is more than `limit` bytes.
pub(crate) fn get(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>> {
    let mut response = agent.get(url).call()?;
    let mut data = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "response too large");
    Ok(data)
}

/// Writes a file whole: beside itself first, then under its own name.
pub(crate) fn write(path: &Path, data: &[u8]) -> Result<()> {
    let mut partial = OsString::from(path.as_os_str());
    partial.push(".part");
    std::fs::write(&partial, data)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

/// The archive is the one the manifest names and holds a terrain atlas.
fn check(zip: &[u8], json: &[u8]) -> Result<()> {
    let manifest: serde_json::Value =
        serde_json::from_slice(json).context("textures.json is not JSON")?;
    let expected = manifest["bundle_sha256"]
        .as_str()
        .context("textures.json names no bundle_sha256")?;
    ensure!(
        sha256(zip).eq_ignore_ascii_case(expected),
        "textures.zip does not match textures.json"
    );
    let mut archive =
        zip::ZipArchive::new(Cursor::new(zip)).context("textures.zip is not a ZIP")?;
    ensure!(
        archive.by_name("terrain.png").is_ok(),
        "textures.zip has no terrain.png"
    );
    Ok(())
}

pub(crate) fn sha256(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests;
