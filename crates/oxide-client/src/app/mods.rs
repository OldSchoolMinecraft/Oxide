//! Lua mods in the game: what the mod host is shown of the game, and what the game does of
//! what the mods ask. Every hook the game has for mods goes through here; the browser build,
//! which has no mods, gets hooks that do nothing.

use super::*;

/// The keys the game reads for itself: its controls as the player has bound them, and the
/// ones no screen rebinds. A mod's default key may not be one of them.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn taken_keys(options: &settings::Settings) -> Vec<KeyCode> {
    let mut keys = options.bindings.clone();
    keys.extend([
        KeyCode::Escape,
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F5,
        KeyCode::F11,
        KeyCode::Slash,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ]);
    keys
}

/// The keys of the parts of the game a mod may stand in for (`replaces` in its manifest):
/// free for mods while one does.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn freed_keys(options: &settings::Settings) -> Vec<(&'static str, Vec<KeyCode>)> {
    vec![(
        "minimap",
        options.bindings[settings::MINIMAP_BINDINGS].to_vec(),
    )]
}

/// What the game holds for its mods' drawing.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct Drawing {
    /// This frame's HUD layers and screen, as the renderer takes them.
    hud: mod_ui::Composite,
    screen: mod_ui::Composite,
    /// The maps being drawn for mods.
    maps: mod_map::Maps,
    /// A mod's screen is the one the game is showing.
    shown: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// The name mods know the open screen by; `None` while the player has control.
    fn mod_screen(&self) -> Option<&'static str> {
        use gui::Screen;
        Some(match self.gui.screen {
            Screen::Game if self.captured => return None,
            Screen::Game
                if self
                    .remote
                    .as_ref()
                    .is_some_and(|s| s.inventory.window.is_some()) =>
            {
                "inventory"
            }
            // The pointer is free without a screen: the window lost the keyboard, or an
            // overlay such as the recipe viewer has it.
            Screen::Game => "released",
            Screen::Chat => "chat",
            Screen::Pause => "pause",
            Screen::Death | Screen::Respawning => "death",
            Screen::Sleep => "sleep",
            Screen::Sign => "sign",
            Screen::Mod => "mod",
            _ => "menu",
        })
    }

    fn mod_view(&self, camera: Option<&Camera>) -> mod_events::HostView {
        let window = self.window.as_ref().map_or((0, 0), |window| {
            let size = window.inner_size();
            (size.width, size.height)
        });
        let pose = self.camera.network_pose();
        let held = self.gui.options.movement_keys(&self.keys);
        let control = |key| self.captured && held.contains(&key);
        let (gui_scale, gui) = hud::gui_size(window);
        let singleplayer =
            self.local_server.is_some() || self.remote.as_ref().is_some_and(|s| s.is_local());
        mod_events::HostView {
            now: 0.,
            username: self.options.username.clone(),
            window,
            gui,
            gui_scale,
            cursor: (self.cursor[0] / gui_scale, self.cursor[1] / gui_scale),
            screen: self.mod_screen(),
            debug_shown: self.show_performance,
            in_world: self.remote.is_some(),
            singleplayer,
            server: self.options.server.clone().unwrap_or_default(),
            world: if singleplayer {
                self.playing_world.clone()
            } else {
                String::new()
            },
            camera: camera.map(|camera| mod_events::CameraView {
                matrix: camera.relative_matrix(window.0 as f32 / window.1.max(1) as f32),
                eye: camera.precise_position(),
            }),
            entities: if self.mods.wants_entities() {
                self.mod_entities()
            } else {
                Vec::new()
            },
            taken: Vec::new(),
            mod_keys: Vec::new(),
            player: mod_events::PlayerView {
                position: self.player.feet.to_array(),
                yaw: pose.yaw,
                pitch: pose.pitch,
                velocity: self.player.velocity.to_array(),
                on_ground: self.player.on_ground,
                health: self.remote.as_ref().map_or(0, |s| s.health),
                dimension: self.remote.as_ref().map_or(0, |s| s.dimension),
                sneaking: self.sneaking(),
            },
            // In the order of `mod_events::CONTROLS`.
            controls: [
                control(KeyCode::KeyW),
                control(KeyCode::KeyS),
                control(KeyCode::KeyA),
                control(KeyCode::KeyD),
                control(KeyCode::Space),
                self.sneak_input(),
            ],
            keys: if self.captured {
                self.keys.iter().copied().collect()
            } else {
                Vec::new()
            },
            glyph_widths: self.atlas.ui.glyph_widths,
        }
    }

    /// The other entities, as a mod reads them.
    fn mod_entities(&self) -> Vec<mod_events::EntityView> {
        use crate::entities::Kind;
        let Some(session) = &self.remote else {
            return Vec::new();
        };
        let now = Instant::now();
        session
            .entities
            .tracked
            .iter()
            .filter(|(id, _)| **id != 0 && Some(**id) != session.entities.own_id)
            .map(|(id, entity)| {
                let (feet, yaw) = entity.transform(now);
                let (kind, name) = match &entity.kind {
                    Kind::Player(name) => ("player", name.clone()),
                    // EntityAnimal: pig, sheep, cow, chicken and wolf.
                    Kind::Mob(90..=93 | 95) => ("animal", String::new()),
                    Kind::Mob(94) => ("squid", String::new()),
                    Kind::Mob(55) => ("slime", String::new()),
                    Kind::Mob(_) => ("mob", String::new()),
                    Kind::Item { .. } => ("item", String::new()),
                    Kind::Painting { .. } => ("painting", String::new()),
                    Kind::Object { .. } => ("object", String::new()),
                };
                mod_events::EntityView {
                    id: *id,
                    kind,
                    species: match entity.kind {
                        Kind::Mob(species) => species,
                        _ => 0,
                    },
                    name,
                    position: feet.to_array(),
                    yaw: yaw.to_degrees(),
                }
            })
            .collect()
    }

    /// Whether the game's own minimap is the one in use: not while a mod stands in for it.
    pub(super) fn native_minimap(&self) -> bool {
        !self.mods.replaces("minimap")
    }

    /// Before the player's tick: the mods' timers, the session's events and the ticks owed.
    pub(super) fn update_mods(&mut self, paused: bool) {
        let chat = self
            .remote
            .as_mut()
            .map(|session| std::mem::take(&mut session.mod_chat))
            .unwrap_or_default();
        // With no mods installed the game does nothing more for them.
        if self.mods.idle() {
            return;
        }
        if self.remote.is_none() {
            // The world is gone, and the maps being drawn of it with it.
            for texture in self.mod_draw.maps.cancel() {
                self.mods.map_drawn(texture, None);
            }
        }
        self.sync_mod_screen();
        let view = self.mod_view(None);
        let taken = taken_keys(&self.gui.options);
        self.mods.set_freed_keys(freed_keys(&self.gui.options));
        self.mods.update(view, paused, chat, &taken);
        self.apply_mods();
        self.sync_mod_screen();
    }

    /// A frame: the mods' `frame` event, their HUD layers where the game's HUD shows, and
    /// the open screen; then their textures go to the renderer. `camera` is the one the
    /// frame is drawn from.
    pub(super) fn mods_frame(&mut self, camera: &Camera, seconds: f64) {
        if !self.mods.idle() {
            self.sync_mod_screen();
            let hud = self.hud_visible
                && self.remote.is_some()
                && self.gui.shows_world()
                && self.emote_editor.is_none();
            let view = self.mod_view(Some(camera));
            self.mods.frame(Some(view), seconds, hud);
            self.apply_mods();
            self.sync_mod_screen();
        }
        // A mod that stopped leaves textures to forget, even if it was the last one. New
        // textures come before the maps' pictures: a map starts out clear.
        let (uploads, dropped) = self.mods.take_textures();
        if let Some(renderer) = &mut self.renderer {
            for upload in uploads {
                renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
            }
            for id in dropped {
                renderer.drop_mod_texture(id);
            }
        }
        if !self.mods.idle() {
            for picture in self.mod_draw.maps.finished() {
                let drawn = !picture.rgba.is_empty();
                // A mod that stopped meanwhile has no use for the picture.
                if self
                    .mods
                    .map_drawn(picture.texture, drawn.then_some(picture.center))
                    && drawn
                    && let Some(renderer) = &mut self.renderer
                {
                    renderer.upload_mod_texture(
                        picture.texture,
                        picture.side,
                        picture.side,
                        &picture.rgba,
                    );
                }
            }
        }
        self.mods
            .compose(&mut self.mod_draw.hud, &mut self.mod_draw.screen);
    }

    /// Hands the renderer what the mods drew this frame. `split` is how much of the UI's
    /// mesh, in indices, their HUD layers are drawn over: the game's HUD and chat.
    pub(super) fn draw_mods(&mut self, split: u32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.replace_mod_draw(&self.mod_draw.hud, &self.mod_draw.screen, split);
        }
    }

    /// Keeps the game's screen and the mods' in step: a screen a mod opened is shown, one
    /// it closed gives way to the game, and one the game replaced is closed for the mod.
    fn sync_mod_screen(&mut self) {
        let wanted = self.mods.screen_open();
        let showing = self.gui.screen == gui::Screen::Mod;
        if self.mod_draw.shown && !showing {
            // The game put another screen in its place, or left the world.
            self.mod_draw.shown = false;
            if wanted {
                self.mods.close_screen("game");
                self.apply_mods();
            }
            return;
        }
        if wanted && !showing {
            if self.gui.screen == gui::Screen::Game && self.remote.is_some() {
                self.gui.screen = gui::Screen::Mod;
                self.mod_draw.shown = true;
                self.capture(false);
            } else {
                self.mods.close_screen("game");
                self.apply_mods();
            }
        } else if !wanted && showing {
            self.gui.screen = gui::Screen::Game;
            self.mod_draw.shown = false;
            self.capture(true);
        }
    }

    /// The pointer, in the GUI units a mod's screen is told of it in.
    fn mod_pointer(&self) -> (f32, f32) {
        let size = self.window.as_ref().map_or((0, 0), |window| {
            let size = window.inner_size();
            (size.width, size.height)
        });
        let scale = hud::gui_size(size).0;
        (self.cursor[0] / scale, self.cursor[1] / scale)
    }

    /// A mouse button over a mod's screen: 0 the left, 1 the right, 2 the middle.
    pub(super) fn mod_screen_button(&mut self, button: u8, pressed: bool) {
        let pointer = if pressed {
            mod_api::Pointer::Pressed(button)
        } else {
            mod_api::Pointer::Released(button)
        };
        self.mods.screen_pointer(pointer, self.mod_pointer());
        self.apply_mods();
        self.sync_mod_screen();
    }

    pub(super) fn mod_screen_wheel(&mut self, notches: f32) {
        self.mods
            .screen_pointer(mod_api::Pointer::Scrolled(notches), self.mod_pointer());
        self.apply_mods();
        self.sync_mod_screen();
    }

    /// A key pressed or repeating while a mod's screen is open.
    pub(super) fn mod_screen_key(&mut self, key: KeyCode, text: Option<&str>) {
        let shift =
            self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
        self.mods.screen_key(key, text, shift);
        self.apply_mods();
        self.sync_mod_screen();
    }

    /// A key pressed while the player has control: the mods bound to it hear of it.
    pub(super) fn mods_key(&mut self, key: KeyCode) {
        if self.mods.key_pressed(key) {
            self.apply_mods();
        }
    }

    /// What a mod holds the sneak control at, if one does.
    pub(super) fn mod_sneak(&self) -> Option<bool> {
        self.mods.sneak_override()
    }

    /// The title screen's Mods button: the folder is read again, so the list is as it is now.
    pub(super) fn open_mods_screen(&mut self) {
        self.mods.rescan();
        self.gui.list = Default::default();
        // Nothing is ticked when the screen opens.
        self.gui.mods.clear();
        self.gui.mods_notice = if self.mods.active() {
            String::new()
        } else {
            "Mods are off in this run.".into()
        };
        self.sync_mods_screen();
        self.gui.screen = gui::Screen::Mods;
        self.last_pack_scan = Instant::now();
    }

    /// While the Mods screen is open: mods added to the folder or taken from it, and what
    /// has become of the ones running.
    pub(super) fn refresh_mods_screen(&mut self) {
        self.mods.rescan();
        self.sync_mods_screen();
    }

    /// The Mods screen's rows from the host's, with the same mods still ticked.
    fn sync_mods_screen(&mut self) {
        let ticked: Vec<String> = self
            .gui
            .mods
            .iter()
            .filter(|row| row.checked)
            .map(|row| row.id.clone())
            .collect();
        self.gui.mods = self
            .mods
            .rows()
            .into_iter()
            .map(|row| {
                let from = match row.source {
                    mod_host::Source::Local => row.id.clone(),
                    mod_host::Source::Dev => format!("{} (--mod-dev)", row.id),
                };
                let (detail, usable, failed) = match &row.status {
                    mod_host::Status::Enabled | mod_host::Status::Disabled => (from, true, false),
                    mod_host::Status::Faulted(reason) => (format!("Stopped: {reason}"), true, true),
                    mod_host::Status::Rejected(reason) => {
                        (format!("Not loaded: {reason}"), false, true)
                    }
                };
                menus::ModRow {
                    on: row.status == mod_host::Status::Enabled,
                    usable,
                    failed,
                    checked: usable && ticked.contains(&row.id),
                    detail,
                    id: row.id,
                    name: row.name,
                    version: row.version,
                    description: row.description,
                }
            })
            .collect();
    }

    /// The Mods screen's Enable or Disable: every ticked mod that is not already so is
    /// switched, and the choices kept. The boxes stay ticked, to switch them back.
    pub(super) fn switch_checked_mods(&mut self, enable: bool) {
        let ids: Vec<String> = self
            .gui
            .mods
            .iter()
            .filter(|row| row.usable && row.checked && row.on != enable)
            .map(|row| row.id.clone())
            .collect();
        let mut problems = Vec::new();
        for id in ids {
            if let Err(problem) = self.mods.set_enabled(&id, enable) {
                problems.push(problem);
            }
        }
        self.gui.mods_notice = problems.join(" ");
        self.sync_mods_screen();
    }

    /// Shows the folder mods are put in, making it first if it is not there.
    pub(super) fn open_mods_folder(&mut self) -> Result<()> {
        let path = if self.mods.active() {
            self.mods.folder()
        } else {
            settings::root().join("mods").join("local")
        };
        std::fs::create_dir_all(&path)?;
        super::menu::open_folder(&path)
    }

    /// `/mods ...` typed in chat: answered here, and true so that it is sent nowhere.
    pub(super) fn mods_command(&mut self, line: &str) -> bool {
        let Some(lines) = self.mods.command(line) else {
            return false;
        };
        self.show_mod_lines(lines);
        self.apply_mods();
        true
    }

    fn show_mod_lines(&mut self, lines: Vec<String>) {
        let Some(session) = &mut self.remote else {
            return;
        };
        for line in lines {
            session.chat.push_back((line, Instant::now()));
        }
        while session.chat.len() > 100 {
            session.chat.pop_front();
        }
    }

    /// The one place the mods' requests reach the game: lines for the player's chat, and
    /// lines to send as the player.
    fn apply_mods(&mut self) {
        for request in self.mods.take_map_requests() {
            match &self.remote {
                Some(session) => self
                    .mod_draw
                    .maps
                    .start(&session.terrain, session.seed, request),
                None => {
                    self.mods.map_drawn(request.texture, None);
                }
            }
        }
        // Outside a world there is no chat to show them in: they wait for one.
        if self.remote.is_none() {
            return;
        }
        let lines = self.mods.take_chat();
        if !lines.is_empty() {
            self.show_mod_lines(lines);
        }
        for line in self.mods.take_sends() {
            if self.remote.as_ref().is_some_and(|s| s.is_local()) {
                // Singleplayer's chat is SinglePlayerCommands'.
                self.run_command(&line);
            } else if let Some(session) = &self.remote
                && let Err(error) = session.say(&line)
            {
                eprintln!("A mod's chat line was not sent: {error:#}");
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl App {
    pub(super) fn update_mods(&mut self, _paused: bool) {}
    pub(super) fn mods_frame(&mut self, _camera: &Camera, _seconds: f64) {}
    pub(super) fn draw_mods(&mut self, _split: u32) {}
    pub(super) fn native_minimap(&self) -> bool {
        true
    }
    pub(super) fn mod_screen_button(&mut self, _button: u8, _pressed: bool) {}
    pub(super) fn mod_screen_wheel(&mut self, _notches: f32) {}
    pub(super) fn mod_screen_key(&mut self, _key: KeyCode, _text: Option<&str>) {}
    pub(super) fn mods_key(&mut self, _key: KeyCode) {}
    pub(super) fn mod_sneak(&self) -> Option<bool> {
        None
    }
    pub(super) fn mods_command(&mut self, _line: &str) -> bool {
        false
    }
    pub(super) fn open_mods_screen(&mut self) {}
    pub(super) fn refresh_mods_screen(&mut self) {}
    pub(super) fn switch_checked_mods(&mut self, _enable: bool) {}
    pub(super) fn open_mods_folder(&mut self) -> Result<()> {
        Ok(())
    }
}
