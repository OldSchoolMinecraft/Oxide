//! Where the mods draw a frame: on a thread beside the game's, while that builds the rest of
//! the same frame. The host with every VM of it is given to the thread and comes back before
//! the frame is put together, so a script sees and draws just what it would on the game's
//! thread, and the frame waits for it only where it takes longer than all else did.
//!
//! Between frames everything the mods do is on the game's thread as before: the host is then
//! at home, and `Lane` is it (`Deref`). Whatever asks for it while it is away waits for it.

use std::{
    cell::OnceCell,
    ops::{Deref, DerefMut},
    sync::mpsc::{Receiver, Sender, channel},
};

use super::{
    mod_events::{HostView, TilesTaken},
    mod_host::{Drawn, ModHost},
};
use crate::frame_metrics::mod_time::{self, Stage, stage};

struct Load {
    host: ModHost,
    drawn: Drawn,
    /// `drawn` is of the frame being made.
    fresh: bool,
    /// What the thread counted in the frame, for the frame log.
    spent: Option<mod_time::Spent>,
}

/// A frame for the mods to draw.
struct Frame {
    view: HostView,
    seconds: f64,
    hud: bool,
}

struct Parcel(Box<Load>);

// SAFETY: a host is not `Send` for the `Rc`s and the VMs in it. All of those are reached from
// the host alone: nothing it hands out holds one (what `take_*` gives is plain data and `Arc`s),
// and nothing of it is kept in a thread's own store. It is moved whole, by value, so only one
// thread has any of it at a time, and the channel orders what one did before what the other
// does. A Luau VM may be run by any thread, one at a time; mlua keeps nothing by thread but
// while it compiles.
unsafe impl Send for Parcel {}

struct Worker {
    to: Sender<(Parcel, Frame)>,
    back: Receiver<Parcel>,
}

impl Worker {
    fn start() -> Option<Self> {
        // With no thread to spare, the frame would only wait for another's turn to end.
        if std::thread::available_parallelism().map_or(1, usize::from) < 4 {
            return None;
        }
        let (to, frames) = channel::<(Parcel, Frame)>();
        let (done, back) = channel();
        let (counting, tiles) = (mod_time::counting(), TilesTaken::here());
        std::thread::Builder::new()
            .name("mods".into())
            // As the game's own thread has at the least.
            .stack_size(16 << 20)
            .spawn(move || {
                tiles.share();
                if counting {
                    mod_time::begin();
                }
                while let Ok((Parcel(mut load), frame)) = frames.recv() {
                    load.draw(frame);
                    load.spent = counting.then(mod_time::take);
                    if done.send(Parcel(load)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { to, back })
    }
}

impl Load {
    fn draw(&mut self, frame: Frame) {
        // The host switches the mods off if it fails; this is for what is left of it.
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.host.frame(Some(frame.view), frame.seconds, frame.hud);
            self.host.put_together(&mut self.drawn);
        }));
        self.fresh = true;
        if drawn.is_err() {
            self.drawn = Drawn::default();
        }
    }
}

pub struct Lane {
    /// Empty while the host is with the thread.
    load: OnceCell<Box<Load>>,
    worker: Option<Worker>,
    tried: bool,
}

impl Lane {
    pub fn new(host: ModHost) -> Self {
        let load = OnceCell::new();
        let _ = load.set(Box::new(Load {
            host,
            drawn: Drawn::default(),
            fresh: false,
            spent: None,
        }));
        Self {
            load,
            worker: None,
            tried: false,
        }
    }

    /// Has the mods draw a frame. It is theirs until the host is next asked for.
    pub fn draw(&mut self, view: HostView, seconds: f64, hud: bool) {
        if !self.tried {
            self.tried = true;
            self.worker = Worker::start();
        }
        let frame = Frame { view, seconds, hud };
        let Some(worker) = &self.worker else {
            self.home().draw(frame);
            return;
        };
        self.wait();
        let _counting = stage(Stage::Hand);
        let Some(load) = self.load.take() else {
            return;
        };
        if let Err(unsent) = worker.to.send((Parcel(load), frame)) {
            // The thread is gone: what it did is done here from now on.
            let (Parcel(load), frame) = unsent.0;
            let _ = self.load.set(load);
            self.worker = None;
            self.home().draw(frame);
        }
    }

    /// What they drew last.
    pub fn drawn(&mut self) -> &mut Drawn {
        &mut self.home().drawn
    }

    /// After a frame, when what the mods asked for in it is done: what they drew is put
    /// together again where that changed it, or where they were not asked to draw.
    pub fn finish_drawing(&mut self) {
        let load = self.home();
        if !std::mem::take(&mut load.fresh) || load.host.screen_changed(&load.drawn) {
            load.host.put_together(&mut load.drawn);
        }
    }

    /// What the thread counted since this was last asked.
    pub fn spent(&mut self) -> Option<mod_time::Spent> {
        self.home().spent.take()
    }

    /// Whether the host is with the mods' thread, drawing.
    pub fn away(&self) -> bool {
        self.load.get().is_none()
    }

    fn wait(&self) -> &Load {
        self.load.get_or_init(|| {
            let _counting = stage(Stage::Wait);
            let back = self.worker.as_ref().and_then(|w| w.back.recv().ok());
            // The thread catches what fails in it, and only ends when this does.
            back.expect("the mods' thread has the host").0
        })
    }

    fn home(&mut self) -> &mut Load {
        self.wait();
        self.load.get_mut().expect("at home")
    }
}

impl Deref for Lane {
    type Target = ModHost;
    fn deref(&self) -> &ModHost {
        &self.wait().host
    }
}

impl DerefMut for Lane {
    fn deref_mut(&mut self) -> &mut ModHost {
        &mut self.home().host
    }
}

impl Drop for Lane {
    /// The host goes on the game's thread, whose mods it shuts down.
    fn drop(&mut self) {
        self.wait();
    }
}

#[cfg(test)]
mod tests;
