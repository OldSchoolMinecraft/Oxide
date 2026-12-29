//! Driving the `--benchmark` run from the event loop.

use super::*;

impl App {
    /// The benchmark's world: new, in its temporary folder, with fixed randoms.
    pub(super) fn start_benchmark_world(&mut self) {
        let Some(dir) = self.benchmark.as_ref().map(|b| b.world_dir()) else {
            return;
        };
        let name = self.options.username.clone();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        self.connecting = Some(Connecting {
            result: rx,
            cancel: cancel.clone(),
            stage: Arc::new(std::sync::atomic::AtomicU8::new(3)),
            #[cfg(target_arch = "wasm32")]
            joining: None,
        });
        self.gui.screen = gui::Screen::Connecting;
        let wake = self.wake.clone();
        spawn_job(move || {
            let result = local_world::LocalWorld::open_seeded(
                &dir,
                benchmark::WORLD_NAME,
                benchmark::WORLD_SEED,
                benchmark::DIFFICULTY,
                &cancel,
                benchmark::RANDOM_SEED,
            )
            .map(|mut world| {
                world.username = name;
                (network::Session::singleplayer(world), None)
            });
            let _ = tx.send(result);
            let _ = wake.send_event(());
        });
    }

    /// While benchmarking, input is ignored and focus changes never pause the world;
    /// Esc or closing the window ends the run. Returns whether the event was consumed.
    pub(super) fn benchmark_window_event(
        &mut self,
        event: &WindowEvent,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        let now = Instant::now();
        let surface = self
            .renderer
            .as_ref()
            .and_then(|r| r.surface_report())
            .map(|(size, ..)| size);
        let Some(b) = &mut self.benchmark else {
            return false;
        };
        match event {
            WindowEvent::CloseRequested => {
                b.abort("window_closed", now);
                self.finish_benchmark(event_loop);
                true
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                if key.state == ElementState::Pressed
                    && key.physical_key == PhysicalKey::Code(KeyCode::Escape)
                {
                    b.abort("escape_pressed", now);
                    self.finish_benchmark(event_loop);
                } else {
                    b.ignore_input();
                }
                true
            }
            WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => {
                b.ignore_input();
                true
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    b.window_event(benchmark::Window::FocusLost);
                }
                true
            }
            WindowEvent::Occluded(true) => {
                b.window_event(benchmark::Window::Occluded);
                false
            }
            WindowEvent::Resized(size) => {
                if size.width == 0 || size.height == 0 {
                    b.window_event(benchmark::Window::Minimized);
                } else if surface.is_some_and(|s| s != (size.width, size.height)) {
                    b.window_event(benchmark::Window::Resized);
                }
                false
            }
            WindowEvent::CursorMoved { .. } => true,
            _ => false,
        }
    }

    /// Whether the benchmark's shader pack is drawing; a failed load aborts the run.
    fn benchmark_shaders_ready(&mut self) -> bool {
        #[cfg(debug_assertions)]
        {
            let menu = &self.gui.debug_shaders;
            if menu.active.is_some() {
                return true;
            }
            if !menu.busy() && menu.notice.starts_with("Load failed") {
                let notice = menu.notice.clone();
                if let Some(b) = &mut self.benchmark {
                    b.abort(format!("shaders_failed: {notice}"), Instant::now());
                }
            }
            false
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = self;
            false
        }
    }

    /// Advances the benchmark after the player update and points the camera along its path.
    pub(super) fn drive_benchmark(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if self.gui.screen == gui::Screen::Error {
            let error = format!("world_failed: {}", self.gui.error);
            if let Some(b) = &mut self.benchmark {
                b.abort(error, now);
            }
            self.finish_benchmark(event_loop);
            return;
        }
        let stats = self.renderer.as_ref().map(|r| r.stats).unwrap_or_default();
        let due = self.benchmark.as_mut().is_some_and(|b| b.count_due(now));
        let missing = match (&self.renderer, due) {
            (Some(renderer), true) => {
                let (view, _) = self.gui.options.local_view(true);
                let feet = self.player.feet;
                let centre = ((feet.x as i32) >> 4, (feet.z as i32) >> 4);
                let missing = benchmark::loading::in_view(centre, view);
                Some(missing.filter(|&key| !renderer.has_column(key)).count())
            }
            _ => None,
        };
        let progress = benchmark::Progress {
            in_game: self.remote.is_some() && self.gui.screen == gui::Screen::Game,
            eye: self.player.eye(),
            chunks: self.remote.as_ref().map_or(0, |s| s.terrain.chunks.len()),
            // The land past the chunks settles with them.
            stream_pending: stats.stream.pending + self.far_land.backlog() * 9,
            stream_accepted: stats.stream.accepted,
            generated_main: stats.local.generated_main.0,
            world_time: self.remote.as_ref().map_or(0, |s| s.visual_time()),
            shaders_pending: self
                .benchmark
                .as_ref()
                .is_some_and(|b| b.shader_pack().is_some())
                && !self.benchmark_shaders_ready(),
            missing,
        };
        #[cfg(debug_assertions)]
        if let Some(path) = self.benchmark.as_mut().and_then(|b| b.take_shaders()) {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            self.gui
                .debug_shaders
                .start(crate::debug_shaders::Entry { name, path });
        }
        let Some(b) = &mut self.benchmark else {
            return;
        };
        if let Some(pose) = b.update(now, progress) {
            let position = pose.position.as_vec3();
            if pose.flying {
                let eye = self.player.eye() - self.player.feet;
                self.player.teleport(pose.position - eye);
            }
            self.camera.look_at(position, position + pose.direction);
        }
        if let Some(path) = b.take_shot(now) {
            let view = self.camera.clone();
            if let Some(renderer) = &mut self.renderer
                && let Err(error) = renderer.snapshot(&view, &path)
            {
                eprintln!("The benchmark's picture was not saved: {error:#}");
            }
        }
        let Some(b) = &mut self.benchmark else {
            return;
        };
        if b.finished() {
            self.finish_benchmark(event_loop);
        } else if b.take_scene(now) {
            let scenario = b.scenario_run();
            if let Some(session) = &mut self.remote {
                if scenario.lights {
                    session.build_benchmark_lights();
                }
                if let Some(leaves) = scenario.forest {
                    session.build_benchmark_forest(leaves);
                }
                if let Some((count, idle)) = scenario.engines {
                    session.build_benchmark_engines(count as usize, idle);
                }
            }
        }
    }

    /// Writes the record, drops the world unsaved (its folder is removed after the
    /// event loop) and exits.
    fn finish_benchmark(&mut self, event_loop: &ActiveEventLoop) {
        let keep = self.benchmark.as_mut().and_then(|b| b.take_keep());
        let world = self.benchmark.as_ref().map(|b| b.world_dir());
        if let (Some(keep), Some(world), Some(session)) = (keep, world, &mut self.remote) {
            let kept = session.save_local();
            let kept = kept.and_then(|()| Ok(benchmark::loading::copy(&world, &keep)?));
            if let Err(error) = kept {
                eprintln!("The benchmark's world was not kept: {error:#}");
            }
        }
        self.write_benchmark();
        self.connecting = None;
        self.remote = None;
        self.chunk_stream = None;
        event_loop.exit();
    }
    /// Writes the record of a run that is still held; one that never finished is
    /// recorded as aborted.
    pub(crate) fn write_benchmark(&mut self) {
        let Some(mut b) = self.benchmark.take() else {
            return;
        };
        if let Some(error) = &self.error {
            b.abort(format!("error: {error:#}"), Instant::now());
        }
        let window = self.window.as_ref();
        let monitor = window.and_then(|w| w.current_monitor());
        let environment = benchmark::Environment {
            adapter: self.renderer.as_ref().map(|r| r.adapter_info()),
            surface: self.renderer.as_ref().and_then(|r| r.surface_report()),
            scale_factor: window.map(|w| w.scale_factor()),
            refresh_millihertz: monitor.as_ref().and_then(|m| m.refresh_rate_millihertz()),
            monitor: monitor.and_then(|m| m.name()),
            textures: self.atlas.source.to_string(),
            mesh_workers: self.renderer.as_ref().map(|r| r.stats.stream.workers),
            settings: self.gui.options.clone(),
            backend_override: self.options.graphics_backend.is_some(),
            gpu_allocated: self.renderer.as_ref().and_then(|r| r.allocated_bytes()),
        };
        match b.finish(Instant::now(), &environment) {
            Ok(valid) => self.benchmark_valid = Some(valid),
            Err(e) if self.error.is_none() => {
                self.error = Some(e.context("Writing the benchmark record"));
            }
            Err(e) => eprintln!("Writing the benchmark record: {e:#}"),
        }
    }
}
