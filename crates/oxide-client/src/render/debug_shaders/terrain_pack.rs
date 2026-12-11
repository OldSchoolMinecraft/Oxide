//! Build the explicit Prism import contract for the terrain-only renderer.
use super::PackOptions;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
};

/// The sky pass. Its program follows the pack's geometry fallback chain.
pub const SKY: &str = "sky";
/// The sunrise and sunset fan, on the sky hook, drawn before the sun.
pub const SUNRISE: &str = "sunrise";
/// The stars, on the sky hook, drawn after the moon.
pub const STARS: &str = "stars";
/// The sun and moon pass, on the `gbuffers_skytextured` hook and its fallbacks.
pub const CELESTIAL: &str = "celestial";
/// The entity pass, on the `gbuffers_entities` hook and its fallbacks.
pub const ENTITIES: &str = "entities";
/// A spider's eyes, on the `gbuffers_spidereyes` hook and its fallbacks.
pub const SPIDER_EYES: &str = "spider_eyes";
/// Sign text, on the block-entity hook, which the contract requires to fall
/// back to the terrain program.
pub const SIGN_TEXT: &str = "sign_text";
/// Name tags, on the entity hook, in RenderLiving.renderLivingLabel's three
/// states. First what shows through walls: the background and faint glyphs,
/// blended, with no depth test.
pub const LABELS_GHOST: &str = "labels_ghost";
/// A sneaking player's background: depth tested, not written.
pub const LABELS_BACK: &str = "labels_back";
/// The plain glyphs: depth tested and written.
pub const LABELS: &str = "labels";
/// Lightning bolts, on the `gbuffers_lightning` hook, which falls back to
/// the entity program.
pub const LIGHTNING: &str = "lightning";
/// The first-person arm and held item, on the `gbuffers_hand` hook.
pub const HAND: &str = "hand";
/// Particles. OptiFine draws them with `gbuffers_textured`; a pack that ships
/// Iris's `gbuffers_particles` gets that instead.
pub const PARTICLES: &str = "particles";
/// The block outline and the fishing line, on the `gbuffers_line` hook and
/// its fallbacks, where Beta draws them with the eye out of water: after
/// the translucent pass.
pub const LINES: &str = "lines";
/// The same program where Beta draws them with the eye in water: before it.
pub const LINES_EARLY: &str = "lines_early";
/// Rain and snow, on the `gbuffers_weather` hook.
pub const WEATHER: &str = "weather";

/// One pass of the frame, in execution order.
struct Slot {
    /// The pass name in the manifest and the renderer.
    name: &'static str,
    /// A draw hook resolved through the plan's fallback chain. `None` uses the
    /// pack program with the pass's own name.
    hook: Option<&'static str>,
    required: bool,
    /// Draws scene geometry into the shared G-buffers before the composites.
    gbuffer: bool,
}

const fn slot(name: &'static str, required: bool, gbuffer: bool) -> Slot {
    Slot {
        name,
        hook: None,
        required,
        gbuffer,
    }
}

const SLOTS: [Slot; 24] = [
    slot("shadow", true, false),
    Slot {
        name: SKY,
        hook: Some("gbuffers_skybasic"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: SUNRISE,
        hook: Some("gbuffers_skybasic"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: CELESTIAL,
        hook: Some("gbuffers_skytextured"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: STARS,
        hook: Some("gbuffers_skybasic"),
        required: false,
        gbuffer: true,
    },
    slot("gbuffers_terrain", true, true),
    Slot {
        name: SIGN_TEXT,
        hook: Some("gbuffers_block"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: ENTITIES,
        hook: Some("gbuffers_entities"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: SPIDER_EYES,
        hook: Some("gbuffers_spidereyes"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: LABELS_GHOST,
        hook: Some("gbuffers_entities"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: LABELS_BACK,
        hook: Some("gbuffers_entities"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: LABELS,
        hook: Some("gbuffers_entities"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: LIGHTNING,
        hook: Some("gbuffers_lightning"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: PARTICLES,
        hook: Some("gbuffers_textured"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: HAND,
        hook: Some("gbuffers_hand"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: LINES_EARLY,
        hook: Some("gbuffers_line"),
        required: false,
        gbuffer: true,
    },
    slot("gbuffers_water", false, true),
    Slot {
        name: LINES,
        hook: Some("gbuffers_line"),
        required: false,
        gbuffer: true,
    },
    Slot {
        name: WEATHER,
        hook: Some("gbuffers_weather"),
        required: false,
        gbuffer: true,
    },
    slot("composite", false, false),
    slot("composite1", true, false),
    slot("composite2", false, false),
    slot("composite3", false, false),
    slot("final", true, false),
];
const ATTRIBUTES: [(&str, &str); 5] = [
    ("position", "vec4"),
    ("vertexNormal", "vec3"),
    ("vertexColor", "vec4"),
    ("texcoord0", "vec4"),
    ("lightcoord", "vec4"),
];

pub const SHADOW_DEPTH: &str = "shadow_depth";
pub const SHADOW_RAW: &str = "shadow_raw";
pub const OPAQUE_DEPTH: &str = "opaque_depth_raw";
pub const SCENE_DEPTH: &str = "scene_depth_raw";
pub const SURFACE: &str = "surface";

pub(crate) struct Program {
    /// The pack program that supplied this pass, after fallback.
    pub source: String,
    pub info: Value,
    pub vertex: String,
    pub fragment: String,
    pub sampling: ColorSampling,
}

pub(crate) struct ColorSampling {
    pub mipmaps: BTreeSet<String>,
    pub linear: BTreeSet<String>,
}

pub(crate) struct Pack {
    pub programs: Vec<Program>,
    pub formats: BTreeMap<String, String>,
    pub loaded_outputs: BTreeMap<String, String>,
    /// False when the pack's `clouds` property turns vanilla clouds off.
    pub native_clouds: bool,
    /// The pack's `clouds=fancy` (true) or `clouds=fast`, which takes the
    /// place of the player's own setting.
    pub fancy_clouds: Option<bool>,
    pub shadow: Shadow,
    pub noise_size: u32,
    pub smoothing: Smoothing,
}

pub(crate) struct Smoothing {
    pub eye: f32,
    pub wet: f32,
    pub dry: f32,
}

pub(crate) struct Shadow {
    pub size: u32,
    pub distance: f32,
    pub interval: f32,
    pub sun_rotation: f32,
    pub fov: Option<f32>,
    pub draw_terrain: bool,
    pub draw_entities: bool,
    /// The player casts although other entities do not (`shadowPlayer` with
    /// `shadowEntities` off).
    pub draw_player: bool,
    pub draw_translucent: bool,
    /// `shadowBlockEntities`. Beta's one block entity with a renderer of
    /// its own in the chunk mesh is the sign: its board and post.
    pub draw_block_entities: bool,
    /// Terrain casters outside this half-size box around the camera are
    /// skipped. `None` skips none.
    pub terrain_range: Option<f32>,
    /// The same for entity casters.
    pub entity_range: Option<f32>,
    /// `shadow.culling` is unset, `true` or `reversed`: terrain casters are
    /// also tested against the view frustum swept toward the light.
    pub plane_culling: bool,
    /// `shadow.culling=reversed`: casters touching this half-size box around
    /// the camera skip that test.
    pub keep_range: Option<f32>,
    pub mipmaps: BTreeSet<String>,
    pub linear: BTreeSet<String>,
}

fn run(command: &mut Command) -> Result<()> {
    let result = command.output().context("Starting Prism compiler")?;
    ensure!(
        result.status.success(),
        "Prism compilation failed: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}

impl Pack {
    pub(super) fn load(
        cli: &Path,
        archive: &Path,
        work: &Path,
        dimension: i8,
        options: &PackOptions,
    ) -> Result<Self> {
        let report_path = work.join("plan.json");
        let mut command = Command::new(cli);
        command
            .arg("pack-plan")
            .arg(archive)
            .arg("--output")
            .arg(&report_path);
        options.apply(&mut command);
        run(&mut command)?;
        // The detailed plan contains every source directory, including programs outside
        // this host contract. Limit the amount read back from the compiler.
        use std::io::Read;
        let mut plan = Vec::new();
        std::fs::File::open(report_path)?
            .take(32 * 1024 * 1024 + 1)
            .read_to_end(&mut plan)?;
        ensure!(plan.len() <= 32 * 1024 * 1024, "Prism plan exceeds 32 MiB");
        let report: Value = serde_json::from_slice(&plan)?;
        let Contract {
            manifest,
            sources,
            sampling,
            shadow,
            noise_size,
            smoothing,
            loaded_outputs,
            native_clouds,
            fancy_clouds,
        } = contract(&report, dimension, options)?;
        let spec = work.join("import.json");
        std::fs::write(&spec, serde_json::to_vec(&manifest)?)?;
        let output = work.join("linked");
        run(Command::new(cli)
            .arg("pack-import")
            .arg(archive)
            .arg(spec)
            .arg(&output))?;
        let reflection: Value = serde_json::from_str(&super::text(&output.join("manifest.json"))?)?;
        ensure!(
            reflection["abi"] == super::abi::EXPLICIT_PACK,
            "Unexpected Prism pipeline ABI"
        );
        ensure!(
            reflection["attachments"] == manifest["attachments"],
            "Prism changed attachment formats"
        );
        let passes = reflection["passes"]
            .as_array()
            .context("Missing linked programs")?;
        let expected = manifest["passes"]
            .as_array()
            .context("Missing planned programs")?;
        ensure!(
            passes.len() == expected.len(),
            "Prism returned an incomplete program set"
        );
        let programs = passes
            .iter()
            .zip(expected)
            .zip(sampling.into_iter().zip(sources))
            .enumerate()
            .map(|(index, ((info, expected), (sampling, source)))| {
                for field in ["name", "reads", "writes"] {
                    ensure!(
                        info[field] == expected[field],
                        "Prism changed the planned program {field}"
                    );
                }
                Ok(Program {
                    source,
                    info: info.clone(),
                    vertex: super::text(&output.join(format!("pass-{index}.vert.wgsl")))?,
                    fragment: super::text(&output.join(format!("pass-{index}.frag.wgsl")))?,
                    sampling,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            programs,
            formats: serde_json::from_value(reflection["attachments"].clone())?,
            loaded_outputs,
            native_clouds,
            fancy_clouds,
            shadow,
            noise_size,
            smoothing,
        })
    }
}

fn color_slot(name: &str) -> Option<usize> {
    [
        "gcolor",
        "gdepth",
        "gnormal",
        "composite",
        "gaux1",
        "gaux2",
        "gaux3",
        "gaux4",
    ]
    .iter()
    .position(|alias| *alias == name)
    .or_else(|| name.strip_prefix("colortex")?.parse().ok())
    .filter(|&index| index < 8)
}

fn color_format(value: &Value) -> Result<&'static str> {
    Ok(match value.as_str() {
        None | Some("RGBA8" | "RGB8") => "rgba8unorm",
        // WebGPU lacks RGB16 render targets. Keep four channels and use the
        // guaranteed float render format so the lighting chain can store HDR.
        Some("RGB16" | "RGBA16" | "RGBA16F" | "RGB16F") => "rgba16float",
        Some("R11F_G11F_B10F") => "rg11b10ufloat",
        Some(other) => bail!("Unsupported Prism color format {other}"),
    })
}

fn constant<'a>(directory: &'a Value, name: &str) -> &'a Value {
    &directory["pack_constant_winners"][name]["declaration"]["value"]
}

struct Contract {
    manifest: Value,
    /// The pack program behind each pass, in pass order.
    sources: Vec<String>,
    sampling: Vec<ColorSampling>,
    shadow: Shadow,
    noise_size: u32,
    smoothing: Smoothing,
    loaded_outputs: BTreeMap<String, String>,
    native_clouds: bool,
    fancy_clouds: Option<bool>,
}

fn contract(report: &Value, dimension: i8, options: &PackOptions) -> Result<Contract> {
    ensure!(
        report["schema"] == super::abi::PACK_PLAN,
        "Unexpected Prism plan ABI"
    );
    ensure!(
        report["environment"]["MC_VERSION"] == super::abi::MC_VERSION,
        "Prism planned the pack for another Minecraft version"
    );
    let directories = report["directories"]
        .as_array()
        .context("Missing pack directories")?;
    let empty = Value::Null;
    let find_directory = |name: &str| {
        directories
            .iter()
            .find(|directory| directory["directory"] == name)
            .unwrap_or(&empty)
    };
    let selector = format!("world{dimension}");
    let selected = find_directory(&selector);
    let directory = if selected.is_null() && dimension == 0 {
        find_directory("")
    } else {
        selected
    };
    ensure!(
        !directory.is_null(),
        "Terrain pipeline has no {selector} program directory"
    );
    let setting = |name| constant(directory, name);
    let flag = |name| setting(name).as_bool().unwrap_or(false);
    let shadow_properties = &report["shadow_properties"];
    let shadow_enabled = shadow_properties["enabled"].as_bool().unwrap_or(true);
    let shadow_distance = setting("shadowDistance").as_f64().unwrap_or(120.) as f32;
    // Iris's ShadowRenderer.createShadowFrustum (re-read 2026-12-11): a
    // positive shadowDistanceRenderMul bounds casters to a box of
    // shadowDistance times it around the camera. `shadow.culling=false` does
    // no more than that. The other modes also drop what cannot cast into the
    // view (`prism_terrain::shadow_planes`), and `reversed` keeps whatever
    // touches the box of voxelDistance times the multiplier.
    let multiplier = setting("shadowDistanceRenderMul")
        .as_f64()
        .filter(|multiplier| *multiplier > 0.);
    let bounded = multiplier.map(|multiplier| shadow_distance * multiplier as f32);
    let terrain_range = bounded;
    let plane_culling = shadow_properties["culling"] != "distance";
    let keep_range = (shadow_properties["culling"] == "reversed")
        .then(|| setting("voxelDistance").as_f64())
        .flatten()
        .zip(multiplier)
        .map(|(voxel, multiplier)| (voxel * multiplier) as f32);
    // entityShadowDistanceMul scales that box for entities. Iris ignores it
    // at 1, below 0, and when the terrain multiplier is not positive.
    let entity_range = match (bounded, setting("entityShadowDistanceMul").as_f64()) {
        (Some(bounded), Some(multiplier)) if multiplier >= 0. && multiplier != 1. => {
            Some(bounded * multiplier as f32)
        }
        _ => terrain_range,
    };
    let shadow = Shadow {
        size: setting("shadowMapResolution")
            .as_u64()
            .unwrap_or(1024)
            .try_into()?,
        distance: shadow_distance,
        interval: setting("shadowIntervalSize").as_f64().unwrap_or(0.) as f32,
        sun_rotation: setting("sunPathRotation").as_f64().unwrap_or(0.) as f32,
        fov: setting("shadowMapFov").as_f64().map(|fov| fov as f32),
        draw_terrain: shadow_properties["enabled"].as_bool().unwrap_or(true)
            && shadow_properties["terrain"].as_bool().unwrap_or(true),
        draw_entities: shadow_enabled && shadow_properties["entities"].as_bool().unwrap_or(true),
        // Iris draws the player alone only when entities are off.
        draw_player: shadow_enabled
            && !shadow_properties["entities"].as_bool().unwrap_or(true)
            && shadow_properties["player"].as_bool().unwrap_or(false),
        draw_translucent: shadow_properties["enabled"].as_bool().unwrap_or(true)
            && shadow_properties["translucent"].as_bool().unwrap_or(true),
        draw_block_entities: shadow_enabled
            && shadow_properties["block_entities"]
                .as_bool()
                .unwrap_or(true),
        terrain_range,
        entity_range,
        plane_culling,
        keep_range,
        mipmaps: [
            (SHADOW_DEPTH, flag("shadowtex0Mipmap")),
            (SHADOW_RAW, flag("shadowtex1Mipmap")),
            ("shadowcolor0", flag("shadowcolor0Mipmap")),
            ("shadowcolor1", flag("shadowcolor1Mipmap")),
        ]
        .into_iter()
        .filter_map(|(name, enabled)| enabled.then_some(name.into()))
        .collect(),
        linear: [
            (
                SHADOW_DEPTH,
                flag("shadowHardwareFiltering") || flag("shadowHardwareFiltering0"),
            ),
            (SHADOW_RAW, !flag("shadowtex1Nearest")),
            ("shadowcolor0", !flag("shadowcolor0Nearest")),
            ("shadowcolor1", !flag("shadowcolor1Nearest")),
        ]
        .into_iter()
        .filter_map(|(name, enabled)| enabled.then_some(name.into()))
        .collect(),
    };
    let half_life = |name, fallback| setting(name).as_f64().unwrap_or(fallback) as f32 * 0.1;
    let smoothing = Smoothing {
        eye: half_life("eyeBrightnessHalflife", 10.),
        wet: half_life("wetnessHalflife", 600.),
        dry: half_life("drynessHalflife", 200.),
    };
    let noise_size = setting("noiseTextureResolution")
        .as_u64()
        .unwrap_or(64)
        .try_into()?;
    let mut formats = BTreeMap::from([
        ("atlas".into(), "rgba8unorm"),
        ("normals".into(), "rgba8unorm"),
        ("specular".into(), "rgba8unorm"),
        ("lightmap".into(), "rgba8unorm"),
        ("noisetex".into(), "rgba8unorm"),
        ("shadowcolor0".into(), "rgba8unorm"),
        ("shadowcolor1".into(), "rgba8unorm"),
        (SHADOW_DEPTH.into(), "depth32float"),
        (SHADOW_RAW.into(), "r32float"),
        (OPAQUE_DEPTH.into(), "r32float"),
        (SCENE_DEPTH.into(), "r32float"),
        (SURFACE.into(), "rgba8unorm"),
    ]);
    let mut external = BTreeSet::from([
        "atlas".into(),
        "normals".into(),
        "specular".into(),
        "lightmap".into(),
        "noisetex".into(),
        SHADOW_DEPTH.into(),
        SHADOW_RAW.into(),
        OPAQUE_DEPTH.into(),
        SCENE_DEPTH.into(),
    ]);
    let mut latest = Vec::new();
    let mut color_formats = Vec::new();
    for index in 0..8 {
        let name = format!("color{index}_clear");
        let format = color_format(constant(directory, &format!("colortex{index}Format")))?;
        color_formats.push(format);
        formats.insert(name.clone(), format);
        external.insert(name.clone());
        latest.push(name);
    }
    let find_program = |directory: &Value, name: &str| -> Option<Value> {
        directory["programs"]
            .as_array()?
            .iter()
            .find(|p| p["name"] == name)
            .cloned()
    };
    // Nothing here loads pack textures, images or buffers yet. Refuse the pack
    // so the native renderer stays, instead of binding stand-ins.
    for kind in ["textures", "images", "buffers"] {
        ensure!(
            report["resources"][kind]
                .as_array()
                .is_none_or(|declared| declared.is_empty()),
            "Terrain pipeline cannot load the pack's custom {kind}"
        );
    }
    let hooks = directory["geometry_programs"]
        .as_object()
        .context("prism-cli predates geometry fallback reporting; rebuild it")?;
    // Chests, signs and other block entities are chunk geometry here, drawn
    // by the terrain pass. That is the pack's own choice only while its
    // block-entity hook falls back to the terrain program.
    ensure!(
        hooks.get("gbuffers_block").and_then(Value::as_str) == Some("gbuffers_terrain"),
        "Terrain pipeline draws block entities with gbuffers_terrain, but the pack has its own gbuffers_block"
    );
    let mut passes = Vec::new();
    let mut sources = Vec::new();
    let mut loaded_outputs = BTreeMap::new();
    // The first G-buffer pass to write a colour buffer owns its image. Later
    // G-buffer passes draw into the same image instead of a new version.
    let mut gbuffer_owner: [Option<String>; 8] = Default::default();
    let mut sampling = Vec::new();
    let mut after: Option<&str> = None;
    for Slot {
        name,
        hook,
        required,
        gbuffer: shared,
    } in SLOTS
    {
        // Iris added gbuffers_particles; OptiFine has no such program and uses
        // gbuffers_textured. A pack written for Iris ships its own.
        let hook = hook.map(|hook| {
            if name == PARTICLES
                && hooks.get("gbuffers_particles").and_then(Value::as_str)
                    == Some("gbuffers_particles")
            {
                "gbuffers_particles"
            } else {
                hook
            }
        });
        let source = match hook {
            Some(hook) => match hooks.get(hook).and_then(Value::as_str) {
                Some(program) => program,
                None => continue,
            },
            None => name,
        };
        let entry = find_program(directory, source);
        if !required && entry.as_ref().is_none_or(|p| p["enabled"] == false) {
            continue;
        }
        let entry = entry.with_context(|| format!("Terrain pipeline needs {name}"))?;
        ensure!(
            entry["enabled"] == true,
            "Terrain pipeline needs enabled {name}"
        );
        let fragment = entry["graphics"]["fsh"]
            .as_str()
            .context("Missing fragment stage")?;
        let vertex = entry["graphics"]["vsh"]
            .as_str()
            .context("Missing vertex stage")?;
        let stages = entry["stages"].as_array().context("Missing stage plan")?;
        ensure!(
            stages.len() == 2
                && stages
                    .iter()
                    .all(|stage| stage["status"] == "preprocessed-only"),
            "Expected two preprocessed graphics stages for {name}"
        );
        let stage = stages
            .iter()
            .find(|stage| stage["path"] == fragment)
            .context("Missing fragment plan")?;
        let mut attributes: Map<_, _> = ATTRIBUTES
            .iter()
            .enumerate()
            .map(|(location, (name, ty))| {
                (name.to_string(), json!({"type":ty, "location":location}))
            })
            .collect();
        let mut uniforms = Map::new();
        for (u, ty) in [
            ("modelViewMatrix", "mat4"),
            ("projectionMatrix", "mat4"),
            ("normalMatrix", "mat3"),
            ("textureMatrix0", "mat4"),
            ("textureMatrix1", "mat4"),
            ("fixedFogColor", "vec4"),
            ("fogStart", "float"),
            ("fogEnd", "float"),
            ("fogDensity", "float"),
            ("fogScale", "float"),
        ] {
            uniforms.insert(u.into(), json!(ty));
        }
        // The passes that draw chunk and water meshes, whose vertices are
        // world positions: the converter adds this offset to `gl_Vertex`.
        if matches!(name, "shadow" | "gbuffers_terrain" | "gbuffers_water") {
            uniforms.insert(super::abi::VERTEX_OFFSET.into(), json!("vec3"));
        }
        let gbuffer = name == "gbuffers_terrain";
        let mut reads = BTreeMap::new();
        let mut varyings = Map::new();
        let mut next_varying = 0;
        for source in stages
            .iter()
            .filter_map(|s| s["declarations"].as_array())
            .flatten()
        {
            let mut words = source["source"]
                .as_str()
                .context("Missing stage declaration")?
                .split(|c: char| c.is_whitespace() || matches!(c, ';' | ','))
                .filter(|word| !word.is_empty());
            let qualifier = words.next().unwrap_or_default();
            if !matches!(qualifier, "uniform" | "attribute" | "varying") {
                continue;
            }
            let ty = words.next().context("Missing declaration type")?;
            for ident in words {
                match qualifier {
                    "uniform" if ty.starts_with("sampler") => {
                        let attachment = if let Some(index) = color_slot(ident) {
                            latest[index].as_str()
                        } else {
                            match ident {
                                "tex" | "texture" | "gtexture" => "atlas",
                                "normals" | "specular" | "lightmap" | "noisetex" => ident,
                                "shadow" | "shadowtex0" if ty == "sampler2DShadow" => SHADOW_DEPTH,
                                "shadowtex1" | "watershadow" => SHADOW_RAW,
                                "shadowcolor" | "shadowcolor0" => "shadowcolor0",
                                "shadowcolor1" => "shadowcolor1",
                                "depthtex0" | "gdepthtex" => SCENE_DEPTH,
                                "depthtex1" => OPAQUE_DEPTH,
                                _ => bail!("Terrain pipeline has no resource for {name}.{ident}"),
                            }
                        };
                        reads.insert(ident, attachment.to_owned());
                    }
                    "uniform" => {
                        uniforms.insert(ident.into(), json!(ty));
                    }
                    "attribute" if ident == "mc_Entity" && ty == "vec4" => {
                        attributes.insert(ident.into(), json!({"type":ty, "location":5}));
                    }
                    "attribute" => bail!("Terrain pipeline has no vertex data for {name}.{ident}"),
                    "varying" if !varyings.contains_key(ident) => {
                        varyings.insert(ident.into(), json!({"type":ty, "location":next_varying}));
                        next_varying += match ty {
                            "mat3" => 3,
                            "mat4" => 4,
                            _ => 1,
                        };
                    }
                    _ => {}
                }
            }
        }
        let mut mips: BTreeSet<_> = stage["loader_constants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|directive| {
                if directive["value"] != true {
                    return None;
                }
                let alias = directive["name"].as_str()?.strip_suffix("MipmapEnabled")?;
                Some(latest[color_slot(alias)?].clone())
            })
            .collect();
        let mut linear = mips.clone();
        if name == "final" {
            if let Some(buffer) = reads.get("gnormal") {
                mips.insert(buffer.clone());
                linear.insert(buffer.clone());
            }
            // SEUS final reconstructs the packed bloom tiles with four bilinear
            // taps. Expose only level zero and filter within it, independently of
            // the mipmap directives for the lighting buffers.
            if let Some(bloom) = reads
                .get("gcolor")
                .filter(|buffer| *buffer == "color0_composite3")
            {
                linear.insert(bloom.clone());
            }
        }
        let writes = match name {
            "shadow" => vec!["shadowcolor0".into(), "shadowcolor1".into()],
            "final" => vec![SURFACE.into()],
            _ => {
                let targets: Vec<usize> = match stage["draw_buffers"]["targets"].as_array() {
                    Some(targets) => targets
                        .iter()
                        .map(|target| Ok(target.as_u64().context("Invalid color target")? as usize))
                        .collect::<Result<_>>()?,
                    // Without a routing comment `gl_FragData[n]` writes buffer n.
                    // Unwritten outputs would be undefined, so require 0..=max.
                    None => {
                        let written: Vec<usize> = stage["fragment_data"]
                            .as_array()
                            .context("prism-cli predates fragment output reporting; rebuild it")?
                            .iter()
                            .filter_map(|index| Some(index.as_u64()? as usize))
                            .collect();
                        ensure!(
                            !written.is_empty() && written.iter().copied().eq(0..written.len()),
                            "{source} writes a sparse set of colour buffers without a routing comment"
                        );
                        written
                    }
                };
                targets
                    .into_iter()
                    .map(|index| {
                        ensure!(index < 8, "Invalid color target");
                        let buffer = format!("color{index}_{name}");
                        formats.insert(buffer.clone(), color_formats[index]);
                        if shared {
                            match &gbuffer_owner[index] {
                                Some(owner) => {
                                    loaded_outputs.insert(buffer.clone(), owner.clone());
                                }
                                None => gbuffer_owner[index] = Some(buffer.clone()),
                            }
                        }
                        latest[index] = buffer.clone();
                        Ok(buffer)
                    })
                    .collect::<Result<_>>()?
            }
        };
        let mut pass = json!({
            "name":name, "vertex":vertex, "fragment":fragment, "after":after.into_iter().collect::<Vec<_>>(),
            "reads":reads, "writes":writes, "uniforms":uniforms, "varyings":varyings, "attributes":attributes,
            "clip_space":if name == "final" { "opengl" } else { "opengl_offscreen" },
        });
        // Beta keeps GL_ALPHA_TEST at greater-than 0.1 for all world geometry,
        // including the translucent pass.
        if gbuffer
            || matches!(
                name,
                "shadow"
                    | "gbuffers_water"
                    | ENTITIES
                    | SIGN_TEXT
                    | LABELS_GHOST
                    | LABELS_BACK
                    | LABELS
                    | HAND
                    | PARTICLES
            )
        {
            pass["alpha_cutoff"] = json!(0.1);
        }
        // EntityRenderer.renderRainSnow lowers it: glAlphaFunc(GL_GREATER, 0.01).
        if name == WEATHER {
            pass["alpha_cutoff"] = json!(0.01);
        }
        // RenderSpider disables GL_ALPHA_TEST for the eyes. Iris, which the
        // owner chose to follow for this pass, drops only clear texels
        // (ShaderKey.ENTITIES_EYES: NON_ZERO_ALPHA, greater than 0.0001).
        if name == SPIDER_EYES {
            pass["alpha_cutoff"] = json!(0.0001);
        }
        passes.push(pass);
        sources.push(source.to_owned());
        sampling.push(ColorSampling {
            mipmaps: mips,
            linear,
        });
        after = Some(name);
    }
    let manifest = json!({
        "defines":report["environment"],
        "attachments":formats,
        "external":external,
        "passes":passes,
        "options":options.overrides,
    });
    let mut manifest = manifest;
    if let Some(profile) = &options.profile {
        manifest["profile"] = json!(profile);
    }
    Ok(Contract {
        manifest,
        sources,
        sampling,
        shadow,
        noise_size,
        smoothing,
        loaded_outputs,
        // OptiFine's `clouds=off` removes vanilla clouds; packs that set it
        // draw their own or none.
        native_clouds: report["properties"]["clouds"] != "off",
        fancy_clouds: match report["properties"]["clouds"].as_str() {
            Some("fancy") => Some(true),
            Some("fast") => Some(false),
            _ => None,
        },
    })
}
