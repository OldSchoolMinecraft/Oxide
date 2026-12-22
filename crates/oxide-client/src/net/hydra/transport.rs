//! The network under the Hydra channel, mirroring `Channels.java` and `NetServer.java` in the
//! HydraProtocol plugin.
//!
//! A message is a `u8` type and a payload ([`Frame`]), and each type is a channel: registered
//! once in [`Channels`] with how its messages must travel ([`Delivery`]) and who is handed them.
//! That is all a feature says of the network. Which transport carries a message is this
//! module's business, and neither the sender nor the handler is told:
//!
//! - **TCP**, for [`Delivery::Reliable`]: the connection the client opens to the port the
//!   server offered, where its first message is HELLO with the offer's token. From the
//!   server's WELCOME on it carries frames (`u32 length`, then the message) both ways.
//! - **UDP**, for [`Delivery::Realtime`]: what is worthless late, such as voice. The server's
//!   DATAGRAM_OFFER names its UDP port and gives this client a key; a datagram is that key
//!   (`u64`) and then the message, with no length. The client sends DATAGRAM_PROBEs, which the
//!   server sends straight back, and once one returns it says so with DATAGRAM_PATH: from
//!   then on realtime messages go as datagrams both ways. Where datagrams do not pass (a
//!   firewall, a server whose UDP port is closed) no probe returns, and realtime messages
//!   travel on the TCP connection instead, ahead of whatever else waits there. If the probes
//!   stop returning later, the client says so and both fall back the same way; it keeps
//!   probing, and goes back to datagrams when they pass again.
//!
//! Datagrams go to the address the TCP connection reached, never to a second lookup of the
//! server's name, and one whose key is not this client's is dropped unread. A realtime message
//! that cannot go at once is lost, the oldest first ([`Link::send_realtime`]), so it never
//! arrives late.
//!
//! Threads: whoever connects reads the connection ([`Link::serve`]), a writer sends what is
//! queued, and a third thread reads datagrams and probes, only once the server offered them.
//! Nothing here blocks the game.

use std::{
    collections::{HashMap, VecDeque},
    io::{BufReader, ErrorKind, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    sync::{
        Arc, Condvar, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};

use super::channel::{self, Frame};
use crate::socket::Socket;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the server has to accept our token.
const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);
/// Reliable messages waiting for the writer; past this, new ones are dropped rather than
/// block the game.
const RELIABLE_LIMIT: usize = 64;
/// Realtime messages waiting for the writer when they travel over TCP: 160 ms of voice. Past
/// this the oldest go, as late speech is worse than a gap the listener's decoder fills.
const REALTIME_LIMIT: usize = 8;
/// The largest payload a realtime channel may carry: with the datagram's header it stays
/// under every network's packet size, so that it is never sent in fragments.
pub const MAX_REALTIME_PAYLOAD: usize = 1100;
/// A datagram's key and type.
const DATAGRAM_HEADER: usize = 9;
/// How often a probe is sent: until the first returns, while they return, and while they do
/// not.
const PROBE_EAGER: Duration = probe_time(250);
const PROBE_STEADY: Duration = probe_time(1000);
const PROBE_IDLE: Duration = probe_time(5000);
/// With no probe back for this long, datagrams are taken not to pass.
const PROBE_TIMEOUT: Duration = probe_time(5000);

/// The probes' clock runs ten times faster in tests, which wait for a path to be given up.
const fn probe_time(millis: u64) -> Duration {
    Duration::from_millis(if cfg!(test) { millis / 10 } else { millis })
}

/// How a channel's messages must travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Every message arrives, in the order sent: TCP.
    Reliable,
    /// A message arrives at once or not at all, and never waits behind an older one: UDP, or
    /// TCP where datagrams do not pass.
    Realtime,
}

type Handler = Arc<dyn Fn(&Frame) -> Result<()> + Send + Sync>;

#[derive(Clone)]
struct Channel {
    delivery: Delivery,
    max_payload: usize,
    handler: Handler,
}

/// The channels the server may speak on, by message type. Shared by every connection of one
/// [`super::HydraChannel`]; channels may be registered and removed while it is open.
#[derive(Default)]
pub struct Channels {
    table: RwLock<HashMap<u8, Channel>>,
}

impl Channels {
    /// Opens channel `id`: its messages, of at most `max_payload` bytes after the type, are
    /// handed to `handler` on a network thread, which must not block. A handler's error ends
    /// the connection if the message came reliably, and only loses a message that came as a
    /// datagram. An id can be registered once.
    pub fn register(
        &self,
        id: u8,
        delivery: Delivery,
        max_payload: usize,
        handler: impl Fn(&Frame) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        ensure!(
            !channel::is_transport_message(id),
            "channel {id} is the transport's own"
        );
        ensure!(
            max_payload < channel::MAX_FRAME,
            "channel {id} cannot carry {max_payload} bytes"
        );
        ensure!(
            delivery == Delivery::Reliable || max_payload <= MAX_REALTIME_PAYLOAD,
            "realtime channel {id} cannot carry {max_payload} bytes"
        );
        let mut table = self.table.write().unwrap_or_else(|e| e.into_inner());
        ensure!(
            !table.contains_key(&id),
            "channel {id} is already registered"
        );
        table.insert(
            id,
            Channel {
                delivery,
                max_payload,
                handler: Arc::new(handler),
            },
        );
        Ok(())
    }

    /// Closes channel `id`: its messages are skipped from now on.
    pub fn unregister(&self, id: u8) {
        self.table
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }

    /// Hands `frame` to its channel. One nobody registered is skipped, as a later server's
    /// message; one that came as a datagram for a channel that is not realtime is dropped,
    /// since what must arrive is only taken from the connection.
    fn deliver(&self, frame: &Frame, datagram: bool) -> Result<()> {
        let channel = self
            .table
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&frame.kind)
            .cloned();
        let Some(channel) = channel else {
            return Ok(());
        };
        if datagram && channel.delivery != Delivery::Realtime {
            return Ok(());
        }
        ensure!(
            frame.payload.len() <= channel.max_payload,
            "message {} of {} bytes exceeds {}",
            frame.kind,
            frame.payload.len(),
            channel.max_payload
        );
        (channel.handler)(frame)
    }
}

/// What waits for the writer.
#[derive(Default)]
struct Outgoing {
    realtime: VecDeque<Vec<u8>>,
    reliable: VecDeque<Vec<u8>>,
    closed: bool,
}

/// The UDP path, once the server offered one.
struct Datagrams {
    /// Connected to the server's UDP port, so only its datagrams are received.
    socket: UdpSocket,
    key: u64,
    /// A probe came back lately: realtime messages go as datagrams.
    reached: AtomicBool,
}

struct Inner {
    socket: Socket,
    /// The connection to a friend's game, whose own datagrams carry the realtime messages:
    /// they need no offer, key or probes, being encrypted and known to pass.
    friend: Option<oxide_p2p::Peer>,
    channels: Arc<Channels>,
    open: AtomicBool,
    outgoing: Mutex<Outgoing>,
    ready: Condvar,
    datagrams: OnceLock<Datagrams>,
    /// Realtime messages that were not sent because the connection fell behind.
    dropped: AtomicU64,
}

/// One open connection to a Hydra server. Clones share it.
#[derive(Clone)]
pub struct Link {
    inner: Arc<Inner>,
}

/// A new connection's reading half, for [`Link::serve`].
pub struct Incoming(BufReader<Socket>);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Link {
    /// Connects to `host`:`port`, presents `token` and waits to be welcomed. The server's
    /// messages are then read by [`Link::serve`], which the caller runs.
    pub fn connect(
        host: &str,
        port: u16,
        token: &str,
        channels: Arc<Channels>,
    ) -> Result<(Self, Incoming)> {
        let socket = open(host, port)?;
        // Messages are small and go when they are written.
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(WELCOME_TIMEOUT))?;
        (&socket).write_all(&channel::hello(token)?)?;
        let mut incoming = Incoming(BufReader::new(Socket::Tcp(socket.try_clone()?)));
        match channel::read_frame(&mut incoming.0, channel::MAX_WELCOME_FRAME) {
            Ok(Some(frame)) if frame.kind == channel::WELCOME => {}
            Ok(Some(frame)) => bail!("expected WELCOME, got message {}", frame.kind),
            Ok(None) => bail!("the server refused our token"),
            Err(error) => return Err(error).context("the server refused our token"),
        }
        socket.set_read_timeout(None)?;
        let link = Self::start(Socket::Tcp(socket), channels, None)?;
        Ok((link, incoming))
    }

    /// The channel of a friend's world, on a stream of the connection to their game. That
    /// connection already proved who is at each end, so nobody asks to be welcomed.
    pub fn to_friend(
        stream: oxide_p2p::Stream,
        peer: oxide_p2p::Peer,
        channels: Arc<Channels>,
    ) -> Result<(Self, Incoming)> {
        let incoming = Incoming(BufReader::new(Socket::Friend(stream.clone())));
        let link = Self::start(Socket::Friend(stream), channels, Some(peer))?;
        let voices = link.clone();
        thread::Builder::new()
            .name("hydra-datagrams".into())
            .spawn(move || voices.receive_from_friend())
            .context("Could not start the Hydra datagram thread")?;
        Ok((link, incoming))
    }

    /// The channel of this player's own world, which their own game serves.
    pub fn to_self(stream: oxide_p2p::Stream, channels: Arc<Channels>) -> Result<(Self, Incoming)> {
        let incoming = Incoming(BufReader::new(Socket::Friend(stream.clone())));
        let link = Self::start(Socket::Friend(stream), channels, None)?;
        Ok((link, incoming))
    }

    fn receive_from_friend(&self) {
        let Some(friend) = &self.inner.friend else {
            return;
        };
        while self.is_open() && friend.closed().is_none() {
            let Some(datagram) = friend.recv_datagram(Duration::from_millis(500)) else {
                continue;
            };
            if let Some((&kind, payload)) = datagram.split_first() {
                let frame = Frame {
                    kind,
                    payload: payload.to_vec(),
                };
                let _ = self.inner.channels.deliver(&frame, true);
            }
        }
    }

    /// Starts the writer of a connection that is ready.
    fn start(
        socket: Socket,
        channels: Arc<Channels>,
        friend: Option<oxide_p2p::Peer>,
    ) -> Result<Self> {
        let link = Self {
            inner: Arc::new(Inner {
                socket,
                friend,
                channels,
                open: AtomicBool::new(true),
                outgoing: Mutex::default(),
                ready: Condvar::new(),
                datagrams: OnceLock::new(),
                dropped: AtomicU64::new(0),
            }),
        };
        let writer = link.clone();
        thread::Builder::new()
            .name("hydra-writer".into())
            .spawn(move || writer.write())
            .context("Could not start the Hydra writer thread")?;
        Ok(link)
    }

    /// Reads what the server says and hands each message to its channel, until the connection
    /// ends or the server breaks the protocol. Then the link is closed.
    pub fn serve(&self, mut incoming: Incoming) {
        loop {
            let frame = match channel::read_frame(&mut incoming.0, channel::MAX_FRAME) {
                Ok(Some(frame)) => frame,
                Ok(None) => break,
                Err(error) => {
                    if self.is_open() {
                        eprintln!("Hydra channel read failed: {error}");
                    }
                    break;
                }
            };
            if let Err(error) = self.received(&frame) {
                eprintln!("Hydra channel: bad message from the server: {error:#}");
                break;
            }
        }
        self.close();
    }

    /// One message from the connection: the transport's own, or a channel's.
    fn received(&self, frame: &Frame) -> Result<()> {
        match frame.kind {
            channel::DATAGRAM_OFFER => {
                let (key, port) = channel::read_datagram_offer(frame)?;
                self.offered(key, port);
                Ok(())
            }
            channel::WELCOME => Ok(()),
            channel::HELLO | channel::DATAGRAM_PATH | channel::DATAGRAM_PROBE => {
                bail!("the server sent a client's message {}", frame.kind)
            }
            _ => self.inner.channels.deliver(frame, false),
        }
    }

    /// The server's DATAGRAM_OFFER: opens the UDP path and starts probing it. Only the first
    /// offer of a connection is taken; without a path, realtime messages stay on TCP.
    fn offered(&self, key: u64, port: u16) {
        if port == 0 || self.inner.datagrams.get().is_some() {
            return;
        }
        // A friend's game has datagrams of its own, and sends nobody to another address.
        let Some(connection) = self.inner.socket.tcp() else {
            return;
        };
        let datagrams = match open_datagrams(connection, key, port) {
            Ok(datagrams) => datagrams,
            Err(error) => {
                eprintln!("Hydra channel: no datagrams, voices travel over TCP: {error:#}");
                return;
            }
        };
        if self.inner.datagrams.set(datagrams).is_err() {
            return;
        }
        let link = self.clone();
        if let Err(error) = thread::Builder::new()
            .name("hydra-datagrams".into())
            .spawn(move || link.probe_and_receive())
        {
            eprintln!("Hydra channel: could not start the datagram thread: {error}");
        }
    }

    /// The datagram thread: sends the probes, keeps track of whether they return, tells the
    /// server when that changes, and hands each realtime message that arrives to its channel.
    fn probe_and_receive(&self) {
        let Some(datagrams) = self.inner.datagrams.get() else {
            return;
        };
        let started = Instant::now();
        let mut next_probe = started;
        let mut probe = 0_u32;
        let mut returned: Option<Instant> = None;
        let mut buffer = [0; DATAGRAM_HEADER + MAX_REALTIME_PAYLOAD + 1];
        while self.is_open() {
            let now = Instant::now();
            let reached = datagrams.reached.load(Ordering::Relaxed);
            if reached && returned.is_none_or(|at| now.duration_since(at) > PROBE_TIMEOUT) {
                datagrams.reached.store(false, Ordering::Relaxed);
                self.send(channel::datagram_path(false));
                continue;
            }
            if now >= next_probe {
                let _ = datagrams.socket.send(&channel::datagram(
                    datagrams.key,
                    &channel::datagram_probe(probe),
                ));
                probe = probe.wrapping_add(1);
                next_probe = now
                    + if reached {
                        PROBE_STEADY
                    } else if now.duration_since(started) < PROBE_TIMEOUT {
                        PROBE_EAGER
                    } else {
                        PROBE_IDLE
                    };
            }
            // Never longer than a second, so that a closed link's thread ends soon.
            let wait = next_probe
                .saturating_duration_since(now)
                .clamp(Duration::from_millis(1), PROBE_STEADY);
            let _ = datagrams.socket.set_read_timeout(Some(wait));
            let length = match datagrams.socket.recv(&mut buffer) {
                Ok(length) => length,
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                // Nothing listens on the server's port: the next probe finds out if that changes.
                Err(_) => {
                    thread::sleep(wait.min(Duration::from_millis(100)));
                    continue;
                }
            };
            if length < DATAGRAM_HEADER || buffer[..8] != datagrams.key.to_be_bytes() {
                continue;
            }
            let kind = buffer[8];
            if kind == channel::DATAGRAM_PROBE {
                returned = Some(Instant::now());
                if !datagrams.reached.swap(true, Ordering::Relaxed) {
                    self.send(channel::datagram_path(true));
                }
                continue;
            }
            let frame = Frame {
                kind,
                payload: buffer[DATAGRAM_HEADER..length].to_vec(),
            };
            // Whoever sent it, a bad datagram is only lost.
            let _ = self.inner.channels.deliver(&frame, true);
        }
    }

    /// The writer thread: sends what is queued, every realtime message before the next
    /// reliable one.
    fn write(&self) {
        let mut batch = Vec::new();
        loop {
            {
                let mut outgoing = lock(&self.inner.outgoing);
                while !outgoing.closed
                    && outgoing.realtime.is_empty()
                    && outgoing.reliable.is_empty()
                {
                    outgoing = self
                        .inner
                        .ready
                        .wait(outgoing)
                        .unwrap_or_else(|e| e.into_inner());
                }
                if outgoing.closed {
                    return;
                }
                batch.clear();
                for frame in outgoing.realtime.drain(..) {
                    batch.extend(frame);
                }
                if let Some(frame) = outgoing.reliable.pop_front() {
                    batch.extend(frame);
                }
            }
            if (&self.inner.socket).write_all(&batch).is_err() {
                self.close();
                return;
            }
        }
    }

    /// Queues a frame ([`channel`]) of a reliable channel for the server. Never blocks; false
    /// when the link is closed or the writer has fallen behind.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        let mut outgoing = lock(&self.inner.outgoing);
        if outgoing.closed {
            return false;
        }
        if outgoing.reliable.len() >= RELIABLE_LIMIT {
            eprintln!("Hydra channel is backed up; a message was dropped");
            return false;
        }
        outgoing.reliable.push_back(frame);
        drop(outgoing);
        self.inner.ready.notify_one();
        true
    }

    /// Sends a frame of a realtime channel: as a datagram while the server's reach this
    /// client, and otherwise over the connection ahead of everything else. Never waits on the
    /// connection. False when the frame, or an older one it pushed out, was lost because the
    /// connection fell behind; those are counted ([`Link::realtime_dropped`]).
    pub fn send_realtime(&self, frame: Vec<u8>) -> bool {
        if !self.is_open() {
            return false;
        }
        if let Some(friend) = &self.inner.friend
            && let Some(message) = frame.get(4..)
            && message.len() <= friend.max_datagram()
        {
            return friend.send_datagram(message.to_vec());
        }
        if let Some(datagrams) = self.inner.datagrams.get()
            && datagrams.reached.load(Ordering::Relaxed)
        {
            let sent = datagrams
                .socket
                .send(&channel::datagram(datagrams.key, &frame))
                .is_ok();
            if !sent {
                self.inner.dropped.fetch_add(1, Ordering::Relaxed);
            }
            return sent;
        }
        let mut outgoing = lock(&self.inner.outgoing);
        if outgoing.closed {
            return false;
        }
        let mut kept = true;
        while outgoing.realtime.len() >= REALTIME_LIMIT {
            outgoing.realtime.pop_front();
            self.inner.dropped.fetch_add(1, Ordering::Relaxed);
            kept = false;
        }
        outgoing.realtime.push_back(frame);
        drop(outgoing);
        self.inner.ready.notify_one();
        kept
    }

    /// How many realtime messages were lost here because the connection fell behind.
    pub fn realtime_dropped(&self) -> u64 {
        self.inner.dropped.load(Ordering::Relaxed)
    }

    /// Whether realtime messages go as datagrams now (true) or over the connection.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn uses_datagrams(&self) -> bool {
        self.inner
            .datagrams
            .get()
            .is_some_and(|datagrams| datagrams.reached.load(Ordering::Relaxed))
    }

    pub fn is_open(&self) -> bool {
        self.inner.open.load(Ordering::Acquire)
    }

    /// Closes the connection at once, without blocking. Its threads end by themselves.
    pub fn close(&self) {
        if !self.inner.open.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut outgoing = lock(&self.inner.outgoing);
        outgoing.closed = true;
        outgoing.realtime.clear();
        outgoing.reliable.clear();
        drop(outgoing);
        self.inner.ready.notify_all();
        self.inner.socket.close();
    }
}

fn open(host: &str, port: u16) -> Result<TcpStream> {
    let mut last_error = None;
    for address in (host, port)
        .to_socket_addrs()
        .with_context(|| format!("Cannot resolve {host}"))?
    {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(socket) => return Ok(socket),
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) => Err(error).context("Cannot connect"),
        None => bail!("{host} has no addresses"),
    }
}

/// A UDP socket for the server's `port`, at the address `connection` reached: the same host
/// and the same kind of address, whatever the server's name resolves to now.
fn open_datagrams(connection: &TcpStream, key: u64, port: u16) -> Result<Datagrams> {
    let mut server = connection.peer_addr()?;
    server.set_port(port);
    let local: SocketAddr = if server.is_ipv4() {
        ([0, 0, 0, 0], 0).into()
    } else {
        ([0_u16; 8], 0).into()
    };
    let socket = UdpSocket::bind(local)?;
    socket.connect(server)?;
    Ok(Datagrams {
        socket,
        key,
        reached: AtomicBool::new(false),
    })
}

#[cfg(test)]
mod tests;
