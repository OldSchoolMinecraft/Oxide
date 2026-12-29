//! Saved servers, the servers HydraProtocol's list has online, and asynchronous metadata.
use crate::{fs, hydra_list::Listed};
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
struct Reply {
    listed: Vec<Server>,
    statuses: Vec<Status>,
}
/// What is known of each server, with the listed ones that are not featured or saved after
/// those. `directory` is `None` when the Legacy Tracker cannot be reached.
fn metadata(
    directory: Option<&crate::server_directory::Directory>,
    online: &[Listed],
    featured: &[Server],
    saved: &[Server],
) -> Reply {
    use crate::server_directory::same_server;
    let mut statuses: Vec<_> = featured
        .iter()
        .chain(saved)
        .map(|s| {
            let tracked = directory.and_then(|d| d.profile(&s.address));
            // The tracker's last answer from before says less than a server that is online now.
            if let Some(profile) = tracked.as_ref().filter(|p| !p.cached) {
                return Status::Profile(profile.clone());
            }
            match online
                .iter()
                .find(|l| same_server(&l.server.address, &s.address))
            {
                Some(listed) => Status::Profile(with_tracked(listed, tracked.as_deref())),
                None => match (tracked, directory) {
                    (Some(profile), _) => Status::Profile(profile),
                    (None, Some(_)) => Status::NotListed,
                    (None, None) => Status::Unavailable,
                },
            }
        })
        .collect();
    let mut listed: Vec<Server> = vec![];
    for row in online {
        let address = &row.server.address;
        if featured
            .iter()
            .chain(saved)
            .chain(&listed)
            .any(|s| same_server(&s.address, address))
        {
            continue;
        }
        let tracked = directory.and_then(|d| d.profile(address));
        statuses.push(Status::Profile(with_tracked(row, tracked.as_deref())));
        listed.push(row.server.clone());
    }
    Reply { listed, statuses }
}
/// A listed server's own profile, with the icon and players only the Legacy Tracker has.
fn with_tracked(
    listed: &Listed,
    tracked: Option<&crate::server_directory::Profile>,
) -> Arc<crate::server_directory::Profile> {
    let mut profile = listed.profile.clone();
    if let Some(tracked) = tracked {
        profile.icon = tracked.icon.clone();
        if !tracked.cached {
            profile.players = tracked.players.clone();
        }
    }
    Arc::new(profile)
}
pub struct Browser {
    pub saved: Vec<Server>,
    pub featured: Vec<Server>,
    /// Servers running HydraProtocol that are online now, and neither featured nor saved.
    pub listed: Vec<Server>,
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
            listed: vec![],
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
        self.featured.iter().chain(&self.saved).chain(&self.listed)
    }
    pub fn len(&self) -> usize {
        self.featured.len() + self.saved.len() + self.listed.len()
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
    /// Whether an entry is one of `listed`, which come and go as their servers do.
    pub fn is_listed(&self, index: usize) -> bool {
        (self.featured.len() + self.saved.len()..self.len()).contains(&index)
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
            let online = crate::hydra_list::fetch().unwrap_or_else(|error| {
                eprintln!("Server list: {error:#}");
                vec![]
            });
            let directory = crate::server_directory::fetch(
                force,
                &crate::settings::root().join("legacy-tracker-api-v1.json"),
            );
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let reply = metadata(directory.as_ref().ok(), &online, &featured, &saved);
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
        self.listed = reply.listed;
        self.statuses = reply.statuses;
        true
    }
}
#[cfg(test)]
impl Browser {
    /// Has the next poll find these servers listed, as a refresh does.
    pub fn found_for_test(&mut self, listed: &[Server]) {
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        let statuses =
            vec![Status::NotListed; self.featured.len() + self.saved.len() + listed.len()];
        let listed = listed.to_vec();
        tx.send(Reply { listed, statuses }).unwrap();
    }
}
#[cfg(test)]
mod tests;
