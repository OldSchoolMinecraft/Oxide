//! The microphone: a thread that opens the chosen input device, brings what it hears to 48 kHz
//! mono, conditions it (`dsp`), decides frame by frame whether this player is talking (push to
//! talk, or the voice activation gate), and codes and sends the frames that are.
//!
//! The thread owns the device's stream (cpal's streams may not move between threads on every
//! platform) and does all of the coding, so the game's thread only ever sets [`Controls`] and
//! reads back the level and whether the player is being heard. It is started only while voice
//! chat needs the microphone (on a server that has voice chat, or while the microphone is being
//! tested), so the system's "microphone in use" mark is not on otherwise.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use cpal::{
    FromSample, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use super::{
    codec::{Encoder, FRAME},
    dsp::{self, Conditioner, Gate, Resampler},
    playback,
};
use crate::hydra::voice::{self as wire, VoiceLink};

/// After push to talk is let go, the voice runs on this many frames so the last word is whole.
const PUSH_TO_TALK_TAIL: u32 = 8;

/// What the game's thread tells the microphone's, and what it reads back.
pub struct Controls {
    /// This player's voice goes to the server: voice chat is on, the server has it and lets
    /// this player speak, and the microphone is not muted.
    pub transmit: AtomicBool,
    /// Push to talk, rather than voice activation.
    pub push_to_talk: AtomicBool,
    /// The push-to-talk key is held, in the game.
    pub held: AtomicBool,
    /// Voice activation's threshold, in dB.
    threshold_db: AtomicI32,
    /// Microphone Volume, as a factor.
    gain: AtomicU32,
    pub bitrate: AtomicI32,
    /// The microphone test: the voice is played back here through the codec.
    pub test: AtomicBool,
    /// How loud the microphone is, in dB, after its volume.
    level_db: AtomicU32,
    /// The voice is being sent to the server now.
    pub transmitting: AtomicBool,
    /// Voice activation's gate is open now.
    pub gate_open: AtomicBool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            transmit: AtomicBool::new(false),
            push_to_talk: AtomicBool::new(true),
            held: AtomicBool::new(false),
            threshold_db: AtomicI32::new(-40),
            gain: AtomicU32::new(1_f32.to_bits()),
            bitrate: AtomicI32::new(24_000),
            test: AtomicBool::new(false),
            level_db: AtomicU32::new(dsp::FLOOR_DB.to_bits()),
            transmitting: AtomicBool::new(false),
            gate_open: AtomicBool::new(false),
        }
    }
}

impl Controls {
    pub fn set_threshold_db(&self, db: i32) {
        self.threshold_db.store(db, Ordering::Relaxed);
    }
    pub fn set_gain(&self, gain: f32) {
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
    }
    pub fn level_db(&self) -> f32 {
        f32::from_bits(self.level_db.load(Ordering::Relaxed))
    }
}

/// Where coded frames go: the server, and the microphone test's own playback.
#[derive(Default)]
pub struct Outlets {
    pub link: Option<Arc<VoiceLink>>,
    pub loopback: Option<playback::Shared>,
}

/// The microphone's thread, while it runs.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    /// Why it stopped, if it did on its own.
    failure: Arc<Mutex<Option<String>>>,
    /// The device it opened, by name.
    pub device: String,
}

impl Capture {
    /// Opens `device` (empty for the system's default) and starts listening.
    pub fn start(
        device: &str,
        controls: Arc<Controls>,
        outlets: Arc<Mutex<Outlets>>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(Mutex::new(None));
        // The device is opened on the thread; it says how that went before this returns.
        let (opened, result) = mpsc::sync_channel::<Result<String>>(1);
        let (thread_stop, thread_failure, wanted) =
            (stop.clone(), failure.clone(), device.to_owned());
        let thread = thread::Builder::new()
            .name("voice-capture".into())
            .spawn(move || {
                if let Err(error) = run(&wanted, &controls, &outlets, &thread_stop, &opened) {
                    // Opening failed (already said) or the device went away.
                    *thread_failure.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(format!("{error:#}"));
                    let _ = opened.try_send(Err(error));
                }
                controls.transmitting.store(false, Ordering::Relaxed);
                controls.gate_open.store(false, Ordering::Relaxed);
                controls
                    .level_db
                    .store(dsp::FLOOR_DB.to_bits(), Ordering::Relaxed);
            })
            .context("Could not start the microphone thread")?;
        let device = match result.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(name)) => name,
            Ok(Err(error)) => {
                let _ = thread.join();
                return Err(error);
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                bail!("The microphone did not open in time");
            }
        };
        Ok(Self {
            stop,
            thread: Some(thread),
            failure,
            device,
        })
    }

    /// Why the microphone stopped on its own (it was unplugged, say); `None` while it runs.
    pub fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .or_else(|| {
                self.thread
                    .as_ref()
                    .filter(|t| t.is_finished())
                    .map(|_| "The microphone stopped".into())
            })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The thread looks at the flag every tenth of a second; it is not waited for.
        self.thread.take();
    }
}

/// The input devices, by name, default first.
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .input_devices()
        .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    names.dedup();
    names
}

/// The output devices, by name.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    names.dedup();
    names
}

/// The output device named `name`, if there is one.
pub fn output_device(name: &str) -> Option<cpal::Device> {
    cpal::default_host()
        .output_devices()
        .ok()?
        .find(|d| d.name().is_ok_and(|n| n == name))
}

fn run(
    wanted: &str,
    controls: &Controls,
    outlets: &Mutex<Outlets>,
    stop: &AtomicBool,
    opened: &mpsc::SyncSender<Result<String>>,
) -> Result<()> {
    let host = cpal::default_host();
    let device = if wanted.is_empty() {
        None
    } else {
        host.input_devices()
            .ok()
            .and_then(|mut devices| devices.find(|d| d.name().is_ok_and(|n| n == wanted)))
    };
    let device = match device {
        Some(device) => device,
        None => host
            .default_input_device()
            .context("There is no microphone")?,
    };
    let name = device.name().unwrap_or_else(|_| "Microphone".into());
    let config = device
        .default_input_config()
        .with_context(|| format!("{name} cannot be opened"))?;
    let channels = usize::from(config.channels().max(1));
    let rate = config.sample_rate().0;
    // A tenth of a second of chunks; the device's callback never waits on this thread.
    let (chunks, incoming) = mpsc::sync_channel::<Vec<f32>>(32);
    let failed = Arc::new(AtomicBool::new(false));
    let stream_config: cpal::StreamConfig = config.config();
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => open::<f32>(&device, &stream_config, channels, chunks, &failed),
        cpal::SampleFormat::I16 => open::<i16>(&device, &stream_config, channels, chunks, &failed),
        cpal::SampleFormat::U16 => open::<u16>(&device, &stream_config, channels, chunks, &failed),
        cpal::SampleFormat::I32 => open::<i32>(&device, &stream_config, channels, chunks, &failed),
        cpal::SampleFormat::I8 => open::<i8>(&device, &stream_config, channels, chunks, &failed),
        cpal::SampleFormat::U8 => open::<u8>(&device, &stream_config, channels, chunks, &failed),
        cpal::SampleFormat::F64 => open::<f64>(&device, &stream_config, channels, chunks, &failed),
        format => bail!("{name} gives samples as {format}, which voice chat cannot read"),
    }
    .with_context(|| format!("{name} cannot be opened"))?;
    stream
        .play()
        .with_context(|| format!("{name} cannot be started"))?;
    let _ = opened.try_send(Ok(name.clone()));

    let mut talk = Talk::new(controls.bitrate.load(Ordering::Relaxed))?;
    let mut resampler = Resampler::new(rate);
    let mut pending = Vec::with_capacity(FRAME * 4);
    while !stop.load(Ordering::Relaxed) {
        if failed.load(Ordering::Relaxed) {
            bail!("{name} stopped working");
        }
        match incoming.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => resampler.push(&chunk, &mut pending),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => bail!("{name} stopped working"),
        }
        let mut start = 0;
        while pending.len() - start >= FRAME {
            let mut frame = [0.; FRAME];
            frame.copy_from_slice(&pending[start..start + FRAME]);
            start += FRAME;
            talk.frame(&mut frame, controls, outlets);
        }
        pending.drain(..start);
    }
    Ok(())
}

/// Opens the device's stream: its samples, whatever their format, averaged to mono.
fn open<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    chunks: mpsc::SyncSender<Vec<f32>>,
    failed: &Arc<AtomicBool>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let failed = failed.clone();
    let scale = 1. / channels as f32;
    Ok(device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let mono = data
                .chunks(channels)
                .map(|frame| {
                    frame
                        .iter()
                        .map(|&s| <f32 as FromSample<T>>::from_sample_(s))
                        .sum::<f32>()
                        * scale
                })
                .collect();
            // Full means this thread fell behind: that much is lost rather than delayed.
            let _ = chunks.try_send(mono);
        },
        move |error| {
            eprintln!("Microphone error: {error}");
            if matches!(error, cpal::StreamError::DeviceNotAvailable) {
                failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )?)
}

/// Deciding, frame by frame, whether the player is talking, and coding and sending what they say.
struct Talk {
    encoder: Encoder,
    conditioner: Conditioner,
    gate: Gate,
    /// The frame before, sent first when voice activation opens, so a word's start is not cut.
    previous: Option<[f32; FRAME]>,
    /// Frames still to send after push to talk was let go.
    tail: u32,
    /// Where the last frame went: the server, the test.
    sending: (bool, bool),
    seq: u16,
}

impl Talk {
    fn new(bitrate: i32) -> Result<Self> {
        Ok(Self {
            encoder: Encoder::new(bitrate)?,
            conditioner: Conditioner::default(),
            gate: Gate::default(),
            previous: None,
            tail: 0,
            sending: (false, false),
            seq: 0,
        })
    }

    fn frame(&mut self, frame: &mut [f32; FRAME], controls: &Controls, outlets: &Mutex<Outlets>) {
        let gain = f32::from_bits(controls.gain.load(Ordering::Relaxed));
        self.conditioner.process(frame, gain);
        let level = dsp::level_db(frame);
        controls.level_db.store(level.to_bits(), Ordering::Relaxed);
        let threshold = controls.threshold_db.load(Ordering::Relaxed) as f32;
        let gate = self.gate.update(level, threshold);
        controls.gate_open.store(gate, Ordering::Relaxed);
        let push_to_talk = controls.push_to_talk.load(Ordering::Relaxed);
        let held = controls.held.load(Ordering::Relaxed);
        if held {
            self.tail = PUSH_TO_TALK_TAIL;
        } else {
            self.tail = self.tail.saturating_sub(1);
        }
        let talking = if push_to_talk {
            held || self.tail > 0
        } else {
            gate
        };
        // The test plays back what would be sent; with push to talk, which needs the game, all of it.
        let to_server = controls.transmit.load(Ordering::Relaxed) && talking;
        let to_test = controls.test.load(Ordering::Relaxed) && (push_to_talk || gate);
        controls.transmitting.store(to_server, Ordering::Relaxed);

        let bitrate = controls.bitrate.load(Ordering::Relaxed);
        if bitrate != self.encoder.bitrate() {
            self.encoder.set_bitrate(bitrate);
        }
        let was = self.sending;
        if to_server || to_test {
            if was == (false, false) {
                self.encoder.reset();
                if !push_to_talk && let Some(previous) = self.previous {
                    self.send(&previous, false, (to_server, to_test), outlets);
                }
            }
            self.send(frame, false, (to_server, to_test), outlets);
        } else if was != (false, false) {
            // The burst is over: one more frame, marked as its last.
            self.send(frame, true, was, outlets);
        }
        self.sending = (to_server, to_test);
        self.previous = Some(*frame);
    }

    fn send(
        &mut self,
        frame: &[f32; FRAME],
        end: bool,
        (to_server, to_test): (bool, bool),
        outlets: &Mutex<Outlets>,
    ) {
        let packet = match self.encoder.encode(frame) {
            Ok(packet) => packet,
            Err(error) => {
                eprintln!("{error:#}");
                return;
            }
        };
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let outlets = outlets.lock().unwrap_or_else(|e| e.into_inner());
        if to_server && let Some(link) = &outlets.link {
            let flags = if end { wire::FRAME_END } else { 0 };
            if let Ok(frame) = wire::frame(seq, flags, packet) {
                link.send(frame);
            }
        }
        if to_test && let Some(loopback) = &outlets.loopback {
            loopback.lock().unwrap_or_else(|e| e.into_inner()).push(
                seq,
                end,
                packet,
                web_time::Instant::now(),
            );
        }
    }
}
