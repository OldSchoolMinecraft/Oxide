//! This side's dealings with the relay: a host keeps its room there, a guest its channel.
//!
//! Every request starts over with HELLO, since the relay takes one only with a cookie it has
//! just given this address. So a refresh, a relay that was started anew and an address that
//! changed are all the same thing. What gets lost is asked again.

use crate::{
    endpoint::RelayState,
    identity::Identity,
    secret::{Secret, join_token, random, same},
    sockets,
    wire::{self, GuestId, Join, Packet, Refusal, RoomId, Tag},
};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

const REFRESH: Duration = Duration::from_secs(15);
/// While a direct path is still looked for, a guest asks more often: the answer brings the
/// host's addresses, and the host gets the guest's with it.
const EAGER: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_millis(300);
const LAST_RETRY: Duration = Duration::from_secs(5);
/// Nobody answering for this long is told of.
const SILENCE: Duration = Duration::from_secs(5);

/// Who is asking, and for what.
pub(crate) enum Asker {
    Host(Arc<Identity>),
    Guest { room: RoomId, guest: GuestId },
}

/// What goes along with a request.
pub(crate) struct Offer<'a> {
    pub secret: &'a Secret,
    pub direct: bool,
    /// Empty unless `direct`.
    pub addresses: &'a [SocketAddr],
    /// Ask again soon.
    pub eager: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Told {
    Nothing,
    /// To the guest: its channel, and the host's addresses if both allow that.
    Joined {
        channel: u32,
        addresses: Vec<SocketAddr>,
    },
    /// To the host: somebody joined.
    Guest {
        channel: u32,
        guest: GuestId,
        addresses: Vec<SocketAddr>,
    },
    Refused(Refusal),
}

pub(crate) struct RelayLink {
    asker: Asker,
    room: RoomId,
    /// The relay's addresses, in the order to try them; empty until its name is looked up.
    relays: Vec<SocketAddr>,
    nonce: [u8; 8],
    cookie: Option<Tag>,
    /// When to ask next.
    next: Instant,
    /// How often in a row there was no answer.
    unanswered: u32,
    /// When it was first asked without an answer since.
    silent_since: Option<Instant>,
    ready: bool,
    refused: Option<Refusal>,
}

impl RelayLink {
    pub fn new(asker: Asker, now: Instant) -> Self {
        let room = match &asker {
            Asker::Host(identity) => crate::relay::room_id(&identity.public()),
            Asker::Guest { room, .. } => *room,
        };
        Self {
            asker,
            room,
            relays: Vec::new(),
            nonce: random(),
            cookie: None,
            next: now,
            unanswered: 0,
            silent_since: None,
            ready: false,
            refused: None,
        }
    }

    /// The relay's name was looked up.
    pub fn found(&mut self, relays: Vec<SocketAddr>, now: Instant) {
        let current = self.address();
        self.relays = relays;
        // The one in use stays in use, if it is still one of them.
        if let Some(at) = self.relays.iter().position(|relay| Some(*relay) == current) {
            self.relays.swap(0, at);
        }
        self.next = self.next.min(now);
    }

    pub fn address(&self) -> Option<SocketAddr> {
        self.relays.first().copied()
    }

    pub fn state(&self, now: Instant) -> RelayState {
        if self.ready {
            return RelayState::Ready;
        }
        match self.refused {
            Some(refusal) => RelayState::Failed(explain(refusal).into()),
            None if self.silent(now) > SILENCE => {
                RelayState::Failed("The relay does not answer".into())
            }
            None => RelayState::Connecting,
        }
    }

    /// For how long the relay has not answered.
    pub fn silent(&self, now: Instant) -> Duration {
        self.silent_since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    pub fn next(&self) -> Option<Instant> {
        (!self.relays.is_empty()).then_some(self.next)
    }

    /// Asks again soon, as something changed or seems wrong.
    pub fn hurry(&mut self, now: Instant) {
        // At most about once a second, however often a relay or a peer gives cause to.
        self.next = self.next.min(now + Duration::from_secs(1));
    }

    /// Asks again at once: this side has something new to say.
    pub fn ask_now(&mut self, now: Instant) {
        self.next = self.next.min(now);
    }

    /// Nothing is wanted of it for now: it is not asked before `until`, and that is no silence.
    pub fn rest(&mut self, until: Instant) {
        self.next = until;
        self.unanswered = 0;
        self.silent_since = None;
    }

    /// The packet to send now, if one is due.
    pub fn tick(&mut self, now: Instant) -> Option<Vec<u8>> {
        if self.relays.is_empty() || now < self.next {
            return None;
        }
        if self.unanswered > 0 {
            if self.silent(now) > 4 * SILENCE {
                self.ready = false;
            }
            if !self.ready && self.unanswered.is_multiple_of(4) {
                self.relays.rotate_left(1);
            }
        }
        self.silent_since.get_or_insert(now);
        self.nonce = random();
        self.cookie = None;
        self.next = now + (FIRST_RETRY * (1 << self.unanswered.min(5))).min(LAST_RETRY);
        self.unanswered = self.unanswered.saturating_add(1);
        Some(Packet::Hello { nonce: self.nonce }.encode())
    }

    /// Takes a packet from the relay's address; gives what to answer and what it told.
    pub fn handle(
        &mut self,
        packet: Packet<'_>,
        offer: &Offer<'_>,
        now: Instant,
    ) -> (Option<Vec<u8>>, Told) {
        match packet {
            Packet::Challenge { nonce, cookie } if nonce == self.nonce => {
                // A second one, were it for another cookie, would leave two requests about.
                if self.cookie.is_some_and(|known| known != cookie) {
                    return (None, Told::Nothing);
                }
                self.cookie = Some(cookie);
                (Some(self.request(cookie, offer)), Told::Nothing)
            }
            Packet::Registered { cookie } if self.asked_as_host(&cookie) => {
                self.answered(now, REFRESH);
                (None, Told::Nothing)
            }
            Packet::Joined {
                cookie,
                channel,
                mut addresses,
            } if !self.is_host() && self.asked(&cookie) => {
                self.answered(now, if offer.eager { EAGER } else { REFRESH });
                addresses.retain(|address| offer.direct && sockets::possible(*address));
                (None, Told::Joined { channel, addresses })
            }
            Packet::Guest {
                channel,
                guest,
                mut addresses,
            } if self.is_host() => {
                addresses.retain(|address| offer.direct && sockets::possible(*address));
                let told = Told::Guest {
                    channel,
                    guest,
                    addresses,
                };
                (None, told)
            }
            Packet::Error { cookie, refusal } if self.asked(&cookie) => {
                self.answered(now, Duration::from_secs(1));
                self.ready = false;
                self.refused = Some(refusal);
                (None, Told::Refused(refusal))
            }
            Packet::NoChannel { .. } => {
                self.hurry(now);
                (None, Told::Nothing)
            }
            _ => (None, Told::Nothing),
        }
    }

    /// Tells the relay that the room (channel 0) or a channel of it is done with. `None` if the
    /// relay has given no cookie lately; it finds out by itself then.
    pub fn bye(&self, channel: u32) -> Option<Vec<u8>> {
        let bye = Packet::Bye {
            cookie: self.cookie?,
            room: self.room,
            channel,
        };
        Some(bye.encode())
    }

    fn is_host(&self) -> bool {
        matches!(self.asker, Asker::Host(_))
    }

    fn asked(&self, cookie: &Tag) -> bool {
        self.cookie.is_some_and(|known| same(&known, cookie))
    }

    fn asked_as_host(&self, cookie: &Tag) -> bool {
        self.is_host() && self.asked(cookie)
    }

    fn answered(&mut self, now: Instant, next: Duration) {
        self.ready = true;
        self.refused = None;
        self.unanswered = 0;
        self.silent_since = None;
        self.next = now + next;
    }

    fn request(&self, cookie: Tag, offer: &Offer<'_>) -> Vec<u8> {
        match &self.asker {
            Asker::Host(identity) => wire::register(
                &cookie,
                &identity.public().0,
                &offer.secret.join_key(),
                offer.direct,
                offer.addresses,
                |body| identity.sign(body),
            ),
            Asker::Guest { room, guest } => Packet::Join(Join {
                cookie,
                room: *room,
                guest: *guest,
                token: join_token(&offer.secret.join_key(), &cookie, *guest),
                direct: offer.direct,
                addresses: offer.addresses.to_vec(),
            })
            .encode(),
        }
    }
}

pub(crate) fn explain(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NoRoom => "The world is not open, or the invite is no longer valid",
        Refusal::RoomFull => "The relay lets no more players join this world",
        Refusal::Limited => "The relay is full, or was asked too often from here",
    }
}
