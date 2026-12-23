//! winit's events: window and device input, and the frame loop.

use super::*;

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.start(event_loop) {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // A failed startup drops the window, but X11 can still deliver its
        // queued events before the loop exits and reports the stored error.
        if self.window.is_none() {
            return;
        }
        // The redraw asked for has come, whether or not it is drawn: the next is asked anew.
        if matches!(event, WindowEvent::RedrawRequested) {
            self.redraw_requested = None;
        }
        if self.benchmark.is_some() && self.benchmark_window_event(&event, event_loop) {
            return;
        }
        // The browser reports touches apart from the mouse; either one hides the other's controls.
        #[cfg(target_arch = "wasm32")]
        match &event {
            WindowEvent::Touch(touch) => return self.touch_event(*touch, event_loop),
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. } => self.mouse_used(),
            _ => {}
        }
        match event {
            WindowEvent::CloseRequested => {
                self.leave_game(gui::Screen::Main);
                self.wait_for_save();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                self.window_size = (size.width, size.height);
                self.gui.cancel_sensitivity_drag();
                let was_drawable = self.drawable();
                self.surface_sized = size.width > 0 && size.height > 0;
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
                self.resume_redraw(was_drawable);
            }
            WindowEvent::Occluded(occluded) => {
                let was_drawable = self.drawable();
                self.occluded = occluded;
                self.resume_redraw(was_drawable);
            }
            WindowEvent::Focused(false) => {
                self.gui.release_server_scroll();
                self.gui.release();
                if self.gui.screen == gui::Screen::Game && self.captured {
                    self.gui
                        .pause(self.remote.as_ref().is_some_and(|s| s.is_local()));
                }
                self.capture(false);
                self.keys.clear();
                self.shift = false;
                if self.gui.release_slider() {
                    self.persist_options();
                }
                if let Some(s) = &mut self.remote {
                    s.inventory.cancel_pointer();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.left_pressed(event_loop),
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.left_released(),
            // The controller's own moves come back; the mouse's say so in device_event first.
            WindowEvent::CursorMoved { .. } if self.pad.used => {}
            WindowEvent::CursorMoved { position, .. } => self.cursor_moved(position),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => self.right_button(state),
            // Creative mode's middle button: a stack off its inventory's list, or in the
            // game the block looked at.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Middle,
                ..
            } => {
                if self.creative_screen_active() {
                    self.creative_press(2);
                } else if self.captured && self.gui.screen == gui::Screen::Game {
                    self.pick_block();
                }
            }
            // A file dropped on the emote editor is an animation to convert.
            WindowEvent::DroppedFile(path) if self.gui.screen == gui::Screen::EmoteEditor => {
                self.import_emote_file(&path);
            }
            // A jar dropped on Oxide Settings or on the Pets screen has the pets' textures.
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::DroppedFile(path)
                if matches!(
                    self.gui.screen,
                    gui::Screen::OxideSettings | gui::Screen::Pets
                ) =>
            {
                self.import_pet_textures(&path);
            }
            WindowEvent::DroppedFile(path) if self.gui.screen == gui::Screen::Singleplayer => {
                if let Err(error) = self.start_world_import(Some(path)) {
                    self.gui.settings_error = format!("Import failed: {error:#}");
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.mouse_wheel(delta),
            WindowEvent::KeyboardInput { event, .. } => self.key_event(event, event_loop),
            WindowEvent::ModifiersChanged(held) => self.shift = held.state().shift_key(),
            WindowEvent::RedrawRequested if self.drawable() => self.redraw(event_loop),
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if self.benchmark.is_some() {
            return;
        }
        // The browser reports a touch's movement as mouse motion too; touch look has its own.
        #[cfg(target_arch = "wasm32")]
        if self.touch.active {
            return;
        }
        if let DeviceEvent::MouseMotion { delta } = event {
            self.pad.used = false;
            if self.captured {
                self.turn_view(delta.0, delta.1);
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.update_pad(event_loop);
        self.update_presence();
        self.sync_creative_screen();
        self.poll_creative_textures();
        self.poll_language();
        self.poll_catalog();
        #[cfg(target_arch = "wasm32")]
        {
            self.poll_web_renderer(event_loop);
            crate::fs::flush_soon();
        }
        if let Some(result) = self.appearances.poll_cache_clear() {
            self.gui.appearance_cache_busy = false;
            self.gui.appearance_cache_notice = match result {
                Ok(()) => "Skin/cloak cache cleared.".into(),
                Err(error) => {
                    self.gui.settings_error =
                        format!("Could not clear appearance cache: {error:#}");
                    String::new()
                }
            };
        }
        if self.remote.is_none() && self.connecting.is_none() {
            self.auto_login.disconnect();
        }
        // GuiRecipeViewer is a screen of its own: any other one replaces it, except
        // HowManyItems' options, which go back to it.
        if self.items.viewer.is_some()
            && (self.remote.is_none()
                || !matches!(
                    self.gui.screen,
                    gui::Screen::Game
                        | gui::Screen::ItemsOptions
                        | gui::Screen::ItemsControls
                        | gui::Screen::ItemsTabs
                ))
        {
            self.items.viewer = None;
        }
        // A pack dropped into the folder lets the missing-textures screen continue by itself.
        if self.gui.screen == gui::Screen::MissingTextures
            && self.last_pack_scan.elapsed() >= Duration::from_secs(1)
            && let Err(error) = self.retry_textures(false)
        {
            self.gui.settings_error = format!("Could not load pack: {error:#}");
            self.last_pack_scan = Instant::now();
        }
        if self.gui.screen == gui::Screen::TexturePacks
            && self.last_pack_scan.elapsed() >= Duration::from_secs(1)
            && let Err(error) = self.refresh_texture_packs()
        {
            self.gui.settings_error = format!("Could not refresh packs: {error:#}");
            self.last_pack_scan = Instant::now();
        }
        // A mod put in the folder while the Mods screen is open joins its list.
        if self.gui.screen == gui::Screen::Mods
            && self.last_pack_scan.elapsed() >= Duration::from_secs(1)
        {
            self.refresh_mods_screen();
            self.last_pack_scan = Instant::now();
        }
        let imported = self
            .world_import
            .as_ref()
            .and_then(|receiver| match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err(anyhow::anyhow!("World import worker stopped"))),
            });
        if let Some(result) = imported {
            self.world_import = None;
            self.gui.importing_world = false;
            match result {
                Ok(Some(world)) if self.gui.screen == gui::Screen::Singleplayer => {
                    if let Err(error) = self.load_world_list() {
                        self.gui.settings_error = format!("{error:#}");
                    } else {
                        self.gui.selected = self
                            .worlds
                            .iter()
                            .position(|w| w.path.canonicalize().ok().as_ref() == Some(&world.path));
                    }
                }
                Ok(_) => {}
                Err(error) => self.gui.settings_error = format!("Import failed: {error:#}"),
            }
        }
        self.gui.servers.poll();
        let update_started = Instant::now();
        if let Some(result) = self.saving.as_ref().and_then(|r| r.try_recv().ok()) {
            self.saving = None;
            match result {
                Ok(()) => {
                    self.gui.screen = self.save_return;
                    if let Some(world) = self.restart_world.take()
                        && let Err(e) = self.play_world(world)
                    {
                        self.gui.settings_error = format!("{e:#}");
                    }
                }
                Err(e) => {
                    self.restart_world = None;
                    self.gui.error = format!("Saving world: {e:#}");
                    self.gui.screen = gui::Screen::Error;
                }
            }
        }
        // Minecraft.isGamePaused: every screen pauses singleplayer but containers (shown over
        // Game) and GuiGameOver.
        let paused = (self.local_server.is_some()
            || self.remote.as_ref().is_some_and(|s| s.is_local()))
            && !matches!(
                self.gui.screen,
                gui::Screen::Game
                    | gui::Screen::Death
                    | gui::Screen::Respawning
                    | gui::Screen::Sleep
            )
            || self.win.is_some();
        if let Some(server) = &mut self.local_server
            && let Err(e) = server.check().and_then(|_| server.set_paused(paused))
        {
            self.gui.error = format!("{e:#}");
            self.gui.screen = gui::Screen::Error;
            self.remote = None;
            self.gui.active_mesh_threads = None;
        }
        // Servers have a render distance of their own.
        let on_server = self.remote.as_ref().is_some_and(|s| !s.is_local());
        if self.gui.options.on_server != on_server {
            self.gui.options.on_server = on_server;
            if let Some(renderer) = &mut self.renderer {
                renderer.configure_options(&self.gui.options);
            }
        }
        let far_land = self.far_land_wanted().is_some();
        if let Some(session) = &mut self.remote
            && session.is_local()
        {
            session.paused = paused;
            session.set_difficulty(self.gui.options.difficulty);
            session.set_fancy(self.gui.options.fancy);
            let (view, retention) = self.gui.options.local_view(far_land);
            session.set_view(view, retention);
        }
        self.effects.update_music(paused);
        if self.remote.is_some() && !paused {
            self.statistics
                .play(self.last_physics.elapsed().as_secs_f64());
        }
        if self.last_stat_save.elapsed() >= Duration::from_secs(10) {
            if let Err(e) = self.statistics.save() {
                eprintln!("Saving statistics: {e}");
            }
            self.last_stat_save = Instant::now();
        }
        if let Err(error) = self.poll_connect().and_then(|_| self.poll_remote()) {
            self.gui.error = format!("{error:#}");
            self.gui.screen = gui::Screen::Error;
            self.capture(false);
            // A local world that stopped on an error still writes out what it holds.
            if let Some(session) = &mut self.remote
                && let Err(error) = session.save_local()
            {
                eprintln!("Saving world: {error:#}");
            }
            self.remote = None;
            self.gui.active_mesh_threads = None;
        }
        if let Some(reason) = self.remote.as_ref().and_then(|s| s.disconnected.clone()) {
            self.gui.error = reason;
            self.gui.screen = gui::Screen::Error;
            self.capture(false);
            self.remote = None;
            self.chunk_stream = None;
            self.gui.active_mesh_threads = None;
        }
        #[cfg(debug_assertions)]
        self.sync_debug_shaders();
        // The mods' timers, events and ticks, before the player moves.
        self.update_mods(paused);
        if !paused {
            self.update_commands();
            self.update_player();
        } else {
            self.last_physics = Instant::now();
        }
        if self.benchmark.is_some() {
            self.drive_benchmark(event_loop);
        }
        if let Err(error) = self.update_interactions() {
            self.error = Some(error);
            event_loop.exit();
            return;
        }
        self.effects.listener(
            self.camera.precise_position(),
            self.camera.network_pose().yaw,
        );
        #[cfg(not(target_arch = "wasm32"))]
        self.look_for_rain();
        self.effects.world(
            self.remote.as_ref().map(|s| (&s.terrain, &s.entities)),
            self.camera.precise_position(),
            paused,
            (
                // A mod's weather has a rain sound of its own: the game's is not played
                // over it (BetterWeather held Minecraft's back in the same way).
                self.remote
                    .as_ref()
                    .filter(|_| !self.mod_weather_on())
                    .map_or(0., |s| s.visual_rain_strength()),
                self.gui.options.fancy,
            ),
        );
        #[cfg(not(target_arch = "wasm32"))]
        self.update_voice();
        // What a singleplayer world's rules change outside the world: the food bar, whether
        // food stacks, and whether the item browser is this world's to use.
        let mechanics = (self.remote.as_ref())
            .filter(|s| s.is_local())
            .map(|s| &s.rules().mechanics);
        crate::registry::set_food_stacking(mechanics.is_some_and(|m| m.food_stacking));
        crate::registry::set_late_wear(
            mechanics.is_some_and(|m| m.durability == crate::rules::Age::Modern),
        );
        if self.recipe_book_off() {
            self.items.viewer = None;
        }
        self.hud.effects = (self.remote.as_ref())
            .and_then(|s| s.effects().cloned())
            .unwrap_or_default();
        self.hud.food = self.remote.as_ref().and_then(|s| s.food());
        if self.hud.food.is_some() {
            self.hud.food_icons = food_icons(&self.atlas.ui.layers[1]);
        }
        let eye = self.camera.precise_position();
        self.hud.boss = (self.remote.as_ref()).and_then(|s| boss_bar::health(&s.entities, eye));
        if self.hud.boss.is_some() {
            self.hud.boss_icons = boss_bar::has_icons(&self.atlas.ui.layers[1]);
        }
        self.update_win();
        self.hud.experience = self.remote.as_ref().and_then(|s| s.experience());
        if self.hud.experience.is_some() {
            self.hud.experience_bar = drawn(&self.atlas.ui.layers[1], [0, 64], [182, 5]);
        }
        let table = (self.remote.as_ref()).and_then(|s| s.inventory.window.as_ref());
        let letters = self.atlas.ui.layers.get(assets::ALTERNATE_LAYER as usize);
        self.hud.enchanting.advance(table, letters);
        let sneaking = self.sneaking();
        if !paused && let Some(session) = &mut self.remote {
            let mut pose = self.camera.network_pose();
            if let Err(error) = session.set_sneaking(sneaking) {
                self.error = Some(error);
                event_loop.exit();
                return;
            }
            pose.feet = self.player.feet;
            session.set_motion(self.player.velocity);
            session.set_falling(self.player.fall_distance, self.player.air);
            session.set_eye_dip(self.player.y_size);
            if let Err(error) = session.update_position(pose, self.player.on_ground) {
                self.error = Some(error);
                event_loop.exit();
                return;
            }
        }
        self.update_cpu_ms = update_started.elapsed().as_secs_f64() * 1000.;
        let now = Instant::now();
        let mut due = self.last_stat_save + Duration::from_secs(10);
        if self.remote.is_some() || self.local_server.is_some() {
            due = due.min(update_started + Duration::from_millis(50));
        }
        // A web join is stepped here; no worker wakes the loop when it is done.
        #[cfg(target_arch = "wasm32")]
        if self.connecting.is_some() {
            due = due.min(update_started + Duration::from_millis(20));
        }
        if matches!(
            self.gui.screen,
            gui::Screen::TexturePacks | gui::Screen::Mods
        ) {
            due = due.min(self.last_pack_scan + Duration::from_secs(1));
        }
        if let Some(music_due) = self.effects.music_deadline(now, paused) {
            due = due.min(music_due);
        }
        if let Some(frame_due) = frame_deadline(
            self.drawable() && self.window.is_some(),
            self.gui.options.frame_limit,
            self.last_frame,
            now,
        ) {
            let (request, wake) = redraw_step(frame_due, self.redraw_requested, now);
            due = due.min(wake);
            if request && let Some(window) = &self.window {
                window.request_redraw();
                self.redraw_requested = Some(now);
            }
        } else {
            self.redraw_requested = None;
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(due));
    }
}

/// Whether anything is drawn in a part of a 256 pixel sheet.
fn drawn(sheet: &image::RgbaImage, [x, y]: [u32; 2], [w, h]: [u32; 2]) -> bool {
    let scale = sheet.width() / 256;
    scale > 0
        && (0..w * h).any(|i| {
            let at = ((x + i % w) * scale, (y + i / w) * scale);
            sheet.get_pixel_checked(at.0, at.1).is_some_and(|p| !assets::late_textures::unused(*p))
        })
}

/// Whether an icons.png has Beta 1.8's food icons: anything drawn where the full one is, at
/// 52, 27 of 256, nine across. Beta 1.7.3's sheet is empty there.
fn food_icons(sheet: &image::RgbaImage) -> bool {
    let scale = sheet.width() as f32 / 256.;
    (0..81).any(|i| {
        let x = ((52.5 + (i % 9) as f32) * scale) as u32;
        let y = ((27.5 + (i / 9) as f32) * scale) as u32;
        x < sheet.width() && y < sheet.height() && !assets::late_textures::unused(*sheet.get_pixel(x, y))
    })
}
