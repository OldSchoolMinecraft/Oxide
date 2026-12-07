//! Fetches release 1.6.4's languages and Unicode font from Mojang's servers into the data
//! folder, the first time each is wanted.
//!
//! The way there is the launcher's own: the version manifest names 1.6.4's version file,
//! which names its asset index and its client jar. The index lists `pack.mcmeta` (the
//! languages) and each `lang/xx_XX.lang` by SHA-1, the name it is served under; the font is
//! inside the jar. Every file is checked against the SHA-1 it was named by before it is kept.
//! Offline mode fetches nothing.
//!
//! The Creative inventory's textures come the same way: release 1.6.4's out of its jar with
//! the font, and release 1.0's one out of 1.0's jar.
use super::{folder, valid_code};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    io::{Cursor, Read},
    path::Path,
    time::Duration,
};

const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const OBJECTS: &str = "https://resources.download.minecraft.net";
const VERSION: &str = "1.6.4";
/// The release whose Creative inventory is the Creative Menu setting's other choice.
const CLASSIC_VERSION: &str = "1.0";
const MAX_MANIFEST: u64 = 8 * 1024 * 1024;
const MAX_VERSION: u64 = 1024 * 1024;
const MAX_INDEX: u64 = 4 * 1024 * 1024;
const MAX_LANGUAGE: u64 = 2 * 1024 * 1024;
const MAX_JAR: u64 = 32 * 1024 * 1024;
const MAX_PAGE: u64 = 1024 * 1024;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

fn get(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>> {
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

fn sha1(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, data)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A SHA-1 as the index writes it: forty hexadecimal digits, safe in a URL.
fn valid_hash(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Only Mojang's own servers are asked.
fn mojang(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host == "mojang.com" || host.ends_with(".mojang.com"))
    })
}

fn write(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut partial = OsString::from(path.as_os_str());
    partial.push(".part");
    std::fs::write(&partial, data)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

/// The URL and SHA-1 of a release's version file, from the launcher's manifest.
fn version_entry(manifest: &serde_json::Value, id: &str) -> Result<(String, String)> {
    let entry = manifest["versions"]
        .as_array()
        .and_then(|versions| versions.iter().find(|v| v["id"] == id))
        .with_context(|| format!("the version manifest has no {id}"))?;
    let url = entry["url"].as_str().context("the version has no URL")?;
    let hash = entry["sha1"].as_str().context("the version has no SHA-1")?;
    ensure!(mojang(url) && valid_hash(hash), "unexpected version entry");
    Ok((url.to_owned(), hash.to_owned()))
}

/// A `{url, sha1}` download named in the version file, such as the asset index or the jar.
fn download_entry(entry: &serde_json::Value) -> Result<(String, String)> {
    let url = entry["url"].as_str().context("no URL")?;
    let hash = entry["sha1"].as_str().context("no SHA-1")?;
    ensure!(mojang(url) && valid_hash(hash), "unexpected download entry");
    Ok((url.to_owned(), hash.to_owned()))
}

/// 1.6.4's version file, checked against the manifest's SHA-1.
fn version(agent: &ureq::Agent) -> Result<serde_json::Value> {
    version_of(agent, VERSION)
}

/// A release's version file, checked against the manifest's SHA-1.
fn version_of(agent: &ureq::Agent, id: &str) -> Result<serde_json::Value> {
    let manifest = get(agent, MANIFEST, MAX_MANIFEST).context("version manifest")?;
    let manifest = serde_json::from_slice(&manifest).context("version manifest")?;
    let (url, hash) = version_entry(&manifest, id)?;
    let version = get(agent, &url, MAX_VERSION).context("version file")?;
    ensure!(sha1(&version) == hash, "the version file does not match");
    serde_json::from_slice(&version).context("version file")
}

/// The asset index: each asset's name and the SHA-1 it is served under.
fn asset_index(agent: &ureq::Agent, version: &serde_json::Value) -> Result<serde_json::Value> {
    let (url, hash) = download_entry(&version["assetIndex"]).context("asset index")?;
    let index = get(agent, &url, MAX_INDEX).context("asset index")?;
    ensure!(sha1(&index) == hash, "the asset index does not match");
    serde_json::from_slice(&index).context("asset index")
}

/// One asset of the index, checked against its SHA-1.
fn asset(
    agent: &ureq::Agent,
    index: &serde_json::Value,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>> {
    let hash = index["objects"][name]["hash"]
        .as_str()
        .filter(|hash| valid_hash(hash))
        .with_context(|| format!("release {VERSION} has no {name}"))?;
    let data = get(agent, &format!("{OBJECTS}/{}/{hash}", &hash[..2]), limit)
        .with_context(|| name.to_owned())?;
    ensure!(sha1(&data) == hash, "{name} does not match its SHA-1");
    Ok(data)
}

/// The Unicode font out of a 1.6.4 jar: `glyph_sizes.bin` and the pages, by the names they
/// are kept under. Nothing else in the jar is read.
fn font_files(jar: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(jar)).context("the jar is not a ZIP")?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        // A name that is not text is not one of the font's.
        let Ok(name) = entry.name().map(|name| name.into_owned()) else {
            continue;
        };
        let kept = if name == "assets/minecraft/font/glyph_sizes.bin" {
            Some("glyph_sizes.bin".to_owned())
        } else {
            name.strip_prefix("assets/minecraft/textures/font/unicode_page_")
                .and_then(|rest| rest.strip_suffix(".png"))
                .filter(|page| page.len() == 2 && page.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(|page| format!("unicode_page_{}.png", page.to_ascii_lowercase()))
        };
        let Some(kept) = kept else {
            continue;
        };
        let mut data = Vec::new();
        entry.by_ref().take(MAX_PAGE + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= MAX_PAGE, "{name} is too large");
        files.push((kept, data));
    }
    ensure!(
        files.iter().any(|(name, _)| name == "glyph_sizes.bin"),
        "the jar has no Unicode font"
    );
    Ok(files)
}

/// The Creative inventory's textures out of a 1.6.4 jar, by the names they are kept under.
fn creative_files(jar: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(jar)).context("the jar is not a ZIP")?;
    let mut files = Vec::new();
    for name in crate::creative_inventory::TEXTURES {
        let path = format!("assets/minecraft/textures/gui/container/creative_inventory/{name}");
        let mut entry = archive
            .by_name(&path)
            .with_context(|| format!("the jar has no {name}"))?;
        let mut data = Vec::new();
        entry.by_ref().take(MAX_PAGE + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= MAX_PAGE, "{name} is too large");
        files.push((name.to_owned(), data));
    }
    Ok(files)
}

/// 1.6.4's client jar, checked against the SHA-1 its version file names it by.
fn client_jar(agent: &ureq::Agent, version: &serde_json::Value) -> Result<Vec<u8>> {
    let (url, hash) = download_entry(&version["downloads"]["client"]).context("client jar")?;
    let jar = get(agent, &url, MAX_JAR).context("client jar")?;
    ensure!(sha1(&jar) == hash, "the client jar does not match");
    Ok(jar)
}

/// Keeps what Oxide uses of the jar: the Unicode font and the Creative inventory's textures.
/// Both come with the one download, whichever was wanted.
fn save_jar_assets(jar: &[u8]) -> Result<()> {
    let creative = crate::creative_inventory::folder();
    for (name, data) in creative_files(jar)? {
        write(&creative.join(name), &data)?;
    }
    let font = folder().join("font");
    let mut files = font_files(jar)?;
    // The sizes last: they are what says the font is all there.
    files.sort_by_key(|(name, _)| name == "glyph_sizes.bin");
    for (name, data) in files {
        write(&font.join(name), &data)?;
    }
    Ok(())
}

fn have_creative_textures() -> bool {
    let folder = crate::creative_inventory::folder();
    crate::creative_inventory::TEXTURES
        .iter()
        .all(|name| folder.join(name).is_file())
}

/// Whether `ensure_creative_textures` has anything to fetch.
pub fn creative_textures_missing() -> bool {
    !have_creative_textures()
}

/// Makes release 1.6.4's Creative inventory textures available in the data folder, out of
/// its jar. What is already there is not fetched again.
pub fn ensure_creative_textures() -> Result<()> {
    if have_creative_textures() {
        return Ok(());
    }
    ensure!(
        !crate::settings::offline(),
        "offline mode is on, so the Creative inventory's textures were not downloaded"
    );
    let agent = agent();
    let version = version(&agent)?;
    save_jar_assets(&client_jar(&agent, &version)?)
}

/// Release 1.0's Creative inventory texture out of its jar, where it is `gui/allitems.png`.
fn classic_creative_file(jar: &[u8]) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(jar)).context("the jar is not a ZIP")?;
    let mut entry = archive
        .by_name("gui/allitems.png")
        .context("the jar has no gui/allitems.png")?;
    let mut data = Vec::new();
    entry.by_ref().take(MAX_PAGE + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_PAGE,
        "gui/allitems.png is too large"
    );
    Ok(data)
}

fn classic_creative_path() -> std::path::PathBuf {
    crate::creative_inventory::folder().join(crate::creative_inventory::classic::TEXTURE)
}

/// Whether `ensure_classic_creative_texture` has anything to fetch.
pub fn classic_creative_texture_missing() -> bool {
    !classic_creative_path().is_file()
}

/// Makes release 1.0's Creative inventory texture available in the data folder, out of its
/// jar. If it is already there it is not fetched again.
pub fn ensure_classic_creative_texture() -> Result<()> {
    if !classic_creative_texture_missing() {
        return Ok(());
    }
    ensure!(
        !crate::settings::offline(),
        "offline mode is on, so the Creative inventory's texture was not downloaded"
    );
    let agent = agent();
    let version = version_of(&agent, CLASSIC_VERSION)?;
    let jar = client_jar(&agent, &version)?;
    write(&classic_creative_path(), &classic_creative_file(&jar)?)
}

fn have_font() -> bool {
    folder().join("font/glyph_sizes.bin").is_file()
}

fn have_list() -> bool {
    folder().join("languages.json").is_file()
}

fn have_language(code: &str) -> bool {
    code == super::ENGLISH || folder().join(format!("{code}.lang")).is_file()
}

/// Whether anything `ensure_files` would fetch is missing.
pub fn missing(code: Option<&str>) -> bool {
    !have_list() || !have_font() || code.is_some_and(|code| !have_language(code))
}

/// Makes the list of languages, the Unicode font their names are written in and, when one
/// is named, that language's translations available in the data folder. What is already
/// there is not fetched again.
pub fn ensure_files(code: Option<&str>) -> Result<()> {
    let code = code.filter(|code| !have_language(code));
    if let Some(code) = code {
        ensure!(valid_code(code), "not a language code: {code}");
    }
    if have_list() && have_font() && code.is_none() {
        return Ok(());
    }
    ensure!(
        !crate::settings::offline(),
        "offline mode is on, so languages were not downloaded"
    );
    let agent = agent();
    let version = version(&agent)?;
    if !have_list() || code.is_some() {
        let index = asset_index(&agent, &version)?;
        if !have_list() {
            let list = asset(&agent, &index, "pack.mcmeta", MAX_VERSION)?;
            write(&folder().join("languages.json"), &list)?;
        }
        if let Some(code) = code {
            let name = format!("lang/{code}.lang");
            let language = asset(&agent, &index, &name, MAX_LANGUAGE)?;
            ensure!(
                std::str::from_utf8(&language).is_ok(),
                "{name} is not UTF-8 text"
            );
            write(&folder().join(format!("{code}.lang")), &language)?;
        }
    }
    if !have_font() {
        save_jar_assets(&client_jar(&agent, &version)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
