//! The Hydra Protocol side channel: a connection of its own that the server offers with an
//! event of the Evolutions protocol ([`Offer`]).
//!
//! Three layers, each knowing nothing of the one above:
//!
//! - [`transport`]: the network. Messages travel on channels, each registered once with how
//!   it must be delivered: reliably (TCP), or in real time (UDP where it passes, TCP where it
//!   does not).
//! - [`channel`] and [`voice`]: what the messages say.
//! - [`HydraChannel`], here: the game's side. It registers the game's channels, queues what
//!   the server says ([`Event`]) for the game to take each frame, and sends what the game
//!   says.
//!
//! Connecting (DNS, TCP, the channel's HELLO) runs on its own thread, so neither the game nor
//! the packet reader waits on it; once welcomed, that thread reads the connection, and what
//! the game sends is queued for a writer thread, so the game thread never blocks on the
//! network. The channel lives as long as the game [`super::network`] connection that offered
//! it; a failure is logged and never disconnects the game. The permission nodes the server
//! sends this player are checked with [`Permissions`].

pub mod channel;
mod permissions;
pub mod transport;
pub mod voice;

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use anyhow::{Context, Result, bail, ensure};

pub use channel::{ClientStatus, Event, VoiceConfig};
pub use permissions::Permissions;
use transport::{Channels, Delivery, Link};

use crate::evolutions::Offer;

/// What this client calls itself in its CLIENT_STATUS.
pub const CLIENT_NAME: &str = "Oxide";
pub const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Channel protocol versions this client speaks. Version 1 ran over TCPModem and is gone.
pub const SUPPORTED_PROTOCOL_VERSIONS: std::ops::RangeInclusive<i32> = 2..=2;

/// Events waiting for the game; past this, the oldest go.
const EVENT_LIMIT: usize = 1024;

/// A status the server was told, kept to see when the game's differs from it.
#[derive(Debug, PartialEq, Eq)]
struct Told {
    classic_walk: bool,
    pet: u8,
    pet_young: bool,
    pet_name: String,
}

impl Told {
    fn status(&self) -> ClientStatus<'_> {
        ClientStatus {
            classic_walk: self.classic_walk,
            pet: self.pet,
            pet_young: self.pet_young,
            pet_name: &self.pet_name,
        }
    }
}

impl From<ClientStatus<'_>> for Told {
    fn from(status: ClientStatus<'_>) -> Self {
        Self {
            classic_walk: status.classic_walk,
            pet: status.pet,
            pet_young: status.pet_young,
            pet_name: status.pet_name.to_owned(),
        }
    }
}

enum Slot {
    Idle,
    Connecting,
    Open(Link),
    Failed,
}

struct Shared {
    slot: Mutex<Slot>,
    /// What the server was last told, or is to be told once the channel opens. Locked only while
    /// `slot` is, so a status set as the channel opens is sent exactly once.
    status: Mutex<Option<Told>>,
    closed: AtomicBool,
    events: Mutex<VecDeque<Event>>,
    /// The channels the server may speak on: the game's own, and any a feature adds.
    channels: Arc<Channels>,
}

/// One connection's side channel. Clones share it.
#[derive(Clone)]
pub struct HydraChannel {
    shared: Arc<Shared>,
}

impl Default for HydraChannel {
    fn default() -> Self {
        let shared = Arc::new_cyclic(|shared: &Weak<Shared>| {
            let channels = Channels::default();
            for kind in channel::DECODED {
                let shared = shared.clone();
                channels
                    .register(
                        kind,
                        Delivery::Reliable,
                        channel::MAX_FRAME - 1,
                        move |frame| match shared.upgrade() {
                            Some(shared) => shared.heard(frame),
                            None => Ok(()),
                        },
                    )
                    .expect("the game's channels are distinct");
            }
            Shared {
                slot: Mutex::new(Slot::Idle),
                status: Mutex::new(None),
                closed: AtomicBool::new(false),
                events: Mutex::new(VecDeque::new()),
                channels: Arc::new(channels),
            }
        });
        Self { shared }
    }
}

impl Shared {
    /// One of the game's messages from the server, on the connection's reader thread: queued
    /// as an [`Event`] for the game.
    fn heard(&self, frame: &channel::Frame) -> Result<()> {
        match channel::decode(frame)? {
            // Answered here, so that the time the server measures is the network's.
            Some(Event::Ping(id)) => {
                if let Slot::Open(link) = &*lock(&self.slot) {
                    link.send(channel::ping(id));
                }
            }
            Some(event) => {
                let mut events = lock(&self.events);
                if events.len() >= EVENT_LIMIT {
                    events.pop_front();
                }
                events.push_back(event);
            }
            None => {}
        }
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Longest host, in UTF-16 units, that an offer may carry.
const MAX_HOST: usize = 64;

impl HydraChannel {
    /// Validates an offer and starts connecting in the background. Only the first offer per game
    /// connection is used.
    pub fn establish(&self, offer: &Offer) -> Result<()> {
        let Offer {
            host,
            port,
            version,
            token,
        } = offer;
        ensure!(
            SUPPORTED_PROTOCOL_VERSIONS.contains(version),
            "unsupported channel protocol version {version}"
        );
        ensure!(
            !host.is_empty() && host.encode_utf16().count() <= MAX_HOST,
            "invalid channel host {host:?}"
        );
        ensure!(
            !token.is_empty() && token.len() <= channel::MAX_TOKEN,
            "invalid channel token"
        );
        let port = u16::try_from(*port)
            .ok()
            .filter(|&p| p != 0)
            .with_context(|| format!("invalid channel port {port}"))?;
        {
            let mut slot = lock(&self.shared.slot);
            if self.shared.closed.load(Ordering::Acquire) {
                bail!("the game connection is closing");
            }
            if !matches!(*slot, Slot::Idle) {
                bail!("a channel was already offered on this connection");
            }
            *slot = Slot::Connecting;
        }
        let shared = self.shared.clone();
        let host = host.to_owned();
        let token = token.to_owned();
        thread::Builder::new()
            .name("hydra-channel".into())
            .spawn(move || {
                let result = Link::connect(&host, port, &token, shared.channels.clone());
                let mut slot = lock(&shared.slot);
                match result {
                    Ok((link, incoming)) if !shared.closed.load(Ordering::Acquire) => {
                        println!("Hydra channel open to {host}:{port}");
                        // The status the game set while we were connecting; if it cannot be
                        // queued it is forgotten, so the game's next `set_status` sends it.
                        let mut status = lock(&shared.status);
                        if let Some(current) = &*status
                            && !send_status(&link, current.status())
                        {
                            *status = None;
                        }
                        drop(status);
                        *slot = Slot::Open(link.clone());
                        drop(slot);
                        // This thread is the connection's reader from here until it ends.
                        link.serve(incoming);
                    }
                    // The game connection ended while we were connecting.
                    Ok((link, _)) => {
                        drop(slot);
                        link.close();
                    }
                    Err(error) => {
                        eprintln!("Hydra channel to {host}:{port} failed: {error:#}");
                        *slot = Slot::Failed;
                    }
                }
            })
            .context("Could not start the Hydra channel thread")?;
        Ok(())
    }

    /// Opens the channel of a friend's world on a stream of the connection to their game.
    pub fn open_on(&self, stream: oxide_p2p::Stream, peer: oxide_p2p::Peer) -> Result<()> {
        self.serve(Link::to_friend(stream, peer, self.shared.channels.clone())?)
    }

    /// Opens the channel of this player's own world, which `stream`'s other end serves.
    pub fn open_to_self(&self, stream: oxide_p2p::Stream) -> Result<()> {
        self.serve(Link::to_self(stream, self.shared.channels.clone())?)
    }

    fn serve(&self, (link, incoming): (Link, transport::Incoming)) -> Result<()> {
        let mut slot = lock(&self.shared.slot);
        ensure!(
            matches!(*slot, Slot::Idle) && !self.shared.closed.load(Ordering::Acquire),
            "the channel was opened before"
        );
        *slot = Slot::Open(link.clone());
        drop(slot);
        thread::Builder::new()
            .name("hydra-channel".into())
            .spawn(move || link.serve(incoming))
            .context("Could not start the Hydra channel thread")?;
        Ok(())
    }

    /// The open connection, once connected and welcomed.
    fn link(&self) -> Option<Link> {
        match &*lock(&self.shared.slot) {
            Slot::Open(link) if link.is_open() => Some(link.clone()),
            _ => None,
        }
    }

    /// A number that tells this connection's channel from another's, for as long as it lives.
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.shared) as usize
    }

    /// The channels the server may speak on. The game's own messages are registered already;
    /// a feature with messages of its own registers a channel for each, saying how it must
    /// travel, and sends on it with [`HydraChannel::send`] or
    /// [`HydraChannel::send_realtime`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn channels(&self) -> &Arc<Channels> {
        &self.shared.channels
    }

    /// Opens voice chat ([`voice`]) on the channel, once it is open; each voice heard is
    /// handed to `heard` on a network thread.
    pub fn open_voice(
        &self,
        heard: impl FnMut(voice::Heard) + Send + 'static,
    ) -> Result<voice::VoiceLink> {
        let link = self.link().context("the Hydra channel is not open")?;
        voice::VoiceLink::open(link, self.shared.channels.clone(), heard)
    }

    /// Whether the channel is connected and the server accepted us.
    pub fn is_open(&self) -> bool {
        self.link().is_some()
    }

    /// Queues a frame from [`channel`] for the server, on a reliable channel. Never blocks;
    /// false when there is no open channel or the writer has fallen behind.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        match &*lock(&self.shared.slot) {
            Slot::Open(link) => link.send(frame),
            _ => false,
        }
    }

    /// Sends a frame of a realtime channel: at once or not at all. See
    /// [`Link::send_realtime`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn send_realtime(&self, frame: Vec<u8>) -> bool {
        self.link().is_some_and(|link| link.send_realtime(frame))
    }

    /// Tells the server what this client is and how it is set up: as soon as the channel opens,
    /// and again whenever `status` differs from what it was last told. Cheap to call every
    /// frame; never blocks.
    pub fn set_status(&self, status: ClientStatus<'_>) {
        let slot = lock(&self.shared.slot);
        let mut current = lock(&self.shared.status);
        if current.as_ref().is_some_and(|told| told.status() == status) {
            return;
        }
        *current = match &*slot {
            // Not sent: left unset so the next call tries again.
            Slot::Open(open) if !send_status(open, status) => None,
            _ => Some(status.into()),
        };
    }

    /// What the server said since the last call, oldest first.
    pub fn take_events(&self) -> Vec<Event> {
        lock(&self.shared.events).drain(..).collect()
    }

    /// Closes the channel at once, without blocking the caller. Further offers are refused.
    pub fn close(&self) {
        self.shared.closed.store(true, Ordering::Release);
        let previous = std::mem::replace(&mut *lock(&self.shared.slot), Slot::Failed);
        if let Slot::Open(link) = previous {
            link.close();
        }
    }
}

/// Queues a CLIENT_STATUS on an open channel; false when the writer is backed up or gone.
fn send_status(link: &Link, status: ClientStatus<'_>) -> bool {
    match channel::client_status(CLIENT_NAME, CLIENT_VERSION, status) {
        Ok(frame) => link.send(frame),
        Err(error) => {
            eprintln!("Hydra channel: the client status is not sent: {error:#}");
            // Trying again would fail the same way.
            true
        }
    }
}
