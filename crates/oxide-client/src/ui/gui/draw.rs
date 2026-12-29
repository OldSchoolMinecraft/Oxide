//! Drawing the current screen into HUD meshes.

use super::*;

impl Gui {
    /// A GuiTextField: A0A0A0 round black, the text in E0E0E0 with the cursor blinking.
    pub(super) fn text_field(
        &self,
        b: &mut Builder<'_>,
        x: f32,
        y: f32,
        text: &str,
        focused: bool,
    ) {
        b.solid([x - 1., y - 1., 202., 22.], [160. / 255.; 3]);
        b.solid([x, y, 200., 20.], [0.; 3]);
        let shown = if focused {
            self.shown_field(
                text,
                31,
                (self.opened.elapsed().as_millis() / 300).is_multiple_of(2),
            )
        } else {
            tail(text, 32)
        };
        b.text(&shown, x + 4., y + 6., [224. / 255.; 3]);
    }
    pub(super) fn draw_chat_input(&self, b: &mut Builder<'_>, w: f32, h: f32, show_cursor: bool) {
        let alpha = 128. / 255.;
        let color = [224. / 255.; 3];
        let prompt = "> ";
        let text_x = 4. + b.width(prompt);
        let cursor = self.edit_cursor.min(self.input.len());
        let mut remaining_width = w - text_x - 4. - b.width("|");
        let mut fits = |&(_, ch): &(usize, char)| {
            let width = b.width(ch.encode_utf8(&mut [0; 4]));
            if width > remaining_width {
                return false;
            }
            remaining_width -= width;
            true
        };
        let start = self.input[..cursor]
            .char_indices()
            .rev()
            .take_while(&mut fits)
            .last()
            .map_or(cursor, |(i, _)| i);
        let end = self.input[cursor..]
            .char_indices()
            .take_while(fits)
            .last()
            .map_or(cursor, |(i, ch)| cursor + i + ch.len_utf8());
        let offset = |b: &Builder<'_>, index| text_x + b.width(&self.input[start..index]);

        b.alpha([2., h - 14., w - 4., 12.], [0.; 3], alpha);
        b.text(
            &format!("{prompt}{}", &self.input[start..end]),
            4.,
            h - 12.,
            color,
        );
        // GuiImprovedChat.drawSelectionOrCursor: a translucent white overlay or a separate pipe.
        if let Some(anchor) = self.selection.filter(|&anchor| anchor != cursor) {
            let lo = anchor.min(cursor).max(start);
            let hi = anchor.max(cursor).min(end);
            if lo < hi {
                let x = offset(b, lo);
                b.alpha([x, h - 14., offset(b, hi) - x, 12.], [1.; 3], alpha);
            }
        } else if show_cursor {
            b.text("|", offset(b, cursor), h - 12., color);
        }
    }
    #[cfg(test)]
    pub fn build(
        &self,
        size: (u32, u32),
        cursor: [f32; 2],
        widths: &[u8; 256],
        chat: Option<&VecDeque<(String, Instant)>>,
    ) -> Mesh {
        let (chat, screen) = self.build_layers(size, cursor, widths, chat, None);
        let mut mesh = chat;
        mesh.append(screen);
        mesh
    }
    pub fn build_layers(
        &self,
        size: (u32, u32),
        cursor: [f32; 2],
        widths: &[u8; 256],
        chat: Option<&VecDeque<(String, Instant)>>,
        local_look: Option<crate::player_appearance::Look>,
    ) -> (Mesh, Mesh) {
        // The menus are drawn in the chosen language.
        let _translating = crate::lang::translating();
        let (scale, (w, h)) = gui_size(size);
        let mut b = Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: widths,
        };
        let mouse = cursor.map(|v| v / scale);
        self.draw_background(&mut b, w, h);
        let pointed = self.draw_screen(&mut b, w, h, mouse);
        self.draw_minimap_panel(&mut b, w, h, local_look);
        let sensitivity_mouse = if self.screen == Screen::Options {
            sensitivity_pointer(cursor, size, (w, h))
        } else {
            mouse
        };
        self.draw_buttons(&mut b, w, h, mouse, sensitivity_mouse);
        self.draw_item_screens_over(&mut b, w, h, mouse);
        if self.screen == Screen::Pets {
            let layout = crate::pets_menu::Layout::new(w, h);
            crate::pets_menu::draw_note(&mut b, &layout, self.options.pet, mouse, [w, h]);
        }
        if self.screen == Screen::Dogs {
            use crate::pets_menu::dogs;
            dogs::draw_note(
                &mut b,
                &dogs::Layout::new(w, h),
                &crate::pet::dog::breeds(),
                self.options.pet,
                self.dog_scroll,
                mouse,
                [w, h],
            );
        }
        if self.screen == Screen::Achievements {
            // Keyboard.getKeyName of the inventory key, for the first achievement's note.
            let key = format!("{:?}", self.options.bindings[6]);
            let key = key
                .trim_start_matches("Key")
                .trim_start_matches("Digit")
                .to_uppercase();
            self.map.draw_over(&mut b, w, h, mouse, pointed, &key);
        }
        if self.screen == Screen::Multiplayer
            && self.settings_error.is_empty()
            && let Some(i) = self.player_hover(mouse, w, h, &b)
            && let Some(crate::servers::Status::Profile(profile)) = self.servers.statuses.get(i)
        {
            let scroll = if self.player_list_row == Some(i) {
                self.player_list_scroll
            } else {
                0
            };
            player_tooltip(&mut b, profile, scroll, mouse, w, h);
        }
        if self.screen == Screen::Multiplayer && self.settings_error.is_empty() {
            self.draw_server_note(&mut b, w, h, mouse);
        }
        if let Some(lines) = hint_lines(self, &b, w, h, mouse) {
            // Beside the pointer and going where it goes, in the box every tooltip has.
            crate::tooltip::hint(
                &mut b,
                &lines,
                mouse.map(|v| v as i32),
                [w as i32, h as i32],
            );
        }

        self.draw_error(&mut b, w, h);
        let mut screen = std::mem::take(&mut b.mesh);
        self.chat_link_hits.borrow_mut().clear();
        if self.shows_world() {
            self.draw_chat(&mut b, w, h, chat);
        }
        if let Some(url) = &self.pending_link {
            let chat = std::mem::take(&mut b.mesh);
            b.alpha([0., 0., w, h], [0.; 3], 0.85);
            b.center("Open an external website?", w / 2., h / 2. - 56., [1.; 3]);
            b.center(
                "Only continue if you trust this link.",
                w / 2.,
                h / 2. - 42.,
                [1., 0.8, 0.3],
            );
            for (i, line) in wrap(url, &b, w - 24.).iter().take(4).enumerate() {
                b.center(line, w / 2., h / 2. - 24. + i as f32 * 9., [0.6, 0.8, 1.]);
            }
            for button in buttons(self, w, h) {
                draw_button(&mut b, &button, mouse, None, None);
            }
            screen.append(std::mem::take(&mut b.mesh));
            b.mesh = chat;
        }
        (b.mesh, screen)
    }

    /// The dirt, the darkened world or the death screen's red behind a screen.
    fn draw_background(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        if matches!(
            self.screen,
            Screen::Main
                | Screen::Username
                | Screen::LoginSettings
                | Screen::Multiplayer
                | Screen::DirectConnect
                | Screen::EditServer
                | Screen::DeleteServer
                | Screen::Connecting
                | Screen::Error
                | Screen::MissingTextures
                | Screen::Singleplayer
                | Screen::CreateWorld
                | Screen::RenameWorld
                | Screen::DeleteWorld
                | Screen::TexturePacks
                | Screen::Mods
                | Screen::ModCatalog
                | Screen::Language
                | Screen::Travelling
                | Screen::JoinFriend
                | Screen::JoinProgress
                | Screen::ModConsent
        ) || (self.screen == Screen::P2pWarning && !self.shows_world())
            || (self.screen.is_shaders() && !self.shows_world())
            || (self.screen == Screen::OpenGlWarning && !self.shows_world())
            || (self.screen.minimap_settings().is_some() && !self.shows_world())
            || (matches!(self.screen, Screen::ItemsOptions | Screen::ItemsControls)
                && !self.shows_world())
            || (matches!(
                self.screen,
                Screen::Options
                    | Screen::SoundSettings
                    | Screen::RaytracedAudio
                    | Screen::VideoSettings
                    | Screen::MultiplayerSettings
                    | Screen::OxideSettings
                    | Screen::Credits
                    | Screen::LogoText
                    | Screen::Pets
                    | Screen::Dogs
                    | Screen::Performance
                    | Screen::Detail
                    | Screen::Controls
                    | Screen::ModControls
                    | Screen::VoiceChat
                    | Screen::VoicePlayers
            ) && self.options_parent == Screen::Main)
        {
            for y in (0..h as usize).step_by(32) {
                for x in (0..w as usize).step_by(32) {
                    let start = b.mesh.vertices.len();
                    b.sprite([x as f32, y as f32, 32., 32.], [0., 0., 256., 256.], 24.);
                    for v in &mut b.mesh.vertices[start..] {
                        v.tint = [64. / 255.; 3];
                    }
                }
            }
        } else if matches!(
            self.screen,
            Screen::Pause
                | Screen::SaveLogin
                | Screen::Waypoints
                | Screen::AddWaypoint
                | Screen::Options
                | Screen::SoundSettings
                | Screen::RaytracedAudio
                | Screen::VideoSettings
                | Screen::MultiplayerSettings
                | Screen::OxideSettings
                | Screen::Credits
                | Screen::LogoText
                | Screen::Pets
                | Screen::Dogs
                | Screen::Performance
                | Screen::Detail
                | Screen::Controls
                | Screen::ModControls
                | Screen::VoiceChat
                | Screen::VoicePlayers
                | Screen::Statistics
                | Screen::Achievements
                | Screen::ItemsOptions
                | Screen::ItemsControls
                | Screen::P2pWarning
                | Screen::HostGame
                | Screen::FriendsConnection
                | Screen::OpenGlWarning
        ) || self.screen.is_shaders()
            || self.screen.minimap_settings().is_some()
        {
            // GuiScreen.drawDefaultBackground over the world.
            crate::menus::world_background(b, w, h);
        } else if matches!(self.screen, Screen::Death | Screen::Respawning) {
            // GuiGameOver: vertical ARGB gradient 60500000 -> A0803030.
            let start = b.mesh.vertices.len();
            b.alpha([0., 0., w, h], [80. / 255., 0., 0.], 96. / 255.);
            for v in &mut b.mesh.vertices[start..start + 2] {
                v.tint = [128. / 255., 48. / 255., 48. / 255.];
                v.shade = 160. / 255.;
            }
        }
    }

    /// What the current screen shows under its buttons. Returns the achievement under the pointer.
    fn draw_screen(&self, b: &mut Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) -> Option<usize> {
        // The achievement under the pointer, for its note over the button.
        let mut pointed = None;
        match self.screen {
            Screen::Sign => self.draw_sign_editor(b, w, h),
            Screen::Main => self.draw_main_menu(b, w, h),
            Screen::Username => self.draw_username(b, w, h),
            Screen::OpenGlWarning => self.draw_opengl_warning(b, w, h),
            Screen::Credits => self.draw_credits(b, w),
            Screen::Multiplayer => self.draw_server_list(b, w, h),
            Screen::SaveLogin => self.draw_save_login(b, w),
            Screen::LoginSettings => self.draw_login_settings(b, w, h),
            Screen::DeleteServer => self.draw_delete_server(b, w),
            Screen::DirectConnect => self.draw_direct_connect(b, w, h),
            // GuiCreateWorld and GuiRenameWorld.
            Screen::CreateWorld | Screen::RenameWorld => self.draw_world_form(b, w, h),
            Screen::EditServer => self.draw_edit_server(b, w, h),
            // GuiIngameMenu.drawScreen: the save notice pulses for the menu's first second.
            Screen::Pause => self.draw_pause(b, w, h),
            Screen::LogoText => self.draw_logo_text(b, w),
            Screen::Pets => self.draw_pets(b, w, h, mouse),
            Screen::Dogs => {
                use crate::pets_menu::dogs;
                dogs::draw(
                    b,
                    &dogs::Layout::new(w, h),
                    &self.pet_showcase,
                    &crate::pet::dog::breeds(),
                    (self.options.pet, self.options.pet_kitten),
                    self.dog_scroll,
                    mouse,
                );
            }
            Screen::Waypoints => self.draw_waypoints(b, w),
            Screen::VoiceChat => self.draw_voice(b, w, h),
            Screen::VoicePlayers => self.draw_voice_players(b, w),
            Screen::P2pWarning
            | Screen::HostGame
            | Screen::FriendsConnection
            | Screen::JoinFriend
            | Screen::JoinProgress
            | Screen::ModConsent => self.draw_friends(b, w, h),
            Screen::AddWaypoint => {
                b.center("Add Waypoint", w / 2., 48., [1.; 3]);
                b.text("Name this location", w / 2. - 100., 88., [0.75; 3]);
                self.text_field(b, w / 2. - 100., 104., &self.input, true);
                if let Some(([x, y, z], _)) = self.waypoint_location {
                    b.center(&format!("{x}, {y}, {z}"), w / 2., 132., [0.75; 3]);
                }
            }
            #[cfg(debug_assertions)]
            Screen::Shaders => self.draw_shaders(b, w),
            Screen::Options
            | Screen::SoundSettings
            | Screen::RaytracedAudio
            | Screen::VideoSettings
            | Screen::MultiplayerSettings
            | Screen::OxideSettings
            | Screen::Performance
            | Screen::Detail
            | Screen::Controls => self.draw_settings(b, w, h),
            // GuiSelectWorld.
            Screen::Singleplayer => self.draw_world_list(b, w, h),
            Screen::TexturePacks => self.draw_texture_packs(b, w, h),
            Screen::Mods => self.draw_mods(b, w, h),
            Screen::ModCatalog => self.draw_catalog(b, w, h),
            Screen::ModControls => self.draw_mod_controls(b, w, h),
            Screen::Language => self.draw_languages(b, w, h),
            // GuiYesNo as GuiSelectWorld asks it.
            Screen::DeleteWorld => self.draw_delete_world(b, w),
            Screen::MissingTextures => self.draw_missing_textures(b, w, h),
            // GuiStats.
            Screen::Statistics => {
                self.stats.draw(b, w, h, mouse);
                b.center("Statistics", (w / 2.).floor(), 20., [1.; 3]);
            }
            Screen::Achievements => pointed = self.map.draw(b, w, h, mouse),
            Screen::ItemsOptions => b.center("HMI Options", w / 2., 20., [1.; 3]),
            Screen::ItemsControls => {
                b.center("HMI Keybinds", w / 2., 20., [1.; 3]);
                for (i, (name, _)) in crate::item_browser::KEYS.iter().enumerate() {
                    let [x, y, _, _] = control_rect(i, w, h);
                    b.text(name, x + 76., y + 7., [1.; 3]);
                }
            }
            // GuiTabOrder draws its own list's dirt, not drawDefaultBackground.
            Screen::ItemsTabs => {
                crate::menus::browser_background(b, w, h, 32., h - 51.);
                b.center("Recipe Viewer Tab Order", w / 2., 20., [1.; 3]);
            }
            // GuiGameOver.drawScreen: the title at twice the size, then the score, which
            // nothing in Beta ever raises.
            Screen::Death => {
                let start = b.mesh.vertices.len();
                b.center("Game over!", ((w / 2.).floor() / 2.).floor(), 30., [1.; 3]);
                for vertex in &mut b.mesh.vertices[start..] {
                    vertex.position[0] *= 2.;
                    vertex.position[1] *= 2.;
                }
                b.center("Score: &e0", w / 2., 100., [1.; 3]);
            }
            Screen::Respawning => b.center("Respawning...", w / 2., 60., [1.; 3]),
            Screen::Saving => b.center("Saving world...", w / 2., h / 2., [1.; 3]),
            // LoadingScreenRenderer.setLoadingProgress: the title, what it's doing, and a bar
            // 100 wide of how far along.
            Screen::Travelling => {
                let (x, y) = ((w / 2.).floor(), (h / 2.).floor());
                b.center(self.travel.0, w / 2., y - 4. - 16., [1.; 3]);
                b.center("Building terrain", w / 2., y - 4. + 8., [1.; 3]);
                b.solid([x - 50., y + 16., 100., 2.], [128. / 255.; 3]);
                let done = f32::from(self.travel.1.min(100));
                b.solid([x - 50., y + 16., done, 2.], [128. / 255., 1., 128. / 255.]);
            }
            // GuiConnecting, then GuiDownloadTerrain once the server accepts the login.
            Screen::Connecting => b.center(
                [
                    "Connecting to the server...",
                    "Logging in...",
                    "Downloading terrain",
                    // Minecraft.func_6255_d's loading screen.
                    "Building terrain",
                ][usize::from(self.connect_stage.min(3))],
                w / 2.,
                h / 2. - 50.,
                [1.; 3],
            ),
            Screen::Error => self.draw_error_screen(b, w, h),
            _ => {}
        }
        pointed
    }

    fn draw_sign_editor(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        crate::menus::world_background(b, w, h);
        b.center("Edit sign message:", w / 2., 40., [1.; 3]);
        b.quad(
            [w / 2. - 46.875, 68.359375, 93.75, 46.875],
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            3.,
            crate::entity_mesh::skin_rectangle(crate::assets::Skin::Sign, [2, 2, 24, 12]),
            [1.; 3],
        );
        if let Some(sign) = &self.sign {
            for (i, line) in sign.lines.iter().enumerate() {
                let text = if i == sign.line
                    && (self.opened.elapsed().as_millis() / 300).is_multiple_of(2)
                {
                    format!("> {line} <")
                } else {
                    line.clone()
                };
                let start = b.mesh.vertices.len();
                b.text_plain(
                    &text,
                    -(b.width(&text) / 2.).floor(),
                    i as f32 * 10. - 20.,
                    [0.; 3],
                );
                let scale = b.scale;
                for v in &mut b.mesh.vertices[start..] {
                    v.position[0] = v.position[0] * 25. / 24. + w / 2. * scale;
                    v.position[1] = v.position[1] * 25. / 24. + 91.796875 * scale;
                }
            }
        }
    }

    fn draw_main_menu(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        match self.options.menu_logo {
            crate::settings::MenuLogo::Original => {
                // GuiMainMenu.drawScreen: the two halves of title/mclogo.png.
                let x = (w / 2.).floor() - 137.;
                b.sprite([x, 30., 155., 44.], [0., 0., 155., 44.], 25.);
                b.sprite([x + 155., 30., 155., 44.], [0., 45., 155., 44.], 25.);
            }
            crate::settings::MenuLogo::Classic => {
                classic_logo(b, w, &self.options.classic_logo_text)
            }
            crate::settings::MenuLogo::Oxide => {
                b.sprite([(w - 168.) / 2., 24., 168., 56.], [0., 0., 256., 256.], 52.)
            }
        }
        let millis = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let pulse = 1.8
            - ((millis % 1000) as f32 / 1000. * std::f32::consts::TAU)
                .sin()
                .abs()
                * 0.1;
        let scale = pulse * 100. / (b.width(&self.splash) + 32.);
        let start = b.mesh.vertices.len();
        b.center(&self.splash, 0., -8., [1., 1., 0.]);
        let (sin, cos) = (-20_f32).to_radians().sin_cos();
        for vertex in &mut b.mesh.vertices[start..] {
            let x = vertex.position[0] * scale;
            let y = vertex.position[1] * scale;
            vertex.position[0] = ((w / 2.).floor() + 90.) * b.scale + x * cos - y * sin;
            vertex.position[1] = 70. * b.scale + x * sin + y * cos;
        }
        let version = concat!("[Oxide] v", env!("CARGO_PKG_VERSION"));
        let copyright = "Not affiliated with Mojang AB";
        b.text("Minecraft Beta 1.7.3", 2., 2., [0.5; 3]);
        b.text(version, 2., h - 10., [0.5; 3]);
        b.text(copyright, w - b.width(copyright) - 2., h - 10., [1.; 3]);
    }

    fn draw_credits(&self, b: &mut Builder<'_>, w: f32) {
        let x = w / 2.;
        b.center("Credits", x, 16., [1.; 3]);
        b.center("Oxide Client contributors", x, 33., [1., 0.85, 0.45]);
        // The Legacypack credit link sits at 132..157.
        b.center("Rei's Minimap by ReiFNSK", x, 163., [1.; 3]);
        b.center("Minecraft Beta 1.7.3 by Mojang", x, 175., [1.; 3]);
        b.center("Music by C418", x, 187., [1.; 3]);
    }

    /// The server list, laid out as release 1.6.4's GuiMultiplayer and GuiSlotServer lay
    /// theirs out: the title, slots 36 high in a list 220 wide between two bands of dirt, the
    /// selected one in a grey box filled black, and in each a name, a line of description
    /// with the player count at its right, and the address. What the Legacy Tracker adds is
    /// kept in that shape: the server's icon at the slot's left, as later releases put it, a
    /// star for a featured server (one from HydraProtocol's list has none), its version, and its connection drawn as GuiSlotServer's
    /// bars.
    fn draw_server_list(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let bottom = server_list_bottom(h);
        crate::menus::browser_background(b, w, h, SERVER_LIST_TOP, bottom);
        b.center("Play Multiplayer", w / 2., 20., [1.; 3]);
        let grey = [128. / 255.; 3];
        for (i, top, _) in self.server_layout(h) {
            let server = self.servers.entry(i).unwrap();
            // GuiSlot.drawScreen: the slot's content begins two pixels inside its box.
            let (left, x) = (w / 2. - SERVER_HALF_WIDTH, w / 2. - SERVER_HALF_WIDTH + 2.);
            if self.server_selected == Some(i) {
                let width = SERVER_HALF_WIDTH * 2.;
                b.solid([left, top - 2., width, SERVER_ROW_HEIGHT], grey);
                b.solid(
                    [left + 1., top - 1., width - 2., SERVER_ROW_HEIGHT - 2.],
                    [0.; 3],
                );
            }
            let status = self.servers.statuses.get(i);
            let profile = match status {
                Some(crate::servers::Status::Profile(profile)) => Some(profile),
                _ => None,
            };
            if profile.is_some_and(|p| p.icon.is_some()) {
                b.quad(
                    [x, top, 32., 32.],
                    [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                    44.,
                    (crate::player_appearance::MAX_PLAYERS * 2 + i - self.server_scroll) as u32,
                    [1.; 3],
                );
            } else {
                // No icon: a server's rack, drawn.
                b.solid([x, top, 32., 32.], [0.16, 0.19, 0.23]);
                for row in 0..3 {
                    b.solid([x + 4., top + 6. + row as f32 * 7., 22., 4.], [0.5; 3]);
                    b.solid(
                        [x + 22., top + 7. + row as f32 * 7., 2., 2.],
                        [0.4, 0.9, 0.4],
                    );
                }
            }
            // The text begins three pixels past the icon, and ends where vanilla's does.
            let text = x + 35.;
            let right = x + 215.;
            let bars = x + 205.;
            let featured = self.servers.is_featured(i);
            if featured {
                featured_star(b, text, top);
            }
            let name_x = text + if featured { 12. } else { 0. };
            b.text(
                &fit(&server.name, b, bars - 4. - name_x),
                name_x,
                top + 1.,
                if featured { [1., 0.85, 0.3] } else { [1.; 3] },
            );
            // The second line: what the server says of itself, or how the tracker fares, and
            // at its right the players.
            let count = profile
                .map(|p| player_count(p))
                .unwrap_or_else(|| "--".into());
            let count_x = right - b.width(&count);
            let cached = profile.is_some_and(|p| p.cached);
            b.text(
                &count,
                count_x,
                top + 12.,
                if cached { [0.4; 3] } else { grey },
            );
            let (line, color) = match status {
                Some(crate::servers::Status::Profile(p)) => (
                    p.description.lines().next().unwrap_or_default().trim(),
                    grey,
                ),
                Some(crate::servers::Status::Pending) => ("Loading Legacy Tracker...", grey),
                Some(crate::servers::Status::NotListed) => ("Not listed on Legacy Tracker", grey),
                // GuiSlotServer's "Can't reach server" is dark red.
                _ => ("Legacy Tracker unavailable", [2. / 3., 0., 0.]),
            };
            b.text(&fit(line, b, count_x - 6. - text), text, top + 12., color);
            // The third line: the address, as dark as vanilla's, and the version at its right.
            let version = profile.map(|p| fit(&p.version, b, 80.)).unwrap_or_default();
            let version_x = right - b.width(&version);
            b.text(&version, version_x, top + 23., [96. / 255.; 3]);
            let address = format!(
                "{}{}",
                server.address,
                if cached { " | Cached" } else { "" }
            );
            b.text(
                &fit(&address, b, version_x - 6. - text),
                text,
                top + 23.,
                [48. / 255.; 3],
            );
            let (lit, crossed) = self.server_signal(i);
            signal_bars(b, bars, top, lit, crossed);
            if self.server_expanded == Some(i) {
                let lines = self.server_detail_lines(i, b);
                let start = self
                    .server_detail_scroll
                    .min(lines.len().saturating_sub(SERVER_DETAIL_LINES));
                let panel = top + SERVER_ROW_HEIGHT - 2.;
                b.alpha(
                    [
                        left + 2.,
                        panel,
                        SERVER_HALF_WIDTH * 2. - 4.,
                        SERVER_DETAILS_HEIGHT - 2.,
                    ],
                    [0.; 3],
                    0.35,
                );
                for (row, line) in lines
                    .iter()
                    .skip(start)
                    .take(SERVER_DETAIL_LINES)
                    .enumerate()
                {
                    b.text(line, x + 4., panel + 3. + row as f32 * 10., [0.85; 3]);
                }
                let hint = if lines.len() > SERVER_DETAIL_LINES {
                    format!(
                        "Scroll: {}-{}/{}",
                        start + 1,
                        (start + SERVER_DETAIL_LINES).min(lines.len()),
                        lines.len()
                    )
                } else {
                    String::new()
                };
                b.text(&hint, x + 4., panel + SERVER_DETAILS_HEIGHT - 15., [0.6; 3]);
            }
        }
        if self.server_max_scroll(h) > 0 {
            // GuiSlot's scroll bar: black, with a grey thumb lit along its top and left.
            let (track, top, thumb) = self.server_bar(h);
            let x = w / 2. + SERVER_BAR_X;
            b.solid([x, SERVER_LIST_TOP, 6., track], [0.; 3]);
            b.solid([x, top, 6., thumb], grey);
            b.solid([x, top, 5., thumb - 1.], [192. / 255.; 3]);
        }
    }

    /// The note for the connection bars under the pointer, as GuiSlotServer's lag tooltip is:
    /// how the Legacy Tracker fares for that server.
    fn draw_server_note(&self, b: &mut Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) {
        let Some(i) = self.server_layout(h).into_iter().find_map(|(i, top, _)| {
            // Four pixels about the bars, as GuiSlotServer has it.
            let bars = w / 2. - SERVER_HALF_WIDTH + 2. + 205.;
            inside(mouse, [bars - 4., top - 4., 18., 16.]).then_some(i)
        }) else {
            return;
        };
        let note = match self.servers.statuses.get(i) {
            Some(crate::servers::Status::Profile(p)) if p.hydra => "Online with HydraProtocol",
            Some(crate::servers::Status::Profile(p)) if p.cached => "Legacy Tracker's last answer",
            Some(crate::servers::Status::Profile(_)) => "Listed on Legacy Tracker",
            Some(crate::servers::Status::Pending) => "Polling..",
            Some(crate::servers::Status::NotListed) => "Not listed on Legacy Tracker",
            _ => "(no connection)",
        };
        crate::tooltip::draw(b, &[note], mouse.map(|v| v as i32), [w as i32, h as i32]);
    }

    fn draw_save_login(&self, b: &mut Builder<'_>, w: f32) {
        b.center("Save this login?", w / 2., 45., [1.; 3]);
        b.center(&fit(&self.login_server, b, w - 16.), w / 2., 72., [0.8; 3]);
        b.center(
            &format!("Player: {}", self.login_username),
            w / 2.,
            86.,
            [0.8; 3],
        );
        b.center(
            "Use this password to log in next time?",
            w / 2.,
            111.,
            [1.; 3],
        );
        b.center(
            "Saved only if you choose Save Password.",
            w / 2.,
            125.,
            [0.7; 3],
        );
    }

    fn draw_login_settings(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        b.center("Auto Login", w / 2., 20., [1.; 3]);
        b.center(&fit(&self.login_server, b, w - 16.), w / 2., 40., [0.8; 3]);
        b.center(
            &format!("Player: {}", self.login_username),
            w / 2.,
            53.,
            [0.8; 3],
        );
        b.text(
            if self.login_saved {
                "New password (blank keeps saved)"
            } else {
                "Password"
            },
            w / 2. - 100.,
            77.,
            [0.65; 3],
        );
        let masked = "*".repeat(self.input.len());
        self.text_field(b, w / 2. - 100., 90., &masked, true);
        if !self.login_notice.is_empty() {
            b.center(&self.login_notice, w / 2., h - 68., [0.75; 3]);
        }
    }

    fn draw_delete_server(&self, b: &mut Builder<'_>, w: f32) {
        b.center("Remove this saved server?", w / 2., 75., [1.; 3]);
        if let Some(server) = self.server_selected.and_then(|i| self.servers.entry(i)) {
            b.center(
                &server.name.chars().take(44).collect::<String>(),
                w / 2.,
                95.,
                [0.7; 3],
            );
        }
    }

    fn draw_direct_connect(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        // GuiMultiplayer.drawScreen, under this client's own title.
        let (top, note) = ((h / 4.).floor(), [160. / 255.; 3]);
        b.center("Direct Connect", w / 2., top - 40., [1.; 3]);
        b.text(
            "Minecraft Multiplayer is currently not finished, but there",
            w / 2. - 140.,
            top,
            note,
        );
        b.text(
            "is some buggy early testing going on.",
            w / 2. - 140.,
            top + 9.,
            note,
        );
        b.text(
            "Enter the IP of a server to connect to it:",
            w / 2. - 140.,
            top + 36.,
            note,
        );
        b.solid([w / 2. - 101., top + 57., 202., 22.], note);
        b.solid([w / 2. - 100., top + 58., 200., 20.], [0.; 3]);
        b.text(
            &self.shown_input(&self.address, 31),
            w / 2. - 96.,
            top + 64.,
            [224. / 255.; 3],
        );
    }

    fn draw_world_form(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let creating = self.screen == Screen::CreateWorld;
        let middle = (w / 2.).floor();
        let label = [160. / 255.; 3];
        let title = if creating {
            "Create New World"
        } else {
            "Rename World"
        };
        b.center(title, middle, (h / 4.).floor() - 60. + 20., [1.; 3]);
        b.text("World Name", middle - 100., 47., label);
        self.text_field(
            b,
            middle - 100.,
            60.,
            &self.world_name,
            self.name_focus || !creating,
        );
        if creating {
            let folder = crate::singleplayer::folder_name(
                &crate::singleplayer::worlds_root(),
                &self.world_name,
            );
            b.text(
                &format!("Will be saved in: {folder}"),
                middle - 100.,
                85.,
                label,
            );
            b.text("Seed for the World Generator", middle - 100., 104., label);
            b.text("Leave blank for a random seed", middle - 100., 140., label);
            self.text_field(b, middle - 100., 116., &self.world_seed, !self.name_focus);
        }
    }

    fn draw_edit_server(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        b.center(
            if self.server_edit.is_some() {
                "Edit Server"
            } else {
                "Add Server"
            },
            w / 2.,
            h / 2. - 84.,
            [1.; 3],
        );
        b.text("Server name", w / 2. - 100., h / 2. - 56., [0.65; 3]);
        b.text("Server address", w / 2. - 100., h / 2. - 16., [0.65; 3]);
        for (field, y, active) in [
            (&self.server_name, h / 2. - 44., self.name_focus),
            (&self.address, h / 2. - 4., !self.name_focus),
        ] {
            b.solid(
                [w / 2. - 101., y - 1., 202., 22.],
                [if active { 1. } else { 0.5 }; 3],
            );
            b.solid([w / 2. - 100., y, 200., 20.], [0.; 3]);
            let shown = if active {
                self.shown_input(field, 31)
            } else {
                tail(field, 32)
            };
            b.text(&shown, w / 2. - 96., y + 6., [1.; 3]);
        }
    }

    fn draw_pause(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let ticks = self.opened.elapsed().as_secs_f32() * 20.;
        if ticks < 20. {
            let pulse = ((ticks % 10.) / 10. * std::f32::consts::TAU).sin() * 0.2 + 0.8;
            b.text(
                "Saving level..",
                8.,
                h - 16.,
                [(255. * pulse).floor() / 255.; 3],
            );
        }
        b.center("Game menu", w / 2., 40., [1.; 3]);
    }

    /// The Pets screen under its buttons: `pets_menu` draws the pets and the colors, and the
    /// name is typed in a text field as every name is.
    fn draw_pets(&self, b: &mut Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) {
        let layout = crate::pets_menu::Layout::new(w, h);
        crate::pets_menu::draw(
            b,
            &layout,
            &self.pet_showcase,
            (self.options.pet, self.options.pet_kitten),
            &crate::pet::name_text(&self.input),
            mouse,
        );
        let [x, y] = layout.field();
        self.text_field(b, x, y, &self.input, true);
        if self.pet_unpermitted {
            // On the name's caption line, after the caption.
            b.text(
                "Needs oxide.pets on this server",
                x + 36.,
                y - 12.,
                [1., 0.66, 0.33],
            );
        }
    }

    /// The keys the Controls screen shows, in order.
    pub(super) fn control_page(&self) -> &'static [usize] {
        if self.more_controls {
            &MORE_CONTROLS
        } else {
            &CONTROL_ORDER
        }
    }

    fn draw_username(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let top = (h / 4.).floor();
        b.center("Choose a username", w / 2., top - 20., [1.; 3]);
        b.center(
            "Other players will see you by this name.",
            w / 2.,
            top,
            [0.75; 3],
        );
        self.text_field(b, w / 2. - 100., top + 22., &self.input, true);
        b.center(
            "1 to 16 letters, numbers and underscores",
            w / 2.,
            top + 52.,
            [0.75; 3],
        );
    }

    fn draw_opengl_warning(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        use crate::settings::GraphicsBackend::OpenGl;
        let top = (h / 4.).floor();
        b.center("You are using OpenGL", w / 2., top - 30., [1., 0.67, 0.]);
        let advice = if self.graphics_backend_override == Some(OpenGl) {
            "To change it, remove --graphics-backend opengl from the launch options."
        } else if self.graphics_backend_override.is_none()
            && self.startup_graphics_backend == OpenGl
        {
            "To change it, set Renderer in Options > Video Settings, then restart the game."
        } else {
            "No other renderer could start on this system. Updating your graphics drivers may help."
        };
        let text = format!(
            "OpenGL can lower or improve performance depending on your hardware. Newer \
             hardware will benefit from {}.\n\n{advice}",
            crate::settings::MODERN_RENDERERS
        );
        for (i, line) in wrap_words(&text, b, (w - 20.).min(320.)).iter().enumerate() {
            b.center(line, w / 2., top - 10. + i as f32 * 10., [1.; 3]);
        }
    }

    fn draw_logo_text(&self, b: &mut Builder<'_>, w: f32) {
        b.center("Classic 3D Logo Text", w / 2., 20., [1.; 3]);
        classic_logo(b, w, &crate::settings::logo_text(&self.input));
        b.text("Text (up to 20 characters)", w / 2. - 100., 108., [0.75; 3]);
        self.text_field(b, w / 2. - 100., 124., &self.input, true);
        b.center(
            "Letters, numbers, spaces and - . ! ?",
            w / 2.,
            156.,
            [0.75; 3],
        );
    }

    fn draw_waypoints(&self, b: &mut Builder<'_>, w: f32) {
        b.center("Waypoints", w / 2., 20., [1.; 3]);
        if self.waypoint_rows.is_empty() {
            b.center("No waypoints yet", w / 2., 72., [0.75; 3]);
        }
        for (row, label) in self
            .waypoint_rows
            .iter()
            .skip(self.waypoint_page * 5)
            .take(5)
            .enumerate()
        {
            let label = fit(label, b, 212.);
            b.text(&label, w / 2. - 142., 48. + row as f32 * 23., [1.; 3]);
        }
    }

    #[cfg(debug_assertions)]
    fn draw_shaders(&self, b: &mut Builder<'_>, w: f32) {
        b.center("Shaders (Debug)", w / 2., 20., [1.; 3]);
        b.center(
            "Preview passes; full packs are incomplete",
            w / 2.,
            36.,
            [0.85, 0.75, 0.4],
        );
        let active = self
            .debug_shaders
            .active
            .as_ref()
            .map_or("Off", |entry| entry.name.as_str());
        b.center(
            &fit(&format!("Preview: {active}"), b, w - 20.),
            w / 2.,
            52.,
            [0.75; 3],
        );
        for (line, text) in wrap(&self.debug_shaders.notice, b, w - 20.)
            .iter()
            .take(2)
            .enumerate()
        {
            b.center(text, w / 2., 68. + line as f32 * 9., [0.75; 3]);
        }
        if self.debug_shaders.entries.is_empty() {
            b.center("No files in shaderpacks", w / 2., 100., [0.75; 3]);
        }
    }

    fn draw_settings(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let title = match self.screen {
            Screen::Options => "Options",
            Screen::SoundSettings => "Music & Sound Options",
            Screen::RaytracedAudio => "Raytraced Audio",
            Screen::VideoSettings => "Video Settings",
            Screen::OxideSettings => "Oxide Settings",
            Screen::MultiplayerSettings => "Multiplayer Settings",
            Screen::Performance => "Performance",
            Screen::Detail => "Distance & Detail",
            _ => "Controls",
        };
        b.text(
            title,
            (w / 2.).floor() - (b.width(title) / 2.).floor(),
            match self.screen {
                Screen::MultiplayerSettings => 10.,
                Screen::SoundSettings => 15.,
                // Over keys raised to fit an eighth row.
                Screen::VideoSettings
                | Screen::OxideSettings
                | Screen::Performance
                | Screen::Controls => 16.,
                _ => 20.,
            },
            [1.; 3],
        );
        if self.screen == Screen::MultiplayerSettings {
            b.center("Chat Settings", w / 2., h / 6. - 12., [1.; 3]);
            b.center("Player Appearance", w / 2., h / 6. + 124., [1.; 3]);
            if !self.appearance_cache_notice.is_empty() {
                b.center(
                    &self.appearance_cache_notice,
                    w / 2.,
                    h / 6. + 159.,
                    [0.75; 3],
                );
            }
        }
        if self.screen == Screen::Performance {
            for (row, notice) in self.performance_notices().into_iter().flatten().enumerate() {
                b.center(
                    notice,
                    w / 2. + 80.,
                    performance_slider_y(h) - 23. + row as f32 * 10.,
                    [0.75; 3],
                );
            }
        }
        if self.screen == Screen::Controls {
            // GuiControls.drawScreen: action labels sit beside the 70-pixel key buttons.
            for (row, &index) in self.control_page().iter().enumerate() {
                let [x, y, _, _] = controls_rect(row, w, h);
                b.text(crate::settings::CONTROLS[index].0, x + 76., y + 7., [1.; 3]);
            }
        }
    }

    /// The mods' keys: what each does beside its button, as the Controls screen has it.
    fn draw_mod_controls(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        b.center("Mod Keys", w / 2., 20., [1.; 3]);
        let first = self.mod_keys_page * MOD_KEYS_SHOWN;
        let shown = self.mod_keys.iter().skip(first).take(MOD_KEYS_SHOWN);
        for (row, key) in shown.enumerate() {
            let [x, y, _, _] = control_rect(row, w, h);
            for (text, down, shade) in [(&key.label, 1., 1.), (&key.from, 11., 0.6)] {
                let mut text = text.clone();
                // Two to a row: a long name is cut short of the next one's button.
                while b.width(&text) > 82. {
                    text.pop();
                }
                b.text(&text, x + 76., y + down, [shade; 3]);
            }
        }
        let hint = if self.settings_error.is_empty() {
            "Press Delete for no key"
        } else {
            &self.settings_error
        };
        b.center(hint, w / 2., (h / 6.).floor() + 194., [0.75; 3]);
    }

    /// GuiTabOrder's arrows on its rows' buttons, and GuiOptionsHMI's tooltip once the
    /// pointer has kept within 5 of one place for 700 ms.
    fn draw_item_screens_over(&self, b: &mut Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) {
        if self.screen == Screen::ItemsTabs {
            for button in buttons(self, w, h) {
                if let Action::ItemsTabMove(_, down) = button.action {
                    let [x, y, ..] = button.rect.map(|v| v as i32);
                    let art = if down {
                        &crate::item_browser::DOWN
                    } else {
                        &crate::item_browser::UP
                    };
                    crate::item_browser::icon(b, [x, y], art, [224. / 255.; 3]);
                }
            }
        }
        if self.screen != Screen::ItemsOptions {
            return;
        }
        let p = mouse.map(|v| v.floor() as i32);
        let (last, since) = self.item_still.get();
        if (p[0] - last[0]).abs() > 5 || (p[1] - last[1]).abs() > 5 {
            self.item_still.set((p, Instant::now()));
            return;
        }
        if since.elapsed() < std::time::Duration::from_millis(700) {
            return;
        }
        let tip = buttons(self, w, h)
            .into_iter()
            .rfind(|button| button.enabled && inside(mouse, button.rect))
            .and_then(|button| item_option_tip(button.action));
        let Some(lines) = tip else {
            return;
        };
        let n = lines.len() as f32;
        let x = (w / 2.).floor() - 150.;
        let mut y = (h / 6.).floor() - 5.;
        if p[1] as f32 <= y + 98. {
            y += 182. - 11. * n;
        }
        b.alpha([x, y, 300., 11. * n + 6.], [0.; 3], 224. / 255.);
        for (i, line) in lines.iter().enumerate() {
            b.text(line, x + 5., y + 5. + i as f32 * 11., [221. / 255.; 3]);
        }
    }

    fn draw_world_list(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let l = crate::menus::Layout::worlds(w, h, self.world_rows.len());
        crate::menus::worlds(b, &l, self.list.scrolled, &self.world_rows, self.selected);
        b.center("Select World", (w / 2.).floor(), 20., [1.; 3]);
        if !self.settings_error.is_empty() {
            b.center(&self.settings_error, w / 2., h - 64., [1., 0.4, 0.4]);
        }
    }

    fn draw_texture_packs(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let l = crate::menus::Layout::texture_packs(w, h, self.packs.len());
        crate::menus::texture_packs(b, &l, self.list.scrolled, &self.packs, self.selected);
        b.center("Select Texture Pack", (w / 2.).floor(), 16., [1.; 3]);
        b.center(
            "(Place texture pack files here)",
            (w / 2.).floor() - 77.,
            h - 26.,
            [128. / 255.; 3],
        );
        if !self.settings_error.is_empty() {
            b.center(&self.settings_error, w / 2., h - 12., [1., 0.4, 0.4]);
        }
    }

    /// The Mods screen: the list under its title, what to do when it is empty, and a line
    /// between the list and the buttons when something needs saying.
    fn draw_mods(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let l = crate::menus::Layout::mods(w, h, self.mods.len());
        crate::menus::mods(b, &l, self.list.scrolled, &self.mods);
        let middle = (w / 2.).floor();
        b.center("Mods", middle, 16., [1.; 3]);
        if self.mods.is_empty() {
            let y = ((l.top + l.bottom) / 2.).floor();
            b.center("No mods installed", middle, y - 10., [1.; 3]);
            b.center(
                "Open the mods folder and put a mod's folder in it.",
                middle,
                y + 2.,
                [128. / 255.; 3],
            );
        }
        if !self.mods_notice.is_empty() {
            let notice = crate::hud::fit(&self.mods_notice, b, w - 8.);
            b.center(&notice, middle, h - 62., [1., 0.4, 0.4]);
        }
    }

    /// Get Mods: the repository's mods, and under them what is happening or where they are from.
    fn draw_catalog(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let l = crate::menus::Layout::catalog(w, h, self.catalog.len());
        crate::menus::catalog(
            b,
            &l,
            self.list.scrolled,
            &self.catalog,
            self.catalog_selected,
        );
        let middle = (w / 2.).floor();
        b.center("Get Mods", middle, 16., [1.; 3]);
        if self.catalog.is_empty() {
            let y = ((l.top + l.bottom) / 2.).floor();
            let empty = if self.catalog_busy {
                "Reading the list of mods..."
            } else {
                "No mods to show"
            };
            b.center(empty, middle, y - 4., [128. / 255.; 3]);
        }
        let (notice, color) = match &self.catalog_notice {
            (notice, _) if notice.is_empty() => (catalog_source(), [128. / 255.; 3]),
            (notice, true) => (notice.clone(), [1., 0.4, 0.4]),
            (notice, false) => (notice.clone(), [1.; 3]),
        };
        let notice = crate::hud::fit(&notice, b, w - 8.);
        b.center(&notice, middle, h - 62., color);
    }

    /// GuiLanguage: the list, its title, and the warning under it (or what is being
    /// fetched).
    fn draw_languages(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let l = crate::menus::Layout::languages(w, h, self.languages.len());
        let code = crate::lang::active_code();
        let chosen = self
            .languages
            .iter()
            .position(|language| language.code == self.options.language)
            .or_else(|| self.languages.iter().position(|l| l.code == code));
        crate::menus::languages(b, &l, self.list.scrolled, &self.languages, chosen);
        let middle = (w / 2.).floor();
        b.center("Language...", middle, 16., [1.; 3]);
        let note = if self.language_notice.is_empty() {
            // options.languageWarning is a format string: its percent sign is doubled.
            let warning = crate::lang::key("options.languageWarning").map_or_else(
                || "Language translations may not be 100% accurate".to_owned(),
                |warning| warning.replace("%%", "%"),
            );
            format!("({warning})")
        } else {
            self.language_notice.clone()
        };
        b.center(&note, middle, h - 56., [128. / 255.; 3]);
    }

    fn draw_delete_world(&self, b: &mut Builder<'_>, w: f32) {
        let middle = (w / 2.).floor();
        b.center(
            "Are you sure you want to delete this world?",
            middle,
            70.,
            [1.; 3],
        );
        if let Some(world) = self.selected.and_then(|i| self.world_rows.get(i)) {
            b.center(
                &format!("'{}' will be lost forever! (A long time!)", world.name),
                middle,
                90.,
                [1.; 3],
            );
        }
    }

    fn draw_missing_textures(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let middle = (w / 2.).floor();
        let top = (h / 4.).floor();
        b.center("Textures missing", middle, top - 30., [1., 1., 85. / 255.]);
        let reason = if crate::settings::offline() {
            "Offline mode is on, so the default textures were not downloaded."
        } else {
            "The default textures could not be downloaded. Check your internet connection."
        };
        let text = format!(
            "{reason}\nThe game cannot continue until a texture pack is added.\n\
             Put a Beta 1.7.3 texture pack (.zip) in the texture pack folder, then press Try again."
        );
        let mut y = top - 12.;
        let width = (w - 20.).min(320.);
        for line in wrap_words(&text, b, width).iter().take(6) {
            b.center(line, middle, y, [1.; 3]);
            y += 10.;
        }
        // Long paths break after a separator rather than inside a folder name.
        let separator = std::path::MAIN_SEPARATOR.to_string();
        let folder = crate::assets::texture_pack_folder()
            .display()
            .to_string()
            .replace(&separator, &format!("{separator} "));
        for line in wrap_words(&folder, b, width).iter().take(3) {
            let line = line.replace(&format!("{separator} "), &separator);
            b.center(&line, middle, y + 2., [160. / 255.; 3]);
            y += 10.;
        }
    }

    fn draw_error_screen(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let title = if self.connect_failed {
            "Failed to connect to the server"
        } else {
            "Disconnected"
        };
        b.center(title, w / 2., h / 2. - 50., [1.; 3]);
        for (i, line) in wrap(&self.error, b, 300.).iter().take(5).enumerate() {
            b.center(line, w / 2., h / 2. - 10. + i as f32 * 10., [1.; 3]);
        }
    }

    fn draw_minimap_panel(
        &self,
        b: &mut Builder<'_>,
        w: f32,
        h: f32,
        local_look: Option<crate::player_appearance::Look>,
    ) {
        if let Some((title, settings)) = self.screen.minimap_settings() {
            let hub = self.screen == Screen::MinimapSettings;
            let [x, y, width, height] = minimap_panel(w, h, settings, self.screen);
            b.solid([x, y, width, height], [0.045, 0.08, 0.10]);
            b.solid([x, y, 3., height], [0.25, 0.68, 0.70]);
            b.text(title, x + 10., y + 8., [0.80, 0.94, 0.95]);
            if hub {
                let first = crate::settings::MINIMAP_BINDINGS.start;
                let [zoom, large, waypoint] =
                    [1, 2, 3].map(|i| key_name(self.options.bindings[first + i]));
                let shortcuts = format!("{zoom} Zoom   {large} Large map   {waypoint} Waypoint");
                let shortcuts = fit(&shortcuts, b, width - 20.);
                b.text(&shortcuts, x + 10., y + height - 14., [0.67, 0.79, 0.81]);
            } else if self.screen == Screen::MinimapDisplay {
                let center = glam::Vec2::new(x + 73., y + height - 14.);
                b.text("Preview", x + 10., center.y - 4., [0.80, 0.94, 0.95]);
                b.solid(
                    [center.x - 14., center.y - 10., 28., 20.],
                    [0.09, 0.19, 0.22],
                );
                crate::minimap::draw_player_marker(
                    b,
                    center,
                    0.,
                    1.25,
                    self.options.map_player_marker_shape,
                    self.options.map_player_marker_color,
                    local_look,
                );
            }
        }
    }

    fn draw_buttons(
        &self,
        b: &mut Builder<'_>,
        w: f32,
        h: f32,
        mouse: [f32; 2],
        sensitivity_mouse: [f32; 2],
    ) {
        for button in buttons(self, w, h) {
            if matches!(button.action, Action::ServerSelect(_)) {
                continue;
            }
            if self.pending_link.is_some() {
                continue;
            }
            let slider = if let Action::Change(setting) = button.action {
                self.options.slider(setting)
            } else {
                None
            };
            let mouse = if button.action == Action::Change(Setting::Sensitivity) {
                sensitivity_mouse
            } else {
                mouse
            };
            if let Action::OpenCredit(url) = button.action {
                let [x, y, width, _] = button.rect;
                let center = x + width / 2.;
                let color = if inside(mouse, button.rect) {
                    [1., 1., 0.63]
                } else {
                    [0.59, 0.81, 1.]
                };
                b.center(&button.label, center, y + 3., color);
                b.center(&fit(url, b, width - 8.), center, y + 14., [0.78; 3]);
            } else if button.action == Action::OpenGlWarningToggle {
                let [x, y, width, _] = button.rect;
                let color = if inside(mouse, button.rect) {
                    [1., 1., 0.63]
                } else {
                    [1.; 3]
                };
                let left = (x + (width - 14. - b.width(&button.label)) / 2.).floor();
                crate::menus::check_box(b, left, y + 5., !self.options.opengl_warning);
                b.text(&button.label, left + 14., y + 6., color);
            } else if self.screen.minimap_settings().is_some() {
                draw_minimap_button(b, &button, mouse);
            } else if button.label.contains('\n') {
                draw_two_line_button(b, &button, mouse);
            } else {
                draw_button(b, &button, mouse, slider, self.server_expanded);
            }
            if self.screen == Screen::VideoSettings && button.action == Action::SettingsDone {
                // The row above Done, over its middle.
                let [x, y, width, _] = button.rect;
                let center = x + width / 2.;
                let notice_y = y - 18.;
                let mut notices = Vec::new();
                if let Some(backend) = self.graphics_backend_override {
                    notices.push((format!("Launch override: {}", backend.label()), [0.75; 3]));
                }
                if self.options.graphics_backend != self.startup_graphics_backend {
                    notices.push(("Restart required".into(), [0.75; 3]));
                }
                if self.warns_of_opengl() {
                    notices.push((
                        "OpenGL can lower or improve performance".into(),
                        [1., 0.67, 0.],
                    ));
                }
                // Three have to stand closer together to stay clear of the buttons.
                let step = if notices.len() > 2 { 9. } else { 10. };
                let top = notice_y - (notices.len() as f32 - 1.) * step / 2.;
                for (i, (notice, color)) in notices.iter().enumerate() {
                    b.center(notice, center, top + i as f32 * step, *color);
                }
            }
        }
    }

    /// The last error, in red at the foot of the screen or over the server list.
    fn draw_error(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        // The friends' screens have a place of their own for it.
        if !self.settings_error.is_empty()
            && self.screen != Screen::Game
            && !self.screen.is_friends()
        {
            let y = if self.screen == Screen::Multiplayer {
                b.solid(
                    [
                        w / 2. - 150.,
                        SERVER_LIST_TOP,
                        300.,
                        server_list_bottom(h) - SERVER_LIST_TOP,
                    ],
                    [0.04; 3],
                );
                70.
            } else if self.screen == Screen::MultiplayerSettings {
                h / 6. + 159.
            } else {
                h - 20.
            };
            for (i, line) in wrap(&self.settings_error, b, w - 12.)
                .iter()
                .take(2)
                .enumerate()
            {
                b.center(line, w / 2., y + i as f32 * 9., [1., 0.35, 0.35]);
            }
        }
    }

    /// GuiIngame's chat lines with their links, and the line being typed.
    fn draw_chat(
        &self,
        b: &mut Builder<'_>,
        w: f32,
        h: f32,
        chat: Option<&VecDeque<(String, Instant)>>,
    ) {
        let scale = b.scale;
        let open = matches!(self.screen, Screen::Chat | Screen::Sleep);
        let chat_scale = f32::from(self.options.chat_scale) / 100.;
        let chat_y = h - 48.;
        let chat_width = (w / chat_scale - 4.).clamp(1., f32::from(self.options.chat_width));
        let height = f32::from(if open {
            self.options.chat_focused_height
        } else {
            self.options.chat_unfocused_height
        });
        let rows = (((chat_y / chat_scale + 8.).min(height) / 9.).max(0.)) as usize;
        let opacity = f32::from(self.options.chat_opacity) / 100.;
        let mut lines = Vec::new();
        // Nothing to draw once the newest line has faded and chat is shut.
        let shown = |time: &Instant| open || time.elapsed().as_secs_f32() < 10.;
        if let Some(chat) = chat.filter(|chat| {
            self.options.chat_visible
                && opacity > 0.
                && chat.back().is_some_and(|line| shown(&line.1))
        }) {
            let mut messages = crate::chat_links::joined(chat);
            // An Oxide player's line starts with the Oxide mark only while Chat Omega is on.
            // Lines keep their mark, so turning it on shows it on those already in chat.
            if !self.options.chat_oxide_mark {
                for (message, _) in &mut messages {
                    if message.starts_with(crate::chat_sender::MARK) {
                        message.drain(..crate::chat_sender::MARK.len());
                    }
                }
            }
            for (message, time) in messages.iter().rev() {
                if shown(time) {
                    let age = time.elapsed().as_secs_f32();
                    let plain = &crate::chat_links::plain(message);
                    let mut links = if self.options.chat_links {
                        crate::chat_links::links(plain)
                    } else {
                        Vec::new()
                    };
                    // The game's own file, so it links whatever the website setting says.
                    if let Some(name) = plain
                        .strip_prefix(SCREENSHOT_SAVED)
                        .filter(|name| self.screenshots.iter().any(|shot| shot == name))
                    {
                        links = vec![(
                            plain.len() - name.len()..plain.len(),
                            SCREENSHOT_LINK.into(),
                        )];
                    }
                    let message = if self.options.chat_colors {
                        message
                    } else {
                        plain
                    };
                    let mut offset = 0;
                    let mut wrapped = Vec::new();
                    for line in wrap_chat(message, b, chat_width) {
                        let visible = crate::chat_links::plain(&line);
                        let start = offset + plain[offset..].find(&visible).unwrap_or(0);
                        let end = start + visible.len();
                        let spans: Vec<_> = links
                            .iter()
                            .flat_map(|(range, url)| {
                                let lo = range.start.max(start);
                                let hi = range.end.min(end);
                                // One underline per colour the link is drawn in.
                                let runs = if lo < hi {
                                    crate::chat_links::colors(&line, lo - start..hi - start)
                                } else {
                                    Vec::new()
                                };
                                let visible = &visible;
                                let b = &*b;
                                runs.into_iter().map(move |(run, color)| {
                                    (
                                        b.width(&visible[..run.start]),
                                        b.width(&visible[run]),
                                        url.clone(),
                                        color,
                                    )
                                })
                            })
                            .collect();
                        offset = end;
                        wrapped.push((line, spans));
                    }
                    wrapped.reverse();
                    for (line, spans) in wrapped {
                        lines.push((line, age, spans));
                    }
                }
            }
        }
        self.chat_max_scroll.set(lines.len().saturating_sub(rows));
        let scroll = self.scroll.min(self.chat_max_scroll.get());
        b.scale *= chat_scale;
        if open && rows > 0 && self.chat_max_scroll.get() > 0 {
            let height = rows as f32 * 9.;
            let top = 9. - height;
            let thumb = height * rows as f32 / lines.len() as f32;
            let y =
                top + (height - thumb) * (1. - scroll as f32 / self.chat_max_scroll.get() as f32);
            let x = chat_width - 2.;
            b.alpha([x, top, 2., height], [0.; 3], opacity * 0.5);
            b.alpha([x, y, 2., thumb], [0.7; 3], opacity);
        }
        for (i, (line, age, spans)) in lines
            .into_iter()
            .skip(if open { scroll } else { 0 })
            .take(rows)
            .enumerate()
        {
            let y = -(i as f32) * 9.;
            // GuiIngame: 200 ticks, squared fade over the final 20 ticks,
            // integer alpha, and half that alpha for the background.
            let alpha = (f32::from(chat_alpha(age, open)) * opacity).round() as u8;
            b.alpha(
                [2., y - 1., chat_width, 9.],
                [0.; 3],
                f32::from(alpha / 2) / 255.,
            );
            let start = b.mesh.vertices.len();
            b.text(&line, 2., y, [1.; 3]);
            let text_end = b.mesh.vertices.len();
            for (x, width, url, color) in spans {
                b.alpha([2. + x, y + 8., width, 1.], color, f32::from(alpha) / 255.);
                if open && self.pending_link.is_none() {
                    self.chat_link_hits.borrow_mut().push((
                        [
                            (2. + x) * chat_scale,
                            chat_y + y * chat_scale,
                            width * chat_scale,
                            9. * chat_scale,
                        ],
                        url,
                    ));
                }
            }
            if !open || alpha < 255 {
                for v in &mut b.mesh.vertices[start..text_end] {
                    // The Oxide mark is plain colour already; the letters are the font's.
                    if v.mode != 12. {
                        v.mode = 13.;
                    }
                    v.shade = f32::from(alpha) / 255.;
                }
            }
        }
        // GuiIngame anchors the scaled message list above the hotbar.
        for vertex in &mut b.mesh.vertices {
            vertex.position[1] += chat_y * scale;
        }
        b.scale = scale;
        if open {
            self.draw_chat_input(
                b,
                w,
                h,
                (self.opened.elapsed().as_millis() / 300).is_multiple_of(2),
            );
        }
    }
}

/// GuiOptionsHMI.getTooltipContent.
fn item_option_tip(action: Action) -> Option<&'static [&'static str]> {
    Some(match action {
        Action::ItemsToggle(0) => &[
            "Recipe Mode",
            "  LMB on items to see recipes and RMB to see uses",
            "Cheat Mode",
            "  LMB on items to spawn a stack and RMB to spawn 1",
            "  Also enables utility buttons",
        ],
        Action::ItemsToggle(1) => &["Show item IDs in HowManyItems overlay"],
        Action::ItemsToggle(3) => &["Automatically focus the searchbar when you press a key"],
        Action::ItemsToggle(4) => &[
            "View and configure hidden items",
            "  Click to toggle an item being hidden",
            "  Shift click to toggle items with the same ID and higher dmg",
            "  Click and drag to toggle all selected items",
            "",
            "Turn off to save config",
        ],
        Action::ItemsToggle(5) => &["Invert page scroll direction when using mouse wheel"],
        Action::ItemsTabs => &[
            "Enable/disable recipe viewer tabs",
            "Change recipe viewer tab order",
            "Change recipe viewer gui size option",
        ],
        _ => return None,
    })
}

/// Where the Get Mods screen's mods come from, for the line under its list.
fn catalog_source() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use crate::mod_catalog::{BRANCH, REPOSITORY};
        format!("From github.com/{REPOSITORY} ({BRANCH})")
    }
    #[cfg(target_arch = "wasm32")]
    {
        String::new()
    }
}
