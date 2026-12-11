//! Partial native-scene preview export. Every program is considered; only stages
//! satisfying the restricted image-pass ABI are exported. No pack compatibility claim.
use prism_api::ShaderBackend;
use prism_core::{Error, Result, ShaderStage};
use prism_minecraft::shaderpack::Shaderpack;
use prism_parser::{ParseOptions, Source};
use serde_json::json;
use std::{collections::BTreeMap, path::Path};

fn artifact(glsl: String) -> Result<Vec<u8>> {
    let module = prism_compiler::compile(
        Source::inline(glsl),
        ShaderStage::Fragment,
        &ParseOptions::default(),
    )?;
    let artifact = prism_backend_wgsl::WgslCompiler.compile(&module)?;
    let mut source = crate::abi::final_header();
    source.extend(artifact.bytes);
    Ok(source)
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    let archive = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing ZIP path"))?;
    let output_directory = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing output directory"))?;
    let mut dimension = "world0".to_owned();
    let mut profile = None;
    let mut options = BTreeMap::new();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::new("cli", format!("missing value for {flag}")))?;
        match flag.as_str() {
            "--dimension" => dimension = value,
            "--profile" => profile = Some(value),
            "--option" => {
                let (name, value) = crate::parse_option(&value)?;
                options.insert(name, value);
            }
            _ => return Err(Error::new("cli", format!("unknown option {flag}"))),
        }
    }
    let pack = Shaderpack::open(archive)?;
    let settings = pack.resolve_settings(
        BTreeMap::from([
            ("MC_VERSION".into(), crate::abi::MC_VERSION.into()),
            ("MC_RENDER_QUALITY".into(), "1.0".into()),
        ]),
        profile.as_deref(),
        options,
    )?;
    let properties = pack.properties(&settings)?;
    let pack = pack.configured(&settings)?;
    let programs = pack.programs_for_dimension(&dimension, &properties, &settings)?;
    let environment = settings.shader_environment();
    let mut passes = Vec::new();
    let mut artifacts = Vec::new();
    let mut diagnostics = Vec::new();
    let mut tone_mapping_only = false;
    // Explicit approximation for preview: the ordinary rendered image seeds the
    // two conventional scene aliases. Other textures/uniforms are never invented.
    let mut available = BTreeMap::from([
        ("colortex0".to_owned(), "scene".to_owned()),
        ("colortex1".to_owned(), "scene".to_owned()),
    ]);
    for program in programs {
        let attempt = (|| -> Result<_> {
            if !program.enabled {
                return Err(Error::new("preview", "disabled by pack properties"));
            }
            if !program.compute.is_empty() {
                return Err(Error::new("preview", "compute/storage execution required"));
            }
            if !(program.name.starts_with("composite")
                || program.name.starts_with("deferred")
                || program.name == "final")
            {
                return Err(Error::new(
                    "preview",
                    "geometry, shadow or setup execution required",
                ));
            }
            if program.stages.keys().any(|s| s != "vsh" && s != "fsh") {
                return Err(Error::new(
                    "preview",
                    "geometry/tessellation stages required",
                ));
            }
            let blend = format!("blend.{}", program.name);
            let blend_target = format!("{blend}.");
            if properties.values.iter().any(|(key, value)| {
                (key == &blend || key.starts_with(&blend_target)) && value != "off"
            }) {
                return Err(Error::new("preview", "custom blending state required"));
            }
            let vertex = program
                .stages
                .get("vsh")
                .ok_or_else(|| Error::new("preview", "missing vertex stage"))?;
            let fragment = program
                .stages
                .get("fsh")
                .ok_or_else(|| Error::new("preview", "missing fragment stage"))?;
            let vertex = pack.preprocess(vertex, &environment)?;
            // A canonical fullscreen quad has no additional stage outputs or
            // host-dependent vertex work. Anything more complex requires a port.
            let compact = vertex.split_whitespace().collect::<String>();
            let assignment = compact
                .split_once("voidmain(){")
                .and_then(|(_, body)| body.strip_suffix('}'))
                .and_then(|body| body.split_once('='));
            let supported = [
                "gl_MultiTexCoord0.xy;gl_Position=ftransform();",
                "(gl_TextureMatrix[0]*gl_MultiTexCoord0).xy;gl_Position=ftransform();",
                "gl_MultiTexCoord0.xy;gl_Position=gl_Vertex;",
            ];
            let Some((uv, _)) = assignment.filter(|(uv, rest)| {
                supported.contains(rest)
                    && !uv.is_empty()
                    && uv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }) else {
                if program.name == "final"
                    && let Some(glsl) = pack.convert_tonemap_preview(fragment, &environment)?
                {
                    let source = artifact(glsl)?;
                    tone_mapping_only = true;
                    return Ok(("scene".into(), None, source, false));
                }
                return Err(Error::new(
                    "preview",
                    "fullscreen vertex semantics require porting",
                ));
            };
            let (converted, output, mipmaps) =
                pack.convert_preview_fragment(fragment, &environment)?;
            let tokens = prism_parser::lex(&converted.glsl)?;
            let words: Vec<_> = tokens
                .iter()
                .map(|t| &converted.glsl[t.span.clone()])
                .collect();
            if !words
                .windows(4)
                .any(|words| words == ["in", "vec2", uv, ";"])
            {
                return Err(Error::new("preview", "vertex/fragment UV mismatch"));
            }
            let input = converted
                .scene_texture
                .as_ref()
                .map(|name| {
                    available.get(name).cloned().ok_or_else(|| {
                        Error::new("preview", format!("missing input texture {name}"))
                    })
                })
                .transpose()?
                .unwrap_or_else(|| "scene".into());
            Ok((input, output, artifact(converted.glsl)?, mipmaps))
        })();
        match attempt {
            Ok((input, output, source, mipmaps)) => {
                let file = format!("pass-{}.wgsl", passes.len());
                passes
                    .push(json!({"name":program.name,"file":file,"input":input,"mipmaps":mipmaps}));
                artifacts.push((file, source));
                if let Some(output) = &output {
                    available.insert(output.clone(), program.name.clone());
                }
                let mut diagnostic = json!({"program":program.name,"stages":program.stages,"status":"preview-pass","input":input,"output":output,"mipmaps":mipmaps});
                if program.name == "final" && tone_mapping_only {
                    diagnostic["mode"] = json!("tone-mapping-only");
                }
                diagnostics.push(diagnostic);
            }
            Err(e) => {
                if program.enabled
                    && let Some(fragment) = program.stages.get("fsh")
                {
                    match pack.draw_buffers(fragment, &environment) {
                        Ok(Some(routing)) => {
                            for index in routing.targets {
                                let alias = format!("colortex{index}");
                                if index <= 1 {
                                    available.insert(alias, "scene".into());
                                } else {
                                    available.remove(&alias);
                                }
                            }
                        }
                        // Unknown writes must not leave an older intermediate
                        // looking like the result of this blocked producer.
                        Ok(None) | Err(_) => available
                            .retain(|alias, _| alias == "colortex0" || alias == "colortex1"),
                    }
                }
                diagnostics.push(json!({"program":program.name,"stages":program.stages,"status":if program.enabled {"blocked"}else{"disabled-by-pack-settings"},"phase":e.phase,"reason":e.message}));
            }
        }
    }
    // A visible final output is mandatory: a bloom/depth/data branch must never
    // accidentally become the backbuffer when downstream compositing is missing.
    if passes.last().is_none_or(|p| p["name"] != "final") {
        return Err(Error::new(
            "preview",
            format!(
                "final: {}; all program diagnostics: {}",
                diagnostics
                    .iter()
                    .find(|d| d["program"] == "final")
                    .and_then(|d| d["reason"].as_str())
                    .unwrap_or("no runnable final output"),
                serde_json::to_string(&diagnostics).map_err(|e| Error::new("preview", e))?
            ),
        ));
    }
    let mut contributing = std::collections::BTreeSet::from(["final".to_owned()]);
    for pass in passes.iter().rev() {
        if contributing.contains(pass["name"].as_str().expect("generated pass name")) {
            let input = pass["input"].as_str().expect("generated pass input");
            if input != "scene" {
                contributing.insert(input.to_owned());
            }
        }
    }
    for diagnostic in &mut diagnostics {
        if diagnostic["status"] == "preview-pass" {
            diagnostic["contributes_to_final"] = json!(
                contributing.contains(
                    diagnostic["program"]
                        .as_str()
                        .expect("generated program name")
                )
            );
        }
    }
    let target = Path::new(&output_directory);
    std::fs::create_dir(target)?;
    let result = (|| -> Result<()> {
        for (file, source) in artifacts {
            std::fs::write(target.join(file), source)?;
        }
        let report = json!({"abi":crate::abi::DEBUG_CHAIN,"dimension":dimension,"profile":profile,"stage_local_options":settings.stage_local_options,"passes":passes,"diagnostics":diagnostics,"scope":"Partial LDR native-scene preview. colortex0/1 initially use the ordinary renderer image. Missing geometry, lighting, storage, history and upstream effects are not reproduced."});
        std::fs::write(
            target.join("pipeline.json"),
            serde_json::to_vec_pretty(&report).map_err(|e| Error::new("preview", e))?,
        )?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(target);
    }
    result
}
