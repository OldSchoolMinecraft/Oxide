//! New chunks settled off the game thread. What a chunk brings with it as it joins the world
//! (its light, the decoration it completes about it, and the light of that) is worked out by
//! workers, on the chunks as they were when it was asked. The world then takes the result
//! whole, by swapping the chunks in, but only if everything the worker read still stands:
//! a result it takes is the one it would have come to itself just then.
//!
//! Arrivals stand in a line, in the order they are to join the world, and join it in that
//! order alone, though many are settled at once. One that is near another before it waits for
//! that one's result and is worked out on it, before the world has it; those far apart have
//! nothing to do with one another. Should that prove wrong, or the world change under them,
//! the check on what was read finds it, and that arrival and those built on it are done
//! again: at once where the world tells of a change (`touch`), so that the line seldom waits
//! for it. Where the world goes on changing (sand falls, a spring runs), those by it are
//! left until it has been quiet for a moment, and only then may others that have nothing to do
//! with them go first. After `PATIENCE` misses the game thread settles the chunk itself, as it does where
//! there are no threads.
//!
//! Decoration draws nothing but the seed, the chunk's place and the blocks and light about
//! it (and, in the Nether, hellRNG, which the worker is given and hands back), so nothing
//! of the world's own randoms is used ahead of time: what would draw on them (a dropped
//! item, lava's smoke) is told to the world, which does it on taking the result.
use super::*;
use crate::{block_update::Level, block_update::MadeTicks, terrain::Dirty};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet, VecDeque},
    sync::{Condvar, Mutex, MutexGuard, TryLockError},
};

/// How many arrivals may stand in line: enough that the workers have something to do until
/// the next frame, and few enough that little is lost if the player turns round.
pub(super) const AHEAD: usize = saving::PREFETCH;
/// Arrivals this near each other, in chunks, are settled one after another. An arrival's
/// decoration and light write as far as two chunks from it, and read as far as two.
const APART: i32 = 4;
/// How far about an arrival, in chunks, the worker is given the world. It completes the
/// decoration of the chunk before it, and light spreads one on from what that writes; but
/// lava nothing has lit yet lights the lava beside it in turn, as far as it goes. A job that
/// got to the edge is given twice as much the next time.
const REACH: i32 = 3;
/// In the Nether that lava is everywhere.
const HELL_REACH: i32 = 5;
const FURTHEST: i32 = 24;
/// How many times in a row the first in line may be found stale before the game thread does
/// it itself.
const PATIENCE: u32 = 6;
/// How long the world is to leave what an arrival was given alone before it is begun again,
/// and how long that is waited for in all.
const QUIET: Duration = Duration::from_millis(20);
const RESTLESS: Duration = Duration::from_millis(250);
/// More boxes of light than this are worked out by the workers, those within `LIGHT_REACH`
/// chunks of a place together, on the chunks within `LIGHT_SIGHT`: light goes less than a chunk.
const LIGHT_ASIDE: usize = 256;
const LIGHT_REACH: i32 = 2;
const LIGHT_SIGHT: i32 = 4;
const LIGHT_JOBS: usize = 6;
/// How long the game thread tries for what the workers share before it leaves it for the next
/// frame.
const SOON: Duration = Duration::from_micros(20);
/// The worker's stack: twice the game thread's, for a spring's nested flow.
const STACK: usize = 16 << 20;

/// The chunks within `reach` of a place, row by row.
#[derive(Clone)]
struct Around<T> {
    from: ChunkKey,
    side: i32,
    cells: Vec<T>,
}

impl<T> Around<T> {
    fn new((x, z): ChunkKey, reach: i32, mut cell: impl FnMut(ChunkKey) -> T) -> Self {
        let from = (x - reach, z - reach);
        let side = 2 * reach + 1;
        Self {
            from,
            side,
            cells: (0..side * side)
                .map(|at| cell((from.0 + at / side, from.1 + at % side)))
                .collect(),
        }
    }
    fn at(&self, key: ChunkKey) -> Option<usize> {
        let (x, z) = (key.0 - self.from.0, key.1 - self.from.1);
        (0..self.side).contains(&x).then_some(()).and(
            (0..self.side)
                .contains(&z)
                .then(|| (x * self.side + z) as usize),
        )
    }
    fn get(&self, key: ChunkKey) -> Option<&T> {
        self.at(key).map(|at| &self.cells[at])
    }
    fn get_mut(&mut self, key: ChunkKey) -> Option<&mut T> {
        self.at(key).map(|at| &mut self.cells[at])
    }
    fn key(&self, at: usize) -> ChunkKey {
        let at = at as i32;
        (self.from.0 + at / self.side, self.from.1 + at % self.side)
    }
}

/// A chunk as the world had it when a job was made. Whether it was decorated is told only of
/// those by the arrival, which are all that can matter to it.
#[derive(Clone)]
struct Was {
    chunk: Option<Arc<Chunk>>,
    populated: Option<bool>,
}

/// What a worker needs to settle an arrival.
#[derive(Clone)]
struct Job {
    generator: Arc<Generator>,
    key: ChunkKey,
    /// The generator's, not a save's.
    new: bool,
    /// `None` if it is still to be generated.
    chunk: Option<Arc<Chunk>>,
    populated: bool,
    around: Around<Was>,
    hell: Option<JavaRandom>,
    sky_subtracted: i32,
    fancy: bool,
    powered: bool,
    content: u64,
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

/// A chunk the worker looked at: as it found it, if it looked into it and not only whether it
/// is there, and whether it was decorated, if it asked.
struct Look {
    key: ChunkKey,
    was: Option<Arc<Chunk>>,
    read: bool,
    populated: Option<bool>,
}

/// What the worker looked at.
struct Looked {
    chunks: Vec<Look>,
    sky: Option<i32>,
    fancy: Option<bool>,
    /// hellRNG as it was given, where the arrival goes on from it.
    hell: Option<JavaRandom>,
    content: u64,
}

impl Looked {
    /// Whether what it was given besides the chunks is still so, or it did not ask.
    fn fits(&self, (sky, fancy, content): (i32, bool, u64)) -> bool {
        self.content == content
            && self.sky.is_none_or(|was| was == sky)
            && self.fancy.is_none_or(|was| was == fancy)
    }
}

struct Settled {
    looked: Looked,
    /// The arrival as it came.
    raw: Arc<Chunk>,
    written: Vec<(ChunkKey, Arc<Chunk>)>,
    decorated: Vec<ChunkKey>,
    told: Vec<Told>,
    ticks: MadeTicks,
    edited: Dirty,
    hell: Option<JavaRandom>,
}

/// The chunks about some arrivals, for block code to run on away from the world.
struct Bench {
    generator: Arc<Generator>,
    /// Every chunk within reach: as it was and as it now is.
    around: Around<Place>,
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
    populated: Option<bool>,
    was_populated: Option<bool>,
    asked: Cell<bool>,
    asked_populated: Cell<bool>,
    read: Cell<bool>,
    written: bool,
}

impl Bench {
    /// Works out the light of `boxes`, which was asked of the world as `around` has it.
    fn light(generator: Arc<Generator>, around: Around<Was>, boxes: light_queue::Queue) -> Self {
        let mut job = Job {
            generator,
            key: (0, 0),
            new: false,
            chunk: None,
            populated: true,
            around,
            hell: None,
            sky_subtracted: 0,
            fancy: false,
            powered: false,
            content: 0,
        };
        let mut bench = Self::new(&mut job);
        bench.lights = boxes;
        light_queue::drain(&mut bench);
        bench
    }
    fn new(job: &mut Job) -> Self {
        let Around { from, side, cells } = &mut job.around;
        let cells = std::mem::take(cells).into_iter();
        Self {
            generator: job.generator.clone(),
            around: Around {
                from: *from,
                side: *side,
                cells: cells
                    .map(|was| Place {
                        now: was.chunk.clone(),
                        was: was.chunk,
                        populated: was.populated,
                        was_populated: was.populated,
                        asked: Cell::new(false),
                        asked_populated: Cell::new(false),
                        read: Cell::new(false),
                        written: false,
                    })
                    .collect(),
            },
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
        let Some(place) = self.around.get(key) else {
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
        let Some(place) = self.around.get(key) else {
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
        let place = self.around.get_mut(key).expect("a loaded chunk is here");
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
        let place = self.around.get(key);
        let Some(populated) = place.and_then(|place| place.populated) else {
            return self.lose(true);
        };
        if let Some(place) = place {
            place.asked_populated.set(true);
        }
        populated
    }
    fn set_populated(&mut self, key: ChunkKey) {
        if let Some(place) = self.around.get_mut(key) {
            place.populated = Some(true);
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
    fn minecart_in(&self, _bb: BoundingBox) -> bool {
        self.lose(false)
    }
}

/// Settles an arrival as `LocalWorld::install_chunk` does, and the light queue after it.
/// `None` where only the world can.
fn settle(mut job: Job) -> Option<Settled> {
    let mut bench = Bench::new(&mut job);
    let Job {
        generator,
        key,
        new,
        chunk,
        populated,
        content,
        ..
    } = job;
    let chunk = chunk.unwrap_or_else(|| generator.chunk(key.0, key.1));
    let raw = chunk.clone();
    let mut given = None;
    if let Some(hell) = &generator.hell {
        if new {
            bench.hell = Some(hell.random_after(key.0, key.1));
        } else {
            given = bench.hell.clone();
        }
    }
    let place = bench.around.get_mut(key)?;
    place.asked.set(true);
    place.now = Some(chunk);
    place.populated = Some(populated);
    light_queue::added(&mut bench, key);
    decoration::decorate_around(&mut bench, &generator, key);
    light_queue::drain(&mut bench);
    if bench.lost.get() {
        return None;
    }
    let mut looked = Looked {
        chunks: Vec::new(),
        sky: bench.looked_sky.get().then_some(bench.sky_subtracted),
        fancy: bench.looked_fancy.get().then_some(bench.fancy),
        hell: given,
        content,
    };
    let (mut written, mut decorated) = (Vec::new(), Vec::new());
    let places = std::mem::take(&mut bench.around.cells);
    for (at, place) in places.into_iter().enumerate() {
        let at = bench.around.key(at);
        if place.populated == Some(true) && place.was_populated != Some(true) && at != key {
            decorated.push(at);
        }
        if place.asked.get() || place.read.get() || place.asked_populated.get() {
            looked.chunks.push(Look {
                key: at,
                was: place.was,
                read: place.read.get(),
                // The arrival's own is its save's to say.
                populated: (place.was_populated)
                    .filter(|_| place.asked_populated.get() && at != key),
            });
        }
        if place.written {
            written.extend(place.now.map(|now| (at, now)));
        }
    }
    Some(Settled {
        looked,
        raw,
        written,
        decorated,
        told: bench.told,
        ticks: bench.ticks.made()?,
        edited: bench.edited,
        hell: bench.hell,
    })
}

enum State {
    Waiting,
    Working,
    Settled(Box<Settled>),
    /// The worker could not do it with what it was given.
    Lost,
}

impl State {
    fn over(&self) -> bool {
        matches!(self, Self::Settled(_) | Self::Lost)
    }
}

/// Light the world has the workers work out.
struct Lamp {
    generator: Arc<Generator>,
    around: Around<Was>,
    boxes: light_queue::Queue,
}

/// What came of it: the chunks it looked into, as they were, and those it wrote.
struct Lit {
    generator: Arc<Generator>,
    /// The boxes again, should the world have changed.
    boxes: light_queue::Queue,
    lost: bool,
    looked: Vec<(ChunkKey, Option<Arc<Chunk>>, bool)>,
    written: Vec<(ChunkKey, Arc<Chunk>)>,
    edited: Dirty,
}

fn light(lamp: Lamp) -> Lit {
    let (generator, boxes) = (lamp.generator.clone(), lamp.boxes.clone());
    let bench = Bench::light(lamp.generator, lamp.around, lamp.boxes);
    let (mut looked, mut written) = (Vec::new(), Vec::new());
    let places = bench.around.cells.into_iter().enumerate();
    let (from, side) = (bench.around.from, bench.around.side);
    for (at, place) in places {
        let at = (from.0 + at as i32 / side, from.1 + at as i32 % side);
        if place.asked.get() || place.read.get() {
            looked.push((at, place.was, place.read.get()));
        }
        if place.written {
            written.extend(place.now.map(|now| (at, now)));
        }
    }
    Lit {
        generator,
        boxes,
        lost: bench.lost.get(),
        looked,
        written,
        edited: bench.edited,
    }
}

/// An arrival in line.
struct Slot {
    /// Its number, which is higher than those of all before it.
    id: u64,
    job: Job,
    reach: i32,
    state: State,
    /// Counts the times it was put back, so that a result from before is told from one after.
    turn: u32,
    /// How many of those before it are to be over before it can be begun.
    waits: usize,
    /// How many arrivals the world had taken when it was given what is about it.
    seen: u64,
    /// Since when the world has gone on changing what it was given, and when it last did.
    restless: Option<(Instant, Instant)>,
}

impl Slot {
    fn can_begin(&self) -> bool {
        self.waits == 0 && self.restless.is_none() && matches!(self.state, State::Waiting)
    }
    /// Whether it was given any of `keys`.
    fn near(&self, keys: &HashSet<ChunkKey>) -> bool {
        keys.iter()
            .any(|&key| apart(key, self.job.key) <= self.reach)
    }
}

/// What an arrival left at a place, for those after it to go on from.
struct Version {
    by: u64,
    /// How many arrivals the world had taken once it had this one. Those given what is about
    /// them later have it from the world.
    taken: Option<u64>,
    chunk: Option<Arc<Chunk>>,
    populated: Option<bool>,
}

/// The line, and what stands on it.
#[derive(Default)]
struct Board {
    /// The arrivals, and the number the next one gets.
    line: VecDeque<Slot>,
    next: u64,
    /// Light to work out, how much of it is out in all, and what came of it.
    lamps: VecDeque<Lamp>,
    lamps_out: usize,
    lit: Vec<Lit>,
    /// Those that can be begun.
    ready: BTreeSet<u64>,
    versions: HashMap<ChunkKey, Vec<Version>>,
    /// Arrivals the world has whose versions are kept for those given their surroundings
    /// before: when each was taken, its number and the places.
    kept: VecDeque<(u64, u64, Vec<ChunkKey>)>,
    taken: u64,
    /// hellRNG as the world has it.
    hell: Option<JavaRandom>,
    /// What is done with, for a worker to let go of: freeing chunks takes time too.
    bin: Vec<Settled>,
    old: Vec<Arc<Chunk>>,
    closed: bool,
    /// How many were ever put back.
    put_back: u64,
}

fn apart(a: ChunkKey, b: ChunkKey) -> i32 {
    (a.0 - b.0).abs().max((a.1 - b.1).abs())
}

/// Whether `job` is to wait for `before`, which is ahead of it in line.
fn follows(job: &Job, before: &Job) -> bool {
    // A saved chunk of the Nether leaves hellRNG as the one before it did.
    apart(job.key, before.key) <= APART || job.generator.hell.is_some() && !job.new
}

impl Board {
    fn index(&self, id: u64) -> Option<usize> {
        self.line.binary_search_by_key(&id, |slot| slot.id).ok()
    }

    fn count_waits(&mut self, at: usize) {
        let job = &self.line[at].job;
        let waits = (self.line.iter().take(at))
            .filter(|slot| !slot.state.over() && follows(job, &slot.job))
            .count();
        let slot = &mut self.line[at];
        let id = slot.id;
        slot.waits = waits;
        if slot.can_begin() {
            self.ready.insert(id);
        } else {
            self.ready.remove(&id);
        }
    }

    fn push(&mut self, mut slot: Slot) {
        slot.id = self.next;
        self.next += 1;
        self.line.push_back(slot);
        self.count_waits(self.line.len() - 1);
    }

    /// The next arrival to settle, with what those before it left about it.
    fn begin(&mut self) -> Option<(u64, u32, Job)> {
        let id = self.ready.pop_first()?;
        let at = self.index(id)?;
        let hell = match at.checked_sub(1).map(|before| &self.line[before].state) {
            Some(State::Settled(before)) => before.hell.clone(),
            _ => self.hell.clone(),
        };
        let slot = &mut self.line[at];
        slot.state = State::Working;
        let mut job = slot.job.clone();
        if job.generator.hell.is_some() {
            job.hell = hell;
        }
        let seen = slot.seen;
        for at in 0..job.around.cells.len() {
            let Some(versions) = self.versions.get(&job.around.key(at)) else {
                continue;
            };
            let cell = &mut job.around.cells[at];
            for version in versions {
                if version.by >= id || version.taken.is_some_and(|taken| taken <= seen) {
                    continue;
                }
                if let Some(chunk) = &version.chunk {
                    cell.chunk = Some(chunk.clone());
                }
                if version.populated.is_some() && cell.populated.is_some() {
                    cell.populated = version.populated;
                }
            }
        }
        Some((id, slot.turn, job))
    }

    /// Notes what came of an arrival. What is no longer wanted is given back.
    fn finish(&mut self, id: u64, turn: u32, settled: Option<Settled>) -> Option<Settled> {
        let Some(at) = self.index(id).filter(|&at| self.line[at].turn == turn) else {
            return settled;
        };
        if let Some(settled) = &settled {
            let arrival = &self.line[at].job;
            let mut note = |key, chunk: Option<Arc<Chunk>>, populated| {
                let versions = self.versions.entry(key).or_default();
                let after = versions.partition_point(|version| version.by < id);
                match versions.get_mut(after).filter(|version| version.by == id) {
                    Some(version) => {
                        version.chunk = chunk.or(version.chunk.take());
                        version.populated = populated;
                    }
                    None => versions.insert(
                        after,
                        Version {
                            by: id,
                            taken: None,
                            chunk,
                            populated,
                        },
                    ),
                }
            };
            for (key, chunk) in &settled.written {
                note(*key, Some(chunk.clone()), None);
            }
            for &key in &settled.decorated {
                note(key, None, Some(true));
            }
            let own = settled.written.iter().find(|(key, _)| *key == arrival.key);
            let own = own.map_or(&settled.raw, |(_, chunk)| chunk).clone();
            let decorated = arrival.populated
                || (settled.told.iter())
                    .any(|told| matches!(told, Told::Populated(key) if *key == arrival.key));
            note(arrival.key, Some(own), Some(decorated));
        }
        self.line[at].state =
            settled.map_or(State::Lost, |settled| State::Settled(Box::new(settled)));
        for after in at + 1..self.line.len() {
            if follows(&self.line[after].job, &self.line[at].job) {
                let slot = &mut self.line[after];
                slot.waits = slot.waits.saturating_sub(1);
                if slot.can_begin() {
                    self.ready.insert(slot.id);
                }
            }
        }
        None
    }

    /// Takes back what an arrival left for those after it.
    fn forget(&mut self, id: u64, keys: impl IntoIterator<Item = ChunkKey>) {
        for key in keys {
            if let Some(versions) = self.versions.get_mut(&key) {
                versions.retain(|version| {
                    if version.by == id {
                        self.old.extend(version.chunk.clone());
                    }
                    version.by != id
                });
                if versions.is_empty() {
                    self.versions.remove(&key);
                }
            }
        }
    }

    /// Has the arrival at `at` done again, and all that went on from what it left, on the
    /// world as `look` finds it. They keep their places in line.
    fn again(&mut self, at: usize, look: impl Fn(ChunkKey, ChunkKey) -> Was) {
        let mut spoilt = HashSet::from([self.line[at].job.key]);
        self.put_back(at, &mut spoilt);
        self.upset(vec![at], spoilt, look);
    }

    fn put_back(&mut self, at: usize, spoilt: &mut HashSet<ChunkKey>) {
        self.put_back += 1;
        let slot = &mut self.line[at];
        let id = slot.id;
        slot.turn += 1;
        let key = slot.job.key;
        if let State::Settled(settled) = std::mem::replace(&mut slot.state, State::Waiting) {
            let left = left(key, &settled);
            self.forget(id, left.iter().copied());
            spoilt.extend(left);
            self.bin.push(*settled);
        }
    }

    /// Has every arrival that looked at one of the `spoilt` chunks done again, and those after
    /// it that went on from it. Some were put back before, in line order.
    fn upset(
        &mut self,
        mut back: Vec<usize>,
        mut spoilt: HashSet<ChunkKey>,
        look: impl Fn(ChunkKey, ChunkKey) -> Was,
    ) {
        for at in 0..self.line.len() {
            let slot = &self.line[at];
            let hit = match &slot.state {
                State::Settled(settled) => {
                    (settled.looked.chunks.iter()).any(|look| spoilt.contains(&look.key))
                }
                // It cannot yet be asked what it looked at.
                State::Working => slot.near(&spoilt),
                State::Waiting | State::Lost => false,
            };
            if hit {
                self.put_back(at, &mut spoilt);
                back.push(at);
            }
        }
        for slot in &mut self.line {
            if matches!(slot.state, State::Waiting) && slot.near(&spoilt) {
                let key = slot.job.key;
                slot.job.around = Around::new(key, slot.reach, |near| look(key, near));
                slot.seen = self.taken;
            }
        }
        // Those put back are waited for again.
        let Some(&first) = back.iter().min() else {
            return;
        };
        for at in first..self.line.len() {
            let job = &self.line[at].job;
            if matches!(self.line[at].state, State::Waiting)
                && (back.iter()).any(|&b| b == at || b < at && follows(job, &self.line[b].job))
            {
                self.count_waits(at);
            }
        }
    }

    /// Notes that the world has changed the `touched` chunks, for those given them to wait
    /// until it has done.
    fn stir(&mut self, touched: &HashSet<ChunkKey>, now: Instant) {
        for slot in &mut self.line {
            if slot.near(touched) {
                let since = slot.restless.map_or(now, |(since, _)| since);
                slot.restless = Some((since, now));
                if matches!(slot.state, State::Waiting) && !slot.can_begin() {
                    self.ready.remove(&slot.id);
                }
            }
        }
    }

    /// Lets those begin about whom the world has been quiet for long enough.
    fn calm(&mut self, now: Instant) {
        for slot in &mut self.line {
            if let Some((since, last)) = slot.restless
                && matches!(slot.state, State::Waiting)
                && (now - last >= QUIET || now - since >= RESTLESS)
            {
                slot.restless = None;
                if slot.can_begin() {
                    self.ready.insert(slot.id);
                }
            }
        }
    }

    /// The next arrival the world can take or has to see to. That is the first in line, and
    /// if it is not over nobody, unless the world itself is what holds it up: then it is the
    /// first that has nothing to do with any that is held up.
    fn next_over(&self) -> Option<usize> {
        let mut held: Vec<usize> = Vec::new();
        for (at, slot) in self.line.iter().enumerate() {
            let follows = (held.iter()).any(|&before| follows(&slot.job, &self.line[before].job));
            if slot.state.over() && !follows {
                return Some(at);
            }
            if !(follows || slot.restless.is_some()) {
                return None;
            }
            held.push(at);
        }
        None
    }

    /// Takes one out of line, its versions still standing.
    fn pop(&mut self, at: usize) -> Option<(u64, Slot)> {
        let slot = self.line.remove(at)?;
        self.ready.remove(&slot.id);
        Some((slot.id, slot))
    }

    /// The world has taken arrival `id`, which left something at `keys`.
    fn took(&mut self, id: u64, keys: Vec<ChunkKey>) {
        self.taken += 1;
        for key in &keys {
            for version in self.versions.get_mut(key).into_iter().flatten() {
                if version.by == id {
                    version.taken = Some(self.taken);
                }
            }
        }
        self.kept.push_back((self.taken, id, keys));
        let seen = self.line.iter().map(|slot| slot.seen).min();
        while let Some((_, id, keys)) = self
            .kept
            .pop_front_if(|(taken, ..)| seen.is_none_or(|seen| *taken <= seen))
        {
            self.forget(id, keys);
        }
    }

    fn clear(&mut self) {
        self.line.clear();
        self.lamps_out -= self.lamps.len() + self.lit.len();
        self.lamps.clear();
        self.lit.clear();
        self.ready.clear();
        self.versions.clear();
        self.kept.clear();
    }
}

/// The places an arrival left something at.
fn left(key: ChunkKey, settled: &Settled) -> Vec<ChunkKey> {
    let mut keys: Vec<_> = settled.written.iter().map(|(key, _)| *key).collect();
    keys.extend(&settled.decorated);
    keys.push(key);
    keys.sort_unstable();
    keys.dedup();
    keys
}

#[derive(Default)]
struct Shared {
    board: Mutex<Board>,
    work: Condvar,
}

impl Shared {
    fn board(&self) -> MutexGuard<'_, Board> {
        self.board
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The board, for the game thread, which never waits long for it: a worker that holds it
    /// may have lost its core to another, and not get it back for some milliseconds. What
    /// was put off comes first.
    fn board_soon(&self, late: &mut Late) -> Option<MutexGuard<'_, Board>> {
        let started = Instant::now();
        let mut board = loop {
            match self.board.try_lock() {
                Ok(board) => break board,
                Err(TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
                Err(TryLockError::WouldBlock) if started.elapsed() < SOON => std::hint::spin_loop(),
                Err(TryLockError::WouldBlock) => return None,
            }
        };
        if !late.is_empty() {
            late.tell(&mut board);
            self.work.notify_all();
        }
        Some(board)
    }
}

/// What the game thread has done that the board is still to be told of, for when it is free.
/// Till then the workers go on with what they know, and what comes of it is checked as ever.
#[derive(Default)]
struct Late {
    /// Arrivals the world has taken, what each left, and what is done with.
    took: Vec<(u64, Vec<ChunkKey>)>,
    old: Vec<Arc<Chunk>>,
    /// New ones to stand in line, given what is about them after all of `took` was taken.
    slots: Vec<Slot>,
    lamps: Vec<Lamp>,
    /// hellRNG as the world has it.
    hell: Option<JavaRandom>,
}

impl Late {
    fn is_empty(&self) -> bool {
        self.took.is_empty()
            && self.old.is_empty()
            && self.slots.is_empty()
            && self.lamps.is_empty()
    }

    fn tell(&mut self, board: &mut Board) {
        for (id, left) in self.took.drain(..) {
            board.took(id, left);
        }
        board.old.append(&mut self.old);
        for mut slot in self.slots.drain(..) {
            slot.seen = board.taken;
            board.push(slot);
        }
        board.lamps_out += self.lamps.len();
        board.lamps.extend(self.lamps.drain(..));
        if let Some(hell) = self.hell.take() {
            board.hell = Some(hell);
        }
    }
}

fn work(shared: &Shared) {
    crate::threads::step_back();
    let mut board = shared.board();
    while !board.closed {
        if !(board.bin.is_empty() && board.old.is_empty()) {
            let done = (
                std::mem::take(&mut board.bin),
                std::mem::take(&mut board.old),
            );
            drop(board);
            drop(done);
            board = shared.board();
            continue;
        }
        if let Some(lamp) = board.lamps.pop_front() {
            drop(board);
            let lit = light(lamp);
            board = shared.board();
            board.lit.push(lit);
            continue;
        }
        let Some((id, turn, job)) = board.begin() else {
            board = shared
                .work
                .wait(board)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            continue;
        };
        drop(board);
        let settled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| settle(job)));
        board = shared.board();
        let unwanted = board.finish(id, turn, settled.unwrap_or(None));
        board.bin.extend(unwanted);
        // This worker takes one of them.
        for _ in 1..board.ready.len() {
            shared.work.notify_one();
        }
    }
}

pub(super) struct Settling {
    shared: Arc<Shared>,
    workers: usize,
    /// Those in line, with what their saves held of the ones that have one.
    saves: HashMap<ChunkKey, Option<LoadedChunk>>,
    missed: u32,
    /// How much light the workers have.
    lamps: usize,
    /// The chunks that light is in.
    lamps_at: HashSet<ChunkKey>,
    /// And how many boxes that was, of which some may be done.
    lamp_boxes: usize,
    late: Late,
    /// Chunks the world has written to since it last looked at the line.
    touched: Vec<ChunkKey>,
    /// The sky's darkening, the leaves' setting and the mods' content as those in line have
    /// them.
    given: (i32, bool, u64),
    /// Chunks taken from the workers, results the world had changed under, and jobs that
    /// needed more than they were given.
    pub(super) taken: u64,
    pub(super) stale: u64,
    pub(super) lost: u64,
}

impl Settling {
    pub(super) fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let workers = (0..crate::threads::crew())
            .filter(|i| {
                let shared = shared.clone();
                std::thread::Builder::new()
                    .name(format!("chunk-settling-{i}"))
                    .stack_size(STACK)
                    .spawn(move || work(&shared))
                    .is_ok()
            })
            .count();
        Self {
            shared,
            workers,
            saves: HashMap::new(),
            missed: 0,
            lamps: 0,
            lamps_at: HashSet::new(),
            lamp_boxes: 0,
            late: Late::default(),
            touched: Vec::new(),
            given: Default::default(),
            taken: 0,
            stale: 0,
            lost: 0,
        }
    }

    /// Whether the workers have `key`, so that nobody else need fetch it.
    pub(super) fn has(&self, key: ChunkKey) -> bool {
        self.saves.contains_key(&key)
    }

    /// Adds the chunks whose light the workers are at.
    pub(super) fn unlit(&self, found: &mut HashSet<ChunkKey>) {
        found.extend(&self.lamps_at);
    }

    /// Has a worker free a chunk that has left the world, which takes time too.
    pub(super) fn let_go(&mut self, chunk: Arc<Chunk>) {
        if self.workers > 0 {
            self.late.old.push(chunk);
        }
    }

    /// Tells the workers what was put off, if they can be told now.
    pub(super) fn tell(&mut self) {
        if !self.late.is_empty() {
            self.shared.board_soon(&mut self.late);
        }
    }

    /// Whether any arrival is in line.
    pub(super) fn busy(&self) -> bool {
        !self.saves.is_empty()
    }

    /// Waits until the first in line is settled, for a test to change the world under it.
    #[cfg(test)]
    fn wait_for_first(&self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !(self.shared.board().line.front()).is_some_and(|slot| slot.state.over()) {
            assert!(Instant::now() < deadline, "the first in line never settled");
            std::thread::yield_now();
        }
    }

    /// Lets everything in line go: the world it was to join is left.
    pub(super) fn clear(&mut self) {
        let mut board = self.shared.board();
        self.late.tell(&mut board);
        board.clear();
        drop(board);
        self.saves.clear();
        self.missed = 0;
        self.touched.clear();
    }

    /// The world writes to `key`: what those in line made of it no longer holds.
    pub(super) fn touch(&mut self, key: ChunkKey) {
        if self.busy() && self.touched.last() != Some(&key) {
            self.touched.push(key);
        }
    }
}

impl Drop for Settling {
    fn drop(&mut self) {
        self.shared.board().closed = true;
        self.shared.work.notify_all();
    }
}

impl LocalWorld {
    /// What a worker settling `key` is given of the chunk at `near`.
    fn seen_from(&self, key: ChunkKey, near: ChunkKey) -> Was {
        Was {
            chunk: self.terrain.chunks.get(&near).cloned(),
            populated: (apart(key, near) <= 1).then(|| self.populated(near)),
        }
    }

    /// Has what the world has changed under those in line done again, wherever they stand.
    /// False if the board could not be had, and it is to be seen to in the next frame.
    fn keep_up(&mut self) -> bool {
        let now = Instant::now();
        let given = (self.sky_subtracted, self.fancy, crate::content::epoch());
        if !self.settling.busy() {
            self.settling.touched.clear();
            return true;
        }
        let shared = self.settling.shared.clone();
        let Some(mut board) = shared.board_soon(&mut self.settling.late) else {
            return false;
        };
        let touched = std::mem::take(&mut self.settling.touched);
        let mut spoilt: HashSet<_> = touched.into_iter().collect();
        board.stir(&spoilt, now);
        let mut back = Vec::new();
        if given != self.settling.given {
            self.settling.given = given;
            for at in 0..board.line.len() {
                let slot = &mut board.line[at];
                (slot.job.sky_subtracted, slot.job.fancy, slot.job.content) = given;
                let hit = match &slot.state {
                    State::Settled(settled) => !settled.looked.fits(given),
                    State::Working => true,
                    State::Waiting | State::Lost => false,
                };
                if hit {
                    board.put_back(at, &mut spoilt);
                    back.push(at);
                }
            }
        }
        if !(back.is_empty() && spoilt.is_empty()) {
            board.upset(back, spoilt, |key, near| self.seen_from(key, near));
        }
        board.calm(now);
        self.settling.stale = board.put_back;
        let work = !board.ready.is_empty();
        drop(board);
        if work {
            shared.work.notify_all();
        }
        true
    }

    /// Has the workers work out the light, where there is a lot of it, and takes in what they
    /// have.
    pub(crate) fn light_aside(&mut self) {
        let shared = self.settling.shared.clone();
        if self.settling.workers == 0 {
            return;
        }
        if self.settling.lamps > 0 {
            let Some(mut board) = shared.board_soon(&mut self.settling.late) else {
                return;
            };
            let lit = std::mem::take(&mut board.lit);
            board.lamps_out -= lit.len();
            self.settling.lamps = board.lamps_out;
            drop(board);
            for lit in lit {
                self.take_light(lit);
            }
        }
        if self.settling.lamps == 0 {
            self.settling.lamp_boxes = 0;
            self.settling.lamps_at.clear();
        }
        if self.settling.lamps > 0 || self.lights.len() < LIGHT_ASIDE {
            return;
        }
        // What is out does not reach what else is.
        let parts = self
            .lights
            .split(LIGHT_JOBS, LIGHT_REACH, 2 * LIGHT_SIGHT + 1);
        let places = parts.iter().flat_map(|(_, boxes)| boxes.chunks());
        self.settling.lamps_at = places.collect();
        let lamps: Vec<_> = (parts.into_iter())
            .map(|(at, boxes)| Lamp {
                generator: self.generator.clone(),
                around: Around::new(at, LIGHT_SIGHT, |near| Was {
                    chunk: self.terrain.chunks.get(&near).cloned(),
                    populated: None,
                }),
                boxes,
            })
            .collect();
        self.settling.lamps = lamps.len();
        self.settling.lamp_boxes = lamps.iter().map(|lamp| lamp.boxes.len()).sum();
        self.settling.late.lamps.extend(lamps);
        shared.board_soon(&mut self.settling.late);
    }

    fn take_light(&mut self, lit: Lit) {
        if !Arc::ptr_eq(&lit.generator, &self.generator) {
            return;
        }
        let holds = |(key, was, read): &(ChunkKey, Option<Arc<Chunk>>, bool)| match (
            self.terrain.chunks.get(key),
            was,
        ) {
            (None, None) => true,
            (Some(now), Some(was)) => !read || Arc::ptr_eq(now, was),
            _ => false,
        };
        if lit.lost || !lit.looked.iter().all(holds) {
            self.lights.put_back(lit.boxes);
            return;
        }
        for (key, chunk) in lit.written {
            self.terrain.chunks.insert(key, chunk);
            self.modified.insert(key);
            self.settling.touch(key);
        }
        self.edited.merge(lit.edited);
    }

    /// Takes in what the workers have settled, first in line first, until `budget` is spent
    /// since `started`: one at least, if it is there.
    pub(super) fn take_settled(&mut self, started: Instant, budget: Duration) {
        if !self.keep_up() {
            return;
        }
        let shared = self.settling.shared.clone();
        while self.settling.busy() {
            let Some(mut board) = shared.board_soon(&mut self.settling.late) else {
                return;
            };
            let Some(at) = board.next_over() else {
                return;
            };
            let first = &board.line[at];
            let key = first.job.key;
            let gone = !Arc::ptr_eq(&first.job.generator, &self.generator);
            if gone {
                drop(board);
                self.settling.clear();
                return;
            }
            // It came some other way, or the player has left it behind.
            let unwanted = self.terrain.chunks.contains_key(&key) || !self.in_window(key);
            let lost = matches!(first.state, State::Lost);
            let good = !unwanted
                && matches!(&first.state, State::Settled(settled) if self.still_holds(key, &settled.looked));
            if !good && !unwanted && self.settling.missed + 1 < PATIENCE {
                self.settling.missed += 1;
                if lost {
                    self.settling.lost += 1;
                    let slot = &mut board.line[at];
                    slot.reach = (slot.reach * 2).min(FURTHEST);
                }
                board.hell = self.generator.hell.as_ref().map(|hell| hell.random());
                for slot in &mut board.line {
                    slot.job.powered = !self.mod_power.is_empty();
                }
                board.again(at, |key, near| self.seen_from(key, near));
                self.settling.stale = board.put_back;
                drop(board);
                shared.work.notify_all();
                return;
            }
            let (id, slot) = board.pop(at).expect("it is in line");
            let settled = match slot.state {
                State::Settled(settled) => Some(settled),
                _ => None,
            };
            if !good {
                // Those that went on from it are done again without it.
                if let Some(settled) = settled {
                    let left = left(key, &settled);
                    board.forget(id, left.iter().copied());
                    board.upset(Vec::new(), left.into_iter().collect(), |key, near| {
                        self.seen_from(key, near)
                    });
                    board.bin.push(*settled);
                }
                drop(board);
                self.settling.missed = 0;
                let saved = self.settling.saves.remove(&key).expect("it is in line");
                if saved.is_none()
                    && let Some(chunk) = slot.job.chunk
                {
                    self.generating.put_back(&slot.job.generator, key, chunk);
                }
                if !unwanted {
                    self.install_chunk(key, Ok(saved));
                }
                shared.work.notify_all();
            } else if let Some(settled) = settled {
                drop(board);
                self.settling.missed = 0;
                self.settling.taken += 1;
                let saved = self.settling.saves.remove(&key).expect("it is in line");
                let left = left(key, &settled);
                let mut old = slot.job.chunk.map_or_else(Vec::new, |chunk| vec![chunk]);
                let rest = self.take_arrival(key, saved, *settled, &mut old);
                let late = &mut self.settling.late;
                late.took.push((id, left));
                late.hell = self.generator.hell.as_ref().map(|hell| hell.random());
                late.old.extend(old);
                late.old.extend(
                    slot.job
                        .around
                        .cells
                        .into_iter()
                        .filter_map(|was| was.chunk),
                );
                late.old
                    .extend(rest.chunks.into_iter().filter_map(|look| look.was));
            }
            if started.elapsed() >= budget {
                return;
            }
        }
    }

    fn still_holds(&self, key: ChunkKey, looked: &Looked) -> bool {
        looked.fits((self.sky_subtracted, self.fancy, crate::content::epoch()))
            && (looked.hell.as_ref()).is_none_or(|was| {
                self.generator
                    .hell
                    .as_ref()
                    .map(|hell| hell.random())
                    .as_ref()
                    == Some(was)
            })
            && looked.chunks.iter().all(|look| {
                if look.key == key {
                    return !self.terrain.chunks.contains_key(&key);
                }
                (look.populated).is_none_or(|populated| populated == self.populated(look.key))
                    && match (self.terrain.chunks.get(&look.key), &look.was) {
                        (None, None) => true,
                        // The result keeps `was` alive, so no other chunk can have its place in
                        // memory, and a write to a shared chunk moves it to a new one.
                        (Some(now), Some(was)) => !look.read || Arc::ptr_eq(now, was),
                        _ => false,
                    }
            })
    }

    fn take_arrival(
        &mut self,
        key: ChunkKey,
        saved: Option<LoadedChunk>,
        settled: Settled,
        old: &mut Vec<Arc<Chunk>>,
    ) -> Looked {
        match saved {
            Some(saved) => self.join_loaded(key, saved),
            None => {
                self.terrain.chunks.insert(key, settled.raw);
                self.modified.insert(key);
            }
        }
        self.changed.insert(key);
        for told in settled.told {
            self.do_told(told);
        }
        for (key, chunk) in settled.written {
            old.extend(self.terrain.chunks.insert(key, chunk));
            self.modified.insert(key);
        }
        if let (Some(hell), Some(random)) = (&self.generator.hell, settled.hell) {
            hell.set_random(random);
        }
        self.ticks.adopt(settled.ticks, self.time);
        self.edited.merge(settled.edited);
        settled.looked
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

    /// Puts the next of `wanted` that are ready in line, in their order, and gives how many.
    /// `None` where there are no workers and the game thread is to settle them itself.
    pub(super) fn settle_next(&mut self, wanted: &[ChunkKey]) -> Option<usize> {
        if self.settling.workers == 0 {
            return None;
        }
        // The light of a great many changes is worked out before there are more.
        if self.lights.len() + self.settling.lamp_boxes > LIGHT_STALL {
            return Some(0);
        }
        let shared = self.settling.shared.clone();
        let mut slots = Vec::new();
        let reach = if self.generator.hell.is_some() {
            HELL_REACH
        } else {
            REACH
        };
        for &key in wanted {
            if self.settling.saves.len() >= AHEAD || !self.ready(key) {
                break;
            }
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
            slots.push(Slot {
                job: Job {
                    generator: self.generator.clone(),
                    key,
                    new: saved.is_none(),
                    chunk,
                    populated,
                    around: Around::new(key, reach, |near| self.seen_from(key, near)),
                    hell: None,
                    sky_subtracted: self.sky_subtracted,
                    fancy: self.fancy,
                    powered: !self.mod_power.is_empty(),
                    content: crate::content::epoch(),
                },
                id: 0,
                reach,
                state: State::Waiting,
                turn: 0,
                waits: 0,
                seen: 0,
                restless: None,
            });
            self.settling.saves.insert(key, saved);
        }
        let count = slots.len();
        if count > 0 {
            if self.settling.saves.len() == count {
                // None were in line.
                self.settling.given = (self.sky_subtracted, self.fancy, crate::content::epoch());
            }
            let late = &mut self.settling.late;
            late.hell = self.generator.hell.as_ref().map(|hell| hell.random());
            late.slots.extend(slots);
            shared.board_soon(late);
        }
        Some(count)
    }
}

#[cfg(test)]
pub(super) mod tests;
