//! The screens for playing in each other's worlds without a server: opening one's own world
//! to friends, joining a friend's, and what is said before either. The connections are not
//! made here: the game copies what these screens show into [`Friends`] (`app::friends`), and
//! is told what was pressed by a [`FriendsAction`].

use super::{layout::Add, *};

/// The longest invite and relay address that can be typed, in letters.
const INVITE_LENGTH: usize = 600;
const RELAY_LENGTH: usize = crate::settings::RELAY_LENGTH;
/// The longest a held Enter goes between two of its repeats, the first one's delay included.
const ENTER_REPEAT: std::time::Duration = std::time::Duration::from_secs(1);
/// How far apart the guests' rows are, and the mods'.
const GUEST_ROW: f32 = 22.;
const MOD_ROW: f32 = 12.;
/// The width the screens are laid out in: all of the smallest screen but its edges.
const WIDTH: f32 = 300.;
const GREY: [f32; 3] = [0.75; 3];
const RED: [f32; 3] = [1., 0.4, 0.4];
const GREEN: [f32; 3] = [0.5, 1., 0.5];

/// What a player reads before they first play with others.
const WARNING: [&str; 4] = [
    "Playing together connects your game to the other players' games.",
    "With a direct connection, the other players (and anybody they give your invite to) can \
     see your IP address. It tells roughly where you are and can be used to attack your \
     connection. Only play with people you trust.",
    "With \"Relay Only\", the players do not see each other's address. Only whoever runs the \
     relay does, which may be the host.",
    "The host's mods run on the guests' games, in a sandbox.",
];
const MODS_NOTE: &str =
    "They come from the host and run in a sandbox, with no access to your files.";

/// What the friends' screens show, and what is typed on them.
#[derive(Default)]
pub struct Friends {
    /// The invite typed or pasted on the Join a Friend screen.
    pub invite: String,
    /// The relay that invite names, if it is one and does.
    pub by: Option<String>,
    /// The relay to host through, as host or host:port; empty for none.
    pub relay: String,
    /// Which of the two boxes has the keys.
    pub field: Field,
    /// The screen these were opened from, which they go back to.
    pub returns: Option<Screen>,
    /// This player's world is open to friends.
    pub hosting: Option<Hosting>,
    /// A friend's world is being joined.
    pub joining: Option<Joining>,
    /// What went wrong, in red on each of these screens.
    pub notice: String,
    /// The notice says what went well, and is not in red.
    pub good: bool,
    /// The first row the guests' or the mods' list shows.
    pub scroll: usize,
    /// Where in the scroll bar's thumb the pointer took hold of it.
    grab: Option<f32>,
    /// The screen the warning leads to.
    next: Option<Screen>,
    /// When Enter last came down on the warning, or was still held since.
    pub(super) entered: Option<Instant>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Field {
    #[default]
    Invite,
    Relay,
}

/// The world this player has open to friends.
#[derive(Clone, Debug, Default)]
pub struct Hosting {
    pub status: String,
    /// There is a way in, so the invite can be given out.
    pub invite_ready: bool,
    pub guests: Vec<GuestRow>,
    /// The names of those at the door, who are not in the world yet.
    pub waiting: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestRow {
    pub id: i32,
    pub name: String,
    pub detail: String,
}

/// How far the joining of a friend's world is.
#[derive(Clone, Debug)]
pub enum Joining {
    Progress {
        title: String,
        detail: String,
        fraction: Option<f32>,
    },
    /// The world's mods wait for this player's word.
    Mods {
        world: String,
        /// Each one's name, and its version and size.
        mods: Vec<(String, String)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FriendsAction {
    /// The pause menu's Open to Friends, and what its screen does.
    OpenHost,
    StartHosting,
    StopHosting,
    CopyInvite,
    NewInvite,
    /// A guest by their id: out of the world, or out of it for good.
    Kick(i32),
    Ban(i32),
    /// Multiplayer's Join a Friend, and what its screens do.
    OpenJoin,
    Join,
    CancelJoin,
    AllowMods,
    /// Direct connections, or a relay only.
    ToggleDirect,
    AcceptWarning,
    Back,
    /// The box clicked takes the keys: 0 the invite, 1 the relay.
    Select(usize),
}

/// A scrolling list of whole rows between two heights.
struct List {
    top: f32,
    row: f32,
    /// The rows that fit, and those there are.
    shown: usize,
    count: usize,
}
impl List {
    fn new(top: f32, bottom: f32, row: f32, count: usize) -> Self {
        Self {
            top,
            row,
            shown: (((bottom - top) / row) as usize).max(1),
            count,
        }
    }
    fn most(&self) -> usize {
        self.count.saturating_sub(self.shown)
    }
    /// The rows in view, each with its top.
    fn rows(&self, scroll: usize) -> impl Iterator<Item = (usize, f32)> + use<> {
        let first = scroll.min(self.most());
        let (top, row) = (self.top, self.row);
        (first..(first + self.shown).min(self.count))
            .map(move |i| (i, top + (i - first) as f32 * row))
    }
    /// The scroll bar's track and thumb.
    fn bar(&self, w: f32, scroll: usize) -> ([f32; 4], [f32; 4]) {
        let x = (w / 2.).floor() + WIDTH / 2. - 6.;
        let height = self.shown as f32 * self.row;
        let thumb = (height * self.shown as f32 / self.count.max(1) as f32).clamp(10., height);
        let down = scroll.min(self.most()) as f32 / self.most().max(1) as f32;
        (
            [x, self.top, 6., height],
            [x, self.top + ((height - thumb) * down).floor(), 6., thumb],
        )
    }
}

/// The top that the Open to Friends screen, before hosting, and Join a Friend hang from.
fn form_top(h: f32) -> f32 {
    (h / 6.).floor()
}
/// Their text box.
fn form_box(w: f32, h: f32) -> [f32; 4] {
    [w / 2. - 100., form_top(h) + 16., 200., 20.]
}

/// `text` between words in at most `most` lines, the last cut short when there is more.
fn lines(text: &str, b: &Builder<'_>, width: f32, most: usize) -> Vec<String> {
    let mut lines = wrap_words(text, b, width);
    if lines.len() > most {
        lines.truncate(most);
        if let Some(last) = lines.last_mut() {
            *last = fit(&format!("{last}..."), b, width);
        }
    }
    lines
}
/// Draws `lines` down from `y` and returns where the next would go.
fn center_lines(b: &mut Builder<'_>, lines: &[String], x: f32, mut y: f32, color: [f32; 3]) -> f32 {
    for line in lines {
        b.center(line, x, y, color);
        y += 9.;
    }
    y
}

impl Screen {
    /// One of the screens for playing with friends.
    pub fn is_friends(self) -> bool {
        matches!(
            self,
            Self::P2pWarning
                | Self::HostGame
                | Self::JoinFriend
                | Self::JoinProgress
                | Self::ModConsent
        )
    }
}

fn friend(action: FriendsAction) -> Action {
    Action::Friends(action)
}

/// The pause menu's button, which says how many are here while the world is open.
pub(super) fn pause_label(gui: &Gui) -> String {
    match &gui.friends.hosting {
        Some(hosting) => format!("Friends ({} here)", hosting.guests.len()),
        None => "Open to Friends".into(),
    }
}

pub(super) fn friends_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    use FriendsAction as F;
    let x = w / 2. - 100.;
    let pair = |add: &mut Add<'_>, y: f32, left: (&str, bool, F), right: (&str, bool, Action)| {
        add([x, y, 98., 20.], left.0, left.1, friend(left.2));
        add([x + 102., y, 98., 20.], right.0, right.1, right.2);
    };
    let form = |add: &mut Add<'_>, go: (&str, F)| {
        let top = form_top(h);
        let toggle = if gui.options.p2p_direct {
            "Connection: Direct"
        } else {
            "Connection: Relay Only"
        };
        let direct = friend(F::ToggleDirect);
        add([x, top + 44., 200., 20.], toggle, true, direct);
        let ready = gui.friends_ready();
        add([x, top + 144., 200., 20.], go.0, ready, friend(go.1));
        add([x, top + 168., 200., 20.], "Back", true, friend(F::Back));
    };
    match gui.screen {
        Screen::P2pWarning => pair(
            add,
            h - 28.,
            ("I Understand", true, F::AcceptWarning),
            ("Cancel", true, friend(F::Back)),
        ),
        Screen::JoinFriend => form(add, ("Join", F::Join)),
        Screen::HostGame => {
            let Some(hosting) = &gui.friends.hosting else {
                form(add, ("Start", F::StartHosting));
                return;
            };
            pair(
                add,
                62.,
                ("Copy Invite", hosting.invite_ready, F::CopyInvite),
                ("New Invite", true, friend(F::NewInvite)),
            );
            if let Some(list) = gui.friends_list(h) {
                for (row, y) in list.rows(gui.friends.scroll) {
                    let id = hosting.guests[row].id;
                    let kick = [w / 2. + 42., y, 48., 20.];
                    add(kick, "Kick", true, friend(F::Kick(id)));
                    let ban = [w / 2. + 92., y, 48., 20.];
                    add(ban, "Ban", true, friend(F::Ban(id)));
                }
            }
            pair(
                add,
                h - 24.,
                ("Stop Hosting", true, F::StopHosting),
                ("Back to game", true, Action::Resume),
            );
        }
        Screen::JoinProgress => add(
            [x, (h / 2.).floor() + 72., 200., 20.],
            "Cancel",
            true,
            friend(F::CancelJoin),
        ),
        Screen::ModConsent => pair(
            add,
            h - 28.,
            (
                "Allow and Join",
                matches!(gui.friends.joining, Some(Joining::Mods { .. })),
                F::AllowMods,
            ),
            ("Cancel", true, friend(F::CancelJoin)),
        ),
        _ => {}
    }
}

impl Gui {
    /// Opens the Open to Friends or the Join a Friend screen, by way of the warning until it
    /// has been read once.
    pub fn open_friends(&mut self, screen: Screen) {
        if !self.screen.is_friends() {
            self.friends.returns = Some(self.screen);
        }
        if self.options.p2p_warned {
            self.show_friends(screen);
        } else {
            self.friends.next = Some(screen);
            self.screen = Screen::P2pWarning;
        }
    }
    /// The warning has been read: on to the screen it stood before.
    pub fn accept_friends_warning(&mut self) {
        self.options.p2p_warned = true;
        match self.friends.next.take() {
            Some(screen) => self.show_friends(screen),
            None => self.close_friends(),
        }
    }
    fn show_friends(&mut self, screen: Screen) {
        self.screen = screen;
        self.friends.scroll = 0;
        self.friends.grab = None;
        self.friends.field = if screen == Screen::HostGame {
            if self.friends.hosting.is_none() {
                self.friends.relay = self.options.p2p_relay.clone();
            }
            Field::Relay
        } else {
            Field::Invite
        };
        self.focus(false);
    }
    /// Back to where these screens were opened from.
    pub fn close_friends(&mut self) {
        self.screen = self.friends.returns.take().unwrap_or(Screen::Main);
        self.friends.next = None;
        self.friends.notice.clear();
        self.focus(false);
    }
    /// The box that was clicked takes the keys.
    pub fn select_friends_field(&mut self, field: usize) {
        self.friends.field = if field == 0 {
            Field::Invite
        } else {
            Field::Relay
        };
        self.focus(false);
    }
    /// Takes the relay typed for hosting into the options; whether that changed them.
    pub fn keep_relay(&mut self) -> bool {
        if self.screen != Screen::HostGame || self.friends.hosting.is_some() {
            return false;
        }
        let relay = crate::settings::relay_text(&self.friends.relay);
        let changed = self.options.p2p_relay != relay;
        self.options.p2p_relay = relay;
        changed
    }
    /// A whole invite pasted takes the place of what is in its box: put behind an old one it
    /// would make an invite that is neither, with only its end to be seen.
    pub(super) fn replaces_invite(&self, text: &str) -> bool {
        self.screen == Screen::JoinFriend && text.trim_start().starts_with("OXP1-")
    }
    /// The box with the keys, for `field`.
    pub(super) fn friends_field(&mut self) -> &mut String {
        match self.friends.field {
            Field::Invite => &mut self.friends.invite,
            Field::Relay => &mut self.friends.relay,
        }
    }
    pub(super) fn friends_limit(&self) -> usize {
        match self.friends.field {
            Field::Invite => INVITE_LENGTH,
            Field::Relay => RELAY_LENGTH,
        }
    }
    /// Whether what was typed and chosen is enough to start hosting, or to join.
    fn friends_ready(&self) -> bool {
        match self.screen {
            Screen::HostGame => self.options.p2p_direct || !self.friends.relay.trim().is_empty(),
            _ => !self.friends.invite.trim().is_empty(),
        }
    }
    /// The screen has a box to type in. The guests' list takes its place while hosting.
    fn friends_typing(&self) -> bool {
        self.screen == Screen::JoinFriend
            || self.screen == Screen::HostGame && self.friends.hosting.is_none()
    }
    /// What the choice of connection shows of this player to the others.
    pub(super) fn friends_privacy(&self) -> std::borrow::Cow<'static, str> {
        let direct = self.options.p2p_direct;
        if self.screen == Screen::JoinFriend {
            return match &self.friends.by {
                _ if direct => "The host can see your IP address.".into(),
                Some(relay) => format!(
                    "Whoever runs the relay {relay} can see your IP address. That may be the host."
                )
                .into(),
                None => "Whoever runs the invite's relay can see your IP address. That may be \
                         the host."
                    .into(),
            };
        }
        let said = if direct {
            "Guests can see your IP address."
        } else if self.friends.hosting.is_none() && !self.friends_ready() {
            "Relay only needs a relay address."
        } else {
            "Guests cannot see your IP address; the relay can."
        };
        said.into()
    }
    /// What went wrong: the connection's own words, or an error of the menus'.
    fn friends_notice(&self) -> &str {
        if self.friends.notice.is_empty() {
            &self.settings_error
        } else {
            &self.friends.notice
        }
    }
    /// The list on the screen: the guests or the mods.
    fn friends_list(&self, h: f32) -> Option<List> {
        match (self.screen, &self.friends.hosting, &self.friends.joining) {
            (Screen::HostGame, Some(hosting), _) => {
                Some(List::new(86., h - 38., GUEST_ROW, hosting.guests.len()))
            }
            (Screen::ModConsent, _, Some(Joining::Mods { mods, .. })) => {
                Some(List::new(30., h - 84., MOD_ROW, mods.len()))
            }
            _ => None,
        }
    }
    /// Goes through the list: `rows` further on, or back when negative.
    fn scroll_friends(&mut self, rows: isize, h: f32) {
        if let Some(list) = self.friends_list(h) {
            let scroll = self.friends.scroll.min(list.most());
            self.friends.scroll = scroll.saturating_add_signed(rows).min(list.most());
        }
    }
    pub(super) fn friends_wheel(&mut self, notches: f32, h: f32) {
        if notches != 0. {
            let rows = notches.abs().ceil() as isize;
            self.scroll_friends(if notches > 0. { -rows } else { rows }, h);
        }
    }
    /// A press at `p` that is no button's: a text box, or the list's scroll bar.
    pub(super) fn friends_press(&mut self, p: [f32; 2], w: f32, h: f32) -> Option<Action> {
        if self.friends_typing() {
            let field = usize::from(self.screen == Screen::HostGame);
            return inside(p, form_box(w, h)).then_some(friend(FriendsAction::Select(field)));
        }
        let list = self.friends_list(h).filter(|list| list.most() > 0)?;
        let (track, thumb) = list.bar(w, self.friends.scroll);
        if inside(p, track) {
            self.friends.grab = Some(if inside(p, thumb) {
                p[1] - thumb[1]
            } else {
                thumb[3] / 2.
            });
            self.friends_drag(p, w, h);
        }
        None
    }
    pub(super) fn friends_drag(&mut self, p: [f32; 2], w: f32, h: f32) {
        let (Some(grab), Some(list)) = (self.friends.grab, self.friends_list(h)) else {
            return;
        };
        let (track, thumb) = list.bar(w, 0);
        let down = (p[1] - grab - track[1]) / (track[3] - thumb[3]).max(1.);
        self.friends.scroll = (down.clamp(0., 1.) * list.most() as f32).round() as usize;
    }
    pub(super) fn friends_release(&mut self) {
        self.friends.grab = None;
    }

    /// A key on one of these screens: `None` for one that edits the text, and otherwise what
    /// it does, if it does anything.
    pub fn friends_key(
        &mut self,
        key: winit::keyboard::KeyCode,
        size: (u32, u32),
    ) -> Option<Option<Action>> {
        use FriendsAction as F;
        use winit::keyboard::KeyCode;
        if !self.screen.is_friends() {
            return None;
        }
        let h = gui_size(size).1.1;
        // An Enter that read the warning away and is still held must not open the world too.
        if matches!(key, KeyCode::Enter | KeyCode::NumpadEnter) {
            let held = self.friends.entered.take();
            if self.screen == Screen::P2pWarning
                || held.is_some_and(|last| last.elapsed() < ENTER_REPEAT)
            {
                self.friends.entered = Some(Instant::now());
                if self.screen != Screen::P2pWarning {
                    return Some(None);
                }
            }
        }
        let page = self.friends_list(h).map_or(0, |list| list.shown) as isize;
        match key {
            KeyCode::Escape => Some(Some(match self.screen {
                Screen::JoinProgress | Screen::ModConsent => friend(F::CancelJoin),
                // As the pause menu's own Escape does.
                Screen::HostGame if self.friends.hosting.is_some() => Action::Resume,
                _ => friend(F::Back),
            })),
            KeyCode::Enter | KeyCode::NumpadEnter => Some(match self.screen {
                Screen::P2pWarning => Some(friend(F::AcceptWarning)),
                Screen::HostGame if self.friends_typing() && self.friends_ready() => {
                    Some(friend(F::StartHosting))
                }
                Screen::JoinFriend if self.friends_ready() => Some(friend(F::Join)),
                // Mods are let in by a click alone: an Enter still held down from the invite's
                // box would let them in unseen.
                _ => None,
            }),
            KeyCode::ArrowUp => {
                self.scroll_friends(-1, h);
                Some(None)
            }
            KeyCode::ArrowDown => {
                self.scroll_friends(1, h);
                Some(None)
            }
            KeyCode::PageUp => {
                self.scroll_friends(-page, h);
                Some(None)
            }
            KeyCode::PageDown => {
                self.scroll_friends(page, h);
                Some(None)
            }
            // There is one box to a screen.
            KeyCode::Tab => Some(None),
            _ if self.friends_typing() => None,
            _ => Some(None),
        }
    }

    pub(super) fn draw_friends(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        match self.screen {
            Screen::P2pWarning => self.draw_p2p_warning(b, w, h),
            Screen::HostGame => match &self.friends.hosting {
                Some(hosting) => self.draw_hosting(b, w, h, hosting),
                None => self.draw_friends_form(
                    b,
                    w,
                    h,
                    "Open to Friends",
                    if self.options.p2p_direct {
                        "Relay address (optional)"
                    } else {
                        "Relay address"
                    },
                    &self.friends.relay,
                ),
            },
            Screen::JoinFriend => self.draw_friends_form(
                b,
                w,
                h,
                "Join a Friend",
                "Your friend's invite",
                &self.friends.invite,
            ),
            Screen::JoinProgress => self.draw_join_progress(b, w, h),
            Screen::ModConsent => self.draw_mod_consent(b, w, h),
            _ => {}
        }
    }

    fn draw_p2p_warning(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        // Set a little below the top where there is room to spare.
        let mut y = (h / 6.).floor() - 28.;
        b.center("Playing with Friends", w / 2., y, [1., 1., 85. / 255.]);
        y += 17.;
        for text in WARNING {
            let text = wrap_words(text, b, WIDTH);
            y = center_lines(b, &text, w / 2., y, [1.; 3]) + 5.;
        }
        let notice = lines(self.friends_notice(), b, WIDTH, 2);
        center_lines(b, &notice, w / 2., h - 48., RED);
    }

    /// Open to Friends before it is open, and Join a Friend: a text box, the connection's
    /// toggle, and what that shows of the player.
    fn draw_friends_form(
        &self,
        b: &mut Builder<'_>,
        w: f32,
        h: f32,
        title: &str,
        label: &str,
        text: &str,
    ) {
        let top = form_top(h);
        b.center(title, w / 2., top - 22., [1.; 3]);
        let [x, y, ..] = form_box(w, h);
        b.text(label, x, top + 3., [160. / 255.; 3]);
        self.text_field(b, x, y, text, true);
        let privacy = lines(&self.friends_privacy(), b, WIDTH, 2);
        center_lines(b, &privacy, w / 2., top + 69., GREY);
        let notice = lines(self.friends_notice(), b, WIDTH, 5);
        center_lines(b, &notice, w / 2., top + 94., RED);
    }

    fn draw_hosting(&self, b: &mut Builder<'_>, w: f32, h: f32, hosting: &Hosting) {
        let middle = w / 2.;
        b.center("Open to Friends", middle, 6., [1.; 3]);
        b.center(&fit(&hosting.status, b, WIDTH), middle, 19., [1.; 3]);
        b.center(&self.friends_privacy(), middle, 30., GREY);
        let notice = lines(self.friends_notice(), b, WIDTH, 2);
        let color = if self.friends.good && !self.friends.notice.is_empty() {
            GREEN
        } else {
            RED
        };
        center_lines(b, &notice, middle, 42., color);
        let left = middle - WIDTH / 2.;
        if hosting.guests.is_empty() {
            b.center("Nobody has joined yet", middle, 110., GREY);
        }
        if let Some(list) = self.friends_list(h) {
            for (row, y) in list.rows(self.friends.scroll) {
                let guest = &hosting.guests[row];
                b.text(&fit(&guest.name, b, 184.), left, y + 1., [1.; 3]);
                b.text(&fit(&guest.detail, b, 184.), left, y + 11., [0.5; 3]);
            }
            self.draw_friends_bar(b, w, &list);
        }
        if !hosting.waiting.is_empty() {
            let waiting = format!("At the door: {}", hosting.waiting.join(", "));
            b.center(&fit(&waiting, b, WIDTH), middle, h - 35., GREY);
        }
    }

    fn draw_join_progress(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let middle = (h / 2.).floor();
        let (title, detail, fraction) = match &self.friends.joining {
            Some(Joining::Progress {
                title,
                detail,
                fraction,
            }) => (title.as_str(), detail.as_str(), *fraction),
            _ => ("Joining...", "", None),
        };
        b.center(&fit(title, b, WIDTH), w / 2., middle - 50., [1.; 3]);
        let detail = lines(detail, b, WIDTH, 3);
        center_lines(b, &detail, w / 2., middle - 34., GREY);
        if let Some(fraction) = fraction {
            // LoadingScreenRenderer's bar, twice as wide.
            let bar = [(w / 2.).floor() - 100., middle, 200., 2.];
            let done = if fraction.is_finite() { fraction } else { 0. };
            b.solid(bar, [128. / 255.; 3]);
            b.solid(
                [bar[0], bar[1], (done.clamp(0., 1.) * 200.).floor(), 2.],
                [128. / 255., 1., 128. / 255.],
            );
        }
        let notice = lines(self.friends_notice(), b, WIDTH, 4);
        center_lines(b, &notice, w / 2., middle + 12., RED);
    }

    fn draw_mod_consent(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let left = w / 2. - WIDTH / 2.;
        if let Some(Joining::Mods { world, mods }) = &self.friends.joining {
            let says = " uses these mods";
            let world = fit(world, b, WIDTH - b.width(says));
            b.center(&format!("{world}{says}"), w / 2., 14., [1.; 3]);
            if let Some(list) = self.friends_list(h) {
                for (row, y) in list.rows(self.friends.scroll) {
                    let (name, detail) = &mods[row];
                    let detail = fit(detail, b, 120.);
                    let right = left + WIDTH - 12.;
                    let detail_x = right - b.width(&detail);
                    let name = fit(name, b, detail_x - left - 8.);
                    b.text(&name, left, y + 2., [1.; 3]);
                    b.text(&detail, detail_x, y + 2., [0.5; 3]);
                }
                self.draw_friends_bar(b, w, &list);
            }
        }
        let notice = lines(self.friends_notice(), b, WIDTH, 2);
        center_lines(b, &notice, w / 2., h - 78., RED);
        let note = lines(MODS_NOTE, b, WIDTH, 3);
        center_lines(b, &note, w / 2., h - 57., GREY);
    }

    fn draw_friends_bar(&self, b: &mut Builder<'_>, w: f32, list: &List) {
        if list.most() > 0 {
            let (track, [x, y, width, height]) = list.bar(w, self.friends.scroll);
            b.solid(track, [0.; 3]);
            b.solid([x, y, width, height], [128. / 255.; 3]);
            b.solid([x, y, width - 1., height - 1.], [192. / 255.; 3]);
        }
    }
}
