//! Playing in each other's worlds without a server: one player opens their singleplayer world
//! and others join it with an invite, over an encrypted connection from game to game
//! (`oxide_p2p`), direct where the networks allow it and through a relay where they do not.
//!
//! Before anything of the world is sent, the two games talk on a control stream ([`Message`]):
//! who is joining, whether the versions suit, and which mods the world needs. The guest
//! fetches those it lacks ([`packs`]) and starts them, and only then logs in, on a stream that
//! carries the same Beta protocol a dedicated server speaks. The host answers it from its own
//! world ([`server`]). The Hydra channel has a third stream ([`hub`]).
//!
//! What another player's game sends is never trusted: every length is checked before it is
//! read, and nothing of it reaches a file name, a script or the world unchecked.

pub mod door;
pub mod hub;
pub mod join;
pub mod packs;
pub mod server;

use std::io::{Read, Write};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

/// The version of what the two games say to each other. Different ones do not play together.
pub const PROTOCOL: u32 = 1;

/// What each stream of a connection carries, said as it is opened.
pub const CONTROL: u8 = 1;
pub const GAME: u8 = 2;
pub const HYDRA: u8 = 3;
pub const PACK: u8 = 4;

/// Where two games on different networks are told of each other, so that their routers let them
/// through: an `oxide-relay --introduce-only`, which sees both addresses and nothing of the game.
/// Neither asks it for anything with Relay Only, or where the host uses a relay.
pub const MEETING: &str = "micro.os-mc.net:25571";

/// What stands where a server's address would: in the window's title, for Discord and for
/// mods. The address of a friend's game, or the invite to it, is nobody else's business.
pub const LABEL: &str = "a friend's world";

/// Whether a connection that is `closed` was lost on the way, rather than ended by one of
/// the players.
pub fn lost(closed: Option<&str>) -> bool {
    closed.is_none_or(|reason| reason == "The connection was lost")
}

const MAX_MESSAGE: usize = 256 * 1024;
const MAX_TEXT: usize = 256;

/// A mod a world needs, as its host lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: (u32, u32),
    pub size: u64,
    pub hash: packs::Hash,
}

/// What the two games say on the control stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// The guest's first word.
    Hello {
        protocol: u32,
        version: String,
        api: (u32, u32),
        name: String,
    },
    /// The host's answer to a guest who may come in.
    Welcome { world: String, mods: Vec<Offer> },
    /// The host's answer to one who may not, or no longer.
    Refused(String),
    /// The guest runs the world's mods and is about to log in.
    Ready,
}

/// Text from another player's game made fit to show: short, on one line, without the marks
/// that would colour what follows it.
pub fn plain(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && *c != '§')
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Whether `name` is one a Beta player can have.
pub fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn text(value: &Value, key: &str) -> Result<String> {
    let text = value[key]
        .as_str()
        .with_context(|| format!("{key} is missing"))?;
    ensure!(text.len() <= MAX_TEXT, "{key} is too long");
    Ok(text.to_owned())
}

fn api(value: &Value) -> Result<(u32, u32)> {
    let part = |index: usize| {
        value["api"][index]
            .as_u64()
            .and_then(|part| u32::try_from(part).ok())
            .context("api is missing")
    };
    Ok((part(0)?, part(1)?))
}

impl Message {
    fn to_json(&self) -> Value {
        match self {
            Self::Hello {
                protocol,
                version,
                api,
                name,
            } => json!({
                "type": "hello", "protocol": protocol, "version": version,
                "api": [api.0, api.1], "name": name,
            }),
            Self::Welcome { world, mods } => {
                let mods: Vec<Value> = mods
                    .iter()
                    .map(|offer| {
                        json!({
                            "id": offer.id, "name": offer.name, "version": offer.version,
                            "api": [offer.api.0, offer.api.1], "size": offer.size,
                            "sha256": offer.hash.to_string(),
                        })
                    })
                    .collect();
                json!({ "type": "welcome", "world": world, "mods": mods })
            }
            Self::Refused(reason) => json!({ "type": "refused", "reason": reason }),
            Self::Ready => json!({ "type": "ready" }),
        }
    }

    fn from_json(value: &Value) -> Result<Self> {
        Ok(match value["type"].as_str() {
            Some("hello") => Self::Hello {
                // A later version's hello may hold other things: its number is read first,
                // so that the answer can say what is wrong.
                protocol: value["protocol"]
                    .as_u64()
                    .and_then(|p| u32::try_from(p).ok())
                    .context("protocol is missing")?,
                version: text(value, "version").unwrap_or_default(),
                api: api(value).unwrap_or_default(),
                name: text(value, "name").unwrap_or_default(),
            },
            Some("welcome") => {
                let mods = value["mods"].as_array().context("mods is missing")?;
                ensure!(
                    mods.len() <= crate::mod_host::MAX_SESSION_PACKS,
                    "the world has too many mods"
                );
                let mods: Vec<Offer> = mods.iter().map(offer).collect::<Result<_>>()?;
                for (index, offer) in mods.iter().enumerate() {
                    ensure!(
                        !mods[..index].iter().any(|other| other.id == offer.id),
                        "the world lists a mod twice"
                    );
                }
                Self::Welcome {
                    world: plain(&text(value, "world")?, 64),
                    mods,
                }
            }
            Some("refused") => Self::Refused(plain(&text(value, "reason")?, 200)),
            Some("ready") => Self::Ready,
            _ => bail!("a message this version does not know"),
        })
    }

    pub fn write(&self, to: &mut impl Write) -> Result<()> {
        let bytes = serde_json::to_vec(&self.to_json())?;
        ensure!(bytes.len() <= MAX_MESSAGE, "the message is too long");
        let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
        frame.extend(bytes);
        to.write_all(&frame)?;
        to.flush()?;
        Ok(())
    }

    pub fn read(from: &mut impl Read) -> Result<Self> {
        let mut length = [0; 4];
        from.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length) as usize;
        ensure!(length <= MAX_MESSAGE, "the message is too long");
        let mut bytes = Vec::new();
        from.take(length as u64).read_to_end(&mut bytes)?;
        ensure!(bytes.len() == length, "the message was cut short");
        Self::from_json(&serde_json::from_slice(&bytes).context("the message is not JSON")?)
    }
}

fn offer(value: &Value) -> Result<Offer> {
    let id = text(value, "id")?;
    ensure!(crate::mod_pack::valid_id(&id), "a mod's id is not one");
    let size = value["size"].as_u64().context("size is missing")?;
    ensure!(
        (1..=packs::MAX_PACK).contains(&size),
        "the mod {id} is larger than a mod may be"
    );
    let name = plain(&text(value, "name")?, 48);
    Ok(Offer {
        name: if name.is_empty() { id.clone() } else { name },
        version: plain(&text(value, "version")?, 24),
        api: api(value)?,
        size,
        hash: text(value, "sha256")?.parse()?,
        id,
    })
}

#[cfg(test)]
mod tests;
