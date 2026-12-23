//! Chunk generation off the game thread. ChunkProviderGenerate.provideChunk depends only on
//! the seed and the chunk. Workers can finish in any order. Only the world thread
//! installs results, advances Nether decoration state, populates and lights chunks.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};

/// How many chunks the worker is asked for at once, so a moving player's old asks don't pile up.
const IN_FLIGHT: usize = saving::PREFETCH;

type Job = (Arc<Generator>, ChunkKey);

pub(super) struct Generating {
    jobs: Sender<Job>,
    made: Receiver<(Job, Arc<Chunk>, Duration)>,
    asked: HashSet<ChunkKey>,
    /// Chunks the worker has made, and the time it spent on them.
    pub(super) made_total: (u64, Duration),
    ready: HashMap<ChunkKey, (Arc<Generator>, Arc<Chunk>)>,
}

impl Generating {
    pub(super) fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (outbox, made) = channel();
        // Leave room for rendering, meshing and save I/O. Only the dequeue is
        // serialized. If no worker starts, sends fail and we generate locally.
        let inbox = Arc::new(Mutex::new(inbox));
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        for i in 0..(cores / 3).clamp(1, 4) {
            let inbox = inbox.clone();
            let outbox = outbox.clone();
            let _ = std::thread::Builder::new()
                .name(format!("chunk-generation-{i}"))
                .spawn(move || {
                    loop {
                        let Ok((generator, key)) = inbox.lock().unwrap().recv() else {
                            break;
                        };
                        let started = Instant::now();
                        let chunk = generator.chunk(key.0, key.1);
                        if outbox
                            .send(((generator, key), chunk, started.elapsed()))
                            .is_err()
                        {
                            break;
                        }
                    }
                });
        }
        Self {
            jobs,
            made,
            asked: HashSet::new(),
            made_total: (0, Duration::ZERO),
            ready: HashMap::new(),
        }
    }

    /// Takes in what the worker has made since.
    pub(super) fn collect(&mut self) {
        while let Ok(result) = self.made.try_recv() {
            self.accept(result);
        }
    }

    fn accept(&mut self, ((generator, key), chunk, took): (Job, Arc<Chunk>, Duration)) {
        self.made_total.0 += 1;
        self.made_total.1 += took;
        self.asked.remove(&key);
        self.ready.insert(key, (generator, chunk));
    }

    /// Only used when opening the world, never from a gameplay frame.
    pub(super) fn wait_for(&mut self, key: ChunkKey) {
        while self.asked.contains(&key) {
            let Ok(result) = self.made.recv() else {
                self.asked.clear();
                break;
            };
            self.accept(result);
        }
    }

    /// Asks the worker for `key` from `generator`, unless it's already asked for or made, or
    /// enough are. False when there's no worker to ask.
    pub(super) fn ask(&mut self, generator: &Arc<Generator>, key: ChunkKey) -> bool {
        if self.asked.contains(&key) || self.made_by(generator, key) {
            return true;
        }
        if self.asked.len() >= IN_FLIGHT {
            return true;
        }
        if self.jobs.send((generator.clone(), key)).is_err() {
            return false;
        }
        self.asked.insert(key);
        true
    }

    #[cfg(test)]
    pub(super) fn waiting(&self, key: ChunkKey) -> bool {
        self.asked.contains(&key)
    }

    pub(super) fn made_by(&self, generator: &Arc<Generator>, key: ChunkKey) -> bool {
        self.ready
            .get(&key)
            .is_some_and(|(g, _)| Arc::ptr_eq(g, generator))
    }

    /// The chunk the worker made for `key` from `generator`, if it has.
    pub(super) fn take(&mut self, generator: &Arc<Generator>, key: ChunkKey) -> Option<Arc<Chunk>> {
        let (g, chunk) = self.ready.remove(&key)?;
        Arc::ptr_eq(&g, generator).then_some(chunk)
    }

    /// Has a chunk `take` gave kept again.
    pub(super) fn put_back(
        &mut self,
        generator: &Arc<Generator>,
        key: ChunkKey,
        chunk: Arc<Chunk>,
    ) {
        self.ready.insert(key, (generator.clone(), chunk));
    }

    /// Forgets made chunks `keep` doesn't want.
    pub(super) fn retain(&mut self, keep: impl Fn(ChunkKey) -> bool) {
        self.ready.retain(|&key, _| keep(key));
    }
}

#[cfg(test)]
mod tests;
