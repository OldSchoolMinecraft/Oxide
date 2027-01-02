//! The Evolutions protocol, the framework for Beta 1.7.3 clients and servers that Evolutions Core
//! defines (<https://github.com/retromcorg/Evolutions-Core>): how this client introduces itself
//! to a server that speaks it, and what such a server then says.
//!
//! Our login's dimension byte is `protocol::EVOLUTIONS_LOGIN_DIMENSION`. A server that knows it
//! answers with a HANDSHAKE_INITIATION in packet 221, which carries one JSON event either way:
//! `{"protocol": 1, "type": ..., "data": {...}}`. This client answers with what it is and which
//! features and privileges it has ([`response`]), and is sent only events of those features.
//! Packet 222 is the server's ping, sent straight back.
//!
//! A server that says nothing of this is a plain one, and nothing changes. An event this client
//! does not know, or cannot read, is passed over: none is worth the game connection.
//!
//! A handshake can come again on one connection, when a proxy has moved the player to another
//! server. Each is answered, and each starts from nothing ([`State`]).

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};
use web_time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
pub mod voip;

use crate::hydra_flags::{FLAG_OXIDE, ListedPlayer};

/// What this client calls itself in its handshake, and how a player list names it.
pub const CLIENT_TYPE: &str = "OXIDE";
const PLAYER_LIST: &str = "core:player_list";
/// The features this client has. One is named here only when every event of it is handled.
#[cfg(not(target_arch = "wasm32"))]
const FEATURES: [&str; 4] = [PLAYER_LIST, "core:ping", "core:voip", "oxide:channel"];
/// A browser can open neither a Hydra server's channel nor a voice relay's.
#[cfg(target_arch = "wasm32")]
const FEATURES: [&str; 2] = [PLAYER_LIST, "core:ping"];
/// The privileges this client keeps to: it does none of these unless the server grants it.
#[cfg(not(target_arch = "wasm32"))]
const PRIVILEGES: [&str; 4] = [FLY, SEE_LIST, VOICE, TALK];
#[cfg(target_arch = "wasm32")]
const PRIVILEGES: [&str; 2] = [FLY, SEE_LIST];
/// Flying, by the client's own key or a mod.
pub const FLY: &str = "FLY";
/// Seeing the server's player list.
const SEE_LIST: &str = "PLAYER_LIST";
/// Using the server's voice relay, and being heard on it.
#[cfg(not(target_arch = "wasm32"))]
const VOICE: &str = "VOIP_CONNECT";
#[cfg(not(target_arch = "wasm32"))]
const TALK: &str = "VOIP_TALK";
/// Grants every privilege of the standard.
const DEVELOPER: &str = "DEVELOPER";
/// The most privileges read from one event, as in the Java library.
const MAX_PRIVILEGES: usize = 512;
/// The most members read of a voice party.
const MAX_PARTY: usize = 256;
/// The most players listed, and the longest name shown for one, in characters.
const MAX_PLAYERS: usize = 1000;
const MAX_SHOWN_NAME: usize = 256;
/// How often the list is asked for again while it is on the screen.
const LIST_REFRESH: Duration = Duration::from_secs(3);

/// A player's UUID on the server.
pub type Uuid = [u8; 16];

/// What a server says in a packet 221.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// HANDSHAKE_INITIATION: a session starts. `features` are the server's; an older server
    /// sends none, and is taken to have them all.
    Handshake {
        server: String,
        features: Option<Vec<String>>,
    },
    /// CLIENT_PRIVILEGES: these are now so; the others stay as they were.
    Privileges(BTreeMap<String, bool>),
    PlayerList(Vec<Player>),
    /// oxide:CHANNEL_OFFER, from the HydraProtocol plugin.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    ChannelOffer(Offer),
    /// VOIP_OFFER of a version this client speaks: the server's voice relay.
    #[cfg(not(target_arch = "wasm32"))]
    VoiceOffer(voip::Offer),
    /// VOIP_PARTY_UPDATE: who is in this player's voice party, with their names.
    VoiceParty(Vec<(Uuid, String)>),
    /// DISCONNECT: the protocol's session is over. The game goes on.
    Disconnect(String),
    /// Another event, or one that cannot be read.
    Unknown,
}

/// A Hydra server's side channel (`crate::hydra`), open at host:port. `token` is presented there
/// and tells the server which player the channel belongs to. As it came: the channel checks it.
#[derive(Clone, PartialEq)]
pub struct Offer {
    pub host: String,
    pub port: i64,
    pub version: i32,
    pub token: String,
}

/// Without the token, which is a secret.
impl std::fmt::Debug for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Offer({}:{} v{})", self.host, self.port, self.version)
    }
}

/// One player in a PLAYER_LIST.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub listed: ListedPlayer,
    uuid: Option<Uuid>,
    vanished: bool,
    staff: bool,
}

/// Reads an event's JSON. Every field may be missing.
pub fn decode(json: &str) -> Event {
    let Ok(event) = serde_json::from_str::<Value>(json) else {
        return Event::Unknown;
    };
    if event["protocol"].as_i64() != Some(1) {
        return Event::Unknown;
    }
    let data = &event["data"];
    match event["type"].as_str() {
        Some("HANDSHAKE_INITIATION") => Event::Handshake {
            server: text(&data["serverName"]).to_owned(),
            features: data["features"].as_array().map(|features| {
                let features = features.iter().filter_map(Value::as_str);
                features.map(str::to_owned).collect()
            }),
        },
        Some("CLIENT_PRIVILEGES") => Event::Privileges(
            data["privileges"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(id, granted)| Some((id.clone(), granted.as_bool()?)))
                .take(MAX_PRIVILEGES)
                .collect(),
        ),
        Some("PLAYER_LIST") => match data["players"].as_array() {
            Some(players) => Event::PlayerList(
                players
                    .iter()
                    .filter_map(player)
                    .take(MAX_PLAYERS)
                    .collect(),
            ),
            None => Event::Unknown,
        },
        #[cfg(not(target_arch = "wasm32"))]
        Some("VOIP_OFFER") => match voip::Offer::read(data) {
            Some(offer) => Event::VoiceOffer(offer),
            // Another version's: a session already open goes on.
            None => Event::Unknown,
        },
        Some("VOIP_PARTY_UPDATE") => Event::VoiceParty(
            (data["members"].as_array().into_iter().flatten())
                .filter_map(|member| {
                    let name = text(&member["username"]).chars().take(MAX_SHOWN_NAME);
                    Some((uuid(&member["uuid"])?, name.collect()))
                })
                .take(MAX_PARTY)
                .collect(),
        ),
        Some("oxide:CHANNEL_OFFER") => Event::ChannelOffer(Offer {
            host: text(&data["host"]).to_owned(),
            port: data["port"].as_i64().unwrap_or_default(),
            version: data["version"]
                .as_i64()
                .and_then(|version| i32::try_from(version).ok())
                .unwrap_or_default(),
            token: text(&data["token"]).to_owned(),
        }),
        Some("DISCONNECT") => Event::Disconnect(text(&data["reason"]).to_owned()),
        _ => Event::Unknown,
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// A UUID as text, with or without its dashes.
fn uuid(value: &Value) -> Option<Uuid> {
    let digits: String = text(value).chars().filter(|&c| c != '-').collect();
    if digits.len() != 32 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(u128::from_str_radix(&digits, 16).ok()?.to_be_bytes())
}

fn player(entry: &Value) -> Option<Player> {
    let name = entry["username"].as_str().filter(|name| !name.is_empty())?;
    let oxide = entry["clientType"].as_str() == Some(CLIENT_TYPE);
    Some(Player {
        listed: ListedPlayer {
            name: name.to_owned(),
            display_name: shown_name(
                name,
                text(&entry["displayName"]),
                text(&entry["prefix"]),
                text(&entry["suffix"]),
            ),
            flags: if oxide { FLAG_OXIDE } else { 0 },
            ping: entry["ping"]
                .as_i64()
                .filter(|&ping| ping >= 0)
                .map(|ping| ping.min(i64::from(u16::MAX)) as u16),
        },
        uuid: uuid(&entry["uuid"]),
        vanished: entry["isVanished"].as_bool() == Some(true),
        staff: entry["isStaff"].as_bool() == Some(true),
    })
}

/// The name the list shows: the rank's prefix, the name chat shows and the suffix, as the
/// HydraProtocol plugin's `ListNames` lays them out. A prefix or suffix the name already has is
/// not given twice. Empty where that is only the player's name.
fn shown_name(name: &str, display_name: &str, prefix: &str, suffix: &str) -> String {
    let plain = crate::chat_links::plain;
    let shown = match display_name {
        "" => name.to_owned(),
        _ => colors(display_name),
    };
    let (mut prefix, mut suffix) = (colors(prefix), colors(suffix));
    // One that is only a colour is kept: it is there for the name.
    let has = |text: &str| !plain(text).trim().is_empty();
    if has(&prefix) && plain(&shown).starts_with(plain(&prefix).trim()) {
        prefix.clear();
    }
    if has(&suffix) && plain(&shown).ends_with(plain(&suffix).trim()) {
        suffix.clear();
    }
    let listed = format!("{prefix}{shown}{suffix}");
    if listed == name {
        return String::new();
    }
    listed.chars().take(MAX_SHOWN_NAME).collect()
}

/// `text` with each `&` before a colour or format code turned into the game's `§`.
fn colors(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let code = c == '&'
            && chars
                .peek()
                .is_some_and(|next| "0123456789abcdefklmnor".contains(next.to_ascii_lowercase()));
        out.push(if code { '\u{a7}' } else { c });
    }
    out
}

fn encode(kind: &str, data: Value) -> String {
    json!({ "protocol": 1, "type": kind, "data": data }).to_string()
}

/// HANDSHAKE_RESPONSE: this client and what it has.
pub fn response() -> String {
    encode(
        "HANDSHAKE_RESPONSE",
        json!({
            "accepted": true,
            "clientType": CLIENT_TYPE,
            "clientVersion": env!("CARGO_PKG_VERSION"),
            "features": FEATURES,
            "privileges": PRIVILEGES,
        }),
    )
}

/// A PLAYER_LIST from a client asks for the list.
fn list_request() -> String {
    encode("PLAYER_LIST", json!({ "players": [] }))
}

/// What a server that speaks the protocol has said, on one connection.
#[derive(Default)]
pub struct State {
    session: Option<Active>,
    /// The tab list was drawn since [`State::request`] last looked. Set from a shared borrow, as
    /// the frame has the session borrowed while it builds the HUD.
    list_shown: AtomicBool,
}

#[derive(Default)]
struct Active {
    features: Option<Vec<String>>,
    privileges: BTreeMap<String, bool>,
    list: Option<Vec<Player>>,
    list_asked: Option<Instant>,
    #[cfg(not(target_arch = "wasm32"))]
    voice: Option<voip::Offer>,
    party: Vec<(Uuid, String)>,
}

impl State {
    pub fn apply(&mut self, event: Event) {
        match (event, &mut self.session) {
            (Event::Handshake { server, features }, session) => {
                println!("Evolutions protocol session with {server:?}");
                *session = Some(Active {
                    features,
                    ..Active::default()
                });
            }
            (Event::Disconnect(reason), session) => {
                println!("Evolutions protocol session ended: {reason:?}");
                *session = None;
            }
            (Event::Privileges(privileges), Some(session)) => {
                session.privileges.extend(privileges);
            }
            (Event::PlayerList(players), Some(session)) => session.list = Some(players),
            #[cfg(not(target_arch = "wasm32"))]
            (Event::VoiceOffer(offer), Some(session)) => session.voice = Some(offer),
            (Event::VoiceParty(members), Some(session)) => session.party = members,
            // Nothing counts outside a session.
            _ => {}
        }
    }

    /// Whether the server grants `privilege`, one of this client's. None is granted until the
    /// server says so, nor after its session ends.
    pub fn granted(&self, privilege: &str) -> bool {
        self.session.as_ref().is_some_and(|session| {
            let is = |id: &str| session.privileges.get(id) == Some(&true);
            is(privilege) || is(DEVELOPER)
        })
    }

    /// Whether a session is open, so that what is not granted is refused and not just unsaid.
    pub fn active(&self) -> bool {
        self.session.is_some()
    }

    /// The server's player list, if it sent one this player may see. A vanished player is left
    /// out of it unless this player (`own_name`) is staff there, or is that player.
    pub fn list(&self, own_name: &str) -> Option<Vec<ListedPlayer>> {
        if !self.granted(SEE_LIST) {
            return None;
        }
        let players = self.session.as_ref()?.list.as_ref()?;
        let own = |player: &Player| player.listed.name.eq_ignore_ascii_case(own_name);
        let staff = players.iter().any(|player| own(player) && player.staff);
        let seen = players
            .iter()
            .filter(|player| staff || !player.vanished || own(player));
        Some(seen.map(|player| player.listed.clone()).collect())
    }

    /// The server's voice relay, where this player may use it, and whether they may talk there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn voice(&self) -> Option<(&voip::Offer, bool)> {
        let offer = self.session.as_ref()?.voice.as_ref()?;
        self.granted(VOICE).then(|| (offer, self.granted(TALK)))
    }

    /// Who speaks as `speaker` on the voice relay, and whether they are in this player's party.
    /// One not listed yet has no name, and the list is asked for again.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn speaker(&self, speaker: &Uuid) -> (Option<&str>, bool) {
        let Some(session) = &self.session else {
            return (None, false);
        };
        let member = session.party.iter().find(|(uuid, _)| uuid == speaker);
        let listed = (session.list.iter().flatten())
            .find(|player| player.uuid.as_ref() == Some(speaker) && !player.vanished)
            .map(|player| player.listed.name.as_str());
        let name = listed.or(member
            .map(|(_, name)| name.as_str())
            .filter(|n| !n.is_empty()));
        if name.is_none() {
            self.show_list();
        }
        (name, member.is_some())
    }

    /// The tab list is being shown.
    pub fn show_list(&self) {
        self.list_shown.store(true, Ordering::Relaxed);
    }

    /// The event to ask for the player list with, when it is time to: once as soon as this
    /// player may see it, and every [`LIST_REFRESH`] while it is shown.
    pub fn request(&mut self, now: Instant) -> Option<String> {
        let shown = self.list_shown.swap(false, Ordering::Relaxed);
        if !self.granted(SEE_LIST) {
            return None;
        }
        let session = self.session.as_mut()?;
        let offered = (session.features.as_ref())
            .is_none_or(|features| features.iter().any(|feature| feature == PLAYER_LIST));
        let due = session
            .list_asked
            .is_none_or(|asked| shown && now.duration_since(asked) >= LIST_REFRESH);
        (offered && due).then(|| {
            session.list_asked = Some(now);
            list_request()
        })
    }
}

#[cfg(test)]
mod tests;
