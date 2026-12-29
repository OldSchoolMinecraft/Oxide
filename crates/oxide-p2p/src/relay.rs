//! The relay: a meeting point on the internet for players who cannot, or do not want to, reach
//! each other directly.
//!
//! A host keeps a room here, named after its key; guests join it and each gets a channel. The
//! relay passes packets on between a channel's two ends and sees nothing but encrypted QUIC in
//! them. It tells the two of each other's addresses only if both asked for that.
//!
//! With [`Limits::introduce_only`] it is a meeting point alone: it tells the two of each other, by
//! which both send at once and so open their routers to one another, and passes nothing on.
//!
//! One thread and one socket serve everything. Nothing is kept about an address before it has
//! sent back a cookie, so made-up senders cost nothing, and every map has a limit.

use crate::{
    identity::PublicKey,
    secret::{Cookies, join_token, random, same},
    sockets,
    wire::{
        self, GuestId, Join, MAX_ADDRESSES, MAX_PACKET, Packet, Path, Refusal, Register, RoomId,
        Tag,
    },
};
use anyhow::{Context, Result};
use ring::{digest, signature};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The port a relay is at unless told otherwise.
pub const DEFAULT_PORT: u16 = 25571;

/// Requests an address may make at once, and per second in the long run.
const BURST: f64 = 40.0;
const REQUESTS: f64 = 10.0;
/// Addresses whose requests are counted.
const MAX_COUNTED: usize = 16_384;
const SWEEP: Duration = Duration::from_secs(1);

/// What a relay takes on.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Rooms in all.
    pub rooms: usize,
    /// Rooms from one IP address (one /64 network with IPv6).
    pub rooms_per_ip: usize,
    /// Guests in one room.
    pub channels_per_room: usize,
    /// Bytes a second through one channel, both ways together.
    pub bytes_per_second: u32,
    /// A room or channel not refreshed for this long is gone. Clients refresh every 15 seconds.
    pub idle: Duration,
    /// Only tell the two ends of each other and pass nothing on between them: they meet if their
    /// routers let them, and no game's traffic ever comes here.
    pub introduce_only: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            rooms: 1024,
            rooms_per_ip: 4,
            channels_per_room: 16,
            bytes_per_second: 4 * 1024 * 1024,
            idle: Duration::from_secs(60),
            introduce_only: false,
        }
    }
}

/// The room of the host with this key.
pub(crate) fn room_id(host: &PublicKey) -> RoomId {
    let mut room = [0; 16];
    room.copy_from_slice(&digest::digest(&digest::SHA256, &host.0).as_ref()[..16]);
    room
}

struct Room {
    host: SocketAddr,
    /// Follows from the host's current secret; guests prove that they have it.
    join_key: Tag,
    direct: bool,
    addresses: Vec<SocketAddr>,
    seen: Instant,
    channels: Vec<u32>,
}

struct Channel {
    room: RoomId,
    guest: GuestId,
    address: SocketAddr,
    /// The one it joined with: renewing the invite does not throw out who is in.
    join_key: Tag,
    seen: Instant,
    budget: Budget,
}

/// Something that refills with time.
struct Budget {
    left: f64,
    since: Instant,
}

impl Budget {
    fn take(&mut self, amount: f64, rate: f64, most: f64, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.since).as_secs_f64();
        self.left = (self.left + passed * rate).min(most);
        self.since = now;
        let enough = self.left >= amount;
        if enough {
            self.left -= amount;
        }
        enough
    }
}

/// A relay that has its port and is ready to [`run`](Self::run).
pub struct Relay {
    socket: UdpSocket,
    /// The socket is an IPv6 one that carries IPv4 as well.
    mapped: bool,
    limits: Limits,
    cookies: Cookies,
    rooms: HashMap<RoomId, Room>,
    channels: HashMap<u32, Channel>,
    requests: HashMap<IpAddr, Budget>,
    swept: Instant,
}

impl Relay {
    /// `address` `None` is every address of this computer, IPv4 and IPv6.
    pub fn bind(address: Option<IpAddr>, port: u16, limits: Limits) -> Result<Self> {
        let (socket, mapped) = match address {
            Some(address) => (UdpSocket::bind((address, port)), false),
            None => sockets::bind_both(port),
        };
        let socket = socket.with_context(|| format!("could not open UDP port {port}"))?;
        // Seldom enough to cost nothing, often enough to end soon and to sweep.
        socket.set_read_timeout(Some(Duration::from_millis(500)))?;
        Ok(Self {
            socket,
            mapped,
            limits,
            cookies: Cookies::new(),
            rooms: HashMap::new(),
            channels: HashMap::new(),
            requests: HashMap::new(),
            swept: Instant::now(),
        })
    }

    pub fn port(&self) -> Result<u16> {
        Ok(self.socket.local_addr()?.port())
    }

    /// Serves until `stop` is set, which it notices within half a second.
    pub fn run(&mut self, stop: &AtomicBool) {
        let mut buffer = [0; MAX_PACKET + 1];
        let mut errors = 0;
        while !stop.load(Ordering::Relaxed) {
            let received = self.socket.recv_from(&mut buffer);
            let now = Instant::now();
            match received {
                Ok((length @ 1..=MAX_PACKET, from)) => {
                    errors = 0;
                    self.handle(&buffer[..length], sockets::plain(from), now);
                }
                Ok(_) => errors = 0,
                Err(error) if sockets::passing(&error) => {}
                Err(_) => {
                    errors += 1;
                    if errors > 16 {
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
            if now.saturating_duration_since(self.swept) >= SWEEP {
                self.sweep(now);
            }
        }
    }

    /// Runs it on a thread of its own until the result is dropped.
    pub fn spawn(mut self) -> Result<RunningRelay> {
        let port = self.port()?;
        let stop = Arc::new(AtomicBool::new(false));
        let theirs = stop.clone();
        let thread = thread::Builder::new()
            .name("p2p-relay".into())
            .spawn(move || self.run(&theirs))?;
        Ok(RunningRelay {
            port,
            stop,
            thread: Some(thread),
        })
    }

    /// Open rooms and channels, for whoever runs it to see.
    pub fn load(&self) -> (usize, usize) {
        (self.rooms.len(), self.channels.len())
    }

    fn send(&self, packet: &[u8], to: SocketAddr) {
        let to = match to.ip() {
            IpAddr::V4(ip) if self.mapped => SocketAddr::new(ip.to_ipv6_mapped().into(), to.port()),
            _ => to,
        };
        // Lost like any other packet, if it cannot be sent.
        let _ = self.socket.send_to(packet, to);
    }

    fn handle(&mut self, bytes: &[u8], from: SocketAddr, now: Instant) {
        // Port 0 cannot be answered.
        if from.port() == 0 {
            return;
        }
        match Packet::decode(bytes) {
            Some(Packet::Data { .. }) if self.limits.introduce_only => {}
            Some(Packet::Data { channel, packet }) => {
                self.pass_on(bytes, channel, packet.len(), from, now);
            }
            Some(Packet::Hello { nonce }) => {
                let cookie = self.cookies.make(Path::Direct(from), &[]);
                self.send(&Packet::Challenge { nonce, cookie }.encode(), from);
            }
            Some(Packet::Register(register)) => {
                if self.may_ask(&register.cookie, from, now) {
                    self.register(&register, from, now);
                }
            }
            Some(Packet::Join(join)) => {
                if self.may_ask(&join.cookie, from, now) {
                    self.join(&join, from, now);
                }
            }
            Some(Packet::Bye {
                cookie,
                room,
                channel,
            }) if self.cookies.check(&cookie, Path::Direct(from), &[]) => {
                // Always heard, however much was asked before: it only frees what is taken, and
                // is not said again.
                self.bye(room, channel, from);
            }
            _ => {}
        }
    }

    fn pass_on(
        &mut self,
        bytes: &[u8],
        number: u32,
        length: usize,
        from: SocketAddr,
        now: Instant,
    ) {
        let way = self.channels.get_mut(&number).and_then(|channel| {
            let host = self.rooms.get(&channel.room)?.host;
            if from == channel.address {
                channel.seen = now;
                Some((channel, host))
            } else if from == host {
                let guest = channel.address;
                Some((channel, guest))
            } else {
                None
            }
        });
        let Some((channel, to)) = way else {
            // So that a relay that was started anew is noticed. Smaller than what was sent.
            if length > 0 {
                self.send(&Packet::NoChannel { channel: number }.encode(), from);
            }
            return;
        };
        let rate = f64::from(self.limits.bytes_per_second);
        // Half a second's worth at once: QUIC sends in bursts.
        let most = (rate / 2.0).max(64.0 * 1024.0);
        if channel.budget.take(bytes.len() as f64, rate, most, now) {
            self.send(bytes, to);
        }
    }

    /// Whether the sender is really at its address and has not asked too much lately.
    fn may_ask(&mut self, cookie: &Tag, from: SocketAddr, now: Instant) -> bool {
        if !self.cookies.check(cookie, Path::Direct(from), &[]) {
            return false;
        }
        let ip = network(from.ip());
        if self.requests.len() >= MAX_COUNTED && !self.requests.contains_key(&ip) {
            return false;
        }
        self.requests
            .entry(ip)
            .or_insert(Budget {
                left: BURST,
                since: now,
            })
            .take(1.0, REQUESTS, BURST, now)
    }

    fn refuse(&self, cookie: Tag, refusal: Refusal, to: SocketAddr) {
        self.send(&Packet::Error { cookie, refusal }.encode(), to);
    }

    fn register(&mut self, register: &Register<'_>, from: SocketAddr, now: Instant) {
        let key = signature::UnparsedPublicKey::new(&signature::ED25519, register.key);
        // The cookie is part of what is signed, so this is no old request, nor one from elsewhere.
        if key
            .verify(&wire::signed(register.body), &register.signature)
            .is_err()
        {
            return;
        }
        let id = room_id(&PublicKey(register.key));
        let ip = network(from.ip());
        let moved = self
            .rooms
            .get(&id)
            .is_none_or(|room| network(room.host.ip()) != ip);
        if moved {
            let here = self
                .rooms
                .iter()
                .filter(|(other, room)| **other != id && network(room.host.ip()) == ip);
            let full = !self.rooms.contains_key(&id) && self.rooms.len() >= self.limits.rooms;
            if full || here.count() >= self.limits.rooms_per_ip {
                self.refuse(register.cookie, Refusal::Limited, from);
                return;
            }
        }
        let room = self.rooms.entry(id).or_insert_with(|| Room {
            host: from,
            join_key: register.join_key,
            direct: false,
            addresses: Vec::new(),
            seen: now,
            channels: Vec::new(),
        });
        room.host = from;
        room.join_key = register.join_key;
        room.direct = register.direct;
        room.addresses = known(register.direct, &register.addresses, from);
        room.seen = now;
        let cookie = register.cookie;
        self.send(&Packet::Registered { cookie }.encode(), from);
    }

    fn join(&mut self, join: &Join, from: SocketAddr, now: Instant) {
        let cookie = join.cookie;
        let Some(room) = self.rooms.get_mut(&join.room) else {
            self.refuse(cookie, Refusal::NoRoom, from);
            return;
        };
        let before = room.channels.iter().copied().find(|number| {
            self.channels
                .get(number)
                .is_some_and(|channel| channel.guest == join.guest)
        });
        let join_key = before
            .and_then(|number| self.channels.get(&number))
            .map_or(room.join_key, |channel| channel.join_key);
        // The same answer as for no room: nobody without the invite learns that there is one.
        if from == room.host || !same(&join.token, &join_token(&join_key, &cookie, join.guest)) {
            self.refuse(cookie, Refusal::NoRoom, from);
            return;
        }
        let number = match before {
            Some(number) => number,
            None if room.channels.len() >= self.limits.channels_per_room => {
                self.refuse(cookie, Refusal::RoomFull, from);
                return;
            }
            None => {
                let number = loop {
                    let number = u32::from_be_bytes(random());
                    if number != 0 && !self.channels.contains_key(&number) {
                        break number;
                    }
                };
                room.channels.push(number);
                number
            }
        };
        let channel = self.channels.entry(number).or_insert_with(|| Channel {
            room: join.room,
            guest: join.guest,
            address: from,
            join_key,
            seen: now,
            budget: Budget {
                left: f64::from(self.limits.bytes_per_second) / 2.0,
                since: now,
            },
        });
        channel.address = from;
        channel.seen = now;
        let (hosts, guests) = if room.direct && join.direct {
            (room.addresses.clone(), known(true, &join.addresses, from))
        } else {
            (Vec::new(), Vec::new())
        };
        let host = room.host;
        let joined = Packet::Joined {
            cookie,
            channel: number,
            addresses: hosts,
        };
        let guest = Packet::Guest {
            channel: number,
            guest: join.guest,
            addresses: guests,
        };
        self.send(&joined.encode(), from);
        self.send(&guest.encode(), host);
    }

    fn bye(&mut self, id: RoomId, number: u32, from: SocketAddr) {
        let Some(room) = self.rooms.get_mut(&id) else {
            return;
        };
        let is_host = room.host == from;
        if number == 0 && is_host {
            self.close_room(id);
            return;
        }
        // A guest names no channel: it has only the one.
        let left = room.channels.iter().copied().find(|other| {
            let channel = self.channels.get(other);
            (is_host && *other == number) || channel.is_some_and(|channel| channel.address == from)
        });
        if let Some(left) = left {
            room.channels.retain(|other| *other != left);
            self.channels.remove(&left);
        }
    }

    fn close_room(&mut self, id: RoomId) {
        for number in self
            .rooms
            .remove(&id)
            .map(|room| room.channels)
            .unwrap_or_default()
        {
            self.channels.remove(&number);
        }
    }

    /// Forgets what is no longer used.
    fn sweep(&mut self, now: Instant) {
        self.swept = now;
        let idle = self.limits.idle;
        let old = |seen: Instant| now.saturating_duration_since(seen) > idle;
        let gone: Vec<RoomId> = self
            .rooms
            .iter()
            .filter(|(_, room)| old(room.seen))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.close_room(id);
        }
        self.channels.retain(|number, channel| {
            let keep = !old(channel.seen);
            if !keep && let Some(room) = self.rooms.get_mut(&channel.room) {
                room.channels.retain(|other| other != number);
            }
            keep
        });
        // Full again by then, so as good as never counted.
        let refilled = Duration::from_secs_f64(BURST / REQUESTS);
        self.requests
            .retain(|_, budget| now.saturating_duration_since(budget.since) < refilled);
    }
}

/// A relay on a thread of its own; dropping it ends it.
pub struct RunningRelay {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RunningRelay {
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for RunningRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Any packet wakes it; without one it ends a little later.
        if let Ok(socket) = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)) {
            let _ = socket.send_to(&[0], (Ipv4Addr::LOCALHOST, self.port));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The addresses to tell the other side: the one seen here first, then those it named.
fn known(direct: bool, named: &[SocketAddr], seen: SocketAddr) -> Vec<SocketAddr> {
    if !direct {
        return Vec::new();
    }
    let mut addresses = vec![seen];
    for address in named {
        if sockets::possible(*address) && !addresses.contains(address) {
            addresses.push(*address);
        }
    }
    addresses.truncate(MAX_ADDRESSES);
    addresses
}

/// What counts as one address: with IPv6 everybody has a whole /64 of them.
fn network(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(ip) => {
            let bits = u128::from(ip) & !u128::from(u64::MAX);
            Ipv6Addr::from(bits).into()
        }
    }
}
