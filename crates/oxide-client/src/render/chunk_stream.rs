//! Bounded background meshing. Only immutable, nine-chunk snapshots cross threads.
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
};
use web_time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};

use crate::{
    mesh::MeshedSection,
    terrain::{ALL_SECTIONS, ChunkPos, Terrain},
};

/// The columns about one, as far as `reach`.
fn neighbours((x, z): ChunkPos, reach: i32) -> impl Iterator<Item = ChunkPos> {
    (-reach..=reach)
        .flat_map(move |dx| (-reach..=reach).map(move |dz| (x + dx, z + dz)))
        .filter(move |&key| key != (x, z))
}

/// Rebuilt sections of one column.
pub type ColumnSections = (ChunkPos, Vec<MeshedSection>);

fn priority(center: ChunkPos, key: ChunkPos) -> (i64, ChunkPos) {
    let dx = i64::from(key.0) - i64::from(center.0);
    let dz = i64::from(key.1) - i64::from(center.1);
    (dx * dx + dz * dz, key)
}

/// Most columns uploaded in one frame. Workers mesh up to this many columns
/// ahead of the uploads, so meshing isn't limited to one column per worker per frame.
const MAX_UPLOADS: usize = 8;
/// The game's own: how many columns may be meshing or waiting for upload beyond the workers,
/// and how many of them may wait for a worker. A frame at 60 a second is long enough for the
/// workers to mesh a hundred.
const AHEAD: usize = 160;
const QUEUE: usize = 96;
/// How long a frame goes on handing out jobs, beyond one for each worker.
const DISPATCH_SHARE: Duration = Duration::from_micros(300);
/// How far an arrival's decoration and light change the columns about it.
const HOLD: i32 = 2;
/// How often the columns held for their neighbours are looked at again without cause.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

struct Job {
    key: ChunkPos,
    revision: u64,
    sections: u8,
    terrain: Terrain,
    cancelled: Arc<AtomicBool>,
}

struct Completed {
    key: ChunkPos,
    revision: u64,
    mesh: std::result::Result<Option<Vec<MeshedSection>>, String>,
    mesh_ms: f64,
}

#[derive(Default, Clone, Copy)]
pub struct StreamStats {
    pub workers: usize,
    pub pending: usize,
    pub running: usize,
    pub accepted: u64,
    pub discarded: u64,
    /// Last accepted revision: first dirty notification through ready-to-upload.
    pub latency_ms: f64,
    pub mesh_ms: f64,
    /// Plain-cube faces of the last accepted column and the quads they became.
    pub greedy: crate::mesh::GreedyStats,
}

/// Gives `stream` what has changed in `session`'s world since the last frame, and holds back
/// what would only be meshed again while it loads. `changed` is told of each column.
pub fn note_changes(
    stream: &mut ChunkStream,
    session: &mut crate::network::Session,
    mut changed: impl FnMut(&Terrain, ChunkPos),
) {
    let loading = session.is_local() && !session.loaded();
    let dirty = std::mem::take(&mut session.dirty);
    let came: Vec<_> = dirty
        .iter()
        .filter(|(_, all)| *all == u8::MAX)
        .map(|d| d.0)
        .collect();
    for (key, sections) in dirty {
        stream.invalidate_sections(&session.terrain, key, sections);
        changed(&session.terrain, key);
        if loading && session.terrain.chunks.contains_key(&key) {
            stream.hold(key, |near| session.awaits(near));
        }
    }
    stream.came(&came, |near| session.awaits(near));
    stream.look_again(|near| session.awaits(near));
}

/// Lets go, on the worker, of what only shader packs draw.
fn slim(mut sections: Vec<MeshedSection>) -> Vec<MeshedSection> {
    if !cfg!(any(test, debug_assertions)) {
        for section in &mut sections {
            section.prepared.opaque = Default::default();
        }
    }
    sections
}

/// The jobs given out and not yet begun. `None` once there will be no more.
#[derive(Default)]
struct Jobs {
    waiting: Mutex<Option<VecDeque<Job>>>,
    work: Condvar,
}

impl Jobs {
    fn waiting(&self) -> MutexGuard<'_, Option<VecDeque<Job>>> {
        self.waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    fn next(&self) -> Option<Job> {
        let mut waiting = self.waiting();
        loop {
            if let Some(job) = waiting.as_mut()?.pop_front() {
                return Some(job);
            }
            waiting = self
                .work
                .wait(waiting)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

pub struct ChunkStream {
    workers: Vec<JoinHandle<()>>,
    jobs: Arc<Jobs>,
    /// Jobs still to be put where the workers find them.
    unsent: Vec<Job>,
    /// Jobs whose results haven't been received yet.
    out: usize,
    /// `AHEAD` and `QUEUE`, or less for tests.
    ahead: usize,
    queue: usize,
    completed: Receiver<Completed>,
    ready: Vec<Completed>,
    interactive: crate::terrain::Dirty,
    // One coalesced revision and section mask per dirty column, including jobs
    // currently running. A job meshes the mask pending when it started.
    pending: BTreeMap<ChunkPos, (u64, u8)>,
    // Distance index over pending columns. Only movement changes their order.
    center: ChunkPos,
    nearest: BTreeSet<(i64, ChunkPos)>,
    // Pending columns not to be meshed yet: a neighbour is on its way, and with it they
    // would be meshed again.
    held: BTreeSet<ChunkPos>,
    looked: Option<Instant>,
    // The revision of each column being meshed or waiting in `ready`.
    running: BTreeMap<ChunkPos, u64>,
    revision: u64,
    dirty_since: BTreeMap<ChunkPos, Instant>,
    cancellation: BTreeMap<ChunkPos, Arc<AtomicBool>>,
    stats: StreamStats,
}

impl ChunkStream {
    #[cfg(test)]
    pub fn new() -> Result<Self> {
        Self::configured(0)
    }

    pub fn configured(threads: u8) -> Result<Self> {
        // The browser build has no threads; `dispatch` meshes on the game thread instead.
        if cfg!(target_arch = "wasm32") {
            return Self::with_workers(0);
        }
        let cores = thread::available_parallelism().map_or(2, usize::from);
        let count = match threads {
            0 => crate::threads::crew(),
            requested => usize::from(requested).clamp(1, 8).min(cores),
        };
        println!("Chunk streaming: {count} mesh workers.");
        let mut stream = Self::with_workers(count)?;
        (stream.ahead, stream.queue) = (AHEAD, QUEUE);
        Ok(stream)
    }

    fn with_workers(count: usize) -> Result<Self> {
        // `dispatch` bounds how many results can wait here.
        let (sender, completed) = mpsc::channel();
        let jobs = Arc::new(Jobs::default());
        *jobs.waiting() = Some(VecDeque::new());
        let mut stream = Self {
            workers: Vec::new(),
            jobs,
            unsent: Vec::new(),
            out: 0,
            ahead: MAX_UPLOADS,
            queue: 0,
            completed,
            ready: Vec::with_capacity(count + MAX_UPLOADS),
            interactive: Default::default(),
            pending: BTreeMap::new(),
            center: (0, 0),
            nearest: BTreeSet::new(),
            held: BTreeSet::new(),
            looked: None,
            running: BTreeMap::new(),
            revision: 0,
            dirty_since: BTreeMap::new(),
            cancellation: BTreeMap::new(),
            stats: StreamStats::default(),
        };
        for worker in 0..count {
            let jobs = Arc::clone(&stream.jobs);
            let sender = sender.clone();
            let handle = thread::Builder::new()
                .name(format!("chunk-mesh-{worker}"))
                .spawn(move || {
                    crate::threads::step_back();
                    while let Some(job) = jobs.next() {
                        let started = Instant::now();
                        let mesh = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            crate::mesh::mesh_sections(&job.terrain, job.key, job.sections, || {
                                job.cancelled.load(Ordering::Relaxed)
                            })
                            .filter(|_| !job.cancelled.load(Ordering::Relaxed))
                            .map(slim)
                        }))
                        .map_err(|_| "Chunk meshing worker panicked".to_owned());
                        if sender
                            .send(Completed {
                                key: job.key,
                                revision: job.revision,
                                mesh,
                                mesh_ms: started.elapsed().as_secs_f64() * 1000.,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .context("Starting chunk mesh worker")?;
            stream.workers.push(handle);
        }
        Ok(stream)
    }

    pub fn invalidate(&mut self, terrain: &Terrain, key: ChunkPos) {
        self.invalidate_sections(terrain, key, ALL_SECTIONS);
    }

    /// Remeshes `sections` of `key`, together with any sections still pending.
    pub fn invalidate_sections(&mut self, terrain: &Terrain, key: ChunkPos, sections: u8) {
        if sections == 0 {
            return;
        }
        self.revision += 1;
        if let Some(cancelled) = self.cancellation.get(&key) {
            cancelled.store(true, Ordering::Relaxed);
        }
        if terrain.chunks.contains_key(&key) {
            let entry = self.pending.entry(key).or_insert_with(|| {
                self.nearest.insert(priority(self.center, key));
                (0, 0)
            });
            *entry = (self.revision, entry.1 | sections);
            self.dirty_since.entry(key).or_insert_with(Instant::now);
        } else {
            self.pending.remove(&key);
            self.nearest.remove(&priority(self.center, key));
            self.held.remove(&key);
            self.dirty_since.remove(&key);
            self.interactive.remove(&key);
        }
    }

    /// Holds the column back while `awaited` says that one within `HOLD` of it is on its way,
    /// for that one would have it meshed again. It is let go once the last of them has come
    /// (`came`), or when `look_again` finds none awaited any more.
    pub fn hold(&mut self, key: ChunkPos, awaited: impl Fn(ChunkPos) -> bool) {
        if !self.pending.contains_key(&key) {
            return;
        }
        if neighbours(key, HOLD).any(awaited) {
            self.nearest.remove(&priority(self.center, key));
            self.held.insert(key);
        } else {
            self.held.remove(&key);
            self.nearest.insert(priority(self.center, key));
        }
    }

    /// Looks again at the columns held about those `came` names: something has come there.
    pub fn came(&mut self, came: &[ChunkPos], awaited: impl Fn(ChunkPos) -> bool) {
        if self.held.is_empty() {
            return;
        }
        let near = came.iter().flat_map(|&key| neighbours(key, 1));
        let near: BTreeSet<_> = near.filter(|key| self.held.contains(key)).collect();
        for key in near {
            self.hold(key, &awaited);
        }
    }

    /// Lets go the columns held for one that is no longer on its way.
    pub fn look_again(&mut self, awaited: impl Fn(ChunkPos) -> bool) {
        if self.held.is_empty() || self.looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN) {
            return;
        }
        self.looked = Some(Instant::now());
        let center = self.center;
        let nearest = &mut self.nearest;
        self.held.retain(|&key| {
            let hold = neighbours(key, HOLD).any(&awaited);
            if !hold {
                nearest.insert(priority(center, key));
            }
            hold
        });
    }

    /// Prioritize an edited chunk and any neighbor whose faces changed.
    pub fn prioritize_edit(&mut self, pos: glam::IVec3) {
        crate::terrain::dirty_block(&mut self.interactive, pos);
        self.interactive
            .retain(|key, _| self.pending.contains_key(key));
    }

    /// Chunks whose jobs, or meshes not yet uploaded, came from a terrain snapshot.
    pub fn running(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.running.keys().copied()
    }

    pub fn stats(&self) -> StreamStats {
        StreamStats {
            workers: self.workers.len(),
            pending: self.pending.len(),
            running: self.out.min(self.workers.len()),
            ..self.stats
        }
    }

    /// Skip the bounded set of in-flight jobs instead of scanning the whole
    /// backlog per worker. Interactive edits still come before ordinary work.
    fn next_pending(&self) -> Option<(ChunkPos, u64, u8)> {
        let key = self
            .interactive
            .keys()
            .copied()
            .filter(|key| !self.running.contains_key(key))
            .min_by_key(|&key| priority(self.center, key))
            .or_else(|| {
                self.nearest
                    .iter()
                    .map(|&(_, key)| key)
                    .find(|key| !self.running.contains_key(key))
            })?;
        let (revision, sections) = self.pending[&key];
        Some((key, revision, sections))
    }

    /// Never waits for a worker. Jobs are given out for the idle workers and `queue` more, and
    /// only while fewer than the worker count plus `ahead` columns are meshing or waiting for
    /// upload, so snapshots and meshes stay bounded during a burst.
    pub fn dispatch(&mut self, terrain: &Terrain, center: ChunkPos) -> Result<()> {
        self.receive();
        if self.center != center {
            self.center = center;
            self.nearest = self
                .pending
                .keys()
                .filter(|key| !self.held.contains(key))
                .map(|&key| priority(center, key))
                .collect();
        }
        #[cfg(target_arch = "wasm32")]
        self.mesh_here(terrain);
        let limit = self.workers.len() + self.ahead;
        let most = match self.workers.len() {
            0 => 0,
            workers => workers + self.queue,
        };
        let started = Instant::now();
        let mut given = 0;
        while self.running.len() < limit && self.out < most {
            let Some((key, revision, sections)) = self.next_pending() else {
                break;
            };
            // What the player did is meshed at once; the land goes on in the next frame.
            if given >= self.workers.len().max(1)
                && started.elapsed() >= DISPATCH_SHARE
                && !self.interactive.contains(&key)
            {
                break;
            }
            let cancelled = Arc::new(AtomicBool::new(false));
            self.unsent.push(Job {
                key,
                revision,
                sections,
                terrain: terrain.meshing_snapshot(key),
                cancelled: Arc::clone(&cancelled),
            });
            given += 1;
            self.out += 1;
            self.running.insert(key, revision);
            self.cancellation.insert(key, cancelled);
        }
        self.send();
        if self.workers.iter().any(JoinHandle::is_finished) {
            return Err(anyhow!("Chunk mesh worker stopped"));
        }
        Ok(())
    }

    /// Puts the jobs where the workers find them. A worker may have lost its core with the lock
    /// held, so the game thread does not wait for it: what it cannot put there now goes with
    /// the next frame's.
    fn send(&mut self) {
        if self.unsent.is_empty() {
            return;
        }
        let mut waiting = match self.jobs.waiting.try_lock() {
            Ok(waiting) => waiting,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if let Some(waiting) = &mut *waiting {
            for job in self.unsent.drain(..) {
                // What the player did is not kept waiting behind the land.
                if self.interactive.contains(&job.key) {
                    waiting.push_front(job);
                } else {
                    waiting.push_back(job);
                }
            }
        }
        drop(waiting);
        self.jobs.work.notify_all();
    }

    /// The web build's meshing, without workers: the nearest pending columns, edited ones
    /// first, for a few milliseconds of each frame and at least one column.
    #[cfg(target_arch = "wasm32")]
    fn mesh_here(&mut self, terrain: &Terrain) {
        let started = Instant::now();
        while self.ready.len() < MAX_UPLOADS
            && (self.ready.is_empty() || started.elapsed() < Duration::from_millis(6))
        {
            let Some((key, revision, sections)) = self.next_pending() else {
                break;
            };
            let column = Instant::now();
            let mesh =
                crate::mesh::mesh_sections(&terrain.meshing_snapshot(key), key, sections, || false);
            self.running.insert(key, revision);
            self.ready.push(Completed {
                key,
                revision,
                mesh: Ok(mesh),
                mesh_ms: column.elapsed().as_secs_f64() * 1000.,
            });
        }
    }

    fn is_current(&self, done: &Completed) -> bool {
        self.pending
            .get(&done.key)
            .is_some_and(|&(revision, _)| revision == done.revision)
    }

    /// Takes in each result that has arrived. Stale results are dropped
    /// here; the rest wait in `ready` for upload.
    fn receive(&mut self) {
        while let Ok(done) = self.completed.try_recv() {
            self.out -= 1;
            self.cancellation.remove(&done.key);
            if self.is_current(&done) {
                self.ready.push(done);
            } else {
                self.running.remove(&done.key);
                self.stats.discarded += 1;
            }
        }
    }

    /// A stale result never replaces newer terrain or resurrects an unloaded chunk.
    pub fn next_ready(&mut self) -> Result<Option<ColumnSections>> {
        self.receive();
        while let Some(index) = self
            .ready
            .iter()
            .position(|done| self.interactive.contains(&done.key))
            .or_else(|| (!self.ready.is_empty()).then_some(0))
        {
            let done = self.ready.remove(index);
            self.running.remove(&done.key);
            if self.is_current(&done) {
                let Some(mesh) = done.mesh.map_err(anyhow::Error::msg)? else {
                    continue;
                };
                self.pending.remove(&done.key);
                self.nearest.remove(&priority(self.center, done.key));
                self.held.remove(&done.key);
                self.interactive.remove(&done.key);
                self.stats.latency_ms = self
                    .dirty_since
                    .remove(&done.key)
                    .map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
                self.stats.mesh_ms = done.mesh_ms;
                self.stats.greedy = crate::mesh::GreedyStats::default();
                for section in &mesh {
                    self.stats.greedy += section.greedy;
                }
                self.stats.accepted += 1;
                return Ok(Some((done.key, mesh)));
            }
            self.stats.discarded += 1;
        }
        Ok(None)
    }

    /// Frame limits include CPU buffer creation/staging time, with one atomic
    /// upload allowed to exceed the soft budget. The game uses its configured one.
    #[cfg(test)]
    pub fn upload_ready(
        &mut self,
        upload: impl FnMut(ChunkPos, Vec<MeshedSection>),
    ) -> Result<usize> {
        self.upload_ready_within(Duration::from_millis(2), 2, upload)
    }
    pub fn upload_ready_within(
        &mut self,
        budget: Duration,
        most: usize,
        mut upload: impl FnMut(ChunkPos, Vec<MeshedSection>),
    ) -> Result<usize> {
        let started = Instant::now();
        let mut count = 0;
        while started.elapsed() < budget && count < most {
            let Some((key, mesh)) = self.next_ready()? else {
                break;
            };
            upload(key, mesh);
            count += 1;
        }
        Ok(count)
    }
}

impl Drop for ChunkStream {
    fn drop(&mut self) {
        for cancelled in self.cancellation.values() {
            cancelled.store(true, Ordering::Relaxed);
        }
        self.jobs.waiting().take();
        self.jobs.work.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests;
