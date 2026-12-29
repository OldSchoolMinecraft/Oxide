//! The servers running the HydraProtocol plugin whose owners chose to be listed. The list holds
//! the ones that are online now, so it is never kept on disk.
use crate::server_directory::Profile;
use crate::servers::Server;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const SOURCE: &str = "https://micro.os-mc.net/servers/list";
const MAX_SERVERS: usize = 1000;

#[derive(Clone, Debug)]
pub struct Listed {
    pub server: Server,
    pub profile: Profile,
}

/// A row that makes no sense is left out rather than taking the others with it.
pub fn parse(json: &str) -> Result<Vec<Listed>> {
    let response: Value = serde_json::from_str(json).context("Invalid server list JSON")?;
    ensure!(
        response["success"].as_bool() == Some(true),
        "The server list returned an error"
    );
    let rows = response["servers"]
        .as_array()
        .context("The server list's servers field is not a list")?;
    Ok(rows.iter().take(MAX_SERVERS).filter_map(listed).collect())
}

fn listed(row: &Value) -> Option<Listed> {
    let text = crate::server_directory::text;
    let address = row["address"].as_str()?;
    if address.len() > 262 || crate::servers::address(address).ok()? != address {
        return None;
    }
    // The port Beta joins by itself is left out, as in the other rows.
    let shown = address.strip_suffix(":25565").unwrap_or(address);
    let name: String = text(&row["name"]).trim().chars().take(64).collect();
    Some(Listed {
        server: Server::new(if name.is_empty() { shown } else { &name }, shown),
        profile: Profile {
            description: text(&row["description"]),
            version: text(&row["version"]),
            online: row["online"].as_u64().unwrap_or(0),
            max: row["max"].as_u64().unwrap_or(0),
            cached: false,
            hydra: true,
            players: vec![],
            icon: None,
        },
    })
}

/// The web build makes no request (no HTTP client there); nothing is listed.
#[cfg(target_arch = "wasm32")]
pub fn fetch() -> Result<Vec<Listed>> {
    anyhow::bail!("The server list is not available in the web build")
}
/// The list as it is now, or as it was at most half a minute ago: Refresh pressed again and
/// again asks once.
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch() -> Result<Vec<Listed>> {
    use std::{
        io::Read,
        sync::Mutex,
        time::{Duration, Instant},
    };
    const LIMIT: usize = 1024 * 1024;
    static LAST: Mutex<Option<(Instant, Vec<Listed>)>> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .map_err(|_| anyhow::anyhow!("Server list worker stopped"))?;
    if let Some((at, servers)) = &*last
        && at.elapsed() < Duration::from_secs(30)
    {
        return Ok(servers.clone());
    }
    // The Legacy Tracker is asked after this, so a list that does not answer is not waited for long.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let mut response = agent
        .get(SOURCE)
        .header("User-Agent", "OxideClient/0.1")
        .header("Accept", "application/json")
        .call()?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT, "The server list is too large");
    let servers = parse(&String::from_utf8(bytes)?)?;
    *last = Some((Instant::now(), servers.clone()));
    Ok(servers)
}
