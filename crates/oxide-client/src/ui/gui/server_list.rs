//! The multiplayer server list: row layout, scrolling, the player panel and its actions.

use super::*;

impl Gui {
    pub(super) fn server_height(&self, index: usize) -> f32 {
        SERVER_ROW_HEIGHT
            + if self.server_expanded == Some(index) {
                SERVER_DETAILS_HEIGHT
            } else {
                0.
            }
    }
    /// The slots in view: each server's index, where its slot's content begins and how
    /// high the slot is. GuiSlot begins the first four pixels under the list's top and draws
    /// all but the last four of each; only slots that are whole are shown here.
    pub(super) fn server_layout(&self, h: f32) -> Vec<(usize, f32, f32)> {
        let mut y = SERVER_LIST_TOP + 4.;
        let mut rows = Vec::new();
        for index in self.server_scroll..self.servers.len() {
            let height = self.server_height(index);
            if y + height - 4. > server_list_bottom(h)
                || rows.len() >= crate::servers::SERVER_ICON_SLOTS
            {
                break;
            }
            rows.push((index, y, height));
            y += height;
        }
        rows
    }
    pub(super) fn server_max_scroll(&self, h: f32) -> usize {
        let mut height = 0.;
        let mut first = self.servers.len();
        while first > 0
            && height + self.server_height(first - 1) <= server_list_bottom(h) - SERVER_LIST_TOP
            && self.servers.len() - first < crate::servers::SERVER_ICON_SLOTS
        {
            first -= 1;
            height += self.server_height(first);
        }
        first.min(self.servers.len().saturating_sub(1))
    }
    pub(super) fn server_bar(&self, h: f32) -> (f32, f32, f32) {
        // GuiSlot's bar runs the list's whole height.
        let track = server_list_bottom(h) - SERVER_LIST_TOP;
        let max = self.server_max_scroll(h);
        let visible = self.servers.len().saturating_sub(max).max(1);
        let thumb = (track * visible as f32 / self.servers.len().max(1) as f32).clamp(10., track);
        (
            track,
            SERVER_LIST_TOP
                + (track - thumb) * self.server_scroll.min(max) as f32 / max.max(1) as f32,
            thumb,
        )
    }
    pub fn server_visible_rows(&self, size: (u32, u32)) -> usize {
        self.server_layout(gui_size(size).1.1).len()
    }
    pub fn clamp_server_scroll(&mut self, size: (u32, u32)) {
        self.server_scroll = self
            .server_scroll
            .min(self.server_max_scroll(gui_size(size).1.1));
    }
    pub fn scroll_servers(&mut self, delta: isize, size: (u32, u32)) {
        self.server_scroll = self.server_scroll.saturating_add_signed(delta);
        self.clamp_server_scroll(size);
        self.server_last_click = None;
    }
    pub fn reveal_server(&mut self, index: usize, size: (u32, u32)) {
        if index < self.server_scroll {
            self.server_scroll = index;
        }
        while index >= self.server_scroll
            && !self
                .server_layout(gui_size(size).1.1)
                .iter()
                .any(|row| row.0 == index)
            && self.server_scroll < index
        {
            self.server_scroll += 1;
        }
        self.clamp_server_scroll(size);
    }
    pub fn release_server_scroll(&mut self) {
        self.server_scroll_grab = None;
    }
    pub fn drag_server_list(&mut self, cursor: [f32; 2], size: (u32, u32)) -> bool {
        let Some(grab) = self.server_scroll_grab else {
            return false;
        };
        if self.screen != Screen::Multiplayer {
            self.release_server_scroll();
            return false;
        }
        let (scale, (_, h)) = gui_size(size);
        let (track, _, thumb) = self.server_bar(h);
        let max = self.server_max_scroll(h);
        let position =
            ((cursor[1] / scale - SERVER_LIST_TOP - grab) / (track - thumb).max(1.)).clamp(0., 1.);
        self.server_scroll = (position * max as f32).round() as usize;
        self.server_last_click = None;
        true
    }
    pub(super) fn player_hover(
        &self,
        mouse: [f32; 2],
        w: f32,
        h: f32,
        b: &Builder<'_>,
    ) -> Option<usize> {
        self.server_layout(h).into_iter().find_map(|(i, top, _)| {
            let status = self.servers.statuses.get(i)?;
            if let crate::servers::Status::Profile(profile) = status {
                // The count ends 215 pixels into the slot, on its second line.
                let width = b.width(&player_count(profile));
                let right = w / 2. - SERVER_HALF_WIDTH + 2. + 215.;
                inside(mouse, [right - width, top + 11., width, 10.]).then_some(i)
            } else {
                None
            }
        })
    }
    pub fn scroll_server_players(
        &mut self,
        cursor: [f32; 2],
        size: (u32, u32),
        delta: f32,
        widths: &[u8; 256],
    ) -> bool {
        let (scale, (w, h)) = gui_size(size);
        let b = Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: widths,
        };
        let p = cursor.map(|v| v / scale);
        for (i, top, height) in self.server_layout(h) {
            if self.server_expanded == Some(i)
                && inside(
                    p,
                    [
                        w / 2. - SERVER_HALF_WIDTH,
                        top + SERVER_ROW_HEIGHT - 2.,
                        SERVER_HALF_WIDTH * 2.,
                        height - SERVER_ROW_HEIGHT,
                    ],
                )
            {
                let max = self
                    .server_detail_lines(i, &b)
                    .len()
                    .saturating_sub(SERVER_DETAIL_LINES);
                self.server_detail_scroll = if delta > 0. {
                    self.server_detail_scroll.saturating_sub(3)
                } else if delta < 0. {
                    (self.server_detail_scroll + 3).min(max)
                } else {
                    self.server_detail_scroll.min(max)
                };
                return true;
            }
        }
        let Some(i) = self.player_hover(cursor.map(|v| v / scale), w, h, &b) else {
            return false;
        };
        if delta == 0. {
            return true;
        }
        if self.player_list_row != Some(i) {
            self.player_list_scroll = 0;
            self.player_list_row = Some(i);
        }
        if let crate::servers::Status::Profile(profile) = &self.servers.statuses[i] {
            let max = profile.players.len().saturating_sub(player_rows(h) * 2);
            self.player_list_scroll = if delta > 0. {
                self.player_list_scroll.saturating_sub(3)
            } else {
                (self.player_list_scroll + 3).min(max)
            };
        }
        true
    }
    pub(super) fn server_detail_lines(&self, index: usize, b: &Builder<'_>) -> Vec<String> {
        let description = match self.servers.statuses.get(index) {
            Some(crate::servers::Status::Profile(p)) if !p.description.trim().is_empty() => {
                p.description.as_str()
            }
            Some(crate::servers::Status::Pending) => "Loading description...",
            _ => "No description available.",
        };
        wrap_words(description, b, SERVER_HALF_WIDTH * 2. - 14.)
    }

    /// How many of a server's five connection bars are lit, and whether they are crossed out:
    /// all of them for one the Legacy Tracker lists, three for its last answer kept from
    /// before, a run up and down them while it is asked (GuiSlotServer's "Polling.."), none
    /// for one it does not list, and crossed out when the tracker cannot be reached. A server
    /// that says itself that it is online, through HydraProtocol, has all of them too.
    pub(super) fn server_signal(&self, index: usize) -> (usize, bool) {
        match self.servers.statuses.get(index) {
            Some(crate::servers::Status::Profile(profile)) => {
                (if profile.cached { 3 } else { 5 }, false)
            }
            Some(crate::servers::Status::Pending) => {
                let step = (self.opened.elapsed().as_millis() / 100 + index as u128 * 2) & 7;
                (1 + if step > 4 { 8 - step } else { step } as usize, false)
            }
            Some(crate::servers::Status::NotListed) => (0, false),
            _ => (0, true),
        }
    }

    /// Takes in what a refresh found. Listed servers may have come and gone in it, so what is
    /// selected, open or pointed at stays with its server and not with its row.
    pub fn poll_servers(&mut self, size: (u32, u32)) {
        let address = |servers: &crate::servers::Browser, index: Option<usize>| {
            index
                .filter(|&i| servers.is_listed(i))
                .and_then(|i| servers.entry(i))
                .map(|server| server.address.clone())
        };
        let selected = address(&self.servers, self.server_selected);
        let expanded = address(&self.servers, self.server_expanded);
        if !self.servers.poll() {
            return;
        }
        let row = |address: String| {
            (0..self.servers.len()).find(|&i| {
                self.servers.is_listed(i) && self.servers.entry(i).unwrap().address == address
            })
        };
        if let Some(address) = selected {
            self.server_selected = row(address);
        }
        if let Some(address) = expanded {
            self.server_expanded = row(address);
        }
        self.server_last_click = None;
        self.player_list_row = None;
        self.clamp_server_scroll(size);
    }

    pub fn open_servers(&mut self) -> anyhow::Result<()> {
        self.screen = Screen::Multiplayer;
        self.server_selected = None;
        self.server_last_click = None;
        self.server_scroll = 0;
        self.server_expanded = None;
        self.server_detail_scroll = 0;
        self.release_server_scroll();
        self.servers.saved = crate::servers::load(&crate::settings::root().join("servers.json"))?;
        self.servers.refresh(false);
        Ok(())
    }
    pub fn server_action(&mut self, action: Action) -> anyhow::Result<()> {
        use anyhow::{Context, ensure};
        match action {
            Action::ServerBack => {
                self.screen = Screen::Multiplayer;
                self.server_last_click = None;
            }
            Action::ServerSelect(i) => {
                if i < self.servers.len() {
                    self.server_selected = Some(i);
                }
            }
            Action::ServerDetails(i) => {
                if i < self.servers.len() {
                    self.server_expanded = if self.server_expanded == Some(i) {
                        None
                    } else {
                        Some(i)
                    };
                    self.server_detail_scroll = 0;
                    self.server_last_click = None;
                    self.server_scroll = self.server_scroll.min(i);
                }
            }
            Action::ServerRefresh => self.servers.refresh(true),
            Action::DirectConnect => {
                self.server_version = None;
                self.screen = Screen::DirectConnect;
                self.focus(false);
            }
            Action::ServerAdd => {
                self.server_edit = None;
                self.server_name = "Minecraft Server".into();
                self.address.clear();
                self.server_version = None;
                self.screen = Screen::EditServer;
                self.focus(true);
            }
            Action::ServerEdit => {
                let selected = self.server_selected.context("Select a server")?;
                let i = self
                    .servers
                    .saved_index(selected)
                    .context("Select a saved server to edit")?;
                let server = self.servers.saved.get(i).context("Select a server")?;
                self.server_name = server.name.clone();
                self.address = server.address.clone();
                self.server_version = server.version;
                self.server_edit = Some(i);
                self.screen = Screen::EditServer;
                self.focus(true);
            }
            Action::ServerSave => {
                crate::servers::address(&self.address)?;
                ensure!(!self.server_name.trim().is_empty(), "Enter a server name");
                let mut saved = self.servers.saved.clone();
                let server = crate::servers::Server {
                    name: self.server_name.trim().into(),
                    address: self.address.trim().into(),
                    version: self.server_version,
                };
                let i = if let Some(i) = self.server_edit {
                    *saved.get_mut(i).context("Select a server")? = server;
                    i
                } else {
                    saved.push(server);
                    saved.len() - 1
                };
                crate::servers::save(&crate::settings::root().join("servers.json"), &saved)?;
                self.servers.saved = saved;
                self.server_expanded = None;
                self.server_detail_scroll = 0;
                let selected = self.servers.featured.len() + i;
                self.server_selected = Some(selected);
                self.server_scroll = selected.saturating_sub(4);
                self.servers.refresh(false);
                self.screen = Screen::Multiplayer;
            }
            Action::ServerVersion => {
                use crate::protocol::Version;
                self.server_version = match self.server_version {
                    None => Some(Version::Beta11),
                    Some(Version::Beta11) => Some(Version::Alpha126),
                    _ => None,
                };
            }
            Action::ServerDelete => {
                ensure!(
                    self.server_selected
                        .and_then(|i| self.servers.saved_index(i))
                        .is_some(),
                    "Select a saved server"
                );
                self.screen = Screen::DeleteServer;
            }
            Action::ServerDeleteConfirm => {
                let selected = self.server_selected.context("Select a saved server")?;
                let i = self
                    .servers
                    .saved_index(selected)
                    .context("Select a saved server to delete")?;
                let mut saved = self.servers.saved.clone();
                ensure!(i < saved.len(), "Select a saved server");
                saved.remove(i);
                crate::servers::save(&crate::settings::root().join("servers.json"), &saved)?;
                self.servers.saved = saved;
                self.server_expanded = None;
                self.server_detail_scroll = 0;
                self.server_selected = None;
                self.server_scroll = self.server_scroll.min(self.servers.len().saturating_sub(5));
                self.servers.refresh(false);
                self.screen = Screen::Multiplayer;
            }
            _ => {}
        }
        Ok(())
    }
}
