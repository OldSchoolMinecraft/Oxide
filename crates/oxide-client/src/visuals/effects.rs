//! Bounded interaction feedback: atlas debris, selection edges, cracks, and local sound assets.
use crate::{
    geometry::BoundingBox,
    mesh::{self, Mesh, Vertex},
    sound_rules::Category,
    targeting::BlockHit,
    terrain::Terrain,
};
use glam::{DVec3, Vec3};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use std::{
    collections::BTreeMap,
    io::Cursor,
    path::{Path, PathBuf},
};
/// How loud each category of sounds is, from 0 to 1 (`Settings::volumes`).
#[derive(Clone, Copy)]
struct Volumes([f32; Category::ALL.len()]);
impl Volumes {
    /// What a category's slider and the master volume make of it together.
    fn of(&self, category: Category) -> f32 {
        let master = self.0[Category::Master as usize];
        match category {
            Category::Master => master,
            _ => master * self.0[category as usize],
        }
    }
}
struct ActiveSound {
    sink: Sink,
    category: Category,
    volume: f32,
    spatial: Option<(DVec3, f32, crate::spatial_audio::Gains)>,
    /// Raytraced audio's hold on the sound, where that is on.
    traced: Option<Traced>,
}
/// A sound that is heard as the blocks around leave it (`acoustics`).
struct Traced {
    id: u64,
    controls: crate::acoustic_filter::Shared,
    /// How it is thrown back (`hall`).
    echoes: std::sync::Arc<crate::hall::Echoes>,
    /// It is rain, which is not traced by itself but heard as all the rain around is.
    rain: bool,
    /// It is a splash, which is heard from the water's surface.
    splash: bool,
    /// It has been asked after, and has not been moved since.
    asked: bool,
    /// Where `from` is on its way to: a sound must not jump from one side to the other.
    toward: DVec3,
    /// Where it seems to come from; `None` until it is first traced, and silent until then.
    from: Option<DVec3>,
    /// Where it was itself when it was last traced.
    source: DVec3,
    /// Where the listener was, and which frame it was, when it was last traced.
    listener: DVec3,
    frame: u32,
    /// The same of its echoes, which change less with a step.
    echoed: (DVec3, u32),
}
impl Traced {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            echoes: crate::hall::Echoes::new(),
            rain: false,
            splash: false,
            asked: false,
            toward: DVec3::ZERO,
            controls: crate::acoustic_filter::controls(),
            from: None,
            source: DVec3::ZERO,
            listener: DVec3::ZERO,
            frame: 0,
            echoed: (DVec3::INFINITY, 0),
        }
    }
    /// Whether to trace it again: it never was, the listener has moved a quarter of a block, or a
    /// second has gone by, in which a door may have opened.
    fn stale(&self, listener: DVec3, frame: u32) -> bool {
        !self.asked
            || listener.distance_squared(self.listener) > 0.0625
            || frame.wrapping_sub(self.frame) > 60
    }
    /// What to ask of it, now that the listener is here.
    fn ask(&mut self, position: DVec3, listener: DVec3, frame: u32) -> crate::surveyor::Ask {
        let (from, then) = self.echoed;
        let echo =
            !self.asked || listener.distance_squared(from) > 0.5 || frame.wrapping_sub(then) > 60;
        if echo {
            self.echoed = (listener, frame);
        }
        self.asked = true;
        self.source = position;
        (self.listener, self.frame) = (listener, frame);
        crate::surveyor::Ask {
            id: self.id,
            position,
            controls: self.controls.clone(),
            echoes: self.echoes.clone(),
            echo,
        }
    }
    /// Takes in where it was found to come from.
    fn answer(&mut self, heard: &[(u64, DVec3)]) {
        if let Some((_, from)) = heard.iter().find(|(id, _)| *id == self.id) {
            self.toward = *from;
            self.from.get_or_insert(*from);
        }
    }
    /// Leaves the sound as it is, until it is asked after again.
    fn forget(&mut self) {
        self.controls.clear();
        self.echoes.set(&Default::default());
        self.from = None;
        self.asked = false;
    }
    /// Comes a share of the way nearer to where it was found to come from.
    fn turn(&mut self, share: f64) {
        if let Some(from) = &mut self.from {
            *from += (self.toward - *from) * share;
        }
    }
    /// Is heard as the rain around is.
    fn pour(&mut self, rain: crate::echoes::Rain, position: DVec3, submerged: bool) {
        pour(&self.controls, rain, submerged);
        self.from = Some(position);
        self.toward = position;
    }
}
/// The low-pass corner, in Hz, of rain to one under water: a low patter and no hiss.
const RAIN_UNDER_WATER: f32 = 450.;
/// Sets a sound's controls to how rain is heard, by one whose head is under water or not.
fn pour(controls: &crate::acoustic_filter::Controls, rain: crate::echoes::Rain, submerged: bool) {
    let gain = rain[1];
    controls.set_tone(rain.map(|band| band / gain.max(1e-4)));
    let cutoff = if submerged {
        RAIN_UNDER_WATER
    } else {
        crate::acoustics::OPEN
    };
    controls.set(gain, cutoff, 0., 0.1);
}
/// How the rain in sight is heard through what is around the listener.
fn raining(
    rain: crate::echoes::Rain,
    about: Option<&crate::far_rain::FarRain>,
) -> crate::echoes::Rain {
    let heard = about.map_or([1.; 3], |about| about.heard());
    std::array::from_fn(|band| rain[band] * heard[band])
}
/// Beta's sound of rain.
const RAIN: &str = "ambient.weather.rain";
const SPLASH: &str = "random.splash";
/// A mod's sound that plays over and over.
struct ModLoop {
    sink: Sink,
    /// How loud the mod has it beside its category's volume, and how fast.
    volume: f32,
    pitch: f32,
    /// How loud the mod has had it at most: with rain all around.
    full: f32,
    /// It is rain, and this is what raytraced audio makes of it.
    rain: Option<crate::acoustic_filter::Shared>,
}
impl ModLoop {
    /// `about` is the rain in sight, where a mod's weather says where it falls.
    fn apply(&self, volumes: Volumes, raytraced: bool, about: Option<&crate::far_rain::FarRain>) {
        // A mod can only slow rain down and quiet it for being under a roof. Where the roof
        // itself is heard, it plays as it is, and as loud as there is rain about.
        let traced = raytraced && self.rain.is_some();
        let volume = match about {
            Some(about) if traced => {
                if about.heard()[0] > 0. {
                    self.full
                } else {
                    0.
                }
            }
            _ => self.volume,
        };
        let category = if self.rain.is_some() {
            Category::Weather
        } else {
            Category::Ambient
        };
        self.sink.set_volume(volume * volumes.of(category));
        self.sink.set_speed(if traced { 1. } else { self.pitch });
        if volume > 0. {
            self.sink.play();
        } else {
            self.sink.pause();
        }
    }
}
/// A sound of a mod's own, on its way to being played (`oxide.audio.play_file`).
#[cfg(not(target_arch = "wasm32"))]
struct ModClip {
    key: String,
    ready: std::sync::mpsc::Receiver<LoopClip>,
    /// How loud, how fast, where, and from where it is heard.
    plays: Vec<(f32, f32, DVec3, DVec3)>,
}
/// Decoded sounds of mods kept at a time, and how long one may last.
#[cfg(not(target_arch = "wasm32"))]
const MOD_CLIPS: usize = 64;
#[cfg(not(target_arch = "wasm32"))]
const MOD_CLIP_LENGTH: std::time::Duration = std::time::Duration::from_secs(30);
/// What the names of mods' own sounds begin with; no sound of the game's has a colon.
#[cfg(not(target_arch = "wasm32"))]
const MOD_CLIP_PREFIX: &str = "mod:";
/// A record playing in a jukebox.
struct Record {
    sink: Sink,
    position: DVec3,
    gains: crate::spatial_audio::Gains,
    traced: Option<Traced>,
}
/// Another player's voice (`voice`), playing for as long as they are heard.
struct VoiceSound {
    sink: Sink,
    gains: crate::spatial_audio::Gains,
    /// Where the speaker is; `None` heard as if beside the listener (the microphone test, a
    /// speaker not in view).
    position: Option<DVec3>,
    /// Every voice can be traced from its start: it goes on for as long as its speaker talks,
    /// and meanwhile they may come into view and raytraced audio be turned on.
    traced: Traced,
}
/// Sounds traced again at a time at most, in turn, beside every new one.
const TRACED_AT_ONCE: usize = 8;
pub struct Effects {
    listener_yaw: f32,
    item_random: crate::biome::JavaRandom,
    world_audio: crate::world_audio::WorldAudio,
    last_world_audio: web_time::Instant,
    random: u32,
    sound_random: crate::biome::JavaRandom,
    audio: Option<OutputStream>,
    roots: Vec<PathBuf>,
    /// Signals each time a running sound download has more files ready.
    download: Option<std::sync::mpsc::Receiver<()>>,
    sounds: BTreeMap<String, Vec<rodio::buffer::SamplesBuffer>>,
    /// `pet::sounds::generation` when the pets' own sounds were last read.
    pet_sounds: u64,
    sinks: Vec<ActiveSound>,
    /// The mods' sounds that play over and over, by the host's name for each.
    loops: BTreeMap<u32, ModLoop>,
    /// Those still being decoded, and what was asked of them meanwhile.
    loading: Vec<(u32, std::sync::mpsc::Receiver<LoopClip>, f32, f32)>,
    /// Those of them that are rain.
    rain_loops: std::collections::BTreeSet<u32>,
    /// The mods' own sounds still being decoded, each with the plays that wait for it.
    #[cfg(not(target_arch = "wasm32"))]
    mod_clips: Vec<ModClip>,
    volumes: Volumes,
    music: Vec<PathBuf>,
    music_sink: Option<Sink>,
    /// How the place the listener is in has the music sound, with raytraced audio.
    music_controls: crate::acoustic_filter::Shared,
    music_echoes: std::sync::Arc<crate::hall::Echoes>,
    record_sink: Option<Record>,
    next_music: web_time::Instant,
    /// Raytraced audio (Oxide Settings): positioned sounds are muffled by the blocks in the
    /// way and ring in the space around the listener.
    raytraced: bool,
    /// How hard it rains, from 0 to 1.
    raining: f32,
    surveyor: crate::surveyor::Surveyor,
    /// How strongly the player has each part of it play.
    tuning: crate::acoustics::Tuning,
    /// What all sounds on the game's device ring in, once there is one that does.
    hall: Option<std::sync::Arc<crate::hall::Hall>>,
    /// The listener's space and the rain around, as last found.
    room: crate::acoustics::Room,
    rain: Option<crate::echoes::Rain>,
    /// The rain in sight, where a mod's weather says where it falls.
    rain_about: Option<crate::far_rain::FarRain>,
    /// Where and how long ago, in seconds, the surroundings were last looked at; `None`
    /// once they are forgotten.
    surveyed: Option<(DVec3, f32)>,
    /// The listener's head is under water or lava.
    submerged: bool,
    /// The sound to trace again next, and how many times the sounds have been traced.
    trace_turn: usize,
    trace_frame: u32,
    /// The voices of voice chat, by the speaker's entity id.
    voices: BTreeMap<i32, VoiceSound>,
    /// The device voices play on, where one other than the game's is chosen, and its name.
    voice_output: Option<OutputStream>,
    voice_output_name: String,
}
/// The download cache as the only root, and the download filling it if it is incomplete.
#[cfg(not(target_arch = "wasm32"))]
fn downloaded_roots() -> (Vec<PathBuf>, Option<std::sync::mpsc::Receiver<()>>) {
    let cache = crate::sound_download::cache_root();
    let download = if crate::settings::offline() {
        None
    } else {
        crate::sound_download::start(cache.clone())
    };
    (vec![cache], download)
}
/// The browser build has no sound download.
#[cfg(target_arch = "wasm32")]
fn downloaded_roots() -> (Vec<PathBuf>, Option<std::sync::mpsc::Receiver<()>>) {
    (Vec::new(), None)
}
fn find_music(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .map(|root| crate::audio_assets::music(root))
        .find(|music| !music.is_empty())
        .unwrap_or_default()
}
impl Effects {
    pub fn new(root: Option<&Path>, installation: Option<&Path>, enabled: bool) -> Self {
        let roots = crate::audio_assets::discover(root, installation);
        // With nothing installed locally, play from the download cache as it fills.
        let (roots, download) = if enabled && root.is_none() && roots.is_empty() {
            downloaded_roots()
        } else {
            (roots, None)
        };
        if enabled {
            if roots.is_empty() {
                eprintln!(
                    "No local audio resources found. Use --sounds <resources-directory> to enable sounds and music."
                );
            } else {
                for root in &roots {
                    println!("Audio resources: {}", root.display());
                }
            }
        }
        let audio = if enabled {
            match OutputStreamBuilder::open_default_stream() {
                Ok(mut a) => {
                    a.log_on_drop(false);
                    Some(a)
                }
                Err(e) => {
                    eprintln!("Audio unavailable: {e}");
                    None
                }
            }
        } else {
            None
        };
        let surveyor = crate::surveyor::Surveyor::new(audio.is_some());
        let music = find_music(&roots);
        let seed = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as i64;
        let mut random = crate::biome::JavaRandom::new(seed);
        let music_delay = random.int(12000) as f32 / 20.;
        Self {
            listener_yaw: 0.,
            item_random: crate::biome::JavaRandom::new(173),
            world_audio: Default::default(),
            last_world_audio: web_time::Instant::now(),
            sinks: Vec::new(),
            loops: BTreeMap::new(),
            loading: Vec::new(),
            rain_loops: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            mod_clips: Vec::new(),
            volumes: Volumes([1.; Category::ALL.len()]),
            music,
            music_sink: None,
            music_controls: {
                let controls = crate::acoustic_filter::controls();
                controls.clear();
                controls
            },
            music_echoes: crate::hall::Echoes::new(),
            record_sink: None,
            next_music: web_time::Instant::now() + std::time::Duration::from_secs_f32(music_delay),
            random: 173,
            sound_random: crate::biome::JavaRandom::new(seed),
            audio,
            roots,
            download,
            sounds: BTreeMap::new(),
            pet_sounds: 0,
            raytraced: false,
            raining: 0.,
            surveyor,
            tuning: Default::default(),
            hall: None,
            room: crate::acoustics::Room::NONE,
            rain: None,
            rain_about: None,
            surveyed: None,
            submerged: false,
            trace_turn: 0,
            trace_frame: 0,
            voices: BTreeMap::new(),
            voice_output: None,
            voice_output_name: String::new(),
        }
    }
    /// Turns raytraced audio on or off. It is the sounds started while it is on that are
    /// traced: turned off, those play on untouched; turned on, the ones already playing
    /// stay as Beta has them, but for voices, which are traced from then on.
    pub fn set_raytraced(&mut self, on: bool) {
        if self.raytraced == on {
            return;
        }
        self.raytraced = on;
        self.untrace();
        for held in self.loops.values() {
            held.apply(self.volumes, on, self.rain_about.as_ref());
        }
    }
    /// Sets how strongly each part of raytraced audio plays, for the sounds playing too.
    pub fn set_tuning(&mut self, tuning: crate::acoustics::Tuning) {
        if self.tuning == tuning {
            return;
        }
        self.tuning = tuning;
        if let Some(hall) = &self.hall {
            hall.tune(&tuning);
        }
        self.ask_again();
    }
    /// Has every sound that is traced be traced anew, the next time there is a chance to.
    fn ask_again(&mut self) {
        let record = (self.record_sink.as_mut()).and_then(|record| record.traced.as_mut());
        let voices = self.voices.values_mut().map(|voice| &mut voice.traced);
        let sounds = (self.sinks.iter_mut()).filter_map(|active| active.traced.as_mut());
        for traced in sounds.chain(record).chain(voices) {
            traced.asked = false;
        }
    }
    /// Leaves every playing sound as it is and forgets the listener's surroundings.
    fn untrace(&mut self) {
        let record = self.record_sink.as_mut().map(|record| &mut record.traced);
        let sounds = self.sinks.iter_mut().map(|active| &mut active.traced);
        let voices = self.voices.values_mut().map(|voice| &mut voice.traced);
        let loops = self.loops.values().filter_map(|held| held.rain.as_ref());
        self.surveyor.leave(|| {
            for traced in sounds.chain(record).flatten().chain(voices) {
                traced.forget();
            }
            for rain in loops {
                rain.clear();
            }
            self.music_controls.clear();
            self.music_echoes.set(&Default::default());
        });
        self.surveyed = None;
        self.rain = None;
    }
    /// Asks for the listener's surroundings to be looked at and the sounds to be traced
    /// (`surveyor`): every one that is new, and a few of the others in turn where the
    /// listener has moved since, for no answer lasts. While nothing plays nothing is asked.
    fn trace(&mut self, terrain: &Terrain, listener: DVec3, seconds: f32) {
        self.take_in(seconds);
        self.trace_frame = self.trace_frame.wrapping_add(1);
        let frame = self.trace_frame;
        if let Some((_, since)) = &mut self.surveyed {
            *since += seconds;
        }
        // Going under, and coming up, changes everything at once.
        let submerged =
            crate::acoustics::under(terrain.block_state(listener.floor().as_ivec3()), listener);
        if submerged != self.submerged {
            self.submerged = submerged;
            self.surveyed = None;
            self.ask_again();
        }
        let busy = self.surveyor.busy();
        let mut asks = Vec::new();
        let mut again = if busy { 0 } else { TRACED_AT_ONCE };
        let mut playing = 0;
        if let Some(record) = &mut self.record_sink
            && let Some(traced) = &mut record.traced
        {
            playing += 1;
            if traced.stale(listener, frame) && (again > 0 || !traced.asked) {
                asks.push(traced.ask(record.position, listener, frame));
            }
        }
        let count = self.sinks.len();
        let mut next = self.trace_turn;
        for step in 0..count {
            let index = (self.trace_turn + step) % count;
            let active = &mut self.sinks[index];
            let (Some((source, ..)), Some(traced)) = (&active.spatial, &mut active.traced) else {
                continue;
            };
            let over = active.sink.empty();
            playing += usize::from(!over);
            if traced.rain || !traced.stale(listener, frame) {
                continue;
            }
            if traced.asked {
                // What has been played out is not worth the trouble.
                if again == 0 || (over && self.audio.is_some()) {
                    continue;
                }
                again -= 1;
                next = index + 1;
            }
            let source = if traced.splash && !submerged {
                crate::acoustics::surface(terrain, *source)
            } else {
                *source
            };
            asks.push(traced.ask(source, listener, frame));
        }
        self.trace_turn = next;
        for voice in self.voices.values_mut() {
            let traced = &mut voice.traced;
            let Some(source) = voice.position else {
                // Its speaker went out of view: what was found for it, also what was still
                // being looked for when they did, no longer holds.
                if traced.from.is_some() {
                    traced.forget();
                }
                continue;
            };
            playing += 1;
            // A speaker walks about while they talk, where other sounds stay put.
            let moved = source.distance_squared(traced.source) > 0.0625;
            if (moved || traced.stale(listener, frame)) && (again > 0 || !traced.asked) {
                asks.push(traced.ask(source, listener, frame));
            }
        }
        let raining = self.raining > 0.
            || (self.rain_about.as_ref()).is_some_and(|about| about.heard()[0] > 0.)
            || (self.loops.values()).any(|held| held.rain.is_some() && held.volume > 0.);
        let music = self.music_volume() > 0.
            && (self.music_sink.as_ref()).is_some_and(|sink| !sink.empty() && !sink.is_paused());
        playing += usize::from(music);
        let survey = !busy
            && (playing > 0 || raining)
            && self.surveyed.is_none_or(|(from, since)| {
                let moved = from.distance_squared(listener);
                moved > 36.
                    || since > crate::acoustics::SURVEY_LATEST
                    || (moved > 0.25 && since > crate::acoustics::SURVEY_SOONEST)
            });
        let survey = survey.then(|| {
            let steady =
                (self.surveyed).is_some_and(|(from, _)| from.distance_squared(listener) < 0.25);
            let sounds = if raining { playing.max(4) } else { playing };
            crate::echoes::Detail::for_sounds(sounds, steady)
        });
        if survey.is_some() {
            self.surveyed = Some((listener, 0.));
        } else if asks.is_empty() {
            return;
        }
        self.surveyor.ask(crate::surveyor::Job {
            view: crate::echoes::View::new(terrain, listener),
            listener,
            survey,
            raining,
            tuning: self.tuning,
            asks,
            music: music.then(|| (self.music_controls.clone(), self.music_echoes.clone())),
            hall: self.hall.clone(),
        });
        // Where it is done here it is done by now.
        if !self.surveyor.busy() {
            self.take_in(0.);
        }
    }
    /// Takes in what was found of what was asked, and brings the sounds nearer to it.
    fn take_in(&mut self, seconds: f32) {
        let found = self.surveyor.found();
        let share = 1. - (-f64::from(seconds) / 0.12).exp();
        let rain = found.as_ref().and_then(|found| found.rain).map(|rain| {
            // A drizzle is thin and bright, a downpour full. A mod's rain is at its hardest
            // at half the volume.
            let hard = match &self.rain_about {
                Some(about) => about.near(),
                None => (self.loops.values())
                    .filter(|held| held.rain.is_some())
                    .fold(self.raining, |hard, held| hard.max(held.volume * 2.)),
            }
            .clamp(0., 1.);
            [
                rain[0] * (0.6 + 0.4 * hard),
                rain[1],
                rain[2] * (1.15 - 0.15 * hard),
            ]
        });
        let record = (self.record_sink.as_mut()).and_then(|record| record.traced.as_mut());
        let voices = self.voices.values_mut().map(|voice| &mut voice.traced);
        let sounds = (self.sinks.iter_mut()).filter_map(|active| active.traced.as_mut());
        for traced in sounds.chain(record).chain(voices) {
            if let Some(found) = &found {
                traced.answer(&found.heard);
            }
            traced.turn(share);
            if let (true, Some(rain)) = (traced.rain, rain) {
                pour(&traced.controls, rain, self.submerged);
            }
        }
        if let Some(rain) = rain {
            let heard = raining(rain, self.rain_about.as_ref());
            for controls in self.loops.values().filter_map(|held| held.rain.as_ref()) {
                pour(controls, heard, self.submerged);
            }
            self.rain = Some(rain);
        }
        if let Some(found) = found {
            self.room = found.room;
        }
    }
    /// Pick up files a running download has finished since the last frame.
    fn poll_download(&mut self) {
        let Some(download) = &self.download else {
            return;
        };
        let mut arrived = false;
        loop {
            match download.try_recv() {
                Ok(()) => arrived = true,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    arrived = true;
                    self.download = None;
                    break;
                }
            }
        }
        if arrived {
            // Sounds asked for too early were cached as missing; look again.
            self.sounds.clear();
            self.music = find_music(&self.roots);
        }
    }
    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as f32 / u32::MAX as f32
    }
    /// Sets how loud each category is, in percent.
    pub fn set_volumes(&mut self, volumes: [u8; Category::ALL.len()]) {
        self.volumes = Volumes(volumes.map(|volume| f32::from(volume) / 100.));
        for active in &self.sinks {
            (active.sink).set_volume(active.volume * self.volumes.of(active.category));
        }
        for held in self.loops.values() {
            held.apply(self.volumes, self.raytraced, self.rain_about.as_ref());
        }
        if let Some(sink) = &self.music_sink {
            sink.set_volume(self.music_volume());
        }
    }
    fn music_volume(&self) -> f32 {
        self.volumes.of(Category::Music)
    }
    pub fn music_deadline(
        &self,
        now: web_time::Instant,
        paused: bool,
    ) -> Option<web_time::Instant> {
        if paused || self.music_volume() == 0. || self.audio.is_none() || self.music.is_empty() {
            return None;
        }
        if self.music_sink.is_some() || self.record_sink.is_some() {
            Some(now + std::time::Duration::from_secs(1))
        } else {
            Some(self.next_music)
        }
    }
    /// Whether there is music to hear at `listener`: a record playing in a jukebox within
    /// earshot, or the game's own music at a volume above nothing. A pet parrot dances to it.
    pub fn music_audible(&self, listener: DVec3) -> bool {
        // A record fades to nothing over 64 blocks; at half of that it is plainly music.
        const EARSHOT: f64 = 32.;
        let playing = |sink: &Sink| !sink.empty() && !sink.is_paused();
        self.record_sink.as_ref().is_some_and(|record| {
            playing(&record.sink) && record.position.distance(listener) <= EARSHOT
        }) || (self.music_volume() > 0. && self.music_sink.as_ref().is_some_and(playing))
    }

    pub fn update_music(&mut self, paused: bool) {
        if let Some(sink) = &self.music_sink {
            if paused {
                sink.pause();
            } else {
                sink.play();
            }
        }
        if let Some(record) = &self.record_sink {
            if paused {
                record.sink.pause();
            } else {
                record.sink.play();
            }
        }
        if self
            .record_sink
            .as_ref()
            .is_some_and(|record| record.sink.empty())
        {
            self.record_sink = None;
        }
        if paused
            || self.music_volume() == 0.
            || self.audio.is_none()
            || self.music.is_empty()
            || self.record_sink.is_some()
        {
            return;
        }
        if self.music_sink.as_ref().is_some_and(Sink::empty) {
            self.music_sink = None;
            let delay = 600. + self.random() * 600.;
            self.next_music = web_time::Instant::now() + std::time::Duration::from_secs_f32(delay);
        }
        if self.music_sink.is_none() && web_time::Instant::now() >= self.next_music {
            let index = (self.random() * self.music.len() as f32) as usize % self.music.len();
            if let Ok(file) = std::fs::File::open(&self.music[index])
                && let Ok(source) = crate::legacy_vorbis::Vorbis::new(file)
            {
                let volume = self.music_volume();
                let audio = self.audio.as_ref().unwrap();
                let (mixer, rate) = (audio.mixer(), audio.config().sample_rate());
                let hall = hall(&mut self.hall, mixer, rate, &self.tuning);
                let room = (&self.music_controls, &self.music_echoes);
                self.music_sink = Some(start_music(mixer, source, volume, rate, room, hall));
            } else {
                self.next_music = web_time::Instant::now() + std::time::Duration::from_secs(30);
            }
        }
    }
    /// A mod's sound that is to play over and over: decoded on a thread of its own, and
    /// silent until its volume is set.
    pub fn loop_start(&mut self, id: u32, clip: std::sync::Arc<Vec<u8>>) {
        if self.audio.is_none() {
            return;
        }
        let (send, ready) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("mod-sound".into())
            .spawn(move || {
                if let Some(source) = decode_clip(clip.to_vec()) {
                    let _ = send.send(rodio::buffer::SamplesBuffer::new(
                        source.channels(),
                        source.sample_rate(),
                        source.collect::<Vec<_>>(),
                    ));
                }
            });
        if spawned.is_ok() {
            self.loading.push((id, ready, 0., 1.));
        }
    }

    /// Plays a sound of a mod's own once, among the ambient sounds. `name` is the host's for
    /// the clip. The first time, it is decoded on a thread and heard when that is done.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn play_clip(
        &mut self,
        name: &str,
        clip: &std::sync::Arc<Vec<u8>>,
        (volume, pitch): (f32, f32),
        position: DVec3,
        listener: DVec3,
    ) {
        if self.audio.is_none() {
            return;
        }
        let key = format!("{MOD_CLIP_PREFIX}{name}");
        if self.sounds.contains_key(&key) {
            self.sound_of(Category::Ambient, &key, volume, pitch, position, listener);
            return;
        }
        if let Some(waiting) = self.mod_clips.iter_mut().find(|clip| clip.key == key) {
            if waiting.plays.len() < 8 {
                waiting.plays.push((volume, pitch, position, listener));
            }
            return;
        }
        let (send, ready) = std::sync::mpsc::channel();
        let bytes = clip.clone();
        let spawned = std::thread::Builder::new()
            .name("mod-sound".into())
            .spawn(move || {
                if let Some(source) = decode_clip(bytes.to_vec()) {
                    let (channels, rate) = (source.channels(), source.sample_rate());
                    let _ = send.send(rodio::buffer::SamplesBuffer::new(
                        channels,
                        rate,
                        source.take_duration(MOD_CLIP_LENGTH).collect::<Vec<_>>(),
                    ));
                }
            });
        if spawned.is_ok() {
            self.mod_clips.push(ModClip {
                key,
                ready,
                plays: vec![(volume, pitch, position, listener)],
            });
        }
    }

    /// Plays the mods' sounds that have finished decoding.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_clips(&mut self) {
        for mut waiting in std::mem::take(&mut self.mod_clips) {
            match waiting.ready.try_recv() {
                Ok(clip) => {
                    let held = |name: &String| name.starts_with(MOD_CLIP_PREFIX);
                    if self.sounds.keys().filter(|name| held(name)).count() >= MOD_CLIPS {
                        self.sounds.retain(|name, _| !held(name));
                    }
                    self.sounds.insert(waiting.key.clone(), vec![clip]);
                    for (volume, pitch, position, listener) in std::mem::take(&mut waiting.plays) {
                        self.sound_of(
                            Category::Ambient,
                            &waiting.key,
                            volume,
                            pitch,
                            position,
                            listener,
                        );
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.mod_clips.push(waiting),
                // It could not be decoded.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
    }

    /// How loud a mod's looping sound is beside the volume of its category (the weather for
    /// rain, the ambient sounds for any other), and how fast it plays.
    /// At no volume it is paused.
    pub fn loop_set(&mut self, id: u32, volume: f32, pitch: f32) {
        if let Some(held) = self.loops.get_mut(&id) {
            (held.volume, held.pitch) = (volume, pitch);
            held.full = held.full.max(volume);
            held.apply(self.volumes, self.raytraced, self.rain_about.as_ref());
        } else if let Some(loading) = self.loading.iter_mut().find(|loading| loading.0 == id) {
            (loading.2, loading.3) = (volume, pitch);
        }
    }

    /// Looks for the rain in sight, for raytraced audio: `wet` says whether a mod's weather
    /// has it fall on a column, and is none where no mod's weather is set.
    pub fn look_for_rain(
        &mut self,
        listener: DVec3,
        sight: f64,
        wet: Option<impl Fn(i32, i32) -> bool>,
    ) {
        let seconds = self.last_world_audio.elapsed().as_secs_f32();
        match wet {
            Some(wet) if self.raytraced && self.loops.values().any(|held| held.rain.is_some()) => {
                self.rain_about
                    .get_or_insert_default()
                    .advance(listener, sight, seconds, wet);
            }
            _ if self.rain_about.is_none() => return,
            _ => self.rain_about = None,
        }
        let about = self.rain_about.as_ref();
        for held in self.loops.values() {
            held.apply(self.volumes, self.raytraced, about);
            if let (Some(controls), Some(rain), true) = (&held.rain, self.rain, self.raytraced) {
                pour(controls, raining(rain, about), self.submerged);
            }
        }
    }

    /// A mod's looping sound, yet to be started, is rain: with raytraced audio it is heard as
    /// the rain around the listener is, through roofs and walls and the openings in them.
    pub fn loop_rains(&mut self, id: u32) {
        self.rain_loops.insert(id);
    }

    pub fn loop_stop(&mut self, id: u32) {
        self.loops.remove(&id);
        self.rain_loops.remove(&id);
        self.loading.retain(|loading| loading.0 != id);
    }

    /// Starts the mods' looping sounds that have finished decoding.
    fn poll_loops(&mut self) {
        let mut started = Vec::new();
        self.loading.retain(|(id, ready, volume, pitch)| {
            match ready.try_recv() {
                Ok(clip) => {
                    started.push((*id, clip, *volume, *pitch));
                    false
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => true,
                // It could not be decoded.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
            }
        });
        for (id, clip, volume, pitch) in started {
            let Some(audio) = &self.audio else {
                continue;
            };
            let sink = Sink::connect_new(audio.mixer());
            sink.pause();
            let rain = self.rain_loops.contains(&id).then(|| {
                let controls = crate::acoustic_filter::controls();
                match self.rain {
                    Some(rain) if self.raytraced => {
                        pour(
                            &controls,
                            raining(rain, self.rain_about.as_ref()),
                            self.submerged,
                        );
                    }
                    _ => controls.clear(),
                }
                controls
            });
            match &rain {
                Some(controls) => {
                    let rate = clip.sample_rate();
                    let source = clip.repeat_infinite();
                    let source = rodio::source::UniformSourceIterator::new(source, 2, rate);
                    sink.append(crate::acoustic_filter::Filtered::dry(
                        source,
                        controls.clone(),
                    ));
                }
                None => sink.append(clip.repeat_infinite()),
            }
            self.loops.insert(
                id,
                ModLoop {
                    sink,
                    volume: 0.,
                    pitch: 1.,
                    full: 0.5,
                    rain,
                },
            );
            self.loop_set(id, volume, pitch);
        }
    }

    pub fn advance(&mut self, _dt: f32) {
        self.poll_download();
        self.poll_loops();
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_clips();
        self.sinks.retain(|active| !active.sink.empty());
    }
    pub fn world(
        &mut self,
        world: Option<(&crate::terrain::Terrain, &crate::entities::Entities)>,
        listener: DVec3,
        paused: bool,
        weather: (f32, bool),
    ) {
        let now = web_time::Instant::now();
        let dt = now.duration_since(self.last_world_audio).as_secs_f64();
        self.last_world_audio = now;
        let Some((terrain, entities)) = world else {
            self.world_audio = Default::default();
            self.record_sink = None;
            // No blocks to trace through: what waits to be traced plays as it is.
            self.untrace();
            return;
        };
        if let Some(record) = &self.record_sink {
            crate::spatial_audio::update(
                &record.gains,
                record.position,
                listener,
                self.listener_yaw,
            );
            let gain = 0.5 * (1. - record.position.distance(listener) as f32 / 64.).clamp(0., 1.);
            let volume = self.volumes.of(Category::Records);
            record.sink.set_volume(gain * volume);
        }
        if self.raytraced {
            self.raining = weather.0;
            self.trace(terrain, listener, dt as f32);
        }
        if !paused {
            for sound in self
                .world_audio
                .advance(dt, terrain, Some(entities), listener, weather)
            {
                let mut sound = sound;
                // Beta has rain on a roof overhead half as loud and half as fast, from one
                // step to the next. Traced, the roof itself does what a roof does.
                if self.raytraced && sound.name == RAIN {
                    (sound.volume, sound.pitch) = (0.2, 1.);
                }
                self.event(sound, listener);
            }
        }
    }
    pub fn record(&mut self, item: i32, position: DVec3, listener: DVec3) {
        self.record_sink = None;
        let Some(name) = crate::audio_assets::record_name(item) else {
            return;
        };
        let Some(audio) = &self.audio else {
            return;
        };
        let Some(path) = crate::audio_assets::record(&self.roots, name) else {
            eprintln!("Missing local record: {name}");
            return;
        };
        if let Ok(file) = std::fs::File::open(path)
            && let Ok(source) = crate::legacy_vorbis::Vorbis::new(file)
        {
            let gains = crate::spatial_audio::gains();
            crate::spatial_audio::update(&gains, position, listener, self.listener_yaw);
            let source = crate::spatial_audio::Stereo::new(source, gains.clone());
            let volume = 0.5
                * (1. - position.distance(listener) as f32 / 64.).clamp(0., 1.)
                * self.volumes.of(Category::Records);
            let format = (audio.config().channel_count(), audio.config().sample_rate());
            let traced = self.raytraced.then(Traced::new);
            let sink = match &traced {
                Some(traced) => {
                    let hall = hall(&mut self.hall, audio.mixer(), format.1, &self.tuning);
                    start_traced(audio.mixer(), source, volume, format, traced, hall)
                }
                None => start_sound(audio.mixer(), source, volume, format),
            };
            self.record_sink = Some(Record {
                sink,
                position,
                gains,
                traced,
            });
            self.music_sink = None;
        }
    }
    pub fn block_sound(
        &mut self,
        id: u8,
        hit: bool,
        placed: bool,
        position: DVec3,
        listener: DVec3,
    ) {
        use crate::sound_rules::BlockEvent;
        let event = if hit {
            BlockEvent::Hit
        } else if placed {
            BlockEvent::Place
        } else {
            BlockEvent::Break
        };
        if let Some(sound) = crate::sound_rules::block(id, event, position + DVec3::splat(0.5)) {
            self.event(sound, listener);
        }
    }
    pub fn event(&mut self, sound: crate::sound_rules::Sound, listener: DVec3) {
        // EntityPlayerSP.onLivingUpdate: SoundManager.playSoundFX, unplaced at a quarter gain,
        // so the jump to the other dimension doesn't leave the sound behind.
        if matches!(sound.name.as_str(), "portal.trigger" | "portal.travel") {
            let volume = sound.volume.min(1.) * 0.25;
            self.play_at(sound.category, &sound.name, volume, sound.pitch, None);
            return;
        }
        self.sound_of(
            sound.category,
            &sound.name,
            sound.volume,
            sound.pitch,
            sound.position,
            listener,
        );
    }
    pub fn water_entry(&mut self, entry: crate::visual_effects::WaterEntry, listener: DVec3) {
        let sound = crate::sound_rules::water_entry(entry, &mut self.sound_random);
        self.event(sound, listener);
    }
    pub fn ui_click(&mut self) {
        // GuiScreen.mouseClicked -> SoundManager.playSoundFX: no attenuation, quarter gain.
        self.play("random.click", 0.25, 1.);
    }
    /// A volume slider let go of, as release 1.8.9's GuiScreenOptionsSounds.Button has it:
    /// the click's pitch is the category's volume, and the master volume's click is plain.
    pub fn volume_click(&mut self, category: Category) {
        let pitch = match category {
            Category::Master => 1.,
            _ => self.volumes.0[category as usize],
        };
        self.play("random.click", 0.25, pitch);
    }
    /// HowManyItems' trash taking one item: random.click at full gain.
    pub fn trash_click(&mut self) {
        self.play("random.click", 1., 1.);
    }
    pub fn projectile(&mut self, item: u16, has_arrow: bool, position: DVec3, listener: DVec3) {
        if let Some(sound) =
            crate::sound_rules::projectile(item, has_arrow, position, &mut self.item_random)
        {
            self.event(sound, listener);
        }
    }
    pub fn activate(
        &mut self,
        terrain: &crate::terrain::Terrain,
        pos: glam::IVec3,
        listener: DVec3,
    ) {
        if let Some(sound) = crate::sound_rules::activate(terrain, pos, &mut self.item_random) {
            self.event(sound, listener);
        }
    }
    pub fn fire_ignite(&mut self, terrain: &Terrain, pos: glam::IVec3, listener: DVec3) {
        if let Some(sound) = crate::sound_rules::fire_ignite(terrain, pos, &mut self.item_random) {
            self.event(sound, listener);
        }
    }
    pub fn listener(&mut self, position: DVec3, yaw: f32) {
        self.listener_yaw = yaw;
        let volumes = self.volumes;
        for voice in self.voices.values() {
            let at = (voice.position).map_or(position, |at| voice.traced.from.unwrap_or(at));
            crate::spatial_audio::update(&voice.gains, at, position, yaw);
        }
        for active in &mut self.sinks {
            if let Some((source, volume, gains)) = &active.spatial {
                // Raytraced audio may have it come from the way round to it.
                let from = active.traced.as_ref().and_then(|traced| traced.from);
                crate::spatial_audio::update(gains, from.unwrap_or(*source), position, yaw);
                active.volume = crate::sound_rules::gain(*volume, source.distance(position) as f32);
                (active.sink).set_volume(active.volume * volumes.of(active.category));
            }
        }
    }
    /// Plays a sound at a place, under the category of its name.
    pub fn sound(&mut self, name: &str, volume: f32, pitch: f32, position: DVec3, listener: DVec3) {
        self.sound_of(Category::of(name), name, volume, pitch, position, listener);
    }
    fn sound_of(
        &mut self,
        category: Category,
        name: &str,
        volume: f32,
        pitch: f32,
        position: DVec3,
        listener: DVec3,
    ) {
        let gain = crate::sound_rules::gain(volume, position.distance(listener) as f32);
        if gain > 0. {
            let spatial = Some((position, volume, listener));
            self.play_at(category, name, gain, pitch, spatial);
        }
    }
    /// Plays a sound of the menus, which like 1.8.9's `gui.button.press` only the master
    /// volume turns down.
    fn play(&mut self, name: &str, volume: f32, pitch: f32) {
        self.play_at(Category::Master, name, volume, pitch, None);
    }
    fn play_at(
        &mut self,
        category: Category,
        name: &str,
        volume: f32,
        pitch: f32,
        spatial: Option<(DVec3, f32, DVec3)>,
    ) {
        self.sinks.retain(|active| !active.sink.empty());
        let level = self.volumes.of(category);
        if self.audio.is_none() || level == 0. || self.sinks.len() >= 256 {
            return;
        }
        if !self.load(name) {
            return;
        }
        let clips = &self.sounds[name];
        // Paulscode clamps pitch before playback. Apply it before any mixer
        // format queries, rather than changing a sink's rate lazily.
        // SoundPool has its own java.util.Random and calls nextInt(size),
        // independently of music timing, pitch randomization and particle RNGs.
        let source = clips[self.sound_random.int(clips.len() as u32)]
            .clone()
            .speed(pitch.clamp(0.5, 2.));
        let spatial = spatial.map(|(position, volume, listener)| {
            let gains = crate::spatial_audio::gains();
            crate::spatial_audio::update(&gains, position, listener, self.listener_yaw);
            (position, volume, gains)
        });
        let audio = self.audio.as_ref().unwrap();
        let mixer = audio.mixer();
        let format = (audio.config().channel_count(), audio.config().sample_rate());
        let volume_setting = volume * level;
        let mut traced = (self.raytraced && spatial.is_some()).then(Traced::new);
        if let Some(traced) = &mut traced {
            traced.splash = name == SPLASH;
        }
        if let (Some(traced), Some((position, ..))) = (&mut traced, &spatial)
            && name == RAIN
        {
            traced.rain = true;
            if let Some(rain) = self.rain {
                traced.pour(rain, *position, self.submerged);
            }
        }
        let sink = match (&spatial, &traced) {
            (Some((_, _, gains)), Some(traced)) => {
                let source = crate::resample::Resampled::new(source, format.1);
                let source = crate::spatial_audio::Stereo::new(source, gains.clone());
                let hall = hall(&mut self.hall, mixer, format.1, &self.tuning);
                start_traced(mixer, source, volume_setting, format, traced, hall)
            }
            (Some((_, _, gains)), None) => start_sound(
                mixer,
                crate::spatial_audio::Stereo::new(source, gains.clone()),
                volume_setting,
                format,
            ),
            (None, _) => start_sound(mixer, source, volume_setting, format),
        };
        self.sinks.push(ActiveSound {
            sink,
            category,
            volume,
            spatial,
            traced,
        });
    }

    /// Starts playing a voice (`voice::playback`) for `id`, where the speaker is (`None` for no
    /// place: heard from the middle). It plays through the same stereo panning, and while that
    /// is on the same raytraced muffling and ringing, as the game's positioned sounds, on the
    /// voice output device if one was chosen. It starts silent: [`Self::voice_set`] gives it
    /// its volume. Without audio nothing plays.
    pub fn voice_play<S>(&mut self, id: i32, source: S, position: Option<DVec3>, listener: DVec3)
    where
        S: Source<Item = f32> + Send + 'static,
    {
        self.voices.remove(&id);
        let Some(audio) = self.voice_output.as_ref().or(self.audio.as_ref()) else {
            return;
        };
        let format = (audio.config().channel_count(), audio.config().sample_rate());
        let (mixer, apart) = (audio.mixer().clone(), self.voice_output.is_some());
        self.start_voice(id, source, position, listener, &mixer, format, apart);
    }

    /// [`Self::voice_play`] on the device `mixer` plays on, which may be one apart from the
    /// game's.
    #[allow(clippy::too_many_arguments)]
    fn start_voice<S>(
        &mut self,
        id: i32,
        source: S,
        position: Option<DVec3>,
        listener: DVec3,
        mixer: &rodio::mixer::Mixer,
        format: (u16, u32),
        apart: bool,
    ) where
        S: Source<Item = f32> + Send + 'static,
    {
        let gains = crate::spatial_audio::gains();
        crate::spatial_audio::update(
            &gains,
            position.unwrap_or(listener),
            listener,
            self.listener_yaw,
        );
        let traced = Traced::new();
        if !self.raytraced || position.is_none() {
            // Nothing to wait for: it plays as it is until there is something to trace.
            traced.controls.clear();
        }
        let stereo = crate::spatial_audio::Stereo::new(source, gains.clone());
        let sink = if apart {
            // A device of the voices' own has no hall: there each rings by itself.
            start_sound(
                mixer,
                crate::acoustic_filter::Filtered::new(
                    stereo,
                    traced.controls.clone(),
                    self.room.size,
                ),
                0.,
                format,
            )
        } else {
            let hall = hall(&mut self.hall, mixer, format.1, &self.tuning);
            start_traced(mixer, stereo, 0., format, &traced, hall)
        };
        self.voices.insert(
            id,
            VoiceSound {
                sink,
                gains,
                position,
                traced,
            },
        );
    }

    /// Moves a playing voice and sets how loud it is: the voice volume, the speaker's own
    /// volume and how far away they are, all in one.
    pub fn voice_set(&mut self, id: i32, position: Option<DVec3>, gain: f32) {
        if let Some(voice) = self.voices.get_mut(&id) {
            // A speaker who came into view, or went out of it, is heard from somewhere else:
            // what was traced for where they were no longer holds.
            if voice.position.is_some() != position.is_some()
                || voice
                    .position
                    .zip(position)
                    .is_some_and(|(a, b)| a.distance_squared(b) > 0.25)
            {
                voice.traced.asked = false;
            }
            voice.position = position;
            voice.sink.set_volume(gain.max(0.));
        }
    }

    /// Whether a voice is playing for `id`.
    pub fn voice_playing(&self, id: i32) -> bool {
        self.voices.contains_key(&id)
    }

    /// Stops every voice for which `keep` is false.
    pub fn voice_retain(&mut self, mut keep: impl FnMut(i32) -> bool) {
        self.voices.retain(|&id, _| keep(id));
    }

    /// Plays voices on the output device named `name`, or on the game's own for an empty name.
    /// The voices playing stop, to be started again on it. Err says why the device could not be
    /// used; the game's own is used meanwhile.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_voice_output(&mut self, name: &str) -> Result<(), String> {
        if self.voice_output_name == name {
            return Ok(());
        }
        self.voice_output_name = name.to_owned();
        self.voices.clear();
        self.voice_output = None;
        if name.is_empty() || self.audio.is_none() {
            return Ok(());
        }
        let device = crate::voice::capture::output_device(name)
            .ok_or_else(|| format!("{name} is not connected"))?;
        let mut stream = rodio::OutputStreamBuilder::from_device(device)
            .and_then(|builder| builder.open_stream_or_fallback())
            .map_err(|error| format!("{name}: {error}"))?;
        stream.log_on_drop(false);
        self.voice_output = Some(stream);
        Ok(())
    }

    /// Whether there is a recording of the sound `name` to play, reading its files the first
    /// time it is asked for. A pet's own sound (`pet::sounds`) is looked for where those are
    /// kept, and is no cause for complaint when it is not there: it is had or not as the
    /// player has brought it in, and is read again when what is there changes.
    fn load(&mut self, name: &str) -> bool {
        use crate::pet::sounds;
        let pets = name.strip_prefix(sounds::PREFIX);
        if pets.is_some() && self.pet_sounds != sounds::generation() {
            self.pet_sounds = sounds::generation();
            self.sounds
                .retain(|name, _| !name.starts_with(sounds::PREFIX));
        }
        if !self.sounds.contains_key(name) {
            let files = match pets {
                Some(name) => crate::audio_assets::clips(&[sounds::root()], name),
                None => crate::audio_assets::clips(&self.roots, name),
            };
            let clips: Vec<_> = files
                .into_iter()
                .filter_map(|bytes| {
                    let source = decode_clip(bytes)?;
                    // Like Paulscode's SoundBuffer, keep decoded PCM continuous
                    // across Vorbis packets and share it between overlapping plays.
                    Some(rodio::buffer::SamplesBuffer::new(
                        source.channels(),
                        source.sample_rate(),
                        source.collect::<Vec<_>>(),
                    ))
                })
                .collect();
            if clips.is_empty() && self.download.is_none() && pets.is_none() {
                eprintln!("Missing local sound: {name}");
            }
            self.sounds.insert(name.into(), clips);
        }
        !self.sounds[name].is_empty()
    }

    /// Plays what a patted pet says (`pet::Voice`) where the pet is: its own sound, or the
    /// one it has to fall back on where there is no recording of that.
    pub fn pet_voice(&mut self, voice: crate::pet::Voice, position: DVec3, listener: DVec3) {
        let (name, pitch) = match voice.fallback {
            Some(fallback) if self.audio.is_some() && !self.load(voice.name) => fallback,
            _ => (voice.name, voice.pitch),
        };
        let category = Category::Neutral;
        self.sound_of(category, name, voice.volume, pitch, position, listener);
    }
    pub fn build(
        &self,
        terrain: &Terrain,
        target: Option<BlockHit>,
        cracks: Option<(BlockHit, u8)>,
        _forward: Vec3,
    ) -> Mesh {
        let mut m = Mesh::default();
        if let Some(hit) = target {
            outline(&mut m, hit.bounds.inflate(DVec3::splat(0.002)));
        }
        if let Some((hit, stage)) = cracks {
            m.append(breaking_mesh(terrain, hit, stage));
        }
        m
    }
}

/// A mod's looping sound, decoded.
type LoopClip = rodio::buffer::SamplesBuffer;

fn decode_clip(bytes: Vec<u8>) -> Option<Box<dyn Source<Item = f32> + Send>> {
    if bytes.starts_with(b"OggS") {
        Some(Box::new(
            crate::legacy_vorbis::Vorbis::new(Cursor::new(bytes)).ok()?,
        ))
    } else {
        Some(Box::new(Decoder::try_from(Cursor::new(bytes)).ok()?))
    }
}

// RenderGlobal.drawBlockBreaking redraws RenderBlocks with an override texture,
// disabled vertex colours and polygon offset, rather than inflating a pick box.
fn breaking_mesh(terrain: &Terrain, hit: BlockHit, stage: u8) -> Mesh {
    let mut mesh = Mesh::default();
    let (id, meta) = terrain.block_state(hit.pos);
    if matches!(id, 63 | 68) {
        // BlockSign.getRenderType is -1: RenderBlocks draws nothing for a sign, whose
        // board is a tile entity's model, so a sign shows no cracks.
        return mesh;
    }
    if crate::special_blocks::append(&mut mesh, terrain, hit.pos, id, meta) {
        // Captured RenderBlocks UVs address the complete terrain atlas.
        for v in &mut mesh.vertices {
            v.uv = v.uv.map(|u| (u * 16.).rem_euclid(1.));
        }
    } else {
        cube(&mut mesh, hit.bounds, 0, 9., [1.; 3]);
        // Standard faces crop the texture to block bounds (slabs, buttons, etc.).
        for (quad, face) in mesh
            .vertices
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&mesh::FACES)
        {
            for v in quad {
                v.uv = mesh::face_uv(
                    face.normal,
                    Vec3::from_array(v.position) - hit.pos.as_vec3(),
                );
            }
        }
    }
    for v in &mut mesh.vertices {
        v.tile = u32::from(240 + stage.min(9));
        v.mode = 9.;
        v.tint = [1.; 3];
        v.shade = 1.;
    }
    mesh
}
// Rodio's empty queue advertises mono/44100 until its first sample. Prime the
// queue before attaching it so the mixer sees the actual channels and pitched
// sample rate, retaining that first sample in the wrapper.
fn start_sound<S: Source + Send + 'static>(
    mixer: &rodio::mixer::Mixer,
    source: S,
    volume: f32,
    format: (u16, u32),
) -> Sink {
    // Resample continuously before the queue: its short control spans must not
    // restart fractional resampling phases and distort a short pop.
    let source = rodio::source::UniformSourceIterator::new(source, format.0, format.1);
    let (sink, queue) = Sink::new();
    sink.set_volume(volume);
    sink.append(source);
    mixer.add(crate::spatial_audio::Primed::new(queue));
    sink
}

/// The hall of the device `mixer` plays on, built for the first sound that rings there.
fn hall(
    hall: &mut Option<std::sync::Arc<crate::hall::Hall>>,
    mixer: &rodio::mixer::Mixer,
    rate: u32,
    tuning: &crate::acoustics::Tuning,
) -> std::sync::Arc<crate::hall::Hall> {
    hall.get_or_insert_with(|| {
        let (hall, ringing) = crate::hall::Hall::new(rate);
        hall.tune(tuning);
        mixer.add(ringing);
        hall
    })
    .clone()
}

/// Starts a sound that is heard as the blocks around leave it, and rings in the hall.
/// `source` is stereo and, but for a record or a voice, already at the rate of `format`.
fn start_traced<S: Source + Send + 'static>(
    mixer: &rodio::mixer::Mixer,
    source: S,
    volume: f32,
    format: (u16, u32),
    traced: &Traced,
    hall: std::sync::Arc<crate::hall::Hall>,
) -> Sink {
    let at_rate = source.sample_rate() == format.1;
    let source = crate::acoustic_filter::Filtered::dry(source, traced.controls.clone());
    let (sink, queue) = Sink::new();
    sink.set_volume(volume);
    if at_rate {
        sink.append(source);
    } else {
        sink.append(rodio::source::UniformSourceIterator::new(
            source, 2, format.1,
        ));
    }
    let playing = crate::spatial_audio::Primed::new(queue);
    mixer.add(crate::hall::Send::new(playing, hall, traced.echoes.clone()));
    sink
}

/// Starts the game's music. It goes by way of the hall whether or not raytraced audio is on,
/// for it plays for minutes and that may change meanwhile: off, nothing is done to it.
fn start_music<S: Source + Send + 'static>(
    mixer: &rodio::mixer::Mixer,
    source: S,
    volume: f32,
    rate: u32,
    (controls, echoes): (
        &crate::acoustic_filter::Shared,
        &std::sync::Arc<crate::hall::Echoes>,
    ),
    hall: std::sync::Arc<crate::hall::Hall>,
) -> Sink {
    let source = rodio::source::UniformSourceIterator::new(source, 2, rate);
    let (sink, queue) = Sink::new();
    sink.set_volume(volume);
    sink.append(crate::acoustic_filter::Filtered::dry(
        source,
        controls.clone(),
    ));
    let playing = crate::spatial_audio::Primed::new(queue);
    mixer.add(crate::hall::Send::new(playing, hall, echoes.clone()));
    sink
}

fn quad(
    mesh: &mut Mesh,
    corners: [Vec3; 4],
    tile: u32,
    mode: f32,
    tint: [f32; 3],
    uv: [[f32; 2]; 4],
) {
    let base = mesh.vertices.len() as u32;
    for (p, uv) in corners.into_iter().zip(uv) {
        mesh.vertices.push(Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: p.to_array(),
            uv,
            tint,
            shade: 1.,
            mode,
            tile,
        });
    }
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}
fn cube(mesh: &mut Mesh, bb: BoundingBox, tile: u32, mode: f32, tint: [f32; 3]) {
    for f in &mesh::FACES {
        quad(
            mesh,
            f.corners
                .map(|c| bb.min.as_vec3() + Vec3::from_array(c) * bb.size().as_vec3()),
            tile,
            mode,
            tint,
            f.corners
                .map(|p| mesh::face_uv(f.normal, Vec3::from_array(p))),
        );
    }
}
/// RenderFish's line, a 1-pixel black GL line strip: from the angler's hand (off the eyes,
/// turned with the view and the swing; in third person off the body) sagging to just above
/// the hook. `eyes` is posY, angles are Java degrees, `body_yaw` radians.
#[allow(clippy::too_many_arguments)]
pub fn fishing_line(
    m: &mut Mesh,
    eyes: DVec3,
    yaw: f32,
    pitch: f32,
    body_yaw: f32,
    swing: f32,
    third_person: bool,
    hook: DVec3,
) {
    let rad = std::f32::consts::PI / 180.;
    let around_x = |v: DVec3, a: f32| {
        let (c, s) = (f64::from(a.cos()), f64::from(a.sin()));
        DVec3::new(v.x, v.y * c + v.z * s, v.z * c - v.y * s)
    };
    let around_y = |v: DVec3, a: f32| {
        let (c, s) = (f64::from(a.cos()), f64::from(a.sin()));
        DVec3::new(v.x * c + v.z * s, v.y, v.z * c - v.x * s)
    };
    let lift = (swing.sqrt() * std::f32::consts::PI).sin();
    let mut hand = DVec3::new(-0.5, 0.03, 0.8);
    hand = around_x(hand, -pitch * rad);
    hand = around_y(hand, -yaw * rad);
    hand = around_y(hand, lift * 0.5);
    hand = around_x(hand, -lift * 0.7);
    let mut start = eyes + hand;
    if third_person {
        let (s, c) = (f64::from(body_yaw.sin()), f64::from(body_yaw.cos()));
        start = DVec3::new(
            eyes.x - c * 0.35 - s * 0.85,
            eyes.y - 0.45,
            eyes.z - s * 0.35 + c * 0.85,
        );
    }
    let d = (start - (hook + DVec3::Y * 0.25)).as_vec3().as_dvec3();
    let point = |i: u32| {
        let f = f64::from(i as f32 / 16.);
        hook + DVec3::new(d.x * f, d.y * (f * f + f) * 0.5 + 0.25, d.z * f)
    };
    for i in 0..16 {
        let (a, b) = (point(i).as_vec3(), point(i + 1).as_vec3());
        let base = m.vertices.len() as u32;
        for (p, other, side) in [(a, b, -0.5), (a, b, 0.5), (b, a, -0.5), (b, a, 0.5)] {
            m.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position: p.to_array(),
                uv: [side, 1.],
                tint: (other - p).to_array(),
                shade: 1.,
                mode: 10.,
                tile: 0,
                position_low: [0.; 3],
            });
        }
        m.indices
            .extend([0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2].map(|i| base + i));
    }
}

// RenderGlobal.drawSelectionBox: 2-pixel GL lines. Each edge is a quad whose vertices
// carry the other endpoint in `tint` and a side in `uv.x`; vs_terrain widens it on screen.
fn outline(m: &mut Mesh, b: BoundingBox) {
    for axis in 0..3 {
        let a = (axis + 1) % 3;
        let c = (axis + 2) % 3;
        for x in [b.min[a], b.max[a]] {
            for z in [b.min[c], b.max[c]] {
                let mut start = b.min;
                start[a] = x;
                start[c] = z;
                let mut end = start;
                end[axis] = b.max[axis];
                let (start, end) = (start.as_vec3(), end.as_vec3());
                let base = m.vertices.len() as u32;
                for (p, other, side) in [
                    (start, end, -1.),
                    (start, end, 1.),
                    (end, start, -1.),
                    (end, start, 1.),
                ] {
                    m.vertices.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position: p.to_array(),
                        uv: [side, 0.],
                        tint: (other - p).to_array(),
                        shade: 1.,
                        mode: 10.,
                        tile: 0,
                        position_low: [0.; 3],
                    });
                }
                // Screen-space winding depends on the view, so emit both.
                m.indices
                    .extend([0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2].map(|i| base + i));
            }
        }
    }
}

#[cfg(test)]
mod cost;
#[cfg(test)]
mod tests;
