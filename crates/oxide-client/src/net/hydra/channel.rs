//! The Hydra channel protocol (version 1): framed messages on the one TCPModem stream the client
//! opens after the handshake. It mirrors `ChannelProtocol.java` in the HydraProtocol plugin.
//!
//! Every frame is `u32 length` (the bytes after it, 1..=[`MAX_FRAME`]), `u8 type`, then the
//! payload, big-endian. A string is a u16 byte length and UTF-8; a text is a u32 byte length and
//! UTF-8. Unknown frame types are skipped, so a later server can add messages.
//!
//! | type | name          | client → server      | server → client                          |
//! |------|---------------|----------------------|------------------------------------------|
//! | 0x01 | HELLO         | string token         |                                          |
//! | 0x02 | WELCOME       |                      | (empty): the token was accepted          |
//! | 0x03 | CLIENT_STATUS | string client, string version, i32 flags |                      |
//! | 0x04 | PLAYER_STATUS |                      | i32 entity, i32 flags                    |
//! | 0x10 | EMOTE_PLAY    | string id, text clip | i32 entity, i32 elapsed ms, string id, text clip |
//! | 0x11 | EMOTE_STOP    | (empty)              | i32 entity                               |
//! | 0x20 | PERMISSIONS   |                      | u16 count, count × string node           |
//!
//! CLIENT_STATUS says what this client is and how it is set up; it goes out once the server has
//! welcomed us and again whenever it changes. The server passes the flags other players may see
//! on to their clients as PLAYER_STATUS. PERMISSIONS is this player's whole list of permission
//! nodes that start with `oxide`, sent once welcomed and whenever it changes. A message may grow
//! fields at its end in a later version; bytes past the ones known here are ignored.

use std::{
    io::{self, Read},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};

pub const HELLO: u8 = 0x01;
pub const WELCOME: u8 = 0x02;
pub const CLIENT_STATUS: u8 = 0x03;
pub const PLAYER_STATUS: u8 = 0x04;
pub const EMOTE_PLAY: u8 = 0x10;
pub const EMOTE_STOP: u8 = 0x11;
pub const PERMISSIONS: u8 = 0x20;

/// Status flag: the player walks with the classic animation.
pub const FLAG_CLASSIC_WALK: u32 = 1;

/// Longest token, in bytes.
pub const MAX_TOKEN: usize = 64;
/// Longest emote id, in bytes.
pub const MAX_EMOTE_ID: usize = 64;
/// Largest clip JSON, in bytes.
pub const MAX_CLIP: usize = 256 * 1024;
/// Longest client name or version, in bytes.
pub const MAX_CLIENT_STRING: usize = 64;
/// Longest permission node, in bytes.
pub const MAX_PERMISSION: usize = 128;
/// Most permission nodes in one PERMISSIONS message.
pub const MAX_PERMISSIONS: usize = 256;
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
pub struct ClientStatus {
    /// The player turned the classic walking animation on.
    pub classic_walk: bool,
}

impl ClientStatus {
    pub fn flags(self) -> u32 {
        if self.classic_walk {
            FLAG_CLASSIC_WALK
        } else {
            0
        }
    }
}

/// What the server tells this client about itself and the other players.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// This player's permission nodes that start with `oxide`, replacing any earlier list.
    Permissions(Vec<String>),
    /// The status flags (`FLAG_*`) of the player whose entity is `entity`.
    PlayerStatus { entity: i32, flags: u32 },
    /// The player whose entity is `entity` started `clip` (its JSON), `elapsed` ago.
    EmotePlayed {
        entity: i32,
        elapsed: Duration,
        id: String,
        clip: String,
    },
    /// That player's emote ended or was interrupted.
    EmoteStopped { entity: i32 },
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

    #[cfg(test)]
    fn short(mut self, value: u16) -> Self {
        self.payload.extend(value.to_be_bytes());
        self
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
pub fn client_status(client: &str, version: &str, status: ClientStatus) -> Result<Vec<u8>> {
    Ok(Writer::new(CLIENT_STATUS)
        .string(client, MAX_CLIENT_STRING)?
        .string(version, MAX_CLIENT_STRING)?
        .int(status.flags() as i32)
        .frame())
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
        }),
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
        WELCOME => None,
        HELLO | CLIENT_STATUS => bail!("the server sent a client's message {}", frame.kind),
        // A later server's message this client does not know.
        _ => None,
    })
}

/// The server's side, for tests that stand in for the plugin.
#[cfg(test)]
pub mod server {
    use super::*;

    pub fn welcome() -> Vec<u8> {
        Writer::new(WELCOME).frame()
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

    pub fn player_status(entity: i32, flags: u32) -> Vec<u8> {
        Writer::new(PLAYER_STATUS)
            .int(entity)
            .int(flags as i32)
            .frame()
    }

    pub fn permissions(nodes: &[&str]) -> Result<Vec<u8>> {
        let mut writer = Writer::new(PERMISSIONS).short(nodes.len() as u16);
        for node in nodes {
            writer = writer.string(node, MAX_PERMISSION)?;
        }
        Ok(writer.frame())
    }

    /// The client name, version and flags of a client's CLIENT_STATUS.
    pub fn read_client_status(frame: &Frame) -> Result<(String, String, u32)> {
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
