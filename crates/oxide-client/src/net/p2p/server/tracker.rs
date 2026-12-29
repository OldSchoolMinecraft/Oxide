//! Who sees which entities, and what they are told of them: EntityTracker and
//! EntityTrackerEntry of Beta's server, over the host's world.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec3, IVec3};

use crate::{
    entities::{self, Metadata},
    inventory::ItemStack,
    local_world::{HOST, LocalWorld},
    protocol::server as says,
    world_entities::Kind,
};

/// How often, and how far, an entity is told of: the ticks between two words of where it
/// is, the blocks, and whether its motion is told as well.
#[derive(Clone, Copy)]
struct Rule {
    every: u32,
    range: f64,
    motion: bool,
}

const PLAYER: Rule = Rule {
    every: 2,
    range: 160.,
    motion: false,
};

fn rule(kind: &Kind) -> Rule {
    let (range, every, motion) = match kind {
        Kind::Fish { .. } => (64., 5, true),
        Kind::Arrow(_) => (64., 20, false),
        Kind::Fireball { .. } => (64., 10, false),
        Kind::Thrown { .. } => (64., 10, true),
        Kind::Item { .. } => (64., 20, true),
        Kind::Minecart(_) | Kind::Boat(_) => (160., 5, true),
        Kind::Mob(living) if living.species == crate::world_mobs::Species::Squid => (160., 3, true),
        Kind::Mob(_) => (160., 3, false),
        Kind::Tnt { .. } => (160., 10, true),
        Kind::Falling { .. } => (160., 20, true),
        Kind::Painting { .. } => (160., u32::MAX, false),
    };
    Rule {
        every,
        range,
        motion,
    }
}

/// An entity or a player as it is now. Angles are in radians.
struct Now {
    at: DVec3,
    yaw: f32,
    pitch: f32,
    motion: DVec3,
    metadata: Metadata,
    riding: Option<i32>,
    hurt: i32,
    dying: bool,
    sleeping: Option<IVec3>,
    equipment: Option<[Option<ItemStack>; 5]>,
    /// What an item lying about is, and how many.
    stack: Option<ItemStack>,
    /// A mod's creature: its size, and the numbers it is drawn by.
    modded: Option<((u32, u32), [f32; 8])>,
}

/// What has been told of one entity.
struct Track {
    viewers: BTreeSet<i32>,
    age: u32,
    since_teleport: u32,
    at: IVec3,
    look: [i8; 2],
    motion: DVec3,
    metadata: Metadata,
    riding: Option<i32>,
    hurt: i32,
    dying: bool,
    sleeping: Option<IVec3>,
    equipment: Option<[Option<ItemStack>; 5]>,
    stack: Option<ItemStack>,
    modded: Option<((u32, u32), [f32; 8])>,
    /// Ticks since a player died; past 20 they have left the world.
    dead: u32,
}

/// Somebody who is told: a guest, or the host, who needs only the other players.
pub struct Viewer {
    pub id: i32,
    pub at: DVec3,
}

#[derive(Default)]
pub struct Tracker {
    tracks: BTreeMap<i32, Track>,
}

/// Item, damage and nothing of the count: what others see of a stack.
fn seen(stack: Option<ItemStack>) -> Option<ItemStack> {
    stack.map(|stack| ItemStack { count: 1, ..stack })
}

fn player_now(player: &crate::local_world::Someone<'_>, hurt: bool) -> Now {
    let data = player.data;
    Now {
        at: data.feet,
        yaw: data.yaw.to_radians(),
        pitch: data.pitch.to_radians(),
        motion: DVec3::ZERO,
        metadata: [(0, player.flags())].into(),
        riding: player.vehicle,
        hurt: i32::from(hurt),
        dying: data.health <= 0,
        sleeping: player.bed.filter(|_| data.sleeping),
        // Held, boots, leggings, chestplate, helmet.
        equipment: Some([
            seen(player.held()),
            seen(data.slots[8]),
            seen(data.slots[7]),
            seen(data.slots[6]),
            seen(data.slots[5]),
        ]),
        stack: None,
        modded: None,
    }
}

fn entity_now(entity: &crate::world_entities::Entity) -> Now {
    let mut metadata: Metadata = [(
        0,
        u8::from(entity.fire > 0) | u8::from(entity.riding.is_some()) << 2,
    )]
    .into();
    let (mut hurt, mut dying) = (0, false);
    if let Some(living) = entity.living() {
        use crate::world_mobs::Species;
        metadata.insert(16, living.flags);
        match living.species {
            Species::Creeper => {
                metadata.insert(17, u8::from(living.powered));
            }
            Species::Wolf | Species::Mod(_) => {
                metadata.insert(18, living.health.clamp(0, 255) as u8);
            }
            _ => {}
        }
        (hurt, dying) = (living.hurt_time, living.health <= 0);
    }
    // As `mirror_entities` has it: only what turns by degrees is turned into radians.
    let degrees = entity.living().is_some()
        || matches!(
            entity.kind,
            Kind::Arrow(_) | Kind::Painting { .. } | Kind::Boat(_) | Kind::Minecart(_)
        );
    let angle = |angle: f32| if degrees { angle.to_radians() } else { angle };
    Now {
        at: entity.position,
        yaw: angle(entity.yaw),
        pitch: angle(entity.pitch),
        motion: entity.motion.velocity,
        metadata,
        riding: entity.riding,
        hurt,
        dying,
        sleeping: None,
        equipment: None,
        stack: match &entity.kind {
            Kind::Item { stack, .. } => Some(*stack),
            _ => None,
        },
        modded: entity
            .living()
            .filter(|living| matches!(living.species, crate::world_mobs::Species::Mod(_)))
            .map(|living| {
                let (width, height) = living.scale.unwrap_or(living.species.size());
                ((width.to_bits(), height.to_bits()), living.shown)
            }),
    }
}

/// Sends a packet to a viewer.
pub type Send<'a> = dyn FnMut(i32, Vec<u8>) + 'a;

impl Tracker {
    /// Forgets what `viewer` was told: they left, or their game cleared its world.
    pub fn forget_viewer(&mut self, viewer: i32) {
        for track in self.tracks.values_mut() {
            track.viewers.remove(&viewer);
        }
    }

    /// The same for one whose game still shows what it was told, which is taken back.
    pub fn restart_viewer(&mut self, viewer: i32, send: &mut Send) {
        for (&id, track) in &mut self.tracks {
            if track.viewers.remove(&viewer) {
                send(viewer, says::remove(id));
            }
        }
    }

    /// An entity left the world, and perhaps into the hands of `picker`.
    pub fn gone(&mut self, id: i32, picker: Option<i32>, send: &mut Send) {
        if let Some(track) = self.tracks.remove(&id) {
            for viewer in track.viewers {
                if let Some(picker) = picker {
                    send(viewer, says::collect(id, picker));
                }
                send(viewer, says::remove(id));
            }
        }
    }

    /// Sends a packet about an entity to all who see it.
    pub fn tell(&self, id: i32, packet: &[u8], send: &mut Send) {
        for &viewer in self.tracks.get(&id).iter().flat_map(|t| &t.viewers) {
            send(viewer, packet.to_vec());
        }
    }

    /// `ticks` have passed: tells the viewers what changed. `hurt` are the players hit since.
    pub fn update(
        &mut self,
        world: &LocalWorld,
        ticks: u32,
        viewers: &[Viewer],
        hurt: &BTreeSet<i32>,
        send: &mut Send,
    ) {
        for player in world.players() {
            let id = player.id;
            let now = player_now(&player, hurt.contains(&id));
            let dead = self.tracks.get(&id).map_or(0, |track| track.dead);
            // Not come into the world yet, or gone from it dead.
            if player.waiting || now.dying && dead > 20 {
                if let Some(track) = self.tracks.get_mut(&id) {
                    for viewer in std::mem::take(&mut track.viewers) {
                        send(viewer, says::remove(id));
                    }
                }
                continue;
            }
            // Back from the dead so soon that they never left: a new player to the others,
            // whose games have the old one lying there.
            if !now.dying && self.tracks.get(&id).is_some_and(|track| track.dying) {
                self.gone(id, None, send);
            }
            let kind = || entities::Kind::Player(player.name.to_owned());
            self.follow(id, PLAYER, &now, kind, ticks, viewers, send);
        }
        for (&id, entity) in &world.entities {
            if entity.dead {
                continue;
            }
            let guests = viewers.iter().any(|viewer| viewer.id != HOST);
            if !guests {
                break;
            }
            let (rule, now) = (rule(&entity.kind), entity_now(entity));
            self.follow(id, rule, &now, || entity.shown(), ticks, viewers, send);
        }
        // Whatever left without a word (its chunk was unloaded, the world was left).
        let left: Vec<i32> = self
            .tracks
            .keys()
            .copied()
            .filter(|id| !world.entities.contains_key(id) && world.someone(*id).is_none())
            .collect();
        for id in left {
            self.gone(id, None, send);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn follow(
        &mut self,
        id: i32,
        rule: Rule,
        now: &Now,
        kind: impl Fn() -> entities::Kind,
        ticks: u32,
        viewers: &[Viewer],
        send: &mut Send,
    ) {
        let look = [says::turn(now.yaw), says::turn(now.pitch)];
        let track = self.tracks.entry(id).or_insert_with(|| Track {
            viewers: BTreeSet::new(),
            age: 0,
            since_teleport: 0,
            at: says::fixed(now.at),
            look,
            motion: now.motion,
            metadata: now.metadata.clone(),
            riding: now.riding,
            hurt: now.hurt,
            dying: now.dying,
            sleeping: now.sleeping,
            equipment: now.equipment,
            stack: now.stack,
            modded: now.modded,
            dead: 0,
        });
        // A pile grew or shrank, or a mod's creature did, which only its spawning tells of.
        let size = |modded: Option<((u32, u32), _)>| modded.map(|(size, _)| size);
        let grew = size(track.modded) != size(now.modded);
        let anew = std::mem::replace(&mut track.stack, now.stack) != now.stack || grew;
        let before = track.age / rule.every;
        track.age = track.age.wrapping_add(ticks);
        track.since_teleport += ticks;
        let due = track.age / rule.every != before;
        track.dead = if now.dying && now.equipment.is_some() {
            track.dead + ticks
        } else {
            0
        };

        // What everybody who sees it already is told.
        let mut said: Vec<Vec<u8>> = Vec::new();
        if due {
            let at = says::fixed(now.at);
            let by = at - track.at;
            let moved = by != IVec3::ZERO;
            let turned = (0..2).any(|n| look[n].wrapping_sub(track.look[n]).unsigned_abs() >= 4);
            let near = by.cmpge(IVec3::splat(-128)).all() && by.cmplt(IVec3::splat(128)).all();
            if !near || track.since_teleport > 400 && moved {
                track.since_teleport = 0;
                said.push(says::teleport(id, now.at, now.yaw, now.pitch));
                (track.at, track.look) = (at, look);
            } else if moved || turned {
                let by = by.to_array().map(|part| part as i8);
                said.push(match (moved, turned) {
                    (true, true) => says::step_and_look(id, by, look),
                    (true, false) => says::step(id, by),
                    _ => says::look_to(id, look),
                });
                track.at = at;
                if turned {
                    track.look = look;
                }
            }
            if track.modded != now.modded
                && let Some((_, shown)) = &now.modded
            {
                said.push(says::shown(id, shown));
            }
            track.modded = now.modded;
            let change = now.motion.distance_squared(track.motion);
            if rule.motion && (change > 0.0004 || change > 0. && now.motion == DVec3::ZERO) {
                track.motion = now.motion;
                said.push(says::velocity(id, now.motion));
            }
        }
        // To the players themselves too: their own flames, mounts and beds.
        let mut own: Vec<Vec<u8>> = Vec::new();
        if track.metadata != now.metadata {
            track.metadata.clone_from(&now.metadata);
            own.push(says::metadata(id, &now.metadata));
        }
        if track.riding != now.riding {
            track.riding = now.riding;
            own.push(says::attach(id, now.riding));
        }
        if track.sleeping != now.sleeping {
            track.sleeping = now.sleeping;
            own.push(match now.sleeping {
                Some(bed) => says::sleep(id, bed),
                None => says::animation(id, 3),
            });
        }
        // A fresh hit starts the count of its red ticks anew.
        if now.hurt > track.hurt && !now.dying {
            own.push(says::status(id, 2));
        }
        // A player's count is only whether they were hit since: the next one is fresh again.
        track.hurt = if now.equipment.is_some() { 0 } else { now.hurt };
        if now.dying && !track.dying {
            own.push(says::status(id, 3));
        }
        track.dying = now.dying;
        if track.equipment != now.equipment
            && let (Some(old), Some(new)) = (&track.equipment, &now.equipment)
        {
            for (slot, (old, new)) in old.iter().zip(new).enumerate() {
                if old != new {
                    said.push(says::equipment(id, slot as u8, *new));
                }
            }
            track.equipment = now.equipment;
        }

        for viewer in viewers {
            if viewer.id == id {
                // The host's game knows of its own player from the world itself.
                for packet in own.iter().filter(|_| id != HOST) {
                    send(id, packet.clone());
                }
                continue;
            }
            // The host's game has the world's own entities; only the players are news to it.
            if viewer.id == HOST && now.equipment.is_none() {
                continue;
            }
            // A little further before it is let go, so that nothing at the edge flickers.
            let sees = track.viewers.contains(&viewer.id);
            let range = rule.range + if sees { 8. } else { 0. };
            let away = (viewer.at - now.at).abs();
            if away.x.max(away.z) > range {
                if sees {
                    track.viewers.remove(&viewer.id);
                    send(viewer.id, says::remove(id));
                }
                continue;
            }
            if sees && !anew {
                for packet in said.iter().chain(&own) {
                    send(viewer.id, packet.clone());
                }
                continue;
            }
            track.viewers.insert(viewer.id);
            // Where the steps that follow count from, so that no rounding adds up.
            let at = track.at.as_dvec3() / 32.;
            let kind = kind();
            let painting = matches!(kind, entities::Kind::Painting { .. });
            let at = if painting { now.at } else { at };
            send(
                viewer.id,
                says::spawn(id, &kind, at, now.yaw, now.pitch, now.motion, &now.metadata),
            );
            if matches!(kind, entities::Kind::Object { .. }) {
                send(viewer.id, says::look_to(id, look));
            }
            if rule.motion {
                send(viewer.id, says::velocity(id, now.motion));
            }
            if !matches!(kind, entities::Kind::Mob(_)) && now.metadata.values().any(|v| *v != 0) {
                send(viewer.id, says::metadata(id, &now.metadata));
            }
            if let Some((_, shown)) = &now.modded {
                send(viewer.id, says::shown(id, shown));
            }
            for (slot, stack) in now.equipment.iter().flatten().enumerate() {
                send(viewer.id, says::equipment(id, slot as u8, *stack));
            }
            if now.riding.is_some() {
                send(viewer.id, says::attach(id, now.riding));
            }
            if let Some(bed) = now.sleeping {
                send(viewer.id, says::sleep(id, bed));
            }
        }
    }
}
