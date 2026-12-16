//! What raytraced audio found for a sound (`acoustics::Heard`), done to its samples: quieter
//! and duller for what is in the way, and ringing on in the space the listener is in.
//!
//! The game's thread sets `Controls`; the audio thread reads them in `Filtered`, which eases
//! toward them so that nothing clicks. A sound with nothing in the way and no ringing comes
//! out as it went in.
use rodio::Source;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use crate::acoustics::{BANDS, OPEN};

/// Frames worked out at a time, between one look at the controls and the next.
const FRAMES: usize = 64;
/// Seconds a new sound waits, silent, to be told how it is heard before it plays as it is.
/// The game's thread says within a frame; this is for when nothing ever does.
const PATIENCE: f32 = 0.08;
/// Seconds over which a change is eased in: of how loud a sound is, and, slower, of how dull
/// it is, which the ear is quicker to take for a jump.
const EASE: f32 = 0.07;
const EASE_COLOUR: f32 = 0.15;
/// The longest a sound rings on after its end.
const LONGEST_TAIL: f32 = 4.;

pub struct Controls {
    gain: AtomicU32,
    cutoff: AtomicU32,
    wet: AtomicU32,
    decay: AtomicU32,
    tone: [AtomicU32; BANDS],
    set: AtomicBool,
}
pub type Shared = Arc<Controls>;

/// Controls that change nothing, and that no one has set yet.
pub fn controls() -> Shared {
    Arc::new(Controls {
        gain: AtomicU32::new(1_f32.to_bits()),
        cutoff: AtomicU32::new(OPEN.to_bits()),
        wet: AtomicU32::new(0_f32.to_bits()),
        decay: AtomicU32::new(0.1_f32.to_bits()),
        tone: std::array::from_fn(|_| AtomicU32::new(1_f32.to_bits())),
        set: AtomicBool::new(false),
    })
}

impl Controls {
    /// `gain` beside the sound as it is, a low-pass corner in Hz (`OPEN` for none), and how
    /// loud and for how many seconds it rings.
    pub fn set(&self, gain: f32, cutoff: f32, wet: f32, decay: f32) {
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
        self.cutoff.store(cutoff.to_bits(), Ordering::Relaxed);
        self.wet.store(wet.to_bits(), Ordering::Relaxed);
        self.decay.store(decay.to_bits(), Ordering::Relaxed);
        self.set.store(true, Ordering::Release);
    }

    /// How loud the low, the middle and the high band are on top of that: the colour of
    /// what the sound came through. To be set before `set`.
    pub fn set_tone(&self, tone: [f32; BANDS]) {
        for (value, tone) in self.tone.iter().zip(tone) {
            value.store(tone.to_bits(), Ordering::Relaxed);
        }
    }

    /// The sound as it is.
    pub fn clear(&self) {
        self.set_tone([1.; BANDS]);
        self.set(1., OPEN, 0., 0.1);
    }
}

/// Zero for what is too small to hear: numbers that small are slow to work with.
fn tidy(value: f32) -> f32 {
    if value.abs() < 1e-15 { 0. } else { value }
}

/// A delay: what is read is what was written its length ago.
struct Line {
    samples: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(seconds: f32, rate: f32, nudge: usize) -> Self {
        // Odd and unlike one another, so the lines' echoes do not fall together.
        Self {
            samples: vec![0.; (((seconds * rate) as usize).max(8) | 1) + 2 * nudge],
            at: 0,
        }
    }

    fn read(&self) -> f32 {
        self.samples[self.at]
    }

    fn write(&mut self, value: f32) {
        self.samples[self.at] = tidy(value);
        self.at += 1;
        if self.at == self.samples.len() {
            self.at = 0;
        }
    }
}

/// A small reverb: two all-pass filters that smear a click, then four delays fed back into
/// one another through a Householder matrix, each losing its highs as it goes round.
struct Reverb {
    smear: [Line; 2],
    lines: [Line; 4],
    damped: [f32; 4],
    feedback: [f32; 4],
    damping: f32,
    level: f32,
    rate: f32,
    /// The decay the feedback was worked out for.
    decay: f32,
    /// Nothing has gone in since it was last emptied.
    empty: bool,
}

impl Reverb {
    /// `size` scales the delays: a small room's echoes come sooner than a cavern's.
    fn new(rate: f32, size: f32) -> Self {
        let size = size.clamp(0.2, 1.5);
        let line = |seconds: f32, nudge| Line::new(seconds * size, rate, nudge);
        let mut reverb = Self {
            smear: [
                Line::new(0.0051 * (0.5 + 0.5 * size), rate, 0),
                Line::new(0.0017 * (0.5 + 0.5 * size), rate, 1),
            ],
            lines: [
                line(0.0297, 0),
                line(0.0371, 1),
                line(0.0411, 2),
                line(0.0437, 3),
            ],
            damped: [0.; 4],
            feedback: [0.; 4],
            damping: 1. - (-std::f32::consts::TAU * 4500. / rate).exp(),
            level: 0.,
            rate,
            decay: 0.,
            empty: true,
        };
        reverb.set_decay(0.1);
        reverb
    }

    /// Each line loses 60 dB in `seconds` of going round.
    fn set_decay(&mut self, seconds: f32) {
        let seconds = seconds.clamp(0.05, LONGEST_TAIL);
        if (seconds - self.decay).abs() < 0.02 * self.decay {
            return;
        }
        self.decay = seconds;
        let mut mean = 0.;
        for (feedback, line) in self.feedback.iter_mut().zip(&self.lines) {
            *feedback = 10_f32.powf(-3. * line.samples.len() as f32 / (seconds * self.rate));
            mean += *feedback / 4.;
        }
        // A long ringing holds more of the sound at once; keep it from being that much louder.
        self.level = 0.6 * (1. - mean * mean).powf(0.25);
    }

    fn step(&mut self, input: f32) -> [f32; 2] {
        self.empty = false;
        let mut input = input;
        for smear in &mut self.smear {
            let delayed = smear.read();
            let fed = input + 0.5 * delayed;
            smear.write(fed);
            input = delayed - 0.5 * fed;
        }
        let mut out = [0.; 4];
        for ((out, line), damped) in out.iter_mut().zip(&self.lines).zip(&mut self.damped) {
            *damped = tidy(*damped + self.damping * (line.read() - *damped));
            *out = *damped;
        }
        // Householder: each line is fed its own echo less half of all four.
        let half = 0.5 * out.iter().sum::<f32>();
        for ((line, out), feedback) in self.lines.iter_mut().zip(out).zip(self.feedback) {
            line.write(input + (out - half) * feedback);
        }
        [
            (out[0] + out[2]) * self.level,
            (out[1] + out[3]) * self.level,
        ]
    }

    fn empty(&mut self) {
        if !self.empty {
            for line in self.smear.iter_mut().chain(&mut self.lines) {
                line.samples.fill(0.);
            }
            self.damped = [0.; 4];
            self.empty = true;
        }
    }
}

/// Where the low band ends and the high one begins.
const EDGES: [f32; 2] = [500., 2000.];

/// How a sound is heard, as numbers to be eased from one to the next.
#[derive(Clone, Copy, PartialEq)]
struct Setting {
    gain: f32,
    /// The low-pass's coefficient: 1 passes everything.
    pole: f32,
    wet: f32,
    tone: [f32; BANDS],
}

impl Setting {
    const STILL: Self = Self {
        gain: 0.,
        pole: 0.,
        wet: 0.,
        tone: [0.; BANDS],
    };
    /// The sound as it is.
    const PLAIN: Self = Self {
        gain: 1.,
        pole: 1.,
        wet: 0.,
        tone: [1.; BANDS],
    };

    /// `share` of the way to `to`; all the way once that is near, so that an open filter is
    /// none. The ear counts pitch in octaves, and so is the corner eased.
    fn toward(&self, to: &Self, [loud, share]: [f32; 2]) -> Self {
        let near = |from: f32, to: f32| (to - from).abs() < 1e-4;
        let ease = |from: f32, to: f32| {
            if near(from, to) {
                to
            } else {
                from + (to - from) * share
            }
        };
        Self {
            gain: if near(self.gain, to.gain) {
                to.gain
            } else {
                self.gain + (to.gain - self.gain) * loud
            },
            pole: if near(self.pole, to.pole) {
                to.pole
            } else {
                self.pole * (to.pole / self.pole).powf(share)
            },
            wet: ease(self.wet, to.wet),
            tone: std::array::from_fn(|band| ease(self.tone[band], to.tone[band])),
        }
    }
}

/// A stereo source as its `Controls` say it is heard. A source that is not stereo is passed
/// on untouched: positioned sounds come here from `spatial_audio::Stereo`, which always is.
pub struct Filtered<S> {
    source: S,
    controls: Shared,
    channels: u16,
    rate: u32,
    /// Frames of silence still to wait for the controls to be set.
    patience: u32,
    started: bool,
    ended: bool,
    /// The ringing has been given its time after the source's end.
    rung: bool,
    /// Frames the ringing still has after the source's end.
    tail: u32,
    /// The frames last worked out, and which sample of how many is given next.
    block: [f32; 2 * FRAMES],
    at: usize,
    ready: usize,
    /// The shares of the way to `to` gone between looks at the controls.
    ease: [f32; 2],
    now: Setting,
    /// What `now` changes by each frame until the next look.
    step: Setting,
    to: Setting,
    /// Two poles in a row for each channel.
    low: [[f32; 2]; 2],
    /// The low-passes that part the bands, for each channel, and their coefficients.
    parted: [[f32; 2]; 2],
    edges: [f32; 2],
    /// Its own ringing; none for a sound that is sent to the hall.
    reverb: Option<Reverb>,
}

impl<S: Source> Filtered<S> {
    /// With a reverb of its own, for a sound that plays where no hall is. `size` is the
    /// listener's space as the sound starts (`acoustics::Room::size`).
    pub fn new(source: S, controls: Shared, size: f32) -> Self {
        let reverb = Reverb::new(source.sample_rate().max(1) as f32, size);
        Self {
            reverb: Some(reverb),
            ..Self::dry(source, controls)
        }
    }

    /// Without ringing: that is the hall's (`hall::Send`).
    pub fn dry(source: S, controls: Shared) -> Self {
        let (channels, rate) = (source.channels(), source.sample_rate());
        let rate_f = rate.max(1) as f32;
        Self {
            source,
            controls,
            channels,
            rate,
            patience: (PATIENCE * rate_f) as u32,
            started: false,
            ended: false,
            rung: false,
            tail: 0,
            block: [0.; 2 * FRAMES],
            at: 0,
            ready: 0,
            ease: [EASE, EASE_COLOUR]
                .map(|seconds| 1. - (-(FRAMES as f32) / (seconds * rate_f)).exp()),
            now: Setting::PLAIN,
            step: Setting::STILL,
            to: Setting::PLAIN,
            low: [[0.; 2]; 2],
            parted: [[0.; 2]; 2],
            edges: EDGES.map(|hz| 1. - (-std::f32::consts::TAU * hz / rate_f).exp()),
            reverb: None,
        }
    }

    /// Reads the controls into what is being eased toward.
    fn read_controls(&mut self) {
        let read = |value: &AtomicU32| f32::from_bits(value.load(Ordering::Relaxed));
        let cutoff = read(&self.controls.cutoff);
        self.to = Setting {
            gain: read(&self.controls.gain).clamp(0., 1.6),
            pole: if cutoff >= OPEN * 0.98 {
                1.
            } else {
                1. - (-std::f32::consts::TAU * cutoff.max(20.) / self.rate.max(1) as f32).exp()
            },
            wet: read(&self.controls.wet).clamp(0., 1.),
            tone: std::array::from_fn(|band| read(&self.controls.tone[band]).clamp(0., 4.)),
        };
        if let Some(reverb) = &mut self.reverb {
            reverb.set_decay(read(&self.controls.decay));
        }
    }

    /// Looks at the controls, and sets out toward what they say.
    fn turn(&mut self) {
        self.read_controls();
        let next = self.now.toward(&self.to, self.ease);
        let each = |from: f32, to: f32| (to - from) / FRAMES as f32;
        self.step = Setting {
            gain: each(self.now.gain, next.gain),
            pole: each(self.now.pole, next.pole),
            wet: each(self.now.wet, next.wet),
            tone: std::array::from_fn(|band| each(self.now.tone[band], next.tone[band])),
        };
        // Where it is to be at the next look; on the way there the steps are taken back.
        self.now = next;
    }

    /// Works out the next frames; `false` once there are none.
    fn fill(&mut self) -> bool {
        self.at = 0;
        if !self.started {
            if self.patience > 0 && !self.controls.set.load(Ordering::Acquire) {
                self.patience -= 1;
                self.block[..2].fill(0.);
                self.ready = 2;
                return true;
            }
            // It starts as it is heard, not easing in from untouched.
            self.started = true;
            self.read_controls();
            self.now = self.to;
        }
        self.turn();
        let mut frames = 0;
        if !self.ended {
            while frames < FRAMES {
                let (Some(left), Some(right)) = (self.source.next(), self.source.next()) else {
                    self.ended = true;
                    break;
                };
                (self.block[2 * frames], self.block[2 * frames + 1]) = (left, right);
                frames += 1;
            }
        } else if self.tail > 0 {
            frames = FRAMES.min(self.tail as usize);
            self.tail -= frames as u32;
            self.block[..2 * frames].fill(0.);
        }
        if frames > 0 && (self.now != Setting::PLAIN || self.step != Setting::STILL) {
            self.shape(frames);
        }
        if self.ended && frames < FRAMES && self.tail == 0 && !self.rung {
            // What it rings with outlasts it.
            self.rung = true;
            if let Some(reverb) = &self.reverb
                && !reverb.empty
                && self.to.wet >= 1e-4
            {
                self.tail = (reverb.decay * self.rate as f32) as u32;
            }
            if frames == 0 && self.tail > 0 {
                return self.fill();
            }
        }
        self.ready = 2 * frames;
        frames > 0
    }

    /// Does to the block what is in the sound's way.
    fn shape(&mut self, frames: usize) {
        let (now, step) = (self.now, self.step);
        // How far back from where it is at the block's end each frame is.
        let back = |frame: usize| (FRAMES - 1 - frame) as f32;
        let block = &mut self.block[..2 * frames];
        if now.pole != 1. || step.pole != 0. {
            for (channel, low) in self.low.iter_mut().enumerate() {
                let [mut first, mut second] = *low;
                for (frame, pair) in block.chunks_exact_mut(2).enumerate() {
                    let pole = now.pole - step.pole * back(frame);
                    first += pole * (pair[channel] - first);
                    second += pole * (first - second);
                    pair[channel] = second;
                }
                *low = [tidy(first), tidy(second)];
            }
        } else {
            // Where the low-pass would be, were it on: it passes everything.
            self.low = [[block[2 * frames - 2]; 2], [block[2 * frames - 1]; 2]];
        }
        if now.tone != [1.; BANDS] || step.tone != [0.; BANDS] {
            for (channel, parted) in self.parted.iter_mut().enumerate() {
                let [mut low, mut under] = *parted;
                for (frame, pair) in block.chunks_exact_mut(2).enumerate() {
                    let (sample, back) = (pair[channel], back(frame));
                    low += self.edges[0] * (sample - low);
                    under += self.edges[1] * (sample - under);
                    let tone = |band: usize| now.tone[band] - step.tone[band] * back;
                    pair[channel] =
                        tone(0) * low + tone(1) * (under - low) + tone(2) * (sample - under);
                }
                *parted = [tidy(low), tidy(under)];
            }
        }
        if now.gain != 1. || step.gain != 0. {
            for (frame, pair) in block.chunks_exact_mut(2).enumerate() {
                let gain = now.gain - step.gain * back(frame);
                pair[0] *= gain;
                pair[1] *= gain;
            }
        }
        let Some(reverb) = &mut self.reverb else {
            return;
        };
        if now.wet > 1e-4 || self.to.wet > 1e-4 {
            for (frame, pair) in block.chunks_exact_mut(2).enumerate() {
                let wet = now.wet - step.wet * back(frame);
                let rung = reverb.step(0.5 * (pair[0] + pair[1]));
                pair[0] += rung[0] * wet;
                pair[1] += rung[1] * wet;
            }
        } else {
            // Not to be heard again later, should the ringing come back.
            reverb.empty();
        }
    }
}

impl<S: Source> Iterator for Filtered<S> {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.channels != 2 {
            return self.source.next();
        }
        if self.at == self.ready && !self.fill() {
            self.ready = 0;
            return None;
        }
        let sample = self.block[self.at];
        self.at += 1;
        Some(sample)
    }
}

impl<S: Source> Source for Filtered<S> {
    fn current_span_len(&self) -> Option<usize> {
        if self.channels != 2 {
            return self.source.current_span_len();
        }
        // One span to the end of the ringing, which is longer than the source.
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        if self.channels != 2 {
            return self.source.total_duration();
        }
        None
    }
}

#[cfg(test)]
mod tests;
