//! Looks at the blocks around the listener for raytraced audio, away from the game's thread.
//!
//! The game says what plays and where (`Job`), with the chunks as they are (`View`); the
//! looking is done on a thread of its own, and what is found is set straight on the
//! sounds. Only where each sound seems to come from, and how rain sounds, goes back.
//! One job is done at a time: while one is, the game goes on without waiting for it.
use crate::{
    acoustic_filter, acoustics,
    echoes::{Detail, Echo, Rain, View},
    hall::{Echoes, Hall},
};
use glam::DVec3;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

/// A sound to be traced, and where to set what is found.
pub struct Ask {
    pub id: u64,
    pub position: DVec3,
    pub controls: acoustic_filter::Shared,
    pub echoes: Arc<Echoes>,
    /// Whether its echoes are to be found again too.
    pub echo: bool,
}

pub struct Job {
    pub view: View,
    pub listener: DVec3,
    /// How closely to look around anew, or only to trace the sounds.
    pub survey: Option<Detail>,
    pub raining: bool,
    pub tuning: acoustics::Tuning,
    pub asks: Vec<Ask>,
    /// The game's music, if it is playing: it rings in the place as it is looked at.
    pub music: Option<(acoustic_filter::Shared, Arc<Echoes>)>,
    pub hall: Option<Arc<Hall>>,
}

/// What goes back to the game.
pub struct Found {
    /// Where each sound seems to come from.
    pub heard: Vec<(u64, DVec3)>,
    /// How rain is heard, if it was asked for.
    pub rain: Option<Rain>,
    /// The listener's space, for a sound that has its own reverb.
    pub room: acoustics::Room,
    /// How long it took.
    #[cfg(test)]
    pub spent: std::time::Duration,
}

/// The low-pass corner, in Hz, the music keeps under water however strong the muffling is:
/// any lower and there would be no tune left.
const MUSIC_DULLEST: f32 = 450.;

/// Counts up each time the sounds are to be left alone: what was asked before is not set.
type Turn = Arc<Mutex<u32>>;

#[derive(Default)]
struct Ear {
    probe: acoustics::Probe,
}

impl Ear {
    fn work(&mut self, job: Job, turn: &Turn, asked: u32) -> Found {
        #[cfg(test)]
        let started = std::time::Instant::now();
        // Nothing is set once the game has moved on, nor while it does.
        let set = |set: &dyn Fn()| {
            let turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
            if *turn == asked {
                set();
            }
        };
        let mut rain = None;
        if let Some(detail) = job.survey {
            self.probe.set_detail(detail);
            self.probe.look(&job.view, job.listener);
            let space = self.probe.survey().space();
            if let Some(hall) = &job.hall {
                set(&|| hall.set(&space));
            }
            if let Some((controls, echoes)) = &job.music {
                // It is where the listener is, and so behind nothing; under water it is dull.
                let heard = job.tuning.of(self.probe.hear(&job.view, job.listener));
                let echo = Echo::around(&space);
                set(&|| {
                    echoes.set(&echo);
                    controls.set_tone(heard.tone);
                    controls.set(heard.gain, heard.cutoff.max(MUSIC_DULLEST), 0., 0.1);
                });
            }
            if job.raining {
                rain = Some(self.probe.survey().rain(&job.view));
            }
        } else {
            self.probe.stand(&job.view, job.listener);
        }
        let mut heard = Vec::with_capacity(job.asks.len());
        for ask in &job.asks {
            let sound = job.tuning.of(self.probe.hear(&job.view, ask.position));
            let echo = ask
                .echo
                .then(|| (self.probe.survey()).echo(&job.view, ask.position, sound.clear));
            set(&|| {
                if let Some(echo) = &echo {
                    ask.echoes.set(echo);
                }
                ask.controls.set_tone(sound.tone);
                ask.controls
                    .set(sound.gain, sound.cutoff, sound.wet, sound.decay);
            });
            heard.push((ask.id, sound.from));
        }
        Found {
            heard,
            rain,
            room: self.probe.room(),
            #[cfg(test)]
            spent: started.elapsed(),
        }
    }
}

/// To the helper's thread, and back from it.
type Line = (mpsc::Sender<(Job, u32)>, mpsc::Receiver<Found>);

/// The helper: a thread, or, where there is none to be had, the caller's own.
pub struct Surveyor {
    thread: Option<Line>,
    here: Ear,
    done: Option<Found>,
    busy: usize,
    turn: Turn,
}

impl Surveyor {
    /// On a thread of its own, if `apart` and there are threads.
    pub fn new(apart: bool) -> Self {
        let turn = Turn::default();
        let thread = (apart && !cfg!(target_arch = "wasm32"))
            .then(|| {
                let (send, jobs) = mpsc::channel::<(Job, u32)>();
                let (done, found) = mpsc::channel();
                let turn = turn.clone();
                std::thread::Builder::new()
                    .name("acoustics".into())
                    .spawn(move || {
                        let mut ear = Ear::default();
                        while let Ok((job, asked)) = jobs.recv() {
                            if done.send(ear.work(job, &turn, asked)).is_err() {
                                break;
                            }
                        }
                    })
                    .ok()
                    .map(|_| (send, found))
            })
            .flatten();
        Self {
            thread,
            here: Ear::default(),
            done: None,
            busy: 0,
            turn,
        }
    }

    /// A job is being done; only a new sound is worth asking after meanwhile.
    pub fn busy(&self) -> bool {
        self.busy > 0
    }

    pub fn ask(&mut self, job: Job) {
        let asked = *self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let job = match &self.thread {
            Some((send, _)) => match send.send((job, asked)) {
                Ok(()) => {
                    self.busy += 1;
                    return;
                }
                // The thread is gone: from now on it is done here.
                Err(mpsc::SendError((job, _))) => job,
            },
            None => job,
        };
        (self.thread, self.busy) = (None, 0);
        self.done = Some(self.here.work(job, &self.turn, asked));
    }

    /// What a job found, once.
    pub fn found(&mut self) -> Option<Found> {
        if self.busy > 0
            && let Some((_, found)) = &self.thread
        {
            match found.try_recv() {
                Ok(found) => {
                    self.busy -= 1;
                    return Some(found);
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    (self.thread, self.busy) = (None, 0);
                }
            }
        }
        self.done.take()
    }

    /// Waits for every job to be done, and says how long they took.
    #[cfg(test)]
    pub fn wait(&mut self) -> std::time::Duration {
        while self.busy > 0 {
            let (_, found) = self.thread.as_ref().unwrap();
            self.done = Some(found.recv().unwrap());
            self.busy -= 1;
        }
        self.done
            .as_ref()
            .map_or(std::time::Duration::ZERO, |found| found.spent)
    }

    /// Leaves the sounds alone from here on, whatever has been asked, while `clear` sets
    /// them as they are to stay.
    pub fn leave(&mut self, clear: impl FnOnce()) {
        let mut turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        *turn = turn.wrapping_add(1);
        clear();
    }
}
