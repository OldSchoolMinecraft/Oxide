//! Per-program `pack-import` fixtures generated from a local pack archive.
//!
//! Each program is linked on its own with stand-in attachments, so these check
//! Prism's lowering and Oxide's layouts without the gameplay pipeline.
use super::*;
use serde_json::{Map, json};

fn run(command: &mut std::process::Command) -> Result<()> {
    let result = command.output().context("Starting prism-cli")?;
    ensure!(
        result.status.success(),
        "prism-cli failed: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}

pub(super) struct Imports {
    cli: PathBuf,
    archive: PathBuf,
    plan: Value,
    sources: BTreeMap<String, String>,
    pub root: PathBuf,
}

impl Drop for Imports {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Imports {
    /// Plans the archive from `OXIDE_TEST_SEUS_ZIP` with its default options.
    pub fn from_environment(label: &str) -> Result<Self> {
        use std::io::Read;
        let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
            .map(PathBuf::from)
            .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
        let cli = crate::debug_shaders::compiler()?;
        crate::debug_shaders::abi::check(&cli)?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.local/prism-gameplay/imports-{label}-{}",
            std::process::id()
        ));
        if root.exists() {
            std::fs::remove_dir_all(&root)?;
        }
        std::fs::create_dir_all(&root)?;
        let report = root.join("plan.json");
        run(std::process::Command::new(&cli)
            .arg("pack-plan")
            .arg(&archive)
            .arg("--output")
            .arg(&report))?;
        let plan: Value = serde_json::from_slice(&std::fs::read(report)?)?;
        ensure!(plan["schema"] == crate::debug_shaders::abi::PACK_PLAN);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive)?)?;
        let mut sources = BTreeMap::new();
        for index in 0..zip.len() {
            let mut file = zip.by_index(index)?;
            let Some(name) = file.name()?.strip_prefix("shaders/").map(str::to_owned) else {
                continue;
            };
            if name.ends_with(".fsh") {
                let mut text = String::new();
                file.read_to_string(&mut text)?;
                sources.insert(name, text);
            }
        }
        Ok(Self {
            cli,
            archive,
            plan,
            sources,
            root,
        })
    }

    /// `(directory, program)` for every enabled program; the root is `""`.
    pub fn enabled(&self) -> Result<Vec<(String, String)>> {
        let mut programs = Vec::new();
        for directory in self.plan["directories"]
            .as_array()
            .context("Missing pack directories")?
        {
            let name = directory["directory"].as_str().unwrap_or_default();
            for program in directory["programs"].as_array().into_iter().flatten() {
                if program["enabled"] == true {
                    programs.push((
                        name.to_owned(),
                        program["name"].as_str().context("Program name")?.to_owned(),
                    ));
                }
            }
        }
        Ok(programs)
    }

    /// Imports one program. `formats` overrides the stand-in attachment
    /// formats and `settings` adds pass fields such as `clip_space`.
    pub fn import(
        &self,
        directory: &str,
        program: &str,
        formats: &[(&str, &str)],
        settings: Value,
    ) -> Result<PathBuf> {
        let entry = self.plan["directories"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["directory"].as_str().unwrap_or_default() == directory)
            .and_then(|entry| {
                entry["programs"]
                    .as_array()?
                    .iter()
                    .find(|entry| entry["name"] == program)
            })
            .with_context(|| format!("Missing {directory}/{program}"))?;
        let mut uniforms: Map<String, Value> = [
            ("modelViewMatrix", "mat4"),
            ("projectionMatrix", "mat4"),
            ("normalMatrix", "mat3"),
            ("textureMatrix0", "mat4"),
            ("textureMatrix1", "mat4"),
            ("fogStart", "float"),
            ("fogEnd", "float"),
            ("fixedFogColor", "vec4"),
            ("fogDensity", "float"),
            ("fogScale", "float"),
        ]
        .into_iter()
        .map(|(name, ty)| (name.to_owned(), json!(ty)))
        .collect();
        let mut attributes: Map<String, Value> = [
            ("position", "vec4"),
            ("vertexNormal", "vec3"),
            ("vertexColor", "vec4"),
            ("texcoord0", "vec4"),
            ("lightcoord", "vec4"),
        ]
        .into_iter()
        .enumerate()
        .map(|(location, (name, ty))| (name.to_owned(), json!({"type":ty,"location":location})))
        .collect();
        let mut varyings = Map::new();
        let mut next_varying = 0;
        let mut reads = Map::new();
        let mut attachments = Map::new();
        let stages = entry["stages"].as_array().context("Missing stages")?;
        for declaration in stages
            .iter()
            .filter_map(|stage| stage["declarations"].as_array())
            .flatten()
        {
            let mut words = declaration["source"]
                .as_str()
                .context("Missing declaration")?
                .split(|c: char| c.is_whitespace() || matches!(c, ';' | ','))
                .filter(|word| !word.is_empty());
            let qualifier = words.next().unwrap_or_default();
            if !matches!(qualifier, "uniform" | "attribute" | "varying") {
                continue;
            }
            let ty = words.next().context("Missing declaration type")?;
            for name in words {
                match qualifier {
                    "uniform" if ty.starts_with("sampler") => {
                        reads.insert(name.into(), json!(name));
                        let format = if ty == "sampler2DShadow" {
                            "depth32float"
                        } else {
                            "rgba16float"
                        };
                        attachments.insert(name.into(), json!(format));
                    }
                    "uniform" => {
                        uniforms.insert(name.into(), json!(ty));
                    }
                    "varying" if !varyings.contains_key(name) => {
                        varyings.insert(name.into(), json!({"type":ty,"location":next_varying}));
                        next_varying += match ty {
                            "mat3" => 3,
                            "mat4" => 4,
                            _ => 1,
                        };
                    }
                    "attribute" if !attributes.contains_key(name) => {
                        let location = attributes.len();
                        attributes.insert(name.into(), json!({"type":ty,"location":location}));
                    }
                    _ => {}
                }
            }
        }
        let fragment = entry["graphics"]["fsh"].as_str().context("Fragment path")?;
        let stage = stages
            .iter()
            .find(|stage| stage["path"] == fragment)
            .context("Missing fragment stage")?;
        let count = match stage["draw_buffers"]["targets"].as_array() {
            Some(targets) => targets.len(),
            None => {
                // Without a routing comment the outputs are the indexed writes.
                let source = self.sources.get(fragment).context("Fragment source")?;
                source
                    .split("gl_FragData")
                    .skip(1)
                    .filter_map(|rest| {
                        let rest = rest.trim_start().strip_prefix('[')?;
                        rest[..rest.find(']')?].trim().parse::<usize>().ok()
                    })
                    .max()
                    .map_or(1, |index| index + 1)
            }
        };
        let external: Vec<_> = reads.keys().cloned().collect();
        let writes: Vec<_> = (0..count).map(|index| format!("output{index}")).collect();
        for write in &writes {
            attachments.insert(write.clone(), json!("rgba16float"));
        }
        for (name, format) in formats {
            ensure!(attachments.contains_key(*name), "No attachment {name}");
            attachments.insert((*name).into(), json!(format));
        }
        let mut pass = json!({
            "name":program, "vertex":entry["graphics"]["vsh"], "fragment":fragment,
            "after":[], "reads":reads, "writes":writes, "uniforms":uniforms,
            "varyings":varyings, "attributes":attributes,
        });
        for (key, value) in settings.as_object().into_iter().flatten() {
            pass[key] = value.clone();
        }
        let manifest = json!({
            "defines":self.plan["environment"], "attachments":attachments,
            "external":external, "passes":[pass],
        });
        let label = if directory.is_empty() {
            "root"
        } else {
            directory
        };
        let output = self.root.join(format!("{label}-{program}"));
        let spec = output.with_extension("json");
        std::fs::write(&spec, serde_json::to_vec(&manifest)?)?;
        run(std::process::Command::new(&self.cli)
            .arg("pack-import")
            .arg(&self.archive)
            .arg(spec)
            .arg(&output))
        .with_context(|| format!("Importing {label}/{program}"))?;
        Ok(output)
    }
}
