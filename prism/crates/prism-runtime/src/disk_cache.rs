//! Atomic, checksummed, bounded backend artifact storage. Invalid entries are misses.
use prism_api::{Artifact, ArtifactFormat};
use prism_core::{Error, Result, ShaderStage};
use prism_parser::{ParseOptions, Source};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
const MAGIC: &[u8; 8] = b"PRISMC03";
const MAX_ENTRY: u64 = 64 * 1024 * 1024;
static NONCE: AtomicU64 = AtomicU64::new(0);
#[derive(Clone, Copy, Debug)]
pub struct ArtifactKey {
    digest: [u8; 32],
    format: ArtifactFormat,
}
impl ArtifactKey {
    /// `toolchain` must identify the backend/compiler version; `configuration`
    /// must include target profile, entry selection and every backend option.
    pub fn new(
        source: &Source,
        stage: ShaderStage,
        options: &ParseOptions,
        format: ArtifactFormat,
        toolchain: &str,
        configuration: &str,
    ) -> Result<Self> {
        if toolchain.is_empty() || configuration.is_empty() {
            return Err(Error::new(
                "cache",
                "toolchain and configuration identities are required",
            ));
        }
        let mut hash = blake3::Hasher::new();
        hash.update(&super::fingerprint(source, stage, options));
        for field in [
            format!("{format:?}"),
            toolchain.into(),
            configuration.into(),
        ] {
            hash.update(&(field.len() as u64).to_le_bytes());
            hash.update(field.as_bytes());
        }
        Ok(Self {
            digest: *hash.finalize().as_bytes(),
            format,
        })
    }
}
pub struct DiskCache {
    root: PathBuf,
    max_bytes: u64,
}
impl DiskCache {
    /// Limits apply to completed `.prism` entries. Temporary writes are atomic
    /// and cleaned on normal failure. Separate processes can share this directory.
    pub fn new(root: impl AsRef<Path>, max_bytes: u64) -> Result<Self> {
        if max_bytes == 0 {
            return Err(Error::new("cache", "disk budget must be nonzero"));
        }
        fs::create_dir_all(&root)?;
        Ok(Self {
            root: root.as_ref().to_owned(),
            max_bytes,
        })
    }
    fn path(&self, key: ArtifactKey) -> PathBuf {
        self.root.join(format!(
            "{}.prism",
            blake3::Hash::from_bytes(key.digest).to_hex()
        ))
    }
    pub fn get(&self, key: ArtifactKey) -> Result<Option<Artifact>> {
        let path = self.path(key);
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_ENTRY + 1).read_to_end(&mut bytes)?;
        let decoded = decode(&bytes).filter(|a| a.format == key.format);
        if decoded.is_none() {
            let _ = fs::remove_file(path);
        }
        Ok(decoded)
    }
    pub fn put(&self, key: ArtifactKey, artifact: &Artifact) -> Result<()> {
        if key.format != artifact.format {
            return Err(Error::new(
                "cache",
                "artifact format differs from cache key",
            ));
        }
        let mut bytes = MAGIC.to_vec();
        bytes.push(match artifact.format {
            ArtifactFormat::SpirV => 0,
            ArtifactFormat::Wgsl => 1,
            ArtifactFormat::Hlsl => 2,
            ArtifactFormat::Dxil => 3,
            _ => return Err(Error::new("cache", "unsupported artifact format")),
        });
        let entry = artifact.entry_point.as_bytes();
        let len = u32::try_from(entry.len()).map_err(|e| Error::new("cache", e))?;
        bytes.extend(len.to_le_bytes());
        bytes.extend(entry);
        bytes.extend(&artifact.bytes);
        bytes.extend(blake3::hash(&bytes).as_bytes());
        if bytes.len() as u64 > MAX_ENTRY || bytes.len() as u64 > self.max_bytes {
            return Err(Error::new("cache", "artifact exceeds disk budget"));
        }
        let temporary = self.root.join(format!(
            ".prism-{}-{}.tmp",
            std::process::id(),
            NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| -> Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, self.path(key))?;
            self.evict()
        })();
        let _ = fs::remove_file(temporary);
        result
    }
    fn evict(&self) -> Result<()> {
        let mut entries = Vec::new();
        let mut total = 0u64;
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            if item.path().extension().is_none_or(|e| e != "prism") {
                continue;
            }
            let Ok(meta) = item.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            total = total.saturating_add(meta.len());
            entries.push((meta.modified().ok(), item.path(), meta.len()));
        }
        entries.sort();
        for (_, path, size) in entries {
            if total <= self.max_bytes {
                break;
            }
            match fs::remove_file(path) {
                Ok(()) => total = total.saturating_sub(size),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}
fn decode(bytes: &[u8]) -> Option<Artifact> {
    if bytes.len() < 45 || bytes.len() as u64 > MAX_ENTRY || bytes.get(..8)? != MAGIC {
        return None;
    }
    let (body, checksum) = bytes.split_at(bytes.len() - 32);
    if blake3::hash(body).as_bytes() != checksum {
        return None;
    }
    let format = match body[8] {
        0 => ArtifactFormat::SpirV,
        1 => ArtifactFormat::Wgsl,
        2 => ArtifactFormat::Hlsl,
        3 => ArtifactFormat::Dxil,
        _ => return None,
    };
    let len = u32::from_le_bytes(body.get(9..13)?.try_into().ok()?) as usize;
    let end = 13usize.checked_add(len)?;
    let entry_point = std::str::from_utf8(body.get(13..end)?).ok()?.to_owned();
    Some(Artifact {
        format,
        entry_point,
        bytes: body.get(end..)?.to_vec(),
    })
}
