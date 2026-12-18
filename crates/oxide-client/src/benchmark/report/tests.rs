use super::*;
use crate::renderer::FrameStats;
use std::time::Duration;

#[test]
fn record_flags_short_and_debug_runs() {
    let dir = std::env::temp_dir().join(format!("oxide-bench-report-{}", std::process::id()));
    let mut b = Benchmark::new(dir.join("record.json"), true).unwrap();
    let t0 = Instant::now();
    let p = super::super::Progress {
        in_game: true,
        chunks: 9,
        ..Default::default()
    };
    b.update(t0, p);
    b.update(t0 + Duration::from_secs(4), p);
    b.update(t0 + Duration::from_secs(9), p);
    let mut t = t0 + Duration::from_secs(9) + super::super::WARMUP;
    b.update(t, p);
    for _ in 0..PASSES {
        for _ in 0..50 {
            b.frame(0.005, &FrameStats::default(), 0.5);
        }
        t += super::super::PASS;
        b.update(t, p);
    }
    let env = Environment {
        adapter: None,
        surface: Some(((WIDTH, HEIGHT), wgpu::PresentMode::Fifo, 1)),
        scale_factor: Some(1.),
        refresh_millihertz: Some(60_000),
        monitor: None,
        textures: "embedded".into(),
        mesh_workers: Some(2),
        settings: super::super::settings(None),
        gpu_allocated: None,
        backend_override: false,
    };
    let root = b.root().to_owned();
    let output = dir.join("record.json");
    let valid = b.finish(t, &env).unwrap();
    let record: Value = serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(root).ok();
    assert!(!valid);
    assert_eq!(record["schema"], SCHEMA);
    assert_eq!(record["schema_version"], SCHEMA_VERSION);
    assert_eq!(record["validity"]["status"], "invalid");
    let codes: Vec<&str> = record["validity"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"insufficient_frames"));
    assert!(codes.contains(&"present_mode_capped"));
    assert_eq!(
        codes.contains(&"debug_build"),
        matches!(env!("OXIDE_OPT_LEVEL"), "0" | "1")
    );
    assert_eq!(record["results"]["overall"]["frames"], 150);
    assert_eq!(record["results"]["overall"]["avg_fps"], 200.0);
    let passes = record["results"]["passes"].as_array().unwrap();
    assert_eq!(passes.len(), PASSES);
    assert_eq!(passes[0]["frame_times_ms"].as_array().unwrap().len(), 50);
    assert_eq!(record["configuration"]["settings"]["vsync"], false);
    assert!(
        record["timestamp"]["started_utc"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
}
