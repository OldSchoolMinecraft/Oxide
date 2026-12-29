//! One ordered worker owns the region files and level writes. Streaming can poll
//! read results, while world changes and final saves can wait for an ordered reply.
use super::*;
use crate::world_save::{LoadedChunk, SaveFiles};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{SyncSender, sync_channel};

/// How many chunks may be on their way at once: read, made, or waiting to be settled. At 60
/// frames a second a chunk is some frames on its way, and the workers must not run dry.
pub(super) const PREFETCH: usize = 256;
/// How many chunks may leave the world in one frame, if there is time.
pub(super) const DEPARTURES: usize = 64;

pub(super) struct ChunkSnapshot {
    pub key: ChunkKey,
    pub chunk: Arc<Chunk>,
    pub extra: Tag,
    pub signs: Vec<(IVec3, [String; 4])>,
    pub time: i64,
}

impl ChunkSnapshot {
    fn write(&self, files: &mut SaveFiles) -> Result<()> {
        files.save_chunk(self.key, &self.chunk, &self.extra, &self.signs, self.time)
    }
}

#[cfg(not(target_arch = "wasm32"))]
type Job = Box<dyn FnOnce(&mut SaveFiles) + Send>;
type ChunkRead = Result<Option<LoadedChunk>>;

pub(super) struct Saving {
    #[cfg(not(target_arch = "wasm32"))]
    jobs: SyncSender<Job>,
    /// The browser build has no threads: each job runs, in order, as it is submitted.
    #[cfg(target_arch = "wasm32")]
    files: std::cell::RefCell<SaveFiles>,
}

impl Saving {
    #[cfg(target_arch = "wasm32")]
    pub fn new(files: SaveFiles) -> Result<Self> {
        Ok(Self {
            files: files.into(),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(mut files: SaveFiles) -> Result<Self> {
        let (jobs, inbox) = sync_channel::<Job>(PREFETCH);
        std::thread::Builder::new()
            .name("world save I/O".into())
            .spawn(move || {
                for job in inbox {
                    job(&mut files);
                }
            })?;
        Ok(Self { jobs })
    }

    fn submit<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut SaveFiles) -> Result<T> + Send + 'static,
        wait_for_space: bool,
    ) -> Result<Option<Receiver<Result<T>>>> {
        let (reply, receive) = channel();
        #[cfg(target_arch = "wasm32")]
        {
            let _ = wait_for_space;
            let _ = reply.send(work(&mut self.files.borrow_mut()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let job = Box::new(move |files: &mut SaveFiles| {
            let _ = reply.send(work(files));
        });
        #[cfg(not(target_arch = "wasm32"))]
        if wait_for_space {
            self.jobs
                .send(job)
                .map_err(|_| anyhow::anyhow!("World save worker stopped"))?;
        } else {
            match self.jobs.try_send(job) {
                Ok(()) => {}
                Err(std::sync::mpsc::TrySendError::Full(_)) => return Ok(None),
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                    anyhow::bail!("World save worker stopped")
                }
            }
        }
        Ok(Some(receive))
    }

    fn wait<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut SaveFiles) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.submit(work, true)?.unwrap().recv()?
    }

    pub fn read(&self, key: ChunkKey) -> ChunkRead {
        self.wait(move |files| files.load_chunk(key))
    }

    pub fn prefetch(&self, key: ChunkKey) -> Result<Option<Receiver<ChunkRead>>> {
        self.submit(move |files| files.load_chunk(key), false)
    }

    pub fn set_dimension(&self, dimension: i8) -> Result<()> {
        self.wait(move |files| files.set_dimension(dimension))
    }

    pub fn load_guest(&self, key: String) -> Result<Option<PlayerData>> {
        self.wait(move |files| files.load_guest(&key))
    }

    pub fn save_guest(&self, key: String, player: &PlayerData) -> Result<()> {
        let tag = player.to_nbt();
        self.wait(move |files| files.save_guest(&key, &tag))
    }

    /// Writes a guest's file when the worker gets to it, which prints a failure. False when
    /// it has too much waiting already.
    pub fn queue_guest(&self, key: String, player: &PlayerData) -> Result<bool> {
        let tag = player.to_nbt();
        let work = move |files: &mut SaveFiles| {
            if let Err(error) = files.save_guest(&key, &tag) {
                eprintln!("A guest could not be saved: {error:#}");
            }
            Ok(())
        };
        Ok(self.submit(work, false)?.is_some())
    }

    pub fn write_chunk(&self, chunk: Arc<ChunkSnapshot>) -> Result<Option<Receiver<Result<()>>>> {
        self.submit(move |files| chunk.write(files), false)
    }

    pub fn save_all(&self, level: Tag, chunks: Vec<Arc<ChunkSnapshot>>) -> Result<()> {
        self.wait(move |files| {
            files.save_level(&level)?;
            for chunk in chunks {
                chunk.write(files)?;
            }
            files.flush_regions()
        })
    }

    pub fn autosave(
        &self,
        level: Tag,
        chunks: Vec<ChunkSnapshot>,
    ) -> Result<Option<Receiver<Result<()>>>> {
        self.submit(
            move |files| {
                files.save_level(&level)?;
                for chunk in chunks {
                    chunk.write(files)?;
                }
                Ok(())
            },
            false,
        )
    }
}

pub(super) enum Prefetched {
    Reading(Receiver<ChunkRead>),
    Ready(ChunkRead),
}

impl Prefetched {
    pub fn wait(self) -> ChunkRead {
        match self {
            Self::Reading(reply) => reply.recv()?,
            Self::Ready(saved) => saved,
        }
    }

    pub fn poll(&mut self) -> Option<&ChunkRead> {
        if let Self::Reading(reply) = self {
            let result = match reply.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("World save worker stopped"))
                }
            };
            *self = Self::Ready(result);
        }
        match self {
            Self::Ready(result) => Some(result),
            Self::Reading(_) => None,
        }
    }
}

pub(super) struct PendingUnload {
    pub snapshot: Arc<ChunkSnapshot>,
    pub reply: Receiver<Result<()>>,
}

pub(super) fn poll_write(reply: &Receiver<Result<()>>) -> Option<Result<()>> {
    match reply.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("World save worker stopped"))),
    }
}

pub(super) struct Autosave {
    pub reply: Receiver<Result<()>>,
    pub time: i64,
    pub keys: Vec<ChunkKey>,
}
