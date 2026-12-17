//! The Hydra Protocol side channel: a TCPModem connection the server offers with
//! Packet252EstablishChannel after it sees `protocol::HYDRA_LOGIN_DIMENSION` in our login.
//!
//! Connecting (DNS, TCP, TCPModem handshake, the channel's HELLO) runs on its own thread so
//! neither the game nor the packet reader waits on it. Once open, a reader thread queues what the
//! server says ([`Event`]) for the game to take each frame, and a writer thread sends what the game
//! queues, so the game thread never blocks on the network. The channel lives as long as the game
//! [`super::network`] connection that offered it; a failure is logged and never disconnects the
//! game. The messages themselves are in [`channel`]; the permission nodes the server sends this
//! player are checked with [`Permissions`].

pub mod channel;
mod permissions;
pub mod voice;

use std::{
    collections::VecDeque,
    io::{BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use tcpmodem::{Multiplexer, VirtualStream};

pub use channel::{ClientStatus, Event, VoiceConfig};
pub use permissions::Permissions;

use crate::protocol::HYDRA_CHANNEL_HOST_LIMIT;

/// What this client calls itself in its CLIENT_STATUS.
pub const CLIENT_NAME: &str = "Oxide";
pub const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Channel protocol versions this client speaks; the TCPModem wire protocol is version 1.
pub const SUPPORTED_PROTOCOL_VERSIONS: std::ops::RangeInclusive<i32> = 1..=1;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the server has to accept our token.
const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);
/// Messages waiting for the writer; past this, new ones are dropped rather than block the game.
const OUTGOING_LIMIT: usize = 64;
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

struct Open {
    mux: Arc<Multiplexer>,
    outgoing: SyncSender<Vec<u8>>,
}

enum Slot {
    Idle,
    Connecting,
    Open(Open),
    Failed,
}

struct Shared {
    slot: Mutex<Slot>,
    /// What the server was last told, or is to be told once the channel opens. Locked only while
    /// `slot` is, so a status set as the channel opens is sent exactly once.
    status: Mutex<Option<Told>>,
    closed: AtomicBool,
    events: Mutex<VecDeque<Event>>,
}

/// One connection's side channel. Clones share it.
#[derive(Clone)]
pub struct HydraChannel {
    shared: Arc<Shared>,
}

impl Default for HydraChannel {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared {
                slot: Mutex::new(Slot::Idle),
                status: Mutex::new(None),
                closed: AtomicBool::new(false),
                events: Mutex::new(VecDeque::new()),
            }),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl HydraChannel {
    /// Validates a Packet252EstablishChannel and starts connecting in the background. Only the
    /// first offer per game connection is used.
    pub fn establish(
        &self,
        host: &str,
        port: i32,
        protocol_version: i32,
        token: &str,
    ) -> Result<()> {
        ensure!(
            SUPPORTED_PROTOCOL_VERSIONS.contains(&protocol_version),
            "unsupported channel protocol version {protocol_version}"
        );
        ensure!(
            !host.is_empty() && host.encode_utf16().count() <= HYDRA_CHANNEL_HOST_LIMIT,
            "invalid channel host {host:?}"
        );
        ensure!(
            !token.is_empty() && token.len() <= channel::MAX_TOKEN,
            "invalid channel token"
        );
        let port = u16::try_from(port)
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
                let result = open(&host, port).and_then(|mux| start(mux, &token, &shared));
                let mut slot = lock(&shared.slot);
                match result {
                    Ok(open) if !shared.closed.load(Ordering::Acquire) => {
                        println!("Hydra channel open to {host}:{port}");
                        // The status the game set while we were connecting; if it cannot be
                        // queued it is forgotten, so the game's next `set_status` sends it.
                        let mut status = lock(&shared.status);
                        if let Some(current) = &*status
                            && !send_status(&open, current.status())
                        {
                            *status = None;
                        }
                        drop(status);
                        *slot = Slot::Open(open);
                    }
                    // The game connection ended while we were connecting.
                    Ok(open) => {
                        drop(slot);
                        open.mux.close();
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

    /// The open channel's multiplexer, once connected and welcomed.
    pub fn multiplexer(&self) -> Option<Arc<Multiplexer>> {
        match &*lock(&self.shared.slot) {
            Slot::Open(open) if open.mux.is_open() => Some(open.mux.clone()),
            _ => None,
        }
    }

    /// A number that tells this connection's channel from another's, for as long as it lives.
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.shared) as usize
    }

    /// Opens voice chat's own stream ([`voice`]) beside the channel's, once the channel is open;
    /// each voice heard is handed to `heard` on the stream's reader thread.
    pub fn open_voice(
        &self,
        heard: impl FnMut(voice::Heard) + Send + 'static,
    ) -> Result<voice::VoiceLink> {
        let mux = self
            .multiplexer()
            .context("the Hydra channel is not open")?;
        voice::VoiceLink::open(&mux, heard)
    }

    /// Whether the channel is connected and the server accepted us.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_open(&self) -> bool {
        matches!(&*lock(&self.shared.slot), Slot::Open(open) if open.mux.is_open())
    }

    /// Queues a frame from [`channel`] for the server. Never blocks; false when there is no open
    /// channel or the writer has fallen behind.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        let slot = lock(&self.shared.slot);
        let Slot::Open(open) = &*slot else {
            return false;
        };
        match open.outgoing.try_send(frame) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                eprintln!("Hydra channel is backed up; a message was dropped");
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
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

    /// Closes the channel without blocking the caller (TCPModem waits up to a second for the
    /// peer to acknowledge). Further offers are refused.
    pub fn close(&self) {
        self.shared.closed.store(true, Ordering::Release);
        let previous = std::mem::replace(&mut *lock(&self.shared.slot), Slot::Failed);
        if let Slot::Open(open) = previous {
            let _ = thread::Builder::new()
                .name("hydra-channel-close".into())
                .spawn(move || open.mux.close());
        }
    }
}

/// Queues a CLIENT_STATUS on an open channel; false when the writer is backed up or gone.
fn send_status(open: &Open, status: ClientStatus<'_>) -> bool {
    match channel::client_status(CLIENT_NAME, CLIENT_VERSION, status) {
        Ok(frame) => open.outgoing.try_send(frame).is_ok(),
        Err(error) => {
            eprintln!("Hydra channel: the client status is not sent: {error:#}");
            // Trying again would fail the same way.
            true
        }
    }
}

fn open(host: &str, port: u16) -> Result<Multiplexer> {
    let mut last_error = None;
    for address in (host, port)
        .to_socket_addrs()
        .with_context(|| format!("Cannot resolve {host}"))?
    {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(socket) => {
                return Multiplexer::new(socket).context("TCPModem handshake failed");
            }
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) => Err(error).context("Cannot connect"),
        None => bail!("{host} has no addresses"),
    }
}

/// `Read` for a stream the reader thread shares with the writer.
struct Incoming(Arc<VirtualStream>);

impl Read for Incoming {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (&*self.0).read(buf)
    }
}

/// Opens the protocol's stream, presents the token and, once welcomed, starts the reader and
/// writer threads.
fn start(mux: Multiplexer, token: &str, shared: &Arc<Shared>) -> Result<Open> {
    let mux = Arc::new(mux);
    let stream = Arc::new(
        mux.create_stream()
            .context("Cannot open the channel stream")?,
    );
    stream.set_read_timeout(Some(WELCOME_TIMEOUT));
    (&*stream).write_all(&channel::hello(token)?)?;
    (&*stream).flush()?;
    let mut incoming = BufReader::new(Incoming(stream.clone()));
    match channel::read_frame(&mut incoming, channel::MAX_WELCOME_FRAME) {
        Ok(Some(frame)) if frame.kind == channel::WELCOME => {}
        Ok(Some(frame)) => bail!("expected WELCOME, got message {}", frame.kind),
        Ok(None) => bail!("the server refused our token"),
        Err(error) => return Err(error).context("the server refused our token"),
    }
    stream.set_read_timeout(None);

    let (outgoing, queued) = mpsc::sync_channel::<Vec<u8>>(OUTGOING_LIMIT);
    let reader_shared = shared.clone();
    let reader_mux = mux.clone();
    let answers = outgoing.clone();
    thread::Builder::new()
        .name("hydra-reader".into())
        .spawn(move || {
            loop {
                let frame = match channel::read_frame(&mut incoming, channel::MAX_FRAME) {
                    Ok(Some(frame)) => frame,
                    Ok(None) => break,
                    Err(error) => {
                        if reader_mux.is_open() && !reader_shared.closed.load(Ordering::Acquire) {
                            eprintln!("Hydra channel read failed: {error}");
                        }
                        break;
                    }
                };
                match channel::decode(&frame) {
                    // Answered here, so that the time the server measures is the network's.
                    Ok(Some(Event::Ping(id))) => {
                        let _ = answers.try_send(channel::ping(id));
                    }
                    Ok(Some(event)) => {
                        let mut events = lock(&reader_shared.events);
                        if events.len() >= EVENT_LIMIT {
                            events.pop_front();
                        }
                        events.push_back(event);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        eprintln!("Hydra channel: bad message from the server: {error:#}");
                        break;
                    }
                }
            }
            // The server hung up or broke the protocol: this channel is done.
            reader_mux.close();
        })
        .context("Could not start the Hydra reader thread")?;

    let writer_stream = stream;
    thread::Builder::new()
        .name("hydra-writer".into())
        .spawn(move || {
            for frame in queued {
                let mut out = &*writer_stream;
                if out.write_all(&frame).and_then(|()| out.flush()).is_err() {
                    break;
                }
            }
        })
        .context("Could not start the Hydra writer thread")?;
    Ok(Open { mux, outgoing })
}
