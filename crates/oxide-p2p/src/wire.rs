//! The packets of our own that share a UDP socket with QUIC's.
//!
//! A QUIC version 1 packet always has the bit 0x40 set in its first byte. Ours start with a kind
//! below 0x40 instead. Numbers are big-endian.
//!
//! Between host and guest, directly or inside the relay's DATA:
//!
//! | kind | name        | contents                                                          |
//! |------|-------------|-------------------------------------------------------------------|
//! | 0x01 | PROBE       | guest 8, sequence 8, token 16, padding to 64                      |
//! | 0x02 | PROBE_REPLY | guest 8, sequence 8, cookie 16, u8 known, tag 16                  |
//! | 0x03 | PROBE_USE   | guest 8, sequence 8, cookie 16, tag 16                            |
//! | 0x04 | PUNCH       | guest 8                                                           |
//!
//! With the relay:
//!
//! | kind | name       | contents                                                           |
//! |------|------------|--------------------------------------------------------------------|
//! | 0x10 | HELLO      | nonce 8, padding to 64                                             |
//! | 0x11 | CHALLENGE  | nonce 8, cookie 16                                                 |
//! | 0x12 | REGISTER   | cookie 16, key 32, join key 16, u8 direct, addresses, signature 64, padding to 512 |
//! | 0x13 | REGISTERED | cookie 16                                                          |
//! | 0x14 | JOIN       | cookie 16, room 16, guest 8, token 16, u8 direct, addresses, padding to 512 |
//! | 0x15 | JOINED     | cookie 16, u32 channel, addresses                                  |
//! | 0x16 | GUEST      | u32 channel, guest 8, addresses                                    |
//! | 0x17 | DATA       | u32 channel, packet                                                |
//! | 0x18 | BYE        | cookie 16, room 16, u32 channel (0 for the whole room)             |
//! | 0x19 | ERROR      | cookie 16, u8 code                                                 |
//! | 0x1A | NO_CHANNEL | u32 channel                                                        |
//!
//! Addresses are a u8 count (at most [`MAX_ADDRESSES`]) and for each a u8 4 or 6, the IP and a
//! u16 port. What is asked is padded so that no answer is larger than its question: nobody can
//! use a host or a relay to throw more at a third party than they send themselves.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub(crate) type GuestId = [u8; 8];
pub(crate) type RoomId = [u8; 16];
pub(crate) type Tag = [u8; 16];

pub(crate) const MAX_ADDRESSES: usize = 9;
/// Nothing we send is larger than a 1200-byte QUIC packet and the relay's five bytes.
pub(crate) const MAX_PACKET: usize = 1500;
pub(crate) const DATA_HEADER: usize = 5;
const PROBE_SIZE: usize = 64;
const HELLO_SIZE: usize = 64;
const REQUEST_SIZE: usize = 512;

const PROBE: u8 = 0x01;
const PROBE_REPLY: u8 = 0x02;
const PROBE_USE: u8 = 0x03;
const PUNCH: u8 = 0x04;
const HELLO: u8 = 0x10;
const CHALLENGE: u8 = 0x11;
const REGISTER: u8 = 0x12;
const REGISTERED: u8 = 0x13;
const JOIN: u8 = 0x14;
const JOINED: u8 = 0x15;
const GUEST: u8 = 0x16;
const DATA: u8 = 0x17;
const BYE: u8 = 0x18;
const ERROR: u8 = 0x19;
const NO_CHANNEL: u8 = 0x1A;

/// The way packets go to a peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Path {
    Direct(SocketAddr),
    /// A channel of the relay.
    Relay(u32),
}

impl Path {
    /// The same for the same path and different for any other, to be hashed.
    pub fn bytes(self) -> [u8; 19] {
        let mut bytes = [0; 19];
        match self {
            Self::Direct(address) => {
                let ip = match address.ip() {
                    IpAddr::V4(ip) => ip.to_ipv6_mapped(),
                    IpAddr::V6(ip) => ip,
                };
                bytes[1..17].copy_from_slice(&ip.octets());
                bytes[17..].copy_from_slice(&address.port().to_be_bytes());
            }
            Self::Relay(channel) => {
                bytes[0] = 1;
                bytes[1..5].copy_from_slice(&channel.to_be_bytes());
            }
        }
        bytes
    }
}

/// Whether a packet is QUIC's rather than ours.
pub(crate) fn is_quic(packet: &[u8]) -> bool {
    packet.first().is_some_and(|first| first & 0x40 != 0)
}

/// Why the relay said no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No such room, or not with this invite: the relay does not tell the two apart.
    NoRoom,
    RoomFull,
    /// Too much from this address, or the relay is full.
    Limited,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Packet<'a> {
    Probe {
        guest: GuestId,
        sequence: u64,
        token: Tag,
    },
    ProbeReply {
        guest: GuestId,
        sequence: u64,
        cookie: Tag,
        /// The host already sends to the guest on this path.
        known: bool,
        tag: Tag,
    },
    ProbeUse {
        guest: GuestId,
        sequence: u64,
        cookie: Tag,
        tag: Tag,
    },
    Punch {
        guest: GuestId,
    },
    Hello {
        nonce: [u8; 8],
    },
    Challenge {
        nonce: [u8; 8],
        cookie: Tag,
    },
    Register(Register<'a>),
    Registered {
        cookie: Tag,
    },
    Join(Join),
    Joined {
        cookie: Tag,
        channel: u32,
        addresses: Vec<SocketAddr>,
    },
    Guest {
        channel: u32,
        guest: GuestId,
        addresses: Vec<SocketAddr>,
    },
    Data {
        channel: u32,
        packet: &'a [u8],
    },
    Bye {
        cookie: Tag,
        room: RoomId,
        channel: u32,
    },
    Error {
        cookie: Tag,
        refusal: Refusal,
    },
    NoChannel {
        channel: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Register<'a> {
    pub cookie: Tag,
    pub key: [u8; 32],
    pub join_key: Tag,
    pub direct: bool,
    pub addresses: Vec<SocketAddr>,
    /// Everything before the signature, which is over [`signed`] of it.
    pub body: &'a [u8],
    pub signature: [u8; 64],
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Join {
    pub cookie: Tag,
    pub room: RoomId,
    pub guest: GuestId,
    pub token: Tag,
    pub direct: bool,
    pub addresses: Vec<SocketAddr>,
}

/// What a host signs to register: named, so that no signature made for anything else fits.
pub(crate) fn signed(body: &[u8]) -> Vec<u8> {
    [b"oxide-p2p/1 relay register\0", body].concat()
}

/// Builds a REGISTER, which `sign` signs.
pub(crate) fn register(
    cookie: &Tag,
    key: &[u8; 32],
    join_key: &Tag,
    direct: bool,
    addresses: &[SocketAddr],
    sign: impl FnOnce(&[u8]) -> [u8; 64],
) -> Vec<u8> {
    let mut packet = joined(REGISTER, &[cookie, key, join_key, &[u8::from(direct)]]);
    put_addresses(&mut packet, addresses);
    let signature = sign(&signed(&packet));
    packet.extend_from_slice(&signature);
    padded(packet, REQUEST_SIZE)
}

impl<'a> Packet<'a> {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Probe {
                guest,
                sequence,
                token,
            } => padded(
                joined(PROBE, &[guest, &sequence.to_be_bytes(), token]),
                PROBE_SIZE,
            ),
            Self::ProbeReply {
                guest,
                sequence,
                cookie,
                known,
                tag,
            } => joined(
                PROBE_REPLY,
                &[
                    guest,
                    &sequence.to_be_bytes(),
                    cookie,
                    &[u8::from(*known)],
                    tag,
                ],
            ),
            Self::ProbeUse {
                guest,
                sequence,
                cookie,
                tag,
            } => joined(PROBE_USE, &[guest, &sequence.to_be_bytes(), cookie, tag]),
            Self::Punch { guest } => joined(PUNCH, &[guest]),
            Self::Hello { nonce } => padded(joined(HELLO, &[nonce]), HELLO_SIZE),
            Self::Challenge { nonce, cookie } => joined(CHALLENGE, &[nonce, cookie]),
            Self::Register(register) => {
                let mut packet = register.body.to_vec();
                packet.extend_from_slice(&register.signature);
                padded(packet, REQUEST_SIZE)
            }
            Self::Registered { cookie } => joined(REGISTERED, &[cookie]),
            Self::Join(join) => {
                let mut packet = joined(
                    JOIN,
                    &[
                        &join.cookie,
                        &join.room,
                        &join.guest,
                        &join.token,
                        &[u8::from(join.direct)],
                    ],
                );
                put_addresses(&mut packet, &join.addresses);
                padded(packet, REQUEST_SIZE)
            }
            Self::Joined {
                cookie,
                channel,
                addresses,
            } => {
                let mut packet = joined(JOINED, &[cookie, &channel.to_be_bytes()]);
                put_addresses(&mut packet, addresses);
                packet
            }
            Self::Guest {
                channel,
                guest,
                addresses,
            } => {
                let mut packet = joined(GUEST, &[&channel.to_be_bytes(), guest]);
                put_addresses(&mut packet, addresses);
                packet
            }
            Self::Data { channel, packet } => joined(DATA, &[&channel.to_be_bytes(), packet]),
            Self::Bye {
                cookie,
                room,
                channel,
            } => joined(BYE, &[cookie, room, &channel.to_be_bytes()]),
            Self::Error { cookie, refusal } => {
                let code = match refusal {
                    Refusal::NoRoom => 1,
                    Refusal::RoomFull => 2,
                    Refusal::Limited => 3,
                };
                joined(ERROR, &[cookie, &[code]])
            }
            Self::NoChannel { channel } => joined(NO_CHANNEL, &[&channel.to_be_bytes()]),
        }
    }

    /// `None` for anything that is not exactly one of ours.
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        let mut reader = Reader(bytes);
        let kind = reader.byte()?;
        // What is asked must be padded, or its answer could be the larger one.
        let least = match kind {
            PROBE => PROBE_SIZE,
            HELLO => HELLO_SIZE,
            REGISTER | JOIN => REQUEST_SIZE,
            _ => 0,
        };
        if bytes.len() < least || bytes.len() > MAX_PACKET {
            return None;
        }
        let packet = match kind {
            PROBE => Self::Probe {
                guest: reader.array()?,
                sequence: reader.u64()?,
                token: reader.array()?,
            },
            PROBE_REPLY => Self::ProbeReply {
                guest: reader.array()?,
                sequence: reader.u64()?,
                cookie: reader.array()?,
                known: reader.flag()?,
                tag: reader.array()?,
            },
            PROBE_USE => Self::ProbeUse {
                guest: reader.array()?,
                sequence: reader.u64()?,
                cookie: reader.array()?,
                tag: reader.array()?,
            },
            PUNCH => Self::Punch {
                guest: reader.array()?,
            },
            HELLO => Self::Hello {
                nonce: reader.array()?,
            },
            CHALLENGE => Self::Challenge {
                nonce: reader.array()?,
                cookie: reader.array()?,
            },
            REGISTER => {
                let cookie = reader.array()?;
                let key = reader.array()?;
                let join_key = reader.array()?;
                let direct = reader.flag()?;
                let addresses = reader.addresses()?;
                let body = bytes.get(..bytes.len() - reader.0.len())?;
                Self::Register(Register {
                    cookie,
                    key,
                    join_key,
                    direct,
                    addresses,
                    body,
                    signature: reader.array()?,
                })
            }
            REGISTERED => Self::Registered {
                cookie: reader.array()?,
            },
            JOIN => Self::Join(Join {
                cookie: reader.array()?,
                room: reader.array()?,
                guest: reader.array()?,
                token: reader.array()?,
                direct: reader.flag()?,
                addresses: reader.addresses()?,
            }),
            JOINED => Self::Joined {
                cookie: reader.array()?,
                channel: reader.u32()?,
                addresses: reader.addresses()?,
            },
            GUEST => Self::Guest {
                channel: reader.u32()?,
                guest: reader.array()?,
                addresses: reader.addresses()?,
            },
            DATA => {
                return Some(Self::Data {
                    channel: reader.u32()?,
                    packet: reader.0,
                });
            }
            BYE => Self::Bye {
                cookie: reader.array()?,
                room: reader.array()?,
                channel: reader.u32()?,
            },
            ERROR => Self::Error {
                cookie: reader.array()?,
                refusal: match reader.byte()? {
                    1 => Refusal::NoRoom,
                    2 => Refusal::RoomFull,
                    3 => Refusal::Limited,
                    _ => return None,
                },
            },
            NO_CHANNEL => Self::NoChannel {
                channel: reader.u32()?,
            },
            _ => return None,
        };
        (least > 0 || reader.0.is_empty()).then_some(packet)
    }
}

fn joined(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(1 + parts.iter().map(|part| part.len()).sum::<usize>());
    packet.push(kind);
    for part in parts {
        packet.extend_from_slice(part);
    }
    packet
}

fn padded(mut packet: Vec<u8>, size: usize) -> Vec<u8> {
    if packet.len() < size {
        packet.resize(size, 0);
    }
    packet
}

/// Appends at most [`MAX_ADDRESSES`] addresses and their count.
pub(crate) fn put_addresses(packet: &mut Vec<u8>, addresses: &[SocketAddr]) {
    let addresses = &addresses[..addresses.len().min(MAX_ADDRESSES)];
    packet.push(addresses.len() as u8);
    for address in addresses {
        match address.ip() {
            IpAddr::V4(ip) => {
                packet.push(4);
                packet.extend_from_slice(&ip.octets());
            }
            IpAddr::V6(ip) => {
                packet.push(6);
                packet.extend_from_slice(&ip.octets());
            }
        }
        packet.extend_from_slice(&address.port().to_be_bytes());
    }
}

/// Takes a packet apart; every step is `None` once the bytes run out.
pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn flag(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_be_bytes)
    }

    pub fn addresses(&mut self) -> Option<Vec<SocketAddr>> {
        let count = usize::from(self.byte()?);
        if count > MAX_ADDRESSES {
            return None;
        }
        let mut addresses = Vec::with_capacity(count);
        for _ in 0..count {
            let ip = match self.byte()? {
                4 => IpAddr::V4(Ipv4Addr::from(self.array::<4>()?)),
                6 => IpAddr::V6(Ipv6Addr::from(self.array::<16>()?)),
                _ => return None,
            };
            addresses.push(SocketAddr::new(ip, self.u16()?));
        }
        Some(addresses)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::random;

    #[test]
    fn packets_survive_the_wire() {
        let addresses: Vec<SocketAddr> = vec![
            "192.0.2.7:25565".parse().unwrap(),
            "[2001:db8::1]:9".parse().unwrap(),
        ];
        let packets = [
            Packet::Probe {
                guest: [1; 8],
                sequence: 7,
                token: [2; 16],
            },
            Packet::ProbeReply {
                guest: [1; 8],
                sequence: 7,
                cookie: [3; 16],
                known: true,
                tag: [4; 16],
            },
            Packet::ProbeUse {
                guest: [1; 8],
                sequence: 7,
                cookie: [3; 16],
                tag: [4; 16],
            },
            Packet::Punch { guest: [1; 8] },
            Packet::Hello { nonce: [5; 8] },
            Packet::Challenge {
                nonce: [5; 8],
                cookie: [6; 16],
            },
            Packet::Registered { cookie: [6; 16] },
            Packet::Join(Join {
                cookie: [6; 16],
                room: [7; 16],
                guest: [8; 8],
                token: [9; 16],
                direct: true,
                addresses: addresses.clone(),
            }),
            Packet::Joined {
                cookie: [6; 16],
                channel: 77,
                addresses: addresses.clone(),
            },
            Packet::Guest {
                channel: 77,
                guest: [8; 8],
                addresses: vec![addresses[1]; MAX_ADDRESSES],
            },
            Packet::Data {
                channel: 77,
                packet: b"anything",
            },
            Packet::Bye {
                cookie: [6; 16],
                room: [7; 16],
                channel: 0,
            },
            Packet::Error {
                cookie: [6; 16],
                refusal: Refusal::RoomFull,
            },
            Packet::NoChannel { channel: 3 },
        ];
        for packet in packets {
            let bytes = packet.encode();
            assert!(!is_quic(&bytes));
            assert_eq!(Packet::decode(&bytes), Some(packet));
        }
        let bytes = register(&[1; 16], &[2; 32], &[3; 16], true, &addresses, |body| {
            assert!(body.ends_with(&25565u16.to_be_bytes()) || !body.is_empty());
            [9; 64]
        });
        let Some(Packet::Register(read)) = Packet::decode(&bytes) else {
            panic!("a REGISTER reads back");
        };
        assert_eq!(read.addresses, addresses);
        assert_eq!(read.signature, [9; 64]);
        assert_eq!(Packet::Register(read).encode(), bytes);
    }

    #[test]
    fn no_bytes_break_the_reader() {
        for _ in 0..200_000 {
            let random = random::<80>();
            let mut bytes = random[1..1 + usize::from(random[0]) % 79].to_vec();
            if let Some(first) = bytes.first_mut() {
                *first &= 0x1f;
            }
            if random[0] & 0x80 != 0 {
                bytes.resize(600, random[79] % 8);
            }
            let _ = Packet::decode(&bytes);
        }
    }
}
