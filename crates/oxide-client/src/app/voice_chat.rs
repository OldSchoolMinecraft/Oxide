//! Voice chat in the game (`audio::voice`): what it is told each frame, its two keys, and what
//! its screens change.

use super::*;

/// Where a player's voice comes from: about their mouth, above the feet an entity is placed by.
const MOUTH: f64 = 1.5;

impl App {
    /// Whether the push-to-talk key is held down: in the game, with nothing over it.
    pub(super) fn push_to_talk_held(&self) -> bool {
        self.captured
            && self.gui.screen == gui::Screen::Game
            && self
                .keys
                .contains(&self.gui.options.bindings[settings::PUSH_TO_TALK_BINDING])
    }

    /// Once a frame, after the listener has moved: the server's voice chat, the other players
    /// and where they are, and the keys.
    pub(super) fn update_voice(&mut self) {
        let now = Instant::now();
        let push_to_talk = self.push_to_talk_held();
        let (hydra, config, relay, players) = match &self.remote {
            Some(session) => (
                session.hydra_channel(),
                session.hydra_voice(),
                session.voice_relay(),
                session
                    .entities
                    .tracked
                    .iter()
                    .filter_map(|(&id, entity)| match &entity.kind {
                        entities::Kind::Player(name) => {
                            let feet = entity.transform(now).0;
                            Some((id, name.clone(), feet + glam::DVec3::Y * MOUTH))
                        }
                        _ => None,
                    })
                    .collect(),
            ),
            None => (None, None, None, Vec::new()),
        };
        self.voice.update(
            voice::World {
                hydra,
                config,
                relay,
                speaker: &|uuid| {
                    (self.remote.as_ref())
                        .map_or((None, false), |session| session.voice_speaker(uuid))
                },
                players,
                listener: self.camera.precise_position(),
                push_to_talk,
            },
            &self.gui.options,
            &mut self.effects,
        );
        self.refresh_voice_panel();
        self.show_voice();
    }

    /// Who is talking, on the HUD and over their heads, and this player's microphone.
    fn show_voice(&mut self) {
        let options = &self.gui.options;
        let on = options.voice_chat && self.voice.config().is_some();
        if let Some(session) = &mut self.remote {
            for (&id, entity) in &mut session.entities.tracked {
                entity.talking = on && self.voice.is_talking(id);
            }
        }
        self.hud.voice_corner = options.voice_indicator;
        self.hud.voice.clear();
        if !on {
            return;
        }
        const TALKING: [f32; 3] = [0.33, 1., 0.33];
        if options.voice_mic_muted {
            self.hud.voice.push(hud::VoiceLine {
                text: "Mic muted".into(),
                color: [1., 0.4, 0.4],
                speaking: false,
            });
        } else if self.voice.transmitting() {
            self.hud.voice.push(hud::VoiceLine {
                text: "You".into(),
                color: TALKING,
                speaking: true,
            });
        }
        for (_, name) in self.voice.talking() {
            self.hud.voice.push(hud::VoiceLine {
                text: if name.is_empty() {
                    "Another player".into()
                } else {
                    name.clone()
                },
                color: TALKING,
                speaking: true,
            });
        }
    }

    /// The microphone mute key: mutes or unmutes, and says which.
    pub(super) fn toggle_mic_mute(&mut self) {
        let muted = !self.gui.options.voice_mic_muted;
        self.gui.options.voice_mic_muted = muted;
        self.persist_options();
        if let Some(session) = &mut self.remote {
            let line = if muted {
                "§7Microphone muted."
            } else {
                "§7Microphone on."
            };
            session.chat.push_back((line.into(), Instant::now()));
        }
    }
}

/// Another player's voice is turned up or down by this much, in percent.
const VOLUME_STEP: u8 = 10;

impl App {
    /// A button of the voice screens.
    pub(super) fn voice_menu_action(&mut self, action: gui::Action) {
        use gui::Action;
        match action {
            Action::VoiceChat => {
                self.gui.pending_binding = None;
                self.gui.screen = gui::Screen::VoiceChat;
                // Listed on a thread of their own; the buttons wait for them.
                self.voice.devices(true);
                self.refresh_voice_panel();
            }
            Action::VoiceInputDevice | Action::VoiceOutputDevice => {
                let input = action == Action::VoiceInputDevice;
                let Some(devices) = self.voice.devices(false) else {
                    return;
                };
                let options = &mut self.gui.options;
                if input {
                    options.voice_input = gui::next_device(&devices.inputs, &options.voice_input);
                } else {
                    options.voice_output =
                        gui::next_device(&devices.outputs, &options.voice_output);
                }
                self.persist_options();
            }
            Action::VoiceTest => {
                let on = !self.voice.testing();
                self.voice.set_test(on);
            }
            Action::VoicePlayers => {
                self.gui.pending_binding = None;
                self.gui.voice.page = 0;
                self.gui.screen = gui::Screen::VoicePlayers;
                self.refresh_voice_panel();
            }
            Action::VoicePlayerMute(index) | Action::VoicePlayerVolume(index, _) => {
                let Some(name) = self.gui.voice.players.get(index).map(|p| p.name.clone()) else {
                    return;
                };
                let mut player = self.gui.options.voice_player(&name);
                match action {
                    Action::VoicePlayerVolume(_, true) => {
                        player.volume = player
                            .volume
                            .saturating_add(VOLUME_STEP)
                            .min(settings::VOICE_PLAYER_MAX_VOLUME);
                    }
                    Action::VoicePlayerVolume(_, false) => {
                        player.volume = player.volume.saturating_sub(VOLUME_STEP);
                    }
                    _ => player.muted = !player.muted,
                }
                self.gui.options.set_voice_player(&name, player);
                self.persist_options();
            }
            Action::VoicePlayersPage(next) => {
                let pages = self
                    .gui
                    .voice
                    .players
                    .len()
                    .div_ceil(gui::PLAYERS_PER_PAGE)
                    .max(1);
                let page = &mut self.gui.voice.page;
                *page = if next {
                    (*page + 1).min(pages - 1)
                } else {
                    page.saturating_sub(1)
                };
            }
            _ => {}
        }
    }

    /// Copies what the voice screens show into the GUI, while one is open; the microphone
    /// test ends when they close.
    pub(super) fn refresh_voice_panel(&mut self) {
        let screen = self.gui.screen;
        if !matches!(screen, gui::Screen::VoiceChat | gui::Screen::VoicePlayers) {
            if self.voice.testing() {
                self.voice.set_test(false);
            }
            return;
        }
        let devices = self.voice.devices(false);
        let status = self.voice.status(&self.gui.options);
        let players = (screen == gui::Screen::VoicePlayers).then(|| self.voice_players());
        let panel = &mut self.gui.voice;
        panel.inputs = devices.as_ref().map(|d| d.inputs.clone());
        panel.outputs = devices.map(|d| d.outputs);
        panel.status = status.line;
        panel.problem = status.problem;
        panel.level_db = self.voice.level_db();
        panel.gate_open = self.voice.gate_open();
        panel.transmitting = self.voice.transmitting();
        panel.testing = self.voice.testing();
        if let Some(players) = players {
            panel.players = players;
            let pages = panel.players.len().div_ceil(gui::PLAYERS_PER_PAGE).max(1);
            panel.page = panel.page.min(pages - 1);
        }
    }

    /// Who the Voice Players screen lists: the players near with voice chat on, anyone being
    /// heard, and anyone muted or turned up or down before, by name.
    fn voice_players(&self) -> Vec<gui::PlayerRow> {
        let mut names: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                names.push(name.to_owned());
            }
        };
        if let Some(session) = &self.remote {
            let own = session.entities.own_id;
            for id in session.hydra_voice_players() {
                if Some(id) != own
                    && let Some(entity) = session.entities.tracked.get(&id)
                    && let entities::Kind::Player(name) = &entity.kind
                {
                    add(name);
                }
            }
        }
        for (_, name) in self.voice.talking() {
            if !name.is_empty() {
                add(name);
            }
        }
        for name in self.gui.options.voice_players.keys() {
            add(name);
        }
        names.sort_by_key(|name| name.to_lowercase());
        names
            .into_iter()
            .map(|name| gui::PlayerRow {
                talking: self
                    .voice
                    .talking()
                    .iter()
                    .any(|(_, talker)| talker.eq_ignore_ascii_case(&name)),
                name,
            })
            .collect()
    }
}
