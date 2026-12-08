//! The emote wheel's key and the local player's emote: starting it, the camera that shows it
//! and what ends it. On a Hydra server the emote is shared with the other players' clients, and
//! theirs are shown here (`network::Session::advance_remote_emotes`).

use super::*;

/// How far the player may drift (settling on a slab, say) before a clip counts it as moving.
const MOVED: f64 = 0.05;

/// Where the player's own emote files are read from.
pub(crate) fn emote_folder() -> PathBuf {
    settings::root().join("emotes")
}

impl App {
    /// Whether the emote wheel's key holds the wheel open: in the game, with nothing over it.
    pub(super) fn emote_wheel_held(&self) -> bool {
        self.captured
            && self.gui.screen == gui::Screen::Game
            && !self.options.entity_preview
            && self
                .keys
                .contains(&self.gui.options.bindings[settings::EMOTE_BINDING])
    }

    /// Reads the emote folder again, so a clip edited or added while the game runs shows the
    /// next time the wheel opens, and gives every clip a slot.
    pub(super) fn reload_emotes(&mut self) {
        self.emotes = emote::Library::load(&emote_folder());
        for problem in &self.emotes.problems {
            eprintln!("Emote skipped: {problem}");
        }
        let before = self.emote_layout.clone();
        self.emote_layout.sync(&self.emotes);
        // On a wheel arranged before the rat dance shipped, it and the hat tip change places
        // once: the dance on the first page, the hat tip on the page after.
        let migrate = self.gui.options.emote_wheel_version < settings::EMOTE_WHEEL_VERSION;
        if migrate {
            self.emote_layout.replace("tip_hat", "rat_dance");
            self.gui.options.emote_wheel_version = settings::EMOTE_WHEEL_VERSION;
        }
        if migrate || self.emote_layout != before {
            self.save_emote_layout();
        }
    }

    fn save_emote_layout(&mut self) {
        self.gui.options.emote_wheel = self.emote_layout.saved();
        self.persist_options();
    }

    /// Letting go of the wheel's key plays the emote under the pointer, unless a slot is being
    /// dragged: then it is put back.
    pub(super) fn release_emote_wheel(&mut self) {
        if !self.emote_wheel.open {
            return;
        }
        let dragging = self.emote_wheel.dragging();
        let clip = self
            .emote_wheel
            .selected(&self.emote_layout)
            .and_then(|id| self.emotes.find(id).cloned());
        self.emote_wheel.close();
        if let Some(clip) = clip.filter(|_| !dragging) {
            self.play_emote(clip);
        }
    }

    /// The mouse button over the open wheel: down picks a slot up, up plays it where it was or
    /// drops it on another.
    pub(super) fn emote_wheel_button(&mut self, pressed: bool) {
        if pressed {
            self.emote_wheel.press(&self.emote_layout);
            return;
        }
        match self.emote_wheel.release(&mut self.emote_layout) {
            emote_wheel::Released::Play(id) => {
                let clip = self.emotes.find(&id).cloned();
                self.emote_wheel.close();
                if let Some(clip) = clip {
                    self.play_emote(clip);
                }
            }
            emote_wheel::Released::Moved => self.save_emote_layout(),
            emote_wheel::Released::Nothing => {}
        }
    }

    /// Starts `clip` on the local player, turning a first-person view to face it.
    pub(super) fn play_emote(&mut self, clip: Arc<emote::Clip>) {
        let now = Instant::now();
        if self.sneaking() || self.remote.as_ref().is_some_and(|s| s.health <= 0) {
            return;
        }
        let Some(local) = self.local_entities.tracked.get_mut(&0) else {
            return;
        };
        if !matches!(local.kind, entities::Kind::Player(_))
            || local.riding.is_some()
            || local.sleeping.is_some()
        {
            return;
        }
        // A held emote is let go first, and plays back the way it came: this one follows it.
        // Chosen again, the held one itself is only let go.
        if let Some(held) = &mut local.emote
            && held.clip.hold
            && !held.finished(now)
        {
            held.stop(now);
            self.emote_next = (held.clip.id != clip.id).then_some(clip);
            return;
        }
        self.emote_next = None;
        local.emote = Some(emote::Playing::new(clip.clone(), now));
        // Other Oxide players see it too, where the server runs HydraProtocol.
        self.emote_shared = self
            .remote
            .as_ref()
            .is_some_and(|session| session.share_emote(&clip));
        self.emote_anchor = self.player.feet;
        if self.perspective == camera::Perspective::FirstPerson {
            self.emote_view = Some(self.perspective);
            self.perspective = camera::Perspective::Front;
        }
    }

    /// Each frame: opens and shuts the wheel with its key, ends the emote when the player does
    /// something else, and gives the view back once it is over.
    pub(super) fn update_emote(&mut self, now: Instant, seconds: f32) {
        // The editor poses the player itself; the other players' emotes still play.
        if self.update_emote_editor(now, seconds) {
            if let Some(session) = &mut self.remote {
                session.advance_remote_emotes(now);
            }
            return;
        }
        let held = self.emote_wheel_held();
        if held && !self.emote_wheel.open {
            self.reload_emotes();
            self.emote_wheel.open(now);
        } else if !held && self.emote_wheel.open {
            // A screen opened or the window lost the mouse: the wheel shuts and plays nothing.
            self.emote_wheel.close();
        }
        // A screen over the game ends the emote too: the inventory draws the player itself.
        // A held pose is carried about until its player sneaks or plays another.
        let sneaking = self.sneaking();
        let interrupted = sneaking
            || self.gui.screen != gui::Screen::Game
            || (self.captured && (self.attacking || self.using_item));
        let moved = self.player.feet.distance_squared(self.emote_anchor) > MOVED * MOVED;
        let (mut fading, mut resting) = (false, false);
        let playing = self
            .local_entities
            .tracked
            .get_mut(&0)
            .is_some_and(|local| {
                let lying = local.riding.is_some() || local.sleeping.is_some();
                let busy = lying || local.hurt(now);
                let dying = local.dying();
                let Some(playing) = &mut local.emote else {
                    return false;
                };
                let stop = if playing.clip.hold {
                    sneaking || lying || dying
                } else {
                    interrupted || busy
                };
                if stop || (moved && playing.clip.cancel_on_move) {
                    playing.stop(now);
                }
                fading = playing.stopping();
                resting = playing.resting(now);
                if playing.finished(now) {
                    local.emote = None;
                }
                local.emote.is_some()
            });
        // The other players' clients fade it out when it starts fading here.
        if self.emote_shared && (fading || !playing) {
            self.emote_shared = false;
            if let Some(session) = &self.remote {
                session.share_emote_stop();
            }
        }
        if let Some(session) = &mut self.remote {
            session.advance_remote_emotes(now);
        }
        // The emote chosen while a held one was still to be let go.
        if !playing && let Some(next) = self.emote_next.take() {
            self.play_emote(next);
            return;
        }
        // A held pose is walked about with in the player's own view.
        if (!playing || resting)
            && let Some(view) = self.emote_view.take()
        {
            // F5 during the emote keeps the view the player chose.
            if self.perspective == camera::Perspective::Front {
                self.perspective = view;
            }
        }
    }

    /// The wheel over the HUD, while it is open.
    pub(super) fn emote_wheel_mesh(&self, size: (u32, u32)) -> Option<Mesh> {
        if !self.emote_wheel.open {
            return None;
        }
        let (scale, gui) = hud::gui_size(size);
        let mut b = hud::Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: &self.atlas.ui.glyph_widths,
        };
        self.emote_wheel.build(
            &mut b,
            gui,
            &self.emote_layout,
            &self.emotes,
            self.hud.look,
            Instant::now(),
        );
        Some(b.mesh)
    }
}
