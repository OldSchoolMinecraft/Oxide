//! Whole visits over loopback: a host's session with its real world, and guests who come
//! through the door as the game's own client does.

use std::{collections::BTreeSet, path::PathBuf};

use oxide_p2p::{Identity, Options};

use super::*;
use crate::{
    interactions::Command,
    local_world::tests::sky_floor,
    mod_pack::{Pack, tests::write_mod},
    network::Session,
    p2p::{
        join::{Join, Progress, Request},
        packs::Shelf,
    },
};

const PATIENCE: Duration = Duration::from_secs(30);

fn stack(id: u16, count: u8) -> ItemStack {
    ItemStack {
        id,
        count,
        damage: 0,
    }
}

struct Visitor {
    session: Session,
    /// Where they stand, as their own game has it.
    pose: Pose,
}

struct Party {
    host: Session,
    base: IVec3,
    dir: PathBuf,
    guests: Vec<Visitor>,
}

impl Drop for Party {
    fn drop(&mut self) {
        self.guests.clear();
        let _ = self.host.stop_hosting("The test is over.");
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn options() -> Options {
    Options {
        nat: false,
        ..Options::default()
    }
}

impl Party {
    fn new(tag: &str) -> Self {
        let (mut world, base, dir) = sky_floor(&format!("host-{tag}"), 20, 173).unwrap();
        world.username = "Host".into();
        world.time = 6000;
        world.set_spawn_point(base + IVec3::Y);
        world.difficulty = 0;
        let mut party = Self {
            host: Session::singleplayer(world),
            base,
            dir,
            guests: Vec::new(),
        };
        party.open(&[]);
        party
    }

    fn open(&mut self, packs: &[Pack]) {
        self.open_with(packs, options());
    }

    fn open_with(&mut self, packs: &[Pack], options: Options) {
        let door = Door::open(
            Identity::generate().unwrap(),
            options,
            "A Test World".into(),
            "Host".into(),
            Shelf::new(packs).unwrap(),
            BTreeSet::new(),
        )
        .unwrap();
        self.host.host(door).unwrap();
    }

    fn turn(&mut self) {
        self.host.poll().unwrap();
        // A guest is told of whole ticks alone.
        assert!(!self.host.guests_mid_tick());
        self.host.advance_remote_emotes(Instant::now());
        self.host
            .entities
            .advance(Instant::now(), &self.host.terrain);
        for guest in &mut self.guests {
            guest.session.advance_remote_emotes(Instant::now());
            // A frame takes in packets for 2 ms, which is little for a test build on a busy
            // machine: the land would hold up all that is waited for.
            for _ in 0..16 {
                let _ = guest.session.poll();
            }
            if let Some(pose) = guest.session.correction.take() {
                guest.pose = pose;
            }
            let _ = guest.session.update_position(guest.pose, true);
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < end,
                "never came: {what}\n{:?}",
                (self.host.hosting.as_ref()).map(|server| (server.guests.values())
                    .map(|g| (
                        g.name.clone(),
                        g.awaiting,
                        self.guests
                            .iter()
                            .map(|g| (g.pose, g.session.health, g.session.disconnected.clone()))
                            .collect::<Vec<_>>()
                    ))
                    .collect::<Vec<_>>())
            );
            self.turn();
        }
    }

    fn run(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.turn();
        }
    }

    /// Starts joining as the player whose files are in the folder `identity`.
    fn begin(&mut self, name: &str, identity: &str) -> Join {
        let end = Instant::now() + PATIENCE;
        let invite = loop {
            if let Some(invite) = self.host.hosting().unwrap().door().invite() {
                break invite;
            }
            assert!(Instant::now() < end, "no invite");
            self.turn();
        };
        let folder = self.dir.join(identity);
        Join::start(
            Request {
                invite: invite.parse().unwrap(),
                name: name.into(),
                options: options(),
                identity: folder.join("identity.key"),
                mods: folder.join("mods"),
            },
            || {},
        )
    }

    /// Follows a join to its end: the mods it asked about, those it was given to start, and
    /// what came of it. The guest says yes to all.
    fn follow(&mut self, join: &Join) -> (Vec<String>, Vec<Pack>, Result<usize>) {
        let end = Instant::now() + PATIENCE;
        let (mut asked, mut given) = (Vec::new(), Vec::new());
        loop {
            match join.progress() {
                Progress::Asking { mods, .. } if asked.is_empty() => {
                    asked = mods.into_iter().map(|offer| offer.name).collect();
                    // A second click on the button is not the word that the mods run.
                    join.accept();
                    join.accept();
                }
                Progress::Starting => {
                    if let Some(packs) = join.take_packs() {
                        given = packs;
                        join.started(Ok(()));
                    }
                }
                _ => {}
            }
            if let Some(result) = join.result() {
                let result = result.map(|joined| {
                    let mut session = joined.session;
                    let pose = session.correction.take().or(session.spawn).unwrap();
                    self.guests.push(Visitor { session, pose });
                    self.guests.len() - 1
                });
                return (asked, given, result);
            }
            assert!(Instant::now() < end, "never joined: {:?}", join.progress());
            self.turn();
        }
    }

    fn try_join(&mut self, name: &str, identity: &str) -> Result<usize> {
        let join = self.begin(name, identity);
        let (asked, given, result) = self.follow(&join);
        assert!(asked.is_empty() && given.is_empty());
        result
    }

    #[track_caller]
    fn join(&mut self, name: &str) -> usize {
        self.try_join(name, name).unwrap()
    }

    fn id(&self, guest: usize) -> i32 {
        self.guests[guest].session.entities.own_id.unwrap()
    }

    fn world<R>(&mut self, f: impl FnOnce(&mut LocalWorld) -> R) -> R {
        self.host.with_local(|world, _| f(world)).unwrap()
    }

    /// Something done to a guest, in the host's world.
    fn as_guest<R>(&mut self, guest: usize, f: impl FnOnce(&mut LocalWorld) -> R) -> R {
        let id = self.id(guest);
        self.world(|w| w.as_player(id, f)).unwrap()
    }

    /// Puts a stack in a guest's hand, and waits until their game shows it.
    fn give(&mut self, guest: usize, given: ItemStack) {
        self.as_guest(guest, |w| w.player.slots[36] = Some(given));
        self.until("the stack", |p| {
            p.guests[guest].session.inventory.slots[36] == Some(given)
        });
    }

    /// Stands a guest on the floor at `x`, `z` from its middle.
    fn stand(&mut self, guest: usize, x: f64, z: f64) {
        let feet = self.base.as_dvec3() + DVec3::new(0.5 + x, 1., 0.5 + z);
        self.as_guest(guest, |w| {
            w.player.feet = feet;
            w.moved = Some(feet);
        });
        self.until(&format!("the move of {guest}"), |p| {
            p.guests[guest].pose.feet.distance(feet) < 0.01
                && (p.host.hosting.as_ref().unwrap().guests.values())
                    .all(|guest| guest.awaiting.is_none())
        });
    }

    fn feet(&mut self, guest: usize) -> DVec3 {
        let id = self.id(guest);
        self.world(|w| w.someone(id).unwrap().data.feet)
    }

    fn hit(&self, guest: usize, pos: IVec3, face: u8) -> BlockHit {
        BlockHit {
            pos,
            face,
            state: self.guests[guest].session.terrain.block_state(pos),
            bounds: BoundingBox {
                min: pos.as_dvec3(),
                max: pos.as_dvec3() + DVec3::ONE,
            },
            distance: 2.,
        }
    }
}

#[test]
fn a_guest_joins_sees_the_world_and_is_seen() {
    let mut party = Party::new("joins");
    let ann = party.join("Ann");
    party.stand(ann, 3., 0.);
    let (id, base) = (party.id(ann), party.base);
    party.until("everybody seen", |p| {
        let seen = |s: &Session, id, name: &str| {
            s.entities
                .tracked
                .get(&id)
                .is_some_and(|e| matches!(&e.kind, crate::entities::Kind::Player(n) if n == name))
        };
        seen(&p.host, id, "Ann") && seen(&p.guests[ann].session, HOST, "Host")
    });
    party.until("the floor", |p| {
        p.guests[ann].session.terrain.block(base) == block::STONE
    });
    // Both are told of the arrival, and hear each other.
    party.guests[ann].session.say("hello there").unwrap();
    party.host.say("welcome").unwrap();
    let heard = |s: &Session, line: &str| s.chat.iter().any(|(said, _)| said.contains(line));
    party.until("the talk", |p| {
        [&p.host, &p.guests[ann].session].iter().all(|s| {
            heard(s, "Ann joined the game.")
                && heard(s, "<Ann> hello there")
                && heard(s, "<Host> welcome")
        })
    });
    // Hydra's channel lists them both to both.
    party.until("the player list", |p| {
        [&p.host, &p.guests[ann].session].iter().all(|s| {
            let list = s.player_list("");
            list.complete && list.players.len() == 2
        })
    });
    // Leaving is seen too.
    party.guests.clear();
    party.until("the goodbye", |p| {
        !p.host.entities.tracked.contains_key(&id) && heard(&p.host, "Ann left the game.")
    });
}

#[test]
fn what_guests_build_and_dig_is_everybodys() {
    let mut party = Party::new("builds");
    let (ann, bob) = (party.join("Ann"), party.join("Bob"));
    party.stand(ann, 3., 0.);
    party.stand(bob, -3., 0.);
    party.give(ann, stack(4, 2));
    let at = party.base + IVec3::new(5, 1, 0);
    let floor = at - IVec3::Y;
    let hit = party.hit(ann, floor, 1);
    party.guests[ann]
        .session
        .interact(Command::Use(Some(hit)))
        .unwrap();
    party.until("the cobblestone", |p| {
        p.host.terrain.block(at) == 4
            && p.guests.iter().all(|g| g.session.terrain.block(at) == 4)
            && p.guests[ann].session.inventory.slots[36] == Some(stack(4, 1))
    });
    // Too soon, a dig comes to nothing until it is through.
    let hit = party.hit(ann, at, 1);
    for status in [0, 2] {
        party.guests[ann]
            .session
            .interact(Command::Dig { status, hit })
            .unwrap();
    }
    party.run(Duration::from_millis(400));
    assert_eq!(party.host.terrain.block(at), 4);
    // With the right tool it takes a moment. The first dig is given up, or it would go on.
    party.guests[ann]
        .session
        .interact(Command::Dig { status: 1, hit })
        .unwrap();
    party.until("the end of the first dig", |p| {
        (p.host.hosting.as_ref().unwrap().guests.values()).all(|guest| guest.digging.is_none())
    });
    party.give(ann, stack(278, 1));
    for status in [0, 2] {
        party.guests[ann]
            .session
            .interact(Command::Dig { status, hit })
            .unwrap();
    }
    party.until("the dig", |p| {
        p.host.terrain.block(at) == 0 && p.guests.iter().all(|g| g.session.terrain.block(at) == 0)
    });
    // What the host does is seen as well.
    party.world(|w| w.blocks(|b| b.set_with_meta_notify(at, block::GLASS, 0)));
    party.until("the glass", |p| {
        p.guests
            .iter()
            .all(|g| g.session.terrain.block(at) == block::GLASS)
    });
}

#[test]
fn a_guest_out_of_reach_changes_nothing() {
    let mut party = Party::new("reach");
    let ann = party.join("Ann");
    party.stand(ann, 0., 0.);
    let far = party.base + IVec3::new(12, 0, 0);
    let hit = party.hit(ann, far, 1);
    party.give(ann, stack(4, 5));
    party.guests[ann]
        .session
        .interact(Command::Use(Some(hit)))
        .unwrap();
    party.give(ann, stack(278, 1));
    for status in [0, 2] {
        party.guests[ann]
            .session
            .interact(Command::Dig { status, hit })
            .unwrap();
    }
    party.run(Duration::from_secs(1));
    assert_eq!(party.host.terrain.block(far), block::STONE);
    assert_eq!(party.host.terrain.block(far + IVec3::Y), block::AIR);
}

#[test]
fn a_guest_walks_but_does_not_fly_across_the_world_or_through_walls() {
    let mut party = Party::new("walks");
    let ann = party.join("Ann");
    party.stand(ann, 0., 0.);
    for _ in 0..20 {
        party.guests[ann].pose.feet.x += 0.2;
        party.run(Duration::from_millis(50));
    }
    let there = party.guests[ann].pose.feet;
    party.until("the walk", |p| p.feet(ann).distance(there) < 0.3);
    // A jump across the world is taken back.
    party.guests[ann].pose.feet.x += 500.;
    party.until("the way back", |p| {
        p.guests[ann].pose.feet.distance(there) < 1.
    });
    assert!(party.feet(ann).distance(there) < 1.);
    // So is a step into a wall, and one over to its other side.
    let wall = there.floor().as_ivec3() + IVec3::X * 2;
    party.world(|w| {
        w.blocks(|b| {
            for (y, z) in [(0, -1), (0, 0), (0, 1), (1, -1), (1, 0), (1, 1)] {
                b.set_with_meta_notify(wall + IVec3::new(0, y, z), block::STONE, 0);
            }
        });
    });
    for step in [2., 4.] {
        let was = party.feet(ann);
        party.guests[ann].pose.feet.x += step;
        party.until("the way back", |p| {
            p.guests[ann].pose.feet.distance(was) < 0.5
        });
        assert!(party.feet(ann).distance(was) < 0.5);
    }
}

#[test]
fn a_guest_uses_a_chest_and_never_makes_two_of_one() {
    let mut party = Party::new("chest");
    let (ann, bob) = (party.join("Ann"), party.join("Bob"));
    party.stand(ann, 2., 0.);
    party.stand(bob, 2., 2.);
    let chest = party.base + IVec3::new(4, 1, 1);
    party.world(|w| w.blocks(|b| b.set_with_meta_notify(chest, block::CHEST, 0)));
    party.until("the chest", |p| {
        p.guests
            .iter()
            .all(|g| g.session.terrain.block(chest) == block::CHEST)
    });
    party.give(ann, stack(264, 7));
    for guest in [ann, bob] {
        let hit = party.hit(guest, chest, 1);
        party.guests[guest]
            .session
            .interact(Command::Use(Some(hit)))
            .unwrap();
    }
    party.until("the window", |p| {
        p.guests.iter().all(|g| {
            let window = &g.session.inventory.window;
            window.as_ref().is_some_and(|w| w.top_slots == 27)
        })
    });
    // Ann puts the diamonds in: the last nine slots of a chest's window are the hotbar.
    party.guests[ann]
        .session
        .inventory
        .pointer_down(27 + 27, 0, true);
    party.guests[ann].session.inventory.pointer_up(0);
    party.until("the diamonds", |p| {
        let _ = p.guests[ann].session.send_inventory_clicks();
        p.guests.iter().all(|g| {
            let window = g.session.inventory.window.as_ref().unwrap();
            window.slots[..27].iter().flatten().any(|s| s.id == 264)
        })
    });
    // Both reach for them at once; one of them gets them.
    for guest in [ann, bob] {
        let inventory = &mut party.guests[guest].session.inventory;
        let slot = inventory.window.as_ref().unwrap().slots[..27]
            .iter()
            .position(|s| s.is_some())
            .unwrap() as i16;
        inventory.pointer_down(slot, 0, false);
        inventory.pointer_up(0);
        let _ = party.guests[guest].session.send_inventory_clicks();
    }
    party.run(Duration::from_secs(1));
    for guest in [ann, bob] {
        party.guests[guest].session.close_window().unwrap();
    }
    party.run(Duration::from_secs(1));
    let total: u32 = party.world(|w| {
        let held = |slots: &[Option<ItemStack>]| -> u32 {
            let diamonds = slots.iter().flatten().filter(|s| s.id == 264);
            diamonds.map(|s| u32::from(s.count)).sum()
        };
        let carried: u32 = w.players().map(|p| held(&p.data.slots)).sum();
        let lying: u32 = (w.entities.values().filter(|e| !e.dead))
            .filter_map(|e| match &e.kind {
                crate::world_entities::Kind::Item { stack, .. } if stack.id == 264 => {
                    Some(u32::from(stack.count))
                }
                _ => None,
            })
            .sum();
        carried + lying
    });
    assert_eq!(total, 7);
}

#[test]
fn a_guest_dies_comes_back_and_is_kept() {
    let mut party = Party::new("kept");
    let ann = party.join("Ann");
    party.stand(ann, 3., 0.);
    party.as_guest(ann, |w| {
        w.attack_by(None, 1000, false);
    });
    party.until("the death", |p| p.guests[ann].session.health <= 0);
    party.guests[ann].session.request_respawn().unwrap();
    party.until("the new life", |p| {
        let session = &p.guests[ann].session;
        session.health == 20 && session.spawn.is_some()
    });
    party.stand(ann, 3., 2.);
    party.give(ann, stack(264, 3));
    let stood = party.feet(ann);
    party.guests.clear();
    party.until("the goodbye", |p| {
        p.host.hosting().unwrap().listed().is_empty()
    });
    // Back with the same key, they have it all; another with their name has nothing.
    let ann = party.join("Ann");
    party.until("the diamonds", |p| {
        p.guests[ann].session.inventory.slots[36] == Some(stack(264, 3))
    });
    assert!(party.feet(ann).distance(stood) < 1.5);
    party.guests.clear();
    party.until("the goodbye", |p| {
        p.host.hosting().unwrap().listed().is_empty()
    });
    let other = party.try_join("Ann", "somebody-else").unwrap();
    party.run(Duration::from_millis(500));
    assert_eq!(party.guests[other].session.inventory.slots[36], None);
}

#[test]
fn a_banned_guest_and_a_taken_name_stay_out() {
    let mut party = Party::new("banned");
    let error = party.try_join("host", "a").err().unwrap();
    assert!(
        format!("{error:#}").contains("already playing"),
        "{error:#}"
    );
    let ann = party.join("Ann");
    let error = party.try_join("ANN", "b").err().unwrap();
    assert!(
        format!("{error:#}").contains("already playing"),
        "{error:#}"
    );
    let id = party.id(ann);
    // Whoever is banned has a new key in no time: the invite they have is worth nothing now.
    let invite = party.host.hosting().unwrap().door().invite().unwrap();
    party.host.send_out(id, true);
    party.until("the end of it", |p| {
        p.guests[ann].session.disconnected.is_some()
    });
    let session = &party.guests[ann].session;
    let reason = session.disconnected.clone().unwrap();
    assert!(reason.contains("does not let you in"), "{reason}");
    // Sent out is not lost: nobody tries to go back by themselves.
    assert!(!session.lost_friend());
    party.guests.clear();
    let error = party.try_join("Ann", "Ann").err().unwrap();
    assert!(format!("{error:#}").contains("let you in"), "{error:#}");
    assert_ne!(party.host.hosting().unwrap().door().invite(), Some(invite));
}

#[test]
fn a_mob_and_a_fight_are_seen() {
    let mut party = Party::new("fight");
    let (ann, bob) = (party.join("Ann"), party.join("Bob"));
    party.stand(ann, 2., 0.);
    party.stand(bob, 4., 0.);
    let (a, b) = (party.id(ann), party.id(bob));
    party.until("Bob seen", |p| {
        p.guests[ann].session.entities.tracked.contains_key(&b)
    });
    party.guests[ann]
        .session
        .interact(Command::Entity {
            id: b,
            attack: true,
        })
        .unwrap();
    party.until("the hit", |p| p.guests[bob].session.health == 19);
    // Bob's own game was thrown back by it.
    party.until("the push", |p| p.guests[bob].session.velocity.is_some());
    let feet = party.base.as_dvec3() + DVec3::new(0.5, 1., 4.5);
    let pig = party.world(|w| {
        let seed = 5;
        let mob = crate::world_mobs::new_mob(crate::world_mobs::Species::Pig, feet, seed, w);
        w.add_entity(mob).unwrap()
    });
    party.until("the pig", |p| {
        p.guests
            .iter()
            .all(|g| g.session.entities.tracked.contains_key(&pig))
    });
    party.world(|w| w.entities.get_mut(&pig).unwrap().dead = true);
    party.until("the pig's end", |p| {
        (p.guests.iter()).all(|g| !g.session.entities.tracked.contains_key(&pig))
    });
    assert!(party.host.entities.tracked.contains_key(&a));
}

/// A friend's game can send nobody to another address, and what it has no business saying neither
/// gets an answer nor ends the visit.
#[test]
fn a_friends_game_is_no_evolutions_server() {
    use crate::{flight, protocol::event};
    let mut party = Party::new("evolutions");
    let ann = party.join("Ann");
    let said = [
        r#"{"protocol":1,"type":"HANDSHAKE_INITIATION","data":{}}"#,
        r#"{"protocol":1,"type":"CLIENT_PRIVILEGES","data":{"privileges":{"DEVELOPER":true}}}"#,
        r#"{"protocol":1,"type":"VOIP_OFFER","data":{"compatabilityVersion":1,"voipIP":"127.0.0.1","voipPort":9,"code":"c","sender":"00000000000000000000000000000001"}}"#,
        r#"{"protocol":1,"type":"oxide:CHANNEL_OFFER","data":{"host":"127.0.0.1","port":9,"version":2,"token":"t"}}"#,
    ];
    for guest in party.host.hosting.as_ref().unwrap().guests.values() {
        for json in said {
            guest.link.send(Parcel::Packet(event(json).unwrap()));
        }
        guest
            .link
            .send(Parcel::Packet(crate::protocol::server_ping(1)));
    }
    party.host.say("after it all").unwrap();
    party.until("the talk", |p| {
        let chat = &p.guests[ann].session.chat;
        chat.iter().any(|(line, _)| line.contains("after it all"))
    });
    party.run(Duration::from_millis(200));
    let session = &party.guests[ann].session;
    assert!(session.disconnected.is_none());
    assert!(session.voice_relay().is_none() && !session.permitted(flight::PERMISSION));
    assert!(session.hydra_channel().unwrap().is_open());
    assert_eq!(party.host.hosting.as_ref().unwrap().guests.len(), 1);
}

#[test]
fn the_end_of_the_hosting_is_said() {
    let mut party = Party::new("ends");
    let ann = party.join("Ann");
    party
        .host
        .stop_hosting("The host closed the world.")
        .unwrap();
    party.until("the word", |p| p.guests[ann].session.disconnected.is_some());
    let session = &party.guests[ann].session;
    assert!((session.disconnected.as_ref().unwrap()).contains("closed the world"));
    assert!(!session.lost_friend());
    // The world goes on alone, and can be opened again.
    party.run(Duration::from_millis(200));
    assert!(party.world(|w| w.alone()));
    party.guests.clear();
    party.open(&[]);
    party.join("Ann");
}

#[test]
fn the_worlds_mods_come_along_before_the_world() {
    let mut party = Party::new("mods");
    party.host.stop_hosting("").unwrap();
    let source = party.dir.join("host-mods");
    let pack = |main: &str| {
        let folder = write_mod(&source, "gears", r#","name":"Gears""#, main);
        Pack::open(&folder).unwrap()
    };
    party.open(&[pack("return {}")]);
    let join = party.begin("Ann", "Ann");
    let (asked, given, result) = party.follow(&join);
    let ann = result.unwrap();
    assert_eq!(asked, ["Gears"]);
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].manifest.id, "gears");
    party.guests.remove(ann);
    party.until("the goodbye", |p| {
        p.host.hosting().unwrap().listed().is_empty()
    });
    // Known by now, they are neither asked about nor brought again.
    let join = party.begin("Ann", "Ann");
    let (asked, given, result) = party.follow(&join);
    result.unwrap();
    assert!(asked.is_empty());
    assert_eq!(given.len(), 1);
    // A changed one is asked about anew. Who says no never comes in.
    party.guests.clear();
    party.host.stop_hosting("").unwrap();
    party.open(&[pack("return { changed = true }")]);
    let join = party.begin("Ann", "Ann");
    party.until("the question", |_| {
        matches!(join.progress(), Progress::Asking { .. })
    });
    drop(join);
    party.until("the door's quiet", |p| {
        p.host.hosting().unwrap().door().waiting().is_empty()
    });
    assert!(party.host.hosting().unwrap().listed().is_empty());
    // Mods that would not start keep the guest out, with the reason.
    let join = party.begin("Ann", "Ann");
    party.until("the end of it", |_| {
        match join.progress() {
            Progress::Asking { .. } => join.accept(),
            Progress::Starting if join.take_packs().is_some() => {
                join.started(Err("Gears: no such thing".into()));
            }
            _ => {}
        }
        join.result().is_some_and(|result| {
            let error = result.err().unwrap();
            assert_eq!(format!("{error:#}"), "Gears: no such thing");
            true
        })
    });
}

#[test]
fn emotes_and_pets_go_round() {
    let mut party = Party::new("emotes");
    let (ann, bob) = (party.join("Ann"), party.join("Bob"));
    let id = party.id(ann);
    let clip = crate::network::tests::built_in_emote("wave");
    party.until("Ann's channel", |p| {
        p.guests.iter().all(|g| g.session.hydra_open())
    });
    assert!(party.guests[ann].session.share_emote(&clip));
    party.until("the wave", |p| {
        [&p.host, &p.guests[bob].session]
            .iter()
            .all(|s| s.remote_emote(id).is_some_and(|e| e.clip.id == "wave"))
    });
    let clip = crate::network::tests::built_in_emote("wave");
    assert!(party.host.share_emote(&clip));
    party.until("the host's wave", |p| {
        p.guests
            .iter()
            .all(|g| g.session.remote_emote(HOST).is_some())
    });
    let pig = crate::pet::Pet::Pig;
    party.guests[ann]
        .session
        .share_status(false, (pig, false), "Mia");
    party.until("the pet", |p| {
        [&p.host, &p.guests[bob].session].iter().all(|s| {
            s.player_pets()
                .any(|pet| pet.owner == id && pet.pet == pig && pet.name == "Mia")
        })
    });
}

/// A mod of the host's answers what a guest does, and the answer is the guest's.
#[test]
fn a_mod_gives_to_the_guest_who_asked() {
    use crate::{
        content::{Installing, WorldEvent},
        local_world::Live,
        mod_host::ModHost,
        mod_pack::tests::scratch,
        modding::{mod_events::HostView, mod_live},
    };
    let root = scratch("host-gives");
    write_mod(
        &root.join("local"),
        "giver",
        r#","capabilities":["content","player.read","inventory.read","inventory.write"]"#,
        r#"
        oxide.items.claim(280)
        oxide.events.on("item_used", function(item)
            local held = oxide.inventory.held()
            local x = oxide.player.position()
            oxide.chat.print("You hold " .. (held and held.id or 0) .. " at " .. math.floor(x))
            oxide.inventory.set(36, { 264, 2, 0 })
            oxide.inventory.give({ 266, 1, 0 })
            oxide.ui.open({ draw = function() end })
        end)
        return {}
        "#,
    );
    let mut mods = ModHost::new(root.clone(), None, Vec::new());
    let content = mods.take_content();
    let _installed = Installing::new(content.unwrap_or_else(|| panic!("{:#?}", mods.log(20))));
    let mut party = Party::new("gives");
    let ann = party.join("Ann");
    party.stand(ann, 4., 0.);
    party.give(ann, stack(280, 1));
    party.guests[ann]
        .session
        .interact(Command::Use(None))
        .unwrap();
    let mut events = Vec::new();
    party.until("the use", |p| {
        events.extend(p.host.take_local_mod_events());
        events
            .iter()
            .any(|event| matches!(event, WorldEvent::ByGuest { .. }))
    });
    mods.world_events(events);
    let view = HostView {
        in_world: true,
        singleplayer: true,
        ..HostView::default()
    };
    party.host.with_local(|world, inventory| {
        let mut live = Live::new(world, inventory);
        let _lent = mod_live::lend(&mut live);
        mods.advance(view, false, Vec::new(), &[], 0.05);
    });
    let log = format!("{:#?}", mods.log(20));
    party.until(&format!("the gifts: {log}"), |p| {
        let slots = &p.guests[ann].session.inventory.slots;
        slots[36] == Some(stack(264, 2)) && slots.contains(&Some(stack(266, 1)))
    });
    let at = (f64::from(party.base.x) + 4.5).floor();
    let heard = |s: &Session, line: &str| s.chat.iter().any(|(said, _)| said.contains(line));
    party.until("the words", |p| {
        let session = &p.guests[ann].session;
        heard(session, &format!("You hold 280 at {at}")) && heard(session, "Only the host")
    });
    // The host has none of it.
    assert!(!mods.screen_open());
    assert!(!heard(&party.host, "You hold"));
    let slots = &party.host.inventory.slots;
    assert!(!slots.iter().flatten().any(|s| s.id == 264 || s.id == 266));
    let _ = std::fs::remove_dir_all(&root);
}

/// A mod's creature stands before the guests as it does before the host, and what they do to
/// it, and the mod to them for it, is theirs.
#[test]
fn a_mods_creature_is_met_by_a_guest() {
    use crate::{
        content::Installing,
        entities::Kind,
        local_world::Live,
        mod_host::ModHost,
        mod_pack::tests::scratch,
        modding::{mod_events::HostView, mod_live},
        world_mobs::{Species, Target},
    };
    let root = scratch("host-creature");
    write_mod(
        &root.join("local"),
        "moas",
        r#","capabilities":["content","world.read","world.write","player.move","player.read"]"#,
        r#"
        oxide.entities.add("moa", { width = 1.5, height = 2, health = 30, gait = "drift", mind = "none", despawns = false })
        oxide.events.on("attack", function(id)
            oxide.player.set_max_health(30)
            oxide.player.heal(4)
            oxide.entities.set(id, { target = 0, shown = { [1] = 0.25, [8] = 7 } })
        end)
        oxide.events.on("entity_used", function(id)
            oxide.player.mount(id)
        end)
        oxide.events.on("player_hurt", function(amount)
            oxide.chat.print("Hurt by " .. amount)
        end)
        return {}
        "#,
    );
    let mut mods = ModHost::new(root.clone(), None, Vec::new());
    let content = mods.take_content();
    let _installed = Installing::new(content.unwrap_or_else(|| panic!("{:#?}", mods.log(20))));
    let mut party = Party::new("creature");
    let ann = party.join("Ann");
    party.stand(ann, 3., 0.);
    let id = party.id(ann);
    let feet = party.base.as_dvec3() + DVec3::new(3.5, 1., 2.5);
    let moa = party.world(|w| {
        let species = Species::from_name("moas:moa").unwrap();
        let mob = crate::world_mobs::new_mob(species, feet, 5, w);
        w.add_entity(mob).unwrap()
    });
    let seen = |p: &Party| {
        (p.guests[ann].session.entities.tracked.get(&moa)).map(|e| (e.kind.clone(), e.shown.1))
    };
    party.until("the moa", |p| seen(p).is_some());
    let as_host = party.world(|w| w.entities[&moa].shown());
    assert!(matches!(
        as_host,
        Kind::Modded {
            width: 384,
            height: 512,
            body: true,
            ..
        }
    ));
    assert_eq!(seen(&party), Some((as_host, [0.; 8])));

    let mut answer = |party: &mut Party| {
        mods.world_events(party.host.take_local_mod_events());
        let view = HostView {
            in_world: true,
            singleplayer: true,
            ..HostView::default()
        };
        party.host.with_local(|world, inventory| {
            let mut live = Live::new(world, inventory);
            let _lent = mod_live::lend(&mut live);
            mods.advance(view, false, Vec::new(), &[], 0.05);
        });
    };
    let does = |party: &mut Party, attack: bool| {
        let command = Command::Entity { id: moa, attack };
        party.guests[ann].session.interact(command).unwrap();
    };
    does(&mut party, true);
    party.until("the hit and what the mod made of it", |p| {
        answer(p);
        p.guests[ann].session.health >= 24
            && seen(p).is_some_and(|(_, shown)| (shown[0], shown[7]) == (0.25, 7.))
    });
    party.world(|w| {
        assert_eq!(w.player.health, 20);
        let moa = w.entities[&moa].living().unwrap();
        assert!(moa.health < 30);
        assert_eq!(moa.target, Some(Target::Player(id)));
    });
    does(&mut party, false);
    party.until("the ride", |p| {
        answer(p);
        p.guests[ann].session.vehicle == Some(moa)
    });
    party.world(|w| {
        assert_eq!(w.entities[&moa].rider, Some(Target::Player(id)));
        assert_eq!(w.vehicle, None);
        w.as_player(id, |w| w.attack(3));
    });
    party.until("the words", |p| {
        answer(p);
        let chat = &p.guests[ann].session.chat;
        chat.iter().any(|(line, _)| line.contains("Hurt by 3"))
    });
    assert!(
        !party
            .host
            .chat
            .iter()
            .any(|(line, _)| line.contains("Hurt"))
    );
    // Taken away, it leaves its rider standing.
    party.host.with_local(|world, inventory| {
        use mod_live::LiveWorld as _;
        assert!(Live::new(world, inventory).remove_creature(moa));
    });
    party.until("the moa's end", |p| {
        seen(p).is_none() && p.guests[ann].session.vehicle.is_none()
    });
    let _ = std::fs::remove_dir_all(&root);
}

/// Through a relay alone, neither player's address is the other's to see. When the relay goes
/// away the guest is lost, and once it is back the invite they came with leads them in again.
#[test]
fn a_guest_comes_by_the_relay_and_again_after_it_failed() {
    use oxide_p2p::{
        PathKind,
        relay::{Limits, Relay},
    };
    let home = Some([127, 0, 0, 1].into());
    let relay = |port| Relay::bind(home, port, Limits::default()).unwrap().spawn();
    let running = relay(0).unwrap();
    let port = running.port();
    let mut party = Party::new("relay");
    party.host.stop_hosting("").unwrap();
    party.open_with(
        &[],
        Options {
            relay: Some(format!("127.0.0.1:{port}")),
            direct: false,
            ..options()
        },
    );
    let ann = party.join("Ann");
    party.stand(ann, 3., 0.);
    party.give(ann, stack(264, 5));
    let way = |p: &Party| p.host.hosting().unwrap().listed()[0].path;
    assert_eq!(way(&party), PathKind::Relay);
    drop(running);
    party.until("the loss", |p| p.guests[ann].session.disconnected.is_some());
    assert!(party.guests[ann].session.lost_friend());
    party.guests.clear();
    let _again = relay(port).unwrap();
    // The game tries more than once, as the host finds the relay in its own time.
    let end = Instant::now() + PATIENCE;
    let ann = loop {
        match party.try_join("Ann", "Ann") {
            Ok(guest) => break guest,
            Err(error) => assert!(Instant::now() < end, "never came back: {error:#}"),
        }
    };
    party.until("the diamonds", |p| {
        p.guests[ann].session.inventory.slots[36] == Some(stack(264, 5))
    });
    party.until("one Ann", |p| p.host.hosting().unwrap().listed().len() == 1);
}

/// Dying and coming back within the second it takes to fall over: the others see a living
/// player, and the hand holds what their game shows in it.
#[test]
fn a_guest_back_from_the_dead_at_once_is_seen_and_holds_what_they_see() {
    let mut party = Party::new("back");
    let (ann, bob) = (party.join("Ann"), party.join("Bob"));
    party.stand(ann, 2., 0.);
    party.stand(bob, -2., 0.);
    let id = party.id(ann);
    let alive = |s: &Session| {
        s.entities
            .tracked
            .get(&id)
            .is_some_and(|e| matches!(e.kind, crate::entities::Kind::Player(_)) && !e.dying())
    };
    party.until("Ann seen", |p| {
        alive(&p.host) && alive(&p.guests[bob].session)
    });
    party.guests[ann].session.select_slot(6).unwrap();
    party.until("the slot", |p| {
        p.world(|w| w.someone(id).unwrap().selected == 6)
    });
    party.as_guest(ann, |w| {
        w.attack_by(None, 1000, false);
    });
    party.until("the death", |p| {
        p.guests[ann].session.health <= 0 && !alive(&p.host) && !alive(&p.guests[bob].session)
    });
    party.guests[ann].session.request_respawn().unwrap();
    party.until("the new life", |p| p.guests[ann].session.health == 20);
    party.until("Ann alive to the others", |p| {
        alive(&p.host) && alive(&p.guests[bob].session)
    });
    assert_eq!(party.guests[ann].session.inventory.selected, 0);
    party.as_guest(ann, |w| {
        w.player.slots[36] = Some(stack(4, 1));
        w.player.slots[42] = Some(stack(264, 1));
    });
    party.until("the stacks", |p| {
        p.guests[ann].session.inventory.slots[36] == Some(stack(4, 1))
    });
    assert!(party.guests[ann].session.drop_item().unwrap());
    party.until("the throw", |p| {
        p.world(|w| w.someone(id).unwrap().data.slots[36].is_none())
    });
    let kept = party.world(|w| w.someone(id).unwrap().data.slots[42]);
    assert_eq!(kept, Some(stack(264, 1)));
}

#[test]
fn a_growing_pile_and_a_pistons_push_are_told_right() {
    let mut party = Party::new("pile");
    let ann = party.join("Ann");
    party.stand(ann, 0., 0.);
    let at = party.base.as_dvec3() + DVec3::new(6.5, 1.2, 0.5);
    let drop = |p: &mut Party| {
        p.world(|w| {
            use crate::block_update::Level;
            w.spawn_item(at, stack(4, 1), Some(DVec3::ZERO), 1000);
        });
    };
    for _ in 0..5 {
        drop(&mut party);
        party.run(Duration::from_millis(120));
    }
    party.until("one pile of five", |p| {
        let entities = &p.guests[ann].session.entities.tracked;
        let piles: Vec<u8> = (entities.values())
            .filter_map(|e| match &e.kind {
                crate::entities::Kind::Item { id: 4, count, .. } => Some(*count),
                _ => None,
            })
            .collect();
        piles == [5]
    });
    let before = party.feet(ann);
    let push = DVec3::new(0.5, 0., 0.);
    party.as_guest(ann, |w| {
        w.player.feet += push;
        w.shove += push;
    });
    party.until("the push", |p| {
        p.guests[ann].pose.feet.distance(before + push) < 0.05
    });
    party.run(Duration::from_millis(300));
    assert!(party.feet(ann).distance(before + push) < 0.05);
}

/// A door shut on somebody lets them out of it, not into the rock beside it.
#[test]
fn a_wall_round_a_guest_is_no_way_into_another() {
    let mut party = Party::new("walls");
    let base = party.base;
    party.world(|w| {
        w.blocks(|b| {
            for (x, y) in [(1, 1), (1, 2), (3, 1), (3, 2)] {
                b.set_with_meta_notify(base + IVec3::new(x, y, 0), block::STONE, 0);
            }
        });
    });
    let at = |x: f64| base.as_dvec3() + DVec3::new(x, 1., 0.5);
    party.world(|w| {
        // In the first block: out of it is free, and through the second is not.
        assert!(!guest::through_walls(w, at(1.2), at(0.4)));
        assert!(!guest::through_walls(w, at(1.8), at(2.5)));
        assert!(guest::through_walls(w, at(1.5), at(3.2)));
        assert!(guest::through_walls(w, at(1.5), at(4.6)));
        // A short step does not pass a wall by either.
        assert!(guest::through_walls(w, at(0.6), at(2.4)));
        assert!(!guest::through_walls(w, at(-2.), at(0.6)));
    });
}

#[test]
fn a_long_line_of_chat_never_begins_like_another() {
    let line = format!("<Ann> {}<Bob> I give up", "a".repeat(LINE - 6));
    let parts = wrapped(&line);
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|part| part.chars().count() <= LINE));
    assert_eq!(parts[1], " <Bob> I give up");
    // What a guest may say at most is one line.
    assert_eq!(
        wrapped(&format!("<{}> {}", "n".repeat(16), "a".repeat(100))).len(),
        1
    );
}

/// A disk that fails as a guest leaves costs them nothing, as long as the world is open.
#[test]
fn a_guest_who_could_not_be_saved_is_not_forgotten() {
    let mut party = Party::new("unsaved");
    let ann = party.join("Ann");
    party.stand(ann, 1., 0.);
    party.give(ann, stack(264, 3));
    let key = party
        .host
        .hosting
        .as_ref()
        .unwrap()
        .guests
        .values()
        .next()
        .unwrap()
        .key;
    // A folder where the new file goes: it cannot be written.
    let folder = (std::fs::read_dir(&party.dir).unwrap().flatten())
        .map(|entry| entry.path())
        .chain([party.dir.clone()])
        .find(|path| path.join("level.dat").exists())
        .unwrap()
        .join("players");
    let block = folder.join(format!("{}.dat_new", file(key)));
    std::fs::create_dir_all(&block).unwrap();
    party.guests.clear();
    party.until("the goodbye", |p| {
        p.host.hosting().unwrap().listed().is_empty()
    });
    assert_eq!(party.host.hosting.as_ref().unwrap().unsaved.len(), 1);
    let ann = party.join("Ann");
    party.until("the diamonds", |p| {
        p.guests[ann].session.inventory.slots[36] == Some(stack(264, 3))
    });
    let error = party.host.stop_hosting("").unwrap_err();
    assert!(
        format!("{error:#}").contains("could not be saved"),
        "{error:#}"
    );
}

#[test]
fn chunks_sent_in_the_dark_go_again_once_lit() {
    let mut terrain = crate::terrain::Terrain::empty();
    for x in -1..=1 {
        for z in -1..=1 {
            terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    let at = DVec3::new(8., 100., 8.);
    let mut land = Land::default();
    let mut whole = |terrain: &crate::terrain::Terrain, unlit: &HashSet<(i32, i32)>| {
        let mut sent = Vec::new();
        land.update(terrain, unlit, at, 99, &mut |parcel| {
            if let Parcel::Chunk(key, _) = parcel {
                sent.push(key);
            }
        });
        sent
    };
    let dark: HashSet<_> = [(0, 0)].into();
    assert_eq!(whole(&terrain, &dark), []);
    std::thread::sleep(Duration::from_millis(3100));
    assert_eq!(whole(&terrain, &dark), [(0, 0)]);
    std::sync::Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap())
        .set_block_light(IVec3::new(1, 5, 1), 9);
    // Light alone is no change while it is still being worked out.
    assert_eq!(whole(&terrain, &dark), []);
    assert_eq!(whole(&terrain, &HashSet::new()), [(0, 0)]);
    assert_eq!(whole(&terrain, &HashSet::new()), []);
}

#[test]
fn the_host_is_seen_to_sneak() {
    let mut party = Party::new("sneaks");
    let ann = party.join("Ann");
    party.stand(ann, 2., 0.);
    for sneaks in [true, false] {
        party.host.set_sneaking(sneaks).unwrap();
        party.until("the host's back", |p| {
            let tracked = &p.guests[ann].session.entities.tracked;
            (tracked.get(&HOST)).is_some_and(|host| host.sneaking_other() == sneaks)
        });
    }
}

/// Somebody still at the door when another is banned, or the invite renewed, came by an
/// invite that is worth nothing now, whether they have said a word yet or not.
#[test]
fn a_renewed_invite_leaves_nobody_at_the_door() {
    let mut party = Party::new("door");
    let invite: oxide_p2p::Invite = {
        let mut found = None;
        party.until("the invite", |p| {
            found = p.host.hosting().unwrap().door().invite();
            found.is_some()
        });
        found.unwrap().parse().unwrap()
    };
    let identity = Identity::generate().unwrap();
    let going = std::sync::atomic::AtomicBool::new(false);
    let peer = oxide_p2p::connect(&identity, &invite, options(), &going, |_| {}).unwrap();
    // They say nothing, so the host's screen has nobody at the door.
    assert!(party.host.hosting().unwrap().door().waiting().is_empty());
    let mut control = peer.open(crate::p2p::CONTROL).unwrap();
    party.run(Duration::from_millis(300));
    party.host.hosting().unwrap().door().renew();
    crate::p2p::Message::Hello {
        protocol: crate::p2p::PROTOCOL,
        version: "1".into(),
        api: (0, 1),
        name: "Late".into(),
    }
    .write(&mut control)
    .unwrap();
    let end = Instant::now() + PATIENCE;
    while peer.closed().is_none() && Instant::now() < end {
        party.turn();
    }
    let reason = peer.closed().unwrap();
    assert!(reason.contains("no longer valid"), "{reason}");
}
