//! Voice over an Evolutions server's relay, version 1: Beta Evolutions' own protocol, which its
//! players and RetroMC's relay speak today.
//!
//! The server's VOIP_OFFER names the relay and a code. The rest is UDP between this client and the
//! relay, one Opus packet (mono, 20 ms) to a datagram, everything big-endian:
//!
//! ```text
//! to the relay:   u8 type (0 heartbeat, 1 voice), own UUID, u16 length and the code in UTF-8,
//!                 f64 x, y, z of this player's eyes, the Opus packet (voice only)
//! from the relay: u8 1, the speaker's UUID, f64 x, y, z of the speaker, the Opus packet
//! ```
//!
//! Nothing is acknowledged, numbered or marked as the last of a burst. The relay learns this
//! client's address from its first packet and forgets it after 30 silent seconds, so a heartbeat
//! goes out at once and every [`HEARTBEAT`]. The code is a secret: it is never printed.
//!
//! Version 3, the protocol meant for every client (Core's `docs/voip.md`), is to have a module of
//! its own beside this one.

use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use anyhow::{Context, Result};
use glam::DVec3;
use serde_json::Value;
use web_time::{Duration, Instant};

use super::Uuid;

/// The `compatabilityVersion` of an offer this module can use.
const VERSION: i64 = 1;
/// How far a voice carries, in blocks. The relay and Beta Evolutions have it fixed.
pub const RANGE: u16 = 128;
/// How often the relay is told that this client is there, and where. Also while talking.
const HEARTBEAT: Duration = Duration::from_secs(3);
/// How long the thread waits for a voice before it looks whether it is to stop.
const PATIENCE: Duration = Duration::from_millis(250);
const TYPE_HEARTBEAT: u8 = 0;
const TYPE_VOICE: u8 = 1;
/// What comes before the Opus packet in a datagram from the relay.
const HEARD_HEADER: usize = 1 + 16 + 3 * 8;
/// The largest datagram from the relay, as in Beta Evolutions.
const MAX_DATAGRAM: usize = 4096;
/// Longest host name and code of an offer, in bytes.
const MAX_TEXT: usize = 255;

/// A VOIP_OFFER of version 1.
#[derive(Clone, PartialEq, Eq)]
pub struct Offer {
    /// This player's UUID on the server, which is what the relay is to be told.
    sender: Uuid,
    code: String,
    host: String,
    port: u16,
}

/// Without the code, which is a secret.
impl std::fmt::Debug for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Offer({}:{})", self.host, self.port)
    }
}

impl Offer {
    /// `None` for another version's offer, and for one that cannot be used.
    pub fn read(data: &Value) -> Option<Self> {
        if data["compatabilityVersion"].as_i64() != Some(VERSION) {
            return None;
        }
        let text = |key: &str| {
            data[key]
                .as_str()
                .filter(|text| !text.is_empty() && text.len() <= MAX_TEXT)
                .map(str::to_owned)
        };
        let host = text("voipIP")?;
        if host.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return None;
        }
        Some(Self {
            sender: super::uuid(&data["sender"])?,
            code: text("code")?,
            host,
            port: u16::try_from(data["voipPort"].as_i64()?)
                .ok()
                .filter(|&port| port != 0)?,
        })
    }

    /// A datagram to the relay: a heartbeat, or a voice with its `opus`.
    fn packet(&self, kind: u8, at: DVec3, opus: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(43 + self.code.len() + opus.len());
        bytes.push(kind);
        bytes.extend(self.sender);
        bytes.extend((self.code.len() as u16).to_be_bytes());
        bytes.extend(self.code.as_bytes());
        for coordinate in at.to_array() {
            bytes.extend(coordinate.to_be_bytes());
        }
        bytes.extend(opus);
        bytes
    }
}

/// Another player's voice, as the relay passed it on.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub speaker: Uuid,
    /// Where the speaker is.
    pub at: DVec3,
    pub opus: Vec<u8>,
}

/// Reads a datagram from the relay; `None` for one that is no voice.
fn read(datagram: &[u8]) -> Option<Heard> {
    if datagram.len() <= HEARD_HEADER || datagram[0] != TYPE_VOICE {
        return None;
    }
    let coordinate = |index: usize| {
        let from = 17 + index * 8;
        Some(f64::from_be_bytes(
            datagram[from..from + 8].try_into().ok()?,
        ))
    };
    let at = DVec3::new(coordinate(0)?, coordinate(1)?, coordinate(2)?);
    at.is_finite().then(|| Heard {
        speaker: datagram[1..17].try_into().expect("16 bytes"),
        at,
        opus: datagram[HEARD_HEADER..].to_vec(),
    })
}

/// How loud a voice is `distance` blocks away: fading evenly to nothing, as in Beta Evolutions.
/// A member of this player's voice party is as loud everywhere.
pub fn gain(distance: f64, party: bool) -> f32 {
    if party {
        return 1.;
    }
    (1. - distance / f64::from(RANGE)).clamp(0., 1.) as f32
}

/// A session with the relay. Dropping it ends it.
pub struct Relay {
    offer: Offer,
    shared: Arc<Shared>,
}

struct Shared {
    /// Set once the relay's address is known.
    socket: OnceLock<UdpSocket>,
    /// Where this player's eyes are.
    at: Mutex<DVec3>,
    stop: AtomicBool,
    failed: AtomicBool,
}

impl Relay {
    /// Starts a session on a thread of its own, which hands each voice to `heard`.
    pub fn open(
        offer: Offer,
        at: DVec3,
        mut heard: impl FnMut(Heard) + Send + 'static,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            socket: OnceLock::new(),
            at: Mutex::new(at),
            stop: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        });
        let (thread_offer, thread_shared) = (offer.clone(), shared.clone());
        thread::Builder::new()
            .name("voice-relay".into())
            .spawn(move || {
                if let Err(error) = serve(&thread_offer, &thread_shared, &mut heard) {
                    eprintln!("Voice relay {thread_offer:?}: {error:#}");
                    thread_shared.failed.store(true, Ordering::Relaxed);
                }
            })
            .context("Could not start the voice relay's thread")?;
        Ok(Self { offer, shared })
    }

    /// Where this player is now, for the packets from here on.
    pub fn set_position(&self, at: DVec3) {
        if at.is_finite() {
            *lock(&self.shared.at) = at;
        }
    }

    /// Sends one Opus packet at once or not at all.
    pub fn send(&self, opus: &[u8]) {
        if let Some(socket) = self.shared.socket.get() {
            let at = *lock(&self.shared.at);
            // Lost, as any datagram may be.
            let _ = socket.send(&self.offer.packet(TYPE_VOICE, at, opus));
        }
    }

    /// Whether the session goes on. The relay never says whether it took this client.
    pub fn is_open(&self) -> bool {
        !self.shared.failed.load(Ordering::Relaxed)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Connects the socket to the relay, so that nobody else's datagrams are read from it.
fn connect(host: &str, port: u16) -> Result<UdpSocket> {
    let address = (host, port)
        .to_socket_addrs()
        .context("its address was not found")?
        .next()
        .context("it has no address")?;
    let own: SocketAddr = if address.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = UdpSocket::bind(own)?;
    socket.connect(address)?;
    Ok(socket)
}

fn serve(offer: &Offer, shared: &Shared, heard: &mut impl FnMut(Heard)) -> Result<()> {
    let socket = connect(&offer.host, offer.port)?;
    socket.set_read_timeout(Some(PATIENCE))?;
    let reader = socket.try_clone()?;
    let _ = shared.socket.set(socket);
    let mut datagram = [0; MAX_DATAGRAM];
    let mut beat: Option<Instant> = None;
    while !shared.stop.load(Ordering::Relaxed) {
        if beat.is_none_or(|last| last.elapsed() >= HEARTBEAT) {
            beat = Some(Instant::now());
            let at = *lock(&shared.at);
            let _ = reader.send(&offer.packet(TYPE_HEARTBEAT, at, &[]));
        }
        match reader.recv(&mut datagram) {
            Ok(length) => {
                // A second session of this player's must not echo.
                if let Some(voice) = read(&datagram[..length])
                    && voice.speaker != offer.sender
                {
                    heard(voice);
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            // Such as a relay that is not up yet, which the system tells of at once.
            Err(_) => thread::sleep(PATIENCE),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
