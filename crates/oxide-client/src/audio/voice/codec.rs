//! Opus for voice chat: mono, 48 kHz, 20 ms frames, tuned for speech over a network.

use anyhow::{Context, Result};
use opus_pure::{Application, OpusDecoder, OpusEncoder, Signal};

/// Voices are coded at this rate, whatever the microphone or speakers run at.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples in a frame: 20 ms.
pub const FRAME: usize = (SAMPLE_RATE / 50) as usize;
/// A frame's length.
pub const FRAME_SECONDS: f32 = FRAME as f32 / SAMPLE_RATE as f32;

/// The bitrates the Quality setting offers, low to high.
pub const BITRATES: [i32; 3] = [16_000, 24_000, 32_000];
/// The least a voice is ever coded with, when the connection is struggling.
pub const MIN_BITRATE: i32 = 10_000;

/// Codes this player's voice.
pub struct Encoder {
    inner: OpusEncoder,
    packet: Vec<u8>,
}

impl Encoder {
    pub fn new(bitrate: i32) -> Result<Self> {
        let mut inner = OpusEncoder::new(SAMPLE_RATE as i32, 1, Application::Voip)
            .context("Could not start the voice encoder")?;
        inner.signal_type = Some(Signal::Voice);
        // In-band FEC lets a listener rebuild a frame the server dropped from the next one.
        inner.use_inband_fec = true;
        inner.packet_loss_perc = 10;
        // Speech near the top of what the pure-Rust encoder does cheaply.
        inner.complexity = 7;
        inner.bitrate_bps = bitrate.max(MIN_BITRATE);
        Ok(Self {
            inner,
            packet: vec![0; opus_pure::MAX_PACKET_BYTES],
        })
    }

    pub fn bitrate(&self) -> i32 {
        self.inner.bitrate_bps
    }

    pub fn set_bitrate(&mut self, bitrate: i32) {
        self.inner.bitrate_bps = bitrate.max(MIN_BITRATE);
    }

    /// Forgets the voice before, so a new burst of speech does not start from the last one's tail.
    pub fn reset(&mut self) {
        let _ = self.inner.reset_state();
    }

    /// One frame of samples, as one packet.
    pub fn encode(&mut self, frame: &[f32; FRAME]) -> Result<&[u8]> {
        let n = self
            .inner
            .encode(frame, FRAME, &mut self.packet)
            .context("Voice encoding failed")?;
        Ok(&self.packet[..n])
    }
}

/// Turns one speaker's packets back into samples, and fills in for the ones that never came.
pub struct Decoder {
    inner: OpusDecoder,
}

impl Decoder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            inner: OpusDecoder::new(SAMPLE_RATE as i32, 1)
                .context("Could not start the voice decoder")?,
        })
    }

    /// The packet's samples. A packet that cannot be read is concealed instead.
    pub fn decode(&mut self, packet: &[u8], out: &mut [f32; FRAME]) {
        if self.inner.decode(packet, FRAME, out).is_err() {
            self.conceal(out);
        }
    }

    /// The frame before `next`, rebuilt from the copy of it `next` carries (in-band FEC), or
    /// concealed where it carries none.
    pub fn recover(&mut self, next: &[u8], out: &mut [f32; FRAME]) {
        if self.inner.decode_fec(next, FRAME, out).is_err() {
            self.conceal(out);
        }
    }

    /// A frame that never came, guessed from the ones before (packet-loss concealment).
    pub fn conceal(&mut self, out: &mut [f32; FRAME]) {
        if self.inner.decode(&[], FRAME, out).is_err() {
            out.fill(0.);
        }
    }

    /// Starts afresh, for a new burst of speech.
    pub fn reset(&mut self) {
        let _ = self.inner.reset_state();
    }
}
