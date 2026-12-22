//! The Hydra server of a hosted world: what the HydraProtocol plugin does for a Beta server
//! (`relay/*.java` there), done by the host's game. It passes on each player's voice, emotes,
//! pet and status to the others, and tells everybody who is here.
//!
//! The host's own player is a member like any other, at the other end of a pipe in memory.
//! Every member has a thread that reads what their game says, one that writes what it is
//! told, and for a guest one for the datagrams voices come by. The game's thread only says
//! where the players are ([`Hub::update`]); it never waits here.

use std::{
    collections::{BTreeMap, VecDeque},
    io::{BufReader, Write},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use glam::DVec3;
use oxide_p2p::{Peer, Stream};

use crate::{
    hydra::{
        channel::{self, Frame, server as says},
        voice,
    },
    hydra_flags::*,
    pet::sync::Told,
};

/// How far a voice carries, in blocks, and the most bits a second it may take.
const VOICE_RANGE: u16 = 48;
const VOICE_BITRATE: i32 = 32_000;
/// Pets are told of to those this near, and only as far from their owners as pets go.
const PET_RANGE: f64 = 96.;
/// What members may do that a server grants by permission: the features for everybody, and
/// none of a server's staff.
const PERMISSIONS: [&str; 1] = [crate::pet::PERMISSION];
/// What a client may say of itself; the rest of the flags are the server's word.
const PUBLIC_FLAGS: u32 = FLAG_CLASSIC_WALK | FLAG_PET_YOUNG | PET_MASK;
/// The most that waits for a member who reads slowly, before they are let go of.
const WAITING_FRAMES: usize = 1024;
const WAITING_BYTES: usize = 8 * 1024 * 1024;
/// Voices that wait when they go by the stream: past this the oldest are dropped.
const WAITING_VOICES: usize = 32;
const PING_EVERY: Duration = Duration::from_secs(5);
const CHANGES_EVERY: Duration = Duration::from_millis(200);
/// What is written to a member at once, where more waits.
const BATCH: usize = 64 * 1024;
const LIST_EVERY: Duration = Duration::from_millis(500);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// At most so many a second, with room for a burst of a second's worth.
struct Rate {
    most: f64,
    left: f64,
    at: Instant,
}

impl Rate {
    fn new(most: u32) -> Self {
        Self {
            most: most.into(),
            left: most.into(),
            at: Instant::now(),
        }
    }

    fn allow(&mut self) -> bool {
        let now = Instant::now();
        self.left += now.duration_since(self.at).as_secs_f64() * self.most;
        self.left = self.left.min(self.most);
        self.at = now;
        let allowed = self.left >= 1.;
        if allowed {
            self.left -= 1.;
        }
        allowed
    }
}

/// What waits to be written to one member.
#[derive(Default)]
struct Waiting {
    frames: VecDeque<Vec<u8>>,
    bytes: usize,
    voices: VecDeque<Vec<u8>>,
    closed: bool,
}

struct Outbox {
    waiting: Mutex<Waiting>,
    ready: Condvar,
    stream: Stream,
    peer: Option<Peer>,
}

impl Outbox {
    /// Queues a frame. A member who has fallen this far behind is let go of rather than told
    /// half of what happens; their game goes on without the channel.
    fn send(&self, frame: Vec<u8>) {
        let mut waiting = lock(&self.waiting);
        if waiting.closed {
            return;
        }
        if waiting.frames.len() >= WAITING_FRAMES || waiting.bytes + frame.len() > WAITING_BYTES {
            drop(waiting);
            self.close();
            return;
        }
        waiting.bytes += frame.len();
        waiting.frames.push_back(frame);
        drop(waiting);
        self.ready.notify_one();
    }

    /// Sends a voice: as a datagram to a guest, or ahead of the rest on the stream.
    fn send_voice(&self, frame: &[u8]) {
        if let Some(peer) = &self.peer
            && let Some(datagram) = frame.get(4..)
            && datagram.len() <= peer.max_datagram()
        {
            peer.send_datagram(datagram.to_vec());
            return;
        }
        let mut waiting = lock(&self.waiting);
        while waiting.voices.len() >= WAITING_VOICES {
            waiting.voices.pop_front();
        }
        waiting.voices.push_back(frame.to_vec());
        drop(waiting);
        self.ready.notify_one();
    }

    fn close(&self) {
        let mut waiting = lock(&self.waiting);
        waiting.closed = true;
        waiting.frames.clear();
        waiting.voices.clear();
        waiting.bytes = 0;
        drop(waiting);
        self.ready.notify_all();
        self.stream.shutdown();
    }

    /// The writer's thread.
    fn write(&self) {
        let mut stream = self.stream.clone();
        let mut batch = Vec::new();
        loop {
            batch.clear();
            {
                let mut waiting = lock(&self.waiting);
                while !waiting.closed && waiting.frames.is_empty() && waiting.voices.is_empty() {
                    waiting = self.ready.wait(waiting).unwrap_or_else(|e| e.into_inner());
                }
                if waiting.closed {
                    return;
                }
                for voice in waiting.voices.drain(..) {
                    batch.extend(voice);
                }
                while batch.len() < BATCH
                    && let Some(frame) = waiting.frames.pop_front()
                {
                    waiting.bytes -= frame.len();
                    batch.extend(frame);
                }
            }
            if stream.write_all(&batch).is_err() {
                self.close();
                return;
            }
        }
    }
}

struct Emote {
    id: String,
    clip: String,
    started: Instant,
}

/// How a speaker's frames fare, for the VOICE_REPORT their game slows down by.
struct Counted {
    since: Instant,
    first: u16,
    furthest: u16,
    came: u16,
}

struct Member {
    name: String,
    out: Arc<Outbox>,
    at: DVec3,
    flags: u32,
    pet_name: String,
    pet: Option<Told>,
    pet_rate: Rate,
    emote: Option<Emote>,
    emote_rate: Rate,
    listening: bool,
    voice_rate: Rate,
    counted: Option<Counted>,
    ping: Option<u16>,
    /// The PING they have not answered yet, and when it went.
    asked: Option<(i32, Instant)>,
    /// They said something new of themselves that the others have yet to be told.
    changed: bool,
}

impl Member {
    fn status(&self) -> u32 {
        self.flags & PUBLIC_FLAGS | self.marks()
    }

    fn marks(&self) -> u32 {
        FLAG_OXIDE | if self.listening { FLAG_VOICE } else { 0 }
    }
}

#[derive(Default)]
struct Members {
    all: BTreeMap<i32, Member>,
    listed: Vec<ListedPlayer>,
    listed_at: Option<Instant>,
    told_at: Option<Instant>,
    pinged_at: Option<Instant>,
    next_ping: i32,
    voices_off: bool,
}

/// The hub of one hosted world. Dropping it ends every member's channel.
pub struct Hub {
    members: Arc<Mutex<Members>>,
    stop: Arc<AtomicBool>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        Self {
            members: Arc::default(),
            stop: Arc::default(),
        }
    }

    /// Takes in the player who is entity `id`, whose game speaks on `stream`; `peer` is a
    /// guest's connection, for the voices. One of that id before is gone.
    pub fn join(&self, id: i32, name: &str, stream: Stream, peer: Option<Peer>) -> Result<()> {
        self.leave(id);
        stream.set_write_timeout(Some(Duration::from_secs(20)))?;
        let out = Arc::new(Outbox {
            waiting: Mutex::default(),
            ready: Condvar::new(),
            stream: stream.clone(),
            peer: peer.clone(),
        });
        {
            let mut members = lock(&self.members);
            out.send(says::permissions(&PERMISSIONS)?);
            out.send(says::voice_config(
                !members.voices_off,
                !members.voices_off,
                VOICE_RANGE,
                VOICE_BITRATE,
            ));
            for (other, member) in &members.all {
                out.send(says::player_status_named(
                    *other,
                    member.status(),
                    &member.pet_name,
                )?);
                if let Some(told) = member.pet {
                    out.send(says::pet_state_of(*other, told));
                }
                if let Some(emote) = &member.emote {
                    out.send(played(*other, emote)?);
                }
            }
            members.all.insert(
                id,
                Member {
                    name: name.to_owned(),
                    out: out.clone(),
                    at: DVec3::ZERO,
                    flags: 0,
                    pet_name: String::new(),
                    pet: None,
                    pet_rate: Rate::new(20),
                    emote: None,
                    emote_rate: Rate::new(4),
                    listening: false,
                    voice_rate: Rate::new(75),
                    counted: None,
                    ping: None,
                    asked: None,
                    changed: false,
                },
            );
            members.listed_at = None;
            members.publish(id);
        }
        let writer = out.clone();
        thread::Builder::new()
            .name("hub-writer".into())
            .spawn(move || writer.write())
            .context("Could not start a hub thread")?;
        let (members, mine) = (self.members.clone(), out.clone());
        thread::Builder::new()
            .name("hub-reader".into())
            .spawn(move || {
                let mut read = BufReader::new(stream);
                while let Ok(Some(frame)) = channel::read_frame(&mut read, channel::MAX_FRAME) {
                    if let Err(error) = lock(&members).heard(id, &mine, &frame) {
                        eprintln!("A guest's Hydra channel is closed: {error:#}");
                        break;
                    }
                }
                mine.close();
                lock(&members).gone(id, &mine);
            })?;
        if let Some(peer) = peer {
            let (members, stop) = (self.members.clone(), self.stop.clone());
            thread::Builder::new()
                .name("hub-voices".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed)
                        && peer.closed().is_none()
                        && !lock(&out.waiting).closed
                    {
                        let Some(datagram) = peer.recv_datagram(Duration::from_millis(500)) else {
                            continue;
                        };
                        let Some((&kind, payload)) = datagram.split_first() else {
                            continue;
                        };
                        let frame = Frame {
                            kind,
                            payload: payload.to_vec(),
                        };
                        // What must arrive comes by the stream; a bad datagram is only lost.
                        if kind == channel::VOICE {
                            let _ = lock(&members).heard(id, &out, &frame);
                        }
                    }
                })?;
        }
        Ok(())
    }

    /// The player who is entity `id` left the world.
    pub fn leave(&self, id: i32) {
        let mut members = lock(&self.members);
        if let Some(member) = members.all.get(&id) {
            let out = member.out.clone();
            out.close();
            members.gone(id, &out);
        }
    }

    /// A tick of the world: where its players are.
    pub fn update(&self, players: impl Iterator<Item = (i32, DVec3)>) {
        let mut members = lock(&self.members);
        for (id, at) in players {
            if let Some(member) = members.all.get_mut(&id) {
                member.at = at;
            }
        }
        members.tell_changed();
        members.tell_pings();
        members.tell_list();
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for member in lock(&self.members).all.values() {
            member.out.close();
        }
    }
}

fn played(id: i32, emote: &Emote) -> Result<Vec<u8>> {
    let elapsed = i32::try_from(emote.started.elapsed().as_millis()).unwrap_or(i32::MAX);
    says::emote_played(id, elapsed, &emote.id, &emote.clip)
}

impl Members {
    fn others(&self, id: i32) -> impl Iterator<Item = &Member> {
        self.all
            .iter()
            .filter(move |(other, _)| **other != id)
            .map(|(_, member)| member)
    }

    fn tell_others(&self, id: i32, frame: &[u8]) {
        for other in self.others(id) {
            other.out.send(frame.to_vec());
        }
    }

    /// Tells the others how the player who is entity `id` is set up.
    fn publish(&self, id: i32) {
        if let Some(member) = self.all.get(&id)
            && let Ok(frame) = says::player_status_named(id, member.status(), &member.pet_name)
        {
            self.tell_others(id, &frame);
        }
    }

    /// A channel ended. It may be an older one than the member's now.
    fn gone(&mut self, id: i32, out: &Arc<Outbox>) {
        if self
            .all
            .get(&id)
            .is_some_and(|member| Arc::ptr_eq(&member.out, out))
        {
            self.all.remove(&id);
            self.tell_others(id, &says::emote_stopped(id));
            self.tell_others(id, &says::player_status(id, 0));
            self.listed_at = None;
        }
    }

    fn heard(&mut self, id: i32, out: &Arc<Outbox>, frame: &Frame) -> Result<()> {
        let Some(member) = self
            .all
            .get_mut(&id)
            .filter(|member| Arc::ptr_eq(&member.out, out))
        else {
            bail!("the player left");
        };
        match frame.kind {
            channel::CLIENT_STATUS => {
                let (_, _, flags, pet_name) = says::read_client_status(frame)?;
                let pet = flags & PET_MASK != 0;
                if (member.flags ^ flags) & PET_MASK != 0 {
                    member.pet = None;
                }
                let said = (
                    flags & PUBLIC_FLAGS,
                    if pet { pet_name } else { String::new() },
                );
                if said != (member.flags, std::mem::take(&mut member.pet_name)) {
                    member.changed = true;
                }
                (member.flags, member.pet_name) = said;
            }
            channel::PET_STATE => {
                let told = says::read_pet_state(frame)?;
                if !member.pet_rate.allow() || member.flags & PET_MASK == 0 {
                    return Ok(());
                }
                member.pet = Some(told);
                let (at, frame) = (member.at, says::pet_state_of(id, told));
                for other in self.others(id) {
                    if other.at.distance_squared(at) <= PET_RANGE * PET_RANGE {
                        other.out.send(frame.clone());
                    }
                }
            }
            channel::EMOTE_PLAY => {
                let (name, clip) = says::read_emote_play(frame)?;
                ensure!(!name.is_empty() && !clip.is_empty(), "an empty emote");
                if !member.emote_rate.allow() {
                    return Ok(());
                }
                let emote = Emote {
                    id: name,
                    clip,
                    started: Instant::now(),
                };
                let frame = played(id, &emote)?;
                member.emote = Some(emote);
                self.tell_others(id, &frame);
            }
            channel::EMOTE_STOP => {
                if member.emote.take().is_some() {
                    self.tell_others(id, &says::emote_stopped(id));
                }
            }
            channel::PING => {
                let answered = frame
                    .payload
                    .first_chunk::<4>()
                    .map(|b| i32::from_be_bytes(*b));
                if let Some((asked, at)) = member.asked
                    && answered == Some(asked)
                {
                    member.asked = None;
                    let took = at.elapsed().as_millis().min(i16::MAX as u128) as u16;
                    member.ping = Some(match member.ping {
                        Some(ping) => ((u32::from(ping) * 3 + u32::from(took)) / 4) as u16,
                        None => took,
                    });
                }
            }
            channel::VOICE_STATE => {
                let listening = says::read_voice_state(frame)?;
                if member.listening != listening {
                    (member.listening, member.changed) = (listening, true);
                }
            }
            channel::VOICE => {
                let (seq, flags, opus) = voice::server::read_frame(frame)?;
                ensure!(opus.len() <= voice::MAX_OPUS, "a voice packet too large");
                if !member.listening || self.voices_off || !member.voice_rate.allow() {
                    return Ok(());
                }
                if let Some(report) = member.count(seq) {
                    member.out.send(report);
                }
                let (at, frame) = (member.at, voice::server::heard(id, seq, flags, &opus));
                let range = f64::from(VOICE_RANGE);
                for other in self.others(id) {
                    if other.listening && other.at.distance_squared(at) <= range * range {
                        other.out.send_voice(&frame);
                    }
                }
            }
            // A later client's message.
            _ => {}
        }
        Ok(())
    }

    /// Has the others know of those who changed: a few times a second, however often they do.
    fn tell_changed(&mut self) {
        if (self.told_at).is_some_and(|told| told.elapsed() < CHANGES_EVERY) {
            return;
        }
        let changed =
            |(id, member): (&i32, &mut Member)| std::mem::take(&mut member.changed).then_some(*id);
        let changed: Vec<i32> = self.all.iter_mut().filter_map(changed).collect();
        if changed.is_empty() {
            return;
        }
        self.told_at = Some(Instant::now());
        self.listed_at = None;
        for id in changed {
            self.publish(id);
            // Where the pet is went out before anybody knew of the pet, and was lost on them.
            if let Some(member) = self.all.get(&id)
                && let Some(told) = member.pet
            {
                self.tell_others(id, &says::pet_state_of(id, told));
            }
        }
    }

    fn tell_pings(&mut self) {
        let now = Instant::now();
        if self
            .pinged_at
            .is_some_and(|at| now.duration_since(at) < PING_EVERY)
        {
            return;
        }
        self.pinged_at = Some(now);
        self.next_ping = self.next_ping.wrapping_add(1);
        for member in self.all.values_mut() {
            // One not answered yet is still being timed.
            if member
                .asked
                .is_none_or(|(_, at)| now.duration_since(at) > PING_EVERY * 4)
            {
                member.asked = Some((self.next_ping, now));
                member.out.send(channel::ping(self.next_ping));
            }
        }
    }

    fn tell_list(&mut self) {
        let now = Instant::now();
        let fresh = self.listed_at.is_none();
        if self
            .listed_at
            .is_some_and(|at| now.duration_since(at) < LIST_EVERY)
        {
            return;
        }
        self.listed_at = Some(now);
        let list: Vec<ListedPlayer> = self
            .all
            .values()
            .map(|member| ListedPlayer {
                name: member.name.clone(),
                display_name: String::new(),
                flags: member.marks(),
                ping: member.ping,
            })
            .collect();
        if !fresh && list == self.listed {
            return;
        }
        if let Ok(frame) = says::player_list(&list) {
            for member in self.all.values() {
                member.out.send(frame.clone());
            }
        }
        self.listed = list;
    }
}

impl Member {
    /// Counts a frame of this member's voice; every two seconds of speech, what to tell them
    /// if some were lost on the way.
    fn count(&mut self, seq: u16) -> Option<Vec<u8>> {
        let counted = self.counted.get_or_insert(Counted {
            since: Instant::now(),
            first: seq,
            furthest: 0,
            came: 0,
        });
        counted.came = counted.came.saturating_add(1);
        let ahead = seq.wrapping_sub(counted.first);
        // More than half way round is a frame from before the first, come late.
        if ahead < 0x8000 {
            counted.furthest = counted.furthest.max(ahead);
        }
        if counted.since.elapsed() < Duration::from_secs(2) {
            return None;
        }
        let expected = counted.furthest.saturating_add(1);
        let came = counted.came;
        self.counted = None;
        (came < expected).then(|| voice::server::report(expected, came))
    }
}

#[cfg(test)]
mod tests;
