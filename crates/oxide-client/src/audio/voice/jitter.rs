//! One speaker's voice between the network and the speakers: packets held just long enough to
//! smooth out how unevenly they arrive, then decoded in order, 20 ms at a time, as the audio
//! thread asks for them.
//!
//! How long a packet is held adapts to the connection: twice the spread seen in arrival times,
//! from 40 ms on a steady link to 200 ms on a ragged one. A packet that never comes (the server
//! drops the oldest of a listener's voices when the connection falls behind) is rebuilt from the
//! copy of it the next one carries, where that has arrived, or else guessed from the ones before
//! (Opus's concealment). One that comes after its turn is thrown away rather than played late,
//! and when too much has piled up behind a stall the oldest is skipped, so the voice catches up
//! instead of lagging for the rest of the conversation.

use std::collections::BTreeMap;

use web_time::{Duration, Instant};

use super::codec::{Decoder, FRAME, FRAME_SECONDS};

/// The least that is held before a burst of speech plays: 40 ms.
pub const MIN_TARGET: usize = 2;
/// The most: 200 ms.
pub const MAX_TARGET: usize = 10;
/// Past this many packets waiting the oldest go: half a second.
pub const MAX_BUFFER: usize = 25;
/// Frames concealed in a row before the speaker is taken to have stopped.
const MAX_CONCEALED: u32 = 5;
/// A burst that never fills the buffer plays anyway once nothing more has come for this long.
const BUFFER_PATIENCE: Duration = Duration::from_millis(80);
/// A frame louder than this counts as speech, for the speaking indicator.
const VOICED_DB: f32 = -55.;
/// The indicator stays lit this long after the last frame of speech.
const SPEAKING_FOR: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Nothing to play.
    Idle,
    /// A burst has begun arriving and is held until enough of it is here.
    Buffering,
    Playing,
}

/// How the voice has fared, for the F3 screen and the tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub received: u64,
    pub played: u64,
    /// Lost frames rebuilt from the next packet's copy.
    pub recovered: u64,
    /// Lost frames guessed at.
    pub concealed: u64,
    /// Frames that came after their turn.
    pub late: u64,
    /// Frames skipped to catch up after a stall.
    pub skipped: u64,
}

struct Packet {
    opus: Vec<u8>,
}

pub struct Jitter {
    decoder: Decoder,
    /// Waiting packets, by their sequence number extended past 16 bits.
    packets: BTreeMap<u64, Packet>,
    state: State,
    /// The next frame to play; frames before it are late.
    next: u64,
    /// The highest sequence number seen, extended.
    highest: Option<u64>,
    /// The last frame of the burst, where its END has come.
    ending: Option<u64>,
    concealed_run: u32,
    /// The packet before, and when it came, to measure the spread in arrival times.
    last_arrival: Option<(Instant, u64)>,
    /// That spread, smoothed, in seconds.
    spread: f32,
    target: usize,
    last_received: Option<Instant>,
    last_voiced: Option<Instant>,
    level_db: f32,
    pub stats: Stats,
}

impl Jitter {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            decoder: Decoder::new()?,
            packets: BTreeMap::new(),
            state: State::Idle,
            next: 0,
            highest: None,
            ending: None,
            concealed_run: 0,
            last_arrival: None,
            spread: 0.,
            target: MIN_TARGET,
            last_received: None,
            last_voiced: None,
            level_db: super::dsp::FLOOR_DB,
            stats: Stats::default(),
        })
    }

    /// `seq` extended past 16 bits: the number nearest the highest seen that wraps to it.
    fn extend(&self, seq: u16) -> u64 {
        let Some(highest) = self.highest else {
            // Room below the first for ones that come after it out of order.
            return (1 << 16) + u64::from(seq);
        };
        let base = highest & !0xFFFF;
        [base.wrapping_sub(1 << 16), base, base + (1 << 16)]
            .into_iter()
            .map(|b| b | u64::from(seq))
            .min_by_key(|&candidate| candidate.abs_diff(highest))
            .unwrap_or(base | u64::from(seq))
    }

    /// A packet from the network, `end` when it is the last of its burst.
    pub fn push(&mut self, seq: u16, end: bool, opus: &[u8], now: Instant) {
        self.insert(self.extend(seq), end, opus, now);
    }

    /// A packet from a network that does not number them: it plays after the ones before. A lost
    /// one is not missed until the buffer runs dry, and the next then plays as soon as it comes.
    pub fn push_unnumbered(&mut self, opus: &[u8], now: Instant) {
        if self.state == State::Idle {
            // The pause since the last burst says nothing of the network.
            self.last_arrival = None;
        }
        let seq = self.highest.map_or(0, |highest| highest + 1).max(self.next);
        self.insert(seq, false, opus, now);
    }

    fn insert(&mut self, seq: u64, end: bool, opus: &[u8], now: Instant) {
        self.stats.received += 1;
        self.last_received = Some(now);
        if let Some((then, before)) = self.last_arrival
            && seq > before
        {
            let expected = (seq - before) as f32 * FRAME_SECONDS;
            let actual = now.saturating_duration_since(then).as_secs_f32();
            // RFC 3550's interarrival jitter: a sixteenth of each new difference.
            self.spread += ((actual - expected).abs() - self.spread) / 16.;
        }
        if self.last_arrival.is_none_or(|(_, before)| seq > before) {
            self.last_arrival = Some((now, seq));
        }
        self.highest = Some(self.highest.map_or(seq, |h| h.max(seq)));
        if seq < self.next || self.packets.contains_key(&seq) {
            self.stats.late += 1;
            return;
        }
        self.packets.insert(
            seq,
            Packet {
                opus: opus.to_vec(),
            },
        );
        if end {
            self.ending = Some(seq);
        }
        if self.state == State::Idle {
            self.state = State::Buffering;
        }
        while self.packets.len() > MAX_BUFFER {
            self.skip_oldest();
        }
        self.target =
            ((2. * self.spread / FRAME_SECONDS).ceil() as usize + 1).clamp(MIN_TARGET, MAX_TARGET);
    }

    fn skip_oldest(&mut self) {
        if let Some((seq, _)) = self.packets.pop_first() {
            self.stats.skipped += 1;
            self.next = self.next.max(seq + 1);
        }
    }

    /// The next 20 ms to play, into `out`; false (and silence) when there is nothing to play.
    pub fn pull(&mut self, out: &mut [f32; FRAME], now: Instant) -> bool {
        if self.state == State::Buffering {
            let quiet = self
                .last_received
                .is_some_and(|last| now.saturating_duration_since(last) >= BUFFER_PATIENCE);
            if self.packets.len() >= self.target || self.ending.is_some() || quiet {
                self.state = State::Playing;
                self.next = self
                    .packets
                    .first_key_value()
                    .map_or(self.next, |(k, _)| *k);
                self.concealed_run = 0;
                self.decoder.reset();
            }
        }
        if self.state != State::Playing {
            out.fill(0.);
            self.level_db = super::dsp::FLOOR_DB;
            return false;
        }
        let ended = self.ending.is_some_and(|end| end < self.next);
        if self.packets.is_empty() && (ended || self.concealed_run >= MAX_CONCEALED) {
            self.stop();
            out.fill(0.);
            return false;
        }
        // Too much has piled up behind a stall: skip one, to catch up.
        if self.packets.len() > self.target + 3 {
            if self.packets.remove(&self.next).is_some() {
                self.next += 1;
                self.stats.skipped += 1;
            } else if let Some((&first, _)) = self.packets.first_key_value() {
                // A gap before the waiting ones: go straight to them.
                self.next = first;
            }
        }
        if let Some(packet) = self.packets.remove(&self.next) {
            self.decoder.decode(&packet.opus, out);
            self.concealed_run = 0;
            self.stats.played += 1;
        } else if let Some(next) = self.packets.get(&(self.next + 1)) {
            self.decoder.recover(&next.opus, out);
            self.concealed_run = 0;
            self.stats.recovered += 1;
        } else {
            self.decoder.conceal(out);
            self.concealed_run += 1;
            self.stats.concealed += 1;
        }
        if self.ending == Some(self.next) {
            self.next += 1;
            self.stop();
        } else {
            self.next += 1;
        }
        self.level_db = super::dsp::level_db(out);
        if self.level_db > VOICED_DB {
            self.last_voiced = Some(now);
        }
        true
    }

    /// The burst is over: anything still waiting is from after it, and starts the next.
    fn stop(&mut self) {
        self.ending = None;
        self.concealed_run = 0;
        self.state = if self.packets.is_empty() {
            State::Idle
        } else {
            State::Buffering
        };
    }

    /// Whether this speaker is talking, as heard: speech was played a moment ago.
    pub fn speaking(&self, now: Instant) -> bool {
        self.last_voiced
            .is_some_and(|voiced| now.saturating_duration_since(voiced) < SPEAKING_FOR)
    }

    /// How loud the last frame played was.
    #[cfg(test)]
    pub fn level_db(&self) -> f32 {
        self.level_db
    }

    /// When a packet last came from this speaker.
    pub fn last_received(&self) -> Option<Instant> {
        self.last_received
    }

    /// How much is held before a burst plays, in frames.
    #[cfg(test)]
    pub fn target(&self) -> usize {
        self.target
    }

    /// Whether anything is waiting or playing.
    pub fn busy(&self) -> bool {
        self.state != State::Idle
    }
}

#[cfg(test)]
mod tests;
