//! What is done to the microphone's samples before they are coded: brought to 48 kHz, freed of
//! rumble, made louder or quieter, kept from clipping, and measured to tell speech from silence.

use super::codec::{FRAME, SAMPLE_RATE};

/// Quieter than this counts as no sound at all.
pub const FLOOR_DB: f32 = -90.;

/// How loud a frame is, in decibels below full scale (RMS).
pub fn level_db(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return FLOOR_DB;
    }
    let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
    if power <= 1e-12 {
        FLOOR_DB
    } else {
        (10. * power.log10()).max(FLOOR_DB)
    }
}

/// Changes a stream's rate to 48 kHz by straight lines between samples: good enough for speech,
/// and free of delay. At 48 kHz already, samples pass through untouched.
pub struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// Where the next output sample lies, in input samples after `last`.
    at: f64,
    last: f32,
}

impl Resampler {
    pub fn new(input_rate: u32) -> Self {
        Self {
            step: f64::from(input_rate.max(1)) / f64::from(SAMPLE_RATE),
            at: 0.,
            last: 0.,
        }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.step == 1. {
            out.extend_from_slice(input);
            return;
        }
        for &sample in input {
            // Output samples between `last` (at 0) and `sample` (at 1).
            while self.at < 1. {
                let t = self.at as f32;
                out.push(self.last + (sample - self.last) * t);
                self.at += self.step;
            }
            self.at -= 1.;
            self.last = sample;
        }
    }
}

/// The microphone's samples made ready to code: rumble and DC taken out, the Microphone Volume
/// applied, and peaks rounded off rather than clipped.
pub struct Conditioner {
    /// The high-pass filter's last input and output.
    previous: (f32, f32),
    /// The filter's pole: about 80 Hz at 48 kHz.
    pole: f32,
}

impl Default for Conditioner {
    fn default() -> Self {
        Self {
            previous: (0., 0.),
            pole: (-2. * std::f32::consts::PI * 80. / SAMPLE_RATE as f32).exp(),
        }
    }
}

impl Conditioner {
    pub fn process(&mut self, frame: &mut [f32; FRAME], gain: f32) {
        let (mut input, mut output) = self.previous;
        for sample in frame.iter_mut() {
            output = self.pole * (output + *sample - input);
            input = *sample;
            *sample = soft_limit(output * gain);
        }
        // Denormals are slow and inaudible.
        if output.abs() < 1e-20 {
            output = 0.;
        }
        self.previous = (input, output);
    }
}

/// Leaves quiet samples alone and bends loud ones toward ±1 instead of clipping them.
pub fn soft_limit(sample: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let magnitude = sample.abs();
    if magnitude <= KNEE {
        sample
    } else {
        let over = (magnitude - KNEE) / (1. - KNEE);
        (KNEE + (1. - KNEE) * over.tanh()).copysign(sample)
    }
}

/// Voice activation: open while the microphone is louder than the threshold, and for a moment
/// after, so the ends of words and the gaps between them are not cut.
pub struct Gate {
    /// Frames it stays open after the level last crossed the threshold.
    hold: u32,
    open_for: u32,
}

/// How long the gate stays open after the voice falls quiet.
pub const GATE_HOLD_SECONDS: f32 = 0.4;

impl Default for Gate {
    fn default() -> Self {
        Self {
            hold: (GATE_HOLD_SECONDS / super::codec::FRAME_SECONDS).round() as u32,
            open_for: 0,
        }
    }
}

impl Gate {
    /// Takes a frame's level; whether the gate is open for it.
    pub fn update(&mut self, level_db: f32, threshold_db: f32) -> bool {
        if level_db >= threshold_db {
            self.open_for = self.hold;
            true
        } else if self.open_for > 0 {
            self.open_for -= 1;
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.open_for > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_decibels_below_full_scale() {
        assert_eq!(level_db(&[0.; 960]), FLOOR_DB);
        assert!((level_db(&[1.; 960])).abs() < 1e-4);
        assert!((level_db(&[0.1; 960]) + 20.).abs() < 1e-3);
        assert!((level_db(&[-0.01; 960]) + 40.).abs() < 1e-3);
    }

    #[test]
    fn resampling_keeps_time() {
        let mut out = Vec::new();
        let mut resampler = Resampler::new(SAMPLE_RATE);
        resampler.push(&[0.5; 100], &mut out);
        assert_eq!(out, vec![0.5; 100], "48 kHz passes through");

        for rate in [8_000, 16_000, 44_100, 96_000] {
            let mut resampler = Resampler::new(rate);
            let mut out = Vec::new();
            // A second of input in uneven pieces is a second of output.
            let input: Vec<f32> = (0..rate).map(|i| (i as f32 * 0.01).sin()).collect();
            for piece in input.chunks(333) {
                resampler.push(piece, &mut out);
            }
            let expected = SAMPLE_RATE as i64;
            assert!(
                (out.len() as i64 - expected).abs() <= 2,
                "{rate} Hz gave {} samples",
                out.len()
            );
        }

        // A ramp stays a ramp.
        let mut resampler = Resampler::new(24_000);
        let mut out = Vec::new();
        resampler.push(&[0., 1., 2., 3.], &mut out);
        assert_eq!(out, vec![0., 0., 0., 0.5, 1., 1.5, 2., 2.5]);
    }

    #[test]
    fn conditioning_removes_dc_and_never_clips() {
        let mut conditioner = Conditioner::default();
        let mut frame = [0.5; FRAME];
        for _ in 0..50 {
            frame = [0.5; FRAME];
            conditioner.process(&mut frame, 1.);
        }
        assert!(
            frame.iter().all(|s| s.abs() < 1e-3),
            "a steady offset fades out"
        );

        let mut loud = [0.; FRAME];
        for (i, s) in loud.iter_mut().enumerate() {
            *s = (i as f32 * 0.2).sin();
        }
        conditioner.process(&mut loud, 4.);
        assert!(loud.iter().all(|s| s.abs() <= 1.));
        assert!(loud.iter().any(|s| s.abs() > 0.9), "loud stays loud");
        assert_eq!(soft_limit(0.5), 0.5);
        assert_eq!(soft_limit(-0.5), -0.5);
    }

    #[test]
    fn the_gate_holds_through_short_pauses() {
        let mut gate = Gate::default();
        assert!(!gate.update(-60., -40.));
        assert!(gate.update(-20., -40.));
        let hold = (GATE_HOLD_SECONDS / crate::voice::codec::FRAME_SECONDS).round() as usize;
        for _ in 0..hold {
            assert!(gate.update(-60., -40.), "held open");
        }
        assert!(!gate.update(-60., -40.), "closed after the hold");
        assert!(!gate.is_open());
    }
}
