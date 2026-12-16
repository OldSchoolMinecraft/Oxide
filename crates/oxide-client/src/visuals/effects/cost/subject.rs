//! What the cost is taken of: a sound started as the game starts it.
use super::*;

/// As the game has it, with a device to play on: the looking is done apart.
pub fn ready(effects: &mut Effects) {
    effects.surveyor = crate::surveyor::Surveyor::new(true);
    effects.set_raytraced(true);
}

pub fn add<S: Source + Send + 'static>(
    effects: &mut Effects,
    mixer: &rodio::mixer::Mixer,
    source: S,
    position: DVec3,
    listener: DVec3,
) {
    let gains = crate::spatial_audio::gains();
    crate::spatial_audio::update(&gains, position, listener, 0.);
    let traced = Traced::new();
    let source = crate::resample::Resampled::new(source, RATE);
    let source = crate::spatial_audio::Stereo::new(source, gains.clone());
    let hall = hall(&mut effects.hall, mixer, RATE, &effects.tuning);
    let sink = start_traced(mixer, source, 1., (2, RATE), &traced, hall);
    effects.sinks.push(ActiveSound {
        category: Category::Blocks,
        sink,
        volume: 1.,
        spatial: Some((position, 1., gains)),
        traced: Some(traced),
    });
}

/// What other threads spent on what the last frame asked, waiting for them to finish.
pub fn elsewhere(effects: &mut Effects) -> Duration {
    effects.surveyor.wait()
}
