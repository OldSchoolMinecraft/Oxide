//! Sound: locating and decoding the game's audio, which sound a block or entity makes, and
//! where it plays; and, where it is chosen, what the blocks around do to it (`acoustics`).

pub mod acoustic_filter;
pub mod acoustics;
pub mod audio_assets;
pub mod echoes;
pub mod far_rain;
pub mod hall;
pub mod legacy_vorbis;
pub mod resample;
#[cfg(not(target_arch = "wasm32"))]
pub mod sound_download;
pub mod sound_rules;
pub mod spatial_audio;
pub mod surveyor;
#[cfg(not(target_arch = "wasm32"))]
pub mod voice;
pub mod world_audio;
