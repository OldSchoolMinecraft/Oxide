//! Voice chat's own stream on the Hydra connection, mirroring `VoiceProtocol.java` in the
//! HydraProtocol plugin.
//!
//! Once the server's VOICE_CONFIG ([`super::channel::VoiceConfig`]) says it has voice chat, the
//! client opens a second TCPModem stream beside the channel's and says [`HELLO`] on it. From then
//! on this player's voice goes up it and the voices this player is to hear come down it; nothing
//! else does. So a big message on the channel's stream (an emote's clip) never holds a voice up,
//! the game's own connection carries none of it, and the stream is weighted ([`WEIGHT`]) so that
//! its frames go first when both have data waiting. The framing is the channel's
//! ([`super::channel::read_frame`]):
//!
//! | type | name  | client → server            | server → client                        |
//! |------|-------|----------------------------|----------------------------------------|
//! | 0x01 | HELLO | u8 version                 |                                        |
//! | 0x02 | FRAME | u16 seq, u8 flags, opus    | i32 entity, u16 seq, u8 flags, opus    |
//!
//! `seq` counts a speaker's frames and wraps; [`FRAME_END`] marks the last frame before the
//! speaker stopped. `opus` is one Opus packet: mono, 48 kHz, 20 ms. The server passes a frame on
//! only to the players near the speaker who can see them and have voice chat on, and drops the
//! oldest of a listener's voices rather than send them late; a gap in `seq` is a frame it dropped.
//!
//! Neither direction waits on the other: frames to send queue for a writer thread, which drops
//! the oldest when the connection falls behind ([`VoiceLink::send`]), and a reader thread hands
//! each frame heard to the game's voice chat as it arrives.

use std::{
    collections::VecDeque,
    io::{BufReader, Read, Write},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

use anyhow::{Context, Result, ensure};
use tcpmodem::{Multiplexer, VirtualStream};

use super::channel::{self, Frame, VOICE_VERSION};

pub const HELLO: u8 = 0x01;
pub const FRAME: u8 = 0x02;
/// A frame's flags: the last before the speaker stopped.
pub const FRAME_END: u8 = 1;
/// The largest Opus packet either side passes on.
pub const MAX_OPUS: usize = 512;
/// The largest frame on the voice stream.
pub const MAX_FRAME: usize = MAX_OPUS + 16;
/// The voice stream's share of the connection beside the channel's (whose weight is 1).
pub const WEIGHT: u16 = 16;
/// Frames waiting for the writer: 160 ms. Past this the oldest go, as late speech is worse
/// than a gap the listener's decoder fills.
const OUTGOING_LIMIT: usize = 8;

pub fn hello() -> Vec<u8> {
    let mut frame = 2_u32.to_be_bytes().to_vec();
    frame.extend([HELLO, VOICE_VERSION]);
    frame
}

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
    bytes.push(FRAME);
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
    if frame.kind != FRAME {
        // A later server's message.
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

/// Frames waiting for the writer, oldest first.
struct Outgoing {
    frames: Mutex<(VecDeque<Vec<u8>>, bool)>,
    ready: Condvar,
}

/// This client's voice stream, open. Dropping it closes the stream; the channel goes on.
pub struct VoiceLink {
    stream: Arc<VirtualStream>,
    outgoing: Arc<Outgoing>,
    open: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
}

/// `Read` for the stream the reader shares with the writer.
struct Incoming(Arc<VirtualStream>);

impl Read for Incoming {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        (&*self.0).read(buf)
    }
}

impl VoiceLink {
    /// Opens the voice stream on the channel's connection, says HELLO, and hands each frame heard
    /// to `heard` on a reader thread of its own.
    pub fn open(mux: &Multiplexer, heard: impl FnMut(Heard) + Send + 'static) -> Result<Self> {
        let stream = Arc::new(
            mux.create_stream()
                .context("Cannot open the voice stream")?,
        );
        let _ = stream.set_weight(WEIGHT);
        (&*stream).write_all(&hello())?;
        (&*stream).flush()?;
        let open = Arc::new(AtomicBool::new(true));
        let outgoing = Arc::new(Outgoing {
            frames: Mutex::new((VecDeque::new(), false)),
            ready: Condvar::new(),
        });

        let mut heard = heard;
        let reader_open = open.clone();
        let mut incoming = BufReader::new(Incoming(stream.clone()));
        thread::Builder::new()
            .name("hydra-voice-reader".into())
            .spawn(move || {
                loop {
                    let frame = match channel::read_frame(&mut incoming, MAX_FRAME) {
                        Ok(Some(frame)) => frame,
                        Ok(None) => break,
                        Err(error) => {
                            if reader_open.load(Ordering::Acquire) {
                                eprintln!("Voice stream read failed: {error}");
                            }
                            break;
                        }
                    };
                    match decode(&frame) {
                        Ok(Some(voice)) => heard(voice),
                        Ok(None) => {}
                        Err(error) => {
                            eprintln!("Voice stream: bad frame from the server: {error:#}");
                            break;
                        }
                    }
                }
                reader_open.store(false, Ordering::Release);
            })
            .context("Could not start the voice reader thread")?;

        let writer_stream = stream.clone();
        let writer_queue = outgoing.clone();
        let writer_open = open.clone();
        thread::Builder::new()
            .name("hydra-voice-writer".into())
            .spawn(move || {
                loop {
                    let frame = {
                        let mut queue = writer_queue
                            .frames
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        loop {
                            if queue.1 {
                                return;
                            }
                            if let Some(frame) = queue.0.pop_front() {
                                break frame;
                            }
                            queue = writer_queue
                                .ready
                                .wait(queue)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let mut out = &*writer_stream;
                    if out.write_all(&frame).and_then(|()| out.flush()).is_err() {
                        writer_open.store(false, Ordering::Release);
                        return;
                    }
                }
            })
            .context("Could not start the voice writer thread")?;

        Ok(Self {
            stream,
            outgoing,
            open,
            dropped: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Queues a frame ([`frame`]); never blocks. When the writer has fallen behind, the oldest
    /// waiting frame is dropped to make room, and false is returned.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        if !self.is_open() {
            return false;
        }
        let mut queue = self
            .outgoing
            .frames
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut kept = true;
        while queue.0.len() >= OUTGOING_LIMIT {
            queue.0.pop_front();
            self.dropped.fetch_add(1, Ordering::Relaxed);
            kept = false;
        }
        queue.0.push_back(frame);
        drop(queue);
        self.outgoing.ready.notify_one();
        kept
    }

    /// Whether the stream is still open both ways.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire) && self.stream.is_open()
    }

    /// How many frames were dropped because the connection fell behind.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for VoiceLink {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
        self.outgoing
            .frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1 = true;
        self.outgoing.ready.notify_all();
        self.stream.close();
    }
}

/// The server's side, for tests that stand in for the plugin.
#[cfg(test)]
pub mod server {
    use super::*;

    /// Another player's frame, as the server passes it on.
    pub fn heard(entity: i32, seq: u16, flags: u8, opus: &[u8]) -> Vec<u8> {
        let length = (1 + 4 + 2 + 1 + opus.len()) as u32;
        let mut bytes = Vec::new();
        bytes.extend(length.to_be_bytes());
        bytes.push(FRAME);
        bytes.extend(entity.to_be_bytes());
        bytes.extend(seq.to_be_bytes());
        bytes.push(flags);
        bytes.extend(opus);
        bytes
    }

    /// The seq, flags and packet of a client's frame.
    pub fn read_frame(frame: &Frame) -> Result<(u16, u8, Vec<u8>)> {
        ensure!(
            frame.kind == FRAME,
            "expected a voice FRAME, got {}",
            frame.kind
        );
        ensure!(frame.payload.len() > 3, "frame without a packet");
        Ok((
            u16::from_be_bytes(frame.payload[..2].try_into()?),
            frame.payload[2],
            frame.payload[3..].to_vec(),
        ))
    }
}

#[cfg(test)]
mod tests;
