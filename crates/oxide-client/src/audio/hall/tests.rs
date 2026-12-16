use super::*;
use rodio::buffer::SamplesBuffer;

const RATE: u32 = 48_000;

fn space(decay: f32) -> Space {
    Space {
        decay: [decay; BANDS],
        tone: [1.; BANDS],
        ..Space::default()
    }
}

/// Frames out of a mixer in which `samples` are sent into a hall, which `change` may be
/// made to each 10 ms.
fn ring(
    samples: Vec<f32>,
    space: &Space,
    echo: &Echo,
    seconds: f32,
    mut change: impl FnMut(usize, &Hall, &Echoes),
) -> Vec<[f32; 2]> {
    let (hall, ringing) = Hall::new(RATE);
    hall.set(space);
    let echoes = Echoes::new();
    echoes.set(echo);
    let (mixer, mut output) = rodio::mixer::mixer(2, RATE);
    mixer.add(ringing);
    let sound = SamplesBuffer::new(2, RATE, samples);
    mixer.add(Send::new(sound, hall.clone(), echoes.clone()));
    (0..(seconds * 100.) as usize)
        .flat_map(|turn| {
            change(turn, &hall, &echoes);
            (0..RATE / 100)
                .map(|_| [output.next().unwrap(), output.next().unwrap()])
                .collect::<Vec<_>>()
        })
        .collect()
}

fn click() -> Vec<f32> {
    let mut samples = vec![0.; 4800];
    samples[..2].fill(1.);
    samples
}

fn tone(hz: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * RATE as f32) as usize)
        .flat_map(|frame| {
            [(std::f32::consts::TAU * hz * frame as f32 / RATE as f32).sin() * 0.5; 2]
        })
        .collect()
}

#[test]
fn what_has_no_echoes_comes_out_as_it_went_in() {
    let samples = tone(440., 0.2);
    let out = ring(
        samples.clone(),
        &space(2.),
        &Echo::default(),
        0.5,
        |_, _, _| {},
    );
    let expected = samples
        .as_chunks::<2>()
        .0
        .iter()
        .chain(std::iter::repeat(&[0.; 2]));
    for (out, expected) in out.iter().zip(expected) {
        assert_eq!(out, expected);
    }
}

#[test]
fn echoes_come_when_and_as_loud_as_they_are_to() {
    let mut echo = Echo::default();
    echo.taps[0] = (0.02, 1.);
    let out = ring(click(), &space(1.), &echo, 0.3, |_, _, _| {});
    assert_eq!(out[0], [1.; 2]);
    let heard = |out: &[[f32; 2]]| out.iter().flatten().map(|s| s * s).sum::<f32>() / 2.;
    // Nothing before its time, and then what was asked for.
    assert!(heard(&out[1..955]) < 1e-12);
    let level = (heard(&out[955..1100]).sqrt() / LOUDNESS - 1.).abs();
    assert!(level < 0.1, "{level}");
    assert!(heard(&out[2000..]) < 1e-9);
}

#[test]
fn it_rings_for_as_long_as_the_place_does_and_then_is_still() {
    for decay in [0.3_f32, 1., 3.] {
        let echo = Echo {
            ringing: (0.02, 1.),
            ..Echo::default()
        };
        let out = ring(click(), &space(decay), &echo, decay * 2. + 1., |_, _, _| {});
        let level = |at: f32| {
            let from = (at * RATE as f32) as usize;
            let part = &out[from..from + (0.1 * decay * RATE as f32) as usize];
            10. * (part.iter().flatten().map(|s| s * s).sum::<f32>()).log10()
        };
        // 60 dB over the whole of it, so 30 over half.
        let fell = level(0.1 * decay + 0.03) - level(0.6 * decay + 0.03);
        assert!((fell - 30.).abs() < 3., "{decay}: {fell} dB");
        // It falls silent altogether, and stops working.
        assert!(out[out.len() - 100..].iter().flatten().all(|s| *s == 0.));
    }
}

/// The player's strengths turn the echoes and the ringing each by itself, also while they
/// play, and the length stretches the ringing without making its start any quieter.
#[test]
fn the_player_has_it_as_strong_and_as_long_as_they_like() {
    let echo = Echo {
        taps: std::array::from_fn(|tap| (0.005 + 0.001 * tap as f32, 0.3)),
        ringing: (0.06, 0.5),
    };
    // The loudness of the echoes, of the ringing's start, and of it half a second on.
    let heard = |tuning: Tuning| {
        let out = ring(click(), &space(1.), &echo, 2., |turn, hall, _| {
            if turn == 0 {
                hall.tune(&tuning);
            }
        });
        [(0.004, 0.05), (0.06, 0.16), (0.56, 0.66)].map(|(from, to)| {
            let [from, to] = [from, to].map(|at| (at * RATE as f32) as usize);
            let part = out[from..to].iter().flatten();
            part.map(|s| s * s).sum::<f32>().sqrt()
        })
    };
    let near = |a: f32, b: f32| assert!((a / b - 1.).abs() < 0.12, "{a} for {b}");
    let plain = Tuning::default();
    let [echoes, start, later] = heard(plain);
    let [a, b, c] = heard(Tuning {
        echoes: 4.,
        ..plain
    });
    near(a, 4. * echoes);
    near(b, start);
    near(c, later);
    let [a, b, c] = heard(Tuning {
        reverb: 3.,
        ..plain
    });
    near(a, echoes);
    near(b, 3. * start);
    near(c, 3. * later);
    let [a, b, _] = heard(Tuning {
        echoes: 0.,
        reverb: 0.,
        ..plain
    });
    assert!(a < 1e-6 && b < 1e-6);
    // 60 dB over two seconds and not over one: half a second on it is 15 dB louder.
    let [a, b, c] = heard(Tuning {
        length: 2.,
        ..plain
    });
    near(a, echoes);
    assert!((0.9..1.4).contains(&(b / start)), "{b} {start}");
    assert!((4.5..8.).contains(&(c / later)), "{c} {later}");
}

#[test]
fn the_strongest_ringing_does_not_clip_by_itself() {
    let loud = Echo {
        taps: std::array::from_fn(|tap| (0.005 * (tap + 1) as f32, 1.5)),
        ringing: (0.045, 3.),
    };
    let out = ring(tone(440., 2.), &space(6.), &loud, 3., |turn, hall, _| {
        if turn == 0 {
            hall.tune(&Tuning {
                echoes: 4.,
                reverb: 4.,
                length: 3.,
                muffling: 1.,
            });
        }
    });
    // The sound itself is half.
    assert!(out.iter().flatten().all(|s| s.abs() <= 1.5));
    assert_eq!(bounded(0.5), 0.5);
    assert!(bounded(-9.) > -1. && bounded(-9.) < -0.9);
}

#[test]
fn the_loudest_ringing_stays_in_bounds() {
    let loud = Echo {
        taps: std::array::from_fn(|tap| (0.005 * (tap + 1) as f32, 1.5)),
        ringing: (0.045, 3.),
    };
    for hz in [55., 440., 3000.] {
        let out = ring(tone(hz, 3.), &space(6.), &loud, 4., |_, _, _| {});
        let peak = out
            .iter()
            .flatten()
            .fold(0_f32, |peak, s| peak.max(s.abs()));
        assert!(peak < 1.5, "{hz} Hz: {peak}");
    }
}

#[test]
fn a_change_of_place_does_not_click() {
    // A low hum, from a small dead room to a great loud one and back ten times a second.
    let [small, large] = [(0.004, 0.2, 0.1), (0.04, 1.2, 4.)].map(|(when, loud, decay)| {
        let echo = Echo {
            taps: std::array::from_fn(|tap| (when * (tap + 1) as f32 / 2., loud)),
            ringing: (when * 3., loud),
        };
        (echo, space(decay))
    });
    let out = ring(
        tone(110., 2.),
        &small.1,
        &small.0,
        2.,
        |turn, hall, echoes| {
            if turn % 10 == 0 {
                let (echo, space) = if turn % 20 == 0 { &small } else { &large };
                hall.set(space);
                echoes.set(echo);
            }
        },
    );
    // The hum itself goes by at most 0.0072 from one frame to the next.
    for pair in out[..out.len() - 4800].windows(2) {
        for ear in 0..2 {
            let step = (pair[1][ear] - pair[0][ear]).abs();
            assert!(step < 0.02, "{step}");
        }
    }
}

/// From a place that rings loud and long into the open and back: the ringing goes and comes
/// by degrees, as music playing on has it be heard.
#[test]
fn a_place_gives_way_to_another_by_degrees() {
    let cave = Echo {
        taps: std::array::from_fn(|tap| (0.01 + 0.004 * tap as f32, 2.)),
        ringing: (0.04, 4.),
    };
    let (rings, open) = (space(2.5), space(0.05));
    let samples = tone(440., 14.);
    let out = ring(samples.clone(), &rings, &cave, 14., |turn, hall, echoes| {
        if turn == 400 {
            hall.set(&open);
            echoes.set(&Echo::default());
        } else if turn == 900 {
            hall.set(&rings);
            echoes.set(&cave);
        }
    });
    // What was added to the sound, in each tenth of a second.
    let levels: Vec<f32> = (out.as_flattened().chunks(9600))
        .zip(samples.chunks(9600))
        .map(|(out, dry)| {
            let added = out.iter().zip(dry).map(|(out, dry)| (out - dry).powi(2));
            (added.sum::<f32>() / 9600.).sqrt()
        })
        .collect();
    let full = levels[38];
    assert!(full > 0.02, "{full}");
    for (index, pair) in levels.windows(2).enumerate().skip(30) {
        let step = (pair[1] - pair[0]).abs() / full;
        assert!(step < 0.15, "{step} at {index}");
    }
    // Still there a little later, gone in the end, and back as it was.
    assert!(levels[43] > 0.4 * full, "{} {full}", levels[43]);
    assert!(levels[65] < 0.05 * full, "{} {full}", levels[65]);
    assert!(levels[88] < 0.001 * full, "{} {full}", levels[88]);
    assert!((levels[138] / full - 1.).abs() < 0.15, "{}", levels[138]);
}

#[test]
fn sounds_ring_in_one_hall_as_they_would_each_alone() {
    let echo = Echo {
        taps: [(0.01, 0.4); TAPS],
        ringing: (0.03, 0.8),
    };
    let alone = ring(click(), &space(0.5), &echo, 0.5, |_, _, _| {});
    let (hall, ringing) = Hall::new(RATE);
    hall.set(&space(0.5));
    let (mixer, output) = rodio::mixer::mixer(2, RATE);
    mixer.add(ringing);
    for _ in 0..3 {
        let echoes = Echoes::new();
        echoes.set(&echo);
        let sound = SamplesBuffer::new(2, RATE, click());
        mixer.add(Send::new(sound, hall.clone(), echoes));
    }
    let together: Vec<f32> = output.take(alone.len() * 2).collect();
    for (one, three) in alone.iter().flatten().zip(&together) {
        assert!((3. * one - three).abs() < 1e-4, "{one} {three}");
    }
}
