//! Saved servers and asynchronous Legacy Tracker metadata.
use crate::fs;
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
/// Server icons on screen at once: the rows of the tallest list a window shows. With the
/// players' skins and capes and the emote models' textures (`emote::model::layers`) these
/// fill the 256 layers a texture array is sure to have.
pub const SERVER_ICON_SLOTS: usize = 96;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub address: String,
    /// The protocol to join with; `None` detects it (see DocOps docs/ALPHA_SERVERS.md).
    pub version: Option<crate::protocol::Version>,
}
impl Server {
    pub fn new(name: &str, address: &str) -> Self {
        Self {
            name: name.into(),
            address: address.into(),
            version: None,
        }
    }
}
pub fn featured() -> Vec<Server> {
    vec![
        Server::new("Old School Minecraft", "os-mc.net"),
        // It answers Beta 1.7.3's handshake, then turns protocol 14 away.
        Server {
            version: Some(crate::protocol::Version::Beta11),
            ..Server::new("AlphaPlace!", "alphaplace.net")
        },
    ]
}
pub fn address(value: &str) -> Result<String> {
    let value = value.trim();
    ensure!(
        !value.is_empty() && !value.chars().any(char::is_whitespace),
        "Enter a server hostname or IP address"
    );
    let result = if value.starts_with('[') {
        let end = value.find(']').context("Close the IPv6 address with ]")?;
        value[1..end]
            .parse::<std::net::Ipv6Addr>()
            .context("Invalid IPv6 address")?;
        if end + 1 == value.len() {
            format!("{value}:25565")
        } else {
            ensure!(
                value.as_bytes().get(end + 1) == Some(&b':'),
                "Use [IPv6]:port"
            );
            value.to_owned()
        }
    } else if value.matches(':').count() > 1 {
        let ip = value
            .parse::<std::net::Ipv6Addr>()
            .context("Use [IPv6]:port")?;
        format!("[{ip}]:25565")
    } else if value.contains(':') {
        value.to_owned()
    } else {
        format!("{value}:25565")
    };
    let (host, port) = result.rsplit_once(':').context("Missing port")?;
    ensure!(
        !host.is_empty() && port.parse::<u16>().is_ok_and(|p| p > 0),
        "Use a port between 1 and 65535"
    );
    ensure!(
        !host.contains('/') && !host.contains('\\'),
        "Enter a hostname, not a URL"
    );
    Ok(result)
}
pub fn load(path: &Path) -> Result<Vec<Server>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).context("Could not read saved servers")?;
    value
        .as_array()
        .context("Saved servers must be a list")?
        .iter()
        .map(|v| {
            let name = v["name"].as_str().context("Missing server name")?;
            let host = v["address"].as_str().context("Missing server address")?;
            address(host)?;
            ensure!(!name.trim().is_empty(), "Missing server name");
            Ok(Server {
                name: name.into(),
                address: host.into(),
                version: v["version"]
                    .as_str()
                    .and_then(crate::protocol::Version::from_id),
            })
        })
        .collect()
}
pub fn save(path: &Path, servers: &[Server]) -> Result<()> {
    // Preserve an unreadable existing list rather than silently replacing it.
    load(path).context("Existing server list must be repaired before saving")?;
    let rows: Vec<_> = servers
        .iter()
        .map(|s| {
            let mut row = serde_json::json!({"name": s.name, "address": s.address});
            if let Some(version) = s.version {
                row["version"] = version.id().into();
            }
            row
        })
        .collect();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(&rows)?)?;
    fs::rename(temporary, path).context("Could not save server list")
}

#[derive(Clone, Debug)]
pub enum Status {
    Pending,
    Profile(Arc<crate::server_directory::Profile>),
    NotListed,
    Unavailable,
}
type Reply = Vec<Status>;
fn metadata(
    directory: &crate::server_directory::Directory,
    featured: &[Server],
    saved: &[Server],
) -> Reply {
    featured
        .iter()
        .chain(saved)
        .map(|s| {
            directory
                .profile(&s.address)
                .map_or(Status::NotListed, Status::Profile)
        })
        .collect()
}
pub struct Browser {
    pub saved: Vec<Server>,
    pub featured: Vec<Server>,
    pub statuses: Vec<Status>,
    receiver: Option<mpsc::Receiver<Reply>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    cancel: Arc<AtomicBool>,
}
impl Default for Browser {
    fn default() -> Self {
        Self {
            saved: vec![],
            featured: featured(),
            statuses: vec![],
            receiver: None,
            wake: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Browser {
    pub fn set_wake(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake = Some(Arc::new(wake));
    }

    pub fn entries(&self) -> impl Iterator<Item = &Server> {
        self.featured.iter().chain(self.saved.iter())
    }
    pub fn len(&self) -> usize {
        self.featured.len() + self.saved.len()
    }
    pub fn entry(&self, index: usize) -> Option<&Server> {
        self.entries().nth(index)
    }
    pub fn is_featured(&self, index: usize) -> bool {
        index < self.featured.len()
    }
    pub fn saved_index(&self, index: usize) -> Option<usize> {
        index
            .checked_sub(self.featured.len())
            .filter(|&i| i < self.saved.len())
    }
    pub fn refresh(&mut self, force: bool) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        let featured = self.featured.clone();
        let saved = self.saved.clone();
        self.statuses = vec![Status::Pending; self.len()];
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        let cancel = self.cancel.clone();
        let wake = self.wake.clone();
        crate::spawn_job(move || {
            let directory = crate::server_directory::fetch(
                force,
                &crate::settings::root().join("legacy-tracker-api-v1.json"),
            );
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let reply = match directory {
                Ok(directory) => metadata(&directory, &featured, &saved),
                Err(_) => vec![Status::Unavailable; featured.len() + saved.len()],
            };
            let _ = tx.send(reply);
            if let Some(wake) = wake {
                wake();
            }
        });
    }
    pub fn poll(&mut self) -> bool {
        let Some(reply) = self.receiver.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return false;
        };
        self.receiver = None;
        self.statuses = reply;
        true
    }
}
#[cfg(test)]
mod tests;
