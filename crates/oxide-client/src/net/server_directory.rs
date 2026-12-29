//! Read-only Legacy Tracker catalogue. Never opens a connection to game servers.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::RgbaImage;
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Read;
use std::{
    fs,
    io::Cursor,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const SOURCE: &str =
    "https://servers.api.legacyminecraft.com/api/v1/getServers?type=all&icons=true";
const LIMIT: usize = 4 * 1024 * 1024;
static FETCH_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug)]
pub struct Profile {
    pub description: String,
    pub version: String,
    pub online: u64,
    pub max: u64,
    pub cached: bool,
    /// Told by the server itself, through HydraProtocol's list, and not by the Legacy Tracker.
    pub hydra: bool,
    pub players: Vec<String>,
    pub icon: Option<Arc<RgbaImage>>,
}
pub struct Directory {
    rows: Vec<Value>,
    cached: bool,
}

fn checked_rows(value: Value) -> Result<Vec<Value>> {
    let rows = value
        .as_array()
        .context("Legacy Tracker catalogue is not a list")?;
    ensure!(
        rows.len() <= 2048 && rows.iter().all(|r| r["ip"].is_string()),
        "Invalid Legacy Tracker catalogue"
    );
    Ok(rows.clone())
}
pub fn parse_api(json: &str) -> Result<Directory> {
    let response: Value = serde_json::from_str(json).context("Invalid Legacy Tracker API JSON")?;
    ensure!(
        response["error"].as_bool() == Some(false),
        "Legacy Tracker API returned an error"
    );
    let servers = response["servers"]
        .as_array()
        .context("Legacy Tracker API servers field is not a list")?;
    ensure!(
        servers.len() <= 2048,
        "Legacy Tracker API catalogue is too large"
    );
    let fetched = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut rows = Vec::with_capacity(servers.len());
    for server in servers {
        let host = server["serverIP"]
            .as_str()
            .context("Missing API serverIP")?;
        let port = server["serverPort"]
            .as_u64()
            .context("Missing API serverPort")?;
        ensure!(row_key(host, port).is_some(), "Invalid API server endpoint");
        // The hover list needs usernames, not UUIDs, worlds or coordinates.
        let mut players: Vec<_> = server["players"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|player| player["username"].as_str())
            .map(|name| {
                text(&Value::String(name.into()))
                    .chars()
                    .take(64)
                    .collect::<String>()
            })
            .filter(|name| !name.is_empty())
            .take(512)
            .collect();
        players.sort_by_key(|name| name.to_ascii_lowercase());
        players.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        rows.push(serde_json::json!({
            "ip":host,"port":port,"nip":server["numericalIP"],
            "desc":server["serverDescription"],"version":server["serverVersion"],
            "online":server["onlinePlayers"],"max":server["maxPlayers"],
            "icon":server["serverIcon"],"updated":fetched,"players":players
        }));
    }
    Ok(Directory {
        rows,
        cached: false,
    })
}
/// The web build makes no catalogue request (no HTTP client there); the list stays empty.
#[cfg(target_arch = "wasm32")]
fn get_api() -> Result<String> {
    anyhow::bail!("The server catalogue is not available in the web build")
}
#[cfg(not(target_arch = "wasm32"))]
fn get_api() -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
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
    ensure!(bytes.len() <= LIMIT, "Legacy Tracker response is too large");
    Ok(String::from_utf8(bytes)?)
}
pub fn fetch(force: bool, cache: &Path) -> Result<Directory> {
    fetch_with(force, cache, || {
        get_api().and_then(|page| parse_api(&page).map(|directory| directory.rows))
    })
}
fn fetch_with(
    force: bool,
    cache: &Path,
    request: impl FnOnce() -> Result<Vec<Value>>,
) -> Result<Directory> {
    // Serialise refreshes. A recent disk sample also avoids repeated HTTP when
    // saving entries or rapidly pressing Refresh.
    let _guard = FETCH_LOCK
        .lock()
        .map_err(|_| anyhow::anyhow!("Directory worker stopped"))?;
    let cached = fs::metadata(cache)
        .ok()
        .filter(|m| m.len() <= LIMIT as u64)
        .and_then(|_| fs::read(cache).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| checked_rows(v).ok());
    let age = fs::metadata(cache)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    let lifetime = Duration::from_secs(if force { 30 } else { 300 });
    if age.is_some_and(|age| age < lifetime)
        && let Some(rows) = &cached
        && rows.iter().all(|row| row["players"].is_array())
    {
        return Ok(Directory {
            rows: rows.clone(),
            cached: false,
        });
    }
    match request() {
        Ok(rows) => {
            // Cache failure must not hide successfully retrieved information.
            let _ = (|| -> Result<()> {
                if let Some(parent) = cache.parent() {
                    fs::create_dir_all(parent)?;
                }
                let temporary = cache.with_extension("json.tmp");
                fs::write(&temporary, serde_json::to_vec(&rows)?)?;
                fs::rename(temporary, cache)?;
                Ok(())
            })();
            Ok(Directory {
                rows,
                cached: false,
            })
        }
        Err(error) => {
            eprintln!("Legacy Tracker: {error:#}");
            cached
                .map(|rows| Directory { rows, cached: true })
                .context("Legacy Tracker unavailable and no cached catalogue exists")
        }
    }
}
/// Other hostnames of a listed server, each with the name the catalogue gives it.
const HOST_ALIASES: &[(&str, &str)] = &[("oldschoolminecraft.net", "os-mc.net")];

/// Whether two addresses are the same server's, written differently.
pub fn same_server(a: &str, b: &str) -> bool {
    endpoint_key(a).is_some_and(|key| Some(key) == endpoint_key(b))
}
fn endpoint_key(host: &str) -> Option<String> {
    let value = crate::servers::address(host).ok()?.to_ascii_lowercase();
    let (host, port) = value.rsplit_once(':')?;
    let host = host.trim_end_matches('.');
    let host = HOST_ALIASES
        .iter()
        .find(|(alias, _)| *alias == host)
        .map_or(host, |(_, listed)| listed);
    Some(format!("{}:{}", host, port.parse::<u16>().ok()?))
}
fn row_key(host: &str, port: u64) -> Option<String> {
    let host = host.trim().trim_matches(['[', ']']);
    let endpoint = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    endpoint_key(&endpoint)
}
pub(super) fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() && *c != '§')
        .take(2048)
        .collect()
}
fn icon(value: &Value) -> Option<Arc<RgbaImage>> {
    let encoded = value.as_str()?;
    if encoded.len() > 512 * 1024 {
        return None;
    }
    let bytes = STANDARD
        .decode(
            encoded
                .strip_prefix("data:image/png;base64,")
                .unwrap_or(encoded),
        )
        .ok()?;
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    Some(Arc::new(image::imageops::resize(
        &image,
        64,
        64,
        image::imageops::FilterType::Triangle,
    )))
}
impl Directory {
    fn matching_row(&self, host: &str) -> Option<&Value> {
        let key = endpoint_key(host)?;
        self.rows.iter().find(|row| {
            let port = row["port"].as_u64().unwrap_or(25565);
            ["ip", "nip"].iter().any(|field| {
                row[*field].as_str().and_then(|h| row_key(h, port)).as_ref() == Some(&key)
            })
        })
    }
    pub fn profile(&self, host: &str) -> Option<Arc<Profile>> {
        let row = self.matching_row(host)?;
        Some(Arc::new(Profile {
            description: text(&row["desc"]),
            version: text(&row["version"]),
            online: row["online"].as_u64().unwrap_or(0),
            max: row["max"].as_u64().unwrap_or(0),
            cached: self.cached,
            hydra: false,
            players: row["players"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            icon: icon(&row["icon"]),
        }))
    }
}

#[cfg(test)]
mod tests;
