//! The thread that runs an endpoint: packets in and out, QUIC, the relay and the timers.
//!
//! QUIC sees a made-up address for each guest, which never changes; which way its packets really
//! take is decided here for each one. The callers' side never waits for this thread: they meet
//! at small locked buffers ([`Pipe`], [`Shared`]).

use crate::{
    endpoint::{Control, Joining, Opened, Router, Stage},
    gate::{Gate, Gated},
    guest_side::GuestSide,
    host_side::{HostSide, Route},
    identity::PublicKey,
    lock, nat,
    peer::{MAX_STREAMS, Shared},
    relay_link::{Offer, RelayLink, Told},
    secret::same,
    sockets::{self, Sockets},
    stream::Pipe,
    tls,
    wire::{self, GuestId, MAX_PACKET, Packet, Path, Refusal},
};
use anyhow::Result;
use bytes::{Bytes, BytesMut};
use quinn_proto::{
    ClientConfig, Connection, ConnectionError, ConnectionHandle, DatagramEvent, Dir, Endpoint,
    Event as QuicEvent, IdleTimeout, ServerConfig, StreamEvent, StreamId, TransportConfig, VarInt,
    WriteError,
};
use std::{
    collections::HashMap,
    net::{Ipv6Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};

/// Without a word for this long a connection is lost.
const LOST: Duration = Duration::from_secs(15);
const KEEP_ALIVE: Duration = Duration::from_secs(4);
/// From the finished handshake to the proof of the invite.
const ADMISSION: Duration = Duration::from_secs(10);
/// How much of one stream may be under way: enough for 100 ms at 5 MB/s.
const STREAM_WINDOW: u32 = 512 * 1024;
/// Room for every stream's window, so that streams nobody reads never stop the others.
pub(crate) const RECEIVE_WINDOW: u32 = STREAM_WINDOW * (2 * MAX_STREAMS as u32 + 1);
/// Room for a guest who has yet to prove the invite, which takes 32 bytes.
const DOOR_WINDOW: u32 = 16 * 1024;
/// Packets that wait for this thread. More are dropped, and QUIC sends them again.
pub(crate) const QUEUE: usize = 2048;
/// Packets handled or sent for one connection before the others get their turn.
const BATCH: usize = 64;
/// The longest sleep while there is somebody to look after, and otherwise.
const TICK: Duration = Duration::from_millis(50);
const IDLE: Duration = Duration::from_millis(500);
/// A closing connection may take this long to deliver what was written before.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// And this long when the whole endpoint ends, for which its owner waits.
const LAST_CALL: Duration = Duration::from_millis(150);
/// When a goodbye is said again, as nobody confirms it.
const GOODBYES: [Duration; 3] = [
    Duration::from_millis(40),
    Duration::from_millis(120),
    Duration::from_millis(250),
];

pub(crate) enum Event {
    Packet(SocketAddr, BytesMut),
    /// Something changed in what is shared with the callers.
    Wake,
    /// The relay's name was looked up; empty if it was not found.
    Found(Vec<SocketAddr>),
}

/// Wakes the driver, at most once until it has looked.
pub(crate) struct Waker {
    events: SyncSender<Event>,
    awake: AtomicBool,
}

impl Waker {
    pub fn new(events: SyncSender<Event>) -> Arc<Self> {
        Arc::new(Self {
            events,
            awake: AtomicBool::new(false),
        })
    }

    pub fn wake(&self) {
        if !self.awake.swap(true, Ordering::AcqRel) {
            // A full queue means that it is awake, and it looks at everything each round.
            let _ = self.events.try_send(Event::Wake);
        }
    }
}

/// Reads a socket for the driver until told to stop.
pub(crate) fn read_socket(socket: &UdpSocket, events: &SyncSender<Event>, stop: &AtomicBool) {
    let mut buffer = [0; MAX_PACKET + 1];
    let mut errors = 0;
    while !stop.load(Ordering::Acquire) {
        match socket.recv_from(&mut buffer) {
            Ok((length @ 1..=MAX_PACKET, from)) => {
                errors = 0;
                let packet = BytesMut::from(&buffer[..length]);
                let _ = events.try_send(Event::Packet(sockets::plain(from), packet));
            }
            Ok(_) => errors = 0,
            Err(error) if sockets::passing(&error) => {}
            Err(_) => {
                // A broken socket must not keep us busy.
                errors += 1;
                if errors > 16 {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
}

/// For one connection, whose `gate` it is; `receive` is how much of all its streams may wait.
pub(crate) fn transport(gate: Arc<Gate>, receive: u32) -> Result<Arc<TransportConfig>> {
    let mut transport = TransportConfig::default();
    transport
        .max_concurrent_bidi_streams(VarInt::from_u32(MAX_STREAMS as u32 + 1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .max_idle_timeout(Some(IdleTimeout::try_from(LOST)?))
        .keep_alive_interval(Some(KEEP_ALIVE))
        .stream_receive_window(VarInt::from_u32(STREAM_WINDOW))
        .receive_window(VarInt::from_u32(receive))
        .send_window(4 * 1024 * 1024)
        .initial_rtt(Duration::from_millis(150))
        .initial_mtu(1200)
        .min_mtu(1200)
        .mtu_discovery_config(None)
        .enable_segmentation_offload(false)
        .congestion_controller_factory(Arc::new(Gated(gate)))
        // Old datagrams make room for new ones, so what waits here is what may be late.
        .datagram_send_buffer_size(48 * 1024)
        .datagram_receive_buffer_size(Some(256 * 1024));
    Ok(Arc::new(transport))
}

/// The address by which QUIC knows a guest, or the host if `guest` is ours.
fn made_up(guest: GuestId) -> SocketAddr {
    let mut ip = [0; 16];
    ip[0] = 0xfd;
    ip[8..].copy_from_slice(&guest);
    SocketAddr::new(Ipv6Addr::from(ip).into(), 1)
}

pub(crate) enum Role {
    Host {
        side: HostSide,
        opened: Arc<Opened>,
        config: ServerConfig,
        mapping: Option<nat::Mapping>,
        /// For the host's status: how the router was asked.
        router: Arc<Mutex<Router>>,
    },
    Guest {
        side: GuestSide,
        joining: Arc<Joining>,
        host: PublicKey,
        /// Until the connection is begun, which needs a path first.
        config: Option<(ClientConfig, Arc<Gate>)>,
        stranger: Arc<AtomicBool>,
        mapping: Option<nat::Mapping>,
    },
}

impl Role {
    fn route(&self, guest: GuestId, now: Instant) -> Route {
        match self {
            Self::Host { side, .. } => side.route(guest, now),
            Self::Guest { side, .. } => side.route(now),
        }
    }

    fn mapping(&self) -> Option<&nat::Mapping> {
        match self {
            Self::Host { mapping, .. } | Self::Guest { mapping, .. } => mapping.as_ref(),
        }
    }
}

/// How far the guest's proof of the invite has come.
enum Admission {
    /// The host reads it, the guest reads the answer to it.
    Waiting {
        got: Vec<u8>,
    },
    Done,
}

struct Live {
    quic: Connection,
    gate: Arc<Gate>,
    guest: GuestId,
    /// Once the handshake is done.
    peer: Option<Arc<Shared>>,
    admission: Admission,
    pumps: Vec<Pump>,
    route: Option<Path>,
    since: Instant,
    /// Since when this side wants to close it.
    closing: Option<Instant>,
    /// It is over; QUIC keeps it a moment longer to answer stragglers.
    ended: bool,
}

/// One stream's bytes between QUIC and its pipes.
struct Pump {
    id: StreamId,
    /// `None` until the first byte, the kind, has come.
    kind: Option<u8>,
    incoming: Arc<Pipe>,
    outgoing: Arc<Pipe>,
    sent: bool,
    received: bool,
}

struct Goodbye {
    path: Path,
    packet: Vec<u8>,
    said: Instant,
    times: usize,
}

pub(crate) struct Driver {
    pub sockets: Sockets,
    pub waker: Arc<Waker>,
    pub events: Receiver<Event>,
    pub control: Arc<Control>,
    pub quic: Endpoint,
    pub link: Option<RelayLink>,
    /// The relay's name, to be looked up again when it has long not answered.
    pub relay: Option<String>,
    /// The relay is the meeting server, which only tells of the other side.
    pub meeting: bool,
    pub role: Role,
    pub direct: bool,
    connections: HashMap<ConnectionHandle, Live>,
    goodbyes: Vec<Goodbye>,
    /// This side's own addresses to be offered, and when they were last looked at.
    addresses: Vec<SocketAddr>,
    looked: Option<Instant>,
    lookup: Option<Instant>,
    /// A connection had more to send than its turn allowed.
    more: bool,
    /// Since when everything is to end.
    last_call: Option<Instant>,
}

/// Whatever ends this thread, nobody may be left waiting for it.
impl Drop for Driver {
    fn drop(&mut self) {
        for live in self.connections.values_mut() {
            live.over("The connection was lost");
        }
        if let Role::Guest { joining, .. } = &self.role {
            joining.fail("The connection was lost");
        }
        self.control.stop();
        self.control.flushed();
        self.sockets.poke();
    }
}

impl Driver {
    #[allow(clippy::too_many_arguments)] // Once, from `endpoint`.
    pub fn new(
        sockets: Sockets,
        waker: Arc<Waker>,
        events: Receiver<Event>,
        control: Arc<Control>,
        quic: Endpoint,
        link: Option<RelayLink>,
        relay: Option<String>,
        meeting: bool,
        role: Role,
        direct: bool,
    ) -> Self {
        Self {
            sockets,
            waker,
            events,
            control,
            quic,
            link,
            relay,
            meeting,
            role,
            direct,
            connections: HashMap::new(),
            goodbyes: Vec::new(),
            addresses: Vec::new(),
            looked: None,
            lookup: None,
            // The first round looks for addresses and the relay, and must not wait to be woken.
            more: true,
            last_call: None,
        }
    }

    pub fn run(mut self) {
        loop {
            let event = if self.more {
                self.events.try_recv().map_err(|error| match error {
                    TryRecvError::Empty => RecvTimeoutError::Timeout,
                    TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                })
            } else {
                let sleep = self.sleep();
                self.events.recv_timeout(sleep)
            };
            // Before looking at anything, so that what changes from here on wakes us again.
            self.waker.awake.store(false, Ordering::Release);
            let now = Instant::now();
            match event {
                Ok(event) => {
                    self.handle(event, now);
                    for _ in 0..2 * BATCH {
                        let Ok(event) = self.events.try_recv() else {
                            break;
                        };
                        self.handle(event, now);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.look_after(now);
            let stopping = self.control.stopping();
            if let Some(reason) = &stopping
                && self.last_call.is_none()
            {
                self.last_call = Some(now);
                for peer in self.connections.values().filter_map(Live::admitted) {
                    peer.close(reason, true);
                }
            }
            self.drive_all(now);
            if let (Some(reason), Some(since)) = (stopping, self.last_call)
                && (now.saturating_duration_since(since) >= LAST_CALL
                    || self.connections.values().all(|live| live.ended))
            {
                self.finish(&reason, now);
                return;
            }
            if self.guest_is_done() {
                self.finish("The other player left", now);
                return;
            }
        }
    }

    fn sleep(&mut self) -> Duration {
        let now = Instant::now();
        let busy = match &self.role {
            Role::Host { side, .. } => !side.is_empty() || !self.connections.is_empty(),
            Role::Guest { .. } => true,
        } || !self.goodbyes.is_empty();
        let mut sleep = if busy { TICK } else { IDLE };
        let mut until = |at: Instant| sleep = sleep.min(at.saturating_duration_since(now));
        if let Some(next) = self.link.as_ref().and_then(RelayLink::next) {
            until(next);
        }
        for live in self.connections.values_mut() {
            if let Some(next) = live.quic.poll_timeout() {
                until(next);
            }
        }
        sleep
    }

    fn drive_all(&mut self, now: Instant) {
        self.more = false;
        let handles: Vec<ConnectionHandle> = self.connections.keys().copied().collect();
        for handle in handles {
            self.drive(handle, now);
        }
        // Goodbyes are few, and only of connections that just ended.
        let mut goodbyes = std::mem::take(&mut self.goodbyes);
        goodbyes.retain_mut(|goodbye| {
            let Some(after) = GOODBYES.get(goodbye.times) else {
                return false;
            };
            if now.saturating_duration_since(goodbye.said) >= *after {
                self.send(goodbye.path, &goodbye.packet);
                goodbye.times += 1;
            }
            true
        });
        self.goodbyes.append(&mut goodbyes);
    }

    /// A guest's driver has nothing left to do once its one connection is over.
    fn guest_is_done(&self) -> bool {
        matches!(&self.role, Role::Guest { config: None, .. })
            && self.goodbyes.is_empty()
            && self.connections.values().all(|live| live.ended)
    }

    /// Closes everything, tells everybody, and lingers a moment in case the telling gets lost.
    fn finish(&mut self, reason: &str, now: Instant) {
        for live in self.connections.values_mut().filter(|live| !live.ended) {
            live.closing = Some(now.checked_sub(LAST_WORDS).unwrap_or(now));
            match &live.peer {
                Some(peer) => peer.close(reason, true),
                None => live.refuse(reason, now),
            }
        }
        self.drive_all(now);
        // After its BYE the relay passes nothing on, so goodbyes to be said again come first.
        let relayed = |goodbye: &Goodbye| matches!(goodbye.path, Path::Relay(_));
        let later = self.goodbyes.iter().any(relayed);
        if !later {
            self.say_bye(0);
        }
        self.control.flushed();
        let end = now + GOODBYES[GOODBYES.len() - 1] + TICK;
        while !self.goodbyes.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
            self.drive_all(Instant::now());
        }
        if later {
            self.say_bye(0);
        }
    }

    // Packets.

    fn send(&self, path: Path, packet: &[u8]) {
        match path {
            Path::Direct(address) => {
                if !self.direct {
                    return;
                }
                #[cfg(test)]
                if self.control.no_direct.load(Ordering::Relaxed) {
                    return;
                }
                self.sockets.send(packet, address);
            }
            Path::Relay(channel) => {
                if let Some(relay) = self.link.as_ref().and_then(RelayLink::address) {
                    let packet = Packet::Data { channel, packet }.encode();
                    self.sockets.send(&packet, relay);
                }
            }
        }
    }

    fn send_routed(&self, guest: GuestId, packet: &[u8], now: Instant) {
        let route = self.role.route(guest, now);
        for path in [route.path, route.also].into_iter().flatten() {
            self.send(path, packet);
        }
    }

    fn say_bye(&self, channel: u32) {
        if let Some(link) = &self.link
            && let (Some(relay), Some(bye)) = (link.address(), link.bye(channel))
        {
            self.sockets.send(&bye, relay);
        }
    }

    fn handle(&mut self, event: Event, now: Instant) {
        match event {
            Event::Wake => {}
            Event::Found(relays) => {
                if relays.is_empty() {
                    if self.meeting {
                        // The addresses of the invite may do without it.
                    } else if let Role::Guest { joining, .. } = &self.role {
                        joining.fail("The relay of this invite was not found");
                    }
                    if let Role::Host { opened, .. } = &self.role {
                        opened.relay_not_found();
                    }
                } else if let Some(link) = &mut self.link {
                    let usable = |relay: &SocketAddr| relay.is_ipv4() || self.sockets.has_v6();
                    link.found(relays.into_iter().filter(usable).collect(), now);
                }
            }
            Event::Packet(from, mut packet) => {
                let relay = self.link.as_ref().and_then(RelayLink::address);
                if relay != Some(from) {
                    #[cfg(test)]
                    if self.control.no_direct.load(Ordering::Relaxed) {
                        return;
                    }
                    // A player who allows no direct connection is not there for anybody else.
                    if self.direct {
                        self.peer_says(Path::Direct(from), packet, now);
                    }
                    return;
                }
                match Packet::decode(&packet) {
                    Some(Packet::Data { .. }) if self.meeting => {}
                    Some(Packet::Data { channel, .. }) => {
                        let inner = packet.split_off(wire::DATA_HEADER);
                        self.peer_says(Path::Relay(channel), inner, now);
                    }
                    Some(ours) => self.relay_says(ours, now),
                    None => {}
                }
            }
        }
    }

    fn relay_says(&mut self, packet: Packet<'_>, now: Instant) {
        let Some(link) = &mut self.link else { return };
        let secret = match &self.role {
            Role::Host { opened, .. } => opened.secret(),
            Role::Guest { side, .. } => side.secret().clone(),
        };
        let offer = Offer {
            secret: &secret,
            direct: self.direct,
            addresses: &self.addresses,
            eager: matches!(&self.role, Role::Guest { side, .. } if side.wants_direct(now)),
        };
        let (answer, told) = link.handle(packet, &offer, now);
        if let (Some(answer), Some(relay)) = (answer, link.address()) {
            self.sockets.send(&answer, relay);
        }
        match (told, &mut self.role) {
            (Told::Joined { channel, addresses }, Role::Guest { side, joining, .. }) => {
                joining.stage(Stage::Host);
                joining.refused(None, now);
                if self.meeting {
                    joining.introduced();
                    side.introduced(&addresses, now);
                    return;
                }
                side.joined(channel, &addresses, now);
            }
            (
                Told::Guest {
                    channel,
                    guest,
                    addresses,
                },
                Role::Host { side, .. },
            ) => {
                if self.meeting {
                    side.expect(guest, addresses, now);
                } else {
                    side.announce(channel, guest, addresses, now);
                }
            }
            (Told::Refused(refusal), Role::Guest { joining, .. }) => {
                joining.refused(Some(refusal), now);
            }
            _ => {}
        }
    }

    fn peer_says(&mut self, path: Path, packet: BytesMut, now: Instant) {
        if wire::is_quic(&packet) {
            let guest = match &self.role {
                Role::Host { side, .. } => side.guest_on(path),
                Role::Guest { side, .. } => side.trusts(path).then(|| side.id()),
            };
            if let Some(guest) = guest {
                self.quic_packet(guest, packet, now);
            }
            return;
        }
        let Some(packet) = Packet::decode(&packet) else {
            return;
        };
        let answer = match &mut self.role {
            Role::Host { side, opened, .. } => side.handle(path, packet, &opened.secret, now),
            Role::Guest { side, .. } => side.handle(path, packet, now),
        };
        if let Some(answer) = answer {
            self.send(path, &answer);
        }
    }

    fn quic_packet(&mut self, guest: GuestId, packet: BytesMut, now: Instant) {
        let mut answer = Vec::new();
        let event = self
            .quic
            .handle(now, made_up(guest), None, None, packet, &mut answer);
        match event {
            Some(DatagramEvent::ConnectionEvent(handle, event)) => {
                if let Some(live) = self.connections.get_mut(&handle) {
                    live.quic.handle_event(event);
                }
            }
            Some(DatagramEvent::NewConnection(incoming)) => {
                let Role::Host { side, config, .. } = &mut self.role else {
                    self.quic.ignore(incoming);
                    return;
                };
                let gate = Arc::new(Gate::default());
                let (true, Ok(transport)) =
                    (side.awaits(guest), transport(gate.clone(), DOOR_WINDOW))
                else {
                    self.quic.ignore(incoming);
                    return;
                };
                let mut config = config.clone();
                config.transport_config(transport);
                let config = Some(Arc::new(config));
                match self.quic.accept(incoming, now, &mut answer, config) {
                    Ok((handle, quic)) => {
                        side.connected(guest, handle);
                        self.connections
                            .insert(handle, Live::new(quic, gate, guest, now));
                    }
                    Err(error) => {
                        if let Some(response) = error.response {
                            let packet = answer.get(..response.size).unwrap_or_default();
                            self.send_routed(guest, packet, now);
                        }
                    }
                }
            }
            Some(DatagramEvent::Response(response)) => {
                let packet = answer.get(..response.size).unwrap_or_default();
                self.send_routed(guest, packet, now);
            }
            None => {}
        }
    }

    // What time brings.

    fn look_after(&mut self, now: Instant) {
        self.look_at_addresses(now);
        self.look_after_relay(now);
        let packets = match &mut self.role {
            Role::Host {
                side,
                opened,
                mapping,
                router,
                ..
            } => {
                let packets = side.tick(now);
                let relay = self.link.as_ref().map(|link| link.state(now));
                // Before the addresses are looked at again nothing newer is said of the router.
                let external = mapping.as_ref().and_then(nat::Mapping::external);
                let known = external.is_none_or(|external| self.addresses.contains(&external));
                opened.note(relay, &self.addresses);
                if known {
                    *lock(router) = Router {
                        searching: mapping.as_ref().is_some_and(nat::Mapping::searching),
                        mapped: external.is_some(),
                        trouble: mapping.as_ref().and_then(nat::Mapping::trouble),
                    };
                }
                packets
            }
            Role::Guest { side, .. } => side.tick(now),
        };
        for (path, packet) in packets {
            self.send(path, &packet);
        }
        self.begin(now);
    }

    fn look_at_addresses(&mut self, now: Instant) {
        if !self.direct {
            return;
        }
        let external = self.role.mapping().and_then(nat::Mapping::external);
        let mapped = external.is_none_or(|external| self.addresses.contains(&external));
        let fresh = self
            .looked
            .is_some_and(|looked| now.saturating_duration_since(looked) < LOST);
        if fresh && mapped {
            return;
        }
        self.looked = Some(now);
        let port = self.sockets.port();
        let mut addresses: Vec<SocketAddr> = external.into_iter().collect();
        for ip in nat::lan_addresses() {
            let address = SocketAddr::new(ip.to_canonical(), port);
            if (address.is_ipv4() || self.sockets.has_v6())
                && sockets::possible(address)
                && !addresses.contains(&address)
            {
                addresses.push(address);
            }
        }
        if addresses.is_empty() && (self.relay.is_none() || self.meeting) {
            // Without any network, two clients on this computer can still meet.
            addresses.push((std::net::Ipv4Addr::LOCALHOST, port).into());
        }
        // One place is left for the address the relay sees.
        addresses.truncate(wire::MAX_ADDRESSES - 1);
        if addresses != self.addresses {
            self.addresses = addresses;
            if let Some(link) = &mut self.link {
                link.hurry(now);
            }
        }
    }

    fn look_after_relay(&mut self, now: Instant) {
        let (Some(link), Some(name)) = (&mut self.link, &self.relay) else {
            return;
        };
        let quiet = match &self.role {
            Role::Host { side, opened, .. } => {
                if opened.take_renewed() {
                    link.ask_now(now);
                }
                side.relay_quiet(now)
            }
            Role::Guest { side, .. } if self.meeting && side.arrived(now) => {
                // There already. Should the way be lost, it is asked for again within a second.
                link.rest(now + Duration::from_secs(1));
                return;
            }
            Role::Guest { side, .. } => side.relay_quiet(now),
        };
        if quiet {
            link.hurry(now);
        }
        // Its address may have changed, or the network come back.
        let missing = link.address().is_none() || link.silent(now) > LOST;
        if missing
            && self
                .lookup
                .is_none_or(|last| now.saturating_duration_since(last) > LOST)
        {
            self.lookup = Some(now);
            crate::endpoint::look_up(name.clone(), self.waker.events.clone());
        }
        if let Some(packet) = link.tick(now)
            && let Some(relay) = link.address()
        {
            self.sockets.send(&packet, relay);
        }
    }

    /// Begins the guest's connection once there is a way to the host.
    fn begin(&mut self, now: Instant) {
        let Role::Guest {
            side,
            joining,
            config,
            ..
        } = &mut self.role
        else {
            return;
        };
        if side.route(now).path.is_none() {
            return;
        }
        let Some((config, gate)) = config.take() else {
            return;
        };
        joining.stage(Stage::Securing);
        match self
            .quic
            .connect(now, config, made_up(side.id()), "oxide-p2p")
        {
            Ok((handle, quic)) => {
                let live = Live::new(quic, gate, side.id(), now);
                self.connections.insert(handle, live);
            }
            Err(_) => joining.fail("The connection could not be begun"),
        }
    }

    // Connections.

    fn drive(&mut self, handle: ConnectionHandle, now: Instant) {
        let Some(mut live) = self.connections.remove(&handle) else {
            return;
        };
        if live
            .quic
            .poll_timeout()
            .is_some_and(|timeout| timeout <= now)
        {
            live.quic.handle_timeout(now);
        }
        while let Some(event) = live.quic.poll() {
            self.quic_event(&mut live, event, now);
        }
        if !live.ended {
            self.admit(&mut live, now);
            live.pump();
            self.end_if_asked(&mut live, now);
        }
        let drained = self.quic_endpoint_events(handle, &mut live);
        self.transmit(&mut live, now);
        // Sending may have let go of streams.
        let drained = drained | self.quic_endpoint_events(handle, &mut live);
        if let (Some(peer), Some(path)) = (&live.peer, live.route) {
            let largest = live.quic.datagrams().max_size().unwrap_or(0);
            peer.note(matches!(path, Path::Relay(_)), live.quic.rtt(), largest);
        }
        if !drained {
            self.connections.insert(handle, live);
            return;
        }
        live.over("The connection was lost");
        if let Role::Host { side, .. } = &mut self.role
            && let Some(channel) = side.remove(live.guest)
        {
            self.say_bye(channel);
        }
    }

    fn quic_endpoint_events(&mut self, handle: ConnectionHandle, live: &mut Live) -> bool {
        let mut drained = false;
        while let Some(event) = live.quic.poll_endpoint_events() {
            drained |= event.is_drained();
            if let Some(event) = self.quic.handle_event(handle, event) {
                live.quic.handle_event(event);
            }
        }
        drained
    }

    fn transmit(&mut self, live: &mut Live, now: Instant) {
        let route = self.role.route(live.guest, now);
        if route.path.is_some() && route.path != live.route {
            if live.route.is_some() && !live.ended {
                // Finds out at once what got lost on the old path, instead of when a timer that
                // has grown long in the silence runs out.
                live.quic.ping();
                live.gate.set_open(true);
            }
            live.route = route.path;
        }
        let streams = live.quic.stats().frame_tx.stream;
        self.transmit_batch(live, route, now);
        if live.quic.stats().frame_tx.stream != streams {
            live.gate.sent();
        }
    }

    fn transmit_batch(&mut self, live: &mut Live, route: Route, now: Instant) {
        let mut buffer = Vec::with_capacity(MAX_PACKET);
        for _ in 0..BATCH {
            buffer.clear();
            let Some(transmit) = live.quic.poll_transmit(now, 1, &mut buffer) else {
                return;
            };
            if !live.ended {
                live.gate.set_open(false);
            }
            let packet = buffer.get(..transmit.size).unwrap_or_default();
            for path in [route.path, route.also].into_iter().flatten() {
                self.send(path, packet);
            }
            if live.ended && live.closing.take().is_some() {
                for path in [route.path, route.also].into_iter().flatten() {
                    self.goodbyes.push(Goodbye {
                        path,
                        packet: packet.to_vec(),
                        said: now,
                        times: 0,
                    });
                }
            }
        }
        self.more = true;
    }

    fn quic_event(&mut self, live: &mut Live, event: QuicEvent, now: Instant) {
        match event {
            QuicEvent::Connected => self.secured(live, now),
            QuicEvent::ConnectionLost { reason } => {
                let reason = self.explain(reason);
                // What came before the end is still for the caller.
                live.pump();
                live.over(&reason);
                if let Role::Guest { joining, .. } = &self.role {
                    joining.fail(&reason);
                }
            }
            QuicEvent::Stream(StreamEvent::Opened { dir: Dir::Bi }) => {
                while let Some(id) = live.quic.streams().accept(Dir::Bi) {
                    if id == admission_stream() {
                        continue;
                    }
                    live.pumps.push(Pump {
                        id,
                        kind: None,
                        incoming: Pipe::new(Some(self.waker.clone())),
                        outgoing: Pipe::new(Some(self.waker.clone())),
                        sent: false,
                        received: false,
                    });
                }
            }
            // Everything else is looked at each round anyway.
            _ => {}
        }
    }

    /// The handshake is done: both keys are proven. The guest now proves the invite.
    fn secured(&mut self, live: &mut Live, now: Instant) {
        let key = match &self.role {
            Role::Host { .. } => tls::peer_key(live.quic.crypto_session()),
            // Checked in the handshake.
            Role::Guest { host, .. } => Some(*host),
        };
        let Some(key) = key else {
            self.refuse(live, "No key was proven", now);
            return;
        };
        live.since = now;
        live.peer = Some(Shared::new(key, self.waker.clone()));
        if let Role::Guest { side, .. } = &self.role {
            let proof = live
                .exported()
                .map(|exported| side.secret().admission(&exported));
            let stream = live.quic.streams().open(Dir::Bi);
            let sent = proof.zip(stream).is_some_and(|(proof, stream)| {
                let mut stream = live.quic.send_stream(stream);
                stream.write(&proof) == Ok(proof.len()) && stream.finish().is_ok()
            });
            if !sent {
                self.refuse(live, "The invite could not be shown", now);
            }
        }
    }

    /// Goes on with the proof of the invite, until both sides know that the guest is in.
    fn admit(&mut self, live: &mut Live, now: Instant) {
        let Some(peer) = live.peer.clone() else {
            // The handshake: QUIC itself would wait for as long as anything comes.
            if now.saturating_duration_since(live.since) > ADMISSION {
                self.refuse(live, "The connection took too long", now);
            }
            return;
        };
        let Admission::Waiting { got } = &mut live.admission else {
            return;
        };
        if let Ok(mut chunks) = live.quic.recv_stream(admission_stream()).read(true) {
            while let Ok(Some(chunk)) = chunks.next(33 - got.len().min(32)) {
                got.extend_from_slice(&chunk.bytes);
                if got.len() > 32 {
                    break;
                }
            }
            let _ = chunks.finalize();
        }
        match &self.role {
            Role::Host { opened, .. } => {
                if got.len() < 32 {
                    if now.saturating_duration_since(live.since) > ADMISSION {
                        self.refuse(live, "The connection took too long", now);
                    }
                    return;
                }
                let got = std::mem::take(got);
                // The secret of now, not the one it first came with: an old invite must not
                // get in after a renewal because its guest was already at the door.
                let secret = opened.secret();
                let right = live
                    .exported()
                    .is_some_and(|exported| same(&got, &secret.admission(&exported)));
                if !right {
                    self.refuse(live, "The invite is no longer valid", now);
                    return;
                }
                let others = self.connections.values().filter_map(Live::admitted);
                let mut count = 0;
                for other in others.filter(|other| other.closed().is_none()) {
                    if other.key() == peer.key() {
                        // A player who lost the connection and is back before we noticed.
                        other.close("You joined again from elsewhere", true);
                    } else {
                        count += 1;
                    }
                }
                if count >= opened.max_peers {
                    self.refuse(live, "The world is full", now);
                    return;
                }
                let mut stream = live.quic.send_stream(admission_stream());
                if stream.write(&[1]) != Ok(1) || stream.finish().is_err() {
                    self.refuse(live, "The connection was lost", now);
                    return;
                }
                live.admission = Admission::Done;
                live.quic
                    .set_receive_window(VarInt::from_u32(RECEIVE_WINDOW));
                live.note_path(self.role.route(live.guest, now));
                opened.arrived(peer);
            }
            Role::Guest { joining, .. } => {
                if now.saturating_duration_since(live.since) > ADMISSION {
                    self.refuse(live, "The connection took too long", now);
                } else if got.first() == Some(&1) {
                    live.admission = Admission::Done;
                    live.note_path(self.role.route(live.guest, now));
                    joining.joined(peer);
                }
            }
        }
    }

    /// Closes the connection when this side wants that, once what was written has been sent.
    fn end_if_asked(&mut self, live: &mut Live, now: Instant) {
        let Some(reason) = live.peer.as_ref().and_then(|peer| peer.to_tell()) else {
            return;
        };
        for pump in &live.pumps {
            pump.incoming.fail(&reason);
            pump.outgoing.fail(&reason);
        }
        let since = *live.closing.get_or_insert(now);
        // Whatever QUIC has not delivered when the goodbye is said is lost.
        self.transmit(live, now);
        let waits = live.gate.under_way() || live.pumps.iter().any(|pump| pump.outgoing.waits());
        if !waits || now.saturating_duration_since(since) >= LAST_WORDS {
            self.refuse(live, &reason, now);
        }
    }

    /// Closes a connection from this side, for whoever waits to join as well.
    fn refuse(&self, live: &mut Live, reason: &str, now: Instant) {
        live.refuse(reason, now);
        if let Role::Guest { joining, .. } = &self.role {
            joining.fail(reason);
        }
    }

    fn explain(&self, reason: ConnectionError) -> String {
        let stranger =
            matches!(&self.role, Role::Guest { stranger, .. } if stranger.load(Ordering::Acquire));
        match reason {
            _ if stranger => "Somebody else answered in place of the host of this invite".into(),
            ConnectionError::ApplicationClosed(close) => {
                crate::peer::clean_reason(&String::from_utf8_lossy(&close.reason))
            }
            ConnectionError::TimedOut | ConnectionError::Reset => "The connection was lost".into(),
            ConnectionError::VersionMismatch => {
                "The other side has a different version of Oxide".into()
            }
            _ => "The secure connection failed".into(),
        }
    }
}

impl Live {
    fn new(quic: Connection, gate: Arc<Gate>, guest: GuestId, now: Instant) -> Self {
        Self {
            quic,
            gate,
            guest,
            peer: None,
            admission: Admission::Waiting { got: Vec::new() },
            pumps: Vec::new(),
            route: None,
            since: now,
            closing: None,
            ended: false,
        }
    }

    fn admitted(&self) -> Option<&Arc<Shared>> {
        match self.admission {
            Admission::Done => self.peer.as_ref(),
            Admission::Waiting { .. } => None,
        }
    }

    /// Before the caller gets the peer, so that what it asks of it is already so.
    fn note_path(&mut self, route: Route) {
        if let Some(peer) = &self.peer {
            let relayed = matches!(route.path, Some(Path::Relay(_)));
            let largest = self.quic.datagrams().max_size().unwrap_or(0);
            peer.note(relayed, self.quic.rtt(), largest);
        }
    }

    /// A secret of this very connection, which only its two ends can know.
    fn exported(&self) -> Option<[u8; 32]> {
        let mut exported = [0; 32];
        self.quic
            .crypto_session()
            .export_keying_material(&mut exported, b"oxide-p2p admission", b"")
            .ok()?;
        Some(exported)
    }

    /// Closes the connection and says why.
    fn refuse(&mut self, reason: &str, now: Instant) {
        if self.ended {
            return;
        }
        let reason = crate::peer::clean_reason(reason);
        self.quic.close(
            now,
            VarInt::from_u32(0),
            Bytes::copy_from_slice(reason.as_bytes()),
        );
        self.closing.get_or_insert(now);
        self.gate.set_open(true);
        self.over(&reason);
    }

    /// The connection has ended: whoever waits for something of it is told.
    fn over(&mut self, reason: &str) {
        self.ended = true;
        let mut reason = reason.to_owned();
        if let Some(peer) = &self.peer {
            peer.close(&reason, false);
            reason = peer.closed().unwrap_or(reason);
            for pipes in peer.take_opening() {
                pipes.incoming.fail(&reason);
                pipes.outgoing.fail(&reason);
            }
        }
        for pump in self.pumps.drain(..) {
            pump.incoming.fail(&reason);
            pump.outgoing.fail(&reason);
        }
    }

    /// Moves what can be moved between the callers and QUIC.
    fn pump(&mut self) {
        let Some(peer) = self.admitted().cloned() else {
            return;
        };
        let mut opening = peer.take_opening().into_iter();
        while let Some(pipes) = opening.next() {
            let Some(id) = self.quic.streams().open(Dir::Bi) else {
                // The other side has as many as it takes; they wait for one to end.
                peer.put_back_opening(std::iter::once(pipes).chain(opening).collect());
                break;
            };
            // Unlimited data flow has only begun, so the one byte always fits.
            let _ = self.quic.send_stream(id).write(&[pipes.kind]);
            self.prioritise(id, pipes.kind);
            self.pumps.push(Pump {
                id,
                kind: Some(pipes.kind),
                incoming: pipes.incoming,
                outgoing: pipes.outgoing,
                sent: false,
                received: false,
            });
        }
        let mut pumps = std::mem::take(&mut self.pumps);
        pumps.retain_mut(|pump| {
            if pump.kind.is_none() && !(peer.takes_streams() && self.meet(pump, &peer)) {
                return !pump.received;
            }
            self.send(pump);
            self.receive(pump);
            !(pump.sent && pump.received)
        });
        self.pumps = pumps;
        for datagram in peer.take_datagrams() {
            // Too large only if the path shrank since; it is lost, as datagrams may be.
            let _ = self.quic.datagrams().send(datagram.into(), true);
        }
        while let Some(datagram) = self.quic.datagrams().recv() {
            peer.put_datagram(datagram.into());
        }
    }

    /// Lower kinds go first.
    fn prioritise(&mut self, id: StreamId, kind: u8) {
        let _ = self.quic.send_stream(id).set_priority(-i32::from(kind));
    }

    /// Reads a new stream's kind and hands the stream to the caller; false if it is not there.
    fn meet(&mut self, pump: &mut Pump, peer: &Shared) -> bool {
        let mut first = None;
        let mut ended = true;
        if let Ok(mut chunks) = self.quic.recv_stream(pump.id).read(true) {
            match chunks.next(1) {
                Ok(Some(chunk)) => first = chunk.bytes.first().copied(),
                Ok(None) | Err(quinn_proto::ReadError::Reset(_)) => {}
                Err(quinn_proto::ReadError::Blocked) => ended = false,
            }
            let _ = chunks.finalize();
        }
        let Some(kind) = first else {
            if ended {
                // A stream of nothing.
                let _ = self.quic.send_stream(pump.id).reset(VarInt::from_u32(0));
                pump.received = true;
            }
            return false;
        };
        pump.kind = Some(kind);
        self.prioritise(pump.id, kind);
        peer.opened_there(kind, pump.incoming.clone(), pump.outgoing.clone());
        true
    }

    fn send(&mut self, pump: &mut Pump) {
        if pump.sent {
            return;
        }
        let mut stream = self.quic.send_stream(pump.id);
        match pump.outgoing.drain(|bytes| match stream.write(bytes) {
            Err(WriteError::Blocked) => Ok(0),
            result => result,
        }) {
            Ok(false) => {}
            Ok(true) => {
                // Refused if the other side has just said that it reads no more. That must be
                // answered with a reset, or the stream counts as open for good.
                if stream.finish().is_err() {
                    let _ = stream.reset(VarInt::from_u32(0));
                }
                pump.sent = true;
            }
            Err(_) => {
                // The other side reads no more.
                let _ = stream.reset(VarInt::from_u32(0));
                pump.outgoing.stop_reading();
                pump.sent = true;
            }
        }
        // A stream with nothing to send hears here that the other side reads no more.
        if !pump.sent && !matches!(self.quic.send_stream(pump.id).stopped(), Ok(None)) {
            let _ = self.quic.send_stream(pump.id).reset(VarInt::from_u32(0));
            pump.outgoing.stop_reading();
            pump.sent = true;
        }
    }

    fn receive(&mut self, pump: &mut Pump) {
        if pump.received {
            return;
        }
        let mut stream = self.quic.recv_stream(pump.id);
        let mut end = None;
        let Ok(mut chunks) = stream.read(true) else {
            pump.incoming.finish();
            pump.received = true;
            return;
        };
        let read = pump.incoming.fill(|space| match chunks.next(space) {
            Ok(Some(chunk)) => Some(chunk.bytes),
            Ok(None) => {
                end = Some(true);
                None
            }
            Err(quinn_proto::ReadError::Reset(_)) => {
                end = Some(false);
                None
            }
            Err(quinn_proto::ReadError::Blocked) => None,
        });
        let _ = chunks.finalize();
        match end {
            Some(true) => pump.incoming.finish(),
            Some(false) => pump.incoming.fail("The other side gave up on this"),
            None if !read => {
                let _ = self.quic.recv_stream(pump.id).stop(VarInt::from_u32(0));
            }
            None => return,
        }
        pump.received = true;
    }
}

/// The guest's first stream, on which it proves the invite and is told that it is in.
fn admission_stream() -> StreamId {
    StreamId::new(quinn_proto::Side::Client, Dir::Bi, 0)
}

/// Whether a refusal by the relay is worth waiting out: the host may be just coming back.
pub(crate) fn may_pass(refusal: Refusal) -> bool {
    matches!(refusal, Refusal::NoRoom | Refusal::Limited)
}
