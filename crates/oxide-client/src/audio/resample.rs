//! Brings a sound to the rate it is played at, as rodio's own converter does it (a straight
//! line from one sample to the next), sample for sample, for a fraction of the work: that
//! one divides twice and moves small vectors about for each sample. Sounds that are heard
//! through the blocks around go by here; the time it saves is what their echoes cost.
use rodio::Source;

/// A source of one or two channels at the rate asked for. It must keep the format it has.
pub struct Resampled<S> {
    source: S,
    channels: usize,
    rate: u32,
    /// Sample rates of the source and of what comes out, by their least common terms.
    from: u32,
    to: u32,
    /// The frames on either side of the place now, and how far it is from the first to the
    /// second, in parts of `to`.
    before: [f32; 2],
    after: Option<[f32; 2]>,
    part: u32,
    /// One part, as a share of the way.
    one: f32,
    over: bool,
    /// The frame being given, and the next channel of it.
    frame: [f32; 2],
    channel: usize,
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

impl<S: Source> Resampled<S> {
    pub fn new(mut source: S, rate: u32) -> Self {
        let channels = usize::from(source.channels());
        assert!((1..=2).contains(&channels));
        let from = source.sample_rate().max(1);
        let common = common(from, rate);
        let before = take(&mut source, channels);
        let after = before.and_then(|_| take(&mut source, channels));
        Self {
            channels,
            rate,
            from: from / common,
            to: rate / common,
            over: before.is_none(),
            before: before.unwrap_or_default(),
            after,
            part: 0,
            one: common as f32 / rate as f32,
            frame: [0.; 2],
            channel: channels,
            source,
        }
    }

    #[inline]
    fn advance(&mut self) -> bool {
        if self.over {
            return false;
        }
        while self.part >= self.to {
            self.part -= self.to;
            let Some(after) = self.after else {
                self.over = true;
                return false;
            };
            self.before = after;
            self.after = take(&mut self.source, self.channels);
        }
        match self.after {
            Some(after) => {
                // Both channels, if there are two or not: that is quicker than to ask.
                let share = self.part as f32 * self.one;
                let before = self.before;
                self.frame = [
                    before[0] + (after[0] - before[0]) * share,
                    before[1] + (after[1] - before[1]) * share,
                ];
                self.part += self.from;
            }
            // The last one, once.
            None => {
                self.frame = self.before;
                self.over = true;
            }
        }
        true
    }
}

#[inline]
fn take(source: &mut impl Source, channels: usize) -> Option<[f32; 2]> {
    let mut frame = [source.next()?, 0.];
    if channels == 2 {
        frame[1] = source.next()?;
    }
    Some(frame)
}

impl<S: Source> Iterator for Resampled<S> {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.channel == self.channels {
            if !self.advance() {
                return None;
            }
            self.channel = 0;
        }
        let sample = self.frame[self.channel];
        self.channel += 1;
        Some(sample)
    }
}

impl<S: Source> Source for Resampled<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels as u16
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.source.total_duration()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::{buffer::SamplesBuffer, source::UniformSourceIterator};

    #[test]
    fn it_does_as_rodio_does() {
        let samples: Vec<f32> = (0..3000).map(|i| (i as f32 * 0.37).sin()).collect();
        for channels in [1, 2] {
            for from in [22_050, 30_870, 44_100, 48_000, 59_535, 96_000] {
                let source = || SamplesBuffer::new(channels, from, samples.clone());
                let ours: Vec<_> = Resampled::new(source(), 48_000).collect();
                let theirs: Vec<_> =
                    UniformSourceIterator::new(source(), channels, 48_000).collect();
                assert!(
                    ours.len().abs_diff(theirs.len()) <= 2 * usize::from(channels),
                    "{channels} {from}: {} {}",
                    ours.len(),
                    theirs.len()
                );
                let most = ours.len().min(theirs.len()) - 2 * usize::from(channels);
                for (index, (a, b)) in ours.iter().zip(&theirs).take(most).enumerate() {
                    assert!((a - b).abs() < 1e-6, "{channels} {from} {index}: {a} {b}");
                }
            }
        }
        assert_eq!(
            Resampled::new(SamplesBuffer::new(1, 44_100, Vec::<f32>::new()), 48_000).count(),
            0
        );
    }
}
