//! New chunks settled off the game thread. What a chunk brings with it as it joins the world
//! (its light, the decoration it completes about it, and the light of that) is worked out by
//! a worker, on the chunks as they were when it was asked. The world then takes the result
//! whole, by swapping the chunks in, but only if everything the worker read still stands:
//! a result it takes is the one it would have come to itself just then. Otherwise the
//! arrivals go back to wait their turn, and after `PATIENCE` misses the game thread settles
//! the next chunk itself, as it does where there are no threads.
//!
//! Decoration draws nothing but the seed, the chunk's place and the blocks and light about
//! it (and, in the Nether, hellRNG, which the worker is given and hands back), so nothing
//! of the world's own randoms is used ahead of time: what would draw on them (a dropped
//! item, lava's smoke) is told to the world, which does it on taking the result.
use super::*;
use crate::{block_update::Level, block_update::MadeTicks, terrain::Dirty};
use std::{
    cell::Cell,
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
};

/// The most chunks settled in one go: few enough that they show soon, and that little is
/// lost when the world changed under them.
const BATCH: usize = 4;
/// How far about an arrival, in chunks, the worker is given the world. It completes the
/// decoration of the chunk before it, and light spreads one on from what that writes; but
/// lava nothing has lit yet lights the lava beside it in turn, as far as it goes. A job that
/// got to the edge is given twice as much the next time.
const REACH: i32 = 5;
const FURTHEST: i32 = 20;
/// How many results in a row may be found stale before the game thread does one itself.
const PATIENCE: u32 = 3;
/// How long arrivals wait for the light about them to be worked out before the game thread
/// settles the next one itself.
const LIGHT_WAIT: Duration = Duration::from_millis(50);
/// The worker's stack: twice the game thread's, for a spring's nested flow.
const STACK: usize = 16 << 20;
/// With more boxes of light waiting than this, asking which chunks they are in costs more
/// than it saves.
const FEW_BOXES: usize = 2048;

/// A chunk as the world had it when a job was made.
struct Was {
    chunk: Option<Arc<Chunk>>,
    populated: bool,
}

struct Arrival {
    key: ChunkKey,
    new: bool,
    chunk: Option<Arc<Chunk>>,
    populated: bool,
}

struct Job {
    generator: Arc<Generator>,
    /// What arrives, in order. A chunk that is `None` is still to be generated.
    /// `new` ones are the generator's, not a save's.
    arrivals: Vec<Arrival>,
    around: BTreeMap<ChunkKey, Was>,
    hell: Option<JavaRandom>,
    sky_subtracted: i32,
    fancy: bool,
    powered: bool,
}

/// What a worker leaves for the world to do, in its own order.
enum Told {
    Populated(ChunkKey),
    /// A tile entity's NBT, and whether a block that holds one stood there.
    Tile(ChunkKey, Tag, bool),
    NoTile(IVec3),
    NoModTile(IVec3, (u8, u8)),
    NewTile(IVec3, u8),
    Item(DVec3, ItemStack, Option<DVec3>, i32),
    Sound(&'static str, f32, f32, DVec3),
    Effect(i32, IVec3, i32),
    Smoke(IVec3),
}

/// What the worker looked at.
#[derive(Default)]
struct Looked {
    /// Only whether the chunk is there, or what is in it too.
    chunks: BTreeMap<ChunkKey, (Option<Arc<Chunk>>, bool)>,
    sky: bool,
    fancy: bool,
}

struct Settled {
    looked: Looked,
    /// The arrivals as they came, for the ones generated here.
    raw: Vec<Arc<Chunk>>,
    written: Vec<(ChunkKey, Arc<Chunk>)>,
    /// For each arrival, what it had the worker tell.
    told: Vec<Vec<Told>>,
    ticks: MadeTicks,
    edited: Dirty,
    hell: Option<JavaRandom>,
}

/// The chunks about some arrivals, for block code to run on away from the world.
struct Bench {
    generator: Arc<Generator>,
    /// Every chunk within reach: as it was and as it now is.
    around: BTreeMap<ChunkKey, Place>,
    empty: Arc<Chunk>,
    scratch: Chunk,
    lights: light_queue::Queue,
    ticks: Ticks,
    told: Vec<Told>,
    edited: Dirty,
    hell: Option<JavaRandom>,
    sky_subtracted: i32,
    fancy: bool,
    powered: bool,
    looked_sky: Cell<bool>,
    looked_fancy: Cell<bool>,
    /// Something was asked that only the world can answer: the result is worth nothing.
    lost: Cell<bool>,
}

struct Place {
    was: Option<Arc<Chunk>>,
    now: Option<Arc<Chunk>>,
    populated: bool,
    asked: Cell<bool>,
    read: Cell<bool>,
    written: bool,
}

impl Bench {
    fn new(job: &mut Job) -> Self {
        let around = std::mem::take(&mut job.around).into_iter();
        Self {
            generator: job.generator.clone(),
            around: around
                .map(|(key, was)| {
                    let place = Place {
                        now: was.chunk.clone(),
                        was: was.chunk,
                        populated: was.populated,
                        asked: Cell::new(false),
                        read: Cell::new(false),
                        written: false,
                    };
                    (key, place)
                })
                .collect(),
            empty: Chunk::new(),
            scratch: Arc::unwrap_or_clone(Chunk::new()),
            lights: light_queue::Queue::default(),
            ticks: Ticks::default(),
            told: Vec::new(),
            edited: Dirty::default(),
            hell: job.hell.take(),
            sky_subtracted: job.sky_subtracted,
            fancy: job.fancy,
            powered: job.powered,
            looked_sky: Cell::new(false),
            looked_fancy: Cell::new(false),
            lost: Cell::new(false),
        }
    }
    fn lose<T>(&self, answer: T) -> T {
        self.lost.set(true);
        answer
    }
}

impl Level for Bench {
    fn loaded(&self, key: ChunkKey) -> bool {
        let Some(place) = self.around.get(&key) else {
            return self.lose(false);
        };
        place.asked.set(true);
        place.now.is_some()
    }
    fn hell(&self) -> bool {
        self.generator.hell.is_some()
    }
    fn hell_random(&mut self) -> Option<&mut JavaRandom> {
        self.hell.as_mut()
    }
    fn chunk(&mut self, key: ChunkKey) -> &Chunk {
        let Some(place) = self.around.get(&key) else {
            self.lost.set(true);
            return &self.empty;
        };
        place.read.set(true);
        place.now.as_ref().unwrap_or(&self.empty)
    }
    fn chunk_mut(&mut self, key: ChunkKey) -> &mut Chunk {
        if !self.loaded(key) {
            self.scratch = Arc::unwrap_or_clone(Chunk::new());
            return &mut self.scratch;
        }
        let place = self.around.get_mut(&key).expect("a loaded chunk is here");
        place.read.set(true);
        place.written = true;
        Arc::make_mut(place.now.as_mut().expect("the chunk is loaded"))
    }
    fn chunk_mut_at(&mut self, p: IVec3) -> &mut Chunk {
        let key = chunk_of(p);
        if self.loaded(key) {
            crate::terrain::dirty_block(&mut self.edited, p);
        }
        self.chunk_mut(key)
    }
    fn populated(&self, key: ChunkKey) -> bool {
        match self.around.get(&key) {
            Some(place) => place.populated,
            None => self.lose(true),
        }
    }
    fn set_populated(&mut self, key: ChunkKey) {
        if let Some(place) = self.around.get_mut(&key) {
            place.populated = true;
        }
        self.told.push(Told::Populated(key));
    }
    fn add_tile_entity(&mut self, key: ChunkKey, tag: Tag) {
        let p = IVec3::new(tag.int("x"), tag.int("y"), tag.int("z"));
        let stands = (0..128).contains(&p.y) && container(self.chunk(chunk_of(p)).block_id(p));
        self.told.push(Told::Tile(key, tag, stands));
    }
    fn remove_tile_entity(&mut self, p: IVec3) {
        self.told.push(Told::NoTile(p));
    }
    fn remove_mod_tile(&mut self, p: IVec3, old: (u8, u8)) {
        self.told.push(Told::NoModTile(p, old));
    }
    fn mod_power(&self, _p: IVec3) -> bool {
        self.powered && self.lose(false)
    }
    fn light_queue(&mut self) -> &mut light_queue::Queue {
        &mut self.lights
    }
    fn ticks(&mut self) -> &mut Ticks {
        &mut self.ticks
    }
    /// What is scheduled is kept as its delay.
    fn time(&self) -> i64 {
        0
    }
    fn weather(&self) -> Weather {
        self.lose(Weather::default())
    }
    fn sky_subtracted(&self) -> i32 {
        self.looked_sky.set(true);
        self.sky_subtracted
    }
    fn biome(&self, x: i32, z: i32) -> Biome {
        Biome::of(&self.generator.climate, x, z)
    }
    fn fancy_leaves(&self) -> bool {
        self.looked_fancy.set(true);
        self.fancy
    }
    fn spawn_item(&mut self, at: DVec3, stack: ItemStack, motion: Option<DVec3>, delay: i32) {
        self.told.push(Told::Item(at, stack, motion, delay));
    }
    fn new_tile_entity(&mut self, p: IVec3, id: u8) {
        self.told.push(Told::NewTile(p, id));
    }
    fn play_sound(&mut self, name: &'static str, volume: f32, pitch: f32, at: DVec3) {
        self.told.push(Told::Sound(name, volume, pitch, at));
    }
    fn world_effect(&mut self, id: i32, p: IVec3, data: i32) {
        self.told.push(Told::Effect(id, p, data));
    }
    fn lava_smoke(&mut self, p: IVec3) {
        self.told.push(Told::Smoke(p));
    }
    // Decoration has no use for the rest. Were it to, the world would have to do it.
    fn take_record(&mut self, _p: IVec3) -> i32 {
        self.lose(0)
    }
    fn prime_tnt(&mut self, _p: IVec3) {
        self.lose(());
    }
    fn spawn_falling(&mut self, _p: IVec3, _id: u8) -> bool {
        self.lose(false)
    }
    fn entity_in(&self, _bb: BoundingBox, _everything: bool) -> bool {
        self.lose(false)
    }
    fn note_powered(&mut self, _p: IVec3, _powered: bool) {
        self.lose(());
    }
    fn mod_ticked(&mut self, _p: IVec3, _id: u8, _meta: u8) {
        self.lose(());
    }
    fn take_dispensed(&mut self, _p: IVec3) -> Option<ItemStack> {
        self.lose(None)
    }
    fn fire(&mut self, _at: DVec3, _heading: DVec3, _item: u16) {
        self.lose(());
    }
    fn piston(&mut self, _p: IVec3) -> Option<Piston> {
        self.lose(None)
    }
    fn set_piston(&mut self, _p: IVec3, _piston: Piston) {
        self.lose(());
    }
    fn piston_told(&mut self, _p: IVec3, _action: u8, _facing: u8) {
        self.lose(());
    }
    fn minecart_in(&self, _bb: BoundingBox) -> bool {
        self.lose(false)
    }
}

/// Settles a job's arrivals one after another, as `LocalWorld::install_chunk` does each and
/// the light queue after it. `None` where only the world can.
fn settle(mut job: Job) -> Option<Settled> {
    let arrivals = std::mem::take(&mut job.arrivals);
    let mut bench = Bench::new(&mut job);
    let generator = job.generator;
    let (mut raw, mut told) = (Vec::new(), Vec::new());
    for arrival in arrivals {
        let Arrival {
            key,
            new,
            chunk,
            populated,
        } = arrival;
        let chunk = chunk.unwrap_or_else(|| generator.chunk(key.0, key.1));
        raw.push(chunk.clone());
        if new && let Some(hell) = &generator.hell {
            bench.hell = Some(hell.random_after(key.0, key.1));
        }
        let place = bench.around.get_mut(&key)?;
        place.asked.set(true);
        place.now = Some(chunk);
        place.populated = populated;
        light_queue::added(&mut bench, key);
        decoration::decorate_around(&mut bench, &generator, key);
        light_queue::drain(&mut bench);
        told.push(std::mem::take(&mut bench.told));
        if bench.lost.get() {
            return None;
        }
    }
    let mut looked = Looked {
        chunks: BTreeMap::new(),
        sky: bench.looked_sky.get(),
        fancy: bench.looked_fancy.get(),
    };
    let mut written = Vec::new();
    for (key, place) in bench.around {
        if place.asked.get() || place.read.get() {
            looked.chunks.insert(key, (place.was, place.read.get()));
        }
        if place.written {
            written.extend(place.now.map(|now| (key, now)));
        }
    }
    Some(Settled {
        looked,
        raw,
        written,
        told,
        ticks: bench.ticks.made()?,
        edited: bench.edited,
        hell: bench.hell,
    })
}

/// A job the worker has, and what the world must still be for its result to hold.
struct Out {
    generator: Arc<Generator>,
    /// The arrivals, with what their saves held; `None` for the ones that are new.
    arrivals: Vec<(ChunkKey, Option<LoadedChunk>, Option<Arc<Chunk>>)>,
    hell: Option<JavaRandom>,
    sky_subtracted: i32,
    fancy: bool,
    content: u64,
}

pub(super) struct Settling {
    /// `None` where there is no worker.
    jobs: Option<Sender<Job>>,
    done: Receiver<Option<Settled>>,
    out: Option<Out>,
    missed: u32,
    /// Since when arrivals have waited for light.
    waiting: Option<Instant>,
    reach: i32,
    /// Chunks taken from the worker, results the world had changed under, and jobs that
    /// needed more than they were given.
    pub(super) taken: u64,
    pub(super) stale: u64,
    pub(super) lost: u64,
}

impl Settling {
    pub(super) fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (outbox, done) = channel();
        let worker = std::thread::Builder::new()
            .name("chunk-settling".into())
            .stack_size(STACK)
            .spawn(move || {
                for job in inbox {
                    if outbox.send(settle(job)).is_err() {
                        break;
                    }
                }
            });
        Self {
            jobs: worker.is_ok().then_some(jobs),
            done,
            out: None,
            missed: 0,
            waiting: None,
            reach: REACH,
            taken: 0,
            stale: 0,
            lost: 0,
        }
    }

    /// Whether the worker has `key`, so that nobody else need fetch it.
    pub(super) fn has(&self, key: ChunkKey) -> bool {
        (self.out.iter()).any(|out| out.arrivals.iter().any(|(k, ..)| *k == key))
    }
}

impl LocalWorld {
    /// Takes in what the worker has settled, if the world is still as it was for it.
    pub(super) fn take_settled(&mut self) {
        if self.settling.out.is_none() {
            return;
        }
        let settled = match self.settling.done.try_recv() {
            Ok(settled) => settled,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                eprintln!("The chunk settling worker stopped; chunks settle on the game thread");
                self.settling.jobs = None;
                None
            }
        };
        let out = self.settling.out.take().expect("a job is out");
        match settled {
            Some(settled) if self.still_holds(&out, &settled.looked) => {
                self.settling.missed = 0;
                self.settling.reach = REACH;
                self.settling.taken += out.arrivals.len() as u64;
                self.take_arrivals(out, settled);
                return;
            }
            Some(_) => self.settling.stale += 1,
            None => {
                self.settling.lost += 1;
                self.settling.reach = (self.settling.reach * 2).min(FURTHEST);
            }
        }
        self.settling.missed += 1;
        // Back to where they were taken from, unless the world went to another dimension.
        if Arc::ptr_eq(&out.generator, &self.generator) {
            for (key, saved, chunk) in out.arrivals {
                if saved.is_none()
                    && let Some(chunk) = chunk
                {
                    self.generating.put_back(&out.generator, key, chunk);
                }
                self.prefetch
                    .insert(key, saving::Prefetched::Ready(Ok(saved)));
            }
        }
    }

    fn still_holds(&self, out: &Out, looked: &Looked) -> bool {
        Arc::ptr_eq(&out.generator, &self.generator)
            && out.content == crate::content::epoch()
            && (!looked.sky || out.sky_subtracted == self.sky_subtracted)
            && (!looked.fancy || out.fancy == self.fancy)
            && out.hell == self.generator.hell.as_ref().map(|hell| hell.random())
            && out.arrivals.iter().all(|&(key, ..)| self.in_window(key))
            && looked.chunks.iter().all(|(key, (was, read))| {
                match (self.terrain.chunks.get(key), was) {
                    (None, None) => true,
                    // The job keeps `was` alive, so no other chunk can have its place in
                    // memory, and a write to a shared chunk moves it to a new one.
                    (Some(now), Some(was)) => !read || Arc::ptr_eq(now, was),
                    _ => false,
                }
            })
    }

    fn take_arrivals(&mut self, out: Out, settled: Settled) {
        let arrivals = out.arrivals.into_iter().zip(settled.raw);
        for (((key, saved, _), chunk), told) in arrivals.zip(settled.told) {
            match saved {
                Some(saved) => self.join_loaded(key, saved),
                None => {
                    self.terrain.chunks.insert(key, chunk);
                    self.modified.insert(key);
                }
            }
            self.changed.insert(key);
            for told in told {
                self.do_told(told);
            }
        }
        for (key, chunk) in settled.written {
            self.terrain.chunks.insert(key, chunk);
            self.modified.insert(key);
        }
        if let (Some(hell), Some(random)) = (&self.generator.hell, settled.hell) {
            hell.set_random(random);
        }
        self.ticks.adopt(settled.ticks, self.time);
        self.edited.merge(settled.edited);
    }

    fn do_told(&mut self, told: Told) {
        match told {
            Told::Populated(key) => self.set_populated(key),
            Told::Tile(key, tag, stands) => match Tile::from_nbt(&tag) {
                Some((p, tile)) if stands => self.insert_tile(p, tile),
                Some(_) => {}
                None => self.add_tile_entity(key, tag),
            },
            Told::NoTile(p) => self.remove_tile_entity(p),
            Told::NoModTile(p, old) => self.remove_mod_tile(p, old),
            Told::NewTile(p, id) => self.new_tile_entity(p, id),
            Told::Item(at, stack, motion, delay) => self.spawn_item(at, stack, motion, delay),
            Told::Sound(name, volume, pitch, at) => {
                Level::play_sound(self, name, volume, pitch, at);
            }
            Told::Effect(id, p, data) => self.world_effect(id, p, data),
            Told::Smoke(p) => self.lava_smoke(p),
        }
    }

    /// Gives the worker the next of `wanted` that are ready, in their order. False when the
    /// game thread is to settle the next one itself.
    pub(super) fn settle_next(&mut self, wanted: &[ChunkKey]) -> bool {
        if self.settling.jobs.is_none() {
            return false;
        }
        if self.settling.out.is_some() {
            return true;
        }
        if self.settling.missed >= PATIENCE {
            self.settling.missed = 0;
            return false;
        }
        // After a miss, one at a time: the less is read, the less can change.
        let most = if self.settling.missed == 0 { BATCH } else { 1 };
        let mut keys = Vec::new();
        for &key in wanted {
            if keys.len() == most || !self.ready(key) {
                break;
            }
            keys.push(key);
        }
        if keys.is_empty() {
            return true;
        }
        let reach = self.settling.reach;
        let mut around = BTreeMap::new();
        for &(x, z) in &keys {
            for key in
                (x - reach..=x + reach).flat_map(|x| (z - reach..=z + reach).map(move |z| (x, z)))
            {
                around.entry(key).or_insert_with(|| Was {
                    chunk: self.terrain.chunks.get(&key).cloned(),
                    populated: self.populated(key),
                });
            }
        }
        // Light still to be worked out here would change what the worker reads. It is not
        // long in coming. Should there be a backlog, a chunk settled here would only add to it,
        // so that too is waited for, and one is settled here now and then if it takes long.
        let boxes = self.lights.len();
        if boxes > FEW_BOXES
            || boxes > 0
                && self
                    .lights
                    .chunks()
                    .iter()
                    .any(|key| around.contains_key(key))
        {
            let since = *self.settling.waiting.get_or_insert_with(Instant::now);
            if since.elapsed() < LIGHT_WAIT {
                return true;
            }
            self.settling.waiting = None;
            return false;
        }
        self.settling.waiting = None;
        let mut arrivals = Vec::new();
        let mut job = Vec::new();
        for key in keys {
            let Some(saving::Prefetched::Ready(saved)) = self.prefetch.remove(&key) else {
                unreachable!("the chunk was ready");
            };
            let saved = saved.unwrap_or_else(|error| {
                // As in `install_chunk`.
                eprintln!("Chunk {key:?} could not be read, generating it: {error:#}");
                None
            });
            let (chunk, populated) = match &saved {
                Some(saved) => (
                    Some(saved.chunk.clone()),
                    saved.extra.byte("TerrainPopulated") != 0,
                ),
                None => (self.generating.take(&self.generator, key), false),
            };
            arrivals.push(Arrival {
                key,
                new: saved.is_none(),
                chunk: chunk.clone(),
                populated,
            });
            job.push((key, saved, chunk));
        }
        let hell = self.generator.hell.as_ref().map(|hell| hell.random());
        let out = Out {
            generator: self.generator.clone(),
            arrivals: job,
            hell: hell.clone(),
            sky_subtracted: self.sky_subtracted,
            fancy: self.fancy,
            content: crate::content::epoch(),
        };
        let job = Job {
            generator: self.generator.clone(),
            arrivals,
            around,
            hell,
            sky_subtracted: self.sky_subtracted,
            fancy: self.fancy,
            powered: !self.mod_power.is_empty(),
        };
        self.settling.out = Some(out);
        if let Some(jobs) = &self.settling.jobs
            && jobs.send(job).is_err()
        {
            // `take_settled` finds the worker gone and puts the arrivals back.
            self.settling.jobs = None;
        }
        true
    }
}

#[cfg(test)]
pub(super) mod tests;
