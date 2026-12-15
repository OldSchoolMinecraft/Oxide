//! Bounded background meshing. Only immutable, nine-chunk snapshots cross threads.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
};
use web_time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};

use crate::{
    mesh::MeshedSection,
    terrain::{ALL_SECTIONS, ChunkPos, Terrain},
};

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

struct Job {
    key: ChunkPos,
    revision: u64,
    sections: u8,
    terrain: Terrain,
    cancelled: Arc<AtomicBool>,
}

struct Completed {
    worker: usize,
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

struct Worker {
    sender: Option<SyncSender<Job>>,
    handle: Option<JoinHandle<()>>,
    /// Holds a job whose result hasn't been received yet.
    busy: bool,
}

pub struct ChunkStream {
    workers: Vec<Worker>,
    completed: Receiver<Completed>,
    ready: Vec<Completed>,
    interactive: crate::terrain::Dirty,
    // One coalesced revision and section mask per dirty column, including jobs
    // currently running. A job meshes the mask pending when it started.
    pending: BTreeMap<ChunkPos, (u64, u8)>,
    // Distance index over pending columns. Only movement changes their order.
    center: ChunkPos,
    nearest: BTreeSet<(i64, ChunkPos)>,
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
            0 => (cores / 2).clamp(1, 4),
            requested => usize::from(requested).clamp(1, 8).min(cores),
        };
        println!("Chunk streaming: {count} mesh workers.");
        Self::with_workers(count)
    }

    fn with_workers(count: usize) -> Result<Self> {
        // A worker publishes once per job and gets its next job only after that
        // result is received.
        let (sender, completed) = mpsc::sync_channel(count);
        let mut stream = Self {
            workers: Vec::new(),
            completed,
            ready: Vec::with_capacity(count + MAX_UPLOADS),
            interactive: Default::default(),
            pending: BTreeMap::new(),
            center: (0, 0),
            nearest: BTreeSet::new(),
            running: BTreeMap::new(),
            revision: 0,
            dirty_since: BTreeMap::new(),
            cancellation: BTreeMap::new(),
            stats: StreamStats::default(),
        };
        for worker in 0..count {
            let (jobs, receiver) = mpsc::sync_channel::<Job>(1);
            let sender = sender.clone();
            let handle = thread::Builder::new()
                .name(format!("chunk-mesh-{worker}"))
                .spawn(move || {
                    while let Ok(job) = receiver.recv() {
                        let started = Instant::now();
                        let mesh = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            crate::mesh::mesh_sections(&job.terrain, job.key, job.sections, || {
                                job.cancelled.load(Ordering::Relaxed)
                            })
                            .filter(|_| !job.cancelled.load(Ordering::Relaxed))
                        }))
                        .map_err(|_| "Chunk meshing worker panicked".to_owned());
                        if sender
                            .send(Completed {
                                worker,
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
            stream.workers.push(Worker {
                sender: Some(jobs),
                handle: Some(handle),
                busy: false,
            });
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
            self.dirty_since.remove(&key);
            self.interactive.remove(&key);
        }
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
            running: self.workers.iter().filter(|worker| worker.busy).count(),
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

    /// Never waits for a worker. Only idle workers get a job, and only while
    /// fewer than the worker count plus `MAX_UPLOADS` columns are meshing or
    /// waiting for upload, so snapshots and meshes stay bounded during a burst.
    pub fn dispatch(&mut self, terrain: &Terrain, center: ChunkPos) -> Result<()> {
        self.receive();
        if self.center != center {
            self.center = center;
            self.nearest = self
                .pending
                .keys()
                .map(|&key| priority(center, key))
                .collect();
        }
        #[cfg(target_arch = "wasm32")]
        self.mesh_here(terrain);
        let limit = self.workers.len() + MAX_UPLOADS;
        for i in 0..self.workers.len() {
            if self.running.len() >= limit {
                break;
            }
            if self.workers[i].busy {
                continue;
            }
            let Some((key, revision, sections)) = self.next_pending() else {
                break;
            };
            let worker = &mut self.workers[i];
            let cancelled = Arc::new(AtomicBool::new(false));
            worker
                .sender
                .as_ref()
                .unwrap()
                .try_send(Job {
                    key,
                    revision,
                    sections,
                    terrain: terrain.meshing_snapshot(key),
                    cancelled: Arc::clone(&cancelled),
                })
                .map_err(|_| anyhow!("Chunk mesh worker stopped or queue unexpectedly full"))?;
            worker.busy = true;
            self.running.insert(key, revision);
            self.cancellation.insert(key, cancelled);
        }
        Ok(())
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
                worker: 0,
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

    /// Frees the worker of each result that has arrived. Stale results are dropped
    /// here; the rest wait in `ready` for upload.
    fn receive(&mut self) {
        while let Ok(done) = self.completed.try_recv() {
            self.workers[done.worker].busy = false;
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
    /// upload allowed to exceed the soft 2 ms / 4 MiB limits. The game uses the
    /// configured budget; tests use this default of two.
    #[cfg(test)]
    pub fn upload_ready(
        &mut self,
        upload: impl FnMut(ChunkPos, Vec<MeshedSection>),
    ) -> Result<usize> {
        self.upload_ready_with_budget(2, upload)
    }
    pub fn upload_ready_with_budget(
        &mut self,
        limit: usize,
        mut upload: impl FnMut(ChunkPos, Vec<MeshedSection>),
    ) -> Result<usize> {
        let started = Instant::now();
        let mut bytes = 0;
        let mut count = 0;
        while count < limit.clamp(1, MAX_UPLOADS)
            && started.elapsed() < Duration::from_millis(2)
            && bytes < 4 * 1024 * 1024
        {
            let Some((key, mesh)) = self.next_ready()? else {
                break;
            };
            bytes += mesh
                .iter()
                .map(|section| section.prepared.bytes())
                .sum::<usize>();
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
        for worker in &mut self.workers {
            worker.sender.take();
        }
        for worker in &mut self.workers {
            if let Some(handle) = worker.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
mod tests;
