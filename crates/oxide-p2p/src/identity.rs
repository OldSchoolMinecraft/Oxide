//! Who a player is to other players: an ed25519 key pair in a file.

use anyhow::{Context, Result, anyhow, bail};
use ring::{
    digest,
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{
    fmt, fs,
    io::{Read, Write},
    path::Path,
};

/// A PKCS#8 ed25519 key is under 100 bytes; anything much larger is some other file.
const MAX_FILE: u64 = 4096;

/// An ed25519 public key: the name by which a host or a guest is known.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PublicKey(pub [u8; 32]);

impl fmt::Display for PublicKey {
    /// A short fingerprint, for people to compare.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hash = digest::digest(&digest::SHA256, &self.0);
        for byte in &hash.as_ref()[..8] {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "PublicKey({self})")
    }
}

/// This player's own key pair.
pub struct Identity {
    pkcs8: Vec<u8>,
    pair: Ed25519KeyPair,
}

impl Identity {
    /// A new one, kept nowhere.
    pub fn generate() -> Result<Self> {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow!("the system gave no random numbers"))?;
        Self::from_pkcs8(pkcs8.as_ref().to_vec())
    }

    /// The one kept in `path`, or a new one written there. A file that is there but cannot be
    /// read is an error and stays as it is: replacing it would make this player a stranger.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        match fs::File::open(path) {
            Ok(file) => Self::read(file, path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::create(path),
            Err(error) => Err(error).with_context(|| format!("could not open {}", path.display())),
        }
    }

    pub fn public(&self) -> PublicKey {
        let mut key = [0; 32];
        key.copy_from_slice(self.pair.public_key().as_ref());
        PublicKey(key)
    }

    pub(crate) fn sign(&self, message: &[u8]) -> [u8; 64] {
        let mut signature = [0; 64];
        signature.copy_from_slice(self.pair.sign(message).as_ref());
        signature
    }

    pub(crate) fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    fn from_pkcs8(pkcs8: Vec<u8>) -> Result<Self> {
        let pair = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&pkcs8)
            .map_err(|_| anyhow!("not an ed25519 key"))?;
        Ok(Self { pkcs8, pair })
    }

    fn read(file: fs::File, path: &Path) -> Result<Self> {
        #[cfg(unix)]
        {
            // Best effort: a copy or a restored backup may have come back readable to others.
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("could not read {}", path.display()))?;
        if bytes.len() as u64 > MAX_FILE {
            bail!("{} is not a player key", path.display());
        }
        Self::from_pkcs8(bytes).with_context(|| format!("{} is damaged", path.display()))
    }

    fn create(path: &Path) -> Result<Self> {
        let identity = Self::generate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        // Written beside it and moved into place, so that no half-written key is ever found.
        let mut name = path.file_name().context("no file name")?.to_os_string();
        name.push(format!(".{}.new", std::process::id()));
        let new = path.with_file_name(name);
        let _ = fs::remove_file(&new);
        let written = write_private(&new, &identity.pkcs8).and_then(|()| fs::rename(&new, path));
        if let Err(error) = written {
            let _ = fs::remove_file(&new);
            return Err(error).with_context(|| format!("could not write {}", path.display()));
        }
        Ok(identity)
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Identity({})", self.public())
    }
}

/// Writes a file only this user can read.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_found_again() {
        let folder = std::env::temp_dir().join(format!("oxide-p2p-{}", std::process::id()));
        let path = folder.join("deeper").join("identity.key");
        let made = Identity::load_or_create(&path).unwrap();
        let found = Identity::load_or_create(&path).unwrap();
        assert_eq!(made.public(), found.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A damaged key is told of and left alone.
        fs::write(&path, b"nonsense").unwrap();
        assert!(Identity::load_or_create(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"nonsense");
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(made.public().to_string().len(), 16);
    }
}
