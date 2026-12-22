//! The host's side of playing together: a Beta 1.7.3 server over the host's own world, run by
//! the game's thread between the world's ticks. The host's game is the authority on all of
//! it. A guest's packets say what they mean to do; whether they may, and what comes of it, is
//! worked out here by the same code the host's own clicks go through (`LocalWorld::as_player`).

mod guest;
mod land;
mod link;
mod tracker;
mod windows;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    time::{Duration, Instant},
};

use anyhow::Result;
use glam::{DVec3, IVec3};
use oxide_p2p::{PathKind, PublicKey, Stream};

use super::{
    door::{Arrival, Door},
    hub::Hub,
};
use crate::{
    block,
    geometry::BoundingBox,
    hydra::HydraChannel,
    inventory::{Inventory, ItemStack},
    local_world::{HOST, LocalWorld, PlayerEvent},
    protocol::{
        Pose,
        server::{self as says, ClientPacket},
    },
    targeting::BlockHit,
};
use land::{Land, Parcel};
use link::Link;
use tracker::{Tracker, Viewer};
use windows::Shown;

/// How far a guest's hand reaches, from the eyes to a block's or an entity's middle: Beta's
/// server's own 6 blocks for digging and hitting, and 8 for using.
const DIG_REACH: f64 = 6.;
const USE_REACH: f64 = 8.;
/// The furthest one step may take a guest, and how far they may get in a second, with some
/// saved up for the packets that come late and all at once.
const STEP: f64 = 10.;
const SPEED: f64 = 25.;
const SPEED_SAVED: f64 = 60.;
/// A guest who does not say they arrived where they were put is told again after this.
const TOLD_AGAIN: Duration = Duration::from_secs(2);
const LOGIN_TIME: Duration = Duration::from_secs(30);
/// How long the end of the hosting waits for the guests to have been told.
const LAST_WORDS: Duration = Duration::from_millis(500);
const KEPT_ALIVE: Duration = Duration::from_secs(10);
/// The most of a guest's packets taken in one frame.
const PACKETS: usize = 400;
/// The effect of a door's or a trapdoor's sound, which the game of whoever clicks it plays by
/// itself.
const DOOR: i32 = 1003;
/// Effects and explosions are told this far.
const HEARD: f64 = 64.;
/// The most a line of chat holds: a guest's always fits.
const LINE: usize = 119;
/// Ticks between two saves of a guest.
const SAVED_EVERY: u32 = 900;

/// At most so many a second, with room for a burst.
struct Budget {
    left: f64,
    most: f64,
    each_second: f64,
    at: Instant,
}

impl Budget {
    fn new(each_second: f64, most: f64) -> Self {
        Self {
            left: most,
            most,
            each_second,
            at: Instant::now(),
        }
    }

    fn take(&mut self, amount: f64) -> bool {
        let now = Instant::now();
        let passed = now.duration_since(self.at).as_secs_f64();
        self.at = now;
        self.left = (self.left + passed * self.each_second).min(self.most);
        let enough = self.left >= amount;
        if enough {
            self.left -= amount;
        }
        enough
    }
}

/// A block a guest is digging: since which of the server's ticks, and whether their game
/// believes it is through.
struct Digging {
    at: IVec3,
    since: u32,
    done: bool,
}

struct Guest {
    id: i32,
    name: String,
    key: PublicKey,
    link: Link,
    inventory: Inventory,
    shown: Shown,
    land: Land,
    /// Where they were put, until their game says it knows, and when it was last told.
    awaiting: Option<(DVec3, Instant)>,
    digging: Option<Digging>,
    /// The sign they just put up and may write on.
    signing: Option<IVec3>,
    /// The doors they clicked since the world's sounds were last told.
    doors: Vec<IVec3>,
    /// They came back from the dead: what they were told of the entities is made good.
    again: bool,
    health: Option<i16>,
    travels: u64,
    steps: Budget,
    distance: Budget,
    clicks: Budget,
    words: Budget,
    saved: u32,
    /// When their connection was last kept from going quiet.
    greeted: Instant,
}

/// Somebody who is through the door and has yet to log in.
struct Newcomer {
    arrival: Arrival,
    link: Link,
    since: Instant,
}

/// Where a login is.
enum Step {
    Waits,
    Ready,
    Refused(&'static str),
    Gone,
}

impl Newcomer {
    fn step(&self) -> Step {
        loop {
            match self.link.packet() {
                Ok(Some(ClientPacket::Handshake(_))) => {
                    self.link.send(Parcel::Packet(says::handshake()));
                }
                Ok(Some(ClientPacket::Login {
                    protocol, username, ..
                })) => {
                    return if protocol == 14 && username == self.arrival.name {
                        Step::Ready
                    } else {
                        Step::Refused("Your game logged in with something else.")
                    };
                }
                Ok(Some(ClientPacket::KeepAlive)) => {}
                Ok(Some(_)) => return Step::Refused("Your game speaks out of turn."),
                Ok(None) if self.since.elapsed() < LOGIN_TIME => return Step::Waits,
                Ok(None) => return Step::Refused("You took too long to log in."),
                Err(()) => return Step::Gone,
            }
        }
    }
}

/// A guest, for the host's screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: i32,
    pub key: PublicKey,
    pub name: String,
    pub path: PathKind,
    pub ping: Duration,
}

pub struct Server {
    door: Door,
    hub: Hub,
    hydra: HydraChannel,
    host: String,
    newcomers: Vec<Newcomer>,
    guests: BTreeMap<i32, Guest>,
    tracker: Tracker,
    tick: u32,
    raining: bool,
    next_bolt: i32,
    /// Packets for the host's own game: the other players, and what is said.
    to_host: Vec<Vec<u8>>,
    /// Blocks broken by a player whose own game showed it already.
    broken: Vec<(IVec3, (u8, u8), i32)>,
    swung: bool,
    hurt: BTreeSet<i32>,
    /// Guests who left and could not be saved, by their files' names.
    unsaved: BTreeMap<String, crate::world_save::PlayerData>,
}

fn effect_of((id, meta): (u8, u8)) -> i32 {
    i32::from(id) | i32::from(meta) << 8
}

/// The name of a guest's file: their key, so that a name taken by another gets them nothing.
fn file(key: PublicKey) -> String {
    super::packs::Hash::of(&key.0).to_string()[..40].to_owned()
}

/// A line longer than a packet holds, in several, as a server wraps them.
fn wrapped(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest: Vec<char> = line.chars().collect();
    while !rest.is_empty() {
        let mut more = rest.split_off(rest.len().min(LINE));
        if !more.is_empty() {
            // So that what follows never looks like somebody else's line.
            more.insert(0, ' ');
        }
        parts.push(rest.into_iter().collect());
        rest = more;
    }
    parts
}

/// Runs `f` as the guest, on what the world holds for them, and keeps what became of it.
fn act<R>(
    world: &mut LocalWorld,
    id: i32,
    inventory: &mut Inventory,
    f: impl FnOnce(&mut LocalWorld, &mut Inventory) -> R,
) -> Option<R> {
    world.as_player(id, |w| {
        if inventory.slots != w.player.slots {
            inventory.set_player_slots(w.player.slots);
        }
        w.selected = inventory.selected;
        let result = f(w, inventory);
        w.player.slots = inventory.slots;
        result
    })
}

impl Server {
    /// Serves the world to those who come through `door`. `host` is this player's name.
    pub fn open(door: Door, host: &str) -> Result<Self> {
        let hub = Hub::new();
        let hydra = HydraChannel::default();
        let (ours, hubs) = Stream::pair();
        hub.join(HOST, host, hubs, None)?;
        hydra.open_to_self(ours)?;
        Ok(Self {
            door,
            hub,
            hydra,
            host: host.to_owned(),
            newcomers: Vec::new(),
            guests: BTreeMap::new(),
            tracker: Tracker::default(),
            tick: 0,
            raining: false,
            next_bolt: i32::MAX,
            to_host: Vec::new(),
            broken: Vec::new(),
            swung: false,
            hurt: BTreeSet::new(),
            unsaved: BTreeMap::new(),
        })
    }

    pub fn hydra(&self) -> &HydraChannel {
        &self.hydra
    }

    pub fn door(&self) -> &Door {
        &self.door
    }

    pub fn listed(&self) -> Vec<Listed> {
        self.guests
            .values()
            .map(|guest| Listed {
                id: guest.id,
                key: guest.key,
                name: guest.name.clone(),
                path: guest.link.peer.path(),
                ping: guest.link.peer.rtt(),
            })
            .collect()
    }

    /// The host says something to everybody.
    pub fn say(&mut self, message: &str) {
        let line = format!("<{}> {message}", self.host);
        self.announce(&line);
    }

    /// The host swung their arm.
    pub fn swing(&mut self) {
        self.swung = true;
    }

    /// The host broke a block, which their own game has shown.
    pub fn broke(&mut self, at: IVec3, block: (u8, u8)) {
        self.broken.push((at, block, HOST));
    }

    /// Everybody but the host.
    pub fn known_players(&self) -> Vec<i32> {
        self.guests.keys().copied().collect()
    }

    pub fn take_host_packets(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.to_host)
    }

    /// Sends a guest away, for good if `ban`: the invites given out are then worth nothing,
    /// as a new key is made in no time.
    pub fn remove(&mut self, world: &mut LocalWorld, id: i32, ban: bool) {
        let Some(guest) = self.guests.get(&id) else {
            return;
        };
        if ban {
            self.door.ban(guest.key);
            self.door.renew();
            guest.link.end("The host does not let you in.");
        } else {
            guest.link.end("The host sent you out of the world.");
        }
        self.leave(world, id);
    }

    /// Ends it: the guests are told why, and kept in the world's save. The error is that some
    /// of them could not be.
    pub fn close(&mut self, world: &mut LocalWorld, reason: &str) -> Result<()> {
        for newcomer in self.newcomers.drain(..) {
            newcomer.link.end(reason);
        }
        let mut peers = Vec::new();
        for id in self.known_players() {
            let link = &self.guests[&id].link;
            link.end(reason);
            peers.push(link.peer.clone());
            self.leave(world, id);
        }
        self.save_the_unsaved(world);
        // Their connections close once the last word is on its way, which the end of the
        // game must not come before.
        let until = Instant::now() + LAST_WORDS;
        while Instant::now() < until && peers.iter().any(|peer| peer.closed().is_none()) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let lost = self.unsaved.len();
        anyhow::ensure!(lost == 0, "{lost} of the guests could not be saved.");
        Ok(())
    }

    fn announce(&mut self, line: &str) {
        println!("Chat: {}", crate::chat_links::plain(line));
        for part in wrapped(line) {
            let packet = says::chat(&part);
            for guest in self.guests.values() {
                guest.link.send(Parcel::Packet(packet.clone()));
            }
            self.to_host.push(packet);
        }
    }

    /// A frame of the host's game: takes in who came, does what the guests ask, and after
    /// `ticks` of the world's tells them what became of it.
    pub fn run(&mut self, world: &mut LocalWorld, ticks: u32) {
        while let Some(arrival) = self.door.arrival() {
            match Link::start(arrival.peer.clone(), arrival.game.clone()) {
                Ok(link) => self.newcomers.push(Newcomer {
                    arrival,
                    link,
                    since: Instant::now(),
                }),
                Err(error) => {
                    eprintln!("Letting a guest in failed: {error:#}");
                    arrival.peer.close("The host's game is overloaded.");
                }
            }
        }
        self.log_in(world);
        self.keep_company(world);
        for (id, line) in std::mem::take(&mut world.mod_lines) {
            if let Some(guest) = self.guests.get(&id) {
                guest.link.send(Parcel::Packet(says::chat(&line)));
            }
        }
        // Behind a loading screen the world stands still, and nobody is in it yet.
        if world.building().is_some() {
            return;
        }
        self.tick = self.tick.wrapping_add(ticks);
        for id in self.guests.keys().copied().collect::<Vec<_>>() {
            if !self.listen(world, id) {
                self.leave(world, id);
            }
        }
        if ticks > 0 {
            self.dig_on(world);
        }
        self.tell_events(world);
        if ticks > 0 {
            self.tell(world, ticks);
        }
        for guest in self.guests.values_mut() {
            guest.settle(world);
        }
    }

    /// Newcomers' handshakes and logins.
    fn log_in(&mut self, world: &mut LocalWorld) {
        for newcomer in std::mem::take(&mut self.newcomers) {
            if let Some(reason) = self.door.turned_away(&newcomer.arrival) {
                newcomer.link.end(reason);
                continue;
            }
            let step = newcomer.step();
            match step {
                Step::Waits => self.newcomers.push(newcomer),
                Step::Ready => self.admit(world, newcomer),
                Step::Refused(reason) => newcomer.link.end(reason),
                Step::Gone => {}
            }
        }
    }

    fn admit(&mut self, world: &mut LocalWorld, newcomer: Newcomer) {
        let Newcomer { arrival, link, .. } = newcomer;
        let (key, name) = (arrival.peer.key(), arrival.name);
        // The same player back before their old connection was missed.
        let before = (self.guests.values()).find_map(|g| (g.key == key).then_some(g.id));
        if let Some(before) = before {
            self.leave(world, before);
        }
        // Two of one name may have come through the door together.
        let taken = |other: &str| other.eq_ignore_ascii_case(&name);
        if taken(&self.host) || self.guests.values().any(|g| taken(&g.name)) {
            link.end("Somebody with your name is already playing in this world.");
            return;
        }
        let unsaved = self.unsaved.remove(&file(key)).map(Some);
        let saved = match unsaved.map_or_else(|| world.load_guest(&file(key)), Ok) {
            Ok(saved) => saved,
            Err(error) => {
                eprintln!("The file of the guest {name} cannot be read: {error:#}");
                // Starting them anew would write over what they had.
                link.end("The host's save of your inventory cannot be read.");
                return;
            }
        };
        let id = world.add_player(&name, saved);
        let packet = |bytes| link.send(Parcel::Packet(bytes));
        packet(says::login(id, world.seed(), world.player.dimension));
        packet(says::spawn_point(world.spawn));
        packet(says::time(world.sky_time()));
        if world.has_weather() && world.weather.wet() {
            packet(says::weather(1));
        }
        let peer = Some(link.peer.clone());
        if let Err(error) = self.hub.join(id, &name, arrival.hydra, peer) {
            eprintln!("The guest {name} has no Hydra channel: {error:#}");
        }
        let mut inventory = Inventory::default();
        if let Some(player) = world.someone(id) {
            inventory.set_player_slots(player.data.slots);
        }
        self.guests.insert(
            id,
            Guest {
                id,
                name: name.clone(),
                key,
                link,
                inventory,
                shown: Shown::default(),
                land: Land::default(),
                awaiting: None,
                digging: None,
                signing: None,
                doors: Vec::new(),
                again: false,
                health: None,
                travels: world.travels,
                steps: Budget::new(40., 200.),
                distance: Budget::new(SPEED, SPEED_SAVED),
                clicks: Budget::new(40., 120.),
                words: Budget::new(1.5, 6.),
                saved: self.tick,
                greeted: Instant::now(),
            },
        );
        self.name_guests();
        self.announce(&format!("§e{name} joined the game."));
    }

    fn name_guests(&self) {
        self.door
            .set_guests(self.guests.values().map(|g| (g.name.clone(), g.key)));
    }

    /// A guest is gone from the world, and what they had is kept.
    fn leave(&mut self, world: &mut LocalWorld, id: i32) {
        let Some(mut guest) = self.guests.remove(&id) else {
            return;
        };
        act(world, id, &mut guest.inventory, windows::close);
        self.tracker.forget_viewer(id);
        let host = &mut self.to_host;
        let guests = &self.guests;
        self.tracker.gone(id, None, &mut |viewer, packet| {
            post(guests, host, viewer, packet);
        });
        if let Some(player) = world.remove_player(id)
            && let Err(error) = world.save_guest(&file(guest.key), &player)
        {
            eprintln!("Saving the guest {} failed: {error:#}", guest.name);
            self.unsaved.insert(file(guest.key), player);
        }
        self.hub.leave(id);
        self.name_guests();
        self.announce(&format!("§e{} left the game.", guest.name));
    }

    fn save_the_unsaved(&mut self, world: &LocalWorld) {
        self.unsaved.retain(|file, player| {
            let saved = world.save_guest(file, player);
            if let Err(error) = &saved {
                eprintln!("Saving a guest who left failed: {error:#}");
            }
            saved.is_err()
        });
    }

    /// Does what a guest asked. False once they are gone.
    fn listen(&mut self, world: &mut LocalWorld, id: i32) -> bool {
        for _ in 0..PACKETS {
            let packet = match self.guests.get(&id).map(|guest| guest.link.packet()) {
                Some(Ok(Some(packet))) => packet,
                Some(Ok(None)) => return true,
                _ => return false,
            };
            match packet {
                ClientPacket::Quit(_) => return false,
                ClientPacket::Chat(message) => self.heard(id, &message),
                packet => {
                    let Some(guest) = self.guests.get_mut(&id) else {
                        return false;
                    };
                    if guest.does(world, packet, self.tick, &mut self.broken) {
                        let (guests, host) = (&self.guests, &mut self.to_host);
                        let mut send = |viewer, packet| post(guests, host, viewer, packet);
                        self.tracker.tell(id, &says::animation(id, 1), &mut send);
                    }
                    if let Some(guest) = self.guests.get_mut(&id)
                        && std::mem::take(&mut guest.again)
                    {
                        let link = &guest.link;
                        self.tracker.restart_viewer(id, &mut |_, packet| {
                            link.send(Parcel::Packet(packet));
                        });
                    }
                }
            }
        }
        true
    }

    fn heard(&mut self, id: i32, message: &str) {
        let Some(guest) = self.guests.get_mut(&id) else {
            return;
        };
        let answer = |line: &str| guest.link.send(Parcel::Packet(says::chat(line)));
        if !guest.words.take(1.) {
            answer("§cYou are talking too fast.");
            return;
        }
        // A guest's colours and the breaks they would make are not passed on.
        let message = super::plain(message, 100);
        if message.is_empty() {
            return;
        }
        if message.starts_with('/') {
            answer("§cOnly the host can use commands here.");
            return;
        }
        let line = format!("<{}> {message}", guest.name);
        self.announce(&line);
    }

    /// Digs that a guest's game finished ahead of this one's count go on until they are due.
    fn dig_on(&mut self, world: &mut LocalWorld) {
        for guest in self.guests.values_mut() {
            if guest.digging.as_ref().is_some_and(|dig| dig.done) {
                guest.finish_digging(world, self.tick, 1., &mut self.broken);
            }
        }
    }

    /// Goes with the host from dimension to dimension, and keeps connections from going
    /// quiet while a world loads.
    fn keep_company(&mut self, world: &mut LocalWorld) {
        for guest in self.guests.values_mut() {
            if guest.greeted.elapsed() > KEPT_ALIVE {
                guest.greeted = Instant::now();
                guest.link.send(Parcel::Packet(says::keep_alive()));
            }
            if guest.travels != world.travels {
                guest.travels = world.travels;
                guest.arrive_elsewhere(world);
                self.tracker.forget_viewer(guest.id);
            }
        }
    }

    /// What happened at a moment, for those near it.
    pub fn tell_events(&mut self, world: &mut LocalWorld) {
        let near = |id: i32, at: DVec3, reach: f64| {
            world
                .someone(id)
                .is_some_and(|p| p.data.feet.distance_squared(at) <= reach * reach)
        };
        let tell = |except: Option<i32>, at: DVec3, reach: f64, packet: &[u8]| {
            for guest in self.guests.values() {
                if except != Some(guest.id) && near(guest.id, at, reach) {
                    guest.link.send(Parcel::Packet(packet.to_vec()));
                }
            }
        };
        for &(at, action, facing) in &world.piston_moves {
            let packet = says::block_action(at, action, facing);
            tell(None, at.as_dvec3(), HEARD, &packet);
        }
        for &(at, instrument, pitch) in &world.notes {
            let packet = says::block_action(at, instrument, pitch);
            tell(None, at.as_dvec3(), HEARD, &packet);
        }
        for &(id, at, data) in &world.effects {
            let clicked = |guest: &&Guest| id == DOOR && guest.doors.contains(&at);
            let by = self.guests.values().find(clicked).map(|guest| guest.id);
            tell(by, at.as_dvec3(), HEARD, &says::effect(id, at, data));
        }
        for (at, block, by) in &self.broken {
            let packet = says::effect(2001, *at, effect_of(*block));
            tell(Some(*by), at.as_dvec3(), HEARD, &packet);
        }
        for (at, size, blocks) in &world.explosions {
            tell(None, *at, HEARD, &says::explosion(*at, *size, blocks));
        }
        for (at, _) in &world.strikes {
            self.next_bolt = self.next_bolt.wrapping_sub(1).max(1);
            let at = at.as_dvec3();
            tell(None, at, 512., &says::lightning(self.next_bolt, at));
        }
        let (guests, host) = (&self.guests, &mut self.to_host);
        let mut send = |viewer, packet| post(guests, host, viewer, packet);
        for &(id, picker) in &world.gone {
            self.tracker.gone(id, picker, &mut send);
        }
        for &(id, status) in &world.statuses {
            self.tracker.tell(id, &says::status(id, status), &mut send);
        }
        // Who was hit; the host's own game has yet to hear of theirs.
        if world.player_events.contains(&PlayerEvent::Hurt) {
            self.hurt.insert(HOST);
        }
        for guest in self.guests.values() {
            if guest.hurt(world) {
                self.hurt.insert(guest.id);
            }
        }
        for guest in self.guests.values_mut() {
            guest.doors.clear();
        }
        // The host hears of the guests' digging as of anything in the world.
        world.piston_moves.clear();
        for (at, block, by) in std::mem::take(&mut self.broken) {
            if by != HOST {
                world.effects.push((2001, at, effect_of(block)));
            }
        }
    }

    /// The state of the world after a tick: entities, land, time and weather.
    fn tell(&mut self, world: &mut LocalWorld, ticks: u32) {
        if self.tick / SAVED_EVERY != self.tick.wrapping_sub(ticks) / SAVED_EVERY {
            self.save_the_unsaved(world);
        }
        let mut viewers = vec![Viewer {
            id: HOST,
            at: world.player.feet,
        }];
        viewers.extend(
            self.guests
                .values()
                .filter_map(|guest| world.someone(guest.id))
                .filter(|player| !player.waiting)
                .map(|player| Viewer {
                    id: player.id,
                    at: player.data.feet,
                }),
        );
        let (guests, host) = (&self.guests, &mut self.to_host);
        let mut send = |viewer, packet| post(guests, host, viewer, packet);
        let hurt = std::mem::take(&mut self.hurt);
        self.tracker
            .update(world, ticks, &viewers, &hurt, &mut send);
        if std::mem::take(&mut self.swung) {
            self.tracker
                .tell(HOST, &says::animation(HOST, 1), &mut send);
        }

        let every = |n: u32| self.tick / n != self.tick.wrapping_sub(ticks) / n;
        let raining = world.has_weather() && world.weather.wet();
        let turned = std::mem::replace(&mut self.raining, raining) != raining;
        let unlit = if self.guests.is_empty() {
            HashSet::new()
        } else {
            world.unlit()
        };
        for guest in self.guests.values_mut() {
            let Some(at) = world.someone(guest.id).map(|p| p.data.feet) else {
                continue;
            };
            let link = &guest.link;
            guest.land.update(
                &world.terrain,
                &unlit,
                at,
                link.room().min(8),
                &mut |parcel| {
                    link.send(parcel);
                },
            );
            if every(20) {
                link.send(Parcel::Packet(says::time(world.sky_time())));
            }
            if turned {
                let kind = if raining { 1 } else { 2 };
                link.send(Parcel::Packet(says::weather(kind)));
            }
            if self.tick.wrapping_sub(guest.saved) >= SAVED_EVERY {
                match world.autosave_guest(guest.id, &file(guest.key)) {
                    Ok(true) => guest.saved = self.tick,
                    // The disk is busy: the next tick asks again.
                    Ok(false) => {}
                    Err(error) => {
                        eprintln!("Saving the guest {} failed: {error:#}", guest.name);
                        guest.saved = self.tick;
                    }
                }
            }
        }
        let feet = |p: crate::local_world::Someone<'_>| (p.id, p.data.feet);
        self.hub.update(world.players().map(feet));
    }
}

/// Sends a packet to the guest `viewer`, or to the host's own game.
fn post(guests: &BTreeMap<i32, Guest>, host: &mut Vec<Vec<u8>>, viewer: i32, packet: Vec<u8>) {
    if viewer == HOST {
        host.push(packet);
    } else if let Some(guest) = guests.get(&viewer) {
        guest.link.send(Parcel::Packet(packet));
    }
}

#[cfg(test)]
mod tests;
