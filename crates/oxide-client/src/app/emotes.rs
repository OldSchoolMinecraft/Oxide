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
        if !self.emote_wheel.open || self.emote_wheel.organizing() {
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
        if self.emote_wheel.organizing() {
            if pressed
                && self.emote_wheel.organizer_press(
                    &mut self.emote_layout,
                    &self.emotes,
                    &self.gui.options,
                )
            {
                self.save_emote_layout();
            }
            if !self.emote_wheel.open {
                self.keys
                    .remove(&self.gui.options.bindings[settings::EMOTE_BINDING]);
            }
            return;
        }
        if pressed {
            self.emote_wheel.press(&self.emote_layout);
            if self.emote_wheel.organizing() {
                self.keys.clear();
                self.attacking = false;
                self.using_item = false;
            }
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

    /// Keep shortcuts from stealing a mod's key or a SinglePlayerCommands binding.
    pub(super) fn emote_external_key_conflict(&self, key: KeyCode) -> Option<String> {
        if self.gui.items.key(3) == Some(key) {
            return Some("Used by HowManyItems".into());
        }
        if self.spc.binding(key_names::code(key)).is_some() {
            return Some("Used by SinglePlayerCommands".into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        for row in self.mods.rows() {
            if let Some((_, name, _)) = row
                .bindings
                .iter()
                .find(|(_, _, bound)| *bound == Some(key))
            {
                return Some(format!("Used by {}: {name}", row.name));
            }
        }
        None
    }

    /// Starts `clip` on the local player, turning a first-person view to face it.
    pub(super) fn play_emote(&mut self, clip: Arc<emote::Clip>) {
        let now = Instant::now();
        // What is held may be crouched with.
        if (self.sneaking() && !clip.hold) || self.remote.as_ref().is_some_and(|s| s.health <= 0) {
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
        // A held emote that replays, chosen again, plays again from where it replays from:
        // another puff. The other players' clients are told as for a new one.
        if let Some(held) = &mut local.emote
            && held.clip.id == clip.id
            && held.replay(now)
        {
            self.emote_shared = self
                .remote
                .as_ref()
                .is_some_and(|session| session.share_emote(&clip));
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
        // An emote that is seen in first person is watched from where the player is.
        if self.perspective == camera::Perspective::FirstPerson
            && clip.first_person == emote::FirstPerson::No
        {
            self.emote_view = Some(self.perspective);
            self.perspective = camera::Perspective::Front;
        }
    }

    /// Ends the local player's emote, as doing something else does.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn stop_emote(&mut self) {
        self.emote_next = None;
        if let Some(playing) = self
            .local_entities
            .tracked
            .get_mut(&0)
            .and_then(|local| local.emote.as_mut())
        {
            playing.stop(Instant::now());
        }
    }

    /// The server passed an emote of this player's on to nobody: it is stopped here too, so the
    /// player does not see what nobody else does, and they are told why.
    fn emotes_denied(&mut self) {
        let Some(session) = &mut self.remote else {
            return;
        };
        let denied = session.take_denied_emotes();
        for (id, message) in denied {
            let playing = self
                .local_entities
                .tracked
                .get(&0)
                .and_then(|local| local.emote.as_ref())
                .is_some_and(|playing| playing.clip.id == id);
            if playing {
                #[cfg(not(target_arch = "wasm32"))]
                self.stop_emote();
                self.emote_shared = false;
            }
            if let Some(session) = &mut self.remote {
                session
                    .chat
                    .push_back((format!("\u{a7}c{message}"), Instant::now()));
            }
        }
    }

    /// The perspective the world is drawn in: the player's own, unless a mod sets one. The
    /// 360 camera counts as the rear one, whose distance it keeps.
    pub(super) fn viewed(&self) -> camera::Perspective {
        self.mod_perspective().unwrap_or(match self.orbit {
            Some(_) => camera::Perspective::Rear,
            None => self.perspective,
        })
    }

    /// The 360 camera, while it is what the player sees through: a mod's perspective comes
    /// before it.
    fn orbiting(&self) -> Option<camera::Orbit> {
        self.orbit.filter(|_| self.mod_perspective().is_none())
    }

    /// Turns the 360 camera while it is on, and the player otherwise.
    pub(super) fn look(&mut self, dx: f64, dy: f64) {
        if self.orbiting().is_some()
            && let Some(orbit) = &mut self.orbit
        {
            orbit.look(dx, dy);
        } else {
            self.camera.look(dx, dy);
        }
    }

    /// Turns the 360 camera on, from the view there is, or off, back to that view.
    pub(super) fn toggle_orbit(&mut self) {
        self.orbit = match self.orbit {
            Some(_) => None,
            None => Some(self.camera.orbit(self.perspective)),
        };
    }

    /// Each frame: opens and shuts the wheel with its key, ends the emote when the player does
    /// something else, and gives the view back once it is over.
    /// The view the world is drawn from: the camera's, with the eyes of a player who sees
    /// their emote's body in first person taken down as far as it has gone (sitting).
    pub(super) fn emote_view(&self, terrain: Option<&crate::terrain::Terrain>) -> Camera {
        let mut view = match self.orbiting() {
            Some(orbit) => self.camera.orbit_view(orbit, terrain),
            None => self.camera.view(self.viewed(), terrain),
        };
        let drop = self
            .local_entities
            .tracked
            .get(&0)
            .and_then(|local| local.emote.as_ref())
            .filter(|_| self.viewed() == camera::Perspective::FirstPerson)
            .map_or(0., |playing| playing.eye_drop(Instant::now()));
        if drop != 0. {
            view.set_position(view.precise_position() - glam::DVec3::Y * f64::from(drop));
        }
        view
    }

    /// The particles the emotes being played give off (a cigarette's smoke), the player's own
    /// and the other players', since this was last asked; none with particles off.
    fn emote_particles(&mut self, now: Instant) {
        use crate::ambient_particles::Spawned;
        let before = std::mem::replace(&mut self.emote_particles_at, now);
        let Some(session) = self
            .remote
            .as_ref()
            .filter(|_| self.gui.options.particles != 2)
        else {
            return;
        };
        let own = session.entities.own_id;
        let others = session
            .entities
            .tracked
            .iter()
            .filter(|(id, _)| Some(**id) != own)
            .map(|(_, entity)| entity);
        let mut given = Vec::new();
        // In first person the player's own would be smoke in their eyes: they are left out,
        // but for an emote that is seen there.
        let own_shown = self.viewed() != camera::Perspective::FirstPerson
            || self
                .local_entities
                .tracked
                .get(&0)
                .and_then(|local| local.emote.as_ref())
                .is_some_and(|playing| playing.clip.first_person != emote::FirstPerson::No);
        // Seen in first person, the player's own come from where the emote is drawn: turned
        // about the eyes with the view.
        let first_person = self.viewed() == camera::Perspective::FirstPerson;
        let (eyes, view) = (self.camera.precise_position(), self.camera.forward());
        let local = self
            .local_entities
            .tracked
            .get(&0)
            .filter(|_| own_shown)
            .map(|entity| (first_person, entity));
        for (turned, entity) in local
            .into_iter()
            .chain(others.map(|entity| (false, entity)))
        {
            let Some(playing) = &entity.emote else {
                continue;
            };
            let due = playing.particles(before, now);
            if due.is_empty() {
                continue;
            }
            let places = crate::entity_mesh::emote_emitters(entity, Some(&session.terrain), now);
            // What is held in view turns with it; a body seen there stays where it is.
            let held = matches!(
                playing.clip.first_person,
                emote::FirstPerson::Hands | emote::FirstPerson::Head
            );
            let turn = (turned && held).then(|| {
                crate::entity_mesh::first_person_frame(entity, now, eyes, view).as_dmat4()
            });
            for (index, mut position, mut velocity) in places {
                if !due.contains(&index) {
                    continue;
                }
                if let Some(turn) = turn {
                    position = eyes + turn.transform_point3(position - eyes);
                    velocity = turn.transform_vector3(velocity);
                }
                given.push((playing.clip.particles[index].particle, position, velocity));
            }
        }
        let dimension = session.dimension;
        for (particle, position, velocity) in given {
            let kind = match particle {
                emote::Particle::Smoke => Spawned::Smoke,
                emote::Particle::LargeSmoke => Spawned::LargeSmoke,
                emote::Particle::Flame => Spawned::Flame,
            };
            self.ambient.spawned(kind, position, velocity, dimension);
        }
    }

    pub(super) fn update_emote(&mut self, now: Instant, seconds: f32) {
        self.emote_particles(now);
        // The editor poses the player itself; the other players' emotes still play.
        if self.update_emote_editor(now, seconds) {
            if let Some(session) = &mut self.remote {
                session.advance_remote_emotes(now);
            }
            return;
        }
        let held = self.emote_wheel_held()
            || (self.emote_wheel.organizing()
                && self.captured
                && self.gui.screen == gui::Screen::Game);
        if held && !self.emote_wheel.open {
            self.reload_emotes();
            self.emote_wheel.open(now);
        } else if !held && self.emote_wheel.open {
            // A screen opened or the window lost the mouse: the wheel shuts and plays nothing.
            self.emote_wheel.close();
        }
        // A screen over the game ends the emote too: the inventory draws the player itself.
        // A held pose is carried about, crouching too, until its player taps sneak or plays
        // another.
        let sneaking = self.sneaking();
        let tapped = emote::sneak_tapped(&mut self.emote_sneak, sneaking, now);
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
                    tapped || lying || dying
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
        self.emotes_denied();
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
        if self.emote_wheel.organizing() {
            self.emote_wheel.build_organizer(
                &mut b,
                gui,
                &self.emote_layout,
                &self.emotes,
                &self.gui.options,
            );
            return Some(b.mesh);
        }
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
