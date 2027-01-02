//! The mods a world needs, on their way from its host to those who join.
//!
//! A pack is known by the SHA-256 of its archive and by nothing else: that is what the host
//! lists, what the guest asks for, and the only name it is kept under
//! (`mods/cache/<hash>.oxmod`). So a pack is fetched once whoever sends it, one that is not
//! what was listed is thrown away, and nothing the host writes becomes a file's name. The
//! cache is not the mods folder: what is in it runs only while visiting a world that needs it.

use std::{
    collections::BTreeMap,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};

use super::Offer;
use crate::mod_pack::{API_VERSION, Pack};

/// The largest archive a guest takes, which is what a pack may hold unpacked.
pub const MAX_PACK: u64 = 64 * 1024 * 1024;
/// And all the archives of one world together, packed and unpacked.
pub const MAX_WORLD: u64 = 256 * 1024 * 1024;
/// What the cache keeps between visits, the packs used last.
const CACHE_LIMIT: u64 = 512 * 1024 * 1024;
const PIECE: usize = 32 * 1024;

/// The SHA-256 of a pack's archive.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash(pub [u8; 32]);

impl Hash {
    pub fn of(bytes: &[u8]) -> Self {
        let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
        let mut hash = [0; 32];
        hash.copy_from_slice(digest.as_ref());
        Self(hash)
    }
}

impl std::fmt::Display for Hash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl std::fmt::Debug for Hash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

impl std::str::FromStr for Hash {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()),
            "a mod's hash is not one"
        );
        let mut hash = [0; 32];
        for (byte, pair) in hash.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair)?, 16)?;
        }
        Ok(Self(hash))
    }
}

/// The packs a host shares, archived once and served to whoever joins.
#[derive(Clone, Default)]
pub struct Shelf {
    pub offers: Vec<Offer>,
    archives: Arc<BTreeMap<Hash, Vec<u8>>>,
}

impl Shelf {
    /// Archives `packs`. Compressing takes a while: not for the game's thread.
    pub fn new(packs: &[Pack]) -> Result<Self> {
        let mut offers = Vec::new();
        let mut archives = BTreeMap::new();
        let unpacked: u64 = packs.iter().map(Pack::unpacked).sum();
        ensure!(
            unpacked <= MAX_WORLD,
            "This world's mods are too large to share: {} MiB",
            unpacked >> 20
        );
        for pack in packs {
            let manifest = &pack.manifest;
            let bytes = pack
                .archive()
                .with_context(|| format!("packing the mod {}", manifest.name))?;
            // What a guest's game would refuse is said here, where it can be seen to.
            Pack::from_archive(&bytes)
                .with_context(|| format!("the mod {} cannot be shared", manifest.name))?;
            let hash = Hash::of(&bytes);
            offers.push(Offer {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                version: manifest.version.to_string(),
                api: manifest.api,
                size: bytes.len() as u64,
                hash,
            });
            archives.insert(hash, bytes);
        }
        let total: u64 = offers.iter().map(|offer| offer.size).sum();
        ensure!(
            total <= MAX_WORLD && offers.iter().all(|offer| offer.size <= MAX_PACK),
            "This world's mods are too large to share: {} MiB",
            total >> 20
        );
        Ok(Self {
            offers,
            archives: Arc::new(archives),
        })
    }

    /// Answers one guest's request on a stream of its own: the pack's hash and how much of it
    /// they have, answered with the rest. `allowance` is what this guest may still be sent.
    pub fn serve(&self, mut stream: impl Read + Write, allowance: &AtomicU64) -> Result<()> {
        let mut request = [0; 40];
        stream.read_exact(&mut request)?;
        let mut hash = [0; 32];
        hash.copy_from_slice(&request[..32]);
        let mut from = [0; 8];
        from.copy_from_slice(&request[32..]);
        let archive = self
            .archives
            .get(&Hash(hash))
            .context("a guest asked for a mod this world does not have")?;
        let rest = usize::try_from(u64::from_be_bytes(from))
            .ok()
            .and_then(|from| archive.get(from..))
            .context("a guest asked for more of a mod than there is")?;
        allowance
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(rest.len() as u64)
            })
            .map_err(|_| anyhow::anyhow!("a guest asked for the mods again and again"))?;
        for piece in rest.chunks(PIECE) {
            stream.write_all(piece)?;
        }
        stream.flush()?;
        Ok(())
    }

    /// What a guest may be sent in one visit: everything, and as much again for what was
    /// lost on the way.
    pub fn allowance(&self) -> u64 {
        2 * self.offers.iter().map(|offer| offer.size).sum::<u64>()
    }
}

/// Why these mods cannot run in this game, if one cannot, in words for the player.
pub fn unsuitable(offers: &[Offer]) -> Option<String> {
    if let Some(offer) = offers
        .iter()
        .find(|offer| offer.api.0 != API_VERSION.0 || offer.api.1 > API_VERSION.1)
    {
        return Some(format!(
            "This world's mod {} needs mod API {}.{}, and this game has {}.{}. {}",
            offer.name,
            offer.api.0,
            offer.api.1,
            API_VERSION.0,
            API_VERSION.1,
            if offer.api > API_VERSION {
                "Update Oxide to join."
            } else {
                "The host needs a newer version of the mod."
            }
        ));
    }
    let total: u64 = offers.iter().map(|offer| offer.size).sum();
    (total > MAX_WORLD).then(|| {
        format!(
            "This world's mods are {} MiB together; {} MiB is the most.",
            total >> 20,
            MAX_WORLD >> 20
        )
    })
}

/// The packs this game has had from other players.
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    /// The cache beside the player's own mods, under the data folder's `mods`.
    pub fn new(mods: &Path) -> Self {
        Self {
            root: mods.join("cache"),
        }
    }

    fn path(&self, hash: Hash) -> PathBuf {
        self.root.join(format!("{hash}.oxmod"))
    }

    fn part(&self, hash: Hash) -> PathBuf {
        self.root.join(format!("{hash}.part"))
    }

    /// The archive listed as `offer`, if it is here and still what it was.
    pub fn get(&self, offer: &Offer) -> Option<Vec<u8>> {
        let path = self.path(offer.hash);
        if std::fs::metadata(&path).ok()?.len() != offer.size {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        if Hash::of(&bytes) != offer.hash {
            return None;
        }
        // Used now, so it is not among the first to go.
        if let Ok(file) = std::fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// Fetches the archive listed as `offer`, on a stream `open` gives, telling `progress`
    /// how much of it is here. What an earlier try left behind is carried on from.
    pub fn fetch<S: Read + Write>(
        &self,
        offer: &Offer,
        mut open: impl FnMut() -> Result<S>,
        mut progress: impl FnMut(u64),
    ) -> Result<Vec<u8>> {
        std::fs::create_dir_all(&self.root)
            .with_context(|| format!("could not make {}", self.root.display()))?;
        let part = self.part(offer.hash);
        let mut held = match std::fs::metadata(&part) {
            Ok(found) if found.is_file() && found.len() <= offer.size => std::fs::read(&part)?,
            _ => Vec::new(),
        };
        loop {
            let resumed = !held.is_empty();
            let bytes = self.receive(offer, &part, held, open()?, &mut progress)?;
            if Hash::of(&bytes) == offer.hash {
                std::fs::rename(&part, self.path(offer.hash)).context("could not keep the mod")?;
                return Ok(bytes);
            }
            let _ = std::fs::remove_file(&part);
            // The piece kept from before may be what was wrong: once more from the start.
            ensure!(
                resumed,
                "The mod {} did not arrive as the host listed it. It was thrown away.",
                offer.name
            );
            held = Vec::new();
        }
    }

    fn receive(
        &self,
        offer: &Offer,
        part: &Path,
        mut held: Vec<u8>,
        mut stream: impl Read + Write,
        progress: &mut impl FnMut(u64),
    ) -> Result<Vec<u8>> {
        let mut request = offer.hash.0.to_vec();
        request.extend((held.len() as u64).to_be_bytes());
        stream.write_all(&request)?;
        stream.flush()?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(held.is_empty())
            .open(part)
            .with_context(|| format!("could not write {}", part.display()))?;
        std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0))?;
        let mut piece = vec![0; PIECE];
        progress(held.len() as u64);
        while (held.len() as u64) < offer.size {
            let wanted = (offer.size - held.len() as u64).min(PIECE as u64) as usize;
            let count = match stream.read(&mut piece[..wanted]) {
                Ok(0) => bail!("The host stopped sending the mod {}.", offer.name),
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("The mod {} did not arrive", offer.name));
                }
            };
            file.write_all(&piece[..count])
                .context("could not keep the mod: is the disk full?")?;
            held.extend_from_slice(&piece[..count]);
            progress(held.len() as u64);
        }
        file.sync_all()?;
        Ok(held)
    }

    /// Clears out the packs used longest ago past what the cache keeps, and pieces of packs
    /// nobody came back for within a week. Those in `keep` stay.
    pub fn tidy(&self, keep: &[Hash]) {
        self.tidy_to(keep, CACHE_LIMIT);
    }

    fn tidy_to(&self, keep: &[Hash], limit: u64) {
        let Ok(listing) = std::fs::read_dir(&self.root) else {
            return;
        };
        let mut packs = Vec::new();
        for entry in listing.flatten() {
            let path = entry.path();
            // Only what this cache wrote is its to remove.
            let Some(hash) = path
                .file_stem()
                .and_then(|name| name.to_str())
                .and_then(|name| name.parse::<Hash>().ok())
            else {
                continue;
            };
            let Ok(found) = entry.metadata().and_then(|m| Ok((m.len(), m.modified()?))) else {
                continue;
            };
            match path.extension().and_then(|e| e.to_str()) {
                Some("part")
                    if found
                        .1
                        .elapsed()
                        .is_ok_and(|age| age > Duration::from_secs(7 * 86400)) =>
                {
                    let _ = std::fs::remove_file(path);
                }
                Some("oxmod" | "part") => packs.push((found.1, found.0, hash, path)),
                _ => {}
            }
        }
        packs.sort();
        let mut total: u64 = packs.iter().map(|(_, size, ..)| size).sum();
        for (_, size, hash, path) in packs {
            if total <= limit {
                break;
            }
            if !keep.contains(&hash) && std::fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}

/// Reads an archive as the pack that was listed: the host's word about it must hold.
pub fn open(offer: &Offer, bytes: &[u8]) -> Result<Pack> {
    let pack = Pack::from_archive(bytes)
        .with_context(|| format!("The mod {} cannot be read", offer.name))?;
    ensure!(
        pack.manifest.id == offer.id
            && pack.manifest.version.to_string() == offer.version
            && pack.manifest.api == offer.api,
        "The mod {} is not the one the host listed.",
        offer.name
    );
    Ok(pack)
}

#[cfg(test)]
mod tests;
