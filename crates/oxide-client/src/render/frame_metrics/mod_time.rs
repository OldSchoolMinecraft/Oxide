//! Where the main thread's time for Lua mods goes, for the frame log: all the game does because
//! there are mods, not the scripts alone. Each stage is told apart from the ones within it, so
//! the columns add up. Off, and next to free, unless a frame log is written.

use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

/// What the game does for its mods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Whether a turn is due, screens kept in step, requests handed on.
    Host,
    /// The view of the game the scripts read.
    View,
    /// The blocks near the player, for them to read.
    Blocks,
    /// The entities, for them to read.
    Entities,
    /// The singleplayer world lent to them: its tick finished first, and what they ask done.
    Lend,
    /// Working out what happened, to tell them of.
    Notice,
    /// Tiles, models, lights, weather and sky.
    Looks,
    /// Their maps: jobs begun, pictures taken, chunks told of.
    Maps,
    /// What they have standing in the world.
    Things,
    /// Giving the frame's drawing to the mods' thread, and waiting for it to be done.
    Hand,
    Wait,
    /// Their drawing put together and sent to the card.
    Upload,
    /// Their drawing put into the frame's passes.
    Encode,
}

pub const STAGES: [(Stage, &str); 13] = [
    (Stage::Host, "host"),
    (Stage::View, "view"),
    (Stage::Blocks, "blocks"),
    (Stage::Entities, "entities"),
    (Stage::Lend, "lend"),
    (Stage::Notice, "notice"),
    (Stage::Looks, "looks"),
    (Stage::Maps, "maps"),
    (Stage::Things, "things"),
    (Stage::Hand, "hand"),
    (Stage::Wait, "wait"),
    (Stage::Upload, "upload"),
    (Stage::Encode, "encode"),
];

/// No stage, or script number `at - SCRIPTS`.
const NOTHING: usize = usize::MAX;
const SCRIPTS: usize = STAGES.len();

struct Clock {
    on: Cell<bool>,
    /// What the time is being counted to, and since when.
    now: Cell<usize>,
    since: Cell<Option<Instant>>,
    stages: [Cell<u64>; STAGES.len()],
    /// The scripts' time by their mods' ids.
    scripts: RefCell<Vec<(String, u64)>>,
}

thread_local! {
    static CLOCK: Clock = const {
        Clock {
            on: Cell::new(false),
            now: Cell::new(NOTHING),
            since: Cell::new(None),
            stages: [const { Cell::new(0) }; STAGES.len()],
            scripts: RefCell::new(Vec::new()),
        }
    };
}

impl Clock {
    /// Counts the time so far to what was running, and begins `next`.
    fn turn(&self, next: usize) -> usize {
        let last = self.now.replace(next);
        // Between stages the time is nobody's: the clock is read only where it counts.
        let now = (last != NOTHING || next != NOTHING).then(Instant::now);
        if let (Some(since), Some(now)) = (self.since.replace(now), now) {
            let spent = now.duration_since(since).as_nanos() as u64;
            if last < SCRIPTS {
                self.stages[last].set(self.stages[last].get() + spent);
            } else if last != NOTHING {
                self.scripts.borrow_mut()[last - SCRIPTS].1 += spent;
            }
        }
        last
    }
}

/// Counts to a stage or a script until it is dropped.
#[must_use]
pub struct Counting(Option<usize>);

impl Drop for Counting {
    fn drop(&mut self) {
        if let Some(before) = self.0 {
            CLOCK.with(|clock| clock.turn(before));
        }
    }
}

/// Has this thread count, from now on.
pub fn begin() {
    CLOCK.with(|clock| clock.on.set(true));
}

/// Whether this thread counts.
pub fn counting() -> bool {
    CLOCK.with(|clock| clock.on.get())
}

pub fn stage(stage: Stage) -> Counting {
    CLOCK.with(|clock| Counting(clock.on.get().then(|| clock.turn(stage as usize))))
}

/// The time in the scripts of the mod `id`, and in what they call.
pub fn script(id: &str) -> Counting {
    CLOCK.with(|clock| {
        if !clock.on.get() {
            return Counting(None);
        }
        let at = {
            let mut scripts = clock.scripts.borrow_mut();
            scripts
                .iter()
                .position(|(held, _)| held == id)
                .unwrap_or_else(|| {
                    scripts.push((id.to_owned(), 0));
                    scripts.len() - 1
                })
        };
        Counting(Some(clock.turn(SCRIPTS + at)))
    })
}

/// What was counted since this was last asked, in milliseconds: all of it, the stages, and the
/// scripts as `id=ms` with bars between.
#[derive(Debug, Default)]
pub struct Spent {
    pub total: f64,
    pub stages: [f64; STAGES.len()],
    pub scripts: String,
}

pub fn take() -> Spent {
    use std::fmt::Write;
    let ms = |nanos: u64| nanos as f64 / 1e6;
    CLOCK.with(|clock| {
        let stages = std::array::from_fn(|at| ms(clock.stages[at].take()));
        let mut total: f64 = stages.iter().sum();
        let mut scripts = String::new();
        for (id, spent) in clock.scripts.borrow_mut().iter_mut() {
            let spent = ms(std::mem::take(spent));
            total += spent;
            if !scripts.is_empty() {
                scripts.push('|');
            }
            let _ = write!(scripts, "{id}={spent:.5}");
        }
        Spent {
            total,
            stages,
            scripts,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn what_is_within_a_stage_is_not_counted_twice() {
        let wait = || std::thread::sleep(Duration::from_millis(5));
        drop(stage(Stage::Host));
        assert_eq!(take().total, 0., "nothing is counted until it is begun");
        begin();
        let started = Instant::now();
        {
            let _host = stage(Stage::Host);
            wait();
            {
                let _script = script("a.b");
                wait();
                let _view = stage(Stage::View);
                wait();
            }
            wait();
        }
        let all = started.elapsed().as_secs_f64() * 1000.;
        let spent = take();
        assert!(spent.stages[Stage::Host as usize] >= 10.);
        assert!(spent.stages[Stage::View as usize] >= 5.);
        assert!(spent.scripts.starts_with("a.b="), "{}", spent.scripts);
        assert!(spent.total >= 20. && spent.total <= all, "{}", spent.total);
        assert_eq!(take().total, 0.);
    }

    #[test]
    fn the_stages_are_in_the_order_of_their_names() {
        for (at, (stage, _)) in STAGES.iter().enumerate() {
            assert_eq!(*stage as usize, at);
        }
    }
}
