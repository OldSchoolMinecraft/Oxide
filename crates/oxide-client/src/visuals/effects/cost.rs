//! What raytraced audio costs, thread by thread: ten seconds of play at 60 frames a second
//! with sounds that never stop, as fast as it will go. Run in release with
//! `--ignored --nocapture what_it_costs`.
use super::*;
use glam::IVec3;
use std::time::{Duration, Instant};

pub(super) mod subject;

const FRAMES: usize = 600;
const RATE: u32 = 48_000;

fn world(fills: &[([i32; 3], [i32; 3], u8)]) -> Terrain {
    let mut terrain = Terrain::empty();
    for x in -6..6 {
        for z in -6..6 {
            terrain.chunks.insert((x, z), crate::chunk::Chunk::new());
        }
    }
    for &(min, max, id) in fills {
        for x in min[0]..=max[0] {
            for y in min[1]..=max[1] {
                for z in min[2]..=max[2] {
                    terrain.set_remote_block(IVec3::new(x, y, z), id, 0);
                }
            }
        }
    }
    terrain
}

/// Rock with halls and tunnels through it, as in `acoustics::tests::tracing_is_cheap`.
fn cave() -> Terrain {
    world(&[
        ([-40, 40, -40], [40, 90, 40], 1),
        ([-6, 64, -6], [6, 70, 6], 0),
        ([6, 64, 0], [30, 65, 0], 0),
        ([-3, 64, 6], [-3, 66, 30], 0),
        ([14, 64, -12], [22, 68, -4], 0),
    ])
}

fn field() -> Terrain {
    world(&[([-96, 50, -96], [95, 63, 95], 2)])
}

fn noise() -> rodio::buffer::SamplesBuffer {
    let mut state = 173_u32;
    let samples = (0..44_100)
        .map(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            ((state >> 8) as f32 / (1 << 23) as f32 - 1.) * 0.1
        })
        .collect::<Vec<_>>();
    rodio::buffer::SamplesBuffer::new(1, 44_100, samples)
}

/// Microseconds a frame: the game's thread in the middle and at its 99th of 100, the same of
/// the audio thread, any other thread on average, and the mean of all of them together.
fn play(terrain: &Terrain, sounds: usize, walking: bool) -> [f64; 6] {
    let (mixer, mut output) = rodio::mixer::mixer(2, RATE);
    mixer.add(rodio::source::Zero::new(2, RATE));
    let mut effects = Effects::new(None, None, false);
    subject::ready(&mut effects);
    let start = DVec3::new(-4.5, 65.6, 0.5);
    for index in 0..sounds {
        // Around the hall, along the tunnel, and one in eight in the hall with no way to it.
        let turn = index as f64 * 2.4;
        let position = match index % 8 {
            7 => DVec3::new(18.5, 64.5, -8.5),
            3 => DVec3::new(-2.5, 64.5, 12.5),
            _ => DVec3::new(4. * turn.cos() + 0.5, 65.5, 4. * turn.sin() + 0.5),
        };
        subject::add(
            &mut effects,
            &mixer,
            noise().repeat_infinite(),
            position,
            start,
        );
    }
    let (mut game, mut audio) = (Vec::new(), Vec::new());
    let mut elsewhere = Duration::ZERO;
    for frame in 0..FRAMES + 60 {
        // Up and down the hall at a walk, 4.3 blocks a second.
        let along = if walking {
            let gone = frame as f64 / 60. * 4.3 % 18.;
            if gone > 9. { 18. - gone } else { gone }
        } else {
            0.
        };
        let listener = start + DVec3::X * along;
        let started = Instant::now();
        effects.listener(listener, 0.);
        effects.trace(terrain, listener, 1. / 60.);
        let on_game = started.elapsed();
        let on_other = subject::elsewhere(&mut effects);
        let started = Instant::now();
        for _ in 0..RATE / 60 * 2 {
            std::hint::black_box(output.next());
        }
        let on_audio = started.elapsed();
        // The first second is for starting up.
        if frame >= 60 {
            game.push(on_game.as_secs_f64() * 1e6);
            audio.push(on_audio.as_secs_f64() * 1e6);
            elsewhere += on_other;
        }
    }
    let other = elsewhere.as_secs_f64() * 1e6 / FRAMES as f64;
    let mean = |times: &[f64]| times.iter().sum::<f64>() / times.len() as f64;
    let total = mean(&game) + mean(&audio) + other;
    let at = |times: &mut Vec<f64>| {
        times.sort_by(f64::total_cmp);
        [times[times.len() / 2], times[times.len() * 99 / 100]]
    };
    let ([a, b], [c, d]) = (at(&mut game), at(&mut audio));
    [a, b, c, d, other, total]
}

/// Microseconds the game's thread takes over a frame in which 32 sounds start, all of them
/// in a hall there is no way to.
fn burst(terrain: &Terrain) -> f64 {
    let (mixer, _output) = rodio::mixer::mixer(2, RATE);
    let mut effects = Effects::new(None, None, false);
    subject::ready(&mut effects);
    let listener = DVec3::new(0.5, 65.6, 0.5);
    for _ in 0..30 {
        effects.trace(terrain, listener, 1. / 60.);
        subject::elsewhere(&mut effects);
    }
    for index in 0..32 {
        let position = DVec3::new(
            14.5 + f64::from(index % 8),
            64.5,
            -11.5 + f64::from(index / 8),
        );
        subject::add(&mut effects, &mixer, noise(), position, listener);
    }
    let started = Instant::now();
    effects.trace(terrain, listener, 1. / 60.);
    started.elapsed().as_secs_f64() * 1e6
}

#[test]
#[ignore = "a measurement: run in release, alone"]
fn what_it_costs() {
    const RUNS: usize = 7;
    let (cave, field) = (cave(), field());
    println!("microseconds a frame, the middle of {RUNS} runs (lowest-highest)");
    println!(
        "{:<26}{:>20}{:>20}{:>22}{:>22}{:>20}{:>22}",
        "", "game median", "game p99", "audio median", "audio p99", "other", "total"
    );
    let show = |mut runs: Vec<f64>| {
        runs.sort_by(f64::total_cmp);
        let (low, middle, high) = (runs[0], runs[runs.len() / 2], runs[runs.len() - 1]);
        format!("{middle:.1} ({low:.1}-{high:.1})")
    };
    for (place, terrain) in [("cave", &cave), ("field", &field)] {
        for walking in [false, true] {
            for sounds in [0, 1, 8, 32] {
                let runs: Vec<_> = (0..RUNS).map(|_| play(terrain, sounds, walking)).collect();
                let column = |index: usize| show(runs.iter().map(|run| run[index]).collect());
                let name = format!(
                    "{place} {} {sounds}",
                    if walking { "walking" } else { "still" }
                );
                println!(
                    "{name:<26}{:>20}{:>20}{:>22}{:>22}{:>20}{:>22}",
                    column(0),
                    column(1),
                    column(2),
                    column(3),
                    column(4),
                    column(5)
                );
            }
        }
    }
    println!(
        "32 sealed sounds at once: {}",
        show((0..21).map(|_| burst(&cave)).collect())
    );
}
