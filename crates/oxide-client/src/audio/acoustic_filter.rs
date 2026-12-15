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

use crate::acoustics::OPEN;

/// Frames between looks at the controls.
const CONTROL_FRAMES: u32 = 64;
/// Seconds a new sound waits, silent, to be told how it is heard before it plays as it is.
/// The game's thread says within a frame; this is for when nothing ever does.
const PATIENCE: f32 = 0.08;
/// Seconds over which a change is eased in.
const EASE: f32 = 0.05;
/// The longest a sound rings on after its end.
const LONGEST_TAIL: f32 = 4.;

pub struct Controls {
    gain: AtomicU32,
    cutoff: AtomicU32,
    wet: AtomicU32,
    decay: AtomicU32,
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

    /// The sound as it is.
    pub fn clear(&self) {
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
    /// Frames the ringing still has after the source's end.
    tail: u32,
    /// The right sample of the frame whose left one was last given.
    held: Option<f32>,
    countdown: u32,
    ease: f32,
    gain: [f32; 2],
    /// The low-pass's coefficient: 1 passes everything.
    pole: [f32; 2],
    wet: [f32; 2],
    /// Two poles in a row for each channel.
    low: [[f32; 2]; 2],
    reverb: Reverb,
}

impl<S: Source> Filtered<S> {
    /// `size` is the listener's space as the sound starts (`acoustics::Room::size`).
    pub fn new(source: S, controls: Shared, size: f32) -> Self {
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
            tail: 0,
            held: None,
            countdown: 0,
            ease: 1. - (-1. / (EASE * rate_f)).exp(),
            gain: [1.; 2],
            pole: [1.; 2],
            wet: [0.; 2],
            low: [[0.; 2]; 2],
            reverb: Reverb::new(rate_f, size),
        }
    }

    /// Reads the controls into what is being eased toward.
    fn read_controls(&mut self) {
        let read = |value: &AtomicU32| f32::from_bits(value.load(Ordering::Relaxed));
        self.gain[1] = read(&self.controls.gain).clamp(0., 1.);
        let cutoff = read(&self.controls.cutoff);
        self.pole[1] = if cutoff >= OPEN * 0.98 {
            1.
        } else {
            1. - (-std::f32::consts::TAU * cutoff.max(20.) / self.rate.max(1) as f32).exp()
        };
        self.wet[1] = read(&self.controls.wet).clamp(0., 1.);
        self.reverb.set_decay(read(&self.controls.decay));
    }

    fn frame(&mut self) -> Option<[f32; 2]> {
        if !self.started {
            if self.patience > 0 && !self.controls.set.load(Ordering::Acquire) {
                self.patience -= 1;
                return Some([0.; 2]);
            }
            // It starts as it is heard, not easing in from untouched.
            self.started = true;
            self.read_controls();
            for value in [&mut self.gain, &mut self.pole, &mut self.wet] {
                value[0] = value[1];
            }
            self.countdown = CONTROL_FRAMES;
        }
        if self.countdown == 0 {
            self.read_controls();
            self.countdown = CONTROL_FRAMES;
        }
        self.countdown -= 1;
        let mut frame = [0.; 2];
        if !self.ended {
            match (self.source.next(), self.source.next()) {
                (Some(left), Some(right)) => frame = [left, right],
                _ => {
                    self.ended = true;
                    self.tail = if self.reverb.empty || self.wet[1] < 1e-4 {
                        0
                    } else {
                        (self.reverb.decay * self.rate as f32) as u32
                    };
                }
            }
        }
        if self.ended {
            if self.tail == 0 {
                return None;
            }
            self.tail -= 1;
        }
        for value in [&mut self.gain, &mut self.pole, &mut self.wet] {
            value[0] += (value[1] - value[0]) * self.ease;
            // All the way there, so that an open filter is none.
            if (value[1] - value[0]).abs() < 1e-5 {
                value[0] = value[1];
            }
        }
        for (channel, sample) in frame.iter_mut().enumerate() {
            let low = &mut self.low[channel];
            low[0] = tidy(low[0] + self.pole[0] * (*sample - low[0]));
            low[1] = tidy(low[1] + self.pole[0] * (low[0] - low[1]));
            *sample = low[1] * self.gain[0];
        }
        if self.wet[0] > 1e-4 || self.wet[1] > 1e-4 {
            let rung = self.reverb.step(0.5 * (frame[0] + frame[1]));
            frame[0] += rung[0] * self.wet[0];
            frame[1] += rung[1] * self.wet[0];
        } else {
            // Not to be heard again later, should the ringing come back.
            self.reverb.empty();
        }
        Some(frame)
    }
}

impl<S: Source> Iterator for Filtered<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.channels != 2 {
            return self.source.next();
        }
        if let Some(right) = self.held.take() {
            return Some(right);
        }
        let [left, right] = self.frame()?;
        self.held = Some(right);
        Some(left)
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
