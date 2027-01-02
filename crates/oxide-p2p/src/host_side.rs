//! The host's view of the ways to its guests.
//!
//! An address or a relay channel becomes a way to a guest only by the three-way probe, which
//! shows both that the guest has the invite and that it receives there. Until then the host
//! answers nothing but a right probe, and with less than it was sent.

use crate::{
    lock,
    secret::{Cookies, Secret, same},
    sockets,
    wire::{GuestId, Packet, Path, Tag},
};
use quinn_proto::ConnectionHandle;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

/// A direct path is dead when the guest has not probed it for this long.
pub(crate) const DEAD: Duration = Duration::from_secs(3);
/// And in doubt after this, when packets go by the relay as well: a probe a second and one
/// lost are not yet reason for it.
pub(crate) const DOUBT: Duration = Duration::from_millis(1600);
/// The relay path is probed every five seconds, and every second without an answer.
pub(crate) const RELAY_QUIET: Duration = Duration::from_secs(7);
/// Guests who have shown the invite but no connection yet.
const MAX_WAITING: usize = 32;
const WAITING: Duration = Duration::from_secs(10);
/// Opening the router's way out to a guest: this many packets to each address, this far apart.
const PUNCHES: u32 = 10;
const PUNCH_EVERY: Duration = Duration::from_millis(200);
const MAX_ANNOUNCED: usize = 64;

/// Where to send, and where to send the same as well.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Route {
    pub path: Option<Path>,
    pub also: Option<Path>,
}

struct Guest {
    /// The invite it came with, which may have been renewed since.
    secret: Secret,
    direct: Option<Used<SocketAddr>>,
    relay: Option<Used<u32>>,
    connection: Option<ConnectionHandle>,
    since: Instant,
    punching: Option<Punching>,
}

/// Packets to where a guest is said to be, to open the way for its probes.
struct Punching {
    to: Vec<SocketAddr>,
    left: u32,
    next: Instant,
}

struct Used<T> {
    to: T,
    sequence: u64,
    last: Instant,
}

pub(crate) struct HostSide {
    /// Guests in all, whether they get in or not.
    most: usize,
    guests: HashMap<GuestId, Guest>,
    by_path: HashMap<Path, GuestId>,
    cookies: Cookies,
    /// Guests the relay told of who have not shown the invite yet.
    announced: HashMap<u32, (GuestId, Vec<SocketAddr>, Instant)>,
    /// Guests the meeting server told of who have not reached us yet. It passes nothing on, so
    /// the way is opened on its word alone, which it gives for those with the invite.
    expected: HashMap<GuestId, Punching>,
}

impl HostSide {
    pub fn new(max_peers: usize) -> Self {
        Self {
            most: max_peers.saturating_add(MAX_WAITING),
            guests: HashMap::new(),
            by_path: HashMap::new(),
            cookies: Cookies::new(),
            announced: HashMap::new(),
            expected: HashMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.guests.is_empty() && self.expected.is_empty()
    }

    /// Which guest sends QUIC on this path.
    pub fn guest_on(&self, path: Path) -> Option<GuestId> {
        self.by_path.get(&path).copied()
    }

    /// Whether this guest may start a connection: one each.
    pub fn awaits(&self, guest: GuestId) -> bool {
        self.guests
            .get(&guest)
            .is_some_and(|guest| guest.connection.is_none())
    }

    pub fn connected(&mut self, guest: GuestId, connection: ConnectionHandle) {
        if let Some(guest) = self.guests.get_mut(&guest) {
            guest.connection = Some(connection);
        }
    }

    pub fn secret_of(&self, guest: GuestId) -> Option<Secret> {
        self.guests.get(&guest).map(|guest| guest.secret.clone())
    }

    /// Forgets a guest; gives its relay channel, to be closed.
    pub fn remove(&mut self, id: GuestId) -> Option<u32> {
        let guest = self.guests.remove(&id)?;
        self.by_path.retain(|_, owner| *owner != id);
        guest.relay.map(|relay| relay.to)
    }

    pub fn route(&self, guest: GuestId, now: Instant) -> Route {
        let Some(guest) = self.guests.get(&guest) else {
            return Route::default();
        };
        let relay = guest.relay.as_ref().map(|relay| Path::Relay(relay.to));
        let Some(direct) = &guest.direct else {
            return Route {
                path: relay,
                also: None,
            };
        };
        let quiet = now.saturating_duration_since(direct.last);
        let direct = Some(Path::Direct(direct.to));
        if quiet > DEAD && relay.is_some() {
            return Route {
                path: relay,
                also: None,
            };
        }
        Route {
            path: direct,
            also: relay.filter(|_| quiet > DOUBT),
        }
    }

    /// Whether a guest has stopped probing through the relay: the relay may no longer know where
    /// we are.
    pub fn relay_quiet(&self, now: Instant) -> bool {
        self.guests.values().any(|guest| {
            let relay = guest.relay.as_ref();
            relay.is_some_and(|relay| now.saturating_duration_since(relay.last) > RELAY_QUIET)
        })
    }

    /// The relay says that somebody joined.
    pub fn announce(
        &mut self,
        channel: u32,
        guest: GuestId,
        addresses: Vec<SocketAddr>,
        now: Instant,
    ) {
        if let Some(known) = self.guests.get_mut(&guest)
            && known
                .relay
                .as_ref()
                .is_some_and(|relay| relay.to == channel)
        {
            punch_at(&mut known.punching, addresses, now);
        } else if self.announced.len() < MAX_ANNOUNCED || self.announced.contains_key(&channel) {
            self.announced.insert(channel, (guest, addresses, now));
        }
    }

    /// The meeting server says that somebody with the invite is looking for us.
    pub fn expect(&mut self, id: GuestId, addresses: Vec<SocketAddr>, now: Instant) {
        if let Some(guest) = self.guests.get_mut(&id) {
            punch_at(&mut guest.punching, addresses, now);
        } else if self.expected.len() < MAX_ANNOUNCED || self.expected.contains_key(&id) {
            let mut punching = self.expected.remove(&id);
            punch_at(&mut punching, addresses, now);
            self.expected
                .extend(punching.map(|punching| (id, punching)));
        }
    }

    pub fn handle(
        &mut self,
        path: Path,
        packet: Packet<'_>,
        current: &Mutex<Secret>,
        now: Instant,
    ) -> Option<Vec<u8>> {
        match packet {
            Packet::Probe {
                guest,
                sequence,
                token,
            } => self.probed(path, guest, sequence, &token, current),
            Packet::ProbeUse {
                guest,
                sequence,
                cookie,
                tag,
            } => {
                self.used(path, guest, sequence, (&cookie, &tag), current, now);
                None
            }
            _ => None,
        }
    }

    fn secret_for(&self, guest: GuestId, current: &Mutex<Secret>) -> Secret {
        self.secret_of(guest)
            .unwrap_or_else(|| lock(current).clone())
    }

    fn probed(
        &self,
        path: Path,
        guest: GuestId,
        sequence: u64,
        token: &Tag,
        current: &Mutex<Secret>,
    ) -> Option<Vec<u8>> {
        let secret = self.secret_for(guest, current);
        if !same(token, &secret.probe(guest, sequence)) {
            return None;
        }
        let cookie = self.cookies.make(path, &about(guest, sequence));
        let known = self.guest_on(path) == Some(guest);
        let reply = Packet::ProbeReply {
            guest,
            sequence,
            cookie,
            known,
            tag: secret.reply(guest, sequence, &cookie, known),
        };
        Some(reply.encode())
    }

    fn used(
        &mut self,
        path: Path,
        id: GuestId,
        sequence: u64,
        (cookie, tag): (&Tag, &Tag),
        current: &Mutex<Secret>,
        now: Instant,
    ) {
        let secret = self.secret_for(id, current);
        if !self.cookies.check(cookie, path, &about(id, sequence))
            || !same(tag, &secret.use_path(id, sequence, cookie))
        {
            return;
        }
        if !self.guests.contains_key(&id) {
            let waiting = self
                .guests
                .values()
                .filter(|guest| guest.connection.is_none());
            if waiting.count() >= MAX_WAITING || self.guests.len() >= self.most {
                return;
            }
        }
        let guest = self.guests.entry(id).or_insert_with(|| Guest {
            secret,
            direct: None,
            relay: None,
            connection: None,
            since: now,
            punching: None,
        });
        // It is here, so nothing needs opening any more.
        self.expected.remove(&id);
        let before = match path {
            Path::Direct(address) => take_path(&mut guest.direct, address, sequence, now)
                .map(|old| old.map(Path::Direct)),
            Path::Relay(channel) => {
                take_path(&mut guest.relay, channel, sequence, now).map(|old| old.map(Path::Relay))
            }
        };
        let Some(before) = before else {
            return; // Late: the guest has chosen anew since.
        };
        if let Path::Relay(channel) = path
            && let Some((announced, addresses, _)) = self.announced.remove(&channel)
            && announced == id
        {
            punch_at(&mut guest.punching, addresses, now);
        }
        if let Some(before) = before
            && self.by_path.get(&before) == Some(&id)
        {
            self.by_path.remove(&before);
        }
        self.by_path.insert(path, id);
    }

    /// Drops what waited too long and gives the packets that are due.
    pub fn tick(&mut self, now: Instant) -> Vec<(Path, Vec<u8>)> {
        let old = |since: Instant| now.saturating_duration_since(since) > WAITING;
        self.announced.retain(|_, (_, _, since)| !old(*since));
        let gone: Vec<GuestId> = self
            .guests
            .iter()
            .filter(|(_, guest)| guest.connection.is_none() && old(guest.since))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.remove(id);
        }
        let mut packets = Vec::new();
        for (id, guest) in &mut self.guests {
            // Once the guest reaches us directly the way is open, and its probes keep it so.
            let reached = guest
                .direct
                .as_ref()
                .is_some_and(|direct| now.saturating_duration_since(direct.last) < DEAD);
            if !reached && let Some(punching) = &mut guest.punching {
                punching.tick(*id, now, &mut packets);
            }
        }
        for (id, punching) in &mut self.expected {
            punching.tick(*id, now, &mut packets);
        }
        self.expected.retain(|_, punching| punching.left > 0);
        packets
    }
}

impl Punching {
    fn tick(&mut self, guest: GuestId, now: Instant, packets: &mut Vec<(Path, Vec<u8>)>) {
        if self.left == 0 || now < self.next {
            return;
        }
        self.left -= 1;
        self.next = now + PUNCH_EVERY;
        let punch = Packet::Punch { guest }.encode();
        let to = self.to.iter().map(|address| Path::Direct(*address));
        packets.extend(to.map(|path| (path, punch.clone())));
    }
}

/// Begins to open the way to `addresses`. Still at it means the same again, not twice as much.
fn punch_at(punching: &mut Option<Punching>, mut addresses: Vec<SocketAddr>, now: Instant) {
    addresses.retain(|address| sockets::possible(*address));
    let next = punching
        .as_ref()
        .map_or(now, |punching| punching.next.max(now));
    *punching = Some(Punching {
        to: addresses,
        left: PUNCHES,
        next,
    });
}

/// What a host's cookie is about besides the path.
fn about(guest: GuestId, sequence: u64) -> [u8; 16] {
    let mut about = [0; 16];
    about[..8].copy_from_slice(&guest);
    about[8..].copy_from_slice(&sequence.to_be_bytes());
    about
}

/// Puts a path to use. `None` if it is older news than what is there, otherwise the path it
/// replaces, if that was another.
fn take_path<T: Copy + PartialEq>(
    place: &mut Option<Used<T>>,
    to: T,
    sequence: u64,
    now: Instant,
) -> Option<Option<T>> {
    if place.as_ref().is_some_and(|used| used.sequence >= sequence) {
        return None;
    }
    let before = place.replace(Used {
        to,
        sequence,
        last: now,
    });
    Some(before.map(|used| used.to).filter(|before| *before != to))
}
