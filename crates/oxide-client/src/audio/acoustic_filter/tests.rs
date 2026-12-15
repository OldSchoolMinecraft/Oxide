use super::*;
use rodio::buffer::SamplesBuffer;

const RATE: u32 = 44100;

/// A stereo tone of `hz` for `seconds`, the same in both channels.
fn tone(hz: f32, seconds: f32) -> SamplesBuffer {
    let frames = (seconds * RATE as f32) as usize;
    let samples = (0..frames)
        .flat_map(|frame| {
            let sample = (std::f32::consts::TAU * hz * frame as f32 / RATE as f32).sin() * 0.5;
            [sample, sample]
        })
        .collect::<Vec<_>>();
    SamplesBuffer::new(2, RATE, samples)
}

fn set(gain: f32, cutoff: f32, wet: f32, decay: f32) -> Shared {
    let controls = controls();
    controls.set(gain, cutoff, wet, decay);
    controls
}

/// How loud the samples are: the root of their mean square.
fn level(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

#[test]
fn an_untouched_sound_comes_out_as_it_went_in() {
    // Noise of a kind, different in each channel.
    let mut state = 173_u32;
    let samples = (0..4000)
        .map(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / (1 << 23) as f32 - 1.
        })
        .collect::<Vec<_>>();
    let controls = controls();
    controls.clear();
    let filtered = Filtered::new(SamplesBuffer::new(2, RATE, samples.clone()), controls, 1.);
    assert_eq!((filtered.channels(), filtered.sample_rate()), (2, RATE));
    let out = filtered.collect::<Vec<_>>();
    // Nothing rings on after it, either.
    assert_eq!(out.len(), samples.len());
    for (index, (a, b)) in out.iter().zip(&samples).enumerate() {
        assert!((a - b).abs() < 1e-6, "sample {index}: {a} != {b}");
    }
}

#[test]
fn a_sound_waits_to_be_told_how_it_is_heard() {
    let source = || SamplesBuffer::new(2, RATE, vec![0.5; 2000]);
    // Told before it starts, it starts at once, and as it is heard: half as loud from the
    // first sample, not easing down to it.
    let out = Filtered::new(source(), set(0.5, OPEN, 0., 0.1), 1.).collect::<Vec<_>>();
    assert_eq!(out.len(), 2000);
    assert!(out.iter().all(|sample| (sample - 0.25).abs() < 1e-6));
    // Told nothing, it is silent for a moment and then plays as it is, all of it.
    let waited = (PATIENCE * RATE as f32) as usize * 2;
    let out = Filtered::new(source(), controls(), 1.).collect::<Vec<_>>();
    assert_eq!(out.len(), waited + 2000);
    assert!(out[..waited].iter().all(|sample| *sample == 0.));
    assert!(
        out[waited..]
            .iter()
            .all(|sample| (sample - 0.5).abs() < 1e-6)
    );
    // Told while it waits, it starts then.
    let controls = controls();
    let mut filtered = Filtered::new(source(), controls.clone(), 1.);
    assert_eq!(filtered.by_ref().take(200).sum::<f32>(), 0.);
    controls.set(1., OPEN, 0., 0.1);
    let out = filtered.collect::<Vec<_>>();
    assert_eq!(out.len(), 2000);
    assert!(out.iter().all(|sample| (sample - 0.5).abs() < 1e-6));
}

#[test]
fn muffling_takes_the_highs_and_leaves_the_lows() {
    let heard = |hz: f32, cutoff: f32| {
        let out = Filtered::new(tone(hz, 0.5), set(1., cutoff, 0., 0.1), 1.).collect::<Vec<_>>();
        // Past the start, where the filter is settling.
        level(&out[out.len() / 2..]) / level(&tone(hz, 0.5).collect::<Vec<_>>())
    };
    // A corner at 500 Hz: a low hum is all but whole, a hiss is all but gone.
    assert!(heard(60., 500.) > 0.95, "{}", heard(60., 500.));
    assert!(heard(8000., 500.) < 0.02, "{}", heard(8000., 500.));
    // Duller by degrees as the corner comes down.
    assert!(heard(4000., 8000.) > heard(4000., 2000.));
    assert!(heard(4000., 2000.) > heard(4000., 500.));
    // An open corner is no filter.
    assert!((heard(8000., OPEN) - 1.).abs() < 1e-4);
}

#[test]
fn a_change_is_eased_in() {
    // Loud, then told to be silent: it gets there, by way of everything between.
    let controls = set(1., OPEN, 0., 0.1);
    let mut filtered = Filtered::new(
        SamplesBuffer::new(2, RATE, vec![0.5; RATE as usize]),
        controls.clone(),
        1.,
    );
    assert!(
        filtered
            .by_ref()
            .take(2000)
            .all(|sample| (sample - 0.5).abs() < 1e-6)
    );
    controls.set(0., OPEN, 0., 0.1);
    let out = filtered.collect::<Vec<_>>();
    assert!(out.windows(2).all(|pair| pair[1] <= pair[0] + 1e-6));
    assert!(out.windows(2).all(|pair| pair[0] - pair[1] < 0.01));
    assert!(out[0] > 0.45 && *out.last().unwrap() < 1e-3);
}

#[test]
fn a_room_rings_on_and_dies_away() {
    // A click, in a room that takes a second to fall silent.
    let mut click = vec![0.; 400];
    click[..40].fill(0.8);
    let decay = 1.;
    let out = Filtered::new(
        SamplesBuffer::new(2, RATE, click.clone()),
        set(1., OPEN, 0.3, decay),
        1.,
    )
    .collect::<Vec<_>>();
    assert!(
        out.iter()
            .all(|sample| sample.is_finite() && sample.abs() < 1.5)
    );
    // The click itself is there, and the room's answer goes on for as long as it rings.
    assert_eq!(out[0], 0.8);
    let tail = &out[click.len()..];
    assert_eq!(tail.len(), (decay * RATE as f32) as usize * 2);
    // Falling by 60 dB over that time: loud at first, 30 dB down by half way, give or take.
    let part = |from: f32, to: f32| {
        level(&tail[(tail.len() as f32 * from) as usize..(tail.len() as f32 * to) as usize])
    };
    let (start, middle, end) = (part(0.05, 0.15), part(0.45, 0.55), part(0.9, 1.));
    assert!(start > 0.001, "{start}");
    let fallen = 20. * (start / middle).log10();
    assert!((15. ..45.).contains(&fallen), "{fallen} dB by half way");
    assert!(end < middle && end < start * 0.02, "{start} {middle} {end}");
    // The two channels ring differently: it is all around, not at a point.
    let (left, right): (Vec<f32>, Vec<f32>) = tail[..8000]
        .chunks_exact(2)
        .map(|frame| (frame[0], frame[1]))
        .unzip();
    assert!(left.iter().zip(&right).any(|(a, b)| (a - b).abs() > 1e-4));
    // A longer ringing lasts longer; a dead room adds nothing.
    let lasts = |wet: f32, decay: f32| {
        Filtered::new(
            SamplesBuffer::new(2, RATE, click.clone()),
            set(1., OPEN, wet, decay),
            1.,
        )
        .count()
    };
    assert!(lasts(0.3, 2.) > out.len());
    assert_eq!(lasts(0., 2.), click.len());
    // However long it is told to ring, it ends.
    assert!(lasts(1., 1000.) <= click.len() + (LONGEST_TAIL * RATE as f32) as usize * 2);
}

#[test]
fn a_long_loud_sound_in_the_most_ringing_room_stays_in_bounds() {
    // The worst there is: as loud a ringing as can be asked for, for as long.
    for hz in [55., 440., 3000.] {
        let out = Filtered::new(tone(hz, 3.), set(1., OPEN, 0.4, 3.5), 1.5).collect::<Vec<_>>();
        let peak = out
            .iter()
            .fold(0_f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak.is_finite() && peak < 1.5, "{hz} Hz: {peak}");
    }
}

#[test]
fn a_small_room_answers_sooner_than_a_large_one() {
    // The first of the ringing to come back after a click, by the size of the space.
    let first = |size: f32| {
        let mut click = vec![0.; 20000];
        click[..2].fill(1.);
        Filtered::new(
            SamplesBuffer::new(2, RATE, click),
            set(1., OPEN, 1., 1.),
            size,
        )
        .skip(2)
        .position(|sample| sample.abs() > 1e-4)
        .unwrap()
    };
    assert!(first(0.2) < first(1.) && first(1.) < first(1.5));
}

#[test]
fn a_source_that_is_not_stereo_is_left_alone() {
    let samples = vec![0.25, -0.5, 0.75, 1.];
    let filtered = Filtered::new(
        SamplesBuffer::new(1, RATE, samples.clone()),
        set(0.1, 300., 1., 3.),
        1.,
    );
    assert_eq!(filtered.channels(), 1);
    assert_eq!(filtered.collect::<Vec<_>>(), samples);
}
