//! The Voice Chat screen (Oxide Settings > Voice Chat...) and its Voice Players screen. Voice
//! chat itself is `audio::voice`; the game copies what these screens show into `VoicePanel`
//! each frame they are open (`app::voice_chat`), so the GUI needs nothing of the audio code.

use super::{layout::Add, *};

/// Players listed on a page of the Voice Players screen.
pub const PLAYERS_PER_PAGE: usize = 6;
/// How far apart the Voice Chat screen's rows are: closer than Beta's 24, for its eight rows.
const ROW: f32 = 22.;
/// The longest device name a button shows, in characters.
const DEVICE_NAME: usize = 34;
/// The level of a closed microphone, as `audio::voice` gives it.
const LEVEL_FLOOR: f32 = -90.;

/// What the voice screens show of voice chat.
#[derive(Clone, Debug, Default)]
pub struct VoicePanel {
    /// The microphones and outputs there are; `None` while they are still being listed.
    pub inputs: Option<Vec<String>>,
    pub outputs: Option<Vec<String>>,
    /// Where voice chat stands, and whether that is a problem (drawn in red).
    pub status: String,
    pub problem: bool,
    /// How loud the microphone is, in dB, and whether that opens voice activation's gate.
    pub level_db: f32,
    pub gate_open: bool,
    /// The voice is being sent now.
    pub transmitting: bool,
    /// The microphone test is on.
    pub testing: bool,
    /// The players on the Voice Players screen, and its page.
    pub players: Vec<PlayerRow>,
    pub page: usize,
}

/// A player on the Voice Players screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRow {
    pub name: String,
    /// Being heard now.
    pub talking: bool,
}

/// The top of the Voice Chat screen's first row.
fn voice_top(h: f32) -> f32 {
    (h / 6. - 16.).max(24.)
}

/// A device's name as its button shows it: the default when none was chosen.
fn device_label(what: &str, name: &str, default: &str) -> String {
    let name = if name.is_empty() { default } else { name };
    let mut shown: String = name.chars().take(DEVICE_NAME).collect();
    if shown.len() < name.len() {
        shown.push_str("...");
    }
    format!("{what}: {shown}")
}

/// The next device after `current` in `devices`, the default ("") coming before the first.
pub fn next_device(devices: &[String], current: &str) -> String {
    let at = devices.iter().position(|d| d == current);
    match at {
        None if current.is_empty() => devices.first().cloned().unwrap_or_default(),
        // A device no longer there: back to the default.
        None => String::new(),
        Some(i) => devices.get(i + 1).cloned().unwrap_or_default(),
    }
}

/// A key binding's button: its name, or `> name <` while waiting for a key.
fn binding_label(gui: &Gui, what: &str, index: usize) -> String {
    let key = key_name(gui.options.bindings[index]);
    if gui.pending_binding == Some(index) {
        format!("{what}: > {key} <")
    } else {
        format!("{what}: {key}")
    }
}

pub(super) fn voice_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    use crate::settings::{MIC_MUTE_BINDING, PUSH_TO_TALK_BINDING};
    let top = voice_top(h);
    let (left, right) = (w / 2. - 155., w / 2. + 5.);
    let cell = |column: usize, row: usize| {
        [
            if column == 0 { left } else { right },
            top + row as f32 * ROW,
            150.,
            20.,
        ]
    };
    for (i, setting) in Setting::VOICE.iter().enumerate() {
        add(
            cell(i % 2, i / 2),
            &gui.options.label(*setting),
            true,
            Action::Change(*setting),
        );
    }
    let wide = |row: usize| [left, top + row as f32 * ROW, 310., 20.];
    add(
        wide(3),
        &device_label("Microphone", &gui.options.voice_input, "Default"),
        gui.voice.inputs.is_some(),
        Action::VoiceInputDevice,
    );
    add(
        wide(4),
        &device_label("Voice Output", &gui.options.voice_output, "Same as Game"),
        gui.voice.outputs.is_some(),
        Action::VoiceOutputDevice,
    );
    add(
        cell(0, 5),
        &binding_label(gui, "Push to Talk", PUSH_TO_TALK_BINDING),
        true,
        Action::Rebind(PUSH_TO_TALK_BINDING),
    );
    add(
        cell(1, 5),
        &binding_label(gui, "Mute Key", MIC_MUTE_BINDING),
        true,
        Action::Rebind(MIC_MUTE_BINDING),
    );
    add(
        cell(0, 6),
        if gui.voice.testing {
            "Test Microphone: ON"
        } else {
            "Test Microphone: OFF"
        },
        true,
        Action::VoiceTest,
    );
    let mute = Setting::VoiceMicMute;
    add(
        cell(1, 6),
        &gui.options.label(mute),
        true,
        Action::Change(mute),
    );
    let indicator = Setting::VoiceIndicator;
    add(
        cell(0, 7),
        &gui.options.label(indicator),
        true,
        Action::Change(indicator),
    );
    add(cell(1, 7), "Players...", true, Action::VoicePlayers);
    add(
        [w / 2. - 100., h - 22., 200., 20.],
        "Done",
        true,
        Action::SettingsDone,
    );
}

/// The Voice Players screen's row `row`: its top.
fn player_row_y(row: usize) -> f32 {
    40. + row as f32 * 24.
}

pub(super) fn voice_players_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let first = gui.voice.page * PLAYERS_PER_PAGE;
    for (row, player) in gui
        .voice
        .players
        .iter()
        .skip(first)
        .take(PLAYERS_PER_PAGE)
        .enumerate()
    {
        let index = first + row;
        let y = player_row_y(row);
        let saved = gui.options.voice_player(&player.name);
        add(
            [w / 2. - 30., y, 70., 20.],
            if saved.muted { "Unmute" } else { "Mute" },
            true,
            Action::VoicePlayerMute(index),
        );
        add(
            [w / 2. + 45., y, 20., 20.],
            "-",
            !saved.muted && saved.volume > 0,
            Action::VoicePlayerVolume(index, false),
        );
        add(
            [w / 2. + 110., y, 20., 20.],
            "+",
            !saved.muted && saved.volume < crate::settings::VOICE_PLAYER_MAX_VOLUME,
            Action::VoicePlayerVolume(index, true),
        );
    }
    let x = w / 2. - 100.;
    let pages = gui.voice.players.len().div_ceil(PLAYERS_PER_PAGE).max(1);
    add(
        [x, h - 28., 48., 20.],
        "<",
        gui.voice.page > 0,
        Action::VoicePlayersPage(false),
    );
    add(
        [x + 52., h - 28., 96., 20.],
        "Done",
        true,
        Action::SettingsDone,
    );
    add(
        [x + 152., h - 28., 48., 20.],
        ">",
        gui.voice.page + 1 < pages,
        Action::VoicePlayersPage(true),
    );
}

impl Gui {
    pub(super) fn draw_voice(&self, b: &mut Builder<'_>, w: f32, h: f32) {
        let top = voice_top(h);
        b.center("Voice Chat", w / 2., top - 14., [1.; 3]);
        // The microphone's level, under the Activation Level slider whose scale it shares
        // (-70 to -10 dB): green while it is loud enough to be sent.
        if self.voice.level_db > LEVEL_FLOOR || self.voice.testing {
            let [x, y] = [w / 2. - 155., top + 2. * ROW + 20.];
            let fraction = ((self.voice.level_db + 70.) / 60.).clamp(0., 1.);
            b.solid([x, y, 150., 2.], [0.15; 3]);
            let color = if self.voice.gate_open || self.voice.transmitting {
                [0.33, 1., 0.33]
            } else {
                [0.6; 3]
            };
            b.solid([x, y, 150. * fraction, 2.], color);
        }
        let color = if self.voice.problem {
            [1., 0.33, 0.33]
        } else if self.voice.transmitting {
            [0.33, 1., 0.33]
        } else {
            [0.75; 3]
        };
        let status = fit(&self.voice.status, b, w - 10.);
        b.center(&status, w / 2., top + 8. * ROW + 4., color);
    }

    pub(super) fn draw_voice_players(&self, b: &mut Builder<'_>, w: f32) {
        b.center("Voice Players", w / 2., 20., [1.; 3]);
        if self.voice.players.is_empty() {
            b.center("No one with voice chat is near", w / 2., 72., [0.75; 3]);
        }
        let first = self.voice.page * PLAYERS_PER_PAGE;
        for (row, player) in self
            .voice
            .players
            .iter()
            .skip(first)
            .take(PLAYERS_PER_PAGE)
            .enumerate()
        {
            let y = player_row_y(row) + 6.;
            let saved = self.options.voice_player(&player.name);
            let name = fit(&player.name, b, 100.);
            let color = if player.talking {
                crate::hud::speaker_icon(b, w / 2. - 155., y, [0.33, 1., 0.33]);
                [0.33, 1., 0.33]
            } else if saved.muted {
                [0.6; 3]
            } else {
                [1.; 3]
            };
            b.text(&name, w / 2. - 144., y, color);
            let volume = if saved.muted {
                "Muted".to_owned()
            } else {
                format!("{}%", saved.volume)
            };
            b.center(&volume, w / 2. + 88., y, [0.85; 3]);
        }
    }
}
