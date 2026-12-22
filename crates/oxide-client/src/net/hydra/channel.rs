//! The Hydra channel protocol (version 2): the messages this client and a Hydra server say to
//! each other beside the game's own connection. It mirrors `ChannelProtocol.java` in the
//! HydraProtocol plugin.
//!
//! Every message is a `u8 type` and a payload, big-endian. Each type is a channel, and how a
//! message travels follows from how its channel is registered ([`super::transport`]): most go
//! over the TCP connection the client opens, as frames of `u32 length` (the bytes after it,
//! 1..=[`MAX_FRAME`]) and then the message; VOICE goes as UDP datagrams where they pass. A
//! string is a u16 byte length and UTF-8; a text is a u32 byte length and UTF-8. Messages of
//! unknown types are skipped, so a later server can add them.
//!
//! Version 1 said the same messages over a TCPModem connection, with voice on a second
//! stream of it. This client does not speak it: offered version 1, it opens no channel.
//!
//! | type | name          | client → server      | server → client                          |
//! |------|---------------|----------------------|------------------------------------------|
//! | 0x01 | HELLO         | string token         |                                          |
//! | 0x02 | WELCOME       |                      | (empty): the token was accepted          |
//! | 0x03 | CLIENT_STATUS | string client, string version, i32 flags, string pet name | |
//! | 0x04 | PLAYER_STATUS |                      | i32 entity, i32 flags, string pet name   |
//! | 0x05 | PET_STATE     | i16 x, i16 y, i16 z, i8 yaw, i8 pitch, u8 bits | i32 entity, then the same |
//! | 0x06 | PLAYER_LIST   |                      | u16 count, count × (string name, string display name, i32 flags, i16 ping) |
//! | 0x07 | PING          | i32 id               | i32 id                                   |
//! | 0x08 | DATAGRAM_OFFER |                     | u64 key, u16 port                        |
//! | 0x09 | DATAGRAM_PATH | u8 path              |                                          |
//! | 0x0A | DATAGRAM_PROBE | u32 id (a datagram) | u32 id (a datagram)                      |
//! | 0x10 | EMOTE_PLAY   | string id, text clip | i32 entity, i32 elapsed ms, string id, text clip |
//! | 0x11 | EMOTE_STOP    | (empty)              | i32 entity                               |
//! | 0x12 | EMOTE_DENIED  |                      | string id, string message                |
//! | 0x20 | PERMISSIONS   |                      | u16 count, count × string node           |
//! | 0x30 | VOICE_CONFIG  |                      | u8 version, u8 flags, u16 range, i32 max bitrate, u8 frame ms |
//! | 0x31 | VOICE_STATE   | u8 flags             |                                          |
//! | 0x32 | VOICE         | u16 seq, u8 flags, opus | i32 entity, u16 seq, u8 flags, opus   |
//! | 0x33 | VOICE_REPORT  |                      | u16 expected, u16 received               |
//!
//! HELLO, WELCOME and the three DATAGRAM messages are the transport's own
//! ([`is_transport_message`]): DATAGRAM_OFFER gives the server's UDP port and the key this
//! client's datagrams start with, DATAGRAM_PROBE is sent there and comes straight back, and
//! DATAGRAM_PATH tells the server whether its datagrams reach this client (1) or not (0).
//!
//! CLIENT_STATUS says what this client is and how it is set up; it goes out once the server has
//! welcomed us and again whenever it changes. The server passes the flags other players may see
//! on to their clients as PLAYER_STATUS. PERMISSIONS is this player's whole list of permission
//! nodes that start with `oxide`, sent once welcomed and whenever it changes. A message may grow
//! fields at its end in a later version; bytes past the ones known here are ignored.
//!
//! The status flags: bit 0 is the classic walk, bit 1 that the player's pet is a young one, and
//! bits 8 to 15 are the pet itself (`pet::Pet::number`, 0 for none). The server tells the others
//! of the walk only while the player holds `oxide.special.classicwalk`, and of the pet only
//! while they hold `oxide.pets`.
//!
//! Bit 2 ([`FLAG_OXIDE`]) is the server's own in a PLAYER_STATUS: that player's client named
//! itself Oxide ([`crate::hydra::CLIENT_NAME`]) in its CLIENT_STATUS. A client cannot ask for
//! it; the server ignores the bit in a CLIENT_STATUS, where this client sets it all the same.
//! Every Oxide player has it, so each is told of to those who can see them, and told of again
//! with no flags when their channel ends.
//!
//! The pet's name follows the flags in both status messages, as it was typed (its `&` color
//! codes too) and empty for none. It is at the messages' end because it came later: a status
//! from an older peer simply ends before it. The server passes it on with the pet, and only if
//! its chat filter lets the name by.
//!
//! EMOTE_DENIED says the server passed this client's last EMOTE_PLAY of `id` on to nobody: its
//! emote policy does not allow that clip. The plugin decides by the clip's fingerprint
//! ([`emote_fingerprint`]), so this client stops the emote and shows the message.
//!
//! VOICE_CONFIG says whether the server has voice chat ([`VOICE_AVAILABLE`]), whether this
//! player's voice is passed on ([`VOICE_MAY_SPEAK`]), how far a voice carries in blocks (0 for
//! the whole world) and the most bits a second a voice may use. A server without voice chat sends
//! none. VOICE_STATE tells the server whether this player has voice chat on
//! ([`VOICE_LISTENING`]), so that it is sent the voices near it. The voices themselves are
//! VOICE messages, on a realtime channel: [`super::voice`]. Bit 3 of the status flags ([`FLAG_VOICE`]) is the
//! server's own, as [`FLAG_OXIDE`] is: that Oxide player has voice chat on.
//!
//! PET_STATE is where this player's pet is and what it is doing (`pet::sync::Told`): how far
//! it is from where the player stood a moment before, in 32nds of a block, where it looks in
//! 256ths of a turn, and whether it sits, creeps, runs, dances or stays. It goes out as it
//! changes, ten times a second at most. The server passes it on, with the pet, to the players
//! near this one who can see them, and drops a pet further than 16 blocks from its owner.
//!
//! PLAYER_LIST is the server's player list as this player may see it, which Beta has none of:
//! everyone online whom this player can see, and this player, in the server's order
//! ([`ListedPlayer`]). Each has their name, the name chat shows for them where it is another
//! (empty otherwise), and the status flags of theirs that say what they play with:
//! [`FLAG_OXIDE`] and [`FLAG_VOICE`]; and their ping in milliseconds, below 0 where the server
//! does not know it. It comes whole, once welcomed and whenever it changes, so only the latest
//! counts. The tab list is drawn from it, chat completes names from it, and the Oxide players'
//! lines in chat are marked by it.
//!
//! PING comes from the server every few seconds, and this client sends the same id straight
//! back, from the reader thread so that no frame of the game's waits between: the time between is
//! this player's ping in everyone's PLAYER_LIST.

use std::{
    io::{self, Read},
    time::Duration,
};

use crate::pet::sync::Told;

use anyhow::{Context, Result, bail, ensure};

pub const HELLO: u8 = 0x01;
pub const WELCOME: u8 = 0x02;
pub const CLIENT_STATUS: u8 = 0x03;
pub const PLAYER_STATUS: u8 = 0x04;
pub const PET_STATE: u8 = 0x05;
pub const PLAYER_LIST: u8 = 0x06;
pub const PING: u8 = 0x07;
pub const DATAGRAM_OFFER: u8 = 0x08;
pub const DATAGRAM_PATH: u8 = 0x09;
pub const DATAGRAM_PROBE: u8 = 0x0A;
pub const EMOTE_PLAY: u8 = 0x10;
pub const EMOTE_STOP: u8 = 0x11;
pub const EMOTE_DENIED: u8 = 0x12;
pub const PERMISSIONS: u8 = 0x20;
pub const VOICE_CONFIG: u8 = 0x30;
pub const VOICE_STATE: u8 = 0x31;
pub const VOICE: u8 = 0x32;
pub const VOICE_REPORT: u8 = 0x33;

/// The messages [`decode`] reads: the channels a [`super::HydraChannel`] registers for the
/// game. The two a client sends are among them so that a server saying one is caught.
pub const DECODED: [u8; 11] = [
    CLIENT_STATUS,
    PLAYER_STATUS,
    PET_STATE,
    PLAYER_LIST,
    PING,
    EMOTE_PLAY,
    EMOTE_STOP,
    EMOTE_DENIED,
    PERMISSIONS,
    VOICE_CONFIG,
    VOICE_STATE,
];

/// Whether messages of type `kind` are the transport's own, which no channel can be
/// registered for.
pub fn is_transport_message(kind: u8) -> bool {
    matches!(
        kind,
        HELLO | WELCOME | DATAGRAM_OFFER | DATAGRAM_PATH | DATAGRAM_PROBE
    )
}

/// The voice messages' version, in VOICE_CONFIG.
pub const VOICE_VERSION: u8 = 1;
/// VOICE_CONFIG's flags: the server relays voices.
pub const VOICE_AVAILABLE: u8 = 1;
/// VOICE_CONFIG's flags: this player's voice is passed on.
pub const VOICE_MAY_SPEAK: u8 = 2;
/// VOICE_STATE's flags: this player has voice chat on and hears the others.
pub const VOICE_LISTENING: u8 = 1;

pub use crate::hydra_flags::*;

/// Longest token, in bytes.
pub const MAX_TOKEN: usize = 64;
/// Longest emote id, in bytes.
pub const MAX_EMOTE_ID: usize = 64;
/// Largest clip JSON, in bytes.
pub const MAX_CLIP: usize = 256 * 1024;
/// Longest EMOTE_DENIED message, in bytes.
pub const MAX_DENIED_MESSAGE: usize = 256;
/// Longest client name or version, in bytes.
pub const MAX_CLIENT_STRING: usize = 64;
/// Longest pet name, in bytes: `pet::NAME_LENGTH` characters of four bytes each.
pub const MAX_PET_NAME: usize = 128;
/// Longest permission node, in bytes.
pub const MAX_PERMISSION: usize = 128;
/// Most permission nodes in one PERMISSIONS message.
pub const MAX_PERMISSIONS: usize = 256;
/// Longest player name in a PLAYER_LIST, in bytes.
pub const MAX_PLAYER_NAME: usize = 64;
/// Longest display name in a PLAYER_LIST, in bytes.
pub const MAX_DISPLAY_NAME: usize = 256;
/// Most players in one PLAYER_LIST.
pub const MAX_LISTED_PLAYERS: usize = 512;
/// Largest frame either side accepts.
pub const MAX_FRAME: usize = MAX_CLIP + 1024;
/// The WELCOME is empty; anything this big before it is not a Hydra server.
pub const MAX_WELCOME_FRAME: usize = 1024;

#[derive(Debug)]
pub struct Frame {
    pub kind: u8,
    pub payload: Vec<u8>,
}

/// What this client tells the server about itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientStatus<'a> {
    /// The player turned the classic walking animation on.
    pub classic_walk: bool,
    /// The player's pet (`pet::Pet::number`); 0 without one.
    pub pet: u8,
    /// That pet is a young one.
    pub pet_young: bool,
    /// That pet's name as it was typed; empty for none.
    pub pet_name: &'a str,
}

impl ClientStatus<'_> {
    /// The pet's name as it is sent: none without a pet, and no more than the message holds.
    pub fn sent_pet_name(&self) -> &str {
        if self.pet == 0 {
            return "";
        }
        let mut end = self.pet_name.len().min(MAX_PET_NAME);
        while !self.pet_name.is_char_boundary(end) {
            end -= 1;
        }
        &self.pet_name[..end]
    }

    pub fn flags(self) -> u32 {
        let mut flags = FLAG_OXIDE | ((u32::from(self.pet) << PET_SHIFT) & PET_MASK);
        if self.classic_walk {
            flags |= FLAG_CLASSIC_WALK;
        }
        // Without a pet there is none to be young.
        if self.pet_young && self.pet != 0 {
            flags |= FLAG_PET_YOUNG;
        }
        flags
    }
}

/// What the server tells this client about itself and the other players.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// This player's permission nodes that start with `oxide`, replacing any earlier list.
    Permissions(Vec<String>),
    /// The status flags (`FLAG_*`) of the player whose entity is `entity`, and their pet's
    /// name as they typed it (empty for none, and from a server that sends none).
    PlayerStatus {
        entity: i32,
        flags: u32,
        pet_name: String,
    },
    /// Where the pet of the player whose entity is `entity` is, and what it is doing.
    PetState { entity: i32, told: Told },
    /// The player whose entity is `entity` started `clip` (its JSON), `elapsed` ago.
    EmotePlayed {
        entity: i32,
        elapsed: Duration,
        id: String,
        clip: String,
    },
    /// That player's emote ended or was interrupted.
    EmoteStopped { entity: i32 },
    /// This player's emote `id` reached nobody: the server does not allow it.
    EmoteDenied { id: String, message: String },
    /// What the server's voice chat is for this player.
    VoiceConfig(VoiceConfig),
    /// Everyone online this player can see, and this player, replacing any earlier list.
    PlayerList(Vec<ListedPlayer>),
    /// The server wants `id` straight back ([`ping`]), to time this player's connection.
    Ping(i32),
}

/// A server's VOICE_CONFIG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceConfig {
    /// The server relays voices at all.
    pub available: bool,
    /// This player's voice is passed on.
    pub may_speak: bool,
    /// How far a voice carries, in blocks; 0 for the whole world.
    pub range: u16,
    /// The most bits a second this client may code its voice with.
    pub max_bitrate: i32,
}

/// Reads one frame, or `None` at a clean end of stream between frames.
pub fn read_frame(read: &mut impl Read, max: usize) -> io::Result<Option<Frame>> {
    let mut header = [0; 4];
    let mut filled = 0;
    while filled < header.len() {
        match read.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame length {length} outside 1..={max}"),
        ));
    }
    let mut body = vec![0; length];
    read.read_exact(&mut body)?;
    let kind = body.remove(0);
    Ok(Some(Frame {
        kind,
        payload: body,
    }))
}

struct Writer {
    kind: u8,
    payload: Vec<u8>,
}

impl Writer {
    fn new(kind: u8) -> Self {
        Self {
            kind,
            payload: Vec::new(),
        }
    }

    fn byte(mut self, value: u8) -> Self {
        self.payload.push(value);
        self
    }

    fn short(mut self, value: u16) -> Self {
        self.payload.extend(value.to_be_bytes());
        self
    }

    /// A pet's state, as PET_STATE has it.
    fn told(self, told: Told) -> Self {
        let [x, y, z] = told.offset.map(|offset| offset as u16);
        self.short(x)
            .short(y)
            .short(z)
            .byte(told.yaw as u8)
            .byte(told.pitch as u8)
            .byte(told.bits)
    }

    fn int(mut self, value: i32) -> Self {
        self.payload.extend(value.to_be_bytes());
        self
    }

    fn string(mut self, value: &str, max: usize) -> Result<Self> {
        ensure!(
            value.len() <= max.min(usize::from(u16::MAX)),
            "{} bytes is longer than {max}",
            value.len()
        );
        self.payload.extend((value.len() as u16).to_be_bytes());
        self.payload.extend(value.as_bytes());
        Ok(self)
    }

    fn text(mut self, value: &str, max: usize) -> Result<Self> {
        ensure!(
            value.len() <= max,
            "{} bytes is longer than {max}",
            value.len()
        );
        self.payload.extend((value.len() as u32).to_be_bytes());
        self.payload.extend(value.as_bytes());
        Ok(self)
    }

    fn frame(self) -> Vec<u8> {
        let length = self.payload.len() as u32 + 1;
        let mut bytes = Vec::with_capacity(5 + self.payload.len());
        bytes.extend(length.to_be_bytes());
        bytes.push(self.kind);
        bytes.extend(self.payload);
        bytes
    }
}

struct Body<'a>(&'a [u8]);

impl Body<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        ensure!(self.0.len() >= n, "frame ends early");
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into()?))
    }

    fn short(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// A pet's state, as PET_STATE has it.
    fn told(&mut self) -> Result<Told> {
        Ok(Told {
            offset: [
                self.short()? as i16,
                self.short()? as i16,
                self.short()? as i16,
            ],
            yaw: self.byte()? as i8,
            pitch: self.byte()? as i8,
            bits: self.byte()?,
        })
    }

    fn string(&mut self, max: usize) -> Result<String> {
        let length = usize::from(self.short()?);
        ensure!(
            length <= max,
            "string of {length} bytes is longer than {max}"
        );
        Ok(std::str::from_utf8(self.take(length)?)
            .context("string is not UTF-8")?
            .to_owned())
    }

    fn text(&mut self, max: usize) -> Result<String> {
        let length = u32::from_be_bytes(self.take(4)?.try_into()?) as usize;
        ensure!(length <= max, "text of {length} bytes is longer than {max}");
        Ok(std::str::from_utf8(self.take(length)?)
            .context("text is not UTF-8")?
            .to_owned())
    }
}

pub fn hello(token: &str) -> Result<Vec<u8>> {
    Ok(Writer::new(HELLO).string(token, MAX_TOKEN)?.frame())
}

/// What this client is (`client`, `version`) and how it is set up.
pub fn client_status(client: &str, version: &str, status: ClientStatus<'_>) -> Result<Vec<u8>> {
    Ok(Writer::new(CLIENT_STATUS)
        .string(client, MAX_CLIENT_STRING)?
        .string(version, MAX_CLIENT_STRING)?
        .int(status.flags() as i32)
        .string(status.sent_pet_name(), MAX_PET_NAME)?
        .frame())
}

/// Where this client's player's pet is and what it is doing.
pub fn pet_state(told: Told) -> Vec<u8> {
    Writer::new(PET_STATE).told(told).frame()
}

/// This client's player started an emote: its id and its clip's JSON.
pub fn emote_play(id: &str, clip: &str) -> Result<Vec<u8>> {
    Ok(Writer::new(EMOTE_PLAY)
        .string(id, MAX_EMOTE_ID)?
        .text(clip, MAX_CLIP)?
        .frame())
}

/// This client's player's emote ended.
pub fn emote_stop() -> Vec<u8> {
    Writer::new(EMOTE_STOP).frame()
}

/// The answer to the server's PING `id`: the same.
pub fn ping(id: i32) -> Vec<u8> {
    Writer::new(PING).int(id).frame()
}

/// Whether the server's datagrams reach this client, and so whether it is sent realtime
/// messages as datagrams or over the connection.
pub fn datagram_path(reached: bool) -> Vec<u8> {
    Writer::new(DATAGRAM_PATH).byte(u8::from(reached)).frame()
}

/// A probe of the datagram path, to be sent as a [`datagram`]; the server sends it back.
pub fn datagram_probe(id: u32) -> Vec<u8> {
    Writer::new(DATAGRAM_PROBE).int(id as i32).frame()
}

/// The message in `frame` as a datagram: this client's `key`, then the frame without its
/// length.
pub fn datagram(key: u64, frame: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + frame.len().saturating_sub(4));
    bytes.extend(key.to_be_bytes());
    bytes.extend(frame.get(4..).unwrap_or_default());
    bytes
}

/// A server's DATAGRAM_OFFER: this client's key and the server's UDP port.
pub fn read_datagram_offer(frame: &Frame) -> Result<(u64, u16)> {
    let mut body = Body(&frame.payload);
    let key = (u64::from(body.int()? as u32) << 32) | u64::from(body.int()? as u32);
    Ok((key, body.short()?))
}

/// Whether this player has voice chat on, and so is sent the voices near them.
pub fn voice_state(listening: bool) -> Vec<u8> {
    Writer::new(VOICE_STATE)
        .byte(if listening { VOICE_LISTENING } else { 0 })
        .frame()
}

/// What a server frame says, if it is one this client acts on.
pub fn decode(frame: &Frame) -> Result<Option<Event>> {
    let mut body = Body(&frame.payload);
    Ok(match frame.kind {
        EMOTE_PLAY => {
            let entity = body.int()?;
            let elapsed = body.int()?;
            ensure!(elapsed >= 0, "negative elapsed time");
            Some(Event::EmotePlayed {
                entity,
                elapsed: Duration::from_millis(elapsed as u64),
                id: body.string(MAX_EMOTE_ID)?,
                clip: body.text(MAX_CLIP)?,
            })
        }
        EMOTE_STOP => Some(Event::EmoteStopped {
            entity: body.int()?,
        }),
        PLAYER_STATUS => Some(Event::PlayerStatus {
            entity: body.int()?,
            flags: body.int()? as u32,
            // An older server's status ends here.
            pet_name: if body.0.is_empty() {
                String::new()
            } else {
                body.string(MAX_PET_NAME)?
            },
        }),
        PET_STATE => {
            let (entity, told) = (body.int()?, body.told()?);
            // Further from its owner than the server lets a pet be: not a state to draw by.
            told.within_reach()
                .then_some(Event::PetState { entity, told })
        }
        PERMISSIONS => {
            let count = usize::from(body.short()?);
            ensure!(
                count <= MAX_PERMISSIONS,
                "{count} permission nodes are more than {MAX_PERMISSIONS}"
            );
            let mut nodes = Vec::with_capacity(count);
            for _ in 0..count {
                nodes.push(body.string(MAX_PERMISSION)?);
            }
            Some(Event::Permissions(nodes))
        }
        VOICE_CONFIG => {
            // A later version's config: this client does not know what it says.
            if body.byte()? != VOICE_VERSION {
                return Ok(None);
            }
            let flags = body.byte()?;
            let available = flags & VOICE_AVAILABLE != 0;
            Some(Event::VoiceConfig(VoiceConfig {
                available,
                may_speak: available && flags & VOICE_MAY_SPEAK != 0,
                range: body.short()?,
                max_bitrate: body.int()?,
            }))
        }
        PLAYER_LIST => {
            let count = usize::from(body.short()?);
            ensure!(
                count <= MAX_LISTED_PLAYERS,
                "{count} listed players are more than {MAX_LISTED_PLAYERS}"
            );
            let mut players = Vec::with_capacity(count);
            for _ in 0..count {
                players.push(ListedPlayer {
                    name: body.string(MAX_PLAYER_NAME)?,
                    display_name: body.string(MAX_DISPLAY_NAME)?,
                    flags: body.int()? as u32,
                    ping: u16::try_from(body.short()? as i16).ok(),
                });
            }
            Some(Event::PlayerList(players))
        }
        PING => Some(Event::Ping(body.int()?)),
        EMOTE_DENIED => Some(Event::EmoteDenied {
            id: body.string(MAX_EMOTE_ID)?,
            message: body.string(MAX_DENIED_MESSAGE)?,
        }),
        CLIENT_STATUS | VOICE_STATE => {
            bail!("the server sent a client's message {}", frame.kind)
        }
        // A later server's message this client does not know.
        _ => None,
    })
}

/// An emote's fingerprint, as the plugin's `EmoteHash` makes it to decide whether the server
/// passes the emote on: SHA-256, in lower-case hex, of the clip's JSON as it is sent
/// ([`emote_play`]'s clip, `Clip.source`) with the whitespace between tokens and a leading
/// byte-order mark taken out. Whitespace inside strings is kept.
#[cfg_attr(not(test), allow(dead_code))]
pub fn emote_fingerprint(clip: &str) -> String {
    let clip = clip.strip_prefix('\u{feff}').unwrap_or(clip);
    let mut canonical = String::with_capacity(clip.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in clip.chars() {
        if in_string {
            canonical.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            continue;
        }
        in_string = c == '"';
        canonical.push(c);
    }
    ring::digest::digest(&ring::digest::SHA256, canonical.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The server's side: for a world hosted for friends (`p2p::hub`), and for tests that stand
/// in for the plugin, which alone use some of it.
#[cfg_attr(not(test), allow(dead_code))]
pub mod server {
    use super::*;

    pub fn welcome() -> Vec<u8> {
        Writer::new(WELCOME).frame()
    }

    /// The server's UDP port and the key the client's datagrams start with.
    pub fn datagram_offer(key: u64, port: u16) -> Vec<u8> {
        Writer::new(DATAGRAM_OFFER)
            .int((key >> 32) as i32)
            .int(key as i32)
            .short(port)
            .frame()
    }

    /// Whether a client's DATAGRAM_PATH says the server's datagrams reach it.
    pub fn read_datagram_path(frame: &Frame) -> Result<bool> {
        ensure!(
            frame.kind == DATAGRAM_PATH,
            "expected DATAGRAM_PATH, got {}",
            frame.kind
        );
        Ok(Body(&frame.payload).byte()? == 1)
    }

    pub fn emote_played(entity: i32, elapsed_ms: i32, id: &str, clip: &str) -> Result<Vec<u8>> {
        Ok(Writer::new(EMOTE_PLAY)
            .int(entity)
            .int(elapsed_ms)
            .string(id, MAX_EMOTE_ID)?
            .text(clip, MAX_CLIP)?
            .frame())
    }

    pub fn emote_stopped(entity: i32) -> Vec<u8> {
        Writer::new(EMOTE_STOP).int(entity).frame()
    }

    pub fn emote_denied(id: &str, message: &str) -> Result<Vec<u8>> {
        Ok(Writer::new(EMOTE_DENIED)
            .string(id, MAX_EMOTE_ID)?
            .string(message, MAX_DENIED_MESSAGE)?
            .frame())
    }

    pub fn player_status(entity: i32, flags: u32) -> Vec<u8> {
        player_status_named(entity, flags, "").expect("no name is short enough")
    }

    /// A player's status with their pet's name.
    pub fn player_status_named(entity: i32, flags: u32, pet_name: &str) -> Result<Vec<u8>> {
        Ok(Writer::new(PLAYER_STATUS)
            .int(entity)
            .int(flags as i32)
            .string(pet_name, MAX_PET_NAME)?
            .frame())
    }

    /// The players this one may see.
    pub fn player_list(players: &[ListedPlayer]) -> Result<Vec<u8>> {
        let mut writer = Writer::new(PLAYER_LIST).short(players.len() as u16);
        for player in players {
            writer = writer
                .string(&player.name, MAX_PLAYER_NAME)?
                .string(&player.display_name, MAX_DISPLAY_NAME)?
                .int(player.flags as i32)
                .short(
                    player
                        .ping
                        .map_or(u16::MAX, |ping| ping.min(i16::MAX as u16)),
                );
        }
        Ok(writer.frame())
    }

    /// Another player's pet's state.
    pub fn pet_state_of(entity: i32, told: Told) -> Vec<u8> {
        Writer::new(PET_STATE).int(entity).told(told).frame()
    }

    /// The state in a client's PET_STATE.
    pub fn read_pet_state(frame: &Frame) -> Result<Told> {
        ensure!(
            frame.kind == PET_STATE,
            "expected PET_STATE, got {}",
            frame.kind
        );
        Body(&frame.payload).told()
    }

    pub fn voice_config(available: bool, may_speak: bool, range: u16, max_bitrate: i32) -> Vec<u8> {
        let flags =
            (u8::from(available) * VOICE_AVAILABLE) | (u8::from(may_speak) * VOICE_MAY_SPEAK);
        Writer::new(VOICE_CONFIG)
            .byte(VOICE_VERSION)
            .byte(flags)
            .short(range)
            .int(max_bitrate)
            .byte(20)
            .frame()
    }

    /// Whether a client's VOICE_STATE says it listens.
    pub fn read_voice_state(frame: &Frame) -> Result<bool> {
        ensure!(
            frame.kind == VOICE_STATE,
            "expected VOICE_STATE, got {}",
            frame.kind
        );
        Ok(Body(&frame.payload).byte()? & VOICE_LISTENING != 0)
    }

    pub fn permissions(nodes: &[&str]) -> Result<Vec<u8>> {
        let mut writer = Writer::new(PERMISSIONS).short(nodes.len() as u16);
        for node in nodes {
            writer = writer.string(node, MAX_PERMISSION)?;
        }
        Ok(writer.frame())
    }

    /// The client name, version, flags and pet name of a client's CLIENT_STATUS.
    pub fn read_client_status(frame: &Frame) -> Result<(String, String, u32, String)> {
        ensure!(
            frame.kind == CLIENT_STATUS,
            "expected CLIENT_STATUS, got {}",
            frame.kind
        );
        let mut body = Body(&frame.payload);
        Ok((
            body.string(MAX_CLIENT_STRING)?,
            body.string(MAX_CLIENT_STRING)?,
            body.int()? as u32,
            body.string(MAX_PET_NAME)?,
        ))
    }

    /// The token in a client's HELLO.
    pub fn read_hello(frame: &Frame) -> Result<String> {
        ensure!(frame.kind == HELLO, "expected HELLO, got {}", frame.kind);
        Body(&frame.payload).string(MAX_TOKEN)
    }

    /// The id and clip of a client's EMOTE_PLAY.
    pub fn read_emote_play(frame: &Frame) -> Result<(String, String)> {
        ensure!(
            frame.kind == EMOTE_PLAY,
            "expected EMOTE_PLAY, got {}",
            frame.kind
        );
        let mut body = Body(&frame.payload);
        Ok((body.string(MAX_EMOTE_ID)?, body.text(MAX_CLIP)?))
    }
}

#[cfg(test)]
mod tests;
