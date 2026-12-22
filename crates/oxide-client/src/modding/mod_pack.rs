//! A mod's pack: `mod.json` and its Luau sources, read from a folder or from an `.oxmod`
//! zip. Everything here treats the pack as untrusted: names and sizes are checked before
//! anything is read, and nothing is ever written.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
    sync::Arc,
};

use anyhow::{Context, Result, bail, ensure};

/// The `format` a `mod.json` must state.
pub const FORMAT: u64 = 1;
/// The API this client implements, as major and minor. Major 0 is not frozen: a minor step
/// may still change what a function does.
pub const API_VERSION: (u32, u32) = (0, 11);
/// The API's features: the names a manifest may list under `uses`, and the names a server
/// will be able to block.
pub const FEATURES: [&str; 21] = [
    "ui",
    "input",
    "storage",
    "audio",
    "client.read",
    "profile",
    "net",
    "player.read",
    "inventory.read",
    "world.read",
    "world.draw",
    "entities.read",
    "anim",
    "entities.local",
    "camera",
    "player.move",
    "chat.read",
    "chat.send",
    "content",
    "world.write",
    "inventory.write",
];

const MAX_ENTRIES: usize = 4096;
const MAX_MANIFEST: u64 = 64 * 1024;
const MAX_SCRIPT: u64 = 1024 * 1024;
const MAX_FILE: u64 = 16 * 1024 * 1024;
/// An image a mod may load, as the file it is in the pack.
const MAX_IMAGE: u64 = 4 * 1024 * 1024;
/// The parts of the game a mod may say it stands in for (`replaces`).
pub const REPLACEABLE: [&str; 1] = ["minimap"];
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
/// A zip entry may inflate to this many times its packed size, past the first mebibyte.
const MAX_RATIO: u64 = 200;
const MAX_DEPTH: usize = 12;
/// The memory a mod's VM may ask for, in mebibytes: what it gets unasked, and the most.
pub const DEFAULT_MEMORY_MIB: u32 = 32;
pub const MAX_MEMORY_MIB: u32 = 128;

/// `major.minor.patch`; the parts left out are zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u32; 3]);

impl Version {
    pub fn parse(text: &str) -> Result<Self> {
        let mut parts = [0; 3];
        for (count, part) in text.split('.').enumerate() {
            ensure!(count < 3, "version {text:?} has more than three parts");
            ensure!(
                !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit()),
                "version {text:?} is not numbers separated by dots"
            );
            parts[count] = part.parse()?;
        }
        Ok(Self(parts))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// A version range: comparisons separated by spaces, all of which must hold. `*` or an empty
/// range accepts every version; a bare version means that version or a later one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Range(Vec<(Comparison, Version)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comparison {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

impl Range {
    pub fn parse(text: &str) -> Result<Self> {
        let mut terms = Vec::new();
        for term in text.split_whitespace().filter(|term| *term != "*") {
            let (comparison, version) = if let Some(rest) = term.strip_prefix(">=") {
                (Comparison::GreaterOrEqual, rest)
            } else if let Some(rest) = term.strip_prefix("<=") {
                (Comparison::LessOrEqual, rest)
            } else if let Some(rest) = term.strip_prefix('>') {
                (Comparison::Greater, rest)
            } else if let Some(rest) = term.strip_prefix('<') {
                (Comparison::Less, rest)
            } else if let Some(rest) = term.strip_prefix('=') {
                (Comparison::Equal, rest)
            } else {
                (Comparison::GreaterOrEqual, term)
            };
            terms.push((comparison, Version::parse(version)?));
        }
        ensure!(
            terms.len() <= 4,
            "version range {text:?} has too many terms"
        );
        Ok(Self(terms))
    }

    pub fn contains(&self, version: Version) -> bool {
        self.0.iter().all(|&(comparison, bound)| match comparison {
            Comparison::Less => version < bound,
            Comparison::LessOrEqual => version <= bound,
            Comparison::Equal => version == bound,
            Comparison::GreaterOrEqual => version >= bound,
            Comparison::Greater => version > bound,
        })
    }
}

/// `mod.json`. Keys this version does not know are ignored.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// Lowercase words joined by dots: the mod's name in storage, bindings and commands.
    pub id: String,
    pub name: String,
    pub version: Version,
    pub authors: Vec<String>,
    pub description: String,
    /// The API the mod was written for: the client's major, and a minor no later than its own.
    pub api: (u32, u32),
    /// The module `require` would know the entry script by, such as `main`.
    pub entry: String,
    /// The features the mod cannot work without. It grants nothing: every mod has the whole
    /// API. It is there to say which mods a blocked feature affects.
    pub uses: Vec<String>,
    pub depends: Vec<(String, Range)>,
    pub conflicts: Vec<String>,
    /// The parts of the game this mod stands in for while it runs, from `REPLACEABLE`: the
    /// game's own is switched off, and its keys are free.
    pub replaces: Vec<String>,
    /// `"scope": "server"`: the mod belongs to the server that sent it.
    pub server_scope: bool,
    pub memory_mib: u32,
}

/// Whether `id` is lowercase words of letters, digits, `-` and `_`, joined by dots.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.split('.').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() as u64 <= MAX_MANIFEST,
            "mod.json is larger than {MAX_MANIFEST} bytes"
        );
        let json: serde_json::Value =
            serde_json::from_slice(bytes).context("mod.json is not JSON")?;
        let object = json.as_object().context("mod.json is not an object")?;
        let text = |key: &str, limit: usize| -> Result<Option<String>> {
            match object.get(key) {
                None | Some(serde_json::Value::Null) => Ok(None),
                Some(serde_json::Value::String(value)) => {
                    ensure!(
                        value.len() <= limit,
                        "\"{key}\" is longer than {limit} bytes"
                    );
                    Ok(Some(value.clone()))
                }
                Some(_) => bail!("\"{key}\" is not text"),
            }
        };
        let list = |key: &str, limit: usize| -> Result<Vec<String>> {
            match object.get(key) {
                None | Some(serde_json::Value::Null) => Ok(Vec::new()),
                Some(serde_json::Value::Array(values)) => {
                    ensure!(values.len() <= 64, "\"{key}\" has more than 64 entries");
                    values
                        .iter()
                        .map(|value| {
                            let value = value
                                .as_str()
                                .with_context(|| format!("\"{key}\" holds something not text"))?;
                            ensure!(value.len() <= limit, "an entry of \"{key}\" is too long");
                            Ok(value.to_owned())
                        })
                        .collect()
                }
                Some(_) => bail!("\"{key}\" is not a list"),
            }
        };
        let format = object.get("format").and_then(serde_json::Value::as_u64);
        ensure!(
            format == Some(FORMAT),
            "\"format\" must be {FORMAT}; this client reads no other"
        );
        let id = text("id", 64)?.context("\"id\" is missing")?;
        ensure!(
            valid_id(&id),
            "\"id\" {id:?} must be lowercase words of a-z, 0-9, - and _, joined by dots"
        );
        let name = text("name", 64)?.unwrap_or_else(|| id.clone());
        ensure!(!name.trim().is_empty(), "\"name\" is empty");
        let version = Version::parse(&text("version", 32)?.context("\"version\" is missing")?)?;
        let api = text("api", 16)?.context("\"api\" is missing")?;
        let api_version = Version::parse(&api)?;
        ensure!(
            api.split('.').count() == 2,
            "\"api\" {api:?} must be a major and a minor, such as \"{}.{}\"",
            API_VERSION.0,
            API_VERSION.1
        );
        let api = (api_version.0[0], api_version.0[1]);
        ensure!(
            api.0 == API_VERSION.0 && api.1 <= API_VERSION.1,
            "the mod needs API {}.{}; this client has {}.{}",
            api.0,
            api.1,
            API_VERSION.0,
            API_VERSION.1
        );
        let entry = text("entry", 128)?.unwrap_or_else(|| "scripts/main.luau".into());
        let entry = module_name(&entry)
            .with_context(|| format!("\"entry\" {entry:?} must be a .luau file under scripts/"))?;
        let uses = list("uses", 32)?;
        for feature in &uses {
            ensure!(
                FEATURES.contains(&feature.as_str()),
                "\"uses\" names {feature:?}, which is not a feature"
            );
        }
        let mut depends = Vec::new();
        match object.get("depends") {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::Object(entries)) => {
                ensure!(entries.len() <= 32, "\"depends\" has more than 32 entries");
                for (other, range) in entries {
                    ensure!(
                        valid_id(other),
                        "\"depends\" names {other:?}, which is not an id"
                    );
                    ensure!(*other != id, "the mod depends on itself");
                    let range = range
                        .as_str()
                        .with_context(|| format!("the range for {other:?} is not text"))?;
                    depends.push((other.clone(), Range::parse(range)?));
                }
            }
            Some(_) => bail!("\"depends\" is not an object of ids and version ranges"),
        }
        let conflicts = list("conflicts", 64)?;
        for other in &conflicts {
            ensure!(
                valid_id(other),
                "\"conflicts\" names {other:?}, which is not an id"
            );
        }
        let replaces = list("replaces", 32)?;
        for part in &replaces {
            ensure!(
                REPLACEABLE.contains(&part.as_str()),
                "\"replaces\" names {part:?}; a mod can replace: {}",
                REPLACEABLE.join(", ")
            );
        }
        let server_scope = match text("scope", 16)?.as_deref() {
            None | Some("any") => false,
            Some("server") => true,
            Some(other) => bail!("\"scope\" {other:?} is neither \"any\" nor \"server\""),
        };
        let memory_mib = match object.get("memory_mib") {
            None | Some(serde_json::Value::Null) => DEFAULT_MEMORY_MIB,
            Some(value) => {
                let value = value
                    .as_u64()
                    .context("\"memory_mib\" is not a whole number")?;
                ensure!(
                    (1..=u64::from(MAX_MEMORY_MIB)).contains(&value),
                    "\"memory_mib\" must be from 1 to {MAX_MEMORY_MIB}"
                );
                value as u32
            }
        };
        Ok(Self {
            id,
            name,
            version,
            authors: list("authors", 64)?,
            description: text("description", 1024)?.unwrap_or_default(),
            api,
            entry,
            uses,
            depends,
            conflicts,
            replaces,
            server_scope,
            memory_mib,
        })
    }
}

/// The name `require` knows a script by: its path under `scripts/` without the extension.
fn module_name(path: &str) -> Option<String> {
    let name = path.strip_prefix("scripts/")?;
    let name = name
        .strip_suffix(".luau")
        .or_else(|| name.strip_suffix(".lua"))?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// Whether a pack may hold a file by this name: forward slashes, no step up or out, nothing
/// a filesystem reads as a drive, a device or a hidden trick.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && !name.starts_with('/')
        && !name.contains(['\\', ':', '\0'])
        && name.split('/').count() <= MAX_DEPTH
        && name.trim_end_matches('/').split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.ends_with(['.', ' '])
        })
}

/// The path under `assets/` an image is known by, if `name` is one a mod may load.
fn image_name(name: &str) -> Option<String> {
    let path = name.strip_prefix("assets/")?;
    (path.len() > 4 && path.to_ascii_lowercase().ends_with(".png")).then(|| path.to_owned())
}

/// What a file of data under `assets/` (JSON, a table, a language) is kept under, among the scripts. It
/// begins with `@`, which no module `require` takes can hold, so a text is never run.
fn text_name(name: &str) -> Option<String> {
    let path = name.strip_prefix("assets/")?;
    let lower = path.to_ascii_lowercase();
    [".json", ".csv", ".lang"]
        .iter()
        .any(|end| lower.len() > end.len() && lower.ends_with(end))
        .then(|| format!("@{path}"))
}

/// The path under `assets/` a sound is known by, if `name` is one a mod may play.
fn sound_name(name: &str) -> Option<String> {
    let path = name.strip_prefix("assets/")?;
    (path.len() > 4 && path.to_ascii_lowercase().ends_with(".ogg")).then(|| path.to_owned())
}

/// A sound file of a pack is at most this large.
const MAX_SOUND: u64 = 4 * 1024 * 1024;

/// A pack's files as they were read, before the manifest is understood.
pub struct Files {
    pub manifest: Vec<u8>,
    pub scripts: BTreeMap<String, String>,
    pub images: BTreeMap<String, Arc<Vec<u8>>>,
    pub sounds: BTreeMap<String, Arc<Vec<u8>>>,
}

/// A pack that passed every check, with its scripts in memory.
#[derive(Clone, Debug)]
pub struct Pack {
    pub manifest: Manifest,
    /// `mod.json` as it was read, which `archive` hands on unchanged.
    pub source: Arc<Vec<u8>>,
    /// The Luau sources by module name (`main`, `shop/window`), and the data under
    /// `assets/` by their path from there after an `@`.
    pub scripts: BTreeMap<String, String>,
    /// The PNG files under `assets/`, by their path from there, still encoded: a mod asks
    /// for the ones it draws.
    pub images: BTreeMap<String, Arc<Vec<u8>>>,
    /// The Ogg Vorbis files under `assets/`, by their path from there, still encoded.
    pub sounds: BTreeMap<String, Arc<Vec<u8>>>,
}

impl Pack {
    /// Reads the pack at `path`: a folder holding `mod.json`, or an `.oxmod` zip of one.
    pub fn open(path: &Path) -> Result<Self> {
        Self::checked(if path.is_dir() {
            read_folder(path)?
        } else {
            read_zip(path)?
        })
    }

    /// Reads an `.oxmod` held in memory, as another player's game sent it.
    pub fn from_archive(bytes: &[u8]) -> Result<Self> {
        Self::checked(read_archive(std::io::Cursor::new(bytes))?)
    }

    fn checked(files: Files) -> Result<Self> {
        let Files {
            manifest: source,
            scripts,
            images,
            sounds,
        } = files;
        let manifest = Manifest::parse(&source)?;
        ensure!(
            scripts.contains_key(&manifest.entry),
            "the entry script scripts/{}.luau is not in the pack",
            manifest.entry
        );
        Ok(Self {
            manifest,
            source: Arc::new(source),
            scripts,
            images,
            sounds,
        })
    }

    /// How much there is of it: what it takes to hold.
    pub fn unpacked(&self) -> u64 {
        let scripts = self.scripts.values().map(String::len);
        let files = self.images.values().chain(self.sounds.values());
        scripts.chain(files.map(|file| file.len())).sum::<usize>() as u64
    }

    /// The pack as an `.oxmod` for another player's game: what a mod can use of it, in one
    /// order and with one date, so that the same pack always makes the same bytes.
    pub fn archive(&self) -> Result<Vec<u8>> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        // Pictures and sounds are packed already.
        let stored = options.compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mod.json", options)?;
        zip.write_all(&self.source)?;
        for (name, text) in &self.scripts {
            let file = match name.strip_prefix('@') {
                Some(path) => format!("assets/{path}"),
                None => format!("scripts/{name}.luau"),
            };
            zip.start_file(file, options)?;
            zip.write_all(text.as_bytes())?;
        }
        for (name, bytes) in self.images.iter().chain(&self.sounds) {
            zip.start_file(format!("assets/{name}"), stored)?;
            zip.write_all(bytes)?;
        }
        Ok(zip.finish()?.into_inner())
    }
}

fn script_text(name: &str, bytes: Vec<u8>) -> Result<String> {
    // Source text only: a compiled chunk is never loaded, whatever its name says.
    let text = String::from_utf8(bytes).with_context(|| format!("{name} is not UTF-8 text"))?;
    ensure!(!text.contains('\0'), "{name} is not text");
    Ok(text)
}

fn read_folder(root: &Path) -> Result<Files> {
    let manifest = read_capped(&root.join("mod.json"), MAX_MANIFEST)
        .with_context(|| format!("{} has no readable mod.json", root.display()))?;
    let mut scripts = BTreeMap::new();
    let mut images = BTreeMap::new();
    let mut sounds = BTreeMap::new();
    let mut total = manifest.len() as u64;
    let mut entries = 0;
    let mut pending = vec![
        (root.join("scripts"), String::from("scripts"), 1),
        (root.join("assets"), String::from("assets"), 1),
    ];
    while let Some((folder, prefix, depth)) = pending.pop() {
        let Ok(listing) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in listing {
            let entry = entry?;
            entries += 1;
            ensure!(
                entries <= MAX_ENTRIES,
                "the pack has more than {MAX_ENTRIES} files"
            );
            // A link could lead out of the pack; neither files nor folders are followed.
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            let Some(file_name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let name = format!("{prefix}/{file_name}");
            if !safe_name(&name) {
                continue;
            }
            if kind.is_dir() {
                ensure!(
                    depth < MAX_DEPTH,
                    "the pack's folders are nested too deeply"
                );
                pending.push((entry.path(), name, depth + 1));
            } else if let Some(text) = text_name(&name) {
                // One too large or in another encoding is left out, as any file no mod reads
                // is: the pack is none the worse for it.
                let Ok(bytes) = read_capped(&entry.path(), MAX_SCRIPT) else {
                    continue;
                };
                total += bytes.len() as u64;
                ensure!(
                    total <= MAX_TOTAL,
                    "the pack is larger than {MAX_TOTAL} bytes"
                );
                if let Ok(bytes) = script_text(&name, bytes) {
                    scripts.insert(text, bytes);
                }
            } else if let Some(module) = module_name(&name) {
                let bytes = read_capped(&entry.path(), MAX_SCRIPT)
                    .with_context(|| format!("reading {name}"))?;
                total += bytes.len() as u64;
                ensure!(
                    total <= MAX_TOTAL,
                    "the pack is larger than {MAX_TOTAL} bytes"
                );
                scripts.insert(module, script_text(&name, bytes)?);
            } else if let Some(image) = image_name(&name) {
                let bytes = read_capped(&entry.path(), MAX_IMAGE)
                    .with_context(|| format!("reading {name}"))?;
                total += bytes.len() as u64;
                ensure!(
                    total <= MAX_TOTAL,
                    "the pack is larger than {MAX_TOTAL} bytes"
                );
                images.insert(image, Arc::new(bytes));
            } else if let Some(sound) = sound_name(&name) {
                let bytes = read_capped(&entry.path(), MAX_SOUND)
                    .with_context(|| format!("reading {name}"))?;
                total += bytes.len() as u64;
                ensure!(
                    total <= MAX_TOTAL,
                    "the pack is larger than {MAX_TOTAL} bytes"
                );
                sounds.insert(sound, Arc::new(bytes));
            }
        }
    }
    Ok(Files {
        manifest,
        scripts,
        images,
        sounds,
    })
}

fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "{} is larger than {limit} bytes",
        path.display()
    );
    Ok(bytes)
}

fn read_zip(path: &Path) -> Result<Files> {
    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    read_archive(file)
}

/// Reads a zipped pack. Every entry's name and stated size is checked before any is inflated,
/// and each read stops at the entry's limit whatever the archive states.
pub fn read_archive(reader: impl Read + std::io::Seek) -> Result<Files> {
    let mut archive = zip::ZipArchive::new(reader).context("the pack is not a zip")?;
    ensure!(
        archive.len() <= MAX_ENTRIES,
        "the pack has more than {MAX_ENTRIES} entries"
    );
    let mut names = BTreeSet::new();
    let mut total = 0_u64;
    let mut wanted = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .context("the pack has an unreadable entry")?;
        let name = entry
            .name()
            .context("the pack has an entry whose name is not text")?
            .into_owned();
        ensure!(safe_name(&name), "the pack holds an unsafe name: {name:?}");
        ensure!(!entry.is_symlink(), "the pack holds a link: {name:?}");
        ensure!(
            names.insert(name.trim_end_matches('/').to_ascii_lowercase()),
            "the pack holds {name:?} twice"
        );
        if entry.is_dir() {
            continue;
        }
        let limit = if name == "mod.json" {
            MAX_MANIFEST
        } else if module_name(&name).is_some()
            || text_name(&name).is_some() && entry.size() <= MAX_SCRIPT
        {
            MAX_SCRIPT
        } else if image_name(&name).is_some() {
            MAX_IMAGE
        } else if sound_name(&name).is_some() {
            MAX_SOUND
        } else {
            MAX_FILE
        };
        ensure!(entry.size() <= limit, "{name} is larger than {limit} bytes");
        ensure!(
            entry.size() <= 1024 * 1024
                || entry.size() / entry.compressed_size().max(1) <= MAX_RATIO,
            "{name} inflates more than {MAX_RATIO} times"
        );
        total += entry.size();
        ensure!(
            total <= MAX_TOTAL,
            "the pack inflates to more than {MAX_TOTAL} bytes"
        );
        if limit != MAX_FILE {
            wanted.push((index, name, limit));
        }
    }
    let mut manifest = None;
    let mut scripts = BTreeMap::new();
    let mut images = BTreeMap::new();
    let mut sounds = BTreeMap::new();
    for (index, name, limit) in wanted {
        let entry = archive
            .by_index(index)
            .with_context(|| format!("{name} cannot be read"))?;
        let mut bytes = Vec::new();
        entry.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= limit,
            "{name} is larger than {limit} bytes"
        );
        if let Some(module) = module_name(&name) {
            scripts.insert(module, script_text(&name, bytes)?);
        } else if let Some(text) = text_name(&name) {
            if let Ok(bytes) = script_text(&name, bytes) {
                scripts.insert(text, bytes);
            }
        } else if let Some(image) = image_name(&name) {
            images.insert(image, Arc::new(bytes));
        } else if let Some(sound) = sound_name(&name) {
            sounds.insert(sound, Arc::new(bytes));
        } else {
            manifest = Some(bytes);
        }
    }
    Ok(Files {
        manifest: manifest.context("the pack has no mod.json")?,
        scripts,
        images,
        sounds,
    })
}

/// What a folder pack looks like on disk now: it changes when a file in it is added, removed
/// or saved, which is how `--mod-dev` knows to load it again.
pub fn fingerprint(root: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut pending = vec![root.join("scripts"), root.join("assets")];
    let mut files = vec![root.join("mod.json")];
    let mut seen = 0;
    while let Some(folder) = pending.pop() {
        let Ok(listing) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in listing.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                break;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => pending.push(entry.path()),
                Ok(kind) if kind.is_file() => files.push(entry.path()),
                _ => {}
            }
        }
    }
    files.sort();
    for file in files {
        file.hash(&mut hasher);
        if let Ok(metadata) = std::fs::metadata(&file) {
            metadata.len().hash(&mut hasher);
            metadata.modified().ok().hash(&mut hasher);
        }
    }
    hasher.finish()
}

// Its path is spelled out for `oxide-modkit`, which reads this file too.
#[cfg(test)]
#[path = "mod_pack/tests.rs"]
pub(crate) mod tests;
