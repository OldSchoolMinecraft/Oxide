//! Outside the game: the menus' actions and keys, world and texture pack lists, connecting to a
//! server and leaving a world.

use super::*;

impl App {
    pub(super) fn start_world_import(&mut self, path: Option<PathBuf>) -> Result<()> {
        if self.world_import.is_some() {
            return Ok(());
        }
        let (send, receive) = std::sync::mpsc::channel();
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("import-world".into())
            .spawn(move || {
                let result = (|| {
                    let path = match path {
                        Some(path) => Some(path),
                        None => singleplayer::choose_world_folder()?,
                    };
                    path.map(|path| singleplayer::import_world(&singleplayer::worlds_root(), &path))
                        .transpose()
                })();
                let _ = send.send(result);
                let _ = wake.send_event(());
            })?;
        self.world_import = Some(receive);
        self.gui.importing_world = true;
        self.gui.settings_error.clear();
        Ok(())
    }
    pub(super) fn load_world_list(&mut self) -> Result<()> {
        let mut worlds: Vec<_> = singleplayer::list(&singleplayer::worlds_root())?
            .into_iter()
            .map(|world| {
                let details = singleplayer::details(&world);
                (world, details)
            })
            .collect();
        // SaveFormatComparator: the world played last comes first.
        worlds.sort_by(|(a, (a_played, _)), (b, (b_played, _))| {
            b_played.cmp(a_played).then(a.path.cmp(&b.path))
        });
        // GuiWorldSlot.drawSlot: the name, then the folder with the last play and megabytes.
        self.gui.world_rows = worlds
            .iter()
            .enumerate()
            .map(|(i, (world, (played, size)))| menus::WorldRow {
                name: if world.name.is_empty() {
                    format!("World {}", i + 1)
                } else {
                    world.name.clone()
                },
                detail: format!(
                    "{} ({}, {:?} MB)",
                    world.path.file_name().unwrap_or_default().to_string_lossy(),
                    menus::date(*played),
                    (size / 1024 * 100 / 1024) as f32 / 100.
                ),
            })
            .collect();
        self.worlds = worlds.into_iter().map(|(world, _)| world).collect();
        self.gui.selected = None;
        self.gui.list = Default::default();
        self.gui.screen = gui::Screen::Singleplayer;
        Ok(())
    }
    /// Singleplayer worlds are run on a Java server JAR, which no world rules apply to.
    fn singleplayer_on_server(&self) -> bool {
        singleplayer::server_jar(self.options.singleplayer_server.as_deref())
            .ok()
            .flatten()
            .is_some()
    }

    /// The World Rules screen's Done. A new world's rules wait for the world to be made. A
    /// running world's, if they were changed, are saved in its folder and given to it:
    /// its mechanics and mobs change at once, and its land is made as it always was.
    fn finish_world_rules(&mut self) -> Result<()> {
        if self.gui.rules.changed() {
            let set = &self.gui.rules.set;
            let rules = crate::rules::Rules::resolve(set)?;
            if rules.late().is_some()
                && let Some(trouble) = crate::late::conflict()
            {
                anyhow::bail!(trouble);
            }
            let folder = self.gui.rules.folder.clone();
            let folder = folder.context("No world of your own is open")?;
            crate::rules::store::save(&folder, set)?;
            if let Some(session) = &mut self.remote {
                session.set_rules(rules);
            }
        }
        self.gui.close_world_rules();
        Ok(())
    }

    pub(super) fn play_world(&mut self, world: singleplayer::World) -> Result<()> {
        let jar = singleplayer::server_jar(self.options.singleplayer_server.as_deref())?;
        self.load_waypoints(format!(
            "world:{}",
            singleplayer::level_dir(&world).display()
        ));
        let name = self.options.username.clone();
        self.playing_world = world.name.clone();
        // Where the world's rules are kept, for the pause menu's World Rules.
        self.gui.rules.folder = Some(world.path.clone());
        // Where a mod's far land is read from and kept: the level's own save, and a folder
        // of the game's data named as the world's folder is.
        let level = singleplayer::level_dir(&world);
        self.playing_lod = world
            .path
            .file_name()
            .map(|folder| settings::root().join("lod").join(folder));
        self.playing_level = Some(level);
        // A world just made in Creative mode: its level says so from its first save.
        let creative = std::mem::take(&mut self.new_world_creative);
        let native = jar.is_none();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let stage = Arc::new(std::sync::atomic::AtomicU8::new(0));
        self.connecting = Some(Connecting {
            result: rx,
            cancel: cancel.clone(),
            stage: stage.clone(),
            #[cfg(target_arch = "wasm32")]
            joining: None,
        });
        self.gui.screen = gui::Screen::Connecting;
        let difficulty = self.gui.options.difficulty;
        let wake = self.wake.clone();
        spawn_job(move || {
            let result = (|| -> Result<_> {
                let Some(jar) = jar.filter(|_| !native) else {
                    stage.store(3, std::sync::atomic::Ordering::Relaxed);
                    // The world's own rules. A file of them that can't be read fails the
                    // opening, as a level that can't be read does.
                    let rules = singleplayer::rules(&world)?;
                    if rules.late().is_some()
                        && let Some(trouble) = crate::late::conflict()
                    {
                        anyhow::bail!(trouble);
                    }
                    // Before the world is opened: its chunks are read, made and lit by them.
                    crate::late::open(rules.late());
                    let mut world = local_world::LocalWorld::open(
                        &singleplayer::level_dir(&world),
                        &world.name,
                        &world.seed,
                        difficulty,
                        &rules,
                        &cancel,
                    )?;
                    world.username = name.clone();
                    if creative {
                        world.set_creative(true);
                        world.save(false)?;
                    }
                    return Ok((network::Session::singleplayer(world), None));
                };
                let server = singleplayer::LocalServer::start(
                    &singleplayer::worlds_root(),
                    &world,
                    &jar,
                    difficulty,
                    &cancel,
                )?;
                let session = network::Session::join_cancellable(
                    &server.address,
                    &name,
                    None,
                    &cancel,
                    &stage,
                )?;
                session.local_connection()?;
                Ok((session, Some(server)))
            })();
            let _ = tx.send(result);
            let _ = wake.send_event(());
        });
        Ok(())
    }

    pub(super) fn leave_game(&mut self, return_to: gui::Screen) {
        self.minimap = minimap::Minimap::default();
        self.auto_login.disconnect();
        self.gui.sign = None;
        self.statistics.add(1004, 1);
        if let Err(e) = self.statistics.save() {
            eprintln!("Saving statistics: {e}");
        }
        self.ambient.clear();
        self.capture(false);
        self.connecting = None;
        let leaving = self.remote.take().filter(|s| s.is_local());
        self.spc.close_world();
        self.chunk_stream = None;
        self.gui.active_mesh_threads = None;
        self.offline = Some(Terrain::empty());
        self.target = None;
        self.feedback.clear();
        if let Some(r) = &mut self.renderer {
            r.clear_world();
        }
        if let Some(mut session) = leaving {
            // Minecraft.changeWorld(null): "Saving level", then the chunks.
            let (tx, rx) = std::sync::mpsc::channel();
            self.saving = Some(rx);
            self.save_return = return_to;
            self.gui.screen = gui::Screen::Saving;
            let wake = self.wake.clone();
            spawn_job(move || {
                let saved = session.save_local();
                // Its newer blocks and items go with it, once they are written.
                drop(session);
                crate::late::open(None);
                let _ = tx.send(saved);
                let _ = wake.send_event(());
            });
        } else if let Some(mut server) = self.local_server.take() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.saving = Some(rx);
            self.save_return = return_to;
            self.gui.screen = gui::Screen::Saving;
            let wake = self.wake.clone();
            spawn_job(move || {
                let result = server.stop();
                let _ = tx.send(result);
                let _ = wake.send_event(());
            });
        } else {
            self.gui.screen = return_to;
        }
    }
    pub(super) fn menu_action(&mut self, action: gui::Action, event_loop: &ActiveEventLoop) {
        self.gui.settings_error.clear();
        if let Err(error) = self.handle_menu_action(action, event_loop) {
            self.gui.settings_error = format!("{error:#}");
        }
    }
    pub(super) fn refresh_texture_packs(&mut self) -> Result<()> {
        let packs = assets::texture_packs(
            self.options.assets.as_deref(),
            &self.base_atlas,
            &self.gui.packs,
        )?;
        let selected = packs
            .iter()
            .position(|p| {
                p.path
                    .as_ref()
                    .is_some_and(|p| p.to_string_lossy() == self.gui.options.texture_pack)
            })
            .unwrap_or(0);
        let changed = self
            .gui
            .packs
            .get(self.gui.selected.unwrap_or(0))
            .zip(packs.get(selected))
            .is_some_and(|(old, new)| !old.same_file(new));
        self.gui.packs = packs;
        self.gui.selected = Some(selected);
        self.last_pack_scan = Instant::now();
        if changed {
            self.select_texture_pack(selected)?;
        }
        Ok(())
    }
    /// Leave the missing-textures screen once textures exist: the default pack if it has
    /// arrived (downloading it again when `download` is set), else the first added pack with
    /// its own terrain. Returns whether the game can continue.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn retry_textures(&mut self, download: bool) -> Result<bool> {
        if download && let Err(error) = assets::default_textures::ensure(settings::offline()) {
            self.gui.textures_problem = format!("{error:#}");
        }
        if self.base_atlas.missing_textures && assets::default_textures::ready() {
            let base = Atlas::load(self.options.assets.as_deref(), false)?;
            if !base.missing_textures {
                self.base_atlas = base;
            }
        }
        self.refresh_texture_packs()?;
        let usable = if !self.base_atlas.missing_textures {
            Some(self.gui.selected.unwrap_or(0))
        } else {
            self.gui
                .packs
                .iter()
                .position(|pack| pack.path.as_deref().is_some_and(assets::pack_has_terrain))
        };
        let Some(index) = usable else {
            return Ok(false);
        };
        self.select_texture_pack(index)?;
        if self.atlas.missing_textures {
            return Ok(false);
        }
        self.gui.textures_problem.clear();
        self.gui.settings_error.clear();
        self.gui.open_title();
        Ok(true)
    }
    #[cfg(target_arch = "wasm32")]
    pub(super) fn retry_textures(&mut self, _download: bool) -> Result<bool> {
        Ok(false)
    }
    /// Select a bundled pack (installing it) and leave the missing-textures screen.
    #[cfg(not(target_arch = "wasm32"))]
    fn use_bundled_pack(&mut self, bundled: &assets::bundled_packs::BundledPack) -> Result<()> {
        let path = bundled.path();
        self.refresh_texture_packs()?;
        let index = self
            .gui
            .packs
            .iter()
            .position(|pack| pack.path.as_deref() == Some(path.as_path()))
            .with_context(|| format!("{} is not in the texture pack list", bundled.name))?;
        self.select_texture_pack(index)?;
        anyhow::ensure!(
            !self.atlas.missing_textures,
            "{} could not be loaded",
            bundled.name
        );
        self.gui.textures_problem.clear();
        self.gui.settings_error.clear();
        self.gui.open_title();
        Ok(())
    }
    fn select_texture_pack(&mut self, selected: usize) -> Result<()> {
        let Some(pack) = self.gui.packs.get(selected) else {
            return Ok(());
        };
        let path = pack.path.clone();
        // Bundled packs are listed before they are installed.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(bundled) = path.as_deref().and_then(assets::bundled_packs::find) {
            bundled.install()?;
        }
        let mut atlas = if let Some(path) = &path {
            self.base_atlas.clone().with_pack(path)?
        } else {
            self.base_atlas.clone()
        };
        self.paint_mod_tiles(&mut atlas, path.as_deref());
        let mut appearances =
            player_appearance::Appearances::new(&atlas.skins[assets::Skin::Player as usize])?;
        appearances.set_osm_disabled(self.gui.options.disable_osm_cosmetics);
        let renderer = self
            .renderer
            .as_mut()
            .context("Texture pack selection needs a renderer")?;
        renderer.reload_assets(&atlas);
        // Set before the remesh below, which sorts faces by these tiles.
        mesh::set_opaque_tiles(atlas.opaque_tiles());
        mesh::set_item_grass_tint(&atlas.colors);
        self.appearances = appearances;
        self.atlas = atlas;
        self.minimap_palette = minimap::Palette::from_atlas(&self.atlas.pixels);
        self.minimap.invalidate();
        let colors = Arc::new(self.atlas.colors.clone());
        if let Some(session) = &mut self.remote {
            session.terrain.lighting.colors = colors.clone();
            for key in session.terrain.chunks.keys().copied() {
                if let Some(stream) = &mut self.chunk_stream {
                    stream.invalidate(&session.terrain, key);
                } else {
                    session.dirty.insert(key);
                }
            }
        }
        if let Some(terrain) = &mut self.offline {
            terrain.lighting.colors = colors;
            for key in terrain.chunks.keys().copied() {
                renderer.rebuild_column(terrain, key);
            }
        }

        let selection = path.map_or_else(String::new, |p| p.to_string_lossy().into_owned());
        let changed = self.gui.options.texture_pack != selection;
        self.gui.options.texture_pack = selection;
        self.gui.selected = Some(selected);
        self.gui.settings_error.clear();
        if changed {
            self.persist_options();
        }
        Ok(())
    }
    fn handle_menu_action(
        &mut self,
        action: gui::Action,
        event_loop: &ActiveEventLoop,
    ) -> Result<()> {
        use gui::{Action, Screen};
        if !matches!(action, Action::SetSlider(..)) {
            let save_on_release = self.gui.release_slider();
            // GuiOptions.actionPerformed: these buttons save the current options.
            let save_from_options = self.gui.screen == Screen::Options
                && matches!(
                    action,
                    Action::VideoSettings | Action::Controls | Action::SettingsDone
                );
            if save_on_release || save_from_options {
                self.persist_options();
            }
        }
        match action {
            Action::OpenChatLink => {
                if let Some(url) = self.gui.pending_link.take()
                    && let Err(e) = chat_links::open(&url)
                {
                    eprintln!("Could not open website: {e}");
                }
            }
            Action::CancelChatLink => self.gui.pending_link = None,
            Action::LeaveBed => {
                if let Some(session) = &mut self.remote {
                    session.wake()?;
                }
            }
            Action::SignDone => {
                if let Some(sign) = self.gui.sign.take()
                    && let Some(session) = &mut self.remote
                {
                    session.update_sign(sign.pos, sign.lines)?;
                }
                self.gui.screen = Screen::Game;
                self.capture(true);
            }
            Action::Options => self.gui.open_options(),
            Action::SoundSettings => self.gui.screen = Screen::SoundSettings,
            Action::RaytracedAudio => self.gui.screen = Screen::RaytracedAudio,
            Action::VideoSettings => self.gui.screen = Screen::VideoSettings,
            Action::MultiplayerSettings => self.gui.screen = Screen::MultiplayerSettings,
            #[cfg(debug_assertions)]
            Action::Shaders => {
                self.gui.settings_error.clear();
                self.gui.debug_shaders.refresh()?;
                if self.gui.debug_shaders.active.is_none()
                    && self
                        .renderer
                        .as_ref()
                        .is_some_and(|r| r.legacy_prism_final_active())
                    && let Some(path) = std::env::var_os("OXIDE_PRISM_FINAL")
                {
                    self.gui.debug_shaders.active = Some(debug_shaders::Entry {
                        name: "Environment artifact".into(),
                        path: path.into(),
                    });
                }
                self.gui.screen = Screen::Shaders;
            }
            #[cfg(debug_assertions)]
            Action::ShaderRefresh => self.gui.debug_shaders.refresh()?,
            #[cfg(debug_assertions)]
            Action::ShaderPage(forward) => {
                self.gui.debug_shaders.page = self
                    .gui
                    .debug_shaders
                    .page
                    .saturating_add_signed(if forward { 1 } else { -1 });
            }
            #[cfg(debug_assertions)]
            Action::ShaderSelect(index) => {
                if let Some(entry) = self.gui.debug_shaders.entries.get(index).cloned() {
                    self.gui.debug_shaders.start(entry);
                }
            }
            #[cfg(debug_assertions)]
            Action::ShaderReload => {
                if let Some(entry) = self.gui.debug_shaders.active.clone() {
                    self.gui.debug_shaders.start(entry);
                }
            }
            #[cfg(debug_assertions)]
            Action::ShaderOff => {
                self.gui.debug_shaders.cancel();
                if let Some(renderer) = &mut self.renderer {
                    renderer.disable_debug_shaders();
                }
                self.gui.debug_shaders.active = None;
                self.gui.debug_shaders.notice = "Normal renderer active".into();
            }

            Action::OxideSettings => self.gui.screen = Screen::OxideSettings,
            Action::VoiceChat
            | Action::VoiceInputDevice
            | Action::VoiceOutputDevice
            | Action::VoiceTest
            | Action::VoicePlayers
            | Action::VoicePlayerMute(_)
            | Action::VoicePlayerVolume(..)
            | Action::VoicePlayersPage(_) => {
                #[cfg(not(target_arch = "wasm32"))]
                self.voice_menu_action(action);
            }
            Action::ItemsSettings
            | Action::ItemsToggle(_)
            | Action::ItemsControls
            | Action::ItemsRebind(_)
            | Action::ItemsTabs
            | Action::ItemsTabMove(..)
            | Action::ItemsTabToggle(_)
            | Action::ItemsViewerSize
            | Action::ItemsDone => self.item_settings_action(action),
            Action::MinimapDisplay => self.gui.screen = Screen::MinimapDisplay,
            Action::MinimapSurface => self.gui.screen = Screen::MinimapSurface,
            Action::MinimapRadar => self.gui.screen = Screen::MinimapRadar,
            Action::MinimapControls => {
                self.gui.pending_binding = None;
                self.gui.screen = Screen::MinimapControls;
            }
            Action::MinimapSettings => {
                self.gui.minimap_access = self.multiplayer_minimap_access();
                self.gui.minimap_parent = self.gui.screen;
                self.gui.screen = Screen::MinimapSettings;
                self.capture(false);
            }
            Action::UsernameDone => {
                let Some(name) = self.gui.finish_username() else {
                    return Ok(());
                };
                self.persist_options();
                self.statistics = statistics::Statistics::load(&name);
                self.statistics.add(1000, 1);
                self.options.username = name;
                // A server given at launch was waiting for the name.
                if let Some(server) = self.options.server.clone() {
                    self.gui.address = server;
                    self.handle_menu_action(Action::Connect, event_loop)?;
                }
            }
            Action::EditLogoText => self.gui.edit_logo_text(),
            Action::SaveLogoText => {
                self.gui.finish_logo_text(true);
                self.persist_options();
            }
            Action::CancelLogoText => self.gui.finish_logo_text(false),
            Action::Pets => self.gui.open_pets(),
            Action::PetsDone => {
                self.gui.close_pets();
                self.persist_options();
            }
            Action::Dogs => {
                let size = self.window_size();
                self.gui.open_dogs(size);
            }
            // The Pets screen is as it was left, the name typed there too.
            Action::DogsDone => self.gui.screen = Screen::Pets,
            Action::PickPet(pet) => self.gui.options.pet = pet,
            Action::PetColor(code) => self.gui.text(&format!("&{code}")),
            Action::ClearAppearanceCache => {
                self.gui.appearance_cache_notice.clear();
                let wake = self.wake.clone();
                self.appearances.clear_cache(move || {
                    let _ = wake.send_event(());
                })?;
                self.gui.appearance_cache_busy = true;
                self.gui.appearance_cache_notice = "Clearing skin/cloak cache...".into();
            }
            Action::Performance => self.gui.screen = Screen::Performance,
            Action::Detail => self.gui.screen = Screen::Detail,
            Action::Controls => {
                self.gui.pending_binding = None;
                self.gui.more_controls = false;
                self.sync_mod_keys();
                self.gui.screen = Screen::Controls;
            }
            Action::MoreControls => {
                self.gui.pending_binding = None;
                self.gui.more_controls = !self.gui.more_controls;
            }
            Action::ModControls => {
                self.gui.pending_binding = None;
                self.gui.pending_mod_key = None;
                self.gui.mod_keys_page = 0;
                self.sync_mod_keys();
                self.gui.screen = Screen::ModControls;
            }
            Action::RebindMod(index) => self.gui.pending_mod_key = Some(index),
            Action::ModKeysPage(next) => {
                self.gui.pending_mod_key = None;
                let last = self.gui.mod_keys.len().saturating_sub(1) / gui::MOD_KEYS_SHOWN;
                let page = self.gui.mod_keys_page;
                self.gui.mod_keys_page = if next {
                    (page + 1).min(last)
                } else {
                    page.saturating_sub(1)
                };
            }
            Action::ModControlsDone => {
                self.gui.pending_mod_key = None;
                self.gui.settings_back();
            }
            Action::LoginSettings(i) => {
                let address = self
                    .gui
                    .servers
                    .entry(i)
                    .context("Select a server")?
                    .address
                    .clone();
                let key = auto_login::server_key(&address, &self.options.username)?;
                let (saved, enabled) = self.auto_login.store.status(&key)?;
                self.gui.login_server = address;
                self.gui.login_username = self.options.username.clone();
                self.gui.login_saved = saved;
                self.gui.login_enabled = if saved { enabled } else { true };
                self.gui.login_notice.clear();
                self.gui.input.clear();
                self.gui.screen = Screen::LoginSettings;
                self.gui.focus(false);
            }
            Action::LoginToggle => self.gui.login_enabled = !self.gui.login_enabled,
            Action::LoginSave => {
                let key = auto_login::server_key(&self.gui.login_server, &self.gui.login_username)?;
                let password = if self.gui.input.is_empty() {
                    None
                } else {
                    Some(self.gui.input.as_str())
                };
                self.auto_login
                    .store
                    .save(&key, password, self.gui.login_enabled)?;
                self.gui.input.clear();
                self.gui.login_saved = true;
                self.gui.login_notice = "Login settings saved.".into();
                self.gui.focus(false);
            }
            Action::LoginDelete => {
                let key = auto_login::server_key(&self.gui.login_server, &self.gui.login_username)?;
                self.auto_login.store.delete(&key)?;
                self.gui.input.clear();
                self.gui.login_saved = false;
                self.gui.login_enabled = false;
                self.gui.login_notice = "Saved login deleted.".into();
                self.gui.focus(false);
            }
            Action::LoginBack => {
                self.gui.input.clear();
                self.gui.screen = Screen::Multiplayer;
            }
            Action::LoginAccept => {
                self.auto_login.accept()?;
                self.gui.screen = self.gui.login_return;
                self.capture(self.gui.screen == Screen::Game);
            }
            Action::LoginDecline => {
                self.auto_login.decline();
                self.gui.screen = self.gui.login_return;
                self.capture(self.gui.screen == Screen::Game);
            }
            Action::Waypoints => {
                self.gui.waypoint_page = 0;
                self.refresh_waypoint_rows();
                self.gui.screen = Screen::Waypoints;
            }
            Action::WaypointPage(forward) => {
                if forward {
                    self.gui.waypoint_page += 1;
                } else {
                    self.gui.waypoint_page = self.gui.waypoint_page.saturating_sub(1);
                }
                self.refresh_waypoint_rows();
            }
            Action::AddWaypoint => {
                let Some(session) = &self.remote else {
                    return Ok(());
                };
                self.gui.waypoint_location = Some((
                    self.player.feet.floor().as_ivec3().to_array(),
                    session.dimension,
                ));
                self.gui.waypoint_parent = self.gui.screen;
                self.gui.screen = Screen::AddWaypoint;
                self.gui.input.clear();
                self.gui.focus(false);
                self.capture(false);
            }
            Action::SaveWaypoint => {
                let name = self.gui.input.trim().to_owned();
                if name.is_empty() {
                    return Ok(());
                }
                let Some((position, dimension)) = self.gui.waypoint_location else {
                    return Ok(());
                };
                let point = minimap::Waypoint {
                    name,
                    position,
                    dimension,
                };
                self.minimap.add_waypoint(point, &waypoint_path())?;
                self.refresh_waypoint_rows();
                self.gui.waypoint_location = None;
                self.gui.screen = self.gui.waypoint_parent;
                if self.gui.screen == Screen::Game {
                    self.capture(true);
                }
            }
            Action::CancelWaypoint => {
                self.gui.waypoint_location = None;
                self.gui.screen = self.gui.waypoint_parent;
                if self.gui.screen == Screen::Game {
                    self.capture(true);
                }
            }
            Action::DeleteWaypoint(index) => {
                self.minimap.remove_waypoint(index, &waypoint_path())?;
                self.refresh_waypoint_rows();
            }
            Action::SettingsDone
                if matches!(
                    self.gui.screen,
                    Screen::Waypoints
                        | Screen::MinimapDisplay
                        | Screen::MinimapSurface
                        | Screen::MinimapRadar
                        | Screen::MinimapControls
                ) =>
            {
                self.gui.pending_binding = None;
                self.gui.screen = Screen::MinimapSettings;
            }
            Action::SettingsDone if self.gui.screen == Screen::MinimapSettings => {
                self.gui.screen = self.gui.minimap_parent;
                if self.gui.screen == Screen::Game {
                    self.capture(true);
                }
            }
            Action::SettingsDone => {
                self.gui.pending_binding = None;
                self.gui.settings_back();
            }
            Action::SetSlider(setting, value) => {
                let lighting = (self.gui.options.fancy, self.gui.options.smooth_lighting);
                self.gui.options.set_slider(setting, value);
                self.apply_options(
                    lighting != (self.gui.options.fancy, self.gui.options.smooth_lighting),
                );
            }
            Action::Change(setting) | Action::PreviousPlayerMarker(setting) => {
                if setting == settings::Setting::Difficulty
                    && self.remote.as_ref().is_some_and(|s| !s.is_local())
                    && self.local_server.is_none()
                {
                    return Ok(());
                }
                let fancy = self.gui.options.fancy;
                if matches!(action, Action::PreviousPlayerMarker(_)) {
                    self.gui.options.cycle_player_marker(setting, false);
                } else {
                    self.gui.options.change(setting);
                }
                if setting == settings::Setting::MapZoom {
                    self.minimap.show_zoom(Instant::now());
                }
                self.appearances
                    .set_osm_disabled(self.gui.options.disable_osm_cosmetics);
                self.apply_options(
                    fancy != self.gui.options.fancy || setting == settings::Setting::SmoothLighting,
                );
                if setting == settings::Setting::Fullscreen {
                    self.apply_fullscreen();
                }
                self.persist_options();
            }
            Action::ToggleSmoothLighting => {
                self.gui.options.change(settings::Setting::SmoothLighting);
                self.apply_options(true);
                self.persist_options();
            }
            Action::Rebind(i) => self.gui.pending_binding = Some(i),
            Action::Singleplayer => self.load_world_list()?,
            Action::ImportWorld => self.start_world_import(None)?,
            Action::CreateWorld => {
                self.gui.world_name = "New World".into();
                self.gui.world_seed.clear();
                self.gui.world_creative = false;
                // A new world starts from Beta 1.7.3's rules, whatever the last one had.
                let server = self.singleplayer_on_server();
                self.gui.rules.start_new(server);
                self.gui.screen = Screen::CreateWorld;
                self.gui.focus(true);
            }
            Action::WorldMode => self.gui.world_creative = !self.gui.world_creative,
            Action::CreateConfirm => {
                // A server JAR that is set and can't be found fails here, before there is
                // a world: `play_world` would refuse it after the world had been made.
                let on_server =
                    singleplayer::server_jar(self.options.singleplayer_server.as_deref())?
                        .is_some();
                let root = singleplayer::worlds_root();
                let (name, seed) = (&self.gui.world_name, &self.gui.world_seed);
                // Beta 1.7.3 untouched needs no file, and a Java server has rules of its own:
                // a file it did not make the land by would be wrong of the world.
                let world = if self.gui.rules.is_default() || on_server {
                    singleplayer::create(&root, name, seed)?
                } else {
                    singleplayer::create_with_rules(&root, name, seed, &self.gui.rules.set)?
                };
                self.statistics.add(1001, 1);
                self.new_world_creative = self.gui.world_creative;
                self.play_world(world)?;
            }
            Action::WorldRules => {
                if self.gui.screen == Screen::Pause {
                    // The running world's own. A file that can't be read is said, not
                    // taken for none.
                    let folder = self.gui.rules.folder.clone();
                    let folder = folder.context("No world of your own is open")?;
                    let set = crate::rules::store::load(&folder)?.unwrap_or_default();
                    self.gui.rules.start_live(set);
                } else {
                    self.gui.rules.server = self.singleplayer_on_server();
                    self.gui.rules.keep_draft();
                }
                self.gui.open_world_rules();
            }
            // What goes wrong is said on the screen itself, which has the room for it.
            Action::RulesDone => {
                if let Err(error) = self.finish_world_rules() {
                    self.gui.rules.fail(format!("{error:#}"));
                }
            }
            Action::RulesCancel => {
                self.gui.rules.drop_draft();
                self.gui.close_world_rules();
            }
            Action::RulesPreset => self.gui.rules.cycle_base(),
            Action::RulesTerrain => self.gui.rules.cycle_terrain(),
            Action::RulesCategory(category) => self.gui.rules.show_category(category.into()),
            Action::RulesPage(forward) | Action::RulePresetPage(forward) => {
                self.gui.rules_page(forward, self.window_size)
            }
            Action::RuleChange(option) => self.gui.rules.change(option.into()),
            Action::RuleStep(option, up) => {
                // Shift goes ten steps at a time.
                let fast = [KeyCode::ShiftLeft, KeyCode::ShiftRight]
                    .iter()
                    .any(|key| self.keys.contains(key));
                self.gui.rules.step(option.into(), up, fast);
            }
            Action::RuleShow(_) => {}
            Action::RuleBiome(biome) => self.gui.rules.toggle_biome(biome.map(usize::from)),
            Action::RuleBiomesDone => self.gui.rules.leave_biomes(self.window_size),
            Action::RulesReset => self.gui.rules.reset(),
            Action::RulesSave => self.gui.save_rules_preset(),
            Action::RulesLoad => self.gui.open_rule_presets(),
            Action::RulePresetPick(preset) => self.gui.rules.pick_preset(preset),
            Action::RulePresetLoad => {
                if self.gui.rules.load_preset() {
                    self.gui.close_rule_presets();
                }
            }
            Action::RulePresetDelete => self.gui.rules.delete_preset(),
            Action::RulePresetsBack => self.gui.close_rule_presets(),
            Action::PlayWorld => {
                if let Some(world) = self.gui.selected.and_then(|i| self.worlds.get(i)).cloned() {
                    self.play_world(world)?;
                }
            }
            Action::DeleteWorld => self.gui.screen = Screen::DeleteWorld,
            Action::RenameWorld => {
                if let Some(world) = self.gui.selected.and_then(|i| self.worlds.get(i)) {
                    self.gui.world_name = world.name.clone();
                    self.gui.screen = Screen::RenameWorld;
                    self.gui.focus(true);
                }
            }
            Action::RenameConfirm => {
                if let Some(world) = self.gui.selected.and_then(|i| self.worlds.get(i)) {
                    singleplayer::rename(
                        &singleplayer::worlds_root(),
                        world,
                        self.gui.world_name.trim(),
                    )?;
                }
                self.load_world_list()?;
            }
            Action::DeleteConfirm => {
                if let Some(world) = self.gui.selected.and_then(|i| self.worlds.get(i)) {
                    singleplayer::delete(&singleplayer::worlds_root(), world)?;
                }
                self.load_world_list()?;
            }
            Action::Select(i) => {
                if let Err(error) = self.select_texture_pack(i) {
                    self.gui.settings_error = format!("Could not load pack: {error:#}");
                }
            }
            Action::TexturePacks => {
                self.refresh_texture_packs()?;
                self.gui.list = Default::default();
                self.gui.settings_error.clear();
                self.gui.open_texture_packs();
            }
            Action::OpenPackFolder => {
                let path = assets::texture_pack_folder();
                std::fs::create_dir_all(&path)?;
                open_folder(&path)?;
            }
            Action::Mods => {
                // From the title screen or the pause menu: Done goes back to it.
                self.gui.mods_parent = self.gui.screen;
                self.open_mods_screen();
            }
            Action::CheckMod(row) => {
                if let Some(row) = self.gui.mods.get_mut(row).filter(|row| row.usable) {
                    row.checked = !row.checked;
                }
            }
            Action::SwitchMods(enable) => self.switch_checked_mods(enable),
            Action::CheckAllMods => {
                // Everything ticked already is cleared; otherwise everything is ticked.
                let all = self.gui.mods.iter().all(|row| row.checked || !row.usable);
                for row in &mut self.gui.mods {
                    row.checked = row.usable && !all;
                }
            }
            Action::OpenModsFolder => self.open_mods_folder()?,
            Action::ModsDone => self.gui.screen = self.gui.mods_parent,
            Action::OpenCatalog => self.open_catalog(),
            Action::CatalogInstall => self.install_from_catalog(),
            Action::CatalogRefresh => self.fetch_catalog(),
            Action::CatalogBack => self.open_mods_screen(),
            Action::RetryTextures => {
                if !self.retry_textures(true)? {
                    anyhow::bail!(
                        "No texture pack with terrain.png was found in {}",
                        assets::texture_pack_folder().display()
                    );
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Action::UseLegacyPack => self.use_bundled_pack(&assets::bundled_packs::LEGACYPACK)?,
            #[cfg(target_arch = "wasm32")]
            Action::UseLegacyPack => {}
            Action::Language => self.open_languages(),
            Action::PickLanguage(row) => self.pick_language(row),
            Action::LanguageDone => self.gui.screen = Screen::Options,
            Action::PackDone => {
                self.select_texture_pack(self.gui.selected.unwrap_or(0))?;
                self.gui.close_texture_packs();
            }
            Action::Statistics => {
                self.gui.stats = menus::Stats::new(&self.statistics.values);
                self.gui.screen = Screen::Statistics;
            }
            Action::StatsTab(tab) => self.gui.stats.tab = tab,
            Action::StatsSort => {}
            Action::Achievements => {
                self.gui.map =
                    menus::Map::new(std::array::from_fn(|i| self.statistics.achieved(i)));
                self.gui.screen = Screen::Achievements;
            }
            Action::Pause => {
                let own = self.remote.as_ref().is_some_and(|s| s.is_local());
                self.gui.pause(own);
            }
            Action::Credits => self.gui.screen = Screen::Credits,
            Action::CreditsDone => self.gui.screen = Screen::OxideSettings,
            Action::OpenCredit(url) => chat_links::open(url)?,
            Action::Quit => {
                self.leave_game(Screen::Main);
                self.wait_for_save();
                event_loop.exit();
            }
            Action::Multiplayer => {
                self.gui.open_servers()?;
            }
            Action::ServerJoin => {
                if let Some(server) = self
                    .gui
                    .server_selected
                    .and_then(|i| self.gui.servers.entry(i))
                {
                    self.gui.address = server.address.clone();
                    self.gui.server_version = server.version;
                    self.handle_menu_action(Action::Connect, event_loop)?;
                }
            }
            Action::ServerSelect(_)
            | Action::ServerDetails(_)
            | Action::ServerAdd
            | Action::ServerEdit
            | Action::ServerSave
            | Action::ServerVersion
            | Action::ServerDelete
            | Action::ServerDeleteConfirm
            | Action::ServerRefresh
            | Action::ServerBack
            | Action::DirectConnect => self.gui.server_action(action)?,
            Action::Resume => {
                if let Some(server) = &self.local_server
                    && server.difficulty != self.gui.options.difficulty
                {
                    self.restart_world = Some(server.world.clone());
                    self.leave_game(Screen::Main);
                    return Ok(());
                }
                self.gui.screen = Screen::Game;
                self.capture(true);
            }
            Action::Respawn => {
                if let Some(session) = &mut self.remote {
                    match session.request_respawn() {
                        Ok(()) => self.gui.screen = Screen::Respawning,
                        Err(error) => {
                            self.gui.error = format!("{error:#}");
                            self.gui.screen = Screen::Error;
                            self.remote = None;
                            self.gui.active_mesh_threads = None;
                        }
                    }
                }
            }
            Action::Disconnect | Action::Main => self.leave_game(Screen::Main),
            Action::Cancel => {
                self.connecting = None;
                self.gui.screen = if self.options.server.is_none() {
                    Screen::Singleplayer
                } else {
                    Screen::Multiplayer
                };
            }
            Action::Connect => {
                let address = self.gui.address.trim().to_owned();
                let name = self.options.username.clone();
                let version = self.gui.server_version;
                if address.is_empty() || name.is_empty() {
                    return Ok(());
                }
                let address = servers::address(&address)?;
                self.options.server = Some(address.clone());
                self.load_waypoints(format!("server:{address}"));
                let (tx, rx) = std::sync::mpsc::channel();
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let stage = Arc::new(std::sync::atomic::AtomicU8::new(0));
                // The browser's socket only delivers while the game thread is free.
                #[cfg(target_arch = "wasm32")]
                let joining = match network::Session::begin_join(&address, &name, version) {
                    Ok(session) => {
                        Some((session, Instant::now() + web_time::Duration::from_secs(20)))
                    }
                    Err(error) => {
                        let _ = tx.send(Err(error));
                        None
                    }
                };
                self.connecting = Some(Connecting {
                    result: rx,
                    cancel: cancel.clone(),
                    stage: stage.clone(),
                    #[cfg(target_arch = "wasm32")]
                    joining,
                });
                self.gui.screen = Screen::Connecting;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let wake = self.wake.clone();
                    spawn_job(move || {
                        let _ = tx.send(
                            network::Session::join_cancellable(
                                &address, &name, version, &cancel, &stage,
                            )
                            .map(|s| (s, None)),
                        );
                        let _ = wake.send_event(());
                    });
                }
            }
        }
        Ok(())
    }
    /// One step of a web join; the result once it has joined or failed.
    #[cfg(target_arch = "wasm32")]
    fn step_web_join(
        &mut self,
    ) -> Option<Result<(network::Session, Option<singleplayer::LocalServer>)>> {
        let connecting = self.connecting.as_mut()?;
        let (session, deadline) = connecting.joining.as_mut()?;
        let step = session.joined(&connecting.stage, *deadline);
        if matches!(step, Ok(false)) {
            return None;
        }
        let (session, _) = connecting.joining.take()?;
        Some(step.map(|_| (session, None)))
    }
    pub(super) fn poll_connect(&mut self) -> Result<()> {
        if let Some(connecting) = &self.connecting {
            self.gui.connect_stage = connecting.stage.load(std::sync::atomic::Ordering::Relaxed);
        }
        let result = self
            .connecting
            .as_ref()
            .and_then(|r| r.result.try_recv().ok());
        #[cfg(target_arch = "wasm32")]
        let result = result.or_else(|| self.step_web_join());
        if let Some(result) = result {
            self.connecting = None;
            match result {
                Ok((mut session, local)) => {
                    if session.is_local() {
                        self.auto_login.disconnect();
                    } else if let Some(address) = &self.options.server {
                        self.auto_login.begin(address, &self.options.username)?;
                    }
                    self.gui.connect_failed = false;
                    if self.benchmark.is_none() {
                        self.statistics = statistics::Statistics::load(&self.options.username);
                    }
                    self.statistics
                        .add(if local.is_some() { 1002 } else { 1003 }, 1);
                    self.local_server = local;
                    self.ambient.clear();
                    session.terrain.lighting.smooth = self.gui.options.smooth_lighting;
                    session.terrain.lighting.fancy = self.gui.options.fancy;
                    session.terrain.lighting.colors = Arc::new(self.atlas.colors.clone());
                    if let Some(r) = &mut self.renderer {
                        r.clear_world();
                    }
                    self.offline = None;
                    self.preview_entities = None;
                    self.flight.active = false;
                    self.orbit = None;
                    if let Some(pose) = session.correction.take().or(session.spawn) {
                        self.camera.set_remote(pose);
                        self.player.teleport(pose.feet);
                    }
                    // Entity.readFromNBT: a saved fall, breath and speed carry on.
                    if let Some((fall, air, motion)) = session.saved_movement() {
                        (self.player.fall_distance, self.player.air) = (fall, air);
                        self.player.velocity = motion;
                    }
                    let mut stream =
                        chunk_stream::ChunkStream::configured(self.gui.options.mesh_threads)?;
                    for &key in session.terrain.chunks.keys() {
                        stream.invalidate(&session.terrain, key);
                    }
                    session.dirty.clear();
                    self.chunk_stream = Some(stream);
                    self.gui.active_mesh_threads = Some(self.gui.options.mesh_threads);
                    self.remote = Some(session);
                    self.gui.screen = gui::Screen::Game;
                    self.capture(true);
                    self.open_commands();
                }
                Err(e) => {
                    // GuiConnectFailed: a socket failure says so; a refused login is "Disconnected".
                    self.gui.connect_failed = self.gui.connect_stage == 0;
                    self.gui.error = format!("{e:#}");
                    self.gui.screen = gui::Screen::Error;
                }
            }
        }
        Ok(())
    }
    pub(super) fn menu_key(
        &mut self,
        key: KeyCode,
        text: Option<&str>,
        event_loop: &ActiveEventLoop,
    ) {
        use gui::{Action, Screen};
        if self.gui.screen == Screen::EmoteEditor {
            self.emote_editor_key(key, text);
            return;
        }
        if self.gui.screen == Screen::Mod {
            self.mod_screen_key(key, text);
            return;
        }
        if self.gui.screen == Screen::ItemsControls && self.item_bind_key(key) {
            return;
        }
        if self.gui.screen == Screen::ModControls
            && let Some(index) = self.gui.pending_mod_key.take()
        {
            if key != KeyCode::Escape {
                self.rebind_mod_key(index, (key != KeyCode::Delete).then_some(key));
            }
            return;
        }
        if let Some(i) = self.gui.pending_binding {
            if key == KeyCode::Escape {
                self.gui.pending_binding = None;
                return;
            }
            if settings::parse_key(&format!("{key:?}")).is_some() {
                self.gui.options.bind(i, key);
                self.gui.pending_binding = None;
                self.persist_options();
            } else {
                self.gui.settings_error =
                    "Use a letter, number, function, modifier, arrow or keypad key".into();
            }
            return;
        }
        if self.gui.screen == Screen::Sign {
            if key == KeyCode::Escape {
                self.menu_action(Action::SignDone, event_loop);
                return;
            }
            if let Some(sign) = &mut self.gui.sign {
                match key {
                    KeyCode::ArrowUp => sign.line = (sign.line + 3) & 3,
                    KeyCode::ArrowDown | KeyCode::Enter | KeyCode::NumpadEnter => {
                        sign.line = (sign.line + 1) & 3
                    }
                    KeyCode::Backspace => {
                        sign.lines[sign.line].pop();
                    }
                    _ => {
                        if let Some(text) = text {
                            for c in text.chars() {
                                if hud::font_glyph(c).is_some()
                                    && sign.lines[sign.line].encode_utf16().count() < 15
                                {
                                    sign.lines[sign.line].push(c);
                                }
                            }
                        }
                    }
                }
            }
            return;
        }
        if self.gui.screen == Screen::Multiplayer {
            let count = self.gui.servers.len();
            match key {
                KeyCode::ArrowUp | KeyCode::ArrowDown if count > 0 => {
                    let i = self.gui.server_selected.map_or(0, |i| {
                        if key == KeyCode::ArrowUp {
                            i.saturating_sub(1)
                        } else {
                            (i + 1).min(count - 1)
                        }
                    });
                    self.gui.server_selected = Some(i);
                    let size = self.window_size;
                    self.gui.reveal_server(i, size);
                    return;
                }
                KeyCode::PageUp | KeyCode::PageDown => {
                    let size = self.window_size;
                    let rows = self.gui.server_visible_rows(size) as isize;
                    self.gui
                        .scroll_servers(if key == KeyCode::PageUp { -rows } else { rows }, size);
                    return;
                }
                KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter => {}
                _ => return,
            }
        }
        if self.gui.pending_link.is_some() {
            if key == KeyCode::Escape {
                self.gui.pending_link = None;
            }
            return;
        }
        // GuiAchievements.keyTyped: the inventory key closes it too.
        if self.gui.screen == Screen::Achievements
            && self.gui.options.command_key(key) == Some(KeyCode::KeyE)
        {
            self.menu_action(Action::Resume, event_loop);
            return;
        }
        // The minimap menu key closes the minimap menu too.
        if self.gui.screen == Screen::MinimapSettings
            && self.gui.options.command_key(key) == Some(KeyCode::KeyM)
        {
            self.menu_action(Action::SettingsDone, event_loop);
            return;
        }
        if self.gui.screen == Screen::WorldRules {
            let held = |left, right| self.keys.contains(&left) || self.keys.contains(&right);
            let ctrl = held(KeyCode::ControlLeft, KeyCode::ControlRight);
            let shift = held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
            match self.gui.rules_key(key, ctrl, shift, self.window_size) {
                gui::RulesKey::Pass => {}
                gui::RulesKey::Taken => return,
                gui::RulesKey::Does(action) => return self.menu_action(action, event_loop),
            }
        }
        if !matches!(key, KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter)
            && !self.gui.screen.accepts_text()
        {
            return;
        }
        if (self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight))
            && self.gui.screen.accepts_text()
        {
            match key {
                KeyCode::KeyC | KeyCode::KeyX => {
                    if let Some(text) = self.gui.selected_text() {
                        match self.clipboard.write(text) {
                            Ok(()) => {
                                if key == KeyCode::KeyX {
                                    self.gui.remove_selection();
                                }
                            }
                            Err(error) => eprintln!("Clipboard copy failed: {error}"),
                        }
                    }
                    return;
                }
                KeyCode::KeyV => {
                    match self.clipboard.read() {
                        Ok(text) => self.gui.text(&text),
                        Err(error) => eprintln!("Clipboard paste failed: {error}"),
                    }
                    return;
                }
                _ => {}
            }
        }
        match key {
            KeyCode::Escape => match self.gui.screen {
                #[cfg(debug_assertions)]
                Screen::Shaders => self.menu_action(Action::SettingsDone, event_loop),
                Screen::MultiplayerSettings => self.menu_action(Action::SettingsDone, event_loop),
                Screen::MinimapSettings
                | Screen::MinimapDisplay
                | Screen::MinimapSurface
                | Screen::MinimapRadar
                | Screen::MinimapControls
                | Screen::RaytracedAudio
                | Screen::Detail
                | Screen::VoiceChat
                | Screen::VoicePlayers
                | Screen::Waypoints => self.menu_action(Action::SettingsDone, event_loop),
                Screen::AddWaypoint => self.menu_action(Action::CancelWaypoint, event_loop),
                Screen::LogoText => self.menu_action(Action::CancelLogoText, event_loop),
                Screen::Pets => self.menu_action(Action::PetsDone, event_loop),
                Screen::Dogs => self.menu_action(Action::DogsDone, event_loop),
                Screen::LoginSettings => self.menu_action(Action::LoginBack, event_loop),
                Screen::SaveLogin => self.menu_action(Action::LoginDecline, event_loop),
                // GuiScreen.keyTyped: Escape closes the options to the game, or to the title.
                Screen::Options
                | Screen::SoundSettings
                | Screen::VideoSettings
                | Screen::OxideSettings
                | Screen::Performance
                | Screen::ModControls
                | Screen::Controls => {
                    let title = self.gui.options_parent == Screen::Main;
                    self.menu_action(
                        if title { Action::Main } else { Action::Resume },
                        event_loop,
                    )
                }
                Screen::Pause => self.menu_action(Action::Resume, event_loop),
                Screen::ItemsOptions | Screen::ItemsControls | Screen::ItemsTabs => {
                    self.close_item_screen(true);
                    if self.gui.items_parent != Screen::Game {
                        let title = self.gui.options_parent == Screen::Main;
                        self.menu_action(
                            if title { Action::Main } else { Action::Resume },
                            event_loop,
                        )
                    }
                }
                Screen::Chat => {
                    self.gui.screen = Screen::Game;
                    self.capture(true);
                }
                Screen::Sleep => self.menu_action(Action::LeaveBed, event_loop),
                // GuiScreen.keyTyped: Escape closes any screen, to the game or to the title.
                Screen::Statistics | Screen::Achievements => {
                    self.menu_action(Action::Resume, event_loop)
                }
                Screen::CreateWorld | Screen::RenameWorld | Screen::DeleteWorld => {
                    self.menu_action(Action::Main, event_loop)
                }
                // Escape is Cancel: the rules are left as they were when the screen opened.
                Screen::WorldRules => self.menu_action(Action::RulesCancel, event_loop),
                Screen::RulePresets => self.menu_action(Action::RulePresetsBack, event_loop),
                Screen::TexturePacks => self.gui.close_texture_packs(),
                Screen::Mods => self.gui.screen = self.gui.mods_parent,
                Screen::ModCatalog => self.menu_action(Action::CatalogBack, event_loop),
                Screen::Language => self.gui.screen = Screen::Options,
                Screen::Singleplayer => self.menu_action(Action::Main, event_loop),
                Screen::Credits => self.menu_action(Action::CreditsDone, event_loop),
                Screen::Multiplayer | Screen::Error => self.menu_action(Action::Main, event_loop),
                Screen::DirectConnect | Screen::EditServer | Screen::DeleteServer => {
                    self.menu_action(Action::ServerBack, event_loop)
                }
                Screen::Connecting => self.menu_action(Action::Cancel, event_loop),
                _ => {}
            },
            KeyCode::Enter | KeyCode::NumpadEnter => {
                if matches!(self.gui.screen, Screen::Chat | Screen::Sleep) {
                    let sleeping = self.gui.screen == Screen::Sleep;
                    let message = self.gui.submitted();
                    if self.mods_command(&message) {
                        // `/mods ...` is the client's own: it is sent nowhere.
                    } else if self.remote.as_ref().is_some_and(|s| s.is_local()) {
                        // EntityPlayerSP.sendChatMessage: SinglePlayerCommands.
                        self.run_command(&message);
                    } else if !message.is_empty()
                        && let Some(s) = &self.remote
                        && s.say(&message).is_ok()
                    {
                        match self.auto_login.manual(&message) {
                            Ok(true) => {
                                self.gui.login_server =
                                    self.options.server.clone().unwrap_or_default();
                                self.gui.login_username = self.options.username.clone();
                                self.gui.login_return = if sleeping {
                                    Screen::Sleep
                                } else {
                                    Screen::Game
                                };
                                self.gui.screen = Screen::SaveLogin;
                                self.capture(false);
                                return;
                            }
                            Ok(false) => {}
                            Err(_) => eprintln!(
                                "Saved login storage is unavailable; manual login was sent."
                            ),
                        }
                    }
                    if sleeping {
                        self.gui.screen = Screen::Sleep;
                    } else {
                        self.capture(true);
                    }
                } else if self.gui.screen == Screen::AddWaypoint {
                    self.menu_action(Action::SaveWaypoint, event_loop);
                } else if self.gui.screen == Screen::Username {
                    self.menu_action(Action::UsernameDone, event_loop);
                } else if self.gui.screen == Screen::LogoText {
                    self.menu_action(Action::SaveLogoText, event_loop);
                } else if self.gui.screen == Screen::Pets {
                    self.menu_action(Action::PetsDone, event_loop);
                } else if self.gui.screen == Screen::Dogs {
                    self.menu_action(Action::DogsDone, event_loop);
                } else if self.gui.screen == Screen::LoginSettings {
                    self.menu_action(Action::LoginSave, event_loop);
                } else if self.gui.screen == Screen::CreateWorld {
                    if !self.gui.world_name.is_empty() {
                        self.menu_action(Action::CreateConfirm, event_loop);
                    }
                } else if self.gui.screen == Screen::RenameWorld {
                    if !self.gui.world_name.trim().is_empty() {
                        self.menu_action(Action::RenameConfirm, event_loop);
                    }
                } else if self.gui.screen == Screen::Singleplayer {
                    self.menu_action(Action::PlayWorld, event_loop);
                } else if self.gui.screen == Screen::Multiplayer {
                    self.menu_action(Action::ServerJoin, event_loop);
                } else if self.gui.screen == Screen::EditServer {
                    self.menu_action(Action::ServerSave, event_loop);
                } else if self.gui.screen == Screen::DirectConnect {
                    self.menu_action(Action::Connect, event_loop);
                }
            }
            KeyCode::KeyA
                if self.keys.contains(&KeyCode::ControlLeft)
                    || self.keys.contains(&KeyCode::ControlRight) =>
            {
                self.gui.select_all()
            }
            KeyCode::Home | KeyCode::End | KeyCode::ArrowLeft | KeyCode::ArrowRight => {
                self.gui.move_cursor(
                    key,
                    self.keys.contains(&KeyCode::ShiftLeft)
                        || self.keys.contains(&KeyCode::ShiftRight),
                )
            }
            KeyCode::Delete => self.gui.delete(),
            KeyCode::Backspace => self.gui.backspace(),
            // On a server, the players' names; a world of one's own has nobody else to name.
            KeyCode::Tab if matches!(self.gui.screen, Screen::Chat | Screen::Sleep) => {
                let names: Vec<String> = self
                    .remote
                    .as_ref()
                    .filter(|session| !session.is_local())
                    .map(|session| {
                        session
                            .player_list(&self.options.username)
                            .players
                            .into_iter()
                            .map(|player| player.name)
                            .collect()
                    })
                    .unwrap_or_default();
                self.gui.complete_name(&names);
            }
            KeyCode::Tab => self.gui.focus(
                self.gui.screen == Screen::RenameWorld
                    || self.gui.screen != Screen::DirectConnect && !self.gui.name_focus,
            ),
            KeyCode::ArrowUp => self.gui.history(true),
            KeyCode::ArrowDown => self.gui.history(false),
            KeyCode::PageUp => self.gui.scroll_chat(10),
            KeyCode::PageDown => self.gui.scroll_chat(-10),
            _ => {
                if self.gui.screen.accepts_text()
                    && let Some(t) = text
                {
                    self.gui.text(t);
                }
            }
        }
    }
}

/// Show `path` in the system file manager. Never hands it to a generic opener such as
/// xdg-open, which may give folders to a browser or an editor.
pub(super) fn open_folder(path: &std::path::Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()?;
    // Finder always owns folders.
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-a")
        .arg("Finder")
        .arg(path)
        .spawn()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    open_folder_linux(path)?;
    #[cfg(target_arch = "wasm32")]
    let _ = path;
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_folder_linux(path: &std::path::Path) -> Result<()> {
    use std::process::{Command, Stdio};
    // org.freedesktop.FileManager1 is only implemented by file managers (Nautilus, Dolphin,
    // Nemo, Thunar, Caja...), and D-Bus starts the desktop's own one if it isn't running.
    if let Ok(uri) = url::Url::from_directory_path(path)
        && Command::new("dbus-send")
            .args([
                "--session",
                "--print-reply",
                "--reply-timeout=5000",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowFolders",
                &format!("array:string:{uri}"),
                "string:",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    {
        return Ok(());
    }
    for manager in [
        "nautilus",
        "dolphin",
        "nemo",
        "thunar",
        "caja",
        "pcmanfm",
        "pcmanfm-qt",
        "spacefm",
        "konqueror",
    ] {
        if Command::new(manager)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    anyhow::bail!(
        "No file manager was found; open {} yourself",
        path.display()
    )
}
