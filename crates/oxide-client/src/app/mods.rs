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
            _ => "menu",
        })
    }

    fn mod_view(&self) -> mod_events::HostView {
        let window = self.window.as_ref().map_or((0, 0), |window| {
            let size = window.inner_size();
            (size.width, size.height)
        });
        let pose = self.camera.network_pose();
        let held = self.gui.options.movement_keys(&self.keys);
        let control = |key| self.captured && held.contains(&key);
        mod_events::HostView {
            now: 0.,
            username: self.options.username.clone(),
            window,
            gui: hud::gui_size(window).1,
            screen: self.mod_screen(),
            in_world: self.remote.is_some(),
            singleplayer: self.local_server.is_some()
                || self.remote.as_ref().is_some_and(|s| s.is_local()),
            server: self.options.server.clone().unwrap_or_default(),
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
        let view = self.mod_view();
        let taken = taken_keys(&self.gui.options);
        self.mods.update(view, paused, chat, &taken);
        self.apply_mods();
    }

    /// A frame: the mods' `frame` event and their HUD layers, where the game's HUD shows.
    pub(super) fn mods_frame(&mut self, seconds: f64) {
        if self.mods.idle() {
            return;
        }
        let hud = self.hud_visible
            && self.remote.is_some()
            && self.gui.shows_world()
            && self.emote_editor.is_none();
        self.mods.frame(seconds, hud);
        self.apply_mods();
    }

    /// What the mods drew this frame, as part of the UI's mesh.
    pub(super) fn mods_hud_mesh(&self, size: (u32, u32)) -> Option<Mesh> {
        if !self.mods.drew() {
            return None;
        }
        let mut builder = hud::Builder {
            mesh: Mesh::default(),
            scale: hud::gui_size(size).0,
            glyph_widths: &self.atlas.ui.glyph_widths,
        };
        self.mods.append_hud(&mut builder);
        Some(builder.mesh)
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
    pub(super) fn mods_frame(&mut self, _seconds: f64) {}
    pub(super) fn mods_hud_mesh(&self, _size: (u32, u32)) -> Option<Mesh> {
        None
    }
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
