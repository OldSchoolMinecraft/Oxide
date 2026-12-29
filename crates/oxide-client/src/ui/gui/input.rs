//! Typing and pointing: chat and text fields with their cursor, selection and history, and clicks,
//! drags, sliders and the wheel.

use super::*;

fn slider_position(x: f32, rect: [f32; 4]) -> f32 {
    ((x - rect[0] - 4.) / (rect[2] - 8.)).clamp(0., 1.)
}

impl Gui {
    pub fn click_chat_link(&mut self, cursor: [f32; 2], size: (u32, u32)) -> Option<ChatLink> {
        if !matches!(self.screen, Screen::Chat | Screen::Sleep)
            || self.pending_link.is_some()
            || !self.options.chat_visible
            || self.options.chat_opacity == 0
        {
            return None;
        }
        let p = cursor.map(|v| v / gui_size(size).0);
        let found = self
            .chat_link_hits
            .borrow()
            .iter()
            .find(|(rect, _)| inside(p, *rect))
            .map(|(_, url)| url.clone());
        let url = found?;
        if url == SCREENSHOT_LINK {
            return Some(ChatLink::Screenshots);
        }
        self.pending_link = Some(url);
        Some(ChatLink::Web)
    }
    pub fn scroll_chat(&mut self, lines: i32) {
        let max = self.chat_max_scroll.get();
        self.scroll = self
            .scroll
            .min(max)
            .saturating_add_signed(lines as isize)
            .min(max);
    }
    pub fn open_chat(&mut self, slash: bool) {
        self.pending_link = None;
        self.screen = Screen::Chat;
        self.opened = Instant::now();
        self.input = if slash { "/".into() } else { String::new() };
        self.edit_cursor = self.input.len();
        self.selection = None;
        self.history_index = self.history.len();
        self.scroll = 0;
    }
    /// Tab in chat, as release 1.6.4's GuiChat.completePlayerName: the word before the cursor
    /// becomes the first of `names` it begins (in any case, in alphabetical order), and Tab
    /// again puts the next in its place, round to the first. A name with a letter Beta's chat
    /// refuses, or one that would make the line too long, is passed over.
    pub fn complete_name(&mut self, names: &[String]) {
        if !matches!(self.screen, Screen::Chat | Screen::Sleep) {
            return;
        }
        self.selection = None;
        let cursor = self.edit_cursor.min(self.input.len());
        let mut completion = match self.name_completion.take() {
            Some(completion) if completion.line == self.input && completion.cursor == cursor => {
                completion
            }
            _ => {
                let start = self.input[..cursor].rfind(' ').map_or(0, |space| space + 1);
                let typed = self.input[start..cursor].to_lowercase();
                // What is left of the line around the name, for its length.
                let rest = self.input.encode_utf16().count()
                    - self.input[start..cursor].encode_utf16().count();
                let mut found: Vec<String> = names
                    .iter()
                    .filter(|name| {
                        name.to_lowercase().starts_with(&typed)
                            && name.chars().all(beta_character)
                            && rest + name.encode_utf16().count() <= 100
                    })
                    .cloned()
                    .collect();
                found.sort_by_key(|name| name.to_lowercase());
                found.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
                if found.is_empty() {
                    return;
                }
                NameCompletion {
                    names: found,
                    // The first Tab shows the first.
                    shown: usize::MAX,
                    start,
                    line: String::new(),
                    cursor,
                }
            }
        };
        completion.shown = completion.shown.wrapping_add(1) % completion.names.len();
        let name = &completion.names[completion.shown];
        self.input.replace_range(completion.start..cursor, name);
        self.edit_cursor = completion.start + name.len();
        completion.line = self.input.clone();
        completion.cursor = self.edit_cursor;
        self.name_completion = Some(completion);
    }
    pub fn open_sleep_chat(&mut self) {
        self.screen = Screen::Sleep;
        self.opened = Instant::now();
    }
    pub fn submitted(&mut self) -> String {
        let text = self.input.trim().to_owned();
        if !crate::auto_login::is_login_command(&text)
            && !text.is_empty()
            && self.history.last() != Some(&text)
        {
            self.history.push(text.clone());
        }
        self.input.clear();
        self.screen = Screen::Game;
        self.scroll = 0;
        text
    }
    /// GuiIngameMenu, opened afresh: its "Saving level.." counts from here.
    pub fn pause(&mut self, own_world: bool) {
        self.screen = Screen::Pause;
        self.own_world = own_world;
        self.opened = Instant::now();
    }
    pub fn focus(&mut self, name: bool) {
        // GuiTextField.setFocused starts the cursor's blink over.
        self.opened = Instant::now();
        self.name_focus = name;
        self.edit_cursor = self.field().len();
        self.selection = None;
    }
    pub fn select_all(&mut self) {
        self.selection = Some(0);
        self.edit_cursor = self.field().len();
    }
    fn selected_range(&mut self) -> Option<std::ops::Range<usize>> {
        let anchor = self.selection?;
        let end = self.edit_cursor.min(self.field().len());
        let anchor = anchor.min(self.field().len());
        (anchor != end).then_some(anchor.min(end)..anchor.max(end))
    }
    pub fn selected_text(&mut self) -> Option<String> {
        let range = self.selected_range()?;
        Some(self.field()[range].to_owned())
    }
    pub fn remove_selection(&mut self) -> bool {
        let Some(range) = self.selected_range() else {
            self.selection = None;
            return false;
        };
        self.edit_cursor = range.start;
        self.field().replace_range(range, "");
        self.selection = None;
        true
    }
    pub fn move_cursor(&mut self, key: winit::keyboard::KeyCode, extend: bool) {
        use winit::keyboard::KeyCode;
        let length = self.field().len();
        let current = self.edit_cursor.min(length);
        if !extend
            && matches!(key, KeyCode::ArrowLeft | KeyCode::ArrowRight)
            && let Some(range) = self.selected_range()
        {
            self.edit_cursor = if key == KeyCode::ArrowLeft {
                range.start
            } else {
                range.end
            };
            self.selection = None;
            return;
        }
        if extend {
            self.selection.get_or_insert(current);
        } else {
            self.selection = None;
        }
        self.edit_cursor = match key {
            KeyCode::Home => 0,
            KeyCode::End => length,
            KeyCode::ArrowLeft => self.field()[..current]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i),
            KeyCode::ArrowRight => {
                current
                    + self.field()[current..]
                        .chars()
                        .next()
                        .map_or(0, char::len_utf8)
            }
            _ => current,
        };
    }
    pub fn text(&mut self, text: &str) {
        let naming = matches!(self.screen, Screen::CreateWorld | Screen::RenameWorld);
        let limit = if self.screen == Screen::AddWaypoint {
            24
        } else if self.screen == Screen::LogoText {
            20
        } else if self.screen == Screen::Username {
            16
        } else if self.screen == Screen::Pets {
            crate::pet::NAME_LENGTH
        } else if self.screen == Screen::LoginSettings {
            93
        } else if matches!(self.screen, Screen::Chat | Screen::Sleep) {
            100
        } else if naming && self.name_focus {
            // GuiTextField.setMaxStringLength(32) on a world's name.
            32
        } else if matches!(self.screen, Screen::FriendsConnection | Screen::JoinFriend) {
            self.friends_limit()
        } else {
            255
        };
        if self.replaces_invite(text) {
            self.select_all();
        }
        self.remove_selection();
        let beta_only =
            naming || matches!(self.screen, Screen::Chat | Screen::Sleep | Screen::Sign);
        for c in text
            .chars()
            .filter(|&c| !c.is_control() && c != '§' && (!beta_only || beta_character(c)))
        {
            if self.screen == Screen::LogoText
                && !(c.is_ascii_alphanumeric() || " -.!?".contains(c))
            {
                continue;
            }
            if self.screen == Screen::Username && !(c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            // No invite or address has a space in it; a pasted one may have been wrapped.
            if matches!(self.screen, Screen::FriendsConnection | Screen::JoinFriend)
                && c.is_whitespace()
            {
                continue;
            }
            if self.field().encode_utf16().count() + c.len_utf16() <= limit {
                let at = self.edit_cursor.min(self.field().len());
                self.field().insert(at, c);
                self.edit_cursor = at + c.len_utf8();
            }
        }
    }
    pub fn backspace(&mut self) {
        if self.remove_selection() {
            return;
        }
        let end = self.edit_cursor.min(self.field().len());
        let start = self.field()[..end]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        self.field().replace_range(start..end, "");
        self.edit_cursor = start;
    }
    pub fn delete(&mut self) {
        if self.remove_selection() {
            return;
        }
        let at = self.edit_cursor.min(self.field().len());
        let n = self.field()[at..].chars().next().map_or(0, char::len_utf8);
        self.field().replace_range(at..at + n, "");
    }
    pub(super) fn shown_input(&self, text: &str, limit: usize) -> String {
        self.shown_field(text, limit, true)
    }
    /// A text field's contents around the cursor, with or without the cursor's underscore.
    pub(super) fn shown_field(&self, text: &str, limit: usize, underscore: bool) -> String {
        let cursor = self.edit_cursor.min(text.len());
        let before: String = text[..cursor]
            .chars()
            .rev()
            .take(limit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let used = before.chars().count();
        format!(
            "{before}{}{}",
            if underscore { "_" } else { "" },
            text[cursor..]
                .chars()
                .take(limit.saturating_sub(used))
                .collect::<String>()
        )
    }
    fn field(&mut self) -> &mut String {
        if matches!(
            self.screen,
            Screen::Chat
                | Screen::Sleep
                | Screen::LoginSettings
                | Screen::LogoText
                | Screen::Pets
                | Screen::AddWaypoint
                | Screen::Username
        ) {
            &mut self.input
        } else if matches!(self.screen, Screen::FriendsConnection | Screen::JoinFriend) {
            self.friends_field()
        } else if self.screen == Screen::CreateWorld {
            if self.name_focus {
                &mut self.world_name
            } else {
                &mut self.world_seed
            }
        } else if self.screen == Screen::RenameWorld {
            &mut self.world_name
        } else if self.screen == Screen::EditServer && self.name_focus {
            &mut self.server_name
        } else {
            &mut self.address
        }
    }
    pub fn history(&mut self, up: bool) {
        if !matches!(self.screen, Screen::Chat | Screen::Sleep) {
            return;
        }
        self.history_index = if up {
            self.history_index.saturating_sub(1)
        } else {
            (self.history_index + 1).min(self.history.len())
        };
        self.input = self
            .history
            .get(self.history_index)
            .cloned()
            .unwrap_or_default();
        self.edit_cursor = self.input.len();
        self.selection = None;
    }
    /// The category whose volume slider is held.
    pub fn held_volume(&self) -> Option<crate::sound_rules::Category> {
        match self.active_slider {
            Some((Setting::Volume(category), _)) => Some(category),
            _ => None,
        }
    }
    /// Ends the drag and reports whether this slider saves on release.
    pub fn release_slider(&mut self) -> bool {
        self.active_slider
            .take()
            .is_some_and(|(setting, _)| setting != Setting::Sensitivity)
    }
    pub fn cancel_sensitivity_drag(&mut self) {
        if matches!(self.active_slider, Some((Setting::Sensitivity, _))) {
            self.active_slider = None;
        }
    }
    pub fn sample_sensitivity_drag(&mut self, cursor: [f32; 2], size: (u32, u32)) {
        // GuiSlider.mouseDragged: sample the current pointer as the button is drawn.
        if let Some((Setting::Sensitivity, rect)) = self.active_slider {
            if self.screen != Screen::Options {
                self.active_slider = None;
                return;
            }
            let x = sensitivity_pointer(cursor, size, gui_size(size).1)[0];
            self.options
                .set_slider(Setting::Sensitivity, slider_position(x, rect));
        }
    }
    pub fn drag_slider(&mut self, cursor: [f32; 2], size: (u32, u32)) -> bool {
        let Some((setting, rect)) = self.active_slider else {
            return false;
        };
        if setting == Setting::Sensitivity {
            return false;
        }
        let scale = gui_size(size).0;
        self.options
            .set_slider(setting, slider_position(cursor[0] / scale, rect));
        true
    }
    /// The middle of each button that can be pressed, for a controller's d-pad.
    pub fn button_centers(&self, (w, h): (f32, f32)) -> Vec<[f32; 2]> {
        buttons(self, w, h)
            .into_iter()
            .filter(|b| b.enabled)
            .map(|b| [b.rect[0] + b.rect[2] / 2., b.rect[1] + b.rect[3] / 2.])
            .collect()
    }
    pub fn click(&mut self, cursor: [f32; 2], size: (u32, u32)) -> Option<Action> {
        let (scale, (w, h)) = gui_size(size);
        let p = cursor.map(|v| v / scale);
        if self.screen == Screen::EditServer {
            if inside(p, [w / 2. - 100., h / 2. - 44., 200., 20.]) {
                self.focus(true);
            }
            if inside(p, [w / 2. - 100., h / 2. - 4., 200., 20.]) {
                self.focus(false);
            }
        }
        if self.screen == Screen::CreateWorld {
            let left = (w / 2.).floor() - 100.;
            if inside(p, [left, 60., 200., 20.]) {
                self.focus(true);
            }
            if inside(p, [left, 116., 200., 20.]) {
                self.focus(false);
            }
        }
        // GuiSlot takes the press before the buttons below it do.
        use crate::menus::Press;
        match self.screen {
            Screen::Singleplayer => {
                let l = crate::menus::Layout::worlds(w, h, self.world_rows.len());
                if let Press::Slot(row, again) = self.list.press(&l, p) {
                    self.selected = Some(row);
                    return again.then_some(Action::PlayWorld);
                }
            }
            Screen::TexturePacks => {
                let l = crate::menus::Layout::texture_packs(w, h, self.packs.len());
                if let Press::Slot(row, _) = self.list.press(&l, p) {
                    return Some(Action::Select(row));
                }
            }
            // A click chooses a mod; a second on it installs it.
            Screen::ModCatalog => {
                let l = crate::menus::Layout::catalog(w, h, self.catalog.len());
                if let Press::Slot(row, again) = self.list.press(&l, p) {
                    self.catalog_selected = Some(row);
                    return again.then_some(Action::CatalogInstall);
                }
            }
            // A click anywhere on a mod's row ticks its box, or clears it.
            Screen::Mods => {
                let l = crate::menus::Layout::mods(w, h, self.mods.len());
                if let Press::Slot(row, _) = self.list.press(&l, p) {
                    return Some(Action::CheckMod(row));
                }
            }
            Screen::Language => {
                let l = crate::menus::Layout::languages(w, h, self.languages.len());
                if let Press::Slot(row, _) = self.list.press(&l, p) {
                    return Some(Action::PickLanguage(row));
                }
            }
            Screen::Statistics => {
                let l = self.stats.layout(w, h);
                let tab = self.stats.tab;
                if let Press::Header(x) = self.stats.lists[tab].press(&l, p)
                    && self.stats.header(x)
                {
                    return Some(Action::StatsSort);
                }
            }
            Screen::Achievements => self.map.press(p, w, h),
            _ => {}
        }
        if self.screen == Screen::Multiplayer && self.server_max_scroll(h) > 0 {
            let (track, top, thumb) = self.server_bar(h);
            if inside(p, [w / 2. + SERVER_BAR_X, SERVER_LIST_TOP, 6., track]) {
                self.server_scroll_grab = Some(if p[1] >= top && p[1] < top + thumb {
                    p[1] - top
                } else {
                    thumb / 2.
                });
                self.drag_server_list(cursor, size);
                return None;
            }
        }
        if self.screen.is_friends()
            && let Some(action) = self.friends_press(p, w, h)
        {
            return Some(action);
        }
        if self.screen == Screen::DirectConnect {
            self.focus(false);
        }
        if self.screen == Screen::Dogs {
            use crate::pets_menu::dogs;
            let layout = dogs::Layout::new(w, h);
            let breeds = crate::pet::dog::breeds();
            if let Some(up) = layout.arrow_at(p) {
                // An arrow goes most of a screen's worth of breeds at a time.
                let lines = layout.rows.saturating_sub(2).max(1) as i32;
                self.scroll_dogs(if up { -lines } else { lines }, size);
                return None;
            }
            if let Some(pet) = dogs::pet_at(&layout, &breeds, self.options.pet, self.dog_scroll, p)
            {
                return Some(Action::PickPet(pet));
            }
        }
        if self.screen == Screen::Pets {
            let layout = crate::pets_menu::Layout::new(w, h);
            if let Some(pet) = layout.pet_at(p, self.options.pet) {
                // The dogs' square opens their screen, where a breed is chosen.
                if matches!(pet, crate::pet::Pet::Dog(_)) && layout.on_kind(p) {
                    return Some(Action::Dogs);
                }
                return Some(Action::PickPet(pet));
            }
            if let Some(code) = layout.color_at(p) {
                return Some(Action::PetColor(code));
            }
        }
        let (button, mouse) = buttons(self, w, h).into_iter().find_map(|button| {
            let mouse = if button.action == Action::Change(Setting::Sensitivity) {
                sensitivity_pointer(cursor, size, (w, h))
            } else {
                p
            };
            (button.enabled && inside(mouse, button.rect)).then_some((button, mouse))
        })?;
        if let Action::Change(setting) = button.action
            && self.options.slider(setting).is_some()
        {
            self.active_slider = Some((setting, button.rect));
            let value = slider_position(mouse[0], button.rect);
            let value = if setting == Setting::Sensitivity {
                value
            } else {
                (value * 10000.).round() / 10000.
            };
            return Some(Action::SetSlider(setting, value));
        }
        if let Action::ServerDetails(i) = button.action {
            let _ = self.server_action(button.action);
            self.reveal_server(i, size);
            return None;
        }
        if let Action::ServerSelect(i) = button.action {
            let double = self
                .server_last_click
                .is_some_and(|(last, at)| last == i && at.elapsed().as_millis() < 250);
            self.server_last_click = Some((i, Instant::now()));
            if double {
                self.server_selected = Some(i);
                return Some(Action::ServerJoin);
            }
        }
        Some(button.action)
    }
    /// The pointer moved with the button down: a list or the achievement map follows it.
    pub fn drag(&mut self, cursor: [f32; 2], size: (u32, u32)) {
        let (scale, (w, h)) = gui_size(size);
        let p = cursor.map(|v| v / scale);
        match self.screen {
            Screen::Singleplayer => {
                let l = crate::menus::Layout::worlds(w, h, self.world_rows.len());
                self.list.drag(&l, p[1]);
            }
            Screen::TexturePacks => {
                let l = crate::menus::Layout::texture_packs(w, h, self.packs.len());
                self.list.drag(&l, p[1]);
            }
            Screen::Mods => {
                let l = crate::menus::Layout::mods(w, h, self.mods.len());
                self.list.drag(&l, p[1]);
            }
            Screen::ModCatalog => {
                let l = crate::menus::Layout::catalog(w, h, self.catalog.len());
                self.list.drag(&l, p[1]);
            }
            Screen::Language => {
                let l = crate::menus::Layout::languages(w, h, self.languages.len());
                self.list.drag(&l, p[1]);
            }
            Screen::Statistics => {
                let l = self.stats.layout(w, h);
                self.stats.lists[self.stats.tab].drag(&l, p[1]);
            }
            Screen::Achievements => self.map.drag(p, w, h),
            Screen::HostGame | Screen::ModConsent => self.friends_drag(p, w, h),
            _ => {}
        }
    }
    pub fn release(&mut self) {
        self.list.release();
        self.stats.pressed = None;
        for list in &mut self.stats.lists {
            list.release();
        }
        self.map.release();
        self.friends_release();
    }
    /// The wheel scrolls the world and statistics lists (Beta's only dragged).
    pub fn wheel(&mut self, notches: f32, size: (u32, u32)) {
        let (_, (w, h)) = gui_size(size);
        match self.screen {
            Screen::Singleplayer => {
                let l = crate::menus::Layout::worlds(w, h, self.world_rows.len());
                self.list.wheel(&l, notches);
            }
            Screen::TexturePacks => {
                let l = crate::menus::Layout::texture_packs(w, h, self.packs.len());
                self.list.wheel(&l, notches);
            }
            Screen::Mods => {
                let l = crate::menus::Layout::mods(w, h, self.mods.len());
                self.list.wheel(&l, notches);
            }
            Screen::ModCatalog => {
                let l = crate::menus::Layout::catalog(w, h, self.catalog.len());
                self.list.wheel(&l, notches);
            }
            Screen::Language => {
                let l = crate::menus::Layout::languages(w, h, self.languages.len());
                self.list.wheel(&l, notches);
            }
            Screen::Statistics => {
                let l = self.stats.layout(w, h);
                self.stats.lists[self.stats.tab].wheel(&l, notches);
            }
            Screen::HostGame | Screen::ModConsent => self.friends_wheel(notches, h),
            // The list of breeds goes three lines to the notch, as chat does.
            Screen::Dogs if notches != 0. => {
                let lines = (notches.abs() * 3.).ceil() as i32;
                self.scroll_dogs(if notches > 0. { -lines } else { lines }, size);
            }
            _ => {}
        }
    }
}
