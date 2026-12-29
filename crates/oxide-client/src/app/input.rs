//! Mouse and keyboard input, as winit reports it.

use super::*;

impl App {
    pub(super) fn left_pressed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gui.screen == gui::Screen::EmoteEditor {
            self.emote_editor_button(false, true);
            return;
        }
        if self.gui.screen == gui::Screen::Mod {
            self.mod_screen_button(0, true);
            return;
        }
        if self.gui.screen != gui::Screen::Game {
            let size = self.window_size;
            // GuiControlsHMI.mouseClicked: a click off the waiting key's button lets it go.
            if self.gui.screen == gui::Screen::ItemsControls {
                self.gui.item_binding = None;
            }
            match self.gui.click_chat_link(self.cursor, size) {
                Some(gui::ChatLink::Web) => {
                    if !self.gui.options.chat_link_prompt {
                        self.menu_action(gui::Action::OpenChatLink, event_loop);
                    }
                    return;
                }
                Some(gui::ChatLink::Screenshots) => {
                    if let Err(e) = menu::open_folder(&settings::root().join("screenshots")) {
                        eprintln!("Could not open the screenshots folder: {e:#}");
                    }
                    return;
                }
                None => {}
            }
            if let Some(a) = self.gui.click(self.cursor, size) {
                // A volume slider clicks as it is let go of.
                if self.gui.held_volume().is_none() {
                    self.effects.ui_click();
                }
                self.menu_action(a, event_loop);
            }
            return;
        }
        if self.creative_screen_active() {
            self.creative_press(0);
        } else if self.item_browser_active() {
            self.item_press(0);
        } else if self.emote_wheel.open {
            self.emote_wheel_button(true);
        } else if self.captured {
            self.attacking = true;
            if self.hand.left_click(self.target.is_none()) {
                self.swing_arm();
            }
            self.interaction.press_attack();
            if let Err(error) = self.update_interactions() {
                eprintln!("Attack input failed: {error:#}");
            }
        } else {
            self.capture(true);
        }
    }

    pub(super) fn left_released(&mut self) {
        if self.gui.screen == gui::Screen::EmoteEditor {
            self.emote_editor_button(false, false);
            return;
        }
        if self.gui.screen == gui::Screen::Mod {
            self.mod_screen_button(0, false);
            return;
        }
        if self.emote_wheel.open {
            self.emote_wheel_button(false);
        }
        self.attacking = false;
        self.gui.release_server_scroll();
        self.gui.release();
        if self.captured
            && let Err(error) = self.update_interactions()
        {
            eprintln!("Attack release failed: {error:#}");
        }
        let volume = self.gui.held_volume();
        if self.gui.release_slider() {
            self.persist_options();
        }
        if let Some(category) = volume {
            self.effects.volume_click(category);
        }
        if let Some(s) = &mut self.remote {
            s.inventory.pointer_up(0);
            if let Err(e) = s.send_inventory_clicks() {
                eprintln!("Container click failed: {e:#}");
            }
        }
        self.creative_release();
        if self.gui.screen == gui::Screen::Game && self.remote.is_some() {
            self.item_release(0);
        }
    }

    pub(super) fn cursor_moved(&mut self, position: winit::dpi::PhysicalPosition<f64>) {
        self.cursor = [position.x as f32, position.y as f32];
        if self.gui.screen == gui::Screen::EmoteEditor {
            self.emote_editor_moved();
            return;
        }
        // A mod's screen reads the pointer when it draws.
        if self.gui.screen == gui::Screen::Mod {
            return;
        }
        let size = self.window_size;
        self.gui.drag_server_list(self.cursor, size);
        self.gui.drag(self.cursor, size);
        let lighting = (self.gui.options.fancy, self.gui.options.smooth_lighting);
        if self.gui.drag_slider(self.cursor, size) {
            self.apply_options(
                lighting != (self.gui.options.fancy, self.gui.options.smooth_lighting),
            );
        }
        if self.creative_screen_active() {
            self.creative_moved();
        } else if self.item_browser_active() {
            self.item_moved();
        }
        // The recipe viewer covers its container.
        if let Some(s) = &mut self.remote
            && let Some(w) = &s.inventory.window
            && self.items.viewer.is_none()
        {
            let slot = hud::window_slot(w, self.cursor, size);
            s.inventory.pointer_move(slot);
            if let Err(e) = s.send_inventory_clicks() {
                eprintln!("Container click failed: {e:#}");
            }
        }
    }

    pub(super) fn right_button(&mut self, state: ElementState) {
        if self.gui.screen == gui::Screen::EmoteEditor {
            self.emote_editor_button(true, state == ElementState::Pressed);
            return;
        }
        if self.gui.screen == gui::Screen::Mod {
            self.mod_screen_button(1, state == ElementState::Pressed);
            return;
        }
        // A right click on the open wheel edits the emote under the pointer, or starts a new
        // one where there is none.
        if self.emote_wheel.open {
            if self.emote_wheel.organizing() {
                return;
            }
            // The editor is a developer's tool: only debug builds open it.
            if cfg!(debug_assertions) && state == ElementState::Pressed {
                let clip = self
                    .emote_wheel
                    .selected(&self.emote_layout)
                    .and_then(|id| self.emotes.find(id).cloned());
                self.open_emote_editor(clip);
            }
            return;
        }
        if state == ElementState::Released {
            if let Some(s) = &mut self.remote {
                s.inventory.pointer_up(1);
                if let Err(e) = s.send_inventory_clicks() {
                    eprintln!("Container click failed: {e:#}");
                }
            }
            self.using_item = false;
        } else if state == ElementState::Pressed && self.creative_screen_active() {
            self.creative_press(1);
        } else if state == ElementState::Pressed && self.item_browser_active() {
            self.item_press(1);
        } else {
            self.using_item = state == ElementState::Pressed && self.captured;
            if self.using_item {
                self.interaction.press_use();
                if let Err(error) = self.update_interactions() {
                    eprintln!("Use input failed: {error:#}");
                }
            }
        }
    }

    /// Turns the view by the mouse's pixels, or by a controller's stick counted in them.
    pub(super) fn turn_view(&mut self, dx: f64, dy: f64) {
        // The open emote wheel takes the mouse: it steers the pointer, not the view.
        if self.emote_wheel.open {
            if self.window.is_some() {
                let scale = hud::gui_size(self.window_size).0;
                self.emote_wheel.moved(dx, dy, scale);
            }
            return;
        }
        let zoom = self.zoom_held();
        let factor = self.gui.options.mouse_factor()
            * if zoom {
                self.camera.zoom_mouse_factor()
            } else {
                1.
            };
        let x = dx * factor;
        let y = dy * factor * self.gui.options.look_direction(self.viewed());
        if zoom && self.gui.options.smooth_zoom {
            self.zoom_mouse.push(glam::DVec2::new(x, y));
        } else {
            self.look(x, y);
        }
    }

    pub(super) fn mouse_wheel(&mut self, delta: MouseScrollDelta) {
        let delta = upright_wheel(delta, self.shift_held());
        if self.emote_wheel.open {
            self.emote_wheel
                .wheel_input(delta, &self.emote_layout, Instant::now());
            return;
        }
        match self.gui.screen {
            gui::Screen::EmoteEditor => self.emote_editor_wheel(wheel_notches(delta)),
            gui::Screen::Mod => self.mod_screen_wheel(wheel_notches(delta)),
            gui::Screen::Multiplayer => self.scroll_server_list(delta),
            gui::Screen::Singleplayer
            | gui::Screen::TexturePacks
            | gui::Screen::Language
            | gui::Screen::Mods
            | gui::Screen::ModCatalog
            | gui::Screen::Dogs
            | gui::Screen::HostGame
            | gui::Screen::ModConsent
            | gui::Screen::Statistics => self.scroll_list(delta),
            gui::Screen::Chat | gui::Screen::Sleep => self.scroll_chat(delta),
            _ if self.creative_screen_active() => self.creative_wheel(delta),
            _ if self.item_browser_active() => self.item_wheel(delta),
            _ if self.captured => self.scroll_hotbar(delta),
            _ => {}
        }
    }

    fn scroll_server_list(&mut self, delta: MouseScrollDelta) {
        let amount = wheel_notches(delta);
        let size = self.window_size;
        if self
            .gui
            .scroll_server_players(self.cursor, size, amount, &self.atlas.ui.glyph_widths)
        {
            return;
        }
        let steps = amount.abs().round().max(1.) as isize;
        if amount != 0. {
            self.gui
                .scroll_servers(if amount > 0. { -steps } else { steps }, size);
        }
    }

    fn scroll_list(&mut self, delta: MouseScrollDelta) {
        let amount = wheel_notches(delta);
        let size = self.window_size;
        self.gui.wheel(amount, size);
    }

    fn scroll_chat(&mut self, delta: MouseScrollDelta) {
        let amount = wheel_notches(delta);
        if self.gui.pending_link.is_none() && amount != 0. {
            let steps = (amount.abs() * 3.).ceil() as usize;
            self.gui.scroll_chat(if amount > 0. {
                steps as i32
            } else {
                -(steps as i32)
            });
        }
    }

    /// In the game the wheel changes the hotbar slot, or the flight speed while its key is held.
    fn scroll_hotbar(&mut self, delta: MouseScrollDelta) {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y),
            MouseScrollDelta::PixelDelta(pos) => pos.y / 40.,
        };
        let steps = self.wheel.trunc() as i32;
        self.wheel -= f64::from(steps);
        if self.zoom_held() {
            if steps != 0 {
                self.camera.scroll_zoom(steps);
            }
            return;
        }
        if steps != 0
            && self
                .keys
                .contains(&self.gui.options.bindings[settings::FLIGHT_SPEED_BINDING])
        {
            self.gui.options.adjust_flight_speed(steps > 0);
            self.persist_options();
            if self.flight.active {
                return;
            }
        }
        if steps != 0 {
            let inventory = self
                .remote
                .as_ref()
                .map_or(&self.offline_inventory, |s| &s.inventory);
            self.select_slot(inventory.scrolled_slot(steps));
        }
    }

    pub(super) fn key_event(
        &mut self,
        event: winit::event::KeyEvent,
        event_loop: &ActiveEventLoop,
    ) {
        let PhysicalKey::Code(key) = event.physical_key else {
            return;
        };
        if self.emote_wheel.open && self.captured && self.gui.screen == gui::Screen::Game {
            if event.state == ElementState::Released {
                self.keys.remove(&key);
            }
            if self.emote_wheel.organizing() {
                if event.state == ElementState::Pressed && !event.repeat {
                    let conflict = self.emote_external_key_conflict(key);
                    if self.emote_wheel.organizer_key(
                        key,
                        &self.emote_layout,
                        &mut self.gui.options,
                        conflict,
                    ) {
                        self.persist_options();
                    }
                }
                return;
            }
            if event.state == ElementState::Pressed
                && matches!(
                    key,
                    KeyCode::ArrowLeft
                        | KeyCode::ArrowRight
                        | KeyCode::PageUp
                        | KeyCode::PageDown
                        | KeyCode::Escape
                        | KeyCode::Enter
                )
            {
                if !event.repeat {
                    match key {
                        KeyCode::ArrowLeft | KeyCode::PageUp => {
                            self.emote_wheel.scroll(1, &self.emote_layout)
                        }
                        KeyCode::ArrowRight | KeyCode::PageDown => {
                            self.emote_wheel.scroll(-1, &self.emote_layout)
                        }
                        KeyCode::Enter => {
                            self.emote_wheel.organize();
                            self.keys.clear();
                            self.attacking = false;
                            self.using_item = false;
                        }
                        _ => {
                            self.emote_wheel.close();
                            self.keys
                                .remove(&self.gui.options.bindings[settings::EMOTE_BINDING]);
                        }
                    }
                }
                return;
            }
        }
        if key == self.gui.options.bindings[settings::ZOOM_BINDING] && !event.repeat {
            // A partial trackpad notch belongs to the mode it started in.
            self.wheel = 0.;
            if event.state == ElementState::Released {
                self.reset_zoom();
            }
        }
        if key == self.gui.options.bindings[settings::EMOTE_BINDING]
            && event.state == ElementState::Released
        {
            self.release_emote_wheel();
        }
        if matches!(
            key,
            KeyCode::ControlLeft | KeyCode::ControlRight | KeyCode::ShiftLeft | KeyCode::ShiftRight
        ) {
            if event.state == ElementState::Pressed {
                self.keys.insert(key);
            } else {
                self.keys.remove(&key);
            }
        }
        // A screenshot is taken of a menu too, unless the key would type there or is being
        // chosen for something.
        let choosing = self.gui.pending_binding.is_some()
            || self.gui.pending_mod_key.is_some()
            || self.gui.item_binding.is_some();
        let screenshot = !choosing
            && settings::function_key(key)
            && key == self.gui.options.bindings[settings::SCREENSHOT_BINDING];
        if self.gui.screen != gui::Screen::Game && !screenshot {
            if event.repeat
                && self.gui.screen == gui::Screen::MinimapSettings
                && self.gui.options.command_key(key) == Some(KeyCode::KeyM)
            {
                return;
            }
            if event.state == ElementState::Pressed {
                self.menu_key(key, event.text.as_deref(), event_loop);
            }
            return;
        }
        if event.state == ElementState::Pressed {
            // Direct emotes only listen in unobstructed gameplay, never in text fields or
            // while choosing a wheel slot. Holding the shortcut does not replay the clip.
            if self.captured
                && !self.emote_wheel.open
                && !self.options.entity_preview
                && !self.creative_screen_active()
                && !self.item_browser_active()
                && let Some(id) = self.gui.options.emote_for_key(key).map(str::to_owned)
                && self.emote_external_key_conflict(key).is_none()
                && let Some(clip) = self.emotes.find(&id).cloned()
            {
                if !event.repeat {
                    self.play_emote(clip);
                }
                return;
            }
            // A mod's own key, pressed while the player has control.
            if !event.repeat && self.captured {
                self.mods_key(key);
            }
            if self.game_press(key, event.text.as_deref(), event.repeat, event_loop) {
                return;
            }
            if self.captured || key == KeyCode::ShiftLeft {
                self.keys.insert(key);
            }
        } else {
            self.keys.remove(&key);
        }
    }

    /// A key pressed with no menu open; true when HowManyItems kept it from the game.
    pub(super) fn game_press(
        &mut self,
        key: KeyCode,
        text: Option<&str>,
        repeat: bool,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        // HowManyItems over a container or its viewer: the search box, its keys, then
        // the game's.
        if self.creative_screen_active() {
            if self.creative_key(key, text) {
                return true;
            }
        } else if self.item_browser_active() {
            if self.item_key(key, text, repeat) {
                return true;
            }
        } else if !repeat && self.item_show_all(key) {
            return true;
        }
        let free = self.commands_listen();
        if !repeat && let Some(command_key) = self.gui.options.command_key(key) {
            self.game_key(command_key, event_loop);
        }
        if free && !repeat {
            self.command_key(key);
        }
        false
    }

    /// A key pressed in the game, by the command it is bound to.
    pub(super) fn game_key(&mut self, command_key: KeyCode, event_loop: &ActiveEventLoop) {
        match command_key {
            KeyCode::Digit1
            | KeyCode::Digit2
            | KeyCode::Digit3
            | KeyCode::Digit4
            | KeyCode::Digit5
            | KeyCode::Digit6
            | KeyCode::Digit7
            | KeyCode::Digit8
            | KeyCode::Digit9
                if self.captured =>
            {
                let slots = &settings::CONTROLS[settings::HOTBAR_BINDINGS];
                if let Some(slot) = slots.iter().position(|&(_, k)| k == command_key) {
                    self.select_slot(slot as u8);
                }
            }
            // Over a container they trade the slot under the pointer with the hotbar's, as in
            // later releases. The Creative inventory has taken them already (`creative_key`).
            KeyCode::Digit1
            | KeyCode::Digit2
            | KeyCode::Digit3
            | KeyCode::Digit4
            | KeyCode::Digit5
            | KeyCode::Digit6
            | KeyCode::Digit7
            | KeyCode::Digit8
            | KeyCode::Digit9
                if self.item_browser_active() && self.items.viewer.is_none() =>
            {
                let slots = &settings::CONTROLS[settings::HOTBAR_BINDINGS];
                let size = self.window_size;
                if let Some(hotbar) = slots.iter().position(|&(_, k)| k == command_key)
                    && let Some(s) = &mut self.remote
                    && let Some(w) = &s.inventory.window
                {
                    let slot = hud::window_slot(w, self.cursor, size);
                    s.inventory.hotbar_key(slot, hotbar as u8);
                    if let Err(e) = s.send_inventory_clicks() {
                        eprintln!("Container click failed: {e:#}");
                    }
                }
            }
            KeyCode::KeyE => {
                if let Some(s) = &mut self.remote {
                    if s.inventory.window.is_some() {
                        let _ = s.close_window();
                        self.capture(true);
                    } else {
                        self.statistics.unlock(0);
                        // EntityPlayerSP.onLivingUpdate shuts it again within
                        // the tick in a portal, before a frame shows it.
                        if !self.player.in_portal() {
                            s.inventory.open_player();
                            // A Creative world's inventory is release 1.6.4's item list.
                            let creative = s.creative();
                            if creative {
                                self.show_creative_screen();
                            }
                            self.capture(false);
                        }
                    }
                }
            }
            KeyCode::KeyQ if self.captured => {
                if let Some(s) = &mut self.remote
                    && s.drop_item().unwrap_or(false)
                {
                    self.statistics.add(2011, 1);
                }
            }
            // Minecraft.runTick opens chat in multiplayer; SinglePlayerCommands opens it in
            // singleplayer too (PlayerHelper.handleKeyPress).
            KeyCode::KeyT | KeyCode::Slash if self.captured => {
                self.gui.open_chat(command_key == KeyCode::Slash);
                self.capture(false);
            }
            #[cfg(not(target_arch = "wasm32"))]
            KeyCode::KeyN if self.captured => self.toggle_mic_mute(),
            KeyCode::F1 => self.hud_visible = !self.hud_visible,
            // Shift+F3 (an Oxide addition) adds the profiler breakdown to F3.
            KeyCode::F3
                if self.gui.options.debug_performance
                    && (self.keys.contains(&KeyCode::ShiftLeft)
                        || self.keys.contains(&KeyCode::ShiftRight)) =>
            {
                self.hud.debug.detailed = !self.hud.debug.detailed;
                self.show_performance |= self.hud.debug.detailed;
            }
            KeyCode::F3 => self.show_performance = !self.show_performance,
            // Out of the 360 camera too, to the view after the one it was turned on from.
            KeyCode::F5 => {
                self.orbit = None;
                self.perspective = self.perspective.next();
            }
            KeyCode::F6 => self.toggle_orbit(),
            KeyCode::Escape => {
                let container = self
                    .remote
                    .as_ref()
                    .is_some_and(|s| s.inventory.window.is_some());
                if let Some(s) = &mut self.remote {
                    let _ = s.close_window();
                    let _ = s.wake();
                }
                if container {
                    self.capture(true);
                } else {
                    self.gui
                        .pause(self.remote.as_ref().is_some_and(|s| s.is_local()));
                    self.capture(false);
                }
            }
            KeyCode::KeyF => {
                self.menu_action(
                    gui::Action::Change(settings::Setting::RenderDistance),
                    event_loop,
                );
            }
            // The minimap's keys are a mod's while one stands in for it.
            KeyCode::KeyM | KeyCode::KeyZ | KeyCode::KeyX | KeyCode::KeyC
                if !self.native_minimap() => {}
            KeyCode::KeyM => {
                self.menu_action(gui::Action::MinimapSettings, event_loop);
            }
            KeyCode::KeyZ if self.gui.options.minimap => {
                self.menu_action(gui::Action::Change(settings::Setting::MapZoom), event_loop);
            }
            KeyCode::KeyX if self.gui.options.minimap => self.minimap.toggle_large(),
            KeyCode::KeyC if self.gui.options.minimap => {
                self.menu_action(gui::Action::AddWaypoint, event_loop)
            }
            KeyCode::F11 => {
                self.menu_action(
                    gui::Action::Change(settings::Setting::Fullscreen),
                    event_loop,
                );
            }
            KeyCode::KeyR if self.captured && self.remote.is_some() => self.flight.toggle(),
            KeyCode::F2 => self.screenshot(),
            _ => {}
        }
    }

    fn screenshot(&mut self) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let name = format!("oxide-{time}.png");
        let path = settings::root().join("screenshots").join(&name);
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        let view = self.emote_view(terrain);
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        // ScreenShotHelper.saveScreenshot's chat line, added after the capture so it isn't in it.
        let line = match renderer.snapshot(&view, &path) {
            Ok(()) => {
                self.gui.screenshots.push(name.clone());
                format!("{}{name}", gui::SCREENSHOT_SAVED)
            }
            Err(error) => {
                eprintln!("Screenshot failed: {error:#}");
                format!("Failed to save: {error}")
            }
        };
        if let Some(session) = &mut self.remote {
            session.chat.push_back((line, Instant::now()));
            while session.chat.len() > 100 {
                session.chat.pop_front();
            }
        }
    }
}

/// The wheel as it was turned. macOS makes a mouse's wheel scroll sideways while Shift is held,
/// which is Sneak's key too: the turn is all in `x` then, with the sign it would have in `y`.
fn upright_wheel(delta: MouseScrollDelta, shift: bool) -> MouseScrollDelta {
    match delta {
        MouseScrollDelta::LineDelta(x, 0.) if shift => MouseScrollDelta::LineDelta(0., x),
        MouseScrollDelta::PixelDelta(p) if shift && p.y == 0. => {
            MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(0., p.x))
        }
        _ => delta,
    }
}

/// Wheel movement in notches; a trackpad's pixels count 40 to the notch.
fn wheel_notches(delta: MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.,
    }
}

#[cfg(test)]
mod tests;
