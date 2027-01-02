//! The guest's view of the ways to the host: it probes all it knows and chooses among those that
//! answer, a direct one before the relay.

use crate::{
    host_side::{DEAD, DOUBT, RELAY_QUIET, Route},
    secret::{Secret, random, same},
    sockets,
    wire::{GuestId, Packet, Path},
};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    time::{Duration, Instant},
};

/// The direct path in use is probed this often, and after a probe without an answer sooner.
const KEEP: Duration = Duration::from_secs(1);
const AGAIN: Duration = Duration::from_millis(300);
/// How often every address is tried: often at first, when the host opens its router for us.
const SEARCH: Duration = Duration::from_millis(200);
/// The relay path is probed so often once it works, in case the host lost track of it.
const KEEP_RELAY: Duration = Duration::from_secs(5);
/// Addresses besides those the host named, from which it reached us itself.
const MAX_FOUND: usize = 4;
const MAX_ADDRESSES: usize = crate::wire::MAX_ADDRESSES + MAX_FOUND;
/// Probes whose answers may still come.
const MAX_ASKED: usize = 256;

struct Direct {
    address: SocketAddr,
    last: Instant,
    /// The host said that it sends here too.
    known: bool,
    next: Instant,
}

struct Relayed {
    channel: u32,
    /// The last answer, or the joining if there was none.
    last: Instant,
    answered: bool,
    known: bool,
    next: Instant,
}

pub(crate) struct GuestSide {
    guest: GuestId,
    secret: Secret,
    /// Whether the player allows direct connections.
    allowed: bool,
    sequence: u64,
    asked: VecDeque<(u64, Path)>,
    addresses: Vec<SocketAddr>,
    direct: Option<Direct>,
    relayed: Option<Relayed>,
    /// Addresses that proved to be the host's, which QUIC is taken from.
    proven: VecDeque<SocketAddr>,
    /// Since when every address is tried.
    searching: Instant,
    next_search: Instant,
}

impl GuestSide {
    pub fn new(
        guest: GuestId,
        secret: Secret,
        allowed: bool,
        addresses: &[SocketAddr],
        now: Instant,
    ) -> Self {
        let mut side = Self {
            guest,
            secret,
            allowed,
            sequence: 0,
            asked: VecDeque::new(),
            addresses: Vec::new(),
            direct: None,
            relayed: None,
            proven: VecDeque::new(),
            searching: now,
            next_search: now,
        };
        side.may_be_at(addresses, now);
        side
    }

    pub fn id(&self) -> GuestId {
        self.guest
    }

    pub fn secret(&self) -> &Secret {
        &self.secret
    }

    /// Whether the relay should be asked for the host's addresses again soon.
    pub fn wants_direct(&self, now: Instant) -> bool {
        self.allowed
            && self.direct.is_none()
            && now.saturating_duration_since(self.searching) < Duration::from_secs(10)
    }

    /// The relay names a channel, and the host's addresses if both sides allow it.
    pub fn joined(&mut self, channel: u32, addresses: &[SocketAddr], now: Instant) {
        if self
            .relayed
            .as_ref()
            .is_none_or(|relayed| relayed.channel != channel)
        {
            self.relayed = Some(Relayed {
                channel,
                last: now,
                answered: false,
                known: false,
                next: now,
            });
        }
        self.may_be_at(addresses, now);
    }

    /// Whether the relay path has stopped answering, as when a router gave us another address
    /// or the relay was started anew: joining again mends both.
    pub fn relay_quiet(&self, now: Instant) -> bool {
        self.relayed
            .as_ref()
            .is_some_and(|relayed| now.saturating_duration_since(relayed.last) > RELAY_QUIET)
    }

    /// The meeting server names the host's addresses.
    pub fn introduced(&mut self, addresses: &[SocketAddr], now: Instant) {
        self.may_be_at(addresses, now);
    }

    /// Whether there is a direct path that answers, so that nobody need be asked for one.
    pub fn arrived(&self, now: Instant) -> bool {
        self.direct
            .as_ref()
            .is_some_and(|direct| now.saturating_duration_since(direct.last) < DEAD)
    }

    fn may_be_at(&mut self, addresses: &[SocketAddr], now: Instant) {
        if !self.allowed {
            return;
        }
        let fresh: Vec<SocketAddr> = addresses
            .iter()
            .copied()
            .filter(|address| sockets::possible(*address) && !self.addresses.contains(address))
            .take(MAX_ADDRESSES)
            .collect();
        if fresh.is_empty() {
            return;
        }
        // The newest first, and the oldest forgotten: the host's address can change.
        self.addresses.splice(..0, fresh);
        self.addresses.truncate(MAX_ADDRESSES);
        self.searching = now;
        self.next_search = now;
    }

    /// Whether QUIC is taken from this path.
    pub fn trusts(&self, path: Path) -> bool {
        match path {
            Path::Direct(address) => self.proven.contains(&address),
            Path::Relay(channel) => self
                .relayed
                .as_ref()
                .is_some_and(|relayed| relayed.channel == channel && relayed.answered),
        }
    }

    pub fn route(&self, now: Instant) -> Route {
        let relay = self
            .relayed
            .as_ref()
            .filter(|relayed| relayed.answered)
            .map(|relayed| Path::Relay(relayed.channel));
        let Some(direct) = &self.direct else {
            return Route {
                path: relay,
                also: None,
            };
        };
        let quiet = now.saturating_duration_since(direct.last);
        // Until the host knows a new path it takes nothing from it.
        if relay.is_some() && (quiet > DEAD || !direct.known) {
            return Route {
                path: relay,
                also: None,
            };
        }
        Route {
            path: Some(Path::Direct(direct.address)),
            also: relay.filter(|_| quiet > DOUBT),
        }
    }

    pub fn handle(&mut self, path: Path, packet: Packet<'_>, now: Instant) -> Option<Vec<u8>> {
        match packet {
            Packet::ProbeReply {
                guest,
                sequence,
                cookie,
                known,
                tag,
            } if guest == self.guest => {
                let asked = self.asked.iter().position(|ask| *ask == (sequence, path))?;
                if !same(&tag, &self.secret.reply(guest, sequence, &cookie, known)) {
                    return None;
                }
                self.asked.remove(asked);
                if !self.answered(path, known, now) {
                    return None;
                }
                let reply = Packet::ProbeUse {
                    guest,
                    sequence,
                    cookie,
                    tag: self.secret.use_path(guest, sequence, &cookie),
                };
                Some(reply.encode())
            }
            // The host reached us from an address its router made up for us.
            Packet::Punch { guest } if guest == self.guest && self.allowed => {
                let Path::Direct(address) = path else {
                    return None;
                };
                if self.direct.is_none()
                    && !self.addresses.contains(&address)
                    && self.addresses.len() < MAX_ADDRESSES
                {
                    self.may_be_at(&[address], now);
                }
                None
            }
            _ => None,
        }
    }

    /// Notes that a path works; whether it is one to use.
    fn answered(&mut self, path: Path, known: bool, now: Instant) -> bool {
        let soon = now + Duration::from_millis(50);
        match path {
            Path::Relay(channel) => {
                let Some(relayed) = &mut self.relayed else {
                    return false;
                };
                if relayed.channel != channel {
                    return false;
                }
                relayed.answered = true;
                relayed.last = now;
                relayed.known = known;
                relayed.next = if known { now + KEEP_RELAY } else { soon };
            }
            Path::Direct(address) => {
                match &mut self.direct {
                    // The first to answer stays, as long as it does answer.
                    Some(direct) if direct.address != address => return false,
                    Some(direct) => {
                        direct.last = now;
                        direct.known = known;
                        direct.next = if known { now + KEEP } else { soon };
                    }
                    None => {
                        self.direct = Some(Direct {
                            address,
                            last: now,
                            known,
                            next: soon,
                        });
                    }
                }
                if !self.proven.contains(&address) {
                    self.proven.truncate(3);
                    self.proven.push_front(address);
                }
            }
        }
        true
    }

    /// The probes that are due.
    pub fn tick(&mut self, now: Instant) -> Vec<(Path, Vec<u8>)> {
        let mut paths = Vec::new();
        if let Some(relayed) = &mut self.relayed
            && now >= relayed.next
        {
            relayed.next = now + if relayed.known { KEEP } else { SEARCH };
            paths.push(Path::Relay(relayed.channel));
        }
        if let Some(direct) = &mut self.direct {
            if now.saturating_duration_since(direct.last) > DEAD {
                if direct.known {
                    direct.known = false;
                    self.searching = now;
                    self.next_search = now;
                }
                // The only way there is stays the one to use, however quiet.
                if self.relayed.is_some() || self.addresses.len() > 1 {
                    self.direct = None;
                }
            } else if now >= direct.next {
                direct.next = now + AGAIN;
                paths.push(Path::Direct(direct.address));
            }
        }
        let dead = self
            .direct
            .as_ref()
            .is_none_or(|direct| now.saturating_duration_since(direct.last) > DEAD);
        if dead && now >= self.next_search {
            self.next_search = now
                + match now.saturating_duration_since(self.searching).as_secs() {
                    0..5 => SEARCH,
                    5..20 => Duration::from_secs(1),
                    _ => Duration::from_secs(5),
                };
            paths.extend(self.addresses.iter().map(|address| Path::Direct(*address)));
        }
        paths
            .into_iter()
            .map(|path| (path, self.probe(path)))
            .collect()
    }

    fn probe(&mut self, path: Path) -> Vec<u8> {
        self.sequence += 1;
        if self.asked.len() >= MAX_ASKED {
            self.asked.pop_front();
        }
        self.asked.push_back((self.sequence, path));
        Packet::Probe {
            guest: self.guest,
            sequence: self.sequence,
            token: self.secret.probe(self.guest, self.sequence),
        }
        .encode()
    }
}

/// A name for one attempt to connect, by which host and relay know its packets together.
pub(crate) fn new_guest() -> GuestId {
    random()
}
