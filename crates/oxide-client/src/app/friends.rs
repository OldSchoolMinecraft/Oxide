//! Playing with friends without a server: what the buttons of its screens do (`gui::friends`).

use super::*;
#[cfg(not(target_arch = "wasm32"))]
use anyhow::bail;
use gui::FriendsAction;

#[cfg(not(target_arch = "wasm32"))]
use {
    crate::p2p::{
        self,
        door::{self, Door},
        join::{Join, Joined, Progress, Request},
        packs::Shelf,
    },
    gui::friends::{GuestRow, Hosting, Joining},
    oxide_p2p::{Identity, Invite, Options, PathKind, PublicKey, RelayState, Stage, nat::Trouble},
};

/// How often the screen of a hosted world is brought up to date.
#[cfg(not(target_arch = "wasm32"))]
const STATUS_EVERY: Duration = Duration::from_millis(250);
/// How long after a connection was lost it is tried again, one after the other.
#[cfg(not(target_arch = "wasm32"))]
const RETRIES: [u64; 5] = [1, 2, 4, 8, 15];
#[cfg(not(target_arch = "wasm32"))]
const MODS_FROZEN: &str = "Mods cannot be changed while your world is open to friends.";
/// A world's file of the players its owner has banned, a key and a name on each line.
#[cfg(not(target_arch = "wasm32"))]
const BANNED_FILE: &str = "banned-friends.txt";

/// The connections behind the friends' screens.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct Party {
    join: Option<Join>,
    /// The friend's world last joined, to go back to when its connection is lost.
    visited: Option<Request>,
    /// The way back to it: how many tries have been made, and when the next is due.
    returning: Option<(usize, Instant)>,
    shown: Option<Instant>,
    /// Mods are held as they are, for a world that is or was open.
    frozen: bool,
}

#[cfg(not(target_arch = "wasm32"))]
fn hex(key: PublicKey) -> String {
    key.0.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The keys in a world's file of banned players. A line that holds none is passed over.
#[cfg(not(target_arch = "wasm32"))]
fn banned(text: &str) -> std::collections::BTreeSet<[u8; 32]> {
    let key = |line: &str| {
        let digits = line.split_whitespace().next()?;
        let mut key = [0; 32];
        if digits.len() != 64 || !digits.is_ascii() {
            return None;
        }
        for (n, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&digits[2 * n..2 * n + 2], 16).ok()?;
        }
        Some(key)
    };
    text.lines().filter_map(key).collect()
}

/// Why the router let nobody in, for a host whom the meeting server does not help either.
#[cfg(not(target_arch = "wasm32"))]
fn shut(trouble: Option<Trouble>) -> &'static str {
    match trouble {
        Some(Trouble::Private) => {
            "Your router is behind another one, often your provider's, and cannot open a way in."
        }
        Some(Trouble::Refused) => "Your router was asked to open a way in and refused.",
        Some(Trouble::Silent) | None => {
            "Your router did not answer when asked to open a way in. UPnP may be off in its settings."
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
}

/// What a join's step looks like on the screen.
#[cfg(not(target_arch = "wasm32"))]
fn shown(progress: &Progress) -> Joining {
    let step = |title: &str, detail: String, fraction| Joining::Progress {
        title: title.into(),
        detail,
        fraction,
    };
    match progress {
        Progress::Connecting(stage) => step(
            "Connecting to your friend...",
            match stage {
                Stage::Relay => "Asking the relay for the host",
                Stage::Host => "Looking for a way to the host",
                Stage::Securing => "Securing the connection",
            }
            .into(),
            None,
        ),
        Progress::Greeting => step(
            "Connecting to your friend...",
            "Waiting for the host's answer".into(),
            None,
        ),
        Progress::Preparing => step("Looking through the world's mods...", String::new(), None),
        Progress::Asking { world, mods } => Joining::Mods {
            world: world.clone(),
            mods: mods
                .iter()
                .map(|offer| {
                    let detail = format!("{}, {}", offer.version, megabytes(offer.size));
                    (offer.name.clone(), detail)
                })
                .collect(),
        },
        Progress::Fetching {
            name,
            mods: (nth, count),
            bytes: (done, total),
        } => step(
            "Downloading the world's mods...",
            format!(
                "{name} ({nth} of {count}), {} of {}",
                megabytes(*done),
                megabytes(*total)
            ),
            Some(*done as f32 / (*total).max(1) as f32),
        ),
        Progress::Starting => step("Starting the world's mods...", String::new(), None),
        Progress::World(stage) => step(
            "Joining the world...",
            if *stage < 2 {
                "Logging in"
            } else {
                "Downloading terrain"
            }
            .into(),
            None,
        ),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    pub(super) fn friends_action(&mut self, action: FriendsAction) -> Result<()> {
        // The relay typed is kept whichever way its screen is left.
        if self.gui.keep_relay() {
            self.persist_options();
        }
        self.gui.friends.notice.clear();
        self.gui.friends.good = false;
        match action {
            FriendsAction::OpenHost => self.gui.open_friends(gui::Screen::HostGame),
            FriendsAction::OpenJoin => self.gui.open_friends(gui::Screen::JoinFriend),
            FriendsAction::AcceptWarning => {
                self.gui.accept_friends_warning();
                self.persist_options();
            }
            FriendsAction::ToggleDirect => {
                self.gui.options.p2p_direct = !self.gui.options.p2p_direct;
                self.persist_options();
            }
            FriendsAction::OpenConnection => self.gui.open_friends(gui::Screen::FriendsConnection),
            FriendsAction::Back => self.gui.close_friends(),
            FriendsAction::Select => self.gui.focus(false),
            FriendsAction::StartHosting => {
                self.start_hosting()?;
                self.party.shown = None;
            }
            FriendsAction::StopHosting => {
                let closed = self.remote.as_mut().map_or(Ok(()), |session| {
                    session.stop_hosting("The host closed the world to guests.")
                });
                self.update_friends();
                closed?;
            }
            FriendsAction::CopyInvite => {
                let invite = self
                    .door()
                    .and_then(Door::invite)
                    .context("The invite is not ready yet")?;
                self.clipboard.write(invite)?;
                self.gui.friends.notice = "The invite was copied. Give it only to friends.".into();
                self.gui.friends.good = true;
            }
            FriendsAction::NewInvite => {
                self.door().context("Your world is not open")?.renew();
                self.gui.friends.notice = "Invites given out before no longer work.".into();
                self.gui.friends.good = true;
            }
            FriendsAction::Kick(id) => {
                self.send_out(id, false)?;
            }
            FriendsAction::Ban(id) => {
                if !self.send_out(id, true)? {
                    bail!("They have already left. Make a new invite to keep them out.");
                }
                self.gui.friends.notice =
                    "They are banned, and earlier invites no longer work.".into();
                self.gui.friends.good = true;
            }
            FriendsAction::Join => {
                let invite: Invite = self.gui.friends.invite.trim().parse()?;
                let name = self.options.username.clone();
                if !p2p::valid_name(&name) {
                    bail!("Your name must be 1 to 16 letters, digits or underscores.");
                }
                self.party.returning = None;
                self.begin_join(Request {
                    invite,
                    name,
                    options: Options {
                        meeting: Some(p2p::MEETING.into()),
                        direct: self.gui.options.p2p_direct,
                        nat: self.gui.options.p2p_direct,
                        ..Options::default()
                    },
                    identity: door::identity_path(),
                    mods: settings::root().join("mods"),
                });
            }
            FriendsAction::CancelJoin => {
                self.party.join = None;
                self.party.returning = None;
                self.gui.friends.joining = None;
                self.mods.end_session();
                self.gui.open_friends(gui::Screen::JoinFriend);
            }
            FriendsAction::AllowMods => {
                if let Some(join) = &self.party.join {
                    join.accept();
                }
                self.gui.screen = gui::Screen::JoinProgress;
            }
        }
        Ok(())
    }

    fn door(&self) -> Option<&Door> {
        Some(self.remote.as_ref()?.hosting()?.door())
    }

    fn start_hosting(&mut self) -> Result<()> {
        let direct = self.gui.options.p2p_direct;
        let relay = Some(self.gui.options.p2p_relay.trim().to_owned()).filter(|r| !r.is_empty());
        if !direct && relay.is_none() {
            bail!("Relay Only needs a relay address. Set it under Connection.");
        }
        let name = self.options.username.clone();
        if !p2p::valid_name(&name) {
            bail!("Your name must be 1 to 16 letters, digits or underscores.");
        }
        let session = (self.remote.as_mut().filter(|s| s.is_local()))
            .context("Only a world of your own can be opened to friends")?;
        let dir = session.local_dir().context("This world has no folder")?;
        let banned = match std::fs::read_to_string(dir.join(BANNED_FILE)) {
            Ok(text) => banned(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => return Err(error).context("The list of banned players cannot be read"),
        };
        let identity = Identity::load_or_create(&door::identity_path())
            .context("This game's key for playing together cannot be read")?;
        let shelf = Shelf::new(&self.mods.shared())?;
        let options = Options {
            relay,
            meeting: Some(p2p::MEETING.into()),
            direct,
            nat: direct,
            ..Options::default()
        };
        let world = self.playing_world.clone();
        session.host(Door::open(identity, options, world, name, shelf, banned)?)?;
        self.mods.freeze(Some(MODS_FROZEN));
        self.party.frozen = true;
        Ok(())
    }

    /// False if they were gone already.
    fn send_out(&mut self, id: i32, ban: bool) -> Result<bool> {
        let Some(session) = &mut self.remote else {
            return Ok(false);
        };
        let guest = session
            .hosting()
            .and_then(|server| server.listed().into_iter().find(|guest| guest.id == id));
        let Some(guest) = guest else {
            return Ok(false);
        };
        session.send_out(id, ban);
        self.party.shown = None;
        if ban {
            use std::io::Write as _;
            let dir = session.local_dir().context("This world has no folder")?;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(BANNED_FILE))
                .and_then(|mut file| writeln!(file, "{} {}", hex(guest.key), guest.name))
                .context("They are out, but may come back another time")?;
        }
        Ok(true)
    }

    fn begin_join(&mut self, request: Request) {
        let wake = self.wake.clone();
        self.party.visited = Some(request.clone());
        self.gui.friends.scroll = 0;
        self.party.join = Some(Join::start(request, move || {
            let _ = wake.send_event(());
        }));
        self.gui.friends.joining = Some(shown(&Progress::Connecting(Stage::Host)));
        self.gui.screen = gui::Screen::JoinProgress;
        self.capture(false);
    }

    /// The connection to a friend's world was lost: true when the game goes back to it by
    /// itself. Called before the session is let go.
    pub(super) fn return_to_friend(&mut self) -> bool {
        let lost = self.remote.as_ref().is_some_and(|s| s.lost_friend());
        if lost && self.party.visited.is_some() {
            self.await_return(0);
            return true;
        }
        false
    }

    fn await_return(&mut self, tries: usize) {
        let next = Instant::now() + Duration::from_secs(RETRIES[tries]);
        self.party.returning = Some((tries, next));
        self.gui.friends.joining = Some(Joining::Progress {
            title: "Reconnecting...".into(),
            detail: format!(
                "The connection was lost. Try {} of {}",
                tries + 1,
                RETRIES.len()
            ),
            fraction: None,
        });
        // Leaving it leads to where the invite is typed.
        self.gui.friends.returns = Some(gui::Screen::Multiplayer);
        self.gui.screen = gui::Screen::JoinProgress;
    }

    /// Once a turn: what became of a join, and what the screens show of it all.
    pub(super) fn update_friends(&mut self) {
        self.follow_join();
        if self.gui.screen == gui::Screen::JoinFriend {
            let invite: Option<Invite> = self.gui.friends.invite.trim().parse().ok();
            self.gui.friends.by = invite.and_then(|i| i.relay().map(str::to_owned));
        }
        let hosting = self.remote.as_ref().is_some_and(|s| s.hosting().is_some());
        if !hosting {
            self.gui.friends.hosting = None;
            if std::mem::take(&mut self.party.frozen) {
                self.mods.freeze(None);
            }
        } else if (self.party.shown).is_none_or(|shown| shown.elapsed() >= STATUS_EVERY) {
            self.party.shown = Some(Instant::now());
            self.show_hosting();
        }
        // The visit is over, and with it the world's mods.
        let visiting = self.remote.as_ref().is_some_and(|s| s.friend().is_some());
        if !visiting && self.party.join.is_none() && self.party.returning.is_none() {
            self.mods.end_session();
        }
    }

    /// When the way back to a friend is next tried.
    pub(super) fn return_due(&self) -> Option<Instant> {
        let (_, due) = self.party.returning?;
        self.party.join.is_none().then_some(due)
    }

    fn show_hosting(&mut self) {
        let Some(server) = self.remote.as_ref().and_then(|s| s.hosting()) else {
            return;
        };
        let door = server.door();
        let status = door.status();
        let relayed = status.relay != RelayState::None;
        // Copied before the router has answered, it would be of use on this network alone.
        // The meeting server knows where this game is whatever the router says.
        let met = status.meeting == RelayState::Ready;
        let invite_ready = (relayed || met || !status.searching) && door.invite().is_some();
        // Until the meeting server has had its time to answer nothing is wrong yet.
        let failed = matches!(status.meeting, RelayState::None | RelayState::Failed(_));
        let shut = (!relayed && failed && !status.searching && !status.mapped)
            .then(|| shut(status.trouble).to_owned());
        let direct = self.gui.options.p2p_direct;
        let status = match status.relay {
            RelayState::Connecting => "Connecting to the relay...".into(),
            RelayState::Failed(reason) => format!("Relay: {reason}"),
            RelayState::Ready if direct => "Your world is open, directly or by the relay".into(),
            RelayState::Ready => "Your world is open by the relay".into(),
            RelayState::None if status.searching && !met => {
                "Asking your router to let friends in...".into()
            }
            RelayState::None => "Your world is open".into(),
        };
        let guests = server.listed().into_iter().map(|guest| {
            let way = match guest.path {
                PathKind::Direct => "direct",
                PathKind::Relay => "by the relay",
            };
            GuestRow {
                id: guest.id,
                detail: format!("{} ms, {way}", guest.ping.as_millis()),
                name: guest.name,
            }
        });
        let waiting = door.waiting().into_iter().map(|knock| {
            if knock.fetching {
                format!("{} (downloading mods)", knock.name)
            } else {
                knock.name
            }
        });
        self.gui.friends.hosting = Some(Hosting {
            status,
            invite_ready,
            shut,
            guests: guests.collect(),
            waiting: waiting.collect(),
        });
    }

    fn follow_join(&mut self) {
        if let Some((_, due)) = self.party.returning
            && self.party.join.is_none()
            && Instant::now() >= due
            && let Some(request) = self.party.visited.clone()
        {
            self.begin_join(request);
        }
        let Some(join) = &self.party.join else {
            return;
        };
        if let Some(result) = join.result() {
            let scope = join.scope();
            self.party.join = None;
            self.gui.friends.joining = None;
            match result.and_then(|joined| self.enter_friend(joined, &scope)) {
                Ok(()) => self.party.returning = None,
                Err(error) => self.join_failed(&error),
            }
            return;
        }
        let progress = join.progress();
        if progress == Progress::Starting
            && let Some(packs) = join.take_packs()
        {
            let started = self.mods.begin_session(&join.scope(), packs);
            // Their blocks are known before the world that is made of them comes in.
            self.sync_mod_terrain();
            if let Some(join) = &self.party.join {
                join.started(started);
            }
        }
        self.gui.friends.joining = Some(shown(&progress));
        let asking = matches!(progress, Progress::Asking { .. });
        if asking && self.gui.screen == gui::Screen::JoinProgress {
            self.gui.friends.scroll = 0;
            self.gui.screen = gui::Screen::ModConsent;
        } else if !asking && self.gui.screen == gui::Screen::ModConsent {
            self.gui.screen = gui::Screen::JoinProgress;
        }
    }

    fn enter_friend(&mut self, joined: Joined, scope: &str) -> Result<()> {
        let path = joined.path;
        self.read_old_minimap(&format!("friend:{scope}"));
        self.mod_draw.friend = Some(scope.to_owned());
        // Nobody else is told whose world it is.
        self.options.server = Some(p2p::LABEL.into());
        self.enter_world(joined.session, None)?;
        if let Some(session) = &mut self.remote {
            let line = match path {
                PathKind::Direct => "Connected to your friend directly.",
                PathKind::Relay => "Connected to your friend by the relay.",
            };
            session.chat.push_back((line.into(), Instant::now()));
        }
        Ok(())
    }

    fn join_failed(&mut self, error: &anyhow::Error) {
        self.mods.end_session();
        if let Some((tries, _)) = self.party.returning
            && tries + 1 < RETRIES.len()
        {
            self.await_return(tries + 1);
            return;
        }
        self.party.returning = None;
        self.gui.open_friends(gui::Screen::JoinFriend);
        self.gui.friends.notice = format!("{error:#}");
    }
}

/// The browser can open no connection from game to game, and shows no way to these screens.
#[cfg(target_arch = "wasm32")]
impl App {
    pub(super) fn friends_action(&mut self, _action: FriendsAction) -> Result<()> {
        Ok(())
    }

    pub(super) fn return_to_friend(&mut self) -> bool {
        false
    }

    pub(super) fn return_due(&self) -> Option<Instant> {
        None
    }

    pub(super) fn update_friends(&mut self) {}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn banned_players_are_read_back() {
        let key = PublicKey(std::array::from_fn(|n| n as u8 * 7));
        let text = format!("{} Ann\n\nnot a key\n{}\n", hex(key), "zz".repeat(32));
        assert_eq!(banned(&text).into_iter().collect::<Vec<_>>(), [key.0]);
    }
}
