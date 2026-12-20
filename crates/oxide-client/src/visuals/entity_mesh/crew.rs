//! Threads that build some of a crowd's meshes beside the game's own, each from a stretch of
//! the entities in view; the stretches are joined in their order, so the mesh is the one the
//! game's thread would have made alone (`a_crowd_built_by_many_is_built_as_by_one`).

use std::sync::{Mutex, OnceLock, mpsc};

/// Something a thread of the crew is to do, its lifetime told away: `Crew::run` waits for it,
/// whatever happens, before what it borrows can go.
type Job = Box<dyn FnOnce() + Send + 'static>;

pub struct Crew {
    jobs: Vec<Mutex<mpsc::Sender<Job>>>,
}

/// The crew, made the first time it is wanted: as many threads as leave two of the machine's
/// to the game's thread and the card's, no more than six. None on a machine of four or fewer.
pub fn crew() -> Option<&'static Crew> {
    static CREW: OnceLock<Option<Crew>> = OnceLock::new();
    CREW.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let size = threads.saturating_sub(2).min(6);
        if size < 2 {
            return None;
        }
        let jobs = (0..size)
            .map(|at| {
                let (give, take) = mpsc::channel::<Job>();
                std::thread::Builder::new()
                    .name(format!("entity-mesh-{at}"))
                    .spawn(move || {
                        for job in take {
                            job();
                        }
                    })
                    .ok()?;
                Some(Mutex::new(give))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Crew { jobs })
    })
    .as_ref()
}

impl Crew {
    pub fn size(&self) -> usize {
        self.jobs.len()
    }

    /// Runs `work(i)` for each `i` below `count` on the crew, `count` being at most its size,
    /// while `own` runs on this thread; gives what each gave, in order.
    pub fn run<T: Send>(
        &self,
        count: usize,
        work: &(dyn Fn(usize) -> T + Sync),
        own: impl FnOnce(),
    ) -> Vec<T> {
        assert!(count <= self.jobs.len());
        let (give, take) = mpsc::channel::<(usize, std::thread::Result<T>)>();
        // What is waited for when this returns or unwinds: every job sent.
        struct Wait<'a, T> {
            take: &'a mpsc::Receiver<(usize, std::thread::Result<T>)>,
            out: Vec<Option<std::thread::Result<T>>>,
            left: usize,
        }
        impl<T> Wait<'_, T> {
            fn all(&mut self) {
                while self.left > 0 {
                    let Ok((at, result)) = self.take.recv() else {
                        break;
                    };
                    self.out[at] = Some(result);
                    self.left -= 1;
                }
            }
        }
        impl<T> Drop for Wait<'_, T> {
            fn drop(&mut self) {
                self.all();
            }
        }
        let mut wait = Wait {
            take: &take,
            out: (0..count).map(|_| None).collect(),
            left: 0,
        };
        for (at, jobs) in self.jobs.iter().take(count).enumerate() {
            let give = give.clone();
            let job = move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(at)));
                let _ = give.send((at, result));
            };
            let job: Box<dyn FnOnce() + Send + '_> = Box::new(job);
            // SAFETY: `wait` receives from every job sent before this function returns or
            // unwinds, and a job sends only once it is done with `work`, so nothing it borrows
            // is used after it goes. A thread that is gone drops its job unrun, and so its
            // `give`, which ends the wait.
            let job: Job = unsafe { std::mem::transmute(job) };
            if jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .send(job)
                .is_ok()
            {
                wait.left += 1;
            } else {
                wait.out[at] = Some(Ok(work(at)));
            }
        }
        drop(give);
        own();
        wait.all();
        let out = std::mem::take(&mut wait.out);
        out.into_iter()
            .map(|result| match result.expect("every job answers") {
                Ok(value) => value,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    }
}
