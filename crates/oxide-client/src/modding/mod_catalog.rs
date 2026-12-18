//! The mods in Oxide's own repository, for the Get Mods screen to install with one click.
//!
//! The list is the repository's `mods` folder at the tip of [`BRANCH`]: GitHub's git API names
//! the commit, then gives the folder's whole tree, every file with its size and its git blob
//! hash (three requests of the sixty an hour GitHub allows an address unsigned in). Each mod's
//! `mod.json` is then read from raw.githubusercontent.com at that same commit, so the list and
//! any install made from it are of one moment of the repository.
//!
//! An install downloads every file of the mod's folder, checks each against the blob hash the
//! tree gave for it (SHA-1 of `blob <length>\0` and the bytes, as git names a file), keeps to the
//! sizes a pack may have, and reads the result with [`Pack::open`] as the mod host would, all in
//! a staging folder outside the mods folder. Only a pack that passes all of that is moved in
//! ([`swap_in`]); a mod it replaces is moved aside first and deleted once the new one is in.
//! Nothing downloaded is run until the host loads it like any other mod.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use super::mod_pack::{Manifest, Pack, Version};

/// The repository the mods come from, as `owner/name`.
pub const REPOSITORY: &str = "OldSchoolMinecraft/Oxide";
/// The branch read. The mods folder lives on `dev`; `main` has none yet.
pub const BRANCH: &str = "dev";
/// The folder in the repository holding one folder per mod.
const FOLDER: &str = "mods";

const API: &str = "https://api.github.com/repos";
const RAW: &str = "https://raw.githubusercontent.com";

/// The most a mod's files may come to in all, and one of them: a pack's own limits.
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_FILES: usize = 4096;
/// The most an API answer may be: the mods folder's tree, whole.
const MAX_LISTING: u64 = 8 * 1024 * 1024;
const MAX_MANIFEST: u64 = 64 * 1024;

/// One file of a mod in the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFile {
    /// Its path in the mod's folder, with `/` between the parts.
    pub path: String,
    /// Its git blob hash, in hex.
    pub sha: String,
    pub size: u64,
}

/// A mod of the repository's folder, as its `mod.json` describes it.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The folder's name in the repository, which it is installed under.
    pub folder: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// Why this client cannot run it (an API it does not have, a manifest it cannot read);
    /// `None` when it can be installed.
    pub problem: Option<String>,
    pub files: Vec<RemoteFile>,
}

impl Entry {
    /// Its version, for comparing with an installed copy's.
    pub fn parsed_version(&self) -> Option<Version> {
        Version::parse(&self.version).ok()
    }
}

/// The repository's mods at one commit.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub commit: String,
    pub entries: Vec<Entry>,
}

/// The client every request goes through: ten seconds to connect, two minutes in all.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(10)))
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .user_agent(concat!("Oxide/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// What `url` serves, refused past `limit` bytes. GitHub's refusals are put in words.
fn get(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut response = match agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(403 | 429)) => {
            bail!("GitHub refused the request: too many in the last hour. Try again later")
        }
        Err(ureq::Error::StatusCode(404)) => bail!("not found on GitHub ({url})"),
        Err(error) => return Err(error).with_context(|| format!("could not reach {url}")),
    };
    let mut data = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= limit,
        "{url} is larger than {limit} bytes"
    );
    Ok(data)
}

fn get_json(agent: &ureq::Agent, url: &str) -> Result<serde_json::Value> {
    serde_json::from_slice(&get(agent, url, MAX_LISTING)?)
        .with_context(|| format!("{url} did not answer with JSON"))
}

/// Git's name for a file's bytes: SHA-1 of `blob <length>\0` and them, in hex.
pub fn blob_sha(data: &[u8]) -> String {
    let mut context = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
    context.update(format!("blob {}\0", data.len()).as_bytes());
    context.update(data);
    context
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Whether `path`, from the tree, is a plain relative path that stays in the mod's folder.
fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && path.split('/').count() <= 12
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains(['\\', ':', '\0'])
                && !part.starts_with('.')
        })
}

/// The files of the tree under the mods folder, grouped by mod folder: only plain files (no
/// links or submodules), at paths that stay inside their folder.
pub fn group_tree(tree: &serde_json::Value) -> Result<Vec<(String, Vec<RemoteFile>)>> {
    ensure!(
        tree["truncated"].as_bool() != Some(true),
        "GitHub cut the mods folder's listing short"
    );
    let items = tree["tree"].as_array().context("the listing has no tree")?;
    let mut folders: Vec<(String, Vec<RemoteFile>)> = Vec::new();
    for item in items {
        // 100644 and 100755 are files; 120000 is a link and 160000 a submodule.
        let (Some(path), Some("blob"), Some(mode), Some(sha)) = (
            item["path"].as_str(),
            item["type"].as_str(),
            item["mode"].as_str(),
            item["sha"].as_str(),
        ) else {
            continue;
        };
        if mode != "100644" && mode != "100755" {
            continue;
        }
        let Some((folder, rest)) = path.split_once('/') else {
            // A file at the top, such as the API's type definitions, is no mod.
            continue;
        };
        if !safe_path(path) || !super::mod_pack::valid_id(&folder.to_ascii_lowercase()) {
            continue;
        }
        let file = RemoteFile {
            path: rest.to_owned(),
            sha: sha.to_ascii_lowercase(),
            size: item["size"].as_u64().unwrap_or(0),
        };
        match folders.iter_mut().find(|(name, _)| name == folder) {
            Some((_, files)) => files.push(file),
            None => folders.push((folder.to_owned(), vec![file])),
        }
    }
    folders.retain(|(_, files)| files.iter().any(|file| file.path == "mod.json"));
    folders.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(folders)
}

/// An entry from a folder's files and its `mod.json`: what the manifest says of the mod, and
/// whether this client can run it.
pub fn entry(folder: String, files: Vec<RemoteFile>, manifest: &[u8]) -> Entry {
    let json: serde_json::Value = serde_json::from_slice(manifest).unwrap_or_default();
    let text = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
    let problem = match Manifest::parse(manifest) {
        Ok(_) => {
            let total: u64 = files.iter().map(|file| file.size).sum();
            if files.len() > MAX_FILES || total > MAX_TOTAL {
                Some("It is larger than a mod may be.".into())
            } else if let Some(big) = files.iter().find(|file| file.size > MAX_FILE) {
                Some(format!("{} is larger than a mod's file may be.", big.path))
            } else {
                None
            }
        }
        Err(error) => Some(format!("{error:#}")),
    };
    Entry {
        id: Some(text("id"))
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| folder.clone()),
        name: Some(text("name"))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| folder.clone()),
        version: text("version"),
        description: text("description"),
        problem,
        folder,
        files,
    }
}

/// Reads the repository's list of mods. Blocks: run it off the game's thread.
pub fn fetch() -> Result<Catalog> {
    let agent = agent();
    let head = get_json(
        &agent,
        &format!("{API}/{REPOSITORY}/git/ref/heads/{BRANCH}"),
    )?;
    let commit = head["object"]["sha"]
        .as_str()
        .context("GitHub named no commit for the branch")?
        .to_owned();
    ensure!(
        commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "GitHub named a commit that is not one"
    );
    let top = get_json(&agent, &format!("{API}/{REPOSITORY}/git/trees/{commit}"))?;
    let mods_tree = top["tree"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["path"] == FOLDER && item["type"] == "tree")
        })
        .and_then(|item| item["sha"].as_str())
        .context("the repository has no mods folder")?;
    let tree = get_json(
        &agent,
        &format!("{API}/{REPOSITORY}/git/trees/{mods_tree}?recursive=1"),
    )?;
    let mut entries = Vec::new();
    for (folder, files) in group_tree(&tree)? {
        let manifest = files
            .iter()
            .find(|file| file.path == "mod.json")
            .expect("grouped folders have a mod.json");
        let bytes = get(&agent, &raw_url(&commit, &folder, "mod.json"), MAX_MANIFEST)?;
        ensure!(
            blob_sha(&bytes) == manifest.sha,
            "{folder}/mod.json did not arrive as the repository has it"
        );
        entries.push(entry(folder, files, &bytes));
    }
    Ok(Catalog { commit, entries })
}

fn raw_url(commit: &str, folder: &str, path: &str) -> String {
    format!("{RAW}/{REPOSITORY}/{commit}/{FOLDER}/{folder}/{path}")
}

/// Where downloads are put together before they go into the mods folder: beside it, so that
/// the host never sees half a mod, and on the same disk, so the move is a rename.
pub fn staging_root(mods_folder: &Path) -> PathBuf {
    mods_folder.parent().map_or_else(
        || mods_folder.join(".downloads"),
        |root| root.join("downloads"),
    )
}

/// Downloads `entry` at `commit` into a fresh folder under `staging`, checks every file and
/// reads it as a pack. The folder it is in, ready for [`swap_in`]. Blocks.
pub fn download(commit: &str, entry: &Entry, staging: &Path) -> Result<PathBuf> {
    if let Some(problem) = &entry.problem {
        bail!("{}: {problem}", entry.name);
    }
    ensure!(
        super::mod_pack::valid_id(&entry.folder),
        "{:?} is not a folder name a mod may have",
        entry.folder
    );
    let folder = staging.join(&entry.folder);
    if folder.exists() {
        std::fs::remove_dir_all(&folder)
            .with_context(|| format!("could not clear {}", folder.display()))?;
    }
    std::fs::create_dir_all(&folder)?;
    let result = (|| {
        let agent = agent();
        let mut total = 0u64;
        for file in &entry.files {
            ensure!(safe_path(&file.path), "{:?} is not a safe path", file.path);
            let bytes = get(
                &agent,
                &raw_url(commit, &entry.folder, &file.path),
                MAX_FILE,
            )?;
            total += bytes.len() as u64;
            ensure!(
                total <= MAX_TOTAL,
                "{} is larger than a mod may be",
                entry.name
            );
            ensure!(
                blob_sha(&bytes) == file.sha,
                "{} did not arrive as the repository has it",
                file.path
            );
            let path = folder.join(&file.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, &bytes)
                .with_context(|| format!("could not write {}", path.display()))?;
        }
        let pack = Pack::open(&folder).context("the downloaded mod does not load")?;
        ensure!(
            pack.manifest.id == entry.id,
            "the downloaded mod calls itself {:?}, not {:?}",
            pack.manifest.id,
            entry.id
        );
        Ok(folder.clone())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    result
}

/// Puts a downloaded mod into the mods folder as `local/<name>`. Whatever is there under that
/// name, and the installed copy being replaced (`replacing`, which may be under another name
/// or an `.oxmod`), is moved into `staging` first and deleted once the new one is in place;
/// if the move in fails they are put back. `changed` is called each time the mods folder has
/// changed (the old copy gone, the new one in, or the old one back), so the mod host can look
/// at it again: it notices only packs added and taken away, so a copy replaced under the same
/// name has to be seen gone first. The installed path.
pub fn swap_in(
    staged: &Path,
    local: &Path,
    name: &str,
    replacing: Option<&Path>,
    staging: &Path,
    mut changed: impl FnMut(),
) -> Result<PathBuf> {
    std::fs::create_dir_all(local)?;
    let target = local.join(name);
    let mut old: Vec<PathBuf> = Vec::new();
    if let Some(path) = replacing {
        old.push(path.to_owned());
    }
    if target.exists() && !old.contains(&target) {
        old.push(target.clone());
    }
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (i, path) in old.iter().enumerate() {
        // Only what is in the player's own mods folder is touched.
        if !path.starts_with(local) || !path.exists() {
            continue;
        }
        let aside = staging.join(format!(".replaced-{name}-{i}"));
        if aside.exists() {
            remove(&aside)?;
        }
        std::fs::rename(path, &aside)
            .with_context(|| format!("could not move {} aside", path.display()))?;
        moved.push((path.clone(), aside));
    }
    if !moved.is_empty() {
        changed();
    }
    if let Err(error) = std::fs::rename(staged, &target) {
        for (path, aside) in moved.iter().rev() {
            let _ = std::fs::rename(aside, path);
        }
        if !moved.is_empty() {
            changed();
        }
        return Err(error)
            .with_context(|| format!("could not move the mod into {}", local.display()));
    }
    changed();
    for (_, aside) in moved {
        let _ = remove(&aside);
    }
    Ok(target)
}

fn remove(path: &Path) -> Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
