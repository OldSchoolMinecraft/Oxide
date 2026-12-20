use super::*;

#[test]
fn hidden_watermark_keeps_counters() {
    let mut overlay = DebugOverlay {
        renderer_backend: Some(wgpu::Backend::Dx12),
        hardware: Some(["CPU: Test Processor".into(), "GPU: Test Adapter".into()]),
        ..Default::default()
    };
    let mut meter = FrameMeter::default();
    meter.observe(1. / 60.);
    overlay.update(
        1. / 60.,
        1.,
        &mut meter,
        FrameStats::default(),
        Pose::default(),
        [3, 8],
        (true, 0),
    );
    // The performance panel is off by default, leaving Beta's layout.
    assert!(overlay.panel.is_empty());
    let widths = [6; 256];
    let render = |overlay: &DebugOverlay| {
        let mut b = Builder {
            mesh: Default::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        overlay.build(&mut b, (320, 240), (320., 240.));
        b.mesh
    };
    let shown = render(&overlay);
    overlay.hide_watermark = true;
    let hidden = render(&overlay);
    assert!(hidden.vertices.len() < shown.vertices.len());
    assert!(overlay.lines[0].contains("60 fps, 0 chunk updates"));
    let mut hardware_lines = Builder {
        mesh: Default::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    hardware_lines.text("Renderer: DX12", 2., 52., [1.; 3]);
    hardware_lines.text("CPU: Test Processor", 2., 62., [1.; 3]);
    hardware_lines.text("GPU: Test Adapter", 2., 72., [1.; 3]);
    let hardware_vertices: Vec<_> = hidden
        .vertices
        .iter()
        .copied()
        .filter(|v| v.mode == 7. && (52. ..=81.).contains(&v.position[1]))
        .collect();
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&hardware_vertices),
        bytemuck::cast_slice::<_, u8>(&hardware_lines.mesh.vertices),
    );
    overlay.hide_watermark = false;
    overlay.lines[0] = "Minecraft Beta 1.7.3 (60 fps, 0 chunk updates)".into();
    let expected = render(&overlay);
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&hidden.vertices),
        bytemuck::cast_slice::<_, u8>(&expected.vertices)
    );
    assert_eq!(hidden.indices, expected.indices);
}

#[test]
fn the_worlds_seed_is_under_the_coordinates() {
    let widths = [6; 256];
    let render = |overlay: &DebugOverlay| {
        let mut b = Builder {
            mesh: Default::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        overlay.build(&mut b, (320, 240), (320., 240.));
        b.mesh.vertices
    };
    let mut overlay = DebugOverlay::default();
    let without = render(&overlay);
    overlay.seed = Some(-4172144997902289642);
    let with = render(&overlay);
    let mut line = Builder {
        mesh: Default::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    line.text("Seed: -4172144997902289642", 2., 96., [0.88; 3]);
    let line = line.mesh.vertices;
    assert_eq!(with.len(), without.len() + line.len());
    let bytes =
        |vertices: &[crate::mesh::Vertex]| -> Vec<u8> { bytemuck::cast_slice(vertices).to_vec() };
    let wanted = bytes(&line);
    assert!(
        with.windows(line.len())
            .any(|vertices| bytes(vertices) == wanted)
    );
}

#[test]
fn panel_names_bottleneck_and_spike() {
    let mut overlay = DebugOverlay {
        performance: true,
        detailed: true,
        ..Default::default()
    };
    let mut meter = FrameMeter::default();
    // Steady 10 ms frames whose time is mostly waiting on the GPU.
    let gpu_bound = FrameStats {
        surface_acquire_ms: 7.,
        ui_ms: 1.,
        ..Default::default()
    };
    for _ in 0..60 {
        meter.observe(0.010);
        overlay.update(
            0.010,
            1.,
            &mut meter,
            gpu_bound,
            Pose::default(),
            [0, 0],
            (false, 0),
        );
    }
    let text = |overlay: &DebugOverlay| {
        overlay
            .panel
            .iter()
            .map(|(l, _)| l.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(
        text(&overlay).contains("Bound: GPU bound"),
        "{}",
        text(&overlay)
    );
    assert!(text(&overlay).contains("1% low 100"));
    // One 80 ms frame dominated by chunk uploads is a spike, attributed to them.
    let spike = FrameStats {
        chunk_ms: 60.,
        ..Default::default()
    };
    meter.observe(0.080);
    overlay.update(
        0.080,
        70.,
        &mut meter,
        spike,
        Pose::default(),
        [0, 0],
        (false, 0),
    );
    let cpu_bound = FrameStats {
        entity_mesh_ms: 8.,
        ..Default::default()
    };
    // Long enough that the last 0.5 s refresh holds only these frames.
    for _ in 0..150 {
        meter.observe(0.010);
        overlay.update(
            0.010,
            1.,
            &mut meter,
            cpu_bound,
            Pose::default(),
            [0, 0],
            (false, 0),
        );
    }
    let shown = text(&overlay);
    assert!(
        shown.contains("Spikes: 1 in 10s, worst 80.0ms (chunks 60.0ms)"),
        "{shown}"
    );
    assert!(
        shown.contains("CPU bound: main thread 9.0ms, top entities 8.0ms"),
        "{shown}"
    );
    assert!(shown.contains("entities 8.00/8.0"), "{shown}");
}
#[test]
fn disabled_panel_forgets_samples() {
    let mut overlay = DebugOverlay {
        performance: true,
        ..Default::default()
    };
    let mut meter = FrameMeter::default();
    let stats = FrameStats::default();
    for _ in 0..40 {
        meter.observe(0.010);
        overlay.update(
            0.010,
            1.,
            &mut meter,
            stats,
            Pose::default(),
            [0, 0],
            (true, 0),
        );
    }
    assert!(!overlay.panel.is_empty());
    overlay.performance = false;
    meter.observe(0.010);
    overlay.update(
        0.010,
        1.,
        &mut meter,
        stats,
        Pose::default(),
        [0, 0],
        (true, 0),
    );
    assert!(overlay.panel.is_empty() && overlay.summary.frames == 0);
    assert_eq!(overlay.interval.frames, 0);
    // Beta's lines still update.
    assert!(overlay.lines[0].contains("fps"));
}

#[test]
fn first_line_names_server_version() {
    for (version, name) in [
        (Version::Beta173, "Minecraft Beta 1.7.3 (Rust) ("),
        (Version::Alpha126, "Minecraft Alpha 1.2.6 (Rust) ("),
        (Version::Beta11, "Minecraft Beta 1.1_02 (Rust) ("),
    ] {
        let mut overlay = DebugOverlay {
            version,
            ..Default::default()
        };
        let mut meter = FrameMeter::default();
        meter.observe(1. / 60.);
        overlay.update(
            1. / 60.,
            1.,
            &mut meter,
            FrameStats::default(),
            Pose::default(),
            [0, 0],
            (true, 0),
        );
        assert!(overlay.lines[0].starts_with(name), "{}", overlay.lines[0]);
    }
}

#[test]
fn cpu_line_is_a_share_of_the_machine() {
    // One thread of twelve kept busy is 8% of the machine, as a task manager shows it.
    assert_eq!(
        cpu_line(0.99, 1.01, 12),
        "CPU: 8% (1.0 of 12 threads), main thread 100%"
    );
    assert_eq!(
        cpu_line(3.3, 0.25, 4),
        "CPU: 82% (3.3 of 4 threads), main thread 25%"
    );
    // Sampling can run a little past the wall clock.
    assert_eq!(
        cpu_line(1.02, 1.02, 1),
        "CPU: 100% (1.0 of 1 threads), main thread 100%"
    );
}
