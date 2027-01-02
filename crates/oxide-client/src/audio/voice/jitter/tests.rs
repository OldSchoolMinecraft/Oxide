use super::*;
use crate::voice::codec::Encoder;

/// A second of a 220 Hz tone, coded into 50 packets as a speaker's client would.
fn packets() -> Vec<Vec<u8>> {
    let mut encoder = Encoder::new(24_000).unwrap();
    (0..50)
        .map(|n| {
            let mut frame = [0.; FRAME];
            for (i, s) in frame.iter_mut().enumerate() {
                let t = (n * FRAME + i) as f32 / 48_000.;
                *s = 0.3 * (t * 220. * std::f32::consts::TAU).sin();
            }
            encoder.encode(&frame).unwrap().to_vec()
        })
        .collect()
}

const FRAME_TIME: Duration = Duration::from_millis(20);

/// Plays `count` frames, one every 20 ms from `start`; how many had audio.
fn play(jitter: &mut Jitter, start: Instant, count: usize) -> usize {
    let mut out = [0.; FRAME];
    (0..count)
        .filter(|&i| jitter.pull(&mut out, start + FRAME_TIME * i as u32))
        .count()
}

#[test]
fn a_steady_voice_plays_through_in_order() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    let mut out = [0.; FRAME];
    assert!(!jitter.pull(&mut out, start), "nothing yet");
    for (seq, packet) in packets.iter().enumerate() {
        let now = start + FRAME_TIME * seq as u32;
        jitter.push(seq as u16, seq == packets.len() - 1, packet, now);
        jitter.pull(&mut out, now);
    }
    // The rest drains, and then it is quiet again.
    play(&mut jitter, start + FRAME_TIME * 50, 10);
    assert_eq!(jitter.stats.played, 50);
    assert_eq!(jitter.stats.concealed + jitter.stats.recovered, 0);
    assert_eq!(jitter.target(), MIN_TARGET, "a steady link holds the least");
    assert!(!jitter.busy());
    assert!(!jitter.pull(&mut out, start + FRAME_TIME * 70));
}

#[test]
fn a_burst_waits_for_the_target_then_plays_and_lights_the_indicator() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    let mut out = [0.; FRAME];
    jitter.push(0, false, &packets[0], start);
    assert!(
        !jitter.pull(&mut out, start),
        "one frame is not enough to start on"
    );
    jitter.push(1, false, &packets[1], start + FRAME_TIME);
    assert!(jitter.pull(&mut out, start + FRAME_TIME), "two are");
    // Opus takes a frame or two to come up to level; by the third the tone is there.
    jitter.push(2, false, &packets[2], start + FRAME_TIME * 2);
    jitter.pull(&mut out, start + FRAME_TIME * 2);
    assert!(jitter.speaking(start + FRAME_TIME * 2));
    assert!(jitter.level_db() > -30.);
    assert!(!jitter.speaking(start + FRAME_TIME * 2 + Duration::from_secs(1)));
}

#[test]
fn a_short_burst_with_its_end_plays_at_once() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    jitter.push(7, true, &packets[0], start);
    let mut out = [0.; FRAME];
    assert!(jitter.pull(&mut out, start));
    assert!(
        !jitter.pull(&mut out, start + FRAME_TIME),
        "it was the last"
    );
    assert!(!jitter.busy());
}

#[test]
fn a_burst_whose_end_was_lost_still_plays_and_stops() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    jitter.push(0, false, &packets[0], start);
    let mut out = [0.; FRAME];
    assert!(!jitter.pull(&mut out, start));
    // Nothing more comes: after a moment it plays what it has.
    assert!(jitter.pull(&mut out, start + Duration::from_millis(100)));
    // Then conceals a little, and gives up.
    assert!(play(&mut jitter, start + Duration::from_millis(120), 20) <= 5);
    assert!(!jitter.busy());
}

#[test]
fn lost_frames_are_rebuilt_or_concealed() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    let mut out = [0.; FRAME];
    #[allow(clippy::needless_range_loop)] // the sequence number is the point
    for seq in 0..20_usize {
        let now = start + FRAME_TIME * seq as u32;
        // The server dropped 5, and 10 and 11.
        if ![5, 10, 11].contains(&seq) {
            jitter.push(seq as u16, seq == 19, &packets[seq], now);
        }
        jitter.pull(&mut out, now);
    }
    play(&mut jitter, start + FRAME_TIME * 20, 10);
    assert!(!jitter.busy());
    assert_eq!(jitter.stats.played, 17, "every packet that came was played");
    // Each lost frame was filled: 5 and 11 from the copy the packet after carries (10's next,
    // 11, was lost too, so 10 was guessed at).
    assert_eq!(jitter.stats.recovered + jitter.stats.concealed, 3);
    assert!(jitter.stats.recovered >= 1);
}

#[test]
fn late_and_repeated_frames_are_dropped() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    let mut out = [0.; FRAME];
    for seq in 0..4_u16 {
        jitter.push(seq, false, &packets[usize::from(seq)], start);
    }
    play(&mut jitter, start, 3);
    jitter.push(1, false, &packets[1], start);
    jitter.push(3, false, &packets[3], start);
    assert_eq!(jitter.stats.late, 2);
    assert!(jitter.pull(&mut out, start + FRAME_TIME * 3));
    assert_eq!(jitter.stats.played, 4);
}

/// Datagrams may overtake one another: frames play by their number, not as they came.
#[test]
fn frames_that_come_out_of_order_play_in_order() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    for seq in [0_u16, 2, 1, 4, 3] {
        jitter.push(seq, seq == 4, &packets[usize::from(seq)], start);
    }
    play(&mut jitter, start, 10);
    assert_eq!(jitter.stats.played, 5);
    assert_eq!(
        jitter.stats.late + jitter.stats.concealed + jitter.stats.recovered,
        0
    );
}

#[test]
fn sequence_numbers_wrap() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    let mut out = [0.; FRAME];
    for (i, seq) in [65534_u16, 65535, 0, 1, 2].into_iter().enumerate() {
        let now = start + FRAME_TIME * i as u32;
        jitter.push(seq, seq == 2, &packets[i], now);
        jitter.pull(&mut out, now);
    }
    play(&mut jitter, start + FRAME_TIME * 5, 5);
    assert_eq!(jitter.stats.played, 5);
    assert_eq!(jitter.stats.late + jitter.stats.concealed, 0);
}

#[test]
fn a_ragged_link_holds_more() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    let mut out = [0.; FRAME];
    // Packets in pairs every 40 ms, then threes every 60: arrival swings by 20 to 40 ms.
    let mut at = Duration::ZERO;
    #[allow(clippy::needless_range_loop)]
    for seq in 0..48_usize {
        if seq % 3 == 0 {
            at += FRAME_TIME * 3;
        }
        jitter.push(seq as u16, false, &packets[seq], start + at);
        jitter.pull(&mut out, start + FRAME_TIME * seq as u32);
    }
    assert!(jitter.target() > MIN_TARGET, "target {}", jitter.target());
    assert!(jitter.target() <= MAX_TARGET);
}

#[test]
fn a_pile_up_after_a_stall_is_caught_up() {
    let packets = packets();
    let mut jitter = Jitter::new().unwrap();
    let start = Instant::now();
    // Half a second arrives at once after a stall: no more than the buffer is kept.
    for seq in 0..40_u16 {
        jitter.push(seq, false, &packets[usize::from(seq)], start);
    }
    assert_eq!(jitter.stats.skipped, 40 - MAX_BUFFER as u64);
    // Playing it catches up: frames are skipped until what waits is near the target again.
    play(&mut jitter, start, 10);
    assert!(jitter.stats.skipped > 40 - MAX_BUFFER as u64);
    assert!(jitter.packets.len() <= jitter.target() + 4);
}

/// A network that numbers nothing: a pause between bursts, and packets lost inside one, cost no
/// more than themselves.
#[test]
fn unnumbered_packets_are_never_late() {
    let mut encoder = crate::voice::codec::Encoder::new(24_000).unwrap();
    let opus = encoder.encode(&[0.1; FRAME]).unwrap().to_vec();
    let mut jitter = Jitter::new().unwrap();
    let mut out = [0.; FRAME];
    let frame = Duration::from_millis(20);
    let mut now = Instant::now();
    let mut sent = 0;
    for burst in 0..3 {
        for index in 0..50 {
            // One in ten is lost.
            if index % 10 != 5 {
                jitter.push_unnumbered(&opus, now);
                sent += 1;
            }
            jitter.pull(&mut out, now);
            now += frame;
        }
        assert!(jitter.target() <= 4, "burst {burst}: {}", jitter.target());
        // Silence: what is held plays out, and the speaker goes quiet.
        for _ in 0..200 {
            jitter.pull(&mut out, now);
            now += frame;
        }
        assert!(!jitter.busy());
    }
    assert_eq!((jitter.stats.late, jitter.stats.skipped), (0, 0));
    assert_eq!(jitter.stats.played, sent);
}
