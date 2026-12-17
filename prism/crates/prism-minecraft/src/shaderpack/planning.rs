//! Program discovery and requirement inspection, independent of a renderer.
//! A plan is not runnable: declarations are not validated or reachability-pruned.
use super::{PackProperties, PackSettings, Shaderpack};
use prism_core::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct PackProgram {
    pub name: String,
    /// Compute stages precede the optional raster stages of this program.
    pub compute: Vec<String>,
    pub stages: BTreeMap<String, String>,
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub qualifier: String,
    pub declaration: String,
}
#[derive(Clone, Debug)]
pub struct DirectiveCandidate {
    pub path: String,
    pub line: usize,
    pub text: String,
}
#[derive(Clone, Debug)]
pub struct ProgramInspection {
    /// Resolved active fragment routing; candidates below remain a raw audit.
    pub draw_buffers: Option<super::DrawBuffers>,
    pub loader_constants: Vec<super::LoaderConstant>,
    pub dependencies: BTreeSet<String>,
    /// Active preprocessor declarations, including unused library declarations.
    pub declarations: Vec<Requirement>,
    pub extensions: BTreeSet<String>,
    pub builtins: BTreeSet<String>,
    /// Literal `gl_FragData[n]` indices in the active source. Loaders route a
    /// fragment stage with no draw-buffer directive by the outputs it writes.
    pub fragment_data: BTreeSet<u32>,
    /// Includes commented constants consumed by pack loaders. Conditional activity
    /// of these candidates is not resolved by GLSL preprocessing.
    pub directive_candidates: Vec<DirectiveCandidate>,
}
impl Shaderpack {
    pub fn stage_files(&self) -> impl Iterator<Item = &str> {
        self.files()
            .filter(|p| p.rsplit_once('.').is_some_and(|(_, ext)| is_stage(ext)))
    }
    /// Use an explicit dimension set when present; otherwise use root shaders.
    /// Conditions remain qualified with the requested dimension in either case.
    pub fn programs_for_dimension(
        &self,
        dimension: &str,
        properties: &PackProperties,
        settings: &PackSettings,
    ) -> Result<Vec<PackProgram>> {
        if !matches!(dimension, "world0" | "world-1" | "world1") {
            return Err(Error::new("programs", "unsupported dimension selector"));
        }
        let directory = if self.program_directories().contains(dimension) {
            dimension
        } else {
            ""
        };
        self.programs_in_directory(directory, dimension, properties, settings)
    }
    pub fn program_directories(&self) -> BTreeSet<String> {
        self.files()
            .filter_map(|path| {
                let (parent, file) = path.rsplit_once('/').unwrap_or(("", path));
                let (name, ext) = file.rsplit_once('.')?;
                if parent.contains('/')
                    || !(parent.is_empty() || parent.starts_with("world"))
                    || !is_stage(ext)
                    || program_key(if ext == "csh" {
                        compute_name(name).0
                    } else {
                        name
                    })
                    .is_none()
                {
                    return None;
                }
                Some(parent.into())
            })
            .collect()
    }
    /// Discover one exact program directory. Dimension selection belongs to the
    /// host; this deliberately does not merge root programs into world overrides.
    pub fn programs(
        &self,
        directory: &str,
        properties: &PackProperties,
        settings: &PackSettings,
    ) -> Result<Vec<PackProgram>> {
        self.programs_in_directory(directory, directory, properties, settings)
    }
    /// Inventory an exact source directory with an explicit host condition scope.
    /// Unlike dimension resolution, this never substitutes a different directory.
    pub fn programs_in_directory(
        &self,
        directory: &str,
        condition_directory: &str,
        properties: &PackProperties,
        settings: &PackSettings,
    ) -> Result<Vec<PackProgram>> {
        if !directory.is_empty() && (!directory.starts_with("world") || directory.contains('/')) {
            return Err(Error::new("programs", "expected root or world directory"));
        }
        let macros = settings.macros();
        let mut programs: BTreeMap<String, PackProgram> = BTreeMap::new();
        for path in self.files() {
            let (parent, file) = path.rsplit_once('/').unwrap_or(("", path));
            if parent != directory {
                continue;
            }
            let Some((name, ext)) = file.rsplit_once('.') else {
                continue;
            };
            if !is_stage(ext) {
                continue;
            }
            let (name, _) = if ext == "csh" {
                compute_name(name)
            } else {
                (name, 0)
            };
            if program_key(name).is_none() {
                continue;
            }
            let qualified = if condition_directory.is_empty() {
                name.into()
            } else {
                format!("{condition_directory}/{name}")
            };
            // A root file can be disabled by its actual path as well as by
            // the selected dimension's condition when it serves as a fallback.
            let enabled = properties.enabled(&qualified, settings, &macros)?
                && (directory == condition_directory
                    || !directory.is_empty()
                    || properties.enabled(name, settings, &macros)?);
            let program = programs.entry(name.into()).or_insert_with(|| PackProgram {
                name: name.into(),
                compute: Vec::new(),
                stages: BTreeMap::new(),
                enabled,
            });
            if ext == "csh" {
                program.compute.push(path.into());
            } else {
                program.stages.insert(ext.into(), path.into());
            }
        }
        let mut programs: Vec<_> = programs.into_values().collect();
        for program in &mut programs {
            program
                .compute
                .sort_by_key(|p| compute_name(p.trim_end_matches(".csh")).1);
        }
        programs.sort_by_key(|p| program_key(&p.name).expect("recognized program"));
        Ok(programs)
    }
    /// Includes and macros are resolved, but extensions are retained as explicit
    /// requirements. Compiler preprocessing still rejects unported extensions.
    pub fn inspect_program(
        &self,
        path: &str,
        environment: &BTreeMap<String, String>,
    ) -> Result<ProgramInspection> {
        let expanded = self.expand_with_defines(path, environment)?;
        let (source, extensions) = super::preprocess_inspection(&expanded.source, environment)?;
        let tokens = prism_parser::lex(&source)?;
        let words: Vec<_> = tokens.iter().map(|t| &source[t.span.clone()]).collect();
        let mut declarations = Vec::new();
        let mut braces = 0i32;
        let mut parens = 0i32;
        let mut start = 0;
        for (i, word) in words.iter().enumerate() {
            if braces == 0 && parens == 0 && *word == "}" {
                return Err(Error::new("inspect", "unbalanced declaration"));
            }
            match *word {
                "{" => braces += 1,
                "}" => braces -= 1,
                "(" => parens += 1,
                ")" => parens -= 1,
                _ => (),
            }
            if *word == ";" && braces == 0 && parens == 0 {
                let slice = &words[start..=i];
                if let Some(qualifier) = slice.iter().find(|w| {
                    matches!(
                        **w,
                        "uniform" | "buffer" | "attribute" | "varying" | "const" | "in" | "out"
                    )
                }) {
                    declarations.push(Requirement {
                        qualifier: (*qualifier).into(),
                        declaration: slice.join(" "),
                    });
                }
                start = i + 1;
            } else if *word == "}" && braces == 0 {
                // A block with no uniform/buffer qualifier is a function or type.
                if !words[start..=i]
                    .iter()
                    .any(|w| matches!(*w, "uniform" | "buffer"))
                {
                    start = i + 1;
                }
            }
        }
        let builtins = words
            .iter()
            .filter(|w| w.starts_with("gl_") || w.starts_with("mc_") || w.starts_with("at_"))
            .map(|w| (*w).into())
            .collect();
        let fragment_data = words
            .windows(4)
            .filter(|w| w[0] == "gl_FragData" && w[1] == "[" && w[3] == "]")
            .filter_map(|w| w[2].parse().ok())
            .collect();
        let mut directive_candidates = Vec::new();
        for path in &expanded.dependencies {
            for (line, text) in self.sources[path].lines().enumerate() {
                let trimmed = text.trim();
                if trimmed.contains("DRAWBUFFERS:")
                    || trimmed.contains("RENDERTARGETS:")
                    || trimmed.contains("const ")
                        && trimmed.contains("Format")
                        && trimmed.contains('=')
                {
                    directive_candidates.push(DirectiveCandidate {
                        path: path.clone(),
                        line: line + 1,
                        text: trimmed.into(),
                    });
                }
            }
        }
        let draw_buffers = if path.ends_with(".fsh") {
            super::directives::resolve_draw_buffers(&expanded, environment)?
        } else {
            None
        };
        let loader_constants =
            super::constants::resolve_constants(&expanded, environment, path.ends_with(".fsh"))?;
        Ok(ProgramInspection {
            draw_buffers,
            loader_constants,
            dependencies: expanded.dependencies,
            declarations,
            extensions,
            builtins,
            fragment_data,
            directive_candidates,
        })
    }
}
fn is_stage(ext: &str) -> bool {
    matches!(ext, "vsh" | "fsh" | "csh" | "gsh" | "tcs" | "tes")
}
fn compute_name(name: &str) -> (&str, u8) {
    if let Some((base, suffix)) = name.rsplit_once('_')
        && suffix.len() == 1
        && suffix.as_bytes()[0].is_ascii_lowercase()
    {
        return (base, suffix.as_bytes()[0] - b'a' + 1);
    }
    (name, 0)
}
// Geometry programs are host hooks, not a fixed sequence within the frame.
fn program_key(name: &str) -> Option<(u8, u8, String)> {
    for (rank, prefix) in [
        (0, "setup"),
        (1, "begin"),
        (3, "shadowcomp"),
        (4, "prepare"),
        (6, "deferred"),
        (8, "composite"),
    ] {
        if let Some(suffix) = name.strip_prefix(prefix) {
            let index = if suffix.is_empty() {
                0
            } else {
                suffix.parse::<u8>().ok()?
            };
            if index > 99 {
                return None;
            }
            return Some((rank, index, name.into()));
        }
    }
    if name == "shadow" || name.starts_with("shadow_") && directive_order(name).is_some() {
        Some((2, 0, name.into()))
    } else if name == "final" {
        Some((9, 0, name.into()))
    } else if name.starts_with("gbuffers_") {
        Some((5, 0, name.into()))
    } else if matches!(name, "dh_terrain" | "dh_water" | "dh_generic" | "dh_shadow") {
        Some((10, 0, name.into()))
    } else {
        None
    }
}
/// Order used to apply pack-wide fragment declarations. This is separate from
/// draw order. The caller supplies only enabled, successfully inspected fragment
/// stages from one source directory.
pub fn pack_constant_winners(
    fragments: &[(String, Vec<super::LoaderConstant>)],
) -> BTreeMap<String, (&str, &super::LoaderConstant)> {
    let mut ordered: Vec<_> = fragments
        .iter()
        .filter_map(|(path, constants)| {
            let file = path.rsplit('/').next()?;
            let program = file.strip_suffix(".fsh")?;
            Some((directive_order(program)?, path.as_str(), constants))
        })
        .collect();
    ordered.sort_by_key(|(order, _, _)| *order);

    let mut winners = BTreeMap::new();
    for (_, path, constants) in ordered {
        for (name, constant) in super::fragment_pack_constants(constants) {
            winners.insert(name, (path, constant));
        }
    }
    winners
}

fn directive_order(program: &str) -> Option<(u8, u8)> {
    // Iris ProgramSet.locateDirectives: fragment arrays are scanned in this
    // order, with fixed ProgramId slots between prepare and deferred.
    for (group, prefix) in [
        (0, "shadowcomp"),
        (1, "begin"),
        (2, "prepare"),
        (4, "deferred"),
        (5, "composite"),
    ] {
        if let Some(suffix) = program.strip_prefix(prefix) {
            let index: u8 = if suffix.is_empty() {
                0
            } else {
                suffix.parse().ok()?
            };
            return (index < 100
                && !suffix.starts_with('0')
                && suffix.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some((group, index));
        }
    }
    const FIXED: &[&str] = &[
        "shadow",
        "shadow_solid",
        "shadow_cutout",
        "shadow_water",
        "shadow_entities",
        "shadow_lightning",
        "shadow_block",
        "gbuffers_basic",
        "gbuffers_line",
        "gbuffers_textured",
        "gbuffers_textured_lit",
        "gbuffers_skybasic",
        "gbuffers_skytextured",
        "gbuffers_clouds",
        "gbuffers_terrain",
        "gbuffers_terrain_solid",
        "gbuffers_terrain_cutout",
        "gbuffers_damagedblock",
        "gbuffers_block",
        "gbuffers_block_translucent",
        "gbuffers_beaconbeam",
        "gbuffers_item",
        "gbuffers_entities",
        "gbuffers_entities_translucent",
        "gbuffers_lightning",
        "gbuffers_particles",
        "gbuffers_particles_translucent",
        "gbuffers_entities_glowing",
        "gbuffers_armor_glint",
        "gbuffers_spidereyes",
        "gbuffers_hand",
        "gbuffers_weather",
        "gbuffers_water",
        "gbuffers_hand_water",
        "dh_terrain",
        "dh_water",
        "dh_generic",
        "dh_shadow",
        "final",
    ];
    FIXED
        .iter()
        .position(|name| *name == program)
        .map(|index| (3, index as u8))
}

/// Resolve the documented gbuffers fallback chain only, never composite passes.
/// Returns None when the host must retain ordinary rendering for this hook.
pub fn geometry_fallback<'a>(
    requested: &'a str,
    programs: &'a [PackProgram],
) -> Option<&'a PackProgram> {
    let mut name = requested;
    loop {
        if let Some(program) = programs.iter().find(|p| {
            p.name == name
                && p.enabled
                && p.stages.contains_key("vsh")
                && p.stages.contains_key("fsh")
        }) {
            return Some(program);
        }
        name = match name {
            "gbuffers_line" | "gbuffers_textured" | "gbuffers_skybasic" => "gbuffers_basic",
            "gbuffers_textured_lit"
            | "gbuffers_skytextured"
            | "gbuffers_clouds"
            | "gbuffers_beaconbeam"
            | "gbuffers_armor_glint"
            | "gbuffers_spidereyes" => "gbuffers_textured",
            "gbuffers_terrain" | "gbuffers_entities" | "gbuffers_hand" | "gbuffers_weather"
            | "gbuffers_particles" => "gbuffers_textured_lit",
            "gbuffers_damagedblock"
            | "gbuffers_block"
            | "gbuffers_water"
            | "gbuffers_terrain_solid"
            | "gbuffers_terrain_cutout" => "gbuffers_terrain",
            "gbuffers_hand_water" => "gbuffers_hand",
            "gbuffers_particles_translucent" => "gbuffers_particles",
            "gbuffers_block_translucent" => "gbuffers_block",
            "gbuffers_entities_translucent" | "gbuffers_lightning" => "gbuffers_entities",
            _ => return None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_conditions_apply_to_root_sources_only() -> Result<()> {
        let pack = Shaderpack {
            sources: ["composite.fsh", "world-1/composite.fsh"]
                .into_iter()
                .map(|path| (path.into(), String::new()))
                .collect(),
        };
        let settings = PackSettings::default();
        let properties = PackProperties::parse(
            "program.composite.enabled=false\nprogram.world-1/composite.enabled=true",
            &settings.macros(),
        )?;
        assert!(!pack.programs_for_dimension("world0", &properties, &settings)?[0].enabled);
        assert!(pack.programs_for_dimension("world-1", &properties, &settings)?[0].enabled);
        Ok(())
    }

    #[test]
    fn fragment_precedence_uses_loader_order_instead_of_draw_or_input_order() -> Result<()> {
        let sources = [
            (
                "world0/gbuffers_weather.fsh",
                "const int shadowMapResolution=1024;",
            ),
            (
                "world0/gbuffers_water.fsh",
                "const int shadowMapResolution=2048;",
            ),
            ("world0/final.fsh", "const float shadowDistance=16.0;"),
            ("world0/deferred.fsh", "const float shadowDistance=32.0;"),
            ("world0/begin.fsh", "const int noiseTextureResolution=128;"),
            (
                "world0/shadowcomp.fsh",
                "const int noiseTextureResolution=64;",
            ),
            (
                "world0/gbuffers_unknown.fsh",
                "const int shadowMapResolution=4096;",
            ),
        ];
        let pack = Shaderpack {
            sources: sources
                .into_iter()
                .map(|(p, s)| (p.into(), s.into()))
                .collect(),
        };
        let fragments = sources
            .iter()
            .map(|(path, _)| {
                Ok((
                    (*path).into(),
                    pack.loader_constants(path, &BTreeMap::new())?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let winners = pack_constant_winners(&fragments);
        assert_eq!(
            winners["shadowMapResolution"].0,
            "world0/gbuffers_water.fsh"
        );
        assert_eq!(winners["shadowDistance"].0, "world0/deferred.fsh");
        assert_eq!(winners["noiseTextureResolution"].0, "world0/begin.fsh");
        Ok(())
    }

    #[test]
    fn numeric_order_compute_order_and_dimension_isolation() -> Result<()> {
        let pack = Shaderpack {
            sources: [
                "composite10.fsh",
                "composite2.csh",
                "composite2_b.csh",
                "composite2_a.csh",
                "world0/composite.fsh",
                "gbuffers_basic.vsh",
                "gbuffers_basic.fsh",
            ]
            .into_iter()
            .map(|p| (p.into(), "void main(){}".into()))
            .collect(),
        };
        let props = PackProperties::default();
        let settings = PackSettings::default();
        let programs = pack.programs("", &props, &settings)?;
        assert_eq!(
            programs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["gbuffers_basic", "composite2", "composite10"]
        );
        assert_eq!(
            programs[1].compute,
            ["composite2.csh", "composite2_a.csh", "composite2_b.csh"]
        );
        assert_eq!(pack.programs("world0", &props, &settings)?.len(), 1);
        assert_eq!(
            geometry_fallback("gbuffers_water", &programs).unwrap().name,
            "gbuffers_basic"
        );
        assert!(geometry_fallback("composite1", &programs).is_none());
        Ok(())
    }
    #[test]
    fn beta_dimensions_resolve_fallbacks_with_the_requested_condition_scope() -> Result<()> {
        let pack = Shaderpack {
            sources: [
                "gbuffers_basic.vsh",
                "gbuffers_basic.fsh",
                "gbuffers_terrain.vsh",
                "gbuffers_terrain.fsh",
                "gbuffers_water.fsh",
                "world0/gbuffers_basic.vsh",
                "world0/gbuffers_basic.fsh",
            ]
            .into_iter()
            .map(|path| (path.into(), "void main(){}".into()))
            .collect(),
        };
        let settings = PackSettings::default();
        let properties = PackProperties::parse(
            "program.world-1/gbuffers_terrain.enabled=false\n",
            &settings.macros(),
        )?;
        let overworld = pack.programs_for_dimension("world0", &properties, &settings)?;
        let water = geometry_fallback("gbuffers_water", &overworld).unwrap();
        assert_eq!(water.stages["vsh"], "world0/gbuffers_basic.vsh");
        let nether = pack.programs_for_dimension("world-1", &properties, &settings)?;
        assert!(
            nether
                .iter()
                .any(|p| p.name == "gbuffers_terrain" && !p.enabled)
        );
        let water = geometry_fallback("gbuffers_water", &nether).unwrap();
        assert_eq!(water.stages["vsh"], "gbuffers_basic.vsh");
        let nether =
            pack.programs_for_dimension("world-1", &PackProperties::default(), &settings)?;
        assert_eq!(
            geometry_fallback("gbuffers_water", &nether).unwrap().name,
            "gbuffers_terrain"
        );
        Ok(())
    }

    #[test]
    fn inspection_retains_extensions_storage_and_unused_declarations() -> Result<()> {
        let pack=Shaderpack {sources:[("composite.csh".into(),"#version 430\n#extension GL_ARB_shader_storage_buffer_object : enable\n#if 0\nuniform float inactive;\n#endif\nlayout(std430,binding=0) buffer Exposure { float exposure; };\nuniform sampler3D clouds;\nconst ivec3 workGroups=ivec3(1);\nvoid main(){exposure=1.;}".into())].into()};
        let report = pack.inspect_program("composite.csh", &BTreeMap::new())?;
        assert_eq!(report.extensions.len(), 1);
        assert_eq!(report.declarations.len(), 3);
        assert!(report.declarations.iter().any(|d| d.qualifier == "buffer"));
        assert!(
            !report
                .declarations
                .iter()
                .any(|d| d.declaration.contains("inactive"))
        );
        // The extension is reported above and left out of what is converted.
        let converted = pack.preprocess("composite.csh", &BTreeMap::new())?;
        assert!(!converted.contains("#extension"));
        Ok(())
    }
}
