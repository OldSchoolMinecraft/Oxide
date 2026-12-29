//! Build the explicit Prism import contract for the terrain-only renderer.
use super::overrides::{Blend, BufferSize, Overrides, Viewport};
use super::{
    PackOptions,
    prism::{Command, run},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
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
/// The block outline and the fishing line, on the `gbuffers_basic` hook and
/// its fallbacks, where Beta draws them with the eye out of water: after
/// the translucent pass.
pub const LINES: &str = "lines";
/// The same program where Beta draws them with the eye in water: before it.
pub const LINES_EARLY: &str = "lines_early";
/// Rain and snow, on the `gbuffers_weather` hook.
pub const WEATHER: &str = "weather";

/// One geometry pass of the frame, in execution order.
struct Slot {
    /// The pass name in the manifest and the renderer.
    name: &'static str,
    /// The draw hook, resolved through the plan's fallback chain.
    hook: &'static str,
    /// The stand-in program when the pack has none on the hook.
    default: &'static str,
}

const fn slot(name: &'static str, hook: &'static str, default: &'static str) -> Slot {
    Slot {
        name,
        hook,
        default,
    }
}

/// Stand-in programs: what the loaders' fixed-function path draws when a
/// pack ships no program for a hook.
const BASIC: &str = "oxide_default/basic";
const TEXTURED: &str = "oxide_default/textured";
const LIT: &str = "oxide_default/textured_lit";

/// Opaque geometry, drawn before the pack's `deferred` programs.
const OPAQUE_SLOTS: [Slot; 12] = [
    slot(SKY, "gbuffers_skybasic", BASIC),
    slot(SUNRISE, "gbuffers_skybasic", BASIC),
    slot(CELESTIAL, "gbuffers_skytextured", TEXTURED),
    slot(STARS, "gbuffers_skybasic", BASIC),
    slot("gbuffers_terrain", "gbuffers_terrain", LIT),
    slot(SIGN_TEXT, "gbuffers_block", LIT),
    slot(ENTITIES, "gbuffers_entities", LIT),
    slot(SPIDER_EYES, "gbuffers_spidereyes", TEXTURED),
    slot(LABELS_GHOST, "gbuffers_entities", LIT),
    slot(LABELS_BACK, "gbuffers_entities", LIT),
    slot(LABELS, "gbuffers_entities", LIT),
    slot(LIGHTNING, "gbuffers_lightning", TEXTURED),
];
/// Still opaque, after the entities.
const OPAQUE_SLOTS_LATE: [Slot; 2] = [
    slot(PARTICLES, "gbuffers_textured", LIT),
    slot(HAND, "gbuffers_hand", LIT),
];
/// Translucent geometry, drawn after `deferred` and before `composite`.
const TRANSLUCENT_SLOTS: [Slot; 4] = [
    // `gbuffers_line` came with 1.17, where lines are quads built from
    // `vaPosition`; a pack at this version draws lines with `gbuffers_basic`.
    slot(LINES_EARLY, "gbuffers_basic", BASIC),
    slot("gbuffers_water", "gbuffers_water", LIT),
    slot(LINES, "gbuffers_basic", BASIC),
    slot(WEATHER, "gbuffers_weather", LIT),
];

/// Vertex data the renderer can supply, at fixed locations.
const ATTRIBUTES: [&str; 9] = [
    "position",
    "vertexNormal",
    "vertexColor",
    "texcoord0",
    "lightcoord",
    "mc_Entity",
    "mc_midTexCoord",
    "at_tangent",
    "at_midBlock",
];

/// A 1x1 transparent black image for samplers nothing here can feed.
pub const BLACK: &str = "black";
/// The shadow map with translucent casters, as a plain depth image.
pub const SHADOW_RAW_ALL: &str = "shadow_raw_all";
/// The shadow map without translucent casters, for comparison samplers.
pub const SHADOW_DEPTH_OPAQUE: &str = "shadow_depth_opaque";

/// The stand-in programs' sources, by path inside the pack.
fn default_sources() -> Map<String, Value> {
    // Beta fog is linear between the start and end distances, and off
    // (`fogMode` 0) for the sunrise, the sun, the moon and the stars.
    const FOG: &str = "float fog = fogMode == 0 ? 0.0 : \
         clamp((gl_FogFragCoord - gl_Fog.start) * gl_Fog.scale, 0.0, 1.0);";
    let vertex = |lit: bool, textured: bool| {
        format!(
            "#version 120\nvarying vec4 oxideColor;\n{}{}void main() {{\n\
             vec4 view = gl_ModelViewMatrix * gl_Vertex;\n\
             gl_Position = gl_ProjectionMatrix * view;\n\
             gl_FogFragCoord = length(view.xyz);\n\
             oxideColor = gl_Color;\n{}{}}}\n",
            if textured {
                "varying vec2 oxideUv;\n"
            } else {
                ""
            },
            if lit {
                "varying vec2 oxideLight;\n"
            } else {
                ""
            },
            if textured {
                "oxideUv = (gl_TextureMatrix[0] * gl_MultiTexCoord0).xy;\n"
            } else {
                ""
            },
            if lit {
                "oxideLight = (gl_TextureMatrix[1] * gl_MultiTexCoord1).xy;\n"
            } else {
                ""
            },
        )
    };
    let fragment = |lit: bool, textured: bool| {
        format!(
            "#version 120\nuniform int fogMode;\nvarying vec4 oxideColor;\n{}{}void main() {{\n\
             vec4 color = oxideColor;\n{}{}{FOG}\n\
             color.rgb = mix(color.rgb, gl_Fog.color.rgb, fog);\n\
             gl_FragData[0] = color;\n}}\n",
            if textured {
                "varying vec2 oxideUv;\nuniform sampler2D texture;\n"
            } else {
                ""
            },
            if lit {
                "varying vec2 oxideLight;\nuniform sampler2D lightmap;\n"
            } else {
                ""
            },
            if textured {
                "color *= texture2D(texture, oxideUv);\n"
            } else {
                ""
            },
            if lit {
                "color.rgb *= texture2D(lightmap, oxideLight).rgb;\n"
            } else {
                ""
            },
        )
    };
    let mut sources = Map::new();
    for (stem, lit, textured) in [
        (BASIC, false, false),
        (TEXTURED, false, true),
        (LIT, true, true),
    ] {
        sources.insert(format!("{stem}.vsh"), json!(vertex(lit, textured)));
        sources.insert(format!("{stem}.fsh"), json!(fragment(lit, textured)));
    }
    sources.insert(
        "oxide_default/final.fsh".into(),
        json!(
            "#version 120\nvarying vec2 oxideUv;\nuniform sampler2D colortex0;\n\
               void main() { gl_FragColor = texture2D(colortex0, oxideUv); }\n"
        ),
    );
    sources.insert(
        "oxide_default/final.vsh".into(),
        json!(
            "#version 120\nvarying vec2 oxideUv;\n\
               void main() { oxideUv = gl_MultiTexCoord0.xy; gl_Position = ftransform(); }\n"
        ),
    );
    sources
}

/// A vertex stage for a fullscreen program that ships only a fragment stage:
/// every two- and four-component input gets the texture coordinate.
fn fullscreen_vertex(declarations: &[(String, String, Vec<String>)]) -> String {
    let mut globals = String::new();
    let mut body = String::new();
    for (qualifier, ty, names) in declarations {
        if !matches!(qualifier.as_str(), "varying" | "in") {
            continue;
        }
        let value = match ty.as_str() {
            "vec2" => "gl_MultiTexCoord0.xy",
            "vec4" => "gl_MultiTexCoord0",
            "vec3" => "vec3(gl_MultiTexCoord0.xy, 0.0)",
            _ => continue,
        };
        for name in names {
            globals.push_str(&format!("varying {ty} {name};\n"));
            body.push_str(&format!("{name} = {value};\n"));
        }
    }
    format!(
        "#version 120\n{globals}void main() {{\n{body}\
         gl_TexCoord[0] = gl_MultiTexCoord0;\ngl_Position = ftransform();\n}}\n"
    )
}

/// A stage's interface declarations as (qualifier, type, names). The plan
/// gives each statement as space-separated tokens.
fn declarations(stage: &Value) -> Vec<(String, String, Vec<String>)> {
    let mut found = Vec::new();
    for declaration in stage["declarations"].as_array().into_iter().flatten() {
        let Some(source) = declaration["source"].as_str() else {
            continue;
        };
        let mut words = source.split_whitespace().peekable();
        // Skip a layout qualifier, interpolation and precision.
        let mut qualifier = None;
        while let Some(word) = words.next() {
            match word {
                "layout" => {
                    for word in words.by_ref() {
                        if word == ")" {
                            break;
                        }
                    }
                }
                "uniform" | "varying" | "in" | "out" | "attribute" => {
                    qualifier = Some(word);
                    break;
                }
                "flat" | "smooth" | "noperspective" | "centroid" | "invariant" | "highp"
                | "mediump" | "lowp" | "precise" => {}
                _ => break,
            }
        }
        let Some(qualifier) = qualifier else {
            continue;
        };
        while words
            .peek()
            .is_some_and(|word| matches!(*word, "highp" | "mediump" | "lowp" | "flat"))
        {
            words.next();
        }
        let Some(ty) = words.next() else {
            continue;
        };
        let mut names = Vec::new();
        let mut nesting = 0usize;
        let mut expect_name = true;
        for word in words {
            match word {
                "(" | "[" | "{" => nesting += 1,
                ")" | "]" | "}" => nesting = nesting.saturating_sub(1),
                "," if nesting == 0 => expect_name = true,
                ";" => break,
                word if expect_name && nesting == 0 => {
                    names.push(word.to_owned());
                    expect_name = false;
                }
                _ => {}
            }
        }
        found.push((qualifier.to_owned(), ty.to_owned(), names));
    }
    found
}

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
    pub drawing: Drawing,
}

/// What shaders.properties changes about how one pass draws.
#[derive(Default)]
pub(crate) struct Drawing {
    /// By output. The outer `None` keeps the fixed-function state.
    pub blend: Vec<Option<Blend>>,
    pub viewport: Option<Viewport>,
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
    /// Images the pack ships, by attachment name.
    pub textures: BTreeMap<String, image::RgbaImage>,
    /// Colour buffers the pack keeps from one frame to the next: the image
    /// that holds a frame's last version, and the one the next frame reads.
    pub history: Vec<(String, String)>,
    /// `size.buffer` by colour buffer; the rest have the screen's size.
    pub sizes: BTreeMap<usize, BufferSize>,
    /// `colortexNClearColor` by colour buffer.
    pub clear_colors: BTreeMap<usize, [f32; 4]>,
    /// Attachments sampled with GL_REPEAT.
    pub repeat: BTreeSet<String>,
    /// What the pack asked for that is not supplied, for the menu.
    pub notes: Vec<String>,
    /// The uniforms shaders.properties computes, and the command that
    /// evaluates them each frame.
    pub custom_uniforms: Option<(BTreeSet<String>, super::prism::Command)>,
    /// The pack's `entityId` by entity, from `entity.properties`.
    pub entity_ids: BTreeMap<&'static str, i32>,
    /// The pack's held-item ID by Beta item ID, from `item.properties`.
    pub item_ids: BTreeMap<u16, i32>,
    /// The pack's ID for a sign, its only block entity drawn by a program.
    pub sign_id: i32,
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

impl Pack {
    pub(super) fn load(
        archive: &Path,
        work: &Path,
        dimension: i8,
        options: &PackOptions,
    ) -> Result<Self> {
        let report_path = work.join("plan.json");
        let mut command = Command::new("pack-plan");
        command.arg(archive).arg("--output").arg(&report_path);
        options.apply(&mut command);
        run(&command)?;
        // The detailed plan contains every source directory, including programs outside
        // this host contract. Limit the amount read back from the compiler.
        use std::io::Read;
        let mut plan = Vec::new();
        std::fs::File::open(report_path)?
            .take(32 * 1024 * 1024 + 1)
            .read_to_end(&mut plan)?;
        ensure!(plan.len() <= 32 * 1024 * 1024, "Prism plan exceeds 32 MiB");
        let report: Value = serde_json::from_slice(&plan)?;
        let custom = &report["custom_uniforms"];
        let custom_names: BTreeSet<String> = custom["uniforms"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        let custom_uniforms = (!custom_names.is_empty()).then(|| {
            let mut command = Command::new("pack-uniforms");
            command.arg(archive);
            options.apply(&mut command);
            (custom_names, command)
        });
        let custom_error = custom["diagnostic"].as_str().map(str::to_owned);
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
            textures: texture_paths,
            history,
            drawing,
            sizes,
            clear_colors,
            notes,
        } = contract(&report, dimension, options)?;
        let mut notes = notes;
        let mut textures = BTreeMap::new();
        for (name, path) in &texture_paths {
            match pack_image(archive, path) {
                Ok(image) => {
                    textures.insert(name.clone(), image);
                }
                Err(error) => notes.push(format!("texture {path}: {error:#}")),
            }
        }
        let repeat = texture_paths.keys().cloned().collect();
        if let Some(error) = custom_error {
            notes.push(format!("custom uniforms are not computed ({error})"));
        }
        let spec = work.join("import.json");
        std::fs::write(&spec, serde_json::to_vec(&manifest)?)?;
        let output = work.join("linked");
        run(Command::new("pack-import")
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
            .zip(sampling.into_iter().zip(sources).zip(drawing))
            .enumerate()
            .map(
                |(index, ((info, expected), ((sampling, source), drawing)))| {
                    for field in ["name", "writes"] {
                        ensure!(
                            info[field] == expected[field],
                            "Prism changed the planned program {field}"
                        );
                    }
                    // The importer keeps only the samplers the program declares.
                    let offered = expected["reads"].as_object().context("Missing reads")?;
                    for (name, attachment) in info["reads"].as_object().context("Missing reads")? {
                        ensure!(
                            offered.get(name) == Some(attachment)
                                || expected["derive"]["shadow_reads"].get(name) == Some(attachment)
                                || expected["derive"]["fallback_read"] == *attachment,
                            "Prism changed the planned read {name}"
                        );
                    }
                    Ok(Program {
                        source,
                        info: info.clone(),
                        vertex: super::text(&output.join(format!("pass-{index}.vert.wgsl")))?,
                        fragment: super::text(&output.join(format!("pass-{index}.frag.wgsl")))?,
                        sampling,
                        drawing,
                    })
                },
            )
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
            textures,
            history,
            sizes,
            clear_colors,
            repeat,
            notes,
            custom_uniforms,
            entity_ids: entity_ids(&report),
            item_ids: item_ids(&report),
            sign_id: block_ids(&report)
                .get(&(crate::block::SIGN, 0))
                .copied()
                .unwrap_or_default(),
        })
    }
}

/// What OptiFine and Iris call each Beta block, by block ID: the names
/// since 1.13 and the ones before. Numeric entries match the ID itself.
const BLOCK_NAMES: [(u8, &[&str]); 91] = [
    (1, &["stone"]),
    (2, &["grass_block"]),
    (3, &["dirt"]),
    (4, &["cobblestone"]),
    (5, &["oak_planks", "planks"]),
    (
        6,
        &["oak_sapling", "spruce_sapling", "birch_sapling", "sapling"],
    ),
    (7, &["bedrock"]),
    (8, &["flowing_water", "water"]),
    (9, &["water"]),
    (10, &["flowing_lava", "lava"]),
    (11, &["lava"]),
    (12, &["sand"]),
    (13, &["gravel"]),
    (14, &["gold_ore"]),
    (15, &["iron_ore"]),
    (16, &["coal_ore"]),
    (17, &["oak_log", "spruce_log", "birch_log", "log"]),
    (
        18,
        &["oak_leaves", "spruce_leaves", "birch_leaves", "leaves"],
    ),
    (19, &["sponge"]),
    (20, &["glass"]),
    (21, &["lapis_ore"]),
    (22, &["lapis_block"]),
    (23, &["dispenser"]),
    (24, &["sandstone"]),
    (25, &["note_block", "noteblock"]),
    (26, &["red_bed", "bed"]),
    (27, &["powered_rail", "golden_rail"]),
    (28, &["detector_rail"]),
    (29, &["sticky_piston"]),
    (30, &["cobweb", "web"]),
    (31, &["short_grass", "tallgrass", "fern"]),
    (32, &["dead_bush", "deadbush"]),
    (33, &["piston"]),
    (34, &["piston_head"]),
    (35, &["white_wool", "wool"]),
    (37, &["dandelion", "yellow_flower"]),
    (38, &["poppy", "red_flower"]),
    (39, &["brown_mushroom"]),
    (40, &["red_mushroom"]),
    (41, &["gold_block"]),
    (42, &["iron_block"]),
    (43, &["double_stone_slab"]),
    (
        44,
        &[
            "smooth_stone_slab",
            "stone_slab",
            "sandstone_slab",
            "cobblestone_slab",
            "oak_slab",
        ],
    ),
    (45, &["bricks", "brick_block"]),
    (46, &["tnt"]),
    (47, &["bookshelf"]),
    (48, &["mossy_cobblestone"]),
    (49, &["obsidian"]),
    (50, &["torch", "wall_torch"]),
    (51, &["fire"]),
    (52, &["spawner", "mob_spawner"]),
    (53, &["oak_stairs"]),
    (54, &["chest"]),
    (55, &["redstone_wire"]),
    (56, &["diamond_ore"]),
    (57, &["diamond_block"]),
    (58, &["crafting_table"]),
    (59, &["wheat"]),
    (60, &["farmland"]),
    (61, &["furnace"]),
    (62, &["lit_furnace"]),
    (63, &["oak_sign", "standing_sign"]),
    (64, &["oak_door", "wooden_door"]),
    (65, &["ladder"]),
    (66, &["rail"]),
    (67, &["cobblestone_stairs", "stone_stairs"]),
    (68, &["oak_wall_sign", "wall_sign"]),
    (69, &["lever"]),
    (70, &["stone_pressure_plate"]),
    (71, &["iron_door"]),
    (72, &["oak_pressure_plate", "wooden_pressure_plate"]),
    (73, &["redstone_ore"]),
    (74, &["lit_redstone_ore"]),
    (75, &["unlit_redstone_torch"]),
    (76, &["redstone_torch", "redstone_wall_torch"]),
    (77, &["stone_button"]),
    (78, &["snow", "snow_layer"]),
    (79, &["ice"]),
    (80, &["snow_block"]),
    (81, &["cactus"]),
    (82, &["clay"]),
    (83, &["sugar_cane", "reeds"]),
    (84, &["jukebox"]),
    (85, &["oak_fence", "fence"]),
    (86, &["carved_pumpkin", "pumpkin"]),
    (87, &["netherrack"]),
    (88, &["soul_sand"]),
    (89, &["glowstone"]),
    (90, &["nether_portal", "portal"]),
    (91, &["jack_o_lantern", "lit_pumpkin"]),
    (96, &["oak_trapdoor", "trapdoor"]),
];

/// Names that stand for some metadata values of a Beta block only, as one
/// bit per value. A pack that tells these apart overrides what it says of
/// the whole block.
const BLOCK_VARIANTS: [(&str, u8, u16); 37] = [
    ("oak_sapling", 6, 0x1111),
    ("spruce_sapling", 6, 0x2222),
    ("birch_sapling", 6, 0x4444),
    ("oak_log", 17, 1 << 0),
    ("spruce_log", 17, 1 << 1),
    ("birch_log", 17, 1 << 2),
    ("oak_leaves", 18, 0x1111),
    ("spruce_leaves", 18, 0x2222),
    ("birch_leaves", 18, 0x4444),
    ("dead_bush", 31, 1 << 0),
    ("short_grass", 31, 1 << 1),
    ("tallgrass", 31, 1 << 1),
    ("fern", 31, 1 << 2),
    ("white_wool", 35, 1 << 0),
    ("orange_wool", 35, 1 << 1),
    ("magenta_wool", 35, 1 << 2),
    ("light_blue_wool", 35, 1 << 3),
    ("yellow_wool", 35, 1 << 4),
    ("lime_wool", 35, 1 << 5),
    ("pink_wool", 35, 1 << 6),
    ("gray_wool", 35, 1 << 7),
    ("light_gray_wool", 35, 1 << 8),
    ("cyan_wool", 35, 1 << 9),
    ("purple_wool", 35, 1 << 10),
    ("blue_wool", 35, 1 << 11),
    ("brown_wool", 35, 1 << 12),
    ("green_wool", 35, 1 << 13),
    ("red_wool", 35, 1 << 14),
    ("black_wool", 35, 1 << 15),
    ("smooth_stone_slab", 44, 1 << 0),
    ("stone_slab", 44, 1 << 0),
    ("sandstone_slab", 44, 1 << 1),
    ("oak_slab", 44, 1 << 2),
    ("cobblestone_slab", 44, 1 << 3),
    ("unlit_redstone_torch", 75, 0xffff),
    ("lit_furnace", 62, 0xffff),
    ("lit_redstone_ore", 74, 0xffff),
];

/// Block states whose value is the Beta metadata, and what to take from it.
const STATE_METADATA: [(&str, i32); 6] = [
    ("age", 0),
    ("moisture", 0),
    ("power", 0),
    ("level", 0),
    ("bites", 0),
    ("layers", -1),
];

/// The entries of one `*.properties` ID list: the pack's ID and each name,
/// lower case and without its namespace.
fn listed(report: &Value, key: &str) -> Vec<(i32, String)> {
    let mut listed = Vec::new();
    for (id, names) in report[key].as_object().into_iter().flatten() {
        let (Ok(id), Some(names)) = (id.trim().parse::<i32>(), names.as_str()) else {
            continue;
        };
        for entry in names.split_whitespace() {
            let entry = entry.to_ascii_lowercase();
            let entry = entry.strip_prefix("minecraft:").unwrap_or(&entry);
            listed.push((id, entry.to_owned()));
        }
    }
    listed
}

/// The pack's ID for each Beta block and metadata value its
/// `block.properties` names. A block the pack does not name keeps its own
/// ID, as OptiFine gave it before 1.13.
fn block_ids(report: &Value) -> BTreeMap<(u8, u8), i32> {
    let listed = listed(report, "block_ids");
    // `grass` was the grass block until 1.13 and the plant after it.
    let modern = listed.iter().any(|(_, entry)| entry == "grass_block");
    // What each entry covers: a block and a set of its metadata values.
    let mut covered = Vec::<(u8, u16, i32)>::new();
    for (id, entry) in &listed {
        let mut parts = entry.split(':');
        let name = parts.next().unwrap_or_default();
        // `wool:14` before 1.13, `wheat:age=7` after it.
        let mut metadata = 0xffffu16;
        for part in parts {
            let value = match part.split_once('=') {
                None => part.parse::<i32>().ok(),
                Some((state, value)) => STATE_METADATA
                    .iter()
                    .find(|(known, _)| *known == state)
                    .and_then(|(_, offset)| Some(value.parse::<i32>().ok()? + offset)),
            };
            if let Some(value @ 0..16) = value {
                metadata &= 1 << value;
            }
        }
        if let Ok(number) = name.parse::<u8>() {
            covered.push((number, metadata, *id));
            continue;
        }
        for (block, names) in BLOCK_NAMES {
            if names.contains(&name) || name == "grass" && block == if modern { 31 } else { 2 } {
                covered.push((block, metadata, *id));
            }
        }
        for (variant, block, values) in BLOCK_VARIANTS {
            if variant == name {
                covered.push((block, metadata & values, *id));
            }
        }
    }
    // The widest claims first, so a narrower one replaces them.
    covered.sort_by_key(|(_, metadata, _)| std::cmp::Reverse(metadata.count_ones()));
    let mut ids = BTreeMap::new();
    for (block, metadata, id) in covered {
        for value in (0..16u8).filter(|value| metadata >> value & 1 == 1) {
            ids.insert((block, value), id);
        }
    }
    ids
}

/// `float prism_block_id(float)`: the pack's ID for what `mc_Entity.x`
/// carries, the Beta block ID with the metadata in sixteenths.
fn block_prelude(ids: &BTreeMap<(u8, u8), i32>) -> String {
    let mut tests = BTreeMap::<i32, Vec<String>>::new();
    for block in 0..=u8::MAX {
        let values: Vec<_> = (0..16u8)
            .filter_map(|value| ids.get(&(block, value)))
            .collect();
        if values.len() == 16 && values.iter().all(|id| *id == values[0]) {
            tests
                .entry(*values[0])
                .or_default()
                .push(format!("block == {block}"));
            continue;
        }
        for value in 0..16u8 {
            if let Some(id) = ids.get(&(block, value)) {
                tests
                    .entry(*id)
                    .or_default()
                    .push(format!("(block == {block} && metadata == {value})"));
            }
        }
    }
    let tests: String = tests
        .iter()
        .map(|(id, tests)| format!("if ({}) return {id}.0;\n", tests.join(" || ")))
        .collect();
    format!(
        "float prism_block_id(float value) {{\nint block = int(value);\n\
         int metadata = int(fract(value) * 16.0 + 0.5);\n{tests}return float(block);\n}}\n\
         vec4 prism_tangent(vec3 normal) {{\n\
         return abs(normal.y) > 0.9 ? vec4(1.0, 0.0, 0.0, 1.0) : \
         vec4(normalize(cross(vec3(0.0, 1.0, 0.0), normal)), 1.0);\n}}\n"
    )
}

/// What OptiFine and Iris call each Beta entity Oxide can tell apart when
/// it draws: the names since 1.13 and the ones before.
const ENTITY_NAMES: [(&str, &[&str]); 21] = [
    ("player", &["player"]),
    ("pig", &["pig"]),
    ("cow", &["cow"]),
    ("sheep", &["sheep"]),
    ("chicken", &["chicken"]),
    ("creeper", &["creeper"]),
    ("zombie", &["zombie"]),
    ("skeleton", &["skeleton"]),
    ("spider", &["spider"]),
    ("wolf", &["wolf"]),
    ("slime", &["slime"]),
    ("ghast", &["ghast"]),
    ("squid", &["squid"]),
    (
        "zombie_pigman",
        &["zombified_piglin", "zombie_pigman", "pigzombie"],
    ),
    ("boat", &["boat", "oak_boat"]),
    ("minecart", &["minecart", "minecartrideable"]),
    ("arrow", &["arrow"]),
    ("painting", &["painting"]),
    ("item", &["item"]),
    ("lightning_bolt", &["lightning_bolt", "lightningbolt"]),
    ("sign", &["oak_sign", "sign", "standing_sign"]),
];

/// The pack's `entityId` for each entity `entity.properties` names.
fn entity_ids(report: &Value) -> BTreeMap<&'static str, i32> {
    let listed = listed(report, "entity_ids");
    ENTITY_NAMES
        .iter()
        .filter_map(|(entity, names)| {
            let (id, _) = listed
                .iter()
                .find(|(_, entry)| names.contains(&entry.as_str()))?;
            Some((*entity, *id))
        })
        .collect()
}

/// Beta's items from ID 256, by what OptiFine and Iris call them. An empty
/// name is an item no later version kept apart.
const ITEM_NAMES: [&str; 104] = [
    "iron_shovel",
    "iron_pickaxe",
    "iron_axe",
    "flint_and_steel",
    "apple",
    "bow",
    "arrow",
    "coal",
    "diamond",
    "iron_ingot",
    "gold_ingot",
    "iron_sword",
    "wooden_sword",
    "wooden_shovel",
    "wooden_pickaxe",
    "wooden_axe",
    "stone_sword",
    "stone_shovel",
    "stone_pickaxe",
    "stone_axe",
    "diamond_sword",
    "diamond_shovel",
    "diamond_pickaxe",
    "diamond_axe",
    "stick",
    "bowl",
    "mushroom_stew",
    "golden_sword",
    "golden_shovel",
    "golden_pickaxe",
    "golden_axe",
    "string",
    "feather",
    "gunpowder",
    "wooden_hoe",
    "stone_hoe",
    "iron_hoe",
    "diamond_hoe",
    "golden_hoe",
    "wheat_seeds",
    "wheat",
    "bread",
    "leather_helmet",
    "leather_chestplate",
    "leather_leggings",
    "leather_boots",
    "chainmail_helmet",
    "chainmail_chestplate",
    "chainmail_leggings",
    "chainmail_boots",
    "iron_helmet",
    "iron_chestplate",
    "iron_leggings",
    "iron_boots",
    "diamond_helmet",
    "diamond_chestplate",
    "diamond_leggings",
    "diamond_boots",
    "golden_helmet",
    "golden_chestplate",
    "golden_leggings",
    "golden_boots",
    "flint",
    "porkchop",
    "cooked_porkchop",
    "painting",
    "golden_apple",
    "oak_sign",
    "oak_door",
    "bucket",
    "water_bucket",
    "lava_bucket",
    "minecart",
    "saddle",
    "iron_door",
    "redstone",
    "snowball",
    "oak_boat",
    "leather",
    "milk_bucket",
    "brick",
    "clay_ball",
    "sugar_cane",
    "paper",
    "book",
    "slime_ball",
    "chest_minecart",
    "furnace_minecart",
    "egg",
    "compass",
    "fishing_rod",
    "clock",
    "glowstone_dust",
    "cod",
    "cooked_cod",
    "ink_sac",
    "bone",
    "sugar",
    "cake",
    "red_bed",
    "repeater",
    "cookie",
    "filled_map",
    "shears",
];

/// The pack's ID for each Beta item `item.properties` names, by Beta ID.
fn item_ids(report: &Value) -> BTreeMap<u16, i32> {
    let listed = listed(report, "item_ids");
    let find = |names: &[&str], number: u16| {
        listed
            .iter()
            .find(|(_, entry)| {
                names.contains(&entry.as_str()) || entry.parse::<u16>() == Ok(number)
            })
            .map(|(id, _)| *id)
    };
    let mut ids = BTreeMap::new();
    for (block, names) in BLOCK_NAMES {
        if let Some(id) = find(names, u16::from(block)) {
            ids.insert(u16::from(block), id);
        }
    }
    for (index, name) in ITEM_NAMES.iter().enumerate() {
        let number = 256 + index as u16;
        if let Some(id) = find(&[name], number) {
            ids.insert(number, id);
        }
    }
    ids
}

/// Decodes one image file of the pack.
fn pack_image(archive: &Path, path: &str) -> Result<image::RgbaImage> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
    let wanted = format!("shaders/{}", path.trim_start_matches('/'));
    let name = zip
        .file_names()
        .filter_map(|name| name.ok().map(|name| name.into_owned()))
        .find(|name| *name == wanted || name.ends_with(&format!("/{wanted}")))
        .with_context(|| format!("no {wanted} in the pack"))?;
    let mut bytes = Vec::new();
    zip.by_name(&name)?
        .take(64 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    let image = image::load_from_memory(&bytes)?.to_rgba8();
    ensure!(
        image.width() <= 8192 && image.height() <= 8192,
        "image larger than 8192"
    );
    Ok(image)
}

/// Colour buffers a pack can address.
const COLOR_BUFFERS: usize = 16;

pub(super) fn color_slot(name: &str) -> Option<usize> {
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
    .filter(|&index| index < COLOR_BUFFERS)
}

/// The attachment format that holds a pack's buffer format. Every buffer
/// keeps four channels; WebGPU renders to few of OpenGL's formats.
fn color_format(value: &Value) -> Result<&'static str> {
    Ok(match value.as_str() {
        None => "rgba8unorm",
        Some(
            "RGBA8" | "RGB8" | "RGBA" | "RGB" | "R8" | "RG8" | "RGB5" | "RGB5_A1" | "RGBA4"
            | "RGBA2" | "R3_G3_B2" | "RGB565",
        ) => "rgba8unorm",
        // No signed or 16-bit normalized render targets: floats keep the
        // range and at least the precision.
        Some(
            "RGB16" | "RGBA16" | "RGBA16F" | "RGB16F" | "R16" | "RG16" | "R16F" | "RG16F" | "R32F"
            | "RG32F" | "RGB32F" | "RGBA32F" | "RGB10_A2" | "RGB10" | "RGBA12" | "RGB12"
            | "R8_SNORM" | "RG8_SNORM" | "RGB8_SNORM" | "RGBA8_SNORM" | "R16_SNORM" | "RG16_SNORM"
            | "RGB16_SNORM" | "RGBA16_SNORM" | "RGB9_E5",
        ) => "rgba16float",
        // Not a render target without a device feature; the wider float
        // image holds everything it would.
        Some("R11F_G11F_B10F") => "rgba16float",
        Some(other) => bail!("Unsupported colour buffer format {other}"),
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
    /// Pack image files by attachment name.
    textures: BTreeMap<String, String>,
    history: Vec<(String, String)>,
    /// In pass order, as `sources`.
    drawing: Vec<Drawing>,
    sizes: BTreeMap<usize, BufferSize>,
    clear_colors: BTreeMap<usize, [f32; 4]>,
    notes: Vec<String>,
}

/// Which of the loaders' stages a pass belongs to, as `texture.<stage>.`
/// properties name them.
fn stage_group(name: &str) -> &'static str {
    if name == "shadow" {
        "shadow"
    } else if name.starts_with("prepare") {
        "prepare"
    } else if name.starts_with("deferred") {
        "deferred"
    } else if name.starts_with("composite") || name == "final" {
        "composite"
    } else {
        "gbuffers"
    }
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
    // A pack without a folder for the dimension runs its root programs there.
    let directory = if selected.is_null() {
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
    let overrides = Overrides::parse(&report["properties"]);
    let folder = directory["directory"].as_str().unwrap_or_default();
    let mut notes = overrides.notes.clone();
    let mut formats: BTreeMap<String, &'static str> = BTreeMap::from([
        ("atlas".into(), "rgba8unorm"),
        ("normals".into(), "rgba8unorm"),
        ("specular".into(), "rgba8unorm"),
        ("lightmap".into(), "rgba8unorm"),
        ("noisetex".into(), "rgba8unorm"),
        (BLACK.into(), "rgba8unorm"),
        ("shadowcolor0".into(), "rgba8unorm"),
        ("shadowcolor1".into(), "rgba8unorm"),
        (SHADOW_DEPTH.into(), "depth32float"),
        (SHADOW_DEPTH_OPAQUE.into(), "depth32float"),
        (SHADOW_RAW.into(), "r32float"),
        (SHADOW_RAW_ALL.into(), "r32float"),
        (OPAQUE_DEPTH.into(), "r32float"),
        (SCENE_DEPTH.into(), "r32float"),
        (SURFACE.into(), "rgba8unorm"),
    ]);
    let mut external: BTreeSet<String> = [
        "atlas",
        "normals",
        "specular",
        "lightmap",
        "noisetex",
        BLACK,
        SHADOW_DEPTH,
        SHADOW_DEPTH_OPAQUE,
        SHADOW_RAW,
        SHADOW_RAW_ALL,
        OPAQUE_DEPTH,
        SCENE_DEPTH,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let find_program = |name: &str| -> Option<&Value> {
        directory["programs"]
            .as_array()?
            .iter()
            .find(|p| p["name"] == name && p["enabled"] == true)
    };
    let has_shadow = shadow_enabled && find_program("shadow").is_some();
    if !has_shadow {
        // Nothing draws them: a pack that reads them anyway sees no casters.
        external.insert("shadowcolor0".into());
        external.insert("shadowcolor1".into());
    }
    let mut latest = Vec::new();
    let mut color_formats = Vec::new();
    let mut kept = Vec::new();
    let mut clear_colors = BTreeMap::new();
    for index in 0..COLOR_BUFFERS {
        let format = color_format(constant(directory, &format!("colortex{index}Format")))?;
        if let Some(color) = constant(directory, &format!("colortex{index}ClearColor")).as_array()
            && let Ok(color) = color
                .iter()
                .map(|channel| channel.as_f64().map_or(0., |channel| channel as f32))
                .collect::<Vec<_>>()
                .try_into()
        {
            clear_colors.insert(index, color);
        }
        color_formats.push(format);
        // A buffer the pack does not clear starts each frame as the last
        // frame left it.
        let keep = [
            format!("colortex{index}Clear"),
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
            .get(index)
            .map(|alias| format!("{alias}Clear"))
            .unwrap_or_default(),
        ]
        .iter()
        .any(|name| constant(directory, name) == false);
        let name = if keep {
            format!("color{index}_history")
        } else {
            format!("color{index}_clear")
        };
        kept.push(keep);
        formats.insert(name.clone(), format);
        external.insert(name.clone());
        latest.push(name);
    }
    // Images the pack ships: `noise` replaces the generated noise, a
    // `stage.sampler` entry feeds that sampler in that stage, and a
    // `custom:` entry feeds a sampler of that name everywhere.
    let mut textures = BTreeMap::new();
    let mut stage_textures = BTreeMap::<(String, String), String>::new();
    for (index, texture) in report["resources"]["textures"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let (Some(name), Some(path)) = (texture["name"].as_str(), texture["path"].as_str()) else {
            continue;
        };
        let lower = path.to_ascii_lowercase();
        if !lower.ends_with(".png") {
            notes.push(format!("texture {path} is not a PNG"));
            continue;
        }
        let attachment = if name == "noise" {
            "noisetex".to_owned()
        } else {
            let attachment = format!("pack_texture{index}");
            formats.insert(attachment.clone(), "rgba8unorm");
            external.insert(attachment.clone());
            let (stage, sampler) = match name.strip_prefix("custom:") {
                Some(sampler) => ("", sampler),
                None => name.split_once('.').unwrap_or(("", name)),
            };
            stage_textures.insert((stage.to_owned(), sampler.to_owned()), attachment.clone());
            attachment
        };
        textures.insert(attachment, path.to_owned());
    }
    for kind in ["images", "buffers"] {
        if report["resources"][kind]
            .as_array()
            .is_some_and(|declared| !declared.is_empty())
        {
            notes.push(format!("custom {kind} are not supplied"));
        }
    }
    let hooks = directory["geometry_programs"]
        .as_object()
        .context("prism-cli predates geometry fallback reporting; rebuild it")?;
    // Oxide draws block entities as terrain, which matches the pack only
    // while its block-entity hook falls back to its terrain program.
    if hooks.get("gbuffers_block") != hooks.get("gbuffers_terrain") {
        notes
            .push("gbuffers_block is not run: block entities draw with the terrain program".into());
    }

    // The frame, in the loaders' order.
    struct Planned {
        name: String,
        /// The pack program, or the stand-in's stem.
        source: String,
        default: bool,
        gbuffer: bool,
    }
    let mut planned = Vec::new();
    let fullscreen = |stem: &str, planned: &mut Vec<Planned>| {
        for index in 0..100 {
            let name = if index == 0 {
                stem.to_owned()
            } else {
                format!("{stem}{index}")
            };
            if find_program(&name).is_some() {
                planned.push(Planned {
                    source: name.clone(),
                    name,
                    default: false,
                    gbuffer: false,
                });
            }
        }
    };
    let geometry = |slots: &[Slot], planned: &mut Vec<Planned>| {
        for slot in slots {
            // Iris added gbuffers_particles; OptiFine has no such program
            // and uses gbuffers_textured. A pack written for Iris ships its own.
            let hook = if slot.name == PARTICLES
                && hooks.get("gbuffers_particles").and_then(Value::as_str)
                    == Some("gbuffers_particles")
            {
                "gbuffers_particles"
            } else {
                slot.hook
            };
            let program = hooks
                .get(hook)
                .and_then(Value::as_str)
                .filter(|program| find_program(program).is_some());
            planned.push(Planned {
                name: slot.name.to_owned(),
                source: program.unwrap_or(slot.default).to_owned(),
                default: program.is_none(),
                gbuffer: true,
            });
        }
    };
    if has_shadow {
        planned.push(Planned {
            name: "shadow".into(),
            source: "shadow".into(),
            default: false,
            gbuffer: false,
        });
    }
    fullscreen("prepare", &mut planned);
    geometry(&OPAQUE_SLOTS, &mut planned);
    geometry(&OPAQUE_SLOTS_LATE, &mut planned);
    fullscreen("deferred", &mut planned);
    geometry(&TRANSLUCENT_SLOTS, &mut planned);
    fullscreen("composite", &mut planned);
    match find_program("final") {
        Some(_) => planned.push(Planned {
            name: "final".into(),
            source: "final".into(),
            default: false,
            gbuffer: false,
        }),
        None => planned.push(Planned {
            name: "final".into(),
            source: "oxide_default/final".into(),
            default: true,
            gbuffer: false,
        }),
    }
    for program in directory["programs"].as_array().into_iter().flatten() {
        if program["enabled"] == true
            && program["compute_before_graphics"]
                .as_array()
                .is_some_and(|compute| !compute.is_empty())
            && let Some(name) = program["name"].as_str()
        {
            notes.push(format!("{name} compute stage is not run"));
        }
    }

    let block_ids = block_ids(report);
    // `mc_Entity.x` arrives as the Beta block ID and metadata; the pack
    // sees its own ID.
    let block_prelude = block_prelude(&block_ids);
    let mut sources_inline = default_sources();
    let mut passes = Vec::new();
    let mut sources = Vec::new();
    let mut loaded_outputs = BTreeMap::new();
    let mut buffers = Buffers::new(latest);
    let mut drawing = Vec::new();
    // Each pass's colour buffers, for the sizes at the end.
    let mut targets_by_pass = Vec::new();
    let mut stage = "";
    let mut sampling = Vec::new();
    let mut after: Option<String> = None;
    let mut translucent = false;
    for Planned {
        name,
        source,
        default,
        gbuffer: shared,
    } in planned
    {
        let name = name.as_str();
        if name == "gbuffers_water" {
            translucent = true;
        }
        // `composite_pre` and the like stand for swaps before a stage's first
        // program.
        let group = stage_group(name);
        if matches!(group, "prepare" | "deferred" | "composite") && group != stage {
            stage = group;
            for index in 0..COLOR_BUFFERS {
                if overrides.flip(folder, &format!("{group}_pre"), index) == Some(true) {
                    buffers.swap(index);
                }
            }
        }
        let (vertex, fragment, fragment_stage) = if default {
            (format!("{source}.vsh"), format!("{source}.fsh"), None)
        } else {
            let entry = find_program(&source).context("Planned program vanished")?;
            let fragment = entry["graphics"]["fsh"]
                .as_str()
                .with_context(|| format!("{source} has no fragment stage"))?;
            let stages = entry["stages"].as_array().context("Missing stage plan")?;
            for stage in stages {
                ensure!(
                    stage["status"] == "preprocessed-only",
                    "{}: {}",
                    stage["path"].as_str().unwrap_or(&source),
                    stage["diagnostic"].as_str().unwrap_or("stage not readable")
                );
            }
            let stage = stages
                .iter()
                .find(|stage| stage["path"] == fragment)
                .context("Missing fragment plan")?;
            let vertex = match entry["graphics"]["vsh"].as_str() {
                Some(vertex) => vertex.to_owned(),
                None => {
                    ensure!(!shared, "{source} has no vertex stage");
                    let path = format!("oxide_default/{source}.vsh");
                    sources_inline
                        .insert(path.clone(), json!(fullscreen_vertex(&declarations(stage))));
                    path
                }
            };
            (vertex, fragment.to_owned(), Some(stage))
        };
        let mut uniforms = Map::new();
        for (u, ty) in [
            ("modelViewMatrix", "mat4"),
            ("projectionMatrix", "mat4"),
            ("modelViewMatrixInverse", "mat4"),
            ("projectionMatrixInverse", "mat4"),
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
        let attributes: Map<_, _> = ATTRIBUTES
            .iter()
            .enumerate()
            .map(|(location, name)| {
                let ty = if *name == "vertexNormal" {
                    "vec3"
                } else {
                    "vec4"
                };
                (name.to_string(), json!({"type":ty, "location":location}))
            })
            .collect();
        // Every sampler the pass could declare, and what feeds it here.
        let mut reads = BTreeMap::<String, String>::new();
        for index in 0..COLOR_BUFFERS {
            reads.insert(format!("colortex{index}"), buffers.read[index].0.clone());
        }
        for (index, alias) in [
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
        .enumerate()
        {
            reads.insert((*alias).into(), buffers.read[index].0.clone());
        }
        // Before the translucent pass has drawn, both camera depths are the
        // opaque one.
        let scene_depth = if translucent && name != "gbuffers_water" && name != LINES_EARLY {
            SCENE_DEPTH
        } else {
            OPAQUE_DEPTH
        };
        for (sampler, attachment) in [
            ("tex", "atlas"),
            ("texture", "atlas"),
            ("gtexture", "atlas"),
            ("normals", "normals"),
            ("specular", "specular"),
            ("lightmap", "lightmap"),
            ("noisetex", "noisetex"),
            ("shadow", SHADOW_RAW_ALL),
            ("shadowtex0", SHADOW_RAW_ALL),
            ("shadowtex1", SHADOW_RAW),
            ("watershadow", SHADOW_RAW_ALL),
            ("shadowcolor", "shadowcolor0"),
            ("shadowcolor0", "shadowcolor0"),
            ("shadowcolor1", "shadowcolor1"),
            ("depthtex0", scene_depth),
            ("gdepthtex", scene_depth),
            ("depthtex1", OPAQUE_DEPTH),
            ("depthtex2", OPAQUE_DEPTH),
        ] {
            reads.insert(sampler.into(), attachment.into());
        }
        // The shadow program draws the shadow images, so it cannot sample
        // them. What it declares anyway reads the copies of the depth.
        if name == "shadow" {
            for attachment in reads.values_mut() {
                if attachment.starts_with("shadowcolor") {
                    *attachment = BLACK.into();
                } else if attachment.starts_with("shadow") {
                    *attachment = SHADOW_RAW.into();
                }
            }
        }
        for ((stage, sampler), attachment) in &stage_textures {
            if stage.is_empty() || stage == group {
                reads.insert(sampler.clone(), attachment.clone());
            }
        }
        let mut shadow_reads: BTreeMap<&str, &str> = [
            ("shadow", SHADOW_DEPTH),
            ("shadowtex0", SHADOW_DEPTH),
            ("watershadow", SHADOW_DEPTH),
            ("shadowtex1", SHADOW_DEPTH_OPAQUE),
        ]
        .into();
        if name == "shadow" {
            for attachment in shadow_reads.values_mut() {
                *attachment = SHADOW_DEPTH_OPAQUE;
            }
        }
        // What the stage really declares decides the sampling state.
        let declared: BTreeSet<String> = fragment_stage
            .map(declarations)
            .unwrap_or_default()
            .into_iter()
            .filter(|(qualifier, ty, _)| qualifier == "uniform" && ty.contains("sampler"))
            .flat_map(|(_, _, names)| names)
            .collect();
        let mut mips: BTreeSet<String> = fragment_stage
            .and_then(|stage| stage["loader_constants"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|directive| {
                if directive["value"] != true {
                    return None;
                }
                let alias = directive["name"].as_str()?.strip_suffix("MipmapEnabled")?;
                Some(buffers.read[color_slot(alias)?].0.clone())
            })
            .collect();
        // The loaders sample colour buffers with GL_LINEAR.
        let mut linear: BTreeSet<String> = declared
            .iter()
            .filter(|sampler| color_slot(sampler).is_some())
            .filter_map(|sampler| reads.get(sampler).cloned())
            .collect();
        linear.extend(mips.iter().cloned());
        linear.extend(stage_textures.values().cloned());
        if name == "final"
            && let Some(buffer) = reads
                .get("gnormal")
                .filter(|_| declared.contains("gnormal"))
        {
            mips.insert(buffer.clone());
        }
        let viewport = overrides
            .viewport(folder, &source)
            .filter(|_| !default && matches!(group, "prepare" | "deferred" | "composite"))
            .filter(|_| name != "final");
        let mut flips = Vec::new();
        let mut unwritten = Vec::new();
        let writes: Vec<String> = match name {
            "shadow" => vec!["shadowcolor0".into(), "shadowcolor1".into()],
            "final" => vec![SURFACE.into()],
            _ => {
                let routed =
                    fragment_stage.and_then(|stage| stage["draw_buffers"]["targets"].as_array());
                let targets: Vec<usize> = match routed {
                    Some(targets) => targets
                        .iter()
                        .map(|target| Ok(target.as_u64().context("Invalid color target")? as usize))
                        .collect::<Result<_>>()?,
                    // Without a routing comment `gl_FragData[n]` writes buffer
                    // n, and a stage that names none writes buffer 0.
                    None => {
                        let last = fragment_stage
                            .and_then(|stage| stage["fragment_data"].as_array())
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_u64)
                            .max()
                            .unwrap_or(0) as usize;
                        (0..=last).collect()
                    }
                };
                ensure!(
                    !targets.is_empty() && targets.len() <= 8,
                    "{source} draws to {} colour buffers",
                    targets.len()
                );
                if !shared {
                    // Swaps of buffers this program does not draw to.
                    unwritten.extend((0..COLOR_BUFFERS).filter(|index| {
                        !targets.contains(index)
                            && overrides.flip(folder, &source, *index) == Some(true)
                    }));
                }
                targets_by_pass.push((source.clone(), shared, targets.clone()));
                targets
                    .into_iter()
                    .map(|index| {
                        ensure!(index < COLOR_BUFFERS, "Invalid color target");
                        let buffer = format!("color{index}_{name}");
                        formats.insert(buffer.clone(), color_formats[index]);
                        if shared {
                            let (version, image) = &mut buffers.read[index];
                            if let Some(image) = image {
                                loaded_outputs.insert(buffer.clone(), image.clone());
                            } else {
                                *image = Some(buffer.clone());
                            }
                            *version = buffer.clone();
                            return Ok(buffer);
                        }
                        // A program that covers its target needs nothing of
                        // what the image held. One that blends, or draws to a
                        // part of it, leaves the rest showing.
                        let blends = matches!(
                            overrides.blend(folder, &source, &format!("colortex{index}")),
                            Some(Some(_))
                        );
                        let image = match &buffers.other[index].1 {
                            Some(image) if blends || viewport.is_some() => {
                                loaded_outputs.insert(buffer.clone(), image.clone());
                                image.clone()
                            }
                            _ => buffer.clone(),
                        };
                        buffers.other[index] = (buffer.clone(), Some(image));
                        if overrides.flip(folder, &source, index) != Some(false) {
                            flips.push(index);
                        }
                        Ok(buffer)
                    })
                    .collect::<Result<_>>()?
            }
        };
        for index in flips.into_iter().chain(unwritten) {
            buffers.swap(index);
        }
        drawing.push(Drawing {
            blend: writes
                .iter()
                .map(|attachment| {
                    let buffer = attachment
                        .strip_prefix("color")
                        .and_then(|rest| rest.split_once('_'))
                        .map_or(attachment.clone(), |(index, _)| format!("colortex{index}"));
                    overrides
                        .blend(folder, &source, &buffer)
                        .filter(|_| !default)
                })
                .collect(),
            viewport,
        });
        let mut pass = json!({
            "name":name, "vertex":vertex, "fragment":fragment, "after":after.iter().collect::<Vec<_>>(),
            "reads":reads, "writes":writes, "uniforms":uniforms, "varyings":{}, "attributes":attributes,
            "clip_space":if name == "final" { "opengl" } else { "opengl_offscreen" },
            "derive":{"shadow_reads":shadow_reads, "fallback_read":BLACK},
            // The light pair arrives normalized; OpenGL hands programs the
            // 0..240 range and scales it in the texture matrix.
            "legacy":{"gl_MultiTexCoord1":"vec4(lightcoord.xy * 255.0 - 8.0, 0.0, 1.0)",
                      "gl_MultiTexCoord2":"vec4(lightcoord.xy * 255.0 - 8.0, 0.0, 1.0)"},
        });
        pass["prelude"] = json!(block_prelude);
        // Before 1.13 OptiFine gave the metadata in `mc_Entity.z`.
        pass["legacy"]["mc_Entity"] = json!(
            "vec4(prism_block_id(mc_Entity.x), 0.0, floor(fract(mc_Entity.x) * 16.0 + 0.5), 0.0)"
        );
        // Chunk meshes carry the normal where `at_tangent` reads; the
        // tangent runs along the face's U axis.
        if matches!(name, "shadow" | "gbuffers_terrain" | "gbuffers_water") {
            pass["legacy"]["at_tangent"] = json!("prism_tangent(at_tangent.xyz)");
        }
        // Beta keeps GL_ALPHA_TEST at greater-than 0.1 for all world geometry,
        // including the translucent pass.
        let mut cutoff = matches!(
            name,
            "shadow"
                | "gbuffers_terrain"
                | "gbuffers_water"
                | ENTITIES
                | SIGN_TEXT
                | LABELS_GHOST
                | LABELS_BACK
                | LABELS
                | HAND
                | PARTICLES
        )
        .then_some(0.1);
        // EntityRenderer.renderRainSnow lowers it: glAlphaFunc(GL_GREATER, 0.01).
        if name == WEATHER {
            cutoff = Some(0.01);
        }
        // RenderSpider disables GL_ALPHA_TEST for the eyes. Iris, which the
        // owner chose to follow for this pass, drops only clear texels
        // (ShaderKey.ENTITIES_EYES: NON_ZERO_ALPHA, greater than 0.0001).
        if name == SPIDER_EYES {
            cutoff = Some(0.0001);
        }
        // The pack's own `alphaTest.<program>` replaces the fixed-function
        // test for whatever that program draws.
        if !default && let Some(test) = report["properties"][format!("alphaTest.{source}")].as_str()
        {
            let mut words = test.split_whitespace();
            cutoff = match (
                words.next(),
                words.next().and_then(|v| v.parse::<f64>().ok()),
            ) {
                (Some("GREATER" | "GEQUAL"), Some(value)) if (0. ..=1.).contains(&value) => {
                    Some(value)
                }
                (Some("off" | "false" | "ALWAYS"), _) => None,
                _ => cutoff,
            };
        }
        // The test reads the first output's alpha, which a float image has.
        if let Some(cutoff) = cutoff
            && writes.first().is_some_and(|first| {
                first == SURFACE
                    || formats
                        .get(first)
                        .is_some_and(|format| *format != "r32float")
            })
        {
            pass["alpha_cutoff"] = json!(cutoff);
        }
        passes.push(pass);
        sources.push(source);
        sampling.push(ColorSampling {
            mipmaps: mips,
            linear,
        });
        after = Some(name.to_owned());
    }
    let sizes = fitting_sizes(overrides.sizes, &targets_by_pass, &mut notes);
    let history = kept
        .iter()
        .enumerate()
        .filter(|(index, keep)| **keep && buffers.read[*index].0 != format!("color{index}_history"))
        .map(|(index, _)| {
            (
                buffers.read[index].0.clone(),
                format!("color{index}_history"),
            )
        })
        .collect();
    let mut manifest = json!({
        "defines":report["environment"],
        "attachments":formats,
        "external":external,
        "passes":passes,
        "options":options.overrides,
        "sources":sources_inline,
    });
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
        textures,
        history,
        drawing,
        sizes,
        clear_colors,
        notes,
    })
}

/// Each colour buffer's two images, as the loaders have them: programs read
/// one, and a fullscreen program draws into the other, which then changes
/// places with it unless `flip.` says not to. World geometry draws into the
/// one that is read.
///
/// An entry is the name of the version an image holds, and the image. No image
/// means nothing has been drawn since the clear.
struct Buffers {
    read: Vec<(String, Option<String>)>,
    other: Vec<(String, Option<String>)>,
}

impl Buffers {
    /// Both images hold the clear colour. For a buffer the pack does not
    /// clear, both stand for what the last frame left in the one it read.
    fn new(cleared: Vec<String>) -> Self {
        let read: Vec<_> = cleared.into_iter().map(|name| (name, None)).collect();
        Self {
            other: read.clone(),
            read,
        }
    }

    fn swap(&mut self, index: usize) {
        std::mem::swap(&mut self.read[index], &mut self.other[index]);
    }
}

/// The buffer sizes that can be honoured. World geometry shares the screen's
/// depth buffer, and one pass's targets must agree; a buffer that breaks
/// either rule keeps the screen's size, and so does what it is drawn with.
fn fitting_sizes(
    mut sizes: BTreeMap<usize, BufferSize>,
    passes: &[(String, bool, Vec<usize>)],
    notes: &mut Vec<String>,
) -> BTreeMap<usize, BufferSize> {
    loop {
        let misfit = passes.iter().find(|(_, geometry, targets)| {
            let first = targets.first().and_then(|index| sizes.get(index));
            targets.iter().any(|index| {
                let size = sizes.get(index);
                size != first || (*geometry && size.is_some())
            })
        });
        let Some((source, _, targets)) = misfit else {
            return sizes;
        };
        for index in targets {
            if sizes.remove(index).is_some() {
                notes.push(format!(
                    "size.buffer.colortex{index} is not used: {source} cannot draw to it"
                ));
            }
        }
    }
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn pack_ids_follow_names_metadata_and_states() {
        let report = json!({
            "block_ids": {
                "10": "minecraft:oak_leaves spruce_leaves birch_leaves",
                "11": "grass fern",
                "12": "grass_block",
                "20": "wheat",
                "21": "minecraft:wheat:age=7",
                "30": "35:14",
                "31": "wool",
                "40": "89",
            },
            "entity_ids": {"5": "minecraft:creeper Zombie", "6": "PigZombie"},
            "item_ids": {"7": "minecraft:torch lava_bucket", "8": "276"},
        });
        let blocks = block_ids(&report);
        // `grass` is the plant once the pack also names `grass_block`.
        assert_eq!(blocks[&(2, 0)], 12);
        assert_eq!(blocks[&(31, 1)], 11);
        assert_eq!(blocks[&(31, 2)], 11);
        assert_eq!(blocks[&(18, 5)], 10);
        // The narrower entry wins whatever the order.
        assert_eq!(blocks[&(59, 3)], 20);
        assert_eq!(blocks[&(59, 7)], 21);
        assert_eq!(blocks[&(35, 14)], 30);
        assert_eq!(blocks[&(35, 0)], 31);
        assert_eq!(blocks[&(89, 9)], 40);
        assert!(!blocks.contains_key(&(1, 0)));
        let prelude = block_prelude(&blocks);
        assert!(
            prelude.contains("(block == 59 && metadata == 7)"),
            "{prelude}"
        );
        assert!(prelude.contains("block == 89"), "{prelude}");

        let entities = entity_ids(&report);
        assert_eq!(entities["creeper"], 5);
        assert_eq!(entities["zombie"], 5);
        assert_eq!(entities["zombie_pigman"], 6);
        let items = item_ids(&report);
        assert_eq!(items[&50], 7);
        assert_eq!(items[&327], 7);
        assert_eq!(items[&276], 8);
    }
}
