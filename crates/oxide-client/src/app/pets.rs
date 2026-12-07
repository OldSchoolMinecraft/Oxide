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
        self.pet.update(
            self.gui.options.pet,
            self.gui.options.pet_kitten,
            session.map(|_| owner),
            session.map(|s| &s.terrain),
            now,
        );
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
