//! Proximity voice chat: between Oxide players over a Hydra server's channel, or with the players
//! of any client over an Evolutions server's voice relay. The channel is used where there is both.
//!
//! - [`capture`]: the microphone's thread: push to talk or voice activation, conditioning,
//!   coding ([`codec`], Opus) and sending.
//! - [`crate::hydra::voice`]: the voice's own stream on the Hydra connection.
//! - [`crate::evolutions::voip`]: the relay.
//! - [`jitter`]: each speaker's packets, held just long enough and decoded in order.
//! - [`playback`]: a speaker's voice as a rodio source, played by [`crate::effects::Effects`]
//!   where the speaker stands, through its panning and raytraced audio as any sound there is.
//!
//! [`VoiceChat`] ties them together once a frame: it says to the server whether this player
//! has voice chat on, opens the voice stream and the microphone when they are needed and closes
//! them when not, keeps the microphone's controls in step with the settings and the
//! push-to-talk key, starts a voice playing for each player heard and sets how loud it is for
//! where they are, and stops it when they fall quiet. A microphone that fails or a stream that
//! drops is tried again a little later, never in a way that holds up the game.

pub mod capture;
pub mod codec;
pub mod dsp;
pub mod jitter;
pub mod playback;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex},
    thread,
};

use glam::DVec3;
use web_time::{Duration, Instant};

use crate::{
    effects::Effects,
    evolutions::{Uuid, voip},
    hydra::{
        HydraChannel, VoiceConfig,
        voice::{self as wire, VoiceLink},
    },
    settings::Settings,
};

/// The microphone test's own "speaker".
pub const LOOPBACK: i32 = i32::MIN;
/// A speaker quiet this long has their voice stopped, to be started again when they talk.
const SPEAKER_TIMEOUT: Duration = Duration::from_secs(8);
/// How long to wait before trying a microphone or a voice stream that failed again.
const RETRY: Duration = Duration::from_secs(3);
/// How often the bitrate is weighed against the frames the connection dropped.
const ADAPT_EVERY: Duration = Duration::from_secs(2);
/// Within this share of the range a voice is heard at its full volume.
const NEAR: f64 = 0.15;

/// The most speakers told apart on a voice relay at once.
const MAX_RELAYED: usize = 256;

/// What carries the voices.
pub enum Link {
    Hydra(VoiceLink),
    Relay(voip::Relay),
}

impl Link {
    /// Sends one frame of this player's voice at once or not at all; never blocks.
    fn send(&self, seq: u16, end: bool, opus: &[u8]) {
        match self {
            Self::Hydra(link) => {
                let flags = if end { wire::FRAME_END } else { 0 };
                if let Ok(frame) = wire::frame(seq, flags, opus) {
                    link.send(frame);
                }
            }
            Self::Relay(relay) => relay.send(opus),
        }
    }

    fn is_open(&self) -> bool {
        match self {
            Self::Hydra(link) => link.is_open(),
            Self::Relay(relay) => relay.is_open(),
        }
    }

    /// How many of this player's frames the connection is known to have lost.
    fn dropped(&self) -> u64 {
        match self {
            Self::Hydra(link) => link.dropped(),
            Self::Relay(_) => 0,
        }
    }
}

/// What a [`Link`] is to be open on.
#[derive(Clone, PartialEq)]
enum Route {
    /// The Hydra channel with this id.
    Hydra(usize),
    Relay(voip::Offer),
}

/// A speaker on the voice relay, which knows them by UUID.
#[derive(Clone, Copy)]
struct Relayed {
    /// What their voice is kept and played under. No entity has it: it is below them all.
    voice: i32,
    /// Where they said they are.
    at: DVec3,
    last: Instant,
}

/// The speakers heard on the voice relay a moment ago.
#[derive(Default)]
struct RelayedSpeakers {
    speakers: HashMap<Uuid, Relayed>,
    /// How many there have been, which numbers their voices.
    seen: i32,
}

/// Voices heard on the voice stream, by speaker: filled on its reader thread.
#[derive(Default)]
struct Speakers {
    voices: Mutex<HashMap<i32, playback::Shared>>,
    /// The speakers of a voice relay.
    relayed: Mutex<RelayedSpeakers>,
    /// Speakers this player muted: their frames are not even decoded.
    muted: Mutex<HashSet<i32>>,
}

impl Speakers {
    fn heard(&self, voice: wire::Heard) {
        let Some(jitter) = self.jitter(voice.entity) else {
            return;
        };
        jitter.lock().unwrap_or_else(|e| e.into_inner()).push(
            voice.seq,
            voice.flags & wire::FRAME_END != 0,
            &voice.opus,
            Instant::now(),
        );
    }

    fn relayed(&self, heard: voip::Heard) {
        let voice = {
            let mut relayed = self.relayed.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            if let Some(speaker) = relayed.speakers.get_mut(&heard.speaker) {
                speaker.at = heard.at;
                speaker.last = now;
                speaker.voice
            } else if relayed.speakers.len() < MAX_RELAYED {
                // Entities are numbered from 0 up, so these never meet them.
                relayed.seen = (relayed.seen + 1) % (i32::MAX / 2);
                let voice = LOOPBACK + relayed.seen.max(1);
                let speaker = Relayed {
                    voice,
                    at: heard.at,
                    last: now,
                };
                relayed.speakers.insert(heard.speaker, speaker);
                voice
            } else {
                return;
            }
        };
        if let Some(jitter) = self.jitter(voice) {
            let mut jitter = jitter.lock().unwrap_or_else(|e| e.into_inner());
            jitter.push_unnumbered(&heard.opus, Instant::now());
        }
    }

    /// Where the packets of `speaker` go; `None` for one this player muted.
    fn jitter(&self, speaker: i32) -> Option<playback::Shared> {
        let muted = self.muted.lock().unwrap_or_else(|e| e.into_inner());
        if muted.contains(&speaker) {
            return None;
        }
        drop(muted);
        let mut voices = self.voices.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(jitter) = voices.get(&speaker) {
            return Some(jitter.clone());
        }
        match jitter::Jitter::new() {
            Ok(jitter) => {
                let jitter = Arc::new(Mutex::new(jitter));
                voices.insert(speaker, jitter.clone());
                Some(jitter)
            }
            Err(error) => {
                eprintln!("{error:#}");
                None
            }
        }
    }

    fn clear(&self) {
        self.voices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.relayed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .speakers
            .clear();
    }
}

/// One frame's view of the game, for [`VoiceChat::update`].
pub struct World<'a> {
    /// The server's Hydra channel, while connected to a server.
    pub hydra: Option<&'a HydraChannel>,
    /// What its voice chat is for this player, once it said.
    pub config: Option<VoiceConfig>,
    /// The voice relay of an Evolutions server, where this player may use it, and whether they
    /// may talk there.
    pub relay: Option<(&'a voip::Offer, bool)>,
    /// The name of a speaker on the relay, where it is known, and whether they are in this
    /// player's voice party.
    pub speaker: &'a dyn Fn(&Uuid) -> (Option<String>, bool),
    /// The other players in view: entity id, name and where their head is.
    pub players: Vec<(i32, String, DVec3)>,
    /// Where this player hears from.
    pub listener: DVec3,
    /// The push-to-talk key is held, in the game.
    pub push_to_talk: bool,
}

/// One speaker, as of this frame.
struct Speaker {
    /// Empty where it is not known.
    name: String,
    /// The player's entity, where they are in view.
    entity: Option<i32>,
    /// Where the voice comes from; `None` for no place.
    position: Option<DVec3>,
    /// How loud it is for how far away they are.
    distance: f32,
}

/// Where voice chat stands, in a few words, for the Voice Chat screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub line: String,
    /// Something is wrong (the microphone, the output device).
    pub problem: bool,
}

/// The input and output devices, by name, as last listed.
#[derive(Clone, Debug, Default)]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

pub struct VoiceChat {
    controls: Arc<capture::Controls>,
    outlets: Arc<Mutex<capture::Outlets>>,
    capture: Option<capture::Capture>,
    capture_failed: Option<(Instant, String)>,
    link: Option<(Route, Arc<Link>)>,
    link_failed: Option<(Route, Instant)>,
    /// What the server was last told of whether this player listens, and on which channel.
    told: Option<(usize, bool)>,
    speakers: Arc<Speakers>,
    loopback: Option<playback::Shared>,
    /// The microphone test is on.
    test: bool,
    config: Option<VoiceConfig>,
    /// The bitrate the connection allows now, and when and against what it was last weighed.
    bitrate_cap: i32,
    adapted: (Instant, u64),
    output_error: Option<String>,
    /// The devices as last listed, and whether a listing is under way.
    devices: Arc<Mutex<(Option<Devices>, bool)>>,
    /// Speakers heard now, by entity id, with their names where known, for the HUD.
    talking: Vec<(i32, String)>,
}

impl Default for VoiceChat {
    fn default() -> Self {
        Self {
            controls: Default::default(),
            outlets: Default::default(),
            capture: None,
            capture_failed: None,
            link: None,
            link_failed: None,
            told: None,
            speakers: Default::default(),
            loopback: None,
            test: false,
            config: None,
            bitrate_cap: codec::BITRATES[2],
            adapted: (Instant::now(), 0),
            output_error: None,
            devices: Default::default(),
            talking: Vec::new(),
        }
    }
}

/// How loud a voice is `distance` blocks away when voices carry `range` (0: everywhere).
pub fn distance_gain(distance: f64, range: u16) -> f32 {
    if range == 0 {
        return 1.;
    }
    let range = f64::from(range);
    let near = range * NEAR;
    if distance <= near {
        1.
    } else {
        // Falling away faster at first, as a voice in the open does, to nothing at the range.
        ((range - distance) / (range - near))
            .clamp(0., 1.)
            .powf(1.5) as f32
    }
}

impl VoiceChat {
    /// Turns the microphone test on or off: what the microphone picks up is played back here,
    /// coded and decoded as the others would hear it, whether or not there is a server.
    pub fn set_test(&mut self, on: bool) {
        self.test = on;
    }

    pub fn testing(&self) -> bool {
        self.test
    }

    /// How loud the microphone is, in dB, while it is open.
    pub fn level_db(&self) -> f32 {
        if self.capture.is_some() {
            self.controls.level_db()
        } else {
            dsp::FLOOR_DB
        }
    }

    /// The voice is being sent to the others now.
    pub fn transmitting(&self) -> bool {
        self.capture.is_some()
            && self
                .controls
                .transmitting
                .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Voice activation's gate is open: the microphone is louder than the threshold.
    pub fn gate_open(&self) -> bool {
        self.capture.is_some()
            && self
                .controls
                .gate_open
                .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The players being heard now, with their names, for the HUD.
    pub fn talking(&self) -> &[(i32, String)] {
        &self.talking
    }

    /// Whether the player with entity `id` is being heard now.
    pub fn is_talking(&self, id: i32) -> bool {
        self.talking.iter().any(|(talker, _)| *talker == id)
    }

    /// The server's voice chat, while connected to one that has it.
    pub fn config(&self) -> Option<VoiceConfig> {
        self.config.filter(|config| config.available)
    }

    /// The devices, listed on a thread of its own the first time they are asked for (listing
    /// can take a moment); `None` until then. `refresh` lists them again.
    pub fn devices(&mut self, refresh: bool) -> Option<Devices> {
        let mut state = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        if (state.0.is_none() || refresh) && !state.1 {
            state.1 = true;
            let devices = self.devices.clone();
            let spawned = thread::Builder::new()
                .name("voice-devices".into())
                .spawn(move || {
                    let found = Devices {
                        inputs: capture::input_devices(),
                        outputs: capture::output_devices(),
                    };
                    *devices.lock().unwrap_or_else(|e| e.into_inner()) = (Some(found), false);
                });
            if spawned.is_err() {
                state.1 = false;
            }
        }
        state.0.clone()
    }

    /// Where voice chat stands, for the Voice Chat screen.
    pub fn status(&self, settings: &Settings) -> Status {
        let problem = |line: String| Status {
            line,
            problem: true,
        };
        if let Some((_, error)) = &self.capture_failed {
            return problem(format!("Microphone: {error}"));
        }
        if let Some(error) = &self.output_error {
            return problem(format!("Output: {error}"));
        }
        let line = if !settings.voice_chat {
            "Voice chat is off.".into()
        } else {
            match self.config {
                None => "Not on a server with voice chat.".into(),
                Some(config) if !config.available => "This server has no voice chat.".into(),
                Some(_) if self.link.is_none() => "Connecting voice chat...".into(),
                Some(config) if !config.may_speak => {
                    "Connected. You may listen, but not speak here.".into()
                }
                Some(_) if settings.voice_mic_muted => {
                    "Connected. Your microphone is muted.".into()
                }
                Some(config) => format!(
                    "Connected. Voices carry {}.",
                    if config.range == 0 {
                        "through the whole world".into()
                    } else {
                        format!("{} blocks", config.range)
                    }
                ),
            }
        };
        Status {
            line,
            problem: false,
        }
    }

    /// Once a frame: see the module's notes.
    pub fn update(&mut self, world: World<'_>, settings: &Settings, effects: &mut Effects) {
        let now = Instant::now();
        let channel = world.hydra.filter(|hydra| hydra.is_open());
        self.config = channel.and(world.config);
        let hydra_listening =
            settings.voice_chat && self.config.is_some_and(|config| config.available);
        let mut route = channel
            .filter(|_| hydra_listening)
            .map(|hydra| Route::Hydra(hydra.id()));
        if !self.config.is_some_and(|config| config.available)
            && let Some((offer, may_speak)) = world.relay
        {
            self.config = Some(VoiceConfig {
                available: true,
                may_speak,
                range: voip::RANGE,
                max_bitrate: codec::BITRATES[2],
            });
            route = settings.voice_chat.then(|| Route::Relay(offer.clone()));
        }
        let listening = route.is_some();

        // The server is told whether to send this player voices.
        match channel {
            Some(hydra) if self.told != Some((hydra.id(), hydra_listening)) => {
                if hydra.send(crate::hydra::channel::voice_state(hydra_listening)) {
                    self.told = Some((hydra.id(), hydra_listening));
                }
            }
            Some(_) => {}
            None => self.told = None,
        }

        self.update_link(route, channel, world.listener, now);
        if let Some((_, link)) = &self.link
            && let Link::Relay(relay) = &**link
        {
            relay.set_position(world.listener);
        }
        let linked = self.link.as_ref().is_some_and(|(_, link)| link.is_open());
        let may_speak = self.config.is_some_and(|config| config.may_speak);
        let speaking = listening && may_speak && !settings.voice_mic_muted;
        self.update_capture(speaking || self.test, &settings.voice_input, now);
        self.update_controls(settings, world.push_to_talk, speaking && linked, now);

        // Speakers muted here are not decoded at all.
        let speakers = self.whereabouts(&world);
        *self
            .speakers
            .muted
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = speakers
            .iter()
            .filter(|(_, speaker)| settings.voice_player(&speaker.name).muted)
            .map(|(id, _)| *id)
            .collect();

        #[cfg(not(target_arch = "wasm32"))]
        {
            self.output_error = effects.set_voice_output(&settings.voice_output).err();
        }
        self.update_playback(&world, settings, &speakers, effects, now);
    }

    /// Everyone who may be heard, by what their voice is kept under: on the channel their entity.
    fn whereabouts(&self, world: &World<'_>) -> HashMap<i32, Speaker> {
        if !matches!(&self.link, Some((Route::Relay(_), _))) {
            let range = self.config.map_or(0, |config| config.range);
            let players = world.players.iter().map(|(id, name, at)| {
                let speaker = Speaker {
                    name: name.clone(),
                    entity: Some(*id),
                    position: Some(*at),
                    distance: distance_gain(at.distance(world.listener), range),
                };
                (*id, speaker)
            });
            return players.collect();
        }
        let relayed = {
            let relayed = self.speakers.relayed.lock();
            let mut relayed = relayed.unwrap_or_else(|e| e.into_inner());
            // Those whose voice has been stopped are gone, and are no longer asked about.
            (relayed.speakers).retain(|_, speaker| speaker.last.elapsed() < SPEAKER_TIMEOUT);
            relayed.speakers.clone()
        };
        let speakers = relayed
            .into_iter()
            .map(|(uuid, Relayed { voice, at, .. })| {
                let (name, party) = (world.speaker)(&uuid);
                let in_view = (name.as_ref()).and_then(|name| {
                    let mut players = world.players.iter();
                    players.find(|(_, player, _)| player.eq_ignore_ascii_case(name))
                });
                let speaker = Speaker {
                    name: name.unwrap_or_default(),
                    entity: in_view.map(|(id, ..)| *id),
                    // A party member out of view may be in another world, where the place means nothing.
                    position: in_view.map(|(.., head)| *head).or((!party).then_some(at)),
                    // By the place that was sent, as on every client: a relay may choose it for that.
                    distance: voip::gain(at.distance(world.listener), party),
                };
                (voice, speaker)
            });
        speakers.collect()
    }

    /// Opens the voice stream where there is one to open, and closes it when there is not.
    fn update_link(
        &mut self,
        route: Option<Route>,
        channel: Option<&HydraChannel>,
        listener: DVec3,
        now: Instant,
    ) {
        let Some(route) = route else {
            if self.link.take().is_some() {
                self.outlets.lock().unwrap_or_else(|e| e.into_inner()).link = None;
                self.speakers.clear();
            }
            self.link_failed = None;
            return;
        };
        let current = self
            .link
            .as_ref()
            .is_some_and(|(on, link)| *on == route && link.is_open());
        if current {
            return;
        }
        if self.link.take().is_some() {
            self.speakers.clear();
        }
        if (self.link_failed.as_ref())
            .is_some_and(|(on, when)| *on == route && now.duration_since(*when) < RETRY)
        {
            return;
        }
        let speakers = self.speakers.clone();
        let opened = match (&route, channel) {
            (Route::Relay(offer), _) => {
                // Its thread may fail later, to be tried again no sooner than this.
                self.link_failed = Some((route.clone(), now));
                voip::Relay::open(offer.clone(), listener, move |voice| {
                    speakers.relayed(voice);
                })
                .map(Link::Relay)
            }
            (Route::Hydra(_), Some(hydra)) => hydra
                .open_voice(move |voice| speakers.heard(voice))
                .map(Link::Hydra),
            (Route::Hydra(_), None) => return,
        };
        match opened {
            Ok(link) => {
                let link = Arc::new(link);
                self.outlets.lock().unwrap_or_else(|e| e.into_inner()).link = Some(link.clone());
                self.adapted = (now, 0);
                if matches!(route, Route::Hydra(_)) {
                    self.link_failed = None;
                }
                self.link = Some((route, link));
            }
            Err(error) => {
                eprintln!("Voice chat: {error:#}");
                self.outlets.lock().unwrap_or_else(|e| e.into_inner()).link = None;
                self.link_failed = Some((route, now));
            }
        }
    }

    /// Opens the microphone while it is wanted, on the chosen device, and closes it when not.
    fn update_capture(&mut self, wanted: bool, device: &str, now: Instant) {
        if !wanted {
            self.capture = None;
            self.capture_failed = None;
            return;
        }
        if let Some(capture) = &mut self.capture {
            // Compare settings, not the device the OS substituted for a missing mic.
            if capture.requested_device != device {
                self.capture = None;
            } else if let Some(error) = capture.failure(now) {
                eprintln!("Voice chat: {error}");
                self.capture = None;
                self.capture_failed = Some((now, error));
            } else {
                return;
            }
        }
        if self
            .capture_failed
            .as_ref()
            .is_some_and(|(when, _)| now.duration_since(*when) < RETRY)
        {
            return;
        }
        // A previous worker may still be closing. Give each microphone its own meter and keys.
        self.controls = Arc::default();
        match capture::Capture::start(device, self.controls.clone(), self.outlets.clone()) {
            Ok(capture) => {
                self.capture = Some(capture);
                self.capture_failed = None;
            }
            Err(error) => {
                let error = format!("{error:#}");
                eprintln!("Voice chat: {error}");
                self.capture_failed = Some((now, error));
            }
        }
    }

    fn update_controls(&mut self, settings: &Settings, held: bool, transmit: bool, now: Instant) {
        use std::sync::atomic::Ordering::Relaxed;
        let controls = &self.controls;
        controls.transmit.store(transmit, Relaxed);
        controls
            .push_to_talk
            .store(settings.voice_push_to_talk, Relaxed);
        controls.held.store(held && transmit, Relaxed);
        controls.set_threshold_db(-i32::from(settings.voice_threshold));
        controls.set_gain(f32::from(settings.voice_mic_volume) / 100.);
        controls.test.store(self.test, Relaxed);

        // The connection's share: a quarter less each time it dropped frames, back up slowly.
        let quality = codec::BITRATES[usize::from(settings.voice_quality.min(2))];
        if let Some((_, link)) = &self.link
            && now.duration_since(self.adapted.0) >= ADAPT_EVERY
        {
            let dropped = link.dropped();
            self.bitrate_cap = if dropped > self.adapted.1 {
                (self.bitrate_cap * 3 / 4).max(codec::MIN_BITRATE)
            } else {
                (self.bitrate_cap + 2_000).min(codec::BITRATES[2])
            };
            self.adapted = (now, dropped);
        }
        let server = self.config.map_or(i32::MAX, |config| config.max_bitrate);
        controls
            .bitrate
            .store(quality.min(server).min(self.bitrate_cap), Relaxed);
    }

    /// Starts a voice for each speaker heard, sets its place and volume, and stops the quiet ones.
    fn update_playback(
        &mut self,
        world: &World<'_>,
        settings: &Settings,
        speakers: &HashMap<i32, Speaker>,
        effects: &mut Effects,
        now: Instant,
    ) {
        let volume = f32::from(settings.voice_volume) / 100.;
        let mut heard: BTreeMap<i32, playback::Shared> = {
            let mut voices = self
                .speakers
                .voices
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            voices.retain(|_, jitter| {
                let jitter = jitter.lock().unwrap_or_else(|e| e.into_inner());
                jitter.busy()
                    || jitter
                        .last_received()
                        .is_some_and(|last| now.duration_since(last) < SPEAKER_TIMEOUT)
            });
            voices.iter().map(|(id, j)| (*id, j.clone())).collect()
        };

        // The microphone test, played back from the middle.
        if self.test && self.capture.is_some() {
            let loopback = self
                .loopback
                .get_or_insert_with(|| Arc::new(Mutex::new(jitter::Jitter::new().expect("Opus"))))
                .clone();
            self.outlets
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .loopback = Some(loopback.clone());
            heard.insert(LOOPBACK, loopback);
        } else if self.loopback.take().is_some() {
            self.outlets
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .loopback = None;
        }

        self.talking.clear();
        for (&id, jitter) in &heard {
            let speaker = speakers.get(&id);
            let position = speaker.and_then(|speaker| speaker.position);
            if !effects.voice_playing(id) {
                effects.voice_play(
                    id,
                    playback::VoiceSource::new(jitter.clone()),
                    position,
                    world.listener,
                );
            }
            let (own, distance) = if id == LOOPBACK {
                (1., 1.)
            } else {
                let player = speaker
                    .map(|speaker| settings.voice_player(&speaker.name))
                    .unwrap_or_default();
                let distance = speaker.map_or(1., |speaker| speaker.distance);
                (
                    if player.muted {
                        0.
                    } else {
                        f32::from(player.volume) / 100.
                    },
                    distance,
                )
            };
            effects.voice_set(id, position, volume * own * distance);
            if id != LOOPBACK
                && jitter
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .speaking(now)
            {
                let name = speaker.map_or_else(String::new, |speaker| speaker.name.clone());
                let entity = speaker.and_then(|speaker| speaker.entity);
                self.talking.push((entity.unwrap_or(id), name));
            }
        }
        effects.voice_retain(|id| heard.contains_key(&id));
    }
}

#[cfg(test)]
mod tests;
