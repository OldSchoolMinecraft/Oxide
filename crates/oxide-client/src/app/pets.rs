//! The local player's pet (`pet`): each frame's update, and the textures brought in from a
//! Minecraft jar.

use super::*;

impl App {
    /// Moves the pet beside the player. There is one only in a world, with the player alive;
    /// the benchmark and the entity preview have none.
    pub(super) fn update_pet(&mut self, now: Instant) {
        let shown = self.benchmark.is_none() && !self.options.entity_preview;
        let owner = pet::Owner {
            feet: self.player.feet,
            sneaking: self.sneaking(),
            music: self.effects.music_audible(self.player.feet),
        };
        let session = self.remote.as_ref().filter(|s| shown && s.health > 0);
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
        // A mini enderman's portal particles, unless particles are off.
        let particles = self.pet.take_particles();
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
        // The mini player wears its owner's skin and plays their emote with them.
        pet::upright::set_owner_look(self.appearances.look(&self.options.username));
        let emote = self
            .local_entities
            .tracked
            .get(&0)
            .and_then(|local| local.emote.as_ref());
        self.pet.mirror_emote(self.gui.options.pet, emote);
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
