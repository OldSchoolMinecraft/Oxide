use super::*;

#[test]
fn summary_percentiles_and_lows() {
    // 990 frames of 5 ms and 10 of 50 ms, as the F3 meter's test.
    let frames: Vec<f32> = (0..1000)
        .map(|i| if i % 100 == 0 { 50. } else { 5. })
        .collect();
    let s = Summary::of(&frames);
    assert_eq!(s.frames, 1000);
    assert!((s.duration_s - 5.45).abs() < 1e-9);
    assert!((s.avg_fps - 1000. / 5.45).abs() < 1e-9);
    assert_eq!(
        (s.p50_ms, s.p99_ms, s.p99_9_ms, s.max_ms),
        (5., 5., 50., 50.)
    );
    assert!((s.low_1_fps - 20.).abs() < 1e-9);
    assert!((s.low_0_1_fps - 20.).abs() < 1e-9);
    assert_eq!(s.stutters, 10);
    assert!((s.stutter_time_share - 500. / 5450.).abs() < 1e-9);
    assert_eq!(Summary::of(&[]), Summary::default());
    let one = Summary::of(&[4.]);
    assert_eq!((one.p50_ms, one.p99_9_ms, one.low_0_1_fps), (4., 4., 250.));
}

#[test]
fn spread_is_coefficient_of_variation() {
    let (mean, sd, cv) = spread(&[100., 110., 90.]);
    assert!((mean - 100.).abs() < 1e-12);
    assert!((sd - 10.).abs() < 1e-12);
    assert!((cv - 0.1).abs() < 1e-12);
    assert_eq!(spread(&[5.]), (5., 0., 0.));
}

#[test]
fn utc_timestamps_are_rfc3339() {
    assert_eq!(utc(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    let t = UNIX_EPOCH + Duration::from_millis(1_795_000_000_123);
    assert_eq!(utc(t), "2026-11-18T11:06:40.123Z");
    let leap = UNIX_EPOCH + Duration::from_secs(951_782_400);
    assert_eq!(utc(leap), "2000-02-29T00:00:00.000Z");
}

#[test]
fn path_turns_once_and_looks_down() {
    let start = path_direction(Duration::ZERO);
    let end = path_direction(PASS);
    assert!((start - end).length() < 1e-5);
    for i in 0..200 {
        let d = path_direction(PASS.mul_f64(f64::from(i) / 200.));
        assert!((d.length() - 1.).abs() < 1e-5);
        let pitch = d.y.asin().to_degrees();
        assert!((-22.01..=-1.99).contains(&pitch), "{pitch}");
    }
    let quarter = path_direction(PASS / 4);
    assert!(quarter.z > 0.9 && quarter.x.abs() < 1e-3);
}

#[test]
fn settings_ignore_saved_options() {
    let s = settings(None);
    assert!(!s.vsync && s.frame_limit == 0 && s.volumes == [0; 9]);
    assert_eq!(s.difficulty, DIFFICULTY);
    let d = Settings::default();
    assert_eq!(
        (
            s.render_distance,
            s.fancy,
            s.smooth_lighting,
            s.render_scale
        ),
        (
            d.render_distance,
            d.fancy,
            d.smooth_lighting,
            d.render_scale
        )
    );
}

fn progress(chunks: usize, pending: usize) -> Progress {
    Progress {
        in_game: true,
        eye: DVec3::new(10., 70., -4.),
        chunks,
        stream_pending: pending,
        ..Default::default()
    }
}

#[test]
fn phases_measure_identical_passes() {
    let dir = std::env::temp_dir().join(format!("oxide-bench-test-{}", std::process::id()));
    let mut b = Benchmark::new(dir.join("out.json"), false).unwrap();
    let t0 = Instant::now();
    assert_eq!(b.update(t0, Progress::default()), None);
    // Entering the game fixes the camera above the eyes, facing the path's start.
    let pose = b.update(t0, progress(100, 5)).unwrap();
    assert_eq!(pose.position, DVec3::new(10., 82., -4.));
    assert_eq!(pose.direction, path_direction(Duration::ZERO));
    // Meshing still busy, then the chunk count changing, restart the quiet timer.
    b.update(t0 + Duration::from_secs(5), progress(100, 20));
    b.update(t0 + Duration::from_secs(6), progress(100, 0));
    b.update(t0 + Duration::from_secs(8), progress(101, 0));
    b.update(t0 + Duration::from_secs(10), progress(101, 0));
    assert!(matches!(b.phase, Phase::Settling { .. }));
    let warm = t0 + Duration::from_secs(15);
    b.update(warm, progress(101, 0));
    assert_eq!(b.phase, Phase::Warmup);
    assert!(!b.settle_timed_out);
    // Warmup frames are not recorded.
    b.frame(0.01, &FrameStats::default(), 1.);
    let mut t = warm + WARMUP;
    b.update(t, progress(101, 0));
    for pass in 0..PASSES {
        assert_eq!(b.phase, Phase::Measuring(pass));
        for _ in 0..10 {
            b.frame(0.004, &FrameStats::default(), 1.);
        }
        t += PASS;
        b.update(t, progress(101, 0));
    }
    assert!(b.finished());
    assert_eq!(b.passes.len(), PASSES);
    assert!(
        b.passes
            .iter()
            .all(|p| p.frames_ms.len() == 10 && p.ended.is_some())
    );
    assert!((b.passes[1].wall_s() - PASS.as_secs_f64()).abs() < 1e-9);
    std::fs::remove_dir_all(b.root()).ok();
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn unsettled_world_times_out() {
    let dir = std::env::temp_dir().join(format!("oxide-bench-timeout-{}", std::process::id()));
    let mut b = Benchmark::new(dir.join("out.json"), false).unwrap();
    let t0 = Instant::now();
    b.update(t0, progress(10, 20));
    b.update(
        t0 + SETTLE_TIMEOUT + Duration::from_secs(1),
        progress(10, 20),
    );
    assert_eq!(b.phase, Phase::Warmup);
    assert!(b.settle_timed_out);
    std::fs::remove_dir_all(b.root()).ok();
    std::fs::remove_dir_all(dir).ok();
}
