use super::*;
#[test]
fn csv_columns_stay_aligned() -> std::io::Result<()> {
    let path = std::env::temp_dir().join(format!("oxide-frame-log-{}.csv", std::process::id()));
    let mut log = FrameLog::create(&path)?;
    let stats = FrameStats {
        entities: 4096,
        visible_entities: 1,
        cloud_mesh_upload_bytes: 88064,
        scene_encode_ms: 0.25,
        queue_submit_ms: 0.5,
        present_ms: 12.,
        stream: crate::chunk_stream::StreamStats {
            latency_ms: 12.5,
            ..Default::default()
        },
        ..Default::default()
    };
    log.record(16., 12., 1., stats, glam::Vec3::ZERO, None)?;
    drop(log);
    let csv = std::fs::read_to_string(&path)?;
    std::fs::remove_file(path)?;
    let mut lines = csv.lines();
    let keys: Vec<_> = lines.next().unwrap().split(',').collect();
    let values: Vec<_> = lines.next().unwrap().split(',').collect();
    assert_eq!(keys.len(), values.len());
    let cell = |key| values[keys.iter().position(|&k| k == key).unwrap()];
    assert_eq!(cell("entities"), "4096");
    assert_eq!(cell("chunk_latency_ms"), "12.500");
    assert_eq!(cell("cloud_mesh_upload_bytes"), "88064");
    assert_eq!(cell("scene_encode_ms"), "0.250");
    assert_eq!(cell("queue_submit_ms"), "0.500");
    assert_eq!(cell("present_ms"), "12.000");
    #[cfg(target_os = "linux")]
    assert!(cell("rss_bytes").parse::<u64>().unwrap() > 0);
    Ok(())
}
#[test]
fn counter_reports_percentiles() {
    let mut meter = FrameMeter::default();
    for _ in 0..60 {
        meter.observe(1. / 60.);
    }
    assert!((meter.fps - 60.).abs() < 1e-6);
    // 990 smooth frames and 10 spikes: the 1% low is the spikes' rate.
    let mut meter = FrameMeter::default();
    for i in 0..1000 {
        meter.observe(if i % 100 == 0 { 0.050 } else { 0.005 });
    }
    let s = meter.summary();
    assert_eq!(s.frames, 1000);
    assert!((s.median_ms - 5.).abs() < 1e-4);
    assert!((s.min_ms - 5.).abs() < 1e-4);
    assert!((s.max_ms - 50.).abs() < 1e-4);
    assert!((s.p99_ms - 5.).abs() < 1e-4);
    assert!((s.low_1_fps - 20.).abs() < 1e-3);
    assert!((s.avg_ms - 5.45).abs() < 1e-4);
}
#[test]
fn window_keeps_last_ten_seconds() {
    let mut meter = FrameMeter::default();
    for _ in 0..20 {
        meter.observe(1.);
    }
    for _ in 0..999 {
        meter.observe(0.001);
    }
    let s = meter.summary();
    assert!(s.window_s <= WINDOW_MS / 1000. + 1e-6);
    assert_eq!(s.frames, 1008);
    assert!((s.max_ms - 1000.).abs() < 1e-3);
}
