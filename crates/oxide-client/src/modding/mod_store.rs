//! What mods keep between runs, under `mods/` in the data folder: each mod's own small
//! store of JSON values, and the player's choices about mods (which are off, which keys they
//! chose).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use winit::keyboard::KeyCode;

/// A mod's store holds this many bytes of keys and values, in this many keys.
pub const STORAGE_BYTES: usize = 1024 * 1024;
pub const STORAGE_KEYS: usize = 256;
const KEY_BYTES: usize = 64;

/// Writes `bytes` to `path` whole or not at all: to a file beside it, then a rename.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path).with_context(|| format!("replacing {}", path.display()))
}

/// One mod's saved values. A mod reads and writes only its own.
#[derive(Debug, Default)]
pub struct Storage {
    values: BTreeMap<String, serde_json::Value>,
    bytes: usize,
    dirty: bool,
    path: Option<PathBuf>,
}

fn cost(key: &str, value: &serde_json::Value) -> usize {
    key.len() + serde_json::to_vec(value).map_or(0, |bytes| bytes.len())
}

impl Storage {
    /// The store kept at `path`. A file that cannot be read, or that is too large to have
    /// been written by this client, starts the mod with nothing rather than failing it.
    pub fn open(path: PathBuf) -> Self {
        let mut storage = Self {
            path: Some(path.clone()),
            ..Self::default()
        };
        let Ok(metadata) = std::fs::metadata(&path) else {
            return storage;
        };
        if metadata.len() > 2 * STORAGE_BYTES as u64 {
            eprintln!("Mod storage {} is too large; ignored.", path.display());
            return storage;
        }
        let values = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        if let Some(serde_json::Value::Object(values)) = values {
            for (key, value) in values {
                // Kept under the same limits it would be written under.
                let _ = storage.set(&key, value);
            }
            storage.dirty = false;
        }
        storage
    }

    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: &str, value: serde_json::Value) -> Result<()> {
        ensure!(
            !key.is_empty() && key.len() <= KEY_BYTES,
            "a storage key is from 1 to {KEY_BYTES} bytes"
        );
        let old = self.values.get(key).map_or(0, |old| cost(key, old));
        if old == 0 && self.values.len() >= STORAGE_KEYS {
            bail!("storage holds {STORAGE_KEYS} keys already");
        }
        let new = cost(key, &value);
        ensure!(
            self.bytes - old + new <= STORAGE_BYTES,
            "storage would pass {STORAGE_BYTES} bytes"
        );
        self.bytes = self.bytes - old + new;
        self.values.insert(key.to_owned(), value);
        self.dirty = true;
        Ok(())
    }

    pub fn delete(&mut self, key: &str) {
        if let Some(old) = self.values.remove(key) {
            self.bytes -= cost(key, &old);
            self.dirty = true;
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// Writes the values out if any changed since the last time.
    pub fn flush(&mut self) -> Result<()> {
        let Some(path) = self.path.as_ref().filter(|_| self.dirty) else {
            return Ok(());
        };
        write_whole(path, &serde_json::to_vec_pretty(&self.values)?)?;
        self.dirty = false;
        Ok(())
    }
}

/// The player's choices, in `mods/state.json`: the mods switched off, and the key chosen for
/// each binding (by Beta's key names; `NONE` for a binding left without a key).
#[derive(Debug, Default)]
pub struct Choices {
    path: Option<PathBuf>,
    disabled: BTreeSet<String>,
    keys: BTreeMap<String, BTreeMap<String, String>>,
}

impl Choices {
    pub fn load(path: PathBuf) -> Self {
        let mut choices = Self {
            path: Some(path.clone()),
            ..Self::default()
        };
        let Some(json) = std::fs::read(&path)
            .ok()
            .filter(|bytes| bytes.len() <= 1024 * 1024)
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            return choices;
        };
        if let Some(disabled) = json.get("disabled").and_then(|v| v.as_array()) {
            choices.disabled = disabled
                .iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect();
        }
        if let Some(mods) = json.get("keys").and_then(|v| v.as_object()) {
            for (id, keys) in mods {
                let Some(keys) = keys.as_object() else {
                    continue;
                };
                choices.keys.insert(
                    id.clone(),
                    keys.iter()
                        .filter_map(|(binding, key)| Some((binding.clone(), key.as_str()?.into())))
                        .collect(),
                );
            }
        }
        choices
    }

    pub fn disabled(&self, id: &str) -> bool {
        self.disabled.contains(id)
    }

    pub fn set_disabled(&mut self, id: &str, disabled: bool) {
        if disabled {
            self.disabled.insert(id.to_owned());
        } else {
            self.disabled.remove(id);
        }
        self.save();
    }

    /// The key the player chose for a binding: `None` if they chose none yet, `Some(None)`
    /// if they chose to leave it without one.
    pub fn key(&self, id: &str, binding: &str) -> Option<Option<KeyCode>> {
        let name = self.keys.get(id)?.get(binding)?;
        Some(crate::key_names::from_name(name))
    }

    pub fn set_key(&mut self, id: &str, binding: &str, key: Option<KeyCode>) {
        self.keys
            .entry(id.to_owned())
            .or_default()
            .insert(binding.to_owned(), crate::key_names::name(key).to_owned());
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let json = serde_json::json!({ "disabled": self.disabled, "keys": self.keys });
        let written = serde_json::to_vec_pretty(&json)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| write_whole(path, &bytes));
        if let Err(error) = written {
            eprintln!("Saving {}: {error:#}", path.display());
        }
    }
}

#[cfg(test)]
mod tests;
