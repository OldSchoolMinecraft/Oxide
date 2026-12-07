//! What Discord is told the player is doing (`discord`), as Options > Oxide Settings >
//! Discord Status allows: nothing, that the game is being played, or where as well.

use super::*;

impl App {
    /// Looks once a second at where the player is and tells Discord when that changed.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn update_presence(&mut self) {
        if self.presence_checked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.presence_checked = Instant::now();
        let level = self.gui.options.discord_presence;
        // A benchmark run is not play.
        if level == 0 || self.benchmark.is_some() {
            self.presence.set(None);
            self.gui.discord_unconfigured = false;
            return;
        }
        let server = self.options.server.as_deref().unwrap_or_default();
        let place = match &self.remote {
            Some(session) if session.is_local() || self.local_server.is_some() => {
                discord::Place::Singleplayer {
                    world: &self.playing_world,
                    nether: session.dimension == -1,
                    creative: session.creative(),
                }
            }
            Some(_) => discord::Place::Multiplayer { server },
            None => discord::Place::Menus,
        };
        let mut activity = discord::Activity::of(place, level > 1, 0);
        // "Elapsed" counts from when this kind of play began, not from each change of world
        // or dimension within it.
        if self.presence_since.0 != activity.details {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            self.presence_since = (activity.details.clone(), now);
        }
        activity.start = self.presence_since.1;
        self.presence.set(Some(activity));
        // Oxide Settings says why nothing shows when there is no application to show it as.
        self.gui.discord_unconfigured = self.presence.needs_application();
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn update_presence(&mut self) {}
}
