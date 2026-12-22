//! Voice chat's messages on the Hydra channel, mirroring `VoiceProtocol.java` in the
//! HydraProtocol plugin.
//!
//! Once the server's VOICE_CONFIG ([`super::channel::VoiceConfig`]) says it has voice chat and
//! this player has it on, this player's voice goes to the server as VOICE messages and the
//! voices this player is to hear come back the same way:
//!
//! | type | name         | client → server         | server → client                     |
//! |------|--------------|-------------------------|-------------------------------------|
//! | 0x32 | VOICE        | u16 seq, u8 flags, opus | i32 entity, u16 seq, u8 flags, opus |
//! | 0x33 | VOICE_REPORT |                         | u16 expected, u16 received          |
//!
//! VOICE is a realtime channel ([`super::transport::Delivery::Realtime`]): its messages are UDP
//! datagrams wherever those pass between this client and the server, so a lost one never
//! holds the next up, and frames on the channel's TCP connection where they do not. A big
//! message there (an emote's clip) can then delay a voice, which a datagram never waits for.
//! Either way the game's own connection carries none of it.
//!
//! `seq` counts a speaker's frames and wraps; [`FRAME_END`] marks the last frame before the
//! speaker stopped. `opus` is one Opus packet: mono, 48 kHz, 20 ms. The server passes a frame on
//! only to the players near the speaker who can see them and have voice chat on, and drops the
//! oldest of a listener's voices rather than send them late; a gap in `seq` is a lost frame.
//!
//! VOICE_REPORT says how this client's own frames fared on their way to the server: of
//! `expected` sent in the last two seconds of speaking, `received` came. It is sent only when
//! some were lost. Datagrams give no other sign that the connection cannot carry the voice,
//! so [`VoiceLink::dropped`] counts them with the frames dropped here, and the voice is coded
//! with fewer bits while it rises.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use anyhow::{Result, ensure};

use super::{
    channel::{Frame, VOICE, VOICE_REPORT},
    transport::{Channels, Delivery, Link},
};

/// A frame's flags: the last before the speaker stopped.
pub const FRAME_END: u8 = 1;
/// The largest Opus packet either side passes on.
pub const MAX_OPUS: usize = 512;
/// The largest VOICE payload either side accepts.
pub const MAX_PAYLOAD: usize = MAX_OPUS + 16;
// A voice always fits one datagram.
const _: () = assert!(MAX_PAYLOAD <= super::transport::MAX_REALTIME_PAYLOAD);
/// A report of fewer lost frames than one in this many is the network's ordinary loss, which
/// the decoder covers; more means the connection cannot carry the voice.
const TOLERATED_LOSS: u64 = 20;

/// One frame of this player's voice.
pub fn frame(seq: u16, flags: u8, opus: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        !opus.is_empty() && opus.len() <= MAX_OPUS,
        "a voice packet of {} bytes",
        opus.len()
    );
    let length = (1 + 2 + 1 + opus.len()) as u32;
    let mut bytes = Vec::with_capacity(4 + length as usize);
    bytes.extend(length.to_be_bytes());
    bytes.push(VOICE);
    bytes.extend(seq.to_be_bytes());
    bytes.push(flags);
    bytes.extend(opus);
    Ok(bytes)
}

/// Another player's voice frame, as the server passed it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub entity: i32,
    pub seq: u16,
    pub flags: u8,
    pub opus: Vec<u8>,
}

/// What a frame from the server says: a voice, or nothing this client knows.
pub fn decode(frame: &Frame) -> Result<Option<Heard>> {
    if frame.kind != VOICE {
        // Another channel's message.
        return Ok(None);
    }
    let payload = &frame.payload;
    ensure!(payload.len() > 7, "voice frame without a packet");
    ensure!(
        payload.len() - 7 <= MAX_OPUS,
        "voice packet of {} bytes",
        payload.len() - 7
    );
    Ok(Some(Heard {
        entity: i32::from_be_bytes(payload[..4].try_into()?),
        seq: u16::from_be_bytes(payload[4..6].try_into()?),
        flags: payload[6],
        opus: payload[7..].to_vec(),
    }))
}

/// A server's VOICE_REPORT: how many of this client's frames it expected, and how many came.
pub fn read_report(frame: &Frame) -> Result<(u16, u16)> {
    let payload = &frame.payload;
    ensure!(
        payload.len() >= 4,
        "a voice report of {} bytes",
        payload.len()
    );
    Ok((
        u16::from_be_bytes(payload[..2].try_into()?),
        u16::from_be_bytes(payload[2..4].try_into()?),
    ))
}

/// Voice chat open on a channel: the voice channels are registered while it lives. Dropping
/// it closes them; the channel's connection goes on.
pub struct VoiceLink {
    link: Link,
    channels: Arc<Channels>,
    /// This client's frames the server said never reached it.
    lost: Arc<AtomicU64>,
}

impl VoiceLink {
    /// Registers the voice channels on `link`'s connection; each frame heard is handed to
    /// `heard` on the network thread it arrived on.
    pub fn open(
        link: Link,
        channels: Arc<Channels>,
        heard: impl FnMut(Heard) + Send + 'static,
    ) -> Result<Self> {
        // Voices arrive on the datagram thread or, without datagrams, the connection's.
        let heard = Mutex::new(heard);
        channels.register(VOICE, Delivery::Realtime, MAX_PAYLOAD, move |frame| {
            if let Some(voice) = decode(frame)? {
                (heard.lock().unwrap_or_else(|e| e.into_inner()))(voice);
            }
            Ok(())
        })?;
        let lost = Arc::new(AtomicU64::new(0));
        let reported = lost.clone();
        let registered = channels.register(VOICE_REPORT, Delivery::Reliable, 64, move |frame| {
            let (expected, received) = read_report(frame)?;
            let missing = u64::from(expected.saturating_sub(received));
            if missing * TOLERATED_LOSS > u64::from(expected) {
                reported.fetch_add(missing, Ordering::Relaxed);
            }
            Ok(())
        });
        if let Err(error) = registered {
            channels.unregister(VOICE);
            return Err(error);
        }
        Ok(Self {
            link,
            channels,
            lost,
        })
    }

    /// Sends a frame ([`frame`]) at once or not at all; never blocks. False when it, or an
    /// older one it pushed out, was lost because the connection fell behind.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        self.link.send_realtime(frame)
    }

    /// Whether the channel's connection is still open.
    pub fn is_open(&self) -> bool {
        self.link.is_open()
    }

    /// How many of this client's frames were lost because the connection could not carry
    /// them: those dropped here, and those the server reported missing beyond ordinary loss.
    pub fn dropped(&self) -> u64 {
        self.link.realtime_dropped() + self.lost.load(Ordering::Relaxed)
    }

    /// Whether voices travel as datagrams now (true) or over the channel's connection.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn uses_datagrams(&self) -> bool {
        self.link.uses_datagrams()
    }
}

impl Drop for VoiceLink {
    fn drop(&mut self) {
        self.channels.unregister(VOICE);
        self.channels.unregister(VOICE_REPORT);
    }
}

/// The server's side: for a world hosted for friends (`p2p::hub`), and for tests that stand
/// in for the plugin, which alone use some of it.
#[cfg_attr(not(test), allow(dead_code))]
pub mod server {
    use super::*;

    /// Another player's frame, as the server passes it on.
    pub fn heard(entity: i32, seq: u16, flags: u8, opus: &[u8]) -> Vec<u8> {
        let length = (1 + 4 + 2 + 1 + opus.len()) as u32;
        let mut bytes = Vec::new();
        bytes.extend(length.to_be_bytes());
        bytes.push(VOICE);
        bytes.extend(entity.to_be_bytes());
        bytes.extend(seq.to_be_bytes());
        bytes.push(flags);
        bytes.extend(opus);
        bytes
    }

    /// The seq, flags and packet of a client's frame.
    pub fn read_frame(frame: &Frame) -> Result<(u16, u8, Vec<u8>)> {
        ensure!(frame.kind == VOICE, "expected a VOICE, got {}", frame.kind);
        ensure!(frame.payload.len() > 3, "frame without a packet");
        Ok((
            u16::from_be_bytes(frame.payload[..2].try_into()?),
            frame.payload[2],
            frame.payload[3..].to_vec(),
        ))
    }

    /// How many of a client's frames came, of how many it sent.
    pub fn report(expected: u16, received: u16) -> Vec<u8> {
        let mut bytes = 5_u32.to_be_bytes().to_vec();
        bytes.push(VOICE_REPORT);
        bytes.extend(expected.to_be_bytes());
        bytes.extend(received.to_be_bytes());
        bytes
    }
}

#[cfg(test)]
mod tests;
