use prism_api::{ArtifactFormat, ShaderBackend};
use prism_core::{Result, ShaderStage};
use prism_parser::{ParseOptions, SourceLoader};
fn examples() -> SourceLoader {
    SourceLoader::new(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaders"),
    )
    .unwrap()
}
const FIXTURES: &[(&str, ShaderStage)] = &[
    ("terrain.vert", ShaderStage::Vertex),
    ("terrain.frag", ShaderStage::Fragment),
    ("shadow.vert", ShaderStage::Vertex),
    ("fill.comp", ShaderStage::Compute),
];
#[test]
fn fixtures_compile_to_spirv_and_hlsl_without_device() -> Result<()> {
    for &(path, stage) in FIXTURES {
        let module =
            prism_compiler::compile(examples().load(path)?, stage, &ParseOptions::default())?;
        let spirv = prism_backend_vulkan::VulkanCompiler.compile(&module)?;
        assert_eq!(spirv.format, ArtifactFormat::SpirV);
        assert_eq!(&spirv.bytes[..4], &0x07230203u32.to_le_bytes());
        let roundtrip = naga::front::spv::parse_u8_slice(&spirv.bytes, &Default::default())
            .expect("SPIR-V must roundtrip through an independent frontend");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&roundtrip)
        .expect("roundtripped module must validate");
        let wgsl = prism_backend_wgsl::WgslCompiler.compile(&module)?;
        let wgsl = String::from_utf8(wgsl.bytes).unwrap();
        let roundtrip = naga::front::wgsl::parse_str(&wgsl).expect("emitted WGSL must parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&roundtrip)
        .expect("emitted WGSL must validate");
        let hlsl = prism_backend_dx12::Dx12Compiler.compile(&module)?;
        assert_eq!(hlsl.format, ArtifactFormat::Hlsl);
        assert!(!hlsl.entry_point.is_empty());
        assert!(
            String::from_utf8(hlsl.bytes)
                .unwrap()
                .contains(&hlsl.entry_point)
        );
    }
    Ok(())
}
#[test]
fn cli_writes_output_and_reports_errors() -> Result<()> {
    let output = tempfile::tempdir()?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaders");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("compile")
        .arg(&root)
        .args(["terrain.frag", "frag", "--target", "spirv", "--output"])
        .arg(output.path().join("out.spv"))
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.path().join("out.spv").metadata()?.len() > 20);
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("validate")
        .arg(root)
        .args(["missing", "vert"])
        .output()?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("include"));
    Ok(())
}
#[test]
#[ignore = "requires DXC; set PRISM_DXC or put dxc on PATH"]
fn dxc_output_is_real_dxil() -> Result<()> {
    let dxc = std::env::var_os("PRISM_DXC").unwrap_or_else(|| "dxc".into());
    for &(path, stage) in FIXTURES {
        let module =
            prism_compiler::compile(examples().load(path)?, stage, &ParseOptions::default())?;
        let dxil = prism_backend_dx12::Dxc::new(&dxc).compile(&module)?;
        assert_eq!(dxil.format, ArtifactFormat::Dxil);
        assert!(dxil.bytes.windows(4).any(|s| s == b"DXIL"));
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("shader.dxil");
        std::fs::write(&file, dxil.bytes)?;
        let dump = std::process::Command::new(&dxc)
            .arg("-dumpbin")
            .arg(file)
            .output()?;
        assert!(
            dump.status.success(),
            "{}",
            String::from_utf8_lossy(&dump.stderr)
        );
    }
    Ok(())
}

#[test]
fn pack_cli_reports_and_exports_transactionally() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("owned-fixture.zip");
    let write_pack = |source: &str| -> Result<()> {
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
        writer
            .start_file(
                "shaders/final.fsh",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(source.as_bytes())?;
        writer.finish().unwrap();
        Ok(())
    };
    write_pack(
        "#version 120\nuniform sampler2D colortex0; varying vec2 uv;\nvoid main(){gl_FragColor=texture2D(colortex0,uv);}",
    )?;
    let output = dir.path().join("final.wgsl");
    let run = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
            .arg("pack-final")
            .arg(&archive)
            .arg("final.fsh")
            .arg(&output)
            .output()
    };
    let result = run()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = std::fs::read(&output)?;
    assert!(bytes.starts_with(b"// prism-final-v1\n"));
    naga::front::wgsl::parse_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
    write_pack(
        "#version 120\nuniform vec3 sunVector; void main(){gl_FragColor=vec4(sunVector,1.0);}",
    )?;
    assert!(!run()?.status.success());
    assert_eq!(
        std::fs::read(&output)?,
        bytes,
        "failed conversion must preserve the last artifact"
    );
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("pack-report")
        .arg(&archive)
        .output()?;
    assert!(result.status.success());
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["programs"][0]["status"], "blocked");
    assert!(
        report["programs"][0]["diagnostic"]
            .as_str()
            .unwrap()
            .contains("sunVector")
    );
    Ok(())
}

#[test]
fn manifest_import_exports_validated_mrt_stages_transactionally() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaderpack");
    let archive = dir.path().join("owned.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for file in [
        "gbuffers_terrain.vsh",
        "gbuffers_terrain.fsh",
        "composite.vsh",
        "composite.fsh",
    ] {
        zip.start_file(
            format!("shaders/{file}"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&std::fs::read(fixture.join("shaders").join(file))?)?;
    }
    zip.finish().unwrap();
    let manifest = fixture.join("manifest.json");
    let output = dir.path().join("imported");
    let run = |manifest: &std::path::Path, output: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
            .arg("pack-import")
            .arg(&archive)
            .arg(manifest)
            .arg(output)
            .output()
    };
    let result = run(&manifest, &output)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for file in [
        "pass-0.vert.wgsl",
        "pass-0.frag.wgsl",
        "pass-1.vert.wgsl",
        "pass-1.frag.wgsl",
    ] {
        let module =
            naga::front::wgsl::parse_str(&std::fs::read_to_string(output.join(file))?).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
    assert!(!run(&manifest, &output)?.status.success());
    let mut invalid: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest)?).unwrap();
    invalid["passes"][1]["after"] = serde_json::json!([]);
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, serde_json::to_vec(&invalid).unwrap())?;
    let rejected = dir.path().join("rejected");
    assert!(!run(&bad, &rejected)?.status.success());
    assert!(!rejected.exists());
    Ok(())
}

#[test]
fn deferred_fixtures_roundtrip_offline() -> Result<()> {
    for (file, stage) in [
        ("terrain.vert", ShaderStage::Vertex),
        ("terrain.frag", ShaderStage::Fragment),
        ("shadow.vert", ShaderStage::Vertex),
        ("fullscreen.vert", ShaderStage::Vertex),
        ("lighting.frag", ShaderStage::Fragment),
        ("post.frag", ShaderStage::Fragment),
    ] {
        let module = prism_compiler::compile(
            examples().load(format!("deferred/{file}"))?,
            stage,
            &ParseOptions::default(),
        )?;
        let spirv = prism_backend_vulkan::VulkanCompiler.compile(&module)?;
        let module = naga::front::spv::parse_u8_slice(&spirv.bytes, &Default::default()).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
    Ok(())
}

#[test]
fn pack_plan_resolves_profile_dimension_condition_resources_and_unknown_stages() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("owned-plan-fixture.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for (path, source) in [
        (
            "shaders.properties",
            "screen=FOG COUNT\nprofile.LOW=!FOG COUNT=2\nprofile.HIGH=profile.LOW FOG COUNT=4\n#if COUNT == 4\nbufferObject.0=176\nshadow.culling=reversed\nshadowTerrain=0\nuniform.float.brightness=max(sin(sunAngle),0.0)\n#endif\nprogram.world0/composite2.enabled=FOG\n",
        ),
        (
            "composite2.csh",
            "#version 430\n//#define FOG\n#define COUNT 2 // [2 4]\nlayout(local_size_x=1) in;void main(){}",
        ),
        (
            "composite10.fsh",
            "#version 120\n/* const int colortex0Format = RGBA16F; */\nconst int shadowMapResolution = 2048;\nvoid main(){gl_FragColor=vec4(1);}",
        ),
        (
            "composite2.fsh",
            "#version 120\n/* SHADOWRES:512 */\nconst int shadowMapResolution = 1024;\nconst bool colortex0MipmapEnabled=true;\nvoid main(){}",
        ),
        (
            "composite10.vsh",
            "#version 120\nconst int shadowMapResolution = 4096;\nvoid main(){}",
        ),
        ("optional_mod.fsh", "#version 120\nvoid main(){}"),
        ("world0/composite.fsh", "#version 120\nvoid main(){}"),
    ] {
        writer
            .start_file(
                format!("shaders/{path}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(source.as_bytes())?;
    }
    writer.finish().unwrap();
    let output = dir.path().join("plan.json");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("pack-plan")
        .arg(&archive)
        .args(["--profile", "HIGH", "--output"])
        .arg(&output)
        .output()?;
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&std::fs::read(&output)?).unwrap();
    assert_eq!(report["custom_uniforms"]["status"], "parsed");
    assert_eq!(
        report["custom_uniforms"]["uniforms"],
        serde_json::json!(["brightness"])
    );
    assert_eq!(
        report["custom_uniforms"]["external_inputs"],
        serde_json::json!(["sunAngle"])
    );
    assert_eq!(report["shadow_properties"]["culling"], "reversed");
    assert_eq!(report["shadow_properties"]["terrain"], false);
    assert_eq!(report["shadow_properties"]["translucent"], true);
    assert_eq!(report["options"]["COUNT"], "4");
    assert_eq!(report["resources"]["buffers"][0]["bytes"], 176);
    assert_eq!(
        report["directories"][0]["programs"][0]["name"],
        "composite2"
    );
    assert_eq!(
        report["unrecognized_stage_files"],
        serde_json::json!(["optional_mod.fsh"])
    );
    assert_eq!(report["directories"][1]["directory"], "world0");
    assert_eq!(
        report["directories"][1]["programs"][0]["stages"][0]["path"],
        "world0/composite.fsh"
    );
    assert_eq!(
        report["directories"][0]["programs"][1]["stages"][0]["status"],
        "preprocessed-only"
    );
    assert!(
        report["directories"][0]["programs"][1]["stages"][0]["directive_candidates"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    let constant = &report["directories"][0]["programs"][1]["stages"][0]["loader_constants"][0];
    assert_eq!(constant["name"], "colortex0Format");
    assert_eq!(constant["value"], "RGBA16F");
    assert_eq!(constant["path"], "composite10.fsh");
    assert_eq!(constant["line"], 2);
    let constants = &report["directories"][0]["pack_constants"];
    assert_eq!(constants["colortex0Format"]["value"], "RGBA16F");
    assert!(constants.get("colortex0MipmapEnabled").is_none());
    let winner = &report["directories"][0]["pack_constant_winners"]["shadowMapResolution"];
    assert_eq!(winner["stage"], "composite10.fsh");
    assert_eq!(winner["declaration"]["value"], 2048);
    let shadow = &constants["shadowMapResolution"];
    assert_eq!(shadow["status"], "conflicting");
    assert!(shadow["value"].is_null());
    assert_eq!(shadow["sources"].as_array().unwrap().len(), 2);
    assert_eq!(shadow["sources"][0]["declaration"]["value"], 1024);
    assert_eq!(shadow["sources"][1]["declaration"]["value"], 2048);
    assert_eq!(
        report["directories"][1]["pack_constants"],
        serde_json::json!({})
    );
    // Disabled root programs use the world0 property qualifier as well.
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("pack-plan")
        .arg(&archive)
        .args(["--profile", "LOW"])
        .output()?;
    assert!(run.status.success());
    let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(report["shadow_properties"]["culling"], "default");
    assert_eq!(report["shadow_properties"]["terrain"], true);
    assert_eq!(report["directories"][0]["programs"][0]["enabled"], false);
    assert_eq!(
        report["directories"][0]["pack_constants"]["shadowMapResolution"]["value"],
        2048
    );
    assert!(
        report["resources"]["buffers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    Ok(())
}

#[test]
fn explicit_import_applies_profile_then_option_overrides_before_compile() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("profile.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for (name, source) in [
        (
            "shaders.properties",
            "screen=COUNT LEVEL\nprofile.HIGH=COUNT=4 LEVEL=4",
        ),
        (
            "final.vsh",
            "#version 120\nvoid main(){gl_Position=vec4(0,0,0,1);}",
        ),
        (
            "final.fsh",
            concat!(
                "#version 120\n#define COUNT 2 // [2 4 8]\n",
                "#if COUNT != 8\n#error settings_not_applied\n#endif\n",
                "#define SETTING(value) const int LEVEL = value;\n",
                "SETTING(2) // [2 4 8]\n",
                "void main(){gl_FragColor=vec4(float(LEVEL));}",
            ),
        ),
    ] {
        writer
            .start_file(
                format!("shaders/{name}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(source.as_bytes())?;
    }
    writer.finish().unwrap();
    let manifest = dir.path().join("manifest.json");
    let mut value = serde_json::json!({"profile":"HIGH","options":{"COUNT":"8","LEVEL":"8"},"attachments":{"scene":"rgba8unorm"},"external":[],"passes":[{"name":"final","vertex":"final.vsh","fragment":"final.fsh","after":[],"reads":{},"writes":["scene"],"uniforms":{},"attributes":{},"varyings":{}}]});
    std::fs::write(&manifest, serde_json::to_vec(&value).unwrap())?;
    let output = dir.path().join("imported");
    let run = |output: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
            .arg("pack-import")
            .arg(&archive)
            .arg(&manifest)
            .arg(output)
            .output()
    };
    let result = run(&output)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let wgsl = std::fs::read_to_string(output.join("pass-0.frag.wgsl"))?;
    let module = naga::front::wgsl::parse_str(&wgsl).unwrap();
    let level = module
        .constants
        .iter()
        .find_map(|(_, value)| (value.name.as_deref() == Some("LEVEL")).then_some(value.init))
        .expect("generated scalar option should be present in WGSL");
    assert!(matches!(
        module.global_expressions[level],
        naga::Expression::Literal(naga::Literal::I32(8))
    ));
    value["options"]["LEVEL"] = serde_json::json!("3");
    std::fs::write(&manifest, serde_json::to_vec(&value).unwrap())?;
    let invalid = dir.path().join("invalid-option");
    let result = run(&invalid)?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("outside [2 4 8]"));
    assert!(!invalid.exists());
    value["profile"] = serde_json::json!("MISSING");
    std::fs::write(&manifest, serde_json::to_vec(&value).unwrap())?;
    let rejected = dir.path().join("rejected");
    assert!(!run(&rejected)?.status.success());
    assert!(!rejected.exists());
    Ok(())
}

#[test]
fn preview_exports_every_supported_pass_in_numeric_order_with_reasons() -> Result<()> {
    use std::io::Write;
    let directory = tempfile::tempdir()?;
    let archive = directory.path().join("preview.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for name in ["composite1", "composite2", "composite10", "final"] {
        writer
            .start_file(
                format!("shaders/{name}.vsh"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(b"#version 120\nvarying vec2 uv;void main(){uv=gl_MultiTexCoord0.xy;gl_Position=ftransform();}")?;
        writer
            .start_file(
                format!("shaders/{name}.fsh"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        let output = if name == "final" {
            "gl_FragColor"
        } else {
            "gl_FragData[0]"
        };
        let requirement = if name == "composite2" {
            "uniform float frameTimeCounter;"
        } else {
            ""
        };
        let scale = if requirement.is_empty() {
            "1.0"
        } else {
            "frameTimeCounter"
        };
        let target = if name == "composite2" { 1 } else { 0 };
        write!(
            writer,
            "#version 120\nuniform sampler2D colortex0;varying vec2 uv;{requirement}\n#if 0\n/* DRAWBUFFERS:BAD */\n#else\n/* RENDERTARGETS:{target} */\n#endif\nvec4 sampleAt(sampler2D t,vec2 p){{return texture2D(t,p);}}\nvoid main(){{{output}=sampleAt(colortex0,uv)*{scale};}}"
        )?;
    }
    writer.finish().unwrap();
    let output = directory.path().join("preview");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("pack-preview")
        .arg(archive)
        .arg(&output)
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output.join("pipeline.json"))?).unwrap();
    let passes = report["passes"].as_array().unwrap();
    assert_eq!(
        passes
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["composite1", "composite10", "final"]
    );
    assert_eq!(passes[1]["input"], "composite1");
    assert_eq!(passes[2]["input"], "composite10");
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["program"] == "composite2" && p["status"] == "blocked")
    );
    for pass in passes {
        let text = std::fs::read_to_string(output.join(pass["file"].as_str().unwrap()))?;
        let module = naga::front::wgsl::parse_str(&text).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
    Ok(())
}

#[test]
fn preview_uses_the_pack_color_curve_when_fullscreen_vertex_work_is_unavailable() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("legacy-tone-mapping.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for (file, source) in [
        ("shaders.properties", "screen=GRADE EXTRA\n"),
        (
            "final.vsh",
            "#version 120\nuniform vec3 sunPosition; varying vec3 light; void main(){gl_Position=ftransform(); light=sunPosition;}",
        ),
        (
            "final.fsh",
            concat!(
                "#version 120\n#define GRADE 1.0 // [1.0 1.5]\n//#define EXTRA\n",
                "varying vec3 light; uniform sampler2D differentBuffer;\n",
                "void main(){ vec3 color=light * texture2D(differentBuffer, vec2(0.5)).rgb;\n",
                "color *= 8.0 * GRADE; const float curve = 2.5; color = clamp(pow(color,vec3(curve)),vec3(0),vec3(1));\n",
                "#ifdef EXTRA\ncolor = mix(color, light, 0.5);\n#endif\n",
                "gl_FragColor=vec4(color.rgb,1.0); }",
            ),
        ),
    ] {
        zip.start_file(
            format!("shaders/{file}"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(source.as_bytes())?;
    }
    zip.finish().unwrap();
    let run = |directory, flags: &[&str]| -> Result<_> {
        Ok(std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
            .arg("pack-preview")
            .arg(&archive)
            .arg(dir.path().join(directory))
            .args(flags)
            .output()?)
    };
    for (directory, flags) in [
        ("default", &[][..]),
        ("bright", &["--option", "GRADE=1.5"][..]),
    ] {
        let result = run(directory, flags)?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("default/pipeline.json"))?).unwrap();
    assert_eq!(report["diagnostics"][0]["mode"], "tone-mapping-only");
    assert_eq!(report["passes"][0]["input"], "scene");
    assert_ne!(
        std::fs::read(dir.path().join("default/pass-0.wgsl"))?,
        std::fs::read(dir.path().join("bright/pass-0.wgsl"))?
    );
    assert!(
        !run("missing-host", &["--option", "EXTRA=true"])?
            .status
            .success()
    );
    assert!(!dir.path().join("missing-host").exists());
    Ok(())
}

#[test]
fn preview_invalidates_blocked_producers_using_active_decimal_target_routing() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("routing.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for (name, input, directive, requirement) in [
        ("composite1", 0, "/* RENDERTARGETS:12 */", ""),
        (
            "composite2",
            0,
            "#if 0\n/* DRAWBUFFERS:0 */\n#else\n/* RENDERTARGETS:12 */\n#endif",
            "uniform float rainStrength;",
        ),
        ("composite3", 12, "/* DRAWBUFFERS:3 */", ""),
        ("final", 0, "", ""),
    ] {
        let scale = if requirement.is_empty() {
            "1.0"
        } else {
            "rainStrength"
        };
        for (ext, source) in [
            ("vsh", "#version 120\nvarying vec2 uv;void main(){uv=gl_MultiTexCoord0.xy;gl_Position=ftransform();}".to_owned()),
            ("fsh", format!("#version 120\nuniform sampler2D colortex{input};varying vec2 uv;\n{requirement}\n{directive}\nvoid main(){{{}=texture2D(colortex{input},uv)*{scale};}}", if name == "final" {"gl_FragColor"} else {"gl_FragData[0]"})),
        ] {
            writer.start_file(format!("shaders/{name}.{ext}"), zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(source.as_bytes())?;
        }
    }
    writer.finish().unwrap();
    let output = dir.path().join("preview");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("pack-preview")
        .arg(archive)
        .arg(&output)
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output.join("pipeline.json"))?).unwrap();
    assert_eq!(report["passes"].as_array().unwrap().len(), 2);
    let producer = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["program"] == "composite1")
        .unwrap();
    assert_eq!(producer["output"], "colortex12");
    assert_eq!(producer["contributes_to_final"], false);
    assert_eq!(
        report["diagnostics"].as_array().unwrap().last().unwrap()["contributes_to_final"],
        true
    );
    let blocked = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["program"] == "composite3")
        .unwrap();
    assert_eq!(blocked["status"], "blocked");
    assert_eq!(blocked["reason"], "missing input texture colortex12");
    Ok(())
}

#[test]
fn pack_plan_boolean_constant_overrides_drive_active_properties() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("constant-options.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    for (path, source) in [
        (
            "shaders.properties",
            "screen=FILTER\n#if FILTER\nbufferObject.0=16\n#endif\nprogram.world0/composite.enabled=FILTER\n",
        ),
        (
            "composite.fsh",
            "#version 120\nconst bool FILTER = false; // [false true]\nvoid main(){gl_FragColor=vec4(1.);}",
        ),
    ] {
        writer
            .start_file(
                format!("shaders/{path}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(source.as_bytes())?;
    }
    writer.finish().unwrap();
    for (value, enabled) in [("true", true), ("false", false)] {
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
            .arg("pack-plan")
            .arg(&archive)
            .arg("--option")
            .arg(format!("FILTER={value}"))
            .output()?;
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(report["directories"][0]["programs"][0]["enabled"], enabled);
        assert_eq!(
            report["resources"]["buffers"].as_array().unwrap().len(),
            usize::from(enabled)
        );
        if enabled {
            assert!(
                report["directories"][0]["programs"][0]["stages"][0]["declarations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["source"]
                        .as_str()
                        .is_some_and(|s| s.contains("FILTER = true")))
            );
        }
    }
    Ok(())
}

/// Hosts compare this table with their own before reading any artifact. A
/// version change here must be matched in the host (Oxide: `debug_shaders::abi`).
#[test]
fn abi_command_prints_the_host_contract() -> Result<()> {
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("abi")
        .output()?;
    assert!(result.status.success());
    let table: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        table,
        serde_json::json!({
            "final": "prism-final-v1",
            "debug_chain": "prism-debug-chain-v1",
            "pack_plan": "prism-pack-plan-v1",
            "explicit_pack": "prism-explicit-pack-v1",
            "pack_report": "prism-pack-report-v1",
            "vertex_offset": "chunkOffset",
            "mc_version": "10703",
        })
    );
    Ok(())
}

/// Hosts take each draw hook's program and a directive-less fragment's
/// outputs from the plan instead of repeating the loader rules.
#[test]
fn pack_plan_reports_geometry_fallbacks_and_fragment_outputs() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("owned-hooks-fixture.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive)?);
    let vertex = "#version 120\nvoid main(){gl_Position=ftransform();}";
    for (path, source) in [
        ("gbuffers_basic.vsh", vertex),
        (
            "gbuffers_basic.fsh",
            "#version 120\nvoid main(){gl_FragData[0]=vec4(1);\n// gl_FragData[5] is commented out\ngl_FragData [ 1 ] = vec4(0);}",
        ),
        ("gbuffers_textured.vsh", vertex),
        (
            "gbuffers_textured.fsh",
            "#version 120\n/* DRAWBUFFERS:02 */\nvoid main(){gl_FragData[0]=vec4(1);gl_FragData[1]=vec4(0);}",
        ),
        // A lone fragment stage is not a usable program.
        (
            "gbuffers_skybasic.fsh",
            "#version 120\nvoid main(){gl_FragData[0]=vec4(1);}",
        ),
    ] {
        writer
            .start_file(
                format!("shaders/{path}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(source.as_bytes())?;
    }
    writer.finish().unwrap();
    let output = dir.path().join("plan.json");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_prism-cli"))
        .arg("pack-plan")
        .arg(&archive)
        .arg("--output")
        .arg(&output)
        .output()?;
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let plan: serde_json::Value = serde_json::from_slice(&std::fs::read(output)?).unwrap();
    let root = &plan["directories"][0];
    assert_eq!(root["directory"], "");
    let hooks = &root["geometry_programs"];
    assert_eq!(hooks["gbuffers_skybasic"], "gbuffers_basic");
    assert_eq!(hooks["gbuffers_clouds"], "gbuffers_textured");
    assert_eq!(hooks["gbuffers_terrain"], "gbuffers_textured");
    assert_eq!(hooks["gbuffers_water"], "gbuffers_textured");
    assert_eq!(hooks["gbuffers_line"], "gbuffers_basic");
    assert_eq!(hooks.as_object().unwrap().len(), 20);
    let fragment = |program: &str| {
        root["programs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == program)
            .unwrap()["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stage| stage["path"].as_str().unwrap().ends_with(".fsh"))
            .unwrap()
            .clone()
    };
    let basic = fragment("gbuffers_basic");
    assert!(basic["draw_buffers"].is_null());
    assert_eq!(basic["fragment_data"], serde_json::json!([0, 1]));
    let textured = fragment("gbuffers_textured");
    assert_eq!(
        textured["draw_buffers"]["targets"],
        serde_json::json!([0, 2])
    );
    assert_eq!(textured["fragment_data"], serde_json::json!([0, 1]));
    Ok(())
}
