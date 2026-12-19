//! The ringing of the place the listener is in, one for all sounds.
//!
//! Each sound sends what it plays into the hall (`Send`): a few echoes of it, and itself
//! once more, each at the time and loudness `echoes` found for that sound. The hall
//! (`Ringing`), a source of its own beside the sounds in the mixer, gives each band its
//! loudness and lets it ring for as long as the place does. So a sound costs a few
//! additions and not a reverb, and what it rings with outlives it.
//!
//! The mixer asks every source in turn on the one audio thread, so what is shared is
//! shared without locks: a ring of samples to come that the sends add to and the hall
//! takes from.
use crate::{
    acoustics::{BANDS, Tuning},
    echoes::{Echo, Space, TAPS},
};
use rodio::Source;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

/// Frames worked out at a time.
const BLOCK: usize = 32;
/// What is sent may be heard no sooner than this: a block to gather, a block to ring.
const LAG: usize = 2 * BLOCK;
/// Seconds the ring of samples to come is long.
const AHEAD: f32 = 0.16;
/// How loud ringing is played beside what it truly is. The game's sounds fade far less
/// with distance than real ones, so true echoes would drown them: this is as loud as
/// Oxide has always played them, -24 dB.
const LOUDNESS: f32 = 0.061;
/// Seconds over which one set of echoes gives way to the next.
const FADE: f32 = 0.05;
/// Seconds each half of a glide from one place to another takes to come most of its way: out
/// of a cave the ringing dies away over some two seconds, however suddenly the cave ends.
const GLIDE: f32 = 0.45;
/// Blocks between one step of the place's own glide and the next.
const GLIDE_BLOCKS: u32 = 16;
/// Seconds of stillness after which nothing is left to glide from.
const FORGOTTEN: f32 = 3.;

/// Numbers on their way to others, gently at both ends: they follow ones that themselves
/// follow the goal.
#[derive(Clone, Copy)]
struct Glide<const N: usize> {
    now: [f32; N],
    between: [f32; N],
    to: [f32; N],
}

impl<const N: usize> Glide<N> {
    fn at(values: [f32; N]) -> Self {
        Self {
            now: values,
            between: values,
            to: values,
        }
    }
    fn there(&self) -> bool {
        self.now == self.to && self.between == self.to
    }
    /// Goes on for `seconds`, and stops once it is too near to tell.
    fn go(&mut self, seconds: f32) {
        let share = 1. - (-seconds / GLIDE).exp();
        let mut far = false;
        for ((now, between), to) in (self.now.iter_mut()).zip(&mut self.between).zip(&self.to) {
            *between += (to - *between) * share;
            *now += (*between - *now) * share;
            let near = 1e-4 + 1e-3 * to.abs();
            far |= (to - *now).abs() > near || (to - *between).abs() > near;
        }
        if !far {
            *self = Self::at(self.to);
        }
    }
}
/// How the two ears share each echo, so that they come from around and not from a point.
const EARS: [[f32; 2]; TAPS] = [
    [1.36, 0.387],
    [0.387, 1.36],
    [1.36, -0.387],
    [-0.387, 1.36],
    [1.36, 0.387],
    [0.387, -1.36],
];

fn load(value: &AtomicU32) -> f32 {
    f32::from_bits(value.load(Relaxed))
}
fn store(value: &AtomicU32, new: f32) {
    value.store(new.to_bits(), Relaxed);
}
fn add(value: &AtomicU32, more: f32) {
    store(value, load(value) + more);
}

/// Numbers one thread sets and the audio thread reads, all of one setting or none.
struct Dials<const N: usize> {
    values: [AtomicU32; N],
    /// Odd while being set.
    version: AtomicU32,
}

impl<const N: usize> Dials<N> {
    fn new() -> Self {
        Self {
            values: std::array::from_fn(|_| AtomicU32::new(0)),
            version: AtomicU32::new(0),
        }
    }
    /// Only ever called by one thread at a time.
    fn set(&self, values: [f32; N]) {
        use std::sync::atomic::{Ordering::Release, fence};
        let version = self.version.load(Relaxed);
        self.version.store(version.wrapping_add(1), Relaxed);
        fence(Release);
        for (dial, value) in self.values.iter().zip(values) {
            store(dial, value);
        }
        self.version.store(version.wrapping_add(2), Release);
    }
    /// The setting, if it is another than `seen`; none while it is being set.
    fn read(&self, seen: &mut u32) -> Option<[f32; N]> {
        use std::sync::atomic::{Ordering::Acquire, fence};
        let version = self.version.load(Acquire);
        if version == *seen || version % 2 == 1 {
            return None;
        }
        let values = std::array::from_fn(|index| load(&self.values[index]));
        fence(Acquire);
        (self.version.load(Relaxed) == version).then(|| {
            *seen = version;
            values
        })
    }
}

const ECHO: usize = 2 * (TAPS + 1);

/// The echoes of one sound, to be set from any one thread.
pub struct Echoes(Dials<ECHO>);
impl Echoes {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Dials::new()))
    }
    pub fn set(&self, echo: &Echo) {
        let mut values = [0.; ECHO];
        for (pair, (when, loud)) in values
            .chunks_exact_mut(2)
            .zip(echo.taps.iter().chain([&echo.ringing]))
        {
            pair.copy_from_slice(&[*when, *loud * LOUDNESS]);
        }
        self.0.set(values);
    }
}

/// What the sends and the hall share.
pub struct Hall {
    rate: u32,
    /// Samples to come, by frame: the echoes for each ear, and what is to ring.
    ring: Vec<[AtomicU32; 3]>,
    /// The frame the hall plays next.
    clock: AtomicU32,
    /// The last frame anything has been sent for.
    until: AtomicU32,
    space: Dials<{ 2 * BANDS }>,
    /// How loud the player has the echoes and the ringing, and how long it rings.
    tuning: Dials<3>,
}

impl Hall {
    /// The hall, and its source, to be added to the mixer the sounds are added to.
    pub fn new(rate: u32) -> (Arc<Self>, Ringing) {
        let frames = ((AHEAD * rate as f32) as usize + 2 * LAG).next_power_of_two();
        let hall = Arc::new(Self {
            rate,
            ring: (0..frames)
                .map(|_| std::array::from_fn(|_| AtomicU32::new(0)))
                .collect(),
            clock: AtomicU32::new(0),
            until: AtomicU32::new(0),
            space: Dials::new(),
            tuning: Dials::new(),
        });
        hall.tune(&Tuning::default());
        (hall.clone(), Ringing::new(hall))
    }

    /// Sets how the place rings.
    pub fn set(&self, space: &Space) {
        let mut values = [0.; 2 * BANDS];
        values[..BANDS].copy_from_slice(&space.decay);
        values[BANDS..].copy_from_slice(&space.tone);
        self.space.set(values);
    }

    /// Sets how strongly the player has it ring, for what already plays as well.
    pub fn tune(&self, tuning: &Tuning) {
        (self.tuning).set([tuning.echoes, tuning.reverb, tuning.length]);
    }
}

/// An echo in frames from now.
#[derive(Clone, Copy, Default)]
struct Tap {
    after: u32,
    loud: f32,
}

/// Plays a sound as it is, and sends it into the hall as its `Echoes` say.
pub struct Send<S> {
    source: S,
    hall: Arc<Hall>,
    echoes: Arc<Echoes>,
    seen: u32,
    channels: u16,
    channel: u16,
    /// The frame being gathered, and those gathered so far.
    sum: f32,
    gathered: usize,
    block: [f32; BLOCK],
    /// When the first of them was.
    since: u32,
    taps: [Tap; TAPS + 1],
    /// Those that are giving way, and how much of them is left.
    before: [Tap; TAPS + 1],
    fade: f32,
    /// The echoes as they are and as they are to be; none until they have been set.
    glide: Option<Glide<ECHO>>,
}

impl<S: Source> Send<S> {
    /// `source` must already be at the hall's rate, and stay so.
    pub fn new(source: S, hall: Arc<Hall>, echoes: Arc<Echoes>) -> Self {
        Self {
            channels: source.channels().max(1),
            source,
            hall,
            echoes,
            seen: 0,
            channel: 0,
            sum: 0.,
            gathered: 0,
            block: [0.; BLOCK],
            since: 0,
            taps: [Tap::default(); TAPS + 1],
            before: [Tap::default(); TAPS + 1],
            fade: 0.,
            glide: None,
        }
    }

    fn turn(&mut self) {
        let set = self.echoes.0.read(&mut self.seen);
        let values = match (&mut self.glide, set) {
            (None, None) => return,
            // A sound's first echoes are there from its start.
            (None, Some(values)) => {
                self.glide = Some(Glide::at(values));
                values
            }
            (Some(glide), set) => {
                if let Some(mut values) = set {
                    for index in (0..ECHO).step_by(2) {
                        // An echo that is not heard is at no time: one that goes stays when
                        // it was, and one that comes is at once when it is to be.
                        if values[index + 1] == 0. {
                            values[index] = glide.to[index];
                        } else if glide.now[index + 1] == 0. {
                            glide.now[index] = values[index];
                            glide.between[index] = values[index];
                        }
                    }
                    glide.to = values;
                }
                if glide.there() {
                    return;
                }
                glide.go(FADE);
                self.fade = 1.;
                glide.now
            }
        };
        let rate = self.hall.rate as f32;
        let longest = self.hall.ring.len() - 2 * LAG;
        self.before = self.taps;
        for (index, (tap, pair)) in self.taps.iter_mut().zip(values.chunks_exact(2)).enumerate() {
            // The ringing answers some time after it is fed.
            let early = if index == TAPS { ONSET } else { 0. };
            let after = ((pair[0] - early).max(0.) * rate) as usize;
            *tap = Tap {
                after: after.clamp(LAG, longest) as u32,
                loud: pair[1],
            };
        }
    }

    fn send(&mut self) {
        if self.fade <= 0. {
            self.turn();
        }
        let (block, since) = (self.block, self.since);
        let step = 1. / (FADE * self.hall.rate as f32);
        if block.iter().all(|sample| *sample == 0.) {
            // Nothing to send, but a change goes on through a pause in the sound.
            self.fade = (self.fade - step * BLOCK as f32).max(0.);
            return;
        }
        if self.fade > 0. {
            let fade = self.fade;
            self.lay(&self.before, &block, since, |i| {
                (fade - step * i as f32).max(0.)
            });
            self.lay(&self.taps, &block, since, |i| {
                (1. - fade + step * i as f32).min(1.)
            });
            self.fade = fade - step * BLOCK as f32;
        } else {
            self.lay(&self.taps, &block, since, |_| 1.);
        }
    }

    #[inline(always)]
    fn lay(&self, taps: &[Tap], block: &[f32; BLOCK], since: u32, share: impl Fn(usize) -> f32) {
        let ring = &self.hall.ring[..];
        let mask = ring.len() - 1;
        for (index, tap) in taps.iter().enumerate() {
            if tap.loud == 0. {
                continue;
            }
            let start = since.wrapping_add(tap.after) as usize;
            if index == TAPS {
                for (i, sample) in block.iter().enumerate() {
                    add(&ring[(start + i) & mask][2], sample * tap.loud * share(i));
                }
            } else {
                let [left, right] = EARS[index].map(|ear| ear * tap.loud);
                for (i, sample) in block.iter().enumerate() {
                    let sample = sample * share(i);
                    let frame = &ring[(start + i) & mask];
                    add(&frame[0], sample * left);
                    add(&frame[1], sample * right);
                }
            }
            // Further on than what was sent before, or than now if that has passed.
            let end = (start + BLOCK) as u32;
            let until = self.hall.until.load(Relaxed);
            if (end.wrapping_sub(until) as i32) > 0 {
                self.hall.until.store(end, Relaxed);
            }
        }
    }
}

impl<S: Source> Iterator for Send<S> {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        let sample = self.source.next()?;
        self.sum += sample;
        self.channel += 1;
        if self.channel == self.channels {
            if self.gathered == 0 {
                self.since = self.hall.clock.load(Relaxed);
            }
            // Both ears' halves; what channels there are beyond two are silent.
            self.block[self.gathered] = self.sum / f32::from(self.channels.min(2));
            (self.sum, self.channel) = (0., 0);
            self.gathered += 1;
            if self.gathered == BLOCK {
                self.gathered = 0;
                self.send();
            }
        }
        Some(sample)
    }
}

impl<S: Source> Source for Send<S> {
    /// One span to its end, for the source keeps its format. A queue's spans may end between
    /// the two halves of a frame, and there the mixer starts its conversion anew: on a device
    /// of other than two speakers the sound then broke off and went on from the wrong ones.
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.source.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.source.sample_rate()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.source.total_duration()
    }
}

/// Splits sound into three bands that add up to it again: two one-pole low-passes.
#[derive(Clone, Copy)]
struct Split {
    poles: [f32; 2],
    /// Each band's answer at the middle of each band: real and imaginary.
    answers: [[(f32, f32); BANDS]; BANDS],
}

impl Split {
    const EDGES: [f32; 2] = [500., 2000.];

    fn new(rate: f32) -> Self {
        let poles = Self::EDGES.map(|hz| 1. - (-std::f32::consts::TAU * hz / rate).exp());
        let answers = crate::acoustics::BAND_MIDDLES.map(|hz| {
            let (sin, cos) = (std::f32::consts::TAU * hz / rate).sin_cos();
            // p / (1 - (1 - p) z^-1)
            let [low, under] = poles.map(|pole| {
                let (real, imaginary) = (1. - (1. - pole) * cos, (1. - pole) * sin);
                let size = real * real + imaginary * imaginary;
                (pole * real / size, -pole * imaginary / size)
            });
            [
                low,
                (under.0 - low.0, under.1 - low.1),
                (1. - under.0, -under.1),
            ]
        });
        Self { poles, answers }
    }

    /// What to turn each band by for the whole to come out as `wanted` at their middles.
    fn gains(&self, wanted: [f32; BANDS], most: f32) -> [f32; BANDS] {
        let mut gains = wanted;
        for _ in 0..12 {
            for band in 0..BANDS {
                let (mut real, mut imaginary) = (0_f32, 0_f32);
                for (gain, answer) in gains.iter().zip(self.answers[band]) {
                    real += gain * answer.0;
                    imaginary += gain * answer.1;
                }
                let got = (real * real + imaginary * imaginary).sqrt().max(1e-6);
                gains[band] = (gains[band] * wanted[band] / got).clamp(0., most);
            }
        }
        gains
    }
}

/// The lines ring at half the rate: ringing has next to nothing above 10 kHz, the air sees
/// to that, and it is half the work.
const TICKS: usize = BLOCK / 2;
/// What going down to half the rate and up again takes of each band, made up for.
const HALVED: [f32; BANDS] = [1., 1.01, 1.13];

/// How many lines ring, and how long each is, in seconds: unlike one another, so that
/// their echoes do not fall together.
const LINES: usize = 8;
const LENGTHS: [f32; LINES] = [
    0.0171, 0.0213, 0.0251, 0.0297, 0.0341, 0.0397, 0.0451, 0.0533,
];
/// How long the ringing takes to answer.
const ONSET: f32 = 0.0171;
#[inline(always)]
fn all(each: impl Fn(usize) -> f32) -> [f32; LINES] {
    std::array::from_fn(each)
}

/// `sample` as it is while it is not loud, and bent over short of 1 where it is: however
/// strong the player has the ringing, it does not clip by itself.
fn bounded(sample: f32) -> f32 {
    const KNEE: f32 = 0.6;
    let over = sample.abs() - KNEE;
    if over <= 0. {
        return sample;
    }
    (KNEE + (1. - KNEE) * over / (over + 1. - KNEE)).copysign(sample)
}

/// Too small to hear, and slow to work with.
const FAINT: f32 = 1e-15;

/// Eight delays fed back into one another through a Householder matrix, each band losing
/// with every round what it loses in the place itself.
pub struct Ringing {
    hall: Arc<Hall>,
    seen: u32,
    /// The place as it rings and as it was last read, the decay as its logarithm; none until
    /// there has been one.
    space: Option<Glide<{ 2 * BANDS }>>,
    /// Blocks since the glide's last step, and for how many frames nothing has rung.
    stepped: u32,
    still: u32,
    tuning_seen: u32,
    tuning: [f32; 3],
    split: Split,
    /// The same for the lines, at their rate.
    line_split: Split,
    /// The samples of every line, one line after another; each line's start, length and
    /// place in it.
    samples: Vec<f32>,
    lines: [(usize, usize, usize); LINES],
    low: [[f32; LINES]; 2],
    /// What each line keeps of each band a round, and what that is on its way to.
    keep: [[f32; LINES]; BANDS],
    keep_to: [[f32; LINES]; BANDS],
    /// The same of what each band is turned by: in what is to ring, and in the echoes.
    tone: [[f32; BANDS]; 2],
    tone_to: [[f32; BANDS]; 2],
    tone_low: [[f32; 4]; 2],
    /// Frames the lines may still hold something for.
    awake: u32,
    longest: f32,
    /// What the lines last gave each ear.
    last: [f32; 2],
    out: [[f32; 2]; BLOCK],
    /// Samples of `out` already played.
    played: usize,
}

impl Ringing {
    fn new(hall: Arc<Hall>) -> Self {
        let rate = hall.rate as f32;
        let mut start = 0;
        let lines = LENGTHS.map(|seconds| {
            let length = ((seconds * rate / 2.) as usize | 1).max(TICKS);
            let line = (start, length, 0);
            start += length;
            line
        });
        Self {
            seen: 0,
            space: None,
            stepped: 0,
            still: 0,
            tuning_seen: 0,
            tuning: [1.; 3],
            split: Split::new(rate),
            line_split: Split::new(rate / 2.),
            samples: vec![0.; start],
            lines,
            low: [[0.; LINES]; 2],
            keep: [[0.; LINES]; BANDS],
            keep_to: [[0.; LINES]; BANDS],
            tone: [[1.; BANDS]; 2],
            tone_to: [[1.; BANDS]; 2],
            tone_low: [[0.; 4]; 2],
            awake: 0,
            longest: 0.,
            last: [0.; 2],
            out: [[0.; 2]; BLOCK],
            played: 2 * BLOCK,
            hall,
        }
    }

    fn turn(&mut self) {
        let space = self.hall.space.read(&mut self.seen);
        let tuning = self.hall.tuning.read(&mut self.tuning_seen);
        let mut changed = tuning.is_some();
        self.tuning = tuning.unwrap_or(self.tuning);
        if let Some(mut values) = space {
            for decay in &mut values[..BANDS] {
                *decay = decay.clamp(0.05, 6.).ln();
            }
            match &mut self.space {
                // What rang so long ago is nothing to go from.
                Some(glide) if (self.still as f32) < FORGOTTEN * self.hall.rate as f32 => {
                    glide.to = values;
                }
                place => {
                    *place = Some(Glide::at(values));
                    changed = true;
                }
            }
        }
        let Some(glide) = &mut self.space else {
            return;
        };
        self.stepped += 1;
        if self.stepped >= GLIDE_BLOCKS {
            self.stepped = 0;
            if !glide.there() {
                glide.go((GLIDE_BLOCKS as usize * BLOCK) as f32 / self.hall.rate as f32);
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let values = glide.now;
        let [echoes, reverb, length] = self.tuning;
        let rate = self.hall.rate as f32 / 2.;
        let decay: [f32; BANDS] =
            std::array::from_fn(|band| (values[band].exp() * length).clamp(0.05, 12.));
        let tone: [f32; BANDS] = std::array::from_fn(|band| values[BANDS + band].max(0.).sqrt());
        let mut mean = [0.; BANDS];
        for (index, (_, length, _)) in self.lines.iter().enumerate() {
            let seconds = *length as f32 / rate;
            let wanted = decay.map(|decay| 10_f32.powf(-3. * seconds / decay));
            let gains = self.line_split.gains(wanted, 0.9995);
            for band in 0..BANDS {
                self.keep_to[band][index] = gains[band];
                mean[band] += wanted[band] * wanted[band] / LINES as f32;
            }
        }
        // So that what rings holds as much energy, all of it together, as what was sent; and
        // what the player has ring for longer more, so that it starts out no quieter.
        let ringing = reverb * length.sqrt();
        let level: [f32; BANDS] = std::array::from_fn(|band| {
            HALVED[band] * tone[band] * ((1. - mean[band]) / mean[band]).sqrt() * ringing
        });
        let tone = tone.map(|tone| tone * echoes);
        self.tone_to = [self.split.gains(level, 120.), self.split.gains(tone, 120.)];
        self.longest = decay.into_iter().fold(0., f32::max);
        if self.awake == 0 {
            (self.keep, self.tone) = (self.keep_to, self.tone_to);
        }
    }

    fn work(&mut self) {
        self.turn();
        let clock = self.hall.clock.load(Relaxed);
        let to_come = self.hall.until.load(Relaxed).wrapping_sub(clock) as i32;
        if to_come > 0 {
            self.still = 0;
            self.awake = (self.longest.max(0.1) * self.hall.rate as f32) as u32 + BLOCK as u32;
        } else if self.awake == 0 {
            // So that it never falls so far behind as to seem ahead.
            self.hall.until.store(clock, Relaxed);
            self.still = self.still.saturating_add(BLOCK as u32);
            self.out = [[0.; 2]; BLOCK];
            return;
        } else {
            self.awake = self.awake.saturating_sub(BLOCK as u32);
            if self.awake == 0 {
                self.samples.fill(0.);
                self.low = [[0.; LINES]; 2];
                self.last = [0.; 2];
                self.tone_low = [[0.; 4]; 2];
            }
        }
        // Take what was sent for this block, and leave the ring empty behind.
        let mut sent = [[0.; 4]; BLOCK];
        let mask = self.hall.ring.len() - 1;
        if to_come > 0 {
            for (index, sent) in sent.iter_mut().enumerate() {
                let frame = &self.hall.ring[(clock as usize + index) & mask];
                for (sent, waiting) in sent.iter_mut().zip(frame) {
                    *sent = load(waiting);
                    store(waiting, 0.);
                }
            }
        }
        // A change of the place is eased in over some blocks.
        for (value, to) in (self.keep.iter_mut().flatten())
            .zip(self.keep_to.iter().flatten())
            .chain(
                self.tone
                    .iter_mut()
                    .flatten()
                    .zip(self.tone_to.iter().flatten()),
            )
        {
            *value += (to - *value) * 0.03;
        }
        // The lines' ends, by frame and then by line.
        let mut ends = [[0.; LINES]; TICKS];
        for (index, (start, length, at)) in self.lines.iter().enumerate() {
            let line = &self.samples[*start..start + length];
            let (head, tail) = (&line[*at..], &line[..*at]);
            for (end, sample) in ends.iter_mut().zip(head.iter().chain(tail)) {
                end[index] = *sample;
            }
        }
        // Each band of what was sent as loud as the place has it.
        let [low_pole, under_pole] = self.split.poles;
        // The three side by side: each step waits for the last, so one after another they
        // would take three times as long. The fourth is nothing.
        let tones: [[f32; 4]; BANDS] = std::array::from_fn(|band| {
            let [rings, echoes] = [self.tone[0][band], self.tone[1][band]];
            [echoes, echoes, rings, 0.]
        });
        let [mut low, mut under] = self.tone_low;
        for frame in &mut sent {
            for lane in 0..4 {
                low[lane] += low_pole * (frame[lane] - low[lane]) + FAINT;
                under[lane] += under_pole * (frame[lane] - under[lane]) + FAINT;
                frame[lane] = tones[0][lane] * low[lane]
                    + tones[1][lane] * (under[lane] - low[lane])
                    + tones[2][lane] * (frame[lane] - under[lane]);
            }
        }
        self.tone_low = [low, under];
        let [low_pole, under_pole] = self.line_split.poles;
        let [keep_low, keep_middle, keep_high] = self.keep;
        let [mut low, mut under] = self.low;
        let mut last = self.last;
        let scale = 0.5 / (LINES as f32).sqrt();
        for ((end, sent), out) in (ends.iter_mut())
            .zip(sent.as_chunks::<2>().0)
            .zip(self.out.as_chunks_mut::<2>().0)
        {
            // All lines side by side, each step for all of them at once.
            let ends = *end;
            low = all(|line| low[line] + low_pole * (ends[line] - low[line]) + FAINT);
            under = all(|line| under[line] + under_pole * (ends[line] - under[line]) + FAINT);
            let kept = all(|line| {
                keep_low[line] * low[line]
                    + keep_middle[line] * (under[line] - low[line])
                    + keep_high[line] * (ends[line] - under[line])
            });
            // The ears' signs and the sum, by halves.
            let pairs: [[f32; 2]; 4] = std::array::from_fn(|i| {
                [kept[2 * i] + kept[2 * i + 1], kept[2 * i] - kept[2 * i + 1]]
            });
            let left = pairs[0][0] - pairs[1][0] + pairs[2][0] - pairs[3][0];
            let right = pairs[0][1] + pairs[1][1] - pairs[2][1] - pairs[3][1];
            for (ear, now) in [left, right].into_iter().enumerate() {
                out[0][ear] = sent[0][ear] + 0.5 * (last[ear] + now);
                out[1][ear] = sent[1][ear] + now;
                last[ear] = now;
            }
            let sum = pairs[0][0] + pairs[1][0] + pairs[2][0] + pairs[3][0];
            let fed = (sent[0][2] + sent[1][2]) * scale - sum * (2. / LINES as f32);
            *end = all(|line| kept[line] + fed);
        }
        self.low = [low, under];
        self.last = last;
        for sample in self.out.as_flattened_mut() {
            *sample = bounded(*sample);
        }
        for (index, (start, length, at)) in self.lines.iter_mut().enumerate() {
            let line = &mut self.samples[*start..*start + *length];
            let (tail, head) = line.split_at_mut(*at);
            for (sample, end) in head.iter_mut().chain(tail).zip(&ends) {
                *sample = end[index];
            }
            *at = (*at + TICKS) % *length;
        }
    }
}

impl Iterator for Ringing {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.played == 2 * BLOCK {
            self.work();
            self.played = 0;
        }
        let sample = self.out[self.played / 2][self.played % 2];
        self.played += 1;
        if self.played.is_multiple_of(2) {
            let clock = self.hall.clock.load(Relaxed);
            self.hall.clock.store(clock.wrapping_add(1), Relaxed);
        }
        Some(sample)
    }
}

impl Source for Ringing {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        self.hall.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests;
