use super::*;
use anyhow::ensure;

/// Shader tests that need no local pack run in the default suite on Linux when
/// a hardware Vulkan adapter is present. Elsewhere they skip and say so.
pub(super) fn hardware_vulkan() -> bool {
    static PRESENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PRESENT.get_or_init(|| {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle().with_env();
        descriptor.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(descriptor);
        pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN))
            .iter()
            .any(|adapter| adapter.get_info().device_type != wgpu::DeviceType::Cpu)
    })
}

/// Held for the whole of each GPU test in the default suite.
pub(super) type GpuTurn = std::sync::MutexGuard<'static, ()>;

/// Returns `None` after printing the reason when this machine cannot run
/// `test`. Otherwise the caller holds the returned guard until it finishes:
/// these tests each open a Vulkan device, and the default suite runs tests on
/// many threads. One full-suite run segfaulted in a renderer test thread while
/// they ran side by side, so they take turns.
pub(super) fn can_run(test: &str, needs_converter: bool) -> Option<GpuTurn> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // A failed test must not block the others.
    let turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !hardware_vulkan() {
        eprintln!("SKIPPED {test}: no hardware Vulkan adapter");
        return None;
    }
    if needs_converter && let Err(error) = crate::debug_shaders::compiler() {
        eprintln!("SKIPPED {test}: {error}");
        return None;
    }
    Some(turn)
}

const IDENTITY: &str = r#"// prism-final-v1
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;
@group(0) @binding(2) var<uniform> viewport: vec4<f32>;
@fragment fn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return vec4(textureSample(scene,scene_sampler,uv).rgb,1.0);
}
"#;
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn experimental_prism_final_contract() -> Result<()> {
    let Some(_turn) = can_run("experimental_prism_final_contract", false) else {
        return Ok(());
    };
    let atlas = Atlas::load(None, true)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (192, 128),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let camera = Camera::new(&terrain);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.prism_final = None;
    let baseline = renderer.capture_image()?;
    let candidate = crate::prism_postprocess::FinalPass::new(
        &renderer.device,
        renderer.format,
        renderer.size,
        IDENTITY,
    )?;
    renderer.prism_final = Some(candidate);
    let identity = renderer.capture_image()?;
    assert_eq!(
        baseline, identity,
        "passthrough must preserve orientation and color"
    );
    assert!(renderer.stereo.is_none());
    renderer.anaglyph = true;
    renderer.update_camera(&camera);
    assert_eq!(
        renderer
            .stereo
            .as_ref()
            .unwrap()
            .targets
            .as_ref()
            .unwrap()
            .size,
        (192, 128)
    );
    let stereo_pipeline = renderer.stereo.as_ref().unwrap().pipeline.clone();
    renderer.prism_final = None;
    let stereo_baseline = renderer.capture_image()?;
    renderer.prism_final = Some(crate::prism_postprocess::FinalPass::new(
        &renderer.device,
        renderer.format,
        renderer.size,
        IDENTITY,
    )?);
    assert_eq!(
        stereo_baseline,
        renderer.capture_image()?,
        "stereo composite must reach the final pass"
    );
    renderer.resize(256, 160);
    renderer.update_camera(&camera);
    assert_eq!(
        renderer
            .stereo
            .as_ref()
            .unwrap()
            .targets
            .as_ref()
            .unwrap()
            .size,
        (256, 160)
    );
    assert_eq!(renderer.stereo.as_ref().unwrap().pipeline, stereo_pipeline);
    renderer.resize(192, 128);
    renderer.anaglyph = false;
    renderer.update_camera(&camera);
    assert!(renderer.stereo.as_ref().unwrap().targets.is_none());
    let inverted = IDENTITY.replace(
        "textureSample(scene,scene_sampler,uv).rgb",
        "vec3(1.0)-textureSample(scene,scene_sampler,uv).rgb",
    );
    renderer.prism_final = Some(crate::prism_postprocess::FinalPass::new(
        &renderer.device,
        renderer.format,
        renderer.size,
        &inverted,
    )?);
    let effect = renderer.capture_image()?;
    assert_ne!(effect, baseline, "effect must execute on the real scene");
    let missing =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/nonexistent-prism-artifact.wgsl");
    assert!(renderer.install_prism_final(&missing).is_err());
    assert_eq!(
        effect,
        renderer.capture_image()?,
        "failed load must retain pipeline"
    );
    assert!(
        crate::prism_postprocess::FinalPass::new(
            &renderer.device,
            renderer.format,
            renderer.size,
            &format!("{}invalid", crate::debug_shaders::abi::FINAL_HEADER)
        )
        .is_err()
    );
    assert_eq!(
        effect,
        renderer.capture_image()?,
        "failed validation must retain pipeline"
    );
    let mut hud = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    hud.solid([0., 0., 32., 32.], [1., 0., 0.]);
    renderer.replace_ui(&hud.mesh, true);
    let hud_effect = renderer.capture_image()?;
    renderer.prism_final = None;
    let hud_baseline = renderer.capture_image()?;
    assert_eq!(
        hud_effect.get_pixel(8, 8),
        hud_baseline.get_pixel(8, 8),
        "HUD must remain outside the final pass"
    );
    renderer.prism_final = Some(crate::prism_postprocess::FinalPass::new(
        &renderer.device,
        renderer.format,
        renderer.size,
        IDENTITY,
    )?);
    renderer.resize(257, 129);
    renderer.update_camera(&camera);
    assert_eq!(renderer.capture_image()?.dimensions(), (257, 129));
    Ok(())
}
/// `OXIDE_PRISM_FINAL` loads one final-v1 artifact at startup. This regenerates
/// such an artifact with `prism-cli pack-final` from an owned shader, so the
/// path stays covered without a hand-kept WGSL file.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn prism_final_artifact_regenerates() -> Result<()> {
    use std::io::Write;
    let Some(_turn) = can_run("prism_final_artifact_regenerates", true) else {
        return Ok(());
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    std::fs::create_dir_all(&root)?;
    let archive = root.join(format!("owned-final-{}.zip", std::process::id()));
    let artifact = archive.with_extension("wgsl");
    {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive)?);
        zip.start_file(
            "shaders/final.fsh",
            zip::write::SimpleFileOptions::default(),
        )?;
        zip.write_all(
            b"#version 120\nuniform sampler2D colortex0;varying vec2 uv;\n\
              void main(){gl_FragColor=vec4(vec3(1)-texture2D(colortex0,uv).rgb,1);}",
        )?;
        zip.finish()?;
    }
    let cli = crate::debug_shaders::compiler()?;
    crate::debug_shaders::abi::check(&cli)?;
    let converted = std::process::Command::new(cli)
        .arg("pack-final")
        .arg(&archive)
        .arg("final.fsh")
        .arg(&artifact)
        .output();
    std::fs::remove_file(&archive)?;
    let converted = converted?;
    ensure!(
        converted.status.success(),
        "pack-final failed: {}",
        String::from_utf8_lossy(&converted.stderr)
    );
    let source = std::fs::read_to_string(&artifact)?;
    assert!(source.starts_with(crate::debug_shaders::abi::FINAL_HEADER));

    let atlas = Atlas::load(None, true)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (320, 200),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.prism_final = None;
    let camera = Camera::new(&terrain);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;
    let installed = renderer.install_prism_final(&artifact);
    std::fs::remove_file(&artifact)?;
    installed?;
    let inverted = renderer.capture_image()?;
    assert!(baseline.pixels().any(|p| p != baseline.get_pixel(0, 0)));
    let wrong = baseline
        .pixels()
        .zip(inverted.pixels())
        .filter(|(a, b)| {
            let [r, g, b_, _] = a.0;
            b.0 != [255 - r, 255 - g, 255 - b_, 255]
        })
        .count();
    assert_eq!(wrong, 0, "the regenerated artifact must invert every pixel");
    renderer.resize(321, 201);
    renderer.update_camera(&camera);
    assert_eq!(renderer.capture_image()?.dimensions(), (321, 201));
    renderer.prism_final = None;
    renderer.resize(320, 200);
    renderer.update_camera(&camera);
    assert_eq!(baseline, renderer.capture_image()?);
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn debug_shader_graph_runs_all_stages() -> Result<()> {
    let Some(_turn) = can_run("debug_shader_graph_runs_all_stages", false) else {
        return Ok(());
    };
    use crate::debug_shaders::{Candidate, Stage};
    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (192, 128),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let camera = Camera::new(&terrain);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.disable_debug_shaders();
    let baseline = renderer.capture_image()?;
    let invert = IDENTITY.replace(
        "textureSample(scene,scene_sampler,uv).rgb",
        "vec3(1.0)-textureSample(scene,scene_sampler,uv).rgb",
    );
    let mut candidate = Candidate {
        note: String::new(),
        dimension: None,
        terrain: None,
        stages: vec![
            Stage {
                name: "first".into(),
                source: invert.clone(),
                input: None,
                mipmaps: false,
            },
            Stage {
                name: "second".into(),
                source: invert,
                input: Some(0),
                mipmaps: false,
            },
        ],
    };
    renderer.install_debug_shaders(&candidate)?;
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "both inverse stages must run in order"
    );
    // A disconnected branch must not compile, allocate images or change pixels.
    // The final input skips it and its original index must be remapped correctly.
    candidate.stages.insert(
        0,
        Stage {
            name: "unused".into(),
            source: "intentionally invalid WGSL".into(),
            input: None,
            mipmaps: true,
        },
    );
    candidate.stages[2].input = Some(1);
    renderer.install_debug_shaders(&candidate)?;
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "unused branch changed the image"
    );
    renderer.resize(193, 129);
    renderer.update_camera(&camera);
    let pruned = renderer.capture_image()?;
    candidate.stages.remove(0);
    candidate.stages[1].input = Some(0);
    renderer.install_debug_shaders(&candidate)?;
    assert_eq!(
        pruned,
        renderer.capture_image()?,
        "pruned graph resize changed pixels"
    );

    renderer.resize(192, 128);
    renderer.update_camera(&camera);
    candidate.stages[1].source = IDENTITY.into();
    renderer.install_debug_shaders(&candidate)?;
    let inverted = renderer.capture_image()?;
    assert_ne!(baseline, inverted);
    candidate.stages[1].source = "invalid".into();
    assert!(renderer.install_debug_shaders(&candidate).is_err());
    assert_eq!(
        inverted,
        renderer.capture_image()?,
        "entire previous graph survives failed candidate"
    );
    candidate.stages[1].source = IDENTITY.replace(
        "textureSample(scene,scene_sampler,uv)",
        "textureSampleLevel(scene,scene_sampler,uv,2.0)",
    );
    candidate.stages[1].mipmaps = true;
    renderer.install_debug_shaders(&candidate)?;
    let mipped = renderer.capture_image()?;
    assert_ne!(
        mipped, inverted,
        "mip levels must contain generated image data"
    );
    let before_rejected_resize = renderer.capture_image()?;
    for size in [
        (renderer.device.limits().max_texture_dimension_2d + 1, 1),
        (u32::MAX, u32::MAX),
        (0, 1),
    ] {
        assert!(
            renderer
                .debug_pipeline
                .as_mut()
                .unwrap()
                .resize(&renderer.device, &renderer.queue, size,)
                .is_err()
        );
    }
    assert_eq!(
        before_rejected_resize,
        renderer.capture_image()?,
        "invalid resize must preserve existing images and bindings"
    );
    renderer.resize(193, 129);
    renderer.update_camera(&camera);
    assert_eq!(renderer.capture_image()?.dimensions(), (193, 129));
    renderer.disable_debug_shaders();
    assert!(renderer.debug_pipeline.is_none());
    let mut gui = crate::gui::Gui::new(true);
    gui.screen = crate::gui::Screen::VideoSettings;
    renderer.resize(640, 480);
    renderer.replace_ui(
        &gui.build((640, 480), [-1., -1.], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(
        &camera,
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/screenshots/prism/debug-video-settings.png"),
    )?;
    gui.screen = crate::gui::Screen::Shaders;
    gui.debug_shaders.entries = ["Example pack.zip", "final.wgsl", "pipeline.json"]
        .map(|name| crate::debug_shaders::Entry {
            name: name.into(),
            path: name.into(),
        })
        .into();
    gui.debug_shaders.notice = "Select a ZIP, WGSL artifact or pipeline bundle".into();
    let mesh = gui.build((640, 480), [-1., -1.], &atlas.ui.glyph_widths, None);
    renderer.resize(640, 480);
    renderer.replace_ui(&mesh, true);
    renderer.snapshot(
        &camera,
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/screenshots/prism/debug-shaders-menu.png"),
    )?;
    Ok(())
}

/// Loads one pack through the terrain pipeline, whatever its settings file
/// says, and draws a generated world with it. The frame is saved for a look;
/// the test only requires that the pack loads, links and draws something
/// other than one flat colour.
#[cfg(debug_assertions)]
#[test]
#[ignore = "GPU/local pack: set OXIDE_TEST_SHADERPACK; requires built prism-cli"]
fn shader_pack_draws_a_world() -> Result<()> {
    let path = std::env::var_os("OXIDE_TEST_SHADERPACK")
        .or_else(|| std::env::var_os("OXIDE_TEST_SEUS_ZIP"))
        .context("Set OXIDE_TEST_SHADERPACK")?;
    let path = Path::new(&path);
    let name = path
        .file_stem()
        .context("Expected shaderpack name")?
        .to_string_lossy()
        .into_owned();
    let work = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    std::fs::create_dir_all(&work)?;
    let local = work.join(format!("survey-{}.zip", std::process::id()));
    let options = local.with_extension("zip.options");
    std::fs::copy(path, &local)?;
    std::fs::write(&options, r#"{"terrain_pipeline":true}"#)?;
    let candidate = crate::debug_shaders::load(&local, 0);
    std::fs::remove_file(&options)?;
    // The copy stays while frames draw: custom uniforms are read from it.
    struct Copy(std::path::PathBuf);
    impl Drop for Copy {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _copy = Copy(local.clone());
    let candidate = candidate?;
    println!("{}", candidate.note);
    let pack = candidate.terrain.as_ref().context("No terrain pipeline")?;
    for program in &pack.programs {
        println!("{} <- {}", program.info["name"], program.source);
    }
    let atlas = Atlas::load(None, true)?;
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 4);
    terrain.lighting.greedy = false;
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (640, 400),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(glam::Vec3::new(8., 67., 8.), glam::Vec3::new(40., 61., 34.));
    let time = std::env::var("OXIDE_TEST_SHADERPACK_TIME").map_or(Ok(4000), |v| v.parse())?;
    renderer.set_environment(&terrain, time, 0., camera.position);
    renderer.update_camera(&camera);
    let native = renderer.capture_image()?;
    renderer.install_debug_shaders(&candidate)?;
    let mut frame = native.clone();
    // Packs settle exposure and history over their first frames.
    for _ in 0..4 {
        renderer.update_camera(&camera);
        frame = renderer.capture_image()?;
    }
    let output =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/prism/survey");
    std::fs::create_dir_all(&output)?;
    native.save(output.join("native.png"))?;
    frame.save(output.join(format!("{name}.png")))?;
    let first = *frame.get_pixel(0, 0);
    let varied = frame.pixels().filter(|pixel| **pixel != first).count();
    println!("{varied}/256000 pixels differ from the corner");
    assert!(varied > 2560, "{name} drew one flat colour");
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "GPU/local pack: set OXIDE_TEST_SHADERPACK or OXIDE_TEST_SEUS_ZIP; requires built prism-cli"]
fn debug_shader_local_pack_runs() -> Result<()> {
    let path = std::env::var_os("OXIDE_TEST_SHADERPACK")
        .or_else(|| std::env::var_os("OXIDE_TEST_SEUS_ZIP"))
        .context("Set OXIDE_TEST_SHADERPACK or OXIDE_TEST_SEUS_ZIP")?;
    let path = Path::new(&path);
    let dimension = std::env::var("OXIDE_TEST_SHADERPACK_DIMENSION")
        .map_or(Ok(0), |value| value.parse::<i8>())?;
    let candidate = crate::debug_shaders::load(path, dimension)?;
    println!("{}", candidate.note);
    for pass in &candidate.stages {
        println!("Available {} (mipmaps: {})", pass.name, pass.mipmaps);
    }
    let atlas = Atlas::load(None, true)?;
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    terrain.lighting.dimension = dimension;
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (320, 200),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let camera = Camera::new(&terrain);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.disable_debug_shaders();
    let native = renderer.capture_image()?;
    renderer.install_debug_shaders(&candidate)?;
    let filtered = renderer.capture_image()?;
    let changed = native
        .pixels()
        .zip(filtered.pixels())
        .filter(|(a, b)| a != b)
        .count();
    println!("Local preview changed {changed}/64000 pixels (not full pack rendering)");
    if candidate.note.starts_with("Tone mapping only") {
        assert!(changed > 3200, "tone mapping must visibly change the scene");
        assert!(filtered.pixels().any(|p| p != filtered.get_pixel(0, 0)));
    }
    if candidate.stages.len() == 1 {
        assert!(candidate.note.contains("lighting/shadows unavailable"));
    }
    let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/prism");
    std::fs::create_dir_all(&output)?;
    let pack = path
        .file_stem()
        .context("Expected shaderpack name")?
        .to_string_lossy();
    native.save(output.join(format!("{pack}-world{dimension}-native.png")))?;
    filtered.save(output.join(format!("{pack}-world{dimension}-preview.png")))?;
    renderer.disable_debug_shaders();
    assert_eq!(renderer.capture_image()?, native);
    renderer.install_debug_shaders(&candidate)?;
    renderer.resize(321, 201);
    renderer.update_camera(&camera);
    assert_eq!(renderer.capture_image()?.dimensions(), (321, 201));
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn debug_shader_samplers_keep_pixels() -> Result<()> {
    let Some(_turn) = can_run("debug_shader_samplers_keep_pixels", true) else {
        return Ok(());
    };
    use std::io::Write;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    std::fs::create_dir_all(&root)?;
    let path = root.join(format!("owned-sampler-routing-{}.zip", std::process::id()));
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path)?);
    for name in ["composite1", "final"] {
        for (extension, source) in [
            ("vsh", "#version 120\nvarying vec2 uv;void main(){uv=gl_MultiTexCoord0.xy;gl_Position=ftransform();}".to_owned()),
            ("fsh", format!("#version 120\nuniform sampler2D colortex0;varying vec2 uv;\n#if 0\n/* DRAWBUFFERS:BAD */\n#else\n/* RENDERTARGETS:0 */\n#endif\nvec3 colorAt(sampler2D t,vec2 p){{return texture2D(t,p).rgb;}}\nvec3 forwarded(sampler2D t,vec2 p){{return colorAt(t,p);}}\nvoid main(){{{}=vec4(vec3(1)-forwarded(colortex0,uv),1);}}", if name == "final" { "gl_FragColor" } else { "gl_FragData[0]" })),
        ] {
            writer.start_file(format!("shaders/{name}.{extension}"), zip::write::SimpleFileOptions::default())?;
            writer.write_all(source.as_bytes())?;
        }
    }
    writer.finish()?;
    let loaded = crate::debug_shaders::load(&path, 0);
    let _ = std::fs::remove_file(path);
    let candidate = loaded?;
    assert_eq!(candidate.stages.len(), 2);
    assert_eq!(candidate.stages[1].input, Some(0));
    assert!(candidate.note.contains("0 disabled; 0 blocked"));
    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let camera = Camera::new(&terrain);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (191, 127),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.disable_debug_shaders();
    let baseline = renderer.capture_image()?;
    renderer.install_debug_shaders(&candidate)?;
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "two imported inversions cancel"
    );
    renderer.resize(193, 129);
    renderer.update_camera(&camera);
    let resized = renderer.capture_image()?;
    renderer.disable_debug_shaders();
    assert_eq!(
        resized,
        renderer.capture_image()?,
        "imported graph remains equivalent after odd-size resize"
    );
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn debug_shader_zip_follows_settings() -> Result<()> {
    let Some(_turn) = can_run("debug_shader_zip_follows_settings", true) else {
        return Ok(());
    };
    use crate::debug_shaders::{Entry, Menu};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    std::fs::create_dir_all(&root)?;
    let path = root.join(format!(
        "owned-dimension-preview-{}.zip",
        std::process::id()
    ));
    let settings = path.with_extension("zip.options");
    let vertex = "#version 120\nvarying vec2 uv;void main(){uv=gl_MultiTexCoord0.xy;gl_Position=ftransform();}";
    let root_final = "#version 120\nuniform sampler2D gcolor;varying vec2 uv;\n\
        #define INVERT // [true false]\n\
        void main(){vec3 color=texture2D(gcolor,uv).rgb;\n\
        #ifdef INVERT\ncolor=vec3(1)-color;\n#endif\n\
        gl_FragColor=vec4(color,1);}";
    let nether_final = "#version 120\nvarying vec2 uv;void main(){gl_FragColor=vec4(uv.x,1,0,1);}";
    let effect = "#version 120\nvarying vec2 uv;\n/* DRAWBUFFERS:0 */\n\
        void main(){gl_FragData[0]=vec4(uv,0,1);}";
    {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
        for (name, body) in [
            ("shaders/final.vsh", vertex),
            ("shaders/final.fsh", root_final),
            ("shaders/composite.vsh", vertex),
            ("shaders/composite.fsh", effect),
            ("shaders/world-1/final.vsh", vertex),
            ("shaders/world-1/final.fsh", nether_final),
            (
                "shaders/shaders.properties",
                "screen=INVERT\nprofile.HIGH=INVERT !program.composite\n",
            ),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(body.as_bytes())?;
        }
        zip.finish()?;
    }
    std::fs::write(
        &settings,
        r#"{"profile":"HIGH","options":{"INVERT":false}}"#,
    )?;
    let mut loader = Menu::default();
    let entry = Entry {
        name: "Owned dimension preview".into(),
        path: path.clone(),
    };
    let wait = |loader: &mut Menu| -> Result<_> {
        let started = std::time::Instant::now();
        loop {
            if let Some(result) = loader.poll() {
                return result.map_err(anyhow::Error::msg);
            }
            anyhow::ensure!(
                started.elapsed().as_secs() < 20,
                "Shader conversion did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    loader.start(entry);
    let (entry, overworld) = wait(&mut loader)?;
    loader.active = Some(entry.clone());
    loader.start(entry);
    loader.update_dimension(-1);
    let nether = wait(&mut loader).map(|(_, candidate)| candidate);
    std::fs::remove_file(&settings)?;
    std::fs::remove_file(&path)?;
    let nether = nether?;
    assert!(
        overworld.note.contains("1 disabled; 0 blocked"),
        "{}",
        overworld.note
    );
    assert_eq!(overworld.dimension, Some(0));
    assert_eq!(nether.dimension, Some(-1));

    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let camera = Camera::new(&terrain);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (191, 127),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;
    renderer.install_debug_shaders(&overworld)?;
    assert_eq!(renderer.capture_image()?, baseline);
    renderer.set_debug_dimension(-1);
    assert_eq!(renderer.capture_image()?, baseline);
    renderer.install_debug_shaders(&nether)?;
    assert_ne!(renderer.capture_image()?, baseline);
    renderer.set_debug_dimension(0);
    assert_eq!(renderer.capture_image()?, baseline);
    Ok(())
}

/// The pack's origin moves in whole ranges, and only once the reported
/// coordinate has left the range, so walking back and forth across one
/// boundary does not move it again.
#[test]
fn native_entity_triangles_say_why() {
    use crate::mesh::Vertex;
    let vertex = |mode: f32, tile: u32, uv: [f32; 2], low: f32| Vertex {
        prism: Default::default(),
        position_low: [low, 0., 0.],
        position: [0.; 3],
        uv,
        tint: [1.; 3],
        shade: 1.,
        mode,
        tile,
    };
    let mut vertices = Vec::new();
    for corner in [
        vertex(0., 3, [0.5; 2], 0.),
        vertex(0., 3, [2.; 2], 0.),
        vertex(0., 3, [0.5; 2], 0.25),
        vertex(45., 0, [0.5; 2], 0.),
    ] {
        vertices.extend([corner; 3]);
    }
    let indices: Vec<u32> = (0..12).collect();
    let prepared = prism_entities::prepare(
        &mut vertices,
        &indices,
        64,
        None,
        prism_entities::Overlays::Dropped,
        [1.; 3],
        false,
    );
    assert_eq!(prepared.native.len(), 9);
    let reasons: Vec<_> = prepared
        .reasons
        .iter()
        .map(|(reason, count)| (reason.as_str(), *count))
        .collect();
    assert_eq!(
        reasons,
        [
            ("a low position part", 1),
            ("a tile that repeats across a face (mode 0)", 1),
            ("mode 45 has no single image", 1),
        ]
    );
}

#[test]
fn shadow_planes_keep_what_can_cast_into_the_view() {
    use glam::{Mat4, Vec3};
    // Looking along -Z from the origin, 90 degrees square, 1 to 100 blocks.
    let projection = Mat4::perspective_rh_gl(std::f32::consts::FRAC_PI_2, 1., 1., 100.);
    let inside = |planes: &[glam::Vec4], point: Vec3| {
        planes
            .iter()
            .all(|plane| plane.truncate().dot(point) + plane.w >= -1e-3)
    };
    // The sun straight overhead: what is above the view casts into it, what
    // is below, behind or beside it cannot.
    let planes = prism_terrain::shadow_planes(projection, Vec3::Y);
    assert!(planes.len() <= 13, "{} planes", planes.len());
    assert!(inside(&planes, Vec3::new(0., 0., -50.)));
    assert!(inside(&planes, Vec3::new(0., 500., -50.)));
    assert!(!inside(&planes, Vec3::new(0., -80., -50.)));
    assert!(!inside(&planes, Vec3::new(0., 500., 50.)));
    assert!(!inside(&planes, Vec3::new(200., 500., -50.)));
    assert!(!inside(&planes, Vec3::new(0., 500., -300.)));
    // A low sun behind the viewer: casters behind and above the eye reach
    // the view, casters past its far end do not.
    let light = Vec3::new(0., 1., 1.).normalize();
    let planes = prism_terrain::shadow_planes(projection, light);
    assert!(inside(&planes, Vec3::new(0., 0., -50.)));
    assert!(inside(&planes, Vec3::new(0., 60., 10.)));
    assert!(!inside(&planes, Vec3::new(0., -30., -150.)));
    // Every point of the view volume is inside, whatever the light.
    for light in [Vec3::X, Vec3::new(1., 2., 3.).normalize(), -Vec3::Z] {
        let planes = prism_terrain::shadow_planes(projection, light);
        for point in [
            Vec3::new(0., 0., -2.),
            Vec3::new(40., -40., -50.),
            Vec3::new(-90., 90., -99.),
        ] {
            assert!(inside(&planes, point), "{point} with the light at {light}");
            // And so is anything between it and the light.
            assert!(inside(&planes, point + light * 300.));
        }
    }
}

#[test]
fn shadow_perspective_is_iris_matrix() {
    let matrix = prism_terrain::shadow_perspective(90.).to_cols_array();
    let expected = [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -0.218512, -1., 0., 0., 121.9121, 1.,
    ];
    for (found, expected) in matrix.iter().zip(expected) {
        assert!((found - expected).abs() < 1e-3, "{matrix:?}");
    }
}

#[test]
fn shadow_rotation_faces_the_light() {
    use glam::{Mat3, Vec3};
    for rotation in [0f32, -40., 25.] {
        for step in 0..48 {
            let angle = step as f32 / 48.;
            let sun_angle = (angle + 0.25).fract();
            let sun = Mat3::from_rotation_z(rotation.to_radians())
                * Mat3::from_rotation_x(angle * std::f32::consts::TAU)
                * Vec3::Y;
            let light = if sun_angle < 0.5 { sun } else { -sun };
            let turned = prism_terrain::shadow_rotation(sun_angle, rotation) * light;
            assert!(
                turned.distance(Vec3::Z) < 1e-4,
                "At {angle} with sunPathRotation {rotation} the light is at {turned}"
            );
        }
    }
    // The map moves in whole intervals: a step of one interval changes nothing.
    let snap = |x: f64| prism_terrain::shadow_snap(glam::DVec3::new(x, 70., -3.), 2.);
    assert_eq!(snap(5.25), snap(7.25));
    assert_eq!(snap(5.25).x, 0.25);
    assert_eq!(prism_terrain::shadow_snap(glam::DVec3::ONE, 0.), Vec3::ZERO);
}

#[test]
fn camera_shift_keeps_reported_position_in_range() {
    use prism_terrain::camera_shift;
    assert_eq!(camera_shift(0., 29_999.5), 0.);
    assert_eq!(camera_shift(0., -30_000.), 0.);
    assert_eq!(camera_shift(0., 30_000.5), 30_000.);
    assert_eq!(camera_shift(0., 300_008.5), 300_000.);
    assert_eq!(camera_shift(0., -300_008.5), -300_000.);
    // Hysteresis: after the move the camera is a whole range from the next one.
    assert_eq!(camera_shift(30_000., 29_000.), 30_000.);
    assert_eq!(camera_shift(30_000., 1.), 30_000.);
    assert_eq!(camera_shift(30_000., -0.5), 0.);
    // A teleport lands within one range of the new origin.
    let shift = camera_shift(30_000., 12_345_678.25);
    assert_eq!(shift % 30_000., 0.);
    assert!((12_345_678.25 - shift).abs() < 30_000.);
}

/// Sign triangles in a chunk mesh move behind the atlas triangles, grouped by
/// the skin layer they read. A mesh without any is left as it is.
#[test]
fn chunk_sheets_follow_the_atlas_triangles() {
    use prism_entities::{Sheet, chunk_sheets};
    let vertex = |mode: f32, tile: u32| Vertex {
        mode,
        tile,
        ..bytemuck::Zeroable::zeroed()
    };
    let vertices = [
        vertex(14., 7),
        vertex(0., 1),
        vertex(14., 3),
        vertex(16., 0),
    ];
    let plain = [1, 1, 1, 3, 3, 3];
    assert!(chunk_sheets(&vertices, &plain).is_none());
    let mixed = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 0, 0, 0];
    let (sorted, atlas, sheets) = chunk_sheets(&vertices, &mixed).expect("Sign triangles");
    assert_eq!(sorted, [1, 1, 1, 3, 3, 3, 2, 2, 2, 0, 0, 0, 0, 0, 0]);
    assert_eq!(atlas, 6);
    assert_eq!(sheets, [(Sheet::Skin(3), 6..9), (Sheet::Skin(7), 9..15)]);
}

/// A grass block's side goes to the pack program as RenderBlocks draws it:
/// the side texture untinted, then tile 38 in the grass colour on a copy of
/// the same corners, straight after it in the same group.
#[test]
fn grass_side_is_drawn_as_side_then_overlay() {
    use prism_entities::{Overlays, Sheet, prepare};
    let grass = [0.5, 0.75, 0.25];
    let corner = |u: f32, v: f32, x: f32, y: f32| Vertex {
        position: [x, y, 0.],
        uv: [u, v],
        tint: grass,
        shade: 0.8,
        mode: 1.,
        tile: 3,
        ..bytemuck::Zeroable::zeroed()
    };
    let mut vertices = vec![
        corner(0., 0., 0., 1.),
        corner(0., 1., 0., 0.),
        corner(1., 1., 1., 0.),
        corner(1., 0., 1., 1.),
    ];
    let indices = [0, 1, 2, 0, 2, 3];
    let prepared = prepare(
        &mut vertices,
        &indices,
        64,
        None,
        Overlays::Native,
        grass,
        false,
    );
    assert!(
        prepared.native.is_empty(),
        "Nothing is left to the native shader"
    );
    assert_eq!(prepared.draws, [(Sheet::Atlas, [0; 4], 0..12)]);
    // One copy per corner, shared by the quad's two triangles.
    assert_eq!(vertices.len(), 8);
    assert_eq!(prepared.indices, [0, 1, 2, 4, 5, 6, 0, 2, 3, 4, 6, 7]);
    let in_tile = |vertex: &Vertex, tile: u32| {
        let [u, v] = vertex.prism.atlas_uv.map(|c| c * 16.);
        let (x, y) = ((tile % 16) as f32, (tile / 16) as f32);
        (x..=x + 1.).contains(&u) && (y..=y + 1.).contains(&v)
    };
    for (side, overlay) in vertices[..4].iter().zip(&vertices[4..]) {
        assert!(in_tile(side, 3) && in_tile(overlay, 38));
        // 0.8 of white, and 0.8 of the grass colour.
        assert_eq!(side.prism.color, [204, 204, 204, 255]);
        assert_eq!(overlay.prism.color, [102, 153, 51, 255]);
        assert_eq!(side.position, overlay.position);
        assert_eq!(side.prism.normal, overlay.prism.normal);
    }
    // Colours a mesh builder already filled are split the same way.
    let mut vertices: Vec<_> = vertices[..4]
        .iter()
        .map(|vertex| {
            let mut vertex = Vertex {
                prism: Default::default(),
                ..*vertex
            };
            vertex.prism.color = [128, 191, 64, 255];
            vertex.prism.light = [100, 200];
            vertex
        })
        .collect();
    prepare(
        &mut vertices,
        &indices,
        64,
        None,
        Overlays::Native,
        grass,
        false,
    );
    for (side, overlay) in vertices[..4].iter().zip(&vertices[4..]) {
        assert_eq!(side.prism.color, [255; 4]);
        assert_eq!(overlay.prism.color, [128, 191, 64, 255]);
        assert_eq!(
            (side.prism.light, overlay.prism.light),
            ([100, 200], [100, 200])
        );
    }
}
