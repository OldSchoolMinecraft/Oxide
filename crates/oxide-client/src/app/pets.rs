//! The pets (`pet`): the local player's and the other players', each frame's update, and the
//! textures brought in from a Minecraft jar.

use super::*;

impl App {
    /// Whether the player may have a pet with them here: always in singleplayer, and on a
    /// server only with `oxide.pets`, which a Hydra server grants.
    fn pet_permitted(&self) -> bool {
        self.remote.as_ref().is_some_and(|session| {
            session.is_local() || self.local_server.is_some() || session.permitted(pet::PERMISSION)
        })
    }

    /// Moves the pet beside the player, and the other players' pets beside them. There is one
    /// only in a world, with the player alive and allowed one (`pet_permitted`); the
    /// benchmark and the entity preview have none.
    pub(super) fn update_pet(&mut self, now: Instant) {
        let shown = self.benchmark.is_none() && !self.options.entity_preview;
        let owner = pet::Owner {
            feet: self.player.feet,
            sneaking: self.sneaking(),
            music: self.effects.music_audible(self.player.feet),
        };
        let permitted = self.pet_permitted();
        self.gui.pet_unpermitted = self.remote.is_some() && !permitted;
        let session = self
            .remote
            .as_ref()
            .filter(|s| shown && permitted && s.health > 0);
        // The mobs and the other players about, for it to look at now and then.
        self.pet.sights = session.map_or_else(Vec::new, |s| {
            pet::sights(&s.entities, self.player.feet, now)
        });
        self.pet.update(
            self.gui.options.pet,
            self.gui.options.pet_kitten,
            session.map(|_| owner),
            session.map(|s| &s.terrain),
            now,
        );
        self.update_other_pets(shown, now);
        // A mini enderman's portal particles, unless particles are off.
        let mut particles = self.pet.take_particles();
        particles.extend(self.other_pets.take_particles());
        if self.gui.options.particles != 2
            && let Some(session) = &self.remote
        {
            for (position, velocity) in particles {
                self.ambient.spawned(
                    crate::ambient_particles::Spawned::Portal,
                    position,
                    velocity,
                    session.dimension,
                );
            }
        }
        // The mini player wears its owner's skin and plays their emote with them. The skin
        // named here is the Pets screen's too; in the world each mini player is given its own
        // owner's as it is drawn (`build_entities`).
        pet::upright::set_owner_look(self.appearances.look(&self.options.username));
        let emote = self
            .local_entities
            .tracked
            .get(&0)
            .and_then(|local| local.emote.as_ref());
        self.pet.mirror_emote(self.gui.options.pet, emote);
    }

    /// The other players' pets: those a Hydra server tells of whose owners are in view, alive
    /// and near enough (`pet::others::RANGE`). Each follows its owner as the player's own
    /// follows them.
    fn update_other_pets(&mut self, shown: bool, now: Instant) {
        let Some(session) = self.remote.as_ref().filter(|_| shown) else {
            self.other_pets.clear();
            return;
        };
        let near = self.player.feet;
        let theirs: Vec<pet::Theirs> = session
            .player_pets()
            .filter_map(|theirs| {
                let entity = session.entities.tracked.get(&theirs.owner)?;
                let entities::Kind::Player(name) = &entity.kind else {
                    return None;
                };
                let feet = entity.transform(now).0;
                if entity.dying() || feet.distance_squared(near) > pet::others::RANGE.powi(2) {
                    return None;
                }
                Some(pet::Theirs {
                    owner: theirs.owner,
                    pet: theirs.pet,
                    young: theirs.young,
                    name: theirs.name,
                    told: theirs.told,
                    at: pet::Owner {
                        feet,
                        sneaking: entity.sneaking_other(),
                        music: self.effects.music_audible(feet),
                    },
                    // A mini player is that player over again: their skin, their emote.
                    look: self.appearances.look(name),
                    emote: entity.emote.clone(),
                })
            })
            .collect();
        if theirs.is_empty() {
            self.other_pets.clear();
            return;
        }
        // What they may look at: the mobs and the players about, this one among them.
        let mut sights = pet::sights_within(
            &session.entities,
            near,
            pet::others::RANGE + pet::others::SIGHT_REACH,
            now,
        );
        sights.push((
            session.entities.own_id.unwrap_or(i32::MIN),
            near + glam::DVec3::Y * 1.62,
        ));
        self.other_pets
            .update(theirs, &sights, &session.terrain, now);
    }

    /// A file dropped on Oxide Settings: a Minecraft jar or a resource pack with the cats'
    /// textures in it, or the Aether mod's ZIP with its animals'.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn import_pet_textures(&mut self, path: &std::path::Path) {
        self.gui.settings_error = match pet::import_textures(path) {
            Ok(_) => String::new(),
            Err(error) => format!("Pet textures: {error:#}"),
        };
    }
}
