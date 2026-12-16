//! The code that plays, as the comparison asks it: the same tracer, filter and hall.
use super::*;
use crate::{
    acoustic_filter::{Filtered, controls},
    echoes::{DETAIL, Detail, Echo, Survey, View},
    hall::{Echoes, Hall, Send},
};
use rodio::buffer::SamplesBuffer;

/// What comes out of the mixer of a stereo sound, with its ringing or without.
fn through(
    terrain: &Terrain,
    listener: DVec3,
    source: DVec3,
    samples: Vec<f32>,
    wet: bool,
) -> Vec<[f32; 2]> {
    let mut probe = Probe::default();
    probe.update(terrain, listener, 0.);
    let heard = probe.hear(terrain, source);
    let set = controls();
    set.set_tone(heard.tone);
    set.set(heard.gain, heard.cutoff, 0., 0.1);
    let view = View::new(terrain, listener);
    let mut survey = Survey::new(detail());
    survey.take(&view, listener);
    let echo = if wet {
        survey.echo(&view, source, heard.clear)
    } else {
        Echo::default()
    };
    let (hall, ringing) = Hall::new(RATE);
    hall.set(&survey.space());
    let echoes = Echoes::new();
    echoes.set(&echo);
    let frames = samples.len() / 2 + 5 * RATE as usize;
    let (mixer, output) = rodio::mixer::mixer(2, RATE);
    mixer.add(ringing);
    let sound = Filtered::new(SamplesBuffer::new(2, RATE, samples), set, 1.);
    mixer.add(Send::new(sound, hall, echoes));
    let out: Vec<f32> = output.take(frames * 2).collect();
    out.chunks_exact(2).map(|f| [f[0], f[1]]).collect()
}

/// A click, with its ringing and without.
pub fn click(terrain: &Terrain, listener: DVec3, source: DVec3) -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
    let mut samples = vec![0.; 9600];
    samples[..2].fill(1.);
    (
        through(terrain, listener, source, samples.clone(), true),
        through(terrain, listener, source, samples, false),
    )
}

/// `samples` as they are heard from `source`, as loud as the game plays them.
pub fn play(terrain: &Terrain, listener: DVec3, source: DVec3, samples: &[f32]) -> Vec<[f32; 2]> {
    let gains = crate::spatial_audio::gains();
    let mut probe = Probe::default();
    probe.update(terrain, listener, 0.);
    let from = probe.hear(terrain, source).from;
    crate::spatial_audio::update(&gains, from, listener, 0.);
    let gains: [f32; 2] = std::array::from_fn(|ear| {
        f32::from_bits(gains[ear].load(std::sync::atomic::Ordering::Relaxed))
    });
    let volume = crate::sound_rules::gain(1., source.distance(listener) as f32);
    let samples = samples
        .iter()
        .flat_map(|sample| gains.map(|gain| sample * gain * volume))
        .collect();
    through(terrain, listener, source, samples, true)
}

/// How closely to look: OXIDE_ACOUSTIC_DETAIL is rays, bounces and looks, `,` between them.
pub fn detail() -> Detail {
    let Ok(asked) = std::env::var("OXIDE_ACOUSTIC_DETAIL") else {
        return DETAIL;
    };
    let mut asked = asked.split(',').map(|number| number.parse().unwrap());
    Detail {
        rays: asked.next().unwrap(),
        bounces: asked.next().unwrap(),
        looks: asked.next().unwrap(),
    }
}
