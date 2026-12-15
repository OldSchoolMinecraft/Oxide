//! A speaker's voice as a rodio source: it asks the speaker's jitter buffer for 20 ms at a time,
//! as the mixer plays them, so the audio device's own clock paces the voice. It never ends;
//! the game stops its sink when the speaker has been quiet for a while.

use std::sync::{Arc, Mutex};

use rodio::Source;

use super::{
    codec::{FRAME, SAMPLE_RATE},
    jitter::Jitter,
};

pub type Shared = Arc<Mutex<Jitter>>;

pub struct VoiceSource {
    jitter: Shared,
    frame: [f32; FRAME],
    at: usize,
}

impl VoiceSource {
    pub fn new(jitter: Shared) -> Self {
        Self {
            jitter,
            frame: [0.; FRAME],
            at: FRAME,
        }
    }
}

impl Iterator for VoiceSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.at == FRAME {
            let now = web_time::Instant::now();
            let mut jitter = self.jitter.lock().unwrap_or_else(|e| e.into_inner());
            jitter.pull(&mut self.frame, now);
            self.at = 0;
        }
        let sample = self.frame[self.at];
        self.at += 1;
        Some(sample)
    }
}

impl Source for VoiceSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}
