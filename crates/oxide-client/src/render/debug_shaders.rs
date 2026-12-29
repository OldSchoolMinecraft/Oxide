//! Debug-build shader testing. No persisted selection and no release menu.
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};

pub(crate) mod abi;
pub(crate) mod overrides;
pub(crate) mod prism;
pub(crate) mod terrain_pack;

pub const PAGE_ROWS: usize = 3;
#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
}
pub struct Stage {
    pub name: String,
    pub source: String,
    pub input: Option<usize>,
    pub mipmaps: bool,
}
pub struct Candidate {
    pub stages: Vec<Stage>,
    pub note: String,
    pub dimension: Option<i8>,
    pub terrain: Option<std::sync::Arc<terrain_pack::Pack>>,
}
impl Candidate {
    /// The preview ABI has one input per pass and presents only the last pass.
    /// Inventory-only branches cannot affect that image and must not cost frames.
    fn presentation_stages(&self) -> Result<Vec<usize>> {
        ensure!(
            !self.stages.is_empty() && self.stages.len() <= 32,
            "Expected 1..32 stages"
        );
        for (index, stage) in self.stages.iter().enumerate() {
            ensure!(stage.input.is_none_or(|i| i < index), "Invalid pass input");
        }
        let mut live = Vec::new();
        let mut next = Some(self.stages.len() - 1);
        while let Some(index) = next {
            live.push(index);
            next = self.stages[index].input;
        }
        live.reverse();
        Ok(live)
    }
}
#[derive(Default)]
pub struct Menu {
    pub entries: Vec<Entry>,
    pub page: usize,
    pub active: Option<Entry>,
    pub notice: String,
    dimension: i8,
    last_pack_request: Option<(PathBuf, i8)>,
    pending: Option<Pending>,
}

struct Pending {
    entry: Entry,
    dimension: Option<i8>,
    receive: Receiver<Result<Candidate, String>>,
}

/// A shader pack: a ZIP, or a folder as one unzips (`folder_pack`).
fn is_pack(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "zip") || path.is_dir()
}

/// Whether a folder is an unzipped shader pack, as Iris and OptiFine take one: `shaders/`
/// in it, or in the one folder it holds (a ZIP unzipped into a folder of its own name).
fn folder_pack(directory: &Path) -> bool {
    if directory.join("shaders").is_dir() {
        return true;
    }
    let Ok(children) = std::fs::read_dir(directory) else {
        return false;
    };
    let folders: Vec<PathBuf> = children
        .take(64)
        .flatten()
        .map(|child| child.path())
        .filter(|child| child.is_dir())
        .collect();
    matches!(folders.as_slice(), [only] if only.join("shaders").is_dir())
}

impl Menu {
    pub fn cancel(&mut self) {
        self.pending = None;
        self.last_pack_request = None;
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn refresh(&mut self) -> Result<()> {
        self.entries = entries(&pack_directory())?;
        self.page = self
            .page
            .min(self.entries.len().saturating_sub(1) / PAGE_ROWS);
        Ok(())
    }
    pub fn start(&mut self, entry: Entry) {
        if self.busy() {
            return;
        }
        let dimension = is_pack(&entry.path).then_some(self.dimension);
        if let Some(dimension) = dimension {
            self.last_pack_request = Some((entry.path.clone(), dimension));
        }
        self.notice = format!("Loading {}...", entry.name);
        let (send, receive) = mpsc::channel();
        let path = entry.path.clone();
        self.pending = Some(Pending {
            entry,
            dimension,
            receive,
        });
        std::thread::spawn(move || {
            let result = load(&path, dimension.unwrap_or_default()).map_err(|e| format!("{e:#}"));
            let _ = send.send(result);
        });
    }

    pub fn update_dimension(&mut self, dimension: i8) {
        self.dimension = dimension;
        if !self.busy()
            && let Some(entry) = &self.active
            && is_pack(&entry.path)
            && !self
                .last_pack_request
                .as_ref()
                .is_some_and(|(path, last_dimension)| {
                    *path == entry.path && *last_dimension == dimension
                })
        {
            self.start(entry.clone());
        }
    }

    pub fn poll(&mut self) -> Option<Result<(Entry, Candidate), String>> {
        let result = match self.pending.as_ref()?.receive.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Shader loader stopped".into()),
        };
        let pending = self.pending.take().expect("received a pending job");
        if pending
            .dimension
            .is_some_and(|dimension| dimension != self.dimension)
        {
            self.start(pending.entry);
            return None;
        }
        Some(result.map(|candidate| (pending.entry, candidate)))
    }
}
/// The folder the menu scans. It also holds the converter's scratch space
/// and diagnostics. Tests stay inside the ignored `.local` tree so an
/// unattended run never writes to the player's data folder.
fn pack_directory() -> PathBuf {
    #[cfg(test)]
    return Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    #[cfg(not(test))]
    crate::settings::root().join("shaderpacks")
}
fn entries(directory: &Path) -> Result<Vec<Entry>> {
    std::fs::create_dir_all(directory)?;
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(directory)?.take(1024) {
        let entry = entry?;
        let path = entry.path();
        // Folders starting with a dot are the converter's own (`.prism-debug`).
        if entry.file_type()?.is_dir()
            && !entry.file_name().to_string_lossy().starts_with('.')
            && folder_pack(&path)
        {
            entries.push(Entry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path,
            });
            continue;
        }
        if !entry.file_type()?.is_file() {
            continue;
        }
        if !matches!(
            path.extension().and_then(|v| v.to_str()),
            Some("zip" | "wgsl" | "json")
        ) {
            continue;
        }
        entries.push(Entry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path,
        });
    }
    entries.sort_by_key(|e| e.name.to_lowercase());
    Ok(entries)
}
fn text(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(2 * 1024 * 1024 + 1)
        .read_to_string(&mut text)?;
    ensure!(text.len() <= 2 * 1024 * 1024, "Shader file exceeds 2 MiB");
    Ok(text)
}
pub(crate) fn load(path: &Path, dimension: i8) -> Result<Candidate> {
    if path.is_dir() {
        return convert_pack(path, dimension);
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("zip") => convert_pack(path, dimension),
        Some("wgsl") => Ok(Candidate {
            stages: vec![Stage {
                name: "final".into(),
                source: text(path)?,
                input: None,
                mipmaps: false,
            }],
            note: "1 active pass (exported artifact)".into(),
            dimension: None,
            terrain: None,
        }),
        Some("json") => bundle(path),
        _ => bail!("Choose a shader pack (ZIP or folder), WGSL artifact or debug pipeline JSON"),
    }
}
fn bundle(path: &Path) -> Result<Candidate> {
    let json: serde_json::Value = serde_json::from_str(&text(path)?)?;
    ensure!(
        json["abi"] == abi::DEBUG_CHAIN,
        "Expected {} bundle",
        abi::DEBUG_CHAIN
    );
    let passes = json["passes"].as_array().context("Missing passes array")?;
    ensure!(
        !passes.is_empty() && passes.len() <= 32,
        "Expected 1..32 passes"
    );
    let root = path
        .parent()
        .context("Missing bundle directory")?
        .canonicalize()?;
    let mut stages: Vec<Stage> = Vec::new();
    for pass in passes {
        let name = pass["name"].as_str().context("Missing pass name")?;
        ensure!(
            name != "scene" && !name.is_empty() && !stages.iter().any(|p| p.name == name),
            "Invalid/duplicate pass name"
        );
        let input = pass["input"]
            .as_str()
            .context("Each pass needs an explicit input")?;
        let input = if input == "scene" {
            None
        } else {
            Some(
                stages
                    .iter()
                    .position(|p| p.name == input)
                    .context("Input must be scene or an earlier pass")?,
            )
        };
        let file = root
            .join(pass["file"].as_str().context("Missing pass file")?)
            .canonicalize()?;
        ensure!(
            file.starts_with(&root),
            "Pass file escapes bundle directory"
        );
        stages.push(Stage {
            name: name.into(),
            source: text(&file)?,
            input,
            mipmaps: pass["mipmaps"].as_bool().unwrap_or(false),
        });
    }
    let mut candidate = Candidate {
        note: String::new(),
        stages,
        dimension: None,
        terrain: None,
    };
    let count = candidate.presentation_stages()?.len();
    candidate.note = format!(
        "{count} visible passes; {} unused skipped (explicit bundle)",
        candidate.stages.len() - count
    );
    Ok(candidate)
}
/// A pack's settings: its own defaults, or what `PACK.zip.options` (JSON) chooses. The
/// file is optional: a pack runs on the terrain pipeline without one.
struct PackOptions {
    profile: Option<String>,
    overrides: serde_json::Map<String, serde_json::Value>,
    /// The pack lights the world (`terrain_pack`). Off, only the image preview runs.
    terrain_pipeline: bool,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            profile: None,
            overrides: Default::default(),
            terrain_pipeline: true,
        }
    }
}

impl PackOptions {
    fn read(path: &Path) -> Result<Self> {
        let mut settings = path.as_os_str().to_owned();
        settings.push(".options");
        let settings = Path::new(&settings);
        // A renamed archive keeps its settings: the names may differ in case.
        let renamed = (!settings.exists())
            .then(|| {
                let wanted = settings.file_name()?.to_str()?.to_lowercase();
                std::fs::read_dir(settings.parent()?)
                    .ok()?
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.to_lowercase() == wanted)
                    })
            })
            .flatten();
        let settings = renamed.as_deref().unwrap_or(settings);
        let contents = match text(settings) {
            Ok(contents) => contents,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(error).with_context(|| format!("Reading {}", settings.display()));
            }
        };
        let json: serde_json::Value = serde_json::from_str(&contents)
            .with_context(|| format!("Parsing {}", settings.display()))?;
        let mut options = Self::default();
        for (key, value) in json
            .as_object()
            .context("Expected a pack settings object")?
        {
            match key.as_str() {
                "profile" => {
                    options.profile =
                        Some(value.as_str().context("Expected a profile name")?.into());
                }
                "terrain_pipeline" => {
                    options.terrain_pipeline = value
                        .as_bool()
                        .context("Expected a boolean terrain_pipeline")?;
                }
                "options" => {
                    for (name, value) in value.as_object().context("Expected an options object")? {
                        ensure!(!name.contains('='), "Invalid option name {name}");
                        let value = match value {
                            serde_json::Value::String(_) | serde_json::Value::Bool(_) => {
                                value.clone()
                            }
                            serde_json::Value::Number(value) => {
                                serde_json::Value::String(value.to_string())
                            }
                            _ => bail!("Expected a boolean, number or menu value for {name}"),
                        };
                        options.overrides.insert(name.clone(), value);
                    }
                }
                _ => bail!("Unknown pack setting {key}"),
            }
        }
        Ok(options)
    }

    fn apply(&self, command: &mut prism::Command) {
        if let Some(profile) = &self.profile {
            command.arg("--profile").arg(profile);
        }
        for (name, value) in &self.overrides {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            command.arg("--option").arg(format!("{name}={value}"));
        }
    }
}

fn convert_pack(path: &Path, dimension: i8) -> Result<Candidate> {
    abi::check()?;
    let options = PackOptions::read(path)?;
    let cache = pack_directory().join(".prism-debug");
    std::fs::create_dir_all(&cache)?;
    let archive = if path.is_dir() {
        zip_folder(path, &cache)?
    } else {
        path.to_owned()
    };
    if !options.terrain_pipeline {
        return preview_pack(&archive, dimension, &options, &cache);
    }
    match terrain_pack(&archive, dimension, &options, &cache) {
        Ok(candidate) => Ok(candidate),
        // A pack the terrain pipeline cannot run gets what the image preview makes of it,
        // and the note says why.
        Err(terrain) => match preview_pack(&archive, dimension, &options, &cache) {
            Ok(mut candidate) => {
                candidate.note = format!(
                    "Pack lighting unavailable ({terrain:#}). {}",
                    candidate.note
                );
                Ok(candidate)
            }
            // The terrain pipeline's reason is the one the menu shows. The preview's lists
            // every program, and stays in its `failure-*.log` and on stderr.
            Err(preview) => {
                eprintln!("Shader pack image preview: {preview:#}");
                Err(terrain)
            }
        },
    }
}

/// An unzipped pack zipped again for the converter, which reads ZIPs: `folder-NAME.zip` in
/// the converter's folder. It is made anew at each load, so that changes to the folder show,
/// and stays while the pack is in use: its custom uniforms read it again whenever the world's
/// pipeline is rebuilt.
fn zip_folder(folder: &Path, cache: &Path) -> Result<PathBuf> {
    use std::io::Write;
    // Prism refuses more entries than this; the size keeps a wrong folder from filling a disk.
    const MAX_FILES: usize = 8192;
    const MAX_BYTES: u64 = 512 * 1024 * 1024;
    let name: String = folder
        .file_name()
        .context("A shader pack folder needs a name")?
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_. ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let target = cache.join(format!("folder-{name}.zip"));
    let staging = cache.join(format!("folder-{name}-{}.zip.part", std::process::id()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let result = (|| -> Result<()> {
        let mut zip =
            zip::ZipWriter::new(std::io::BufWriter::new(std::fs::File::create(&staging)?));
        let (mut files, mut bytes) = (0, 0);
        let mut pending = vec![folder.to_owned()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let path = entry.path();
                if kind.is_dir() {
                    if entry.file_name() != ".git" {
                        pending.push(path);
                    }
                    continue;
                }
                // Links are left out: a pack's files are its own.
                if !kind.is_file() {
                    continue;
                }
                files += 1;
                bytes += entry.metadata()?.len();
                ensure!(
                    files <= MAX_FILES && bytes <= MAX_BYTES,
                    "{} holds more than a shader pack does ({MAX_FILES} files or 512 MiB)",
                    folder.display()
                );
                let relative: Vec<_> = path
                    .strip_prefix(folder)?
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect();
                zip.start_file(relative.join("/"), stored)?;
                std::io::copy(&mut std::fs::File::open(&path)?, &mut zip)?;
            }
        }
        zip.finish()?.flush()?;
        Ok(())
    })();
    match result {
        Ok(()) => std::fs::rename(&staging, &target)?,
        Err(error) => {
            let _ = std::fs::remove_file(&staging);
            return Err(error.context(format!("Reading {}", folder.display())));
        }
    }
    Ok(target)
}

/// A scratch folder of the converter's for one conversion, and the conversion's number.
fn work_directory(cache: &Path) -> Result<(PathBuf, u64)> {
    static NEXT_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let job = NEXT_JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let output = cache.join(format!("candidate-{}-{job}", std::process::id()));
    if output.exists() {
        std::fs::remove_dir_all(&output)?;
    }
    Ok((output, job))
}

/// The pack on the terrain pipeline: its programs light the world (`terrain_pack`).
fn terrain_pack(
    archive: &Path,
    dimension: i8,
    options: &PackOptions,
    cache: &Path,
) -> Result<Candidate> {
    let (output, _) = work_directory(cache)?;
    std::fs::create_dir(&output)?;
    let result = terrain_pack::Pack::load(archive, &output, dimension, options);
    // The plan, the contract and the linked programs, for a look at
    // what a pack was given.
    if std::env::var_os("OXIDE_KEEP_PACK_IMPORT").is_none() {
        let _ = std::fs::remove_dir_all(output);
    }
    let terrain = result?;
    // Name the program behind the sky hook so a fallback is visible.
    let sky = terrain
        .programs
        .iter()
        .find(|program| program.info["name"] == terrain_pack::SKY)
        .map_or("none, cleared to fog", |program| program.source.as_str());
    Ok(Candidate {
        stages: Vec::new(),
        note: format!(
            "Experimental Prism terrain and lighting (world{dimension}); sky program: {sky}"
        ),
        dimension: Some(dimension),
        terrain: Some(std::sync::Arc::new(terrain)),
    })
}

/// The pack's image passes over the native frame (`pack-preview`).
fn preview_pack(
    archive: &Path,
    dimension: i8,
    options: &PackOptions,
    cache: &Path,
) -> Result<Candidate> {
    let (output, job) = work_directory(cache)?;
    let selector = format!("world{dimension}");
    let mut command = prism::Command::new("pack-preview");
    command
        .arg(archive)
        .arg(&output)
        .arg("--dimension")
        .arg(&selector);
    options.apply(&mut command);
    let conversion = command.output()?;
    if !conversion.success {
        std::fs::write(
            cache.join(format!("failure-{}-{job}.log", std::process::id())),
            &conversion.stderr,
        )?;
        bail!(
            "Pack blocked: {}",
            String::from_utf8_lossy(&conversion.stderr).trim()
        );
    }
    let result = (|| -> Result<Candidate> {
        let manifest = output.join("pipeline.json");
        let report: serde_json::Value = serde_json::from_str(&text(&manifest)?)?;
        ensure!(
            report["dimension"] == selector,
            "Prism returned the wrong dimension"
        );
        std::fs::copy(
            &manifest,
            cache.join(format!("inventory-{}-{job}.json", std::process::id())),
        )?;
        let diagnostics = report["diagnostics"].as_array();
        let count = |status: &str| {
            diagnostics.map_or(0, |rows| {
                rows.iter().filter(|p| p["status"] == status).count()
            })
        };
        let mut candidate = bundle(&manifest)?;
        candidate.dimension = Some(dimension);
        let live = candidate.presentation_stages()?;
        let skipped = candidate.stages.len() - live.len();
        let tone_mapping_only = diagnostics.is_some_and(|rows| {
            rows.iter()
                .any(|row| row["program"] == "final" && row["mode"] == "tone-mapping-only")
        });
        let scope = if tone_mapping_only {
            "Tone mapping only; pack lighting/shadows unavailable."
        } else if live.len() == 1 {
            "Final filter only; pack lighting/shadows unavailable."
        } else {
            "Partial image preview; full pack unavailable."
        };
        candidate.note = format!(
            "{scope} {selector}: {} visible; {skipped} unused skipped; {} disabled; {} blocked",
            live.len(),
            count("disabled-by-pack-settings"),
            count("blocked")
        );
        Ok(candidate)
    })();
    let _ = std::fs::remove_dir_all(output);
    result
}

/// All contributing stages and bind groups validate before replacing live state.
struct Image {
    sampled: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
    mip_bindings: Vec<wgpu::BindGroup>,
}
impl Image {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        generator: &MipGenerator,
        mipmaps: bool,
    ) -> Self {
        let count = if mipmaps {
            u32::BITS - size.0.max(size.1).leading_zeros()
        } else {
            1
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Debug shader image"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let sampled = texture.create_view(&Default::default());
        let levels: Vec<_> = (0..count)
            .map(|base_mip_level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let layout = generator.pipeline.get_bind_group_layout(0);
        let mip_bindings = levels
            .iter()
            .take(levels.len() - 1)
            .map(|source| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Cached mip source"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    }],
                })
            })
            .collect();
        Self {
            sampled,
            levels,
            mip_bindings,
        }
    }
}
struct MipGenerator {
    pipeline: wgpu::RenderPipeline,
}
impl MipGenerator {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Result<Self> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module=device.create_shader_module(wgpu::ShaderModuleDescriptor {label:Some("Debug mip generation"),source:wgpu::ShaderSource::Wgsl(r#"
@group(0) @binding(0) var image: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let p=array(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.))[index];return vec4(p,0.,1.);
}
@fragment fn fs(@builtin(position) position:vec4<f32>)->@location(0) vec4<f32> {
    let p=vec2<i32>(position.xy)*2;let limit=vec2<i32>(textureDimensions(image))-1;
    return (textureLoad(image,min(p,limit),0)+textureLoad(image,min(p+vec2(1,0),limit),0)+textureLoad(image,min(p+vec2(0,1),limit),0)+textureLoad(image,min(p+vec2(1,1),limit),0))*0.25;
}
"#.into())});
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Debug mip generation"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            bail!("Mipmap pipeline: {error}");
        }
        Ok(Self { pipeline })
    }
    fn encode(&self, encoder: &mut wgpu::CommandEncoder, image: &Image) {
        for (target, bindings) in image.levels.iter().skip(1).zip(&image.mip_bindings) {
            let attachments = [Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Debug mip"),
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
pub struct Pipeline {
    pub scene: wgpu::TextureView,
    pub dimension: Option<i8>,
    image: Image,
    passes: Vec<crate::prism_postprocess::FinalPass>,
    outputs: Vec<Image>,
    inputs: Vec<Option<usize>>,
    mipmaps: Vec<bool>,
    image_mips: Vec<bool>,
    generator: MipGenerator,
    format: wgpu::TextureFormat,
}
impl Pipeline {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        candidate: &Candidate,
    ) -> Result<Self> {
        let live = candidate.presentation_stages()?;
        ensure!(
            matches!(
                format,
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            ),
            "Preview requires non-sRGB RGBA/BGRA8"
        );
        ensure!(
            size.0 > 0
                && size.1 > 0
                && size.0 <= device.limits().max_texture_dimension_2d
                && size.1 <= device.limits().max_texture_dimension_2d,
            "Viewport exceeds device limits"
        );
        let estimate = u64::from(size.0) * u64::from(size.1) * 4 * (live.len() as u64 * 3 + 2);
        ensure!(
            estimate <= 512 * 1024 * 1024,
            "Preview resources exceed 512 MiB budget"
        );
        let generator = MipGenerator::new(device, format)?;
        let inputs: Vec<_> = live
            .iter()
            .map(|&i| {
                candidate.stages[i]
                    .input
                    .map(|input| live.binary_search(&input).expect("live input"))
            })
            .collect();
        // Slot 0 is the native scene; subsequent slots are intermediate outputs.
        let mut image_mips = vec![false; live.len()];
        let mut mipmaps = vec![false; live.len()];
        for (index, &original) in live.iter().enumerate() {
            let slot = inputs[index].map_or(0, |i| i + 1);
            if candidate.stages[original].mipmaps && !image_mips[slot] {
                image_mips[slot] = true;
                mipmaps[index] = true;
            }
        }
        let image = Image::new(device, format, size, &generator, image_mips[0]);
        let scene = image.levels[0].clone();
        let outputs: Vec<_> = image_mips
            .iter()
            .skip(1)
            .map(|&mips| Image::new(device, format, size, &generator, mips))
            .collect();
        let mut passes = Vec::new();
        for (index, &original) in live.iter().enumerate() {
            let stage = &candidate.stages[original];
            let source = inputs[index].map_or(&image.sampled, |i| &outputs[i].sampled);
            let pass = crate::prism_postprocess::FinalPass::with_scene(
                device,
                format,
                size,
                &stage.source,
                source,
            )
            .with_context(|| format!("Pass {}", stage.name))?;
            passes.push(pass);
        }
        Ok(Self {
            scene,
            dimension: candidate.dimension,
            image,
            passes,
            outputs,
            inputs,
            mipmaps,
            generator,
            image_mips,
            format,
        })
    }
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
    ) -> Result<()> {
        ensure!(
            size.0 > 0
                && size.1 > 0
                && size.0 <= device.limits().max_texture_dimension_2d
                && size.1 <= device.limits().max_texture_dimension_2d,
            "Resized preview exceeds device limits"
        );
        let estimate =
            u64::from(size.0) * u64::from(size.1) * 4 * (self.passes.len() as u64 * 3 + 2);
        ensure!(
            estimate <= 512 * 1024 * 1024,
            "Resized preview exceeds resource budget"
        );
        self.image = Image::new(
            device,
            self.format,
            size,
            &self.generator,
            self.image_mips[0],
        );
        self.scene = self.image.levels[0].clone();
        self.outputs = self
            .image_mips
            .iter()
            .skip(1)
            .map(|&mips| Image::new(device, self.format, size, &self.generator, mips))
            .collect();
        for (i, pass) in self.passes.iter_mut().enumerate() {
            pass.resize_with_scene(
                device,
                queue,
                size,
                self.inputs[i].map_or(&self.image.sampled, |index| &self.outputs[index].sampled),
            );
        }
        Ok(())
    }
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        for (index, pass) in self.passes.iter().enumerate() {
            if self.mipmaps[index] {
                self.generator.encode(
                    encoder,
                    self.inputs[index].map_or(&self.image, |i| &self.outputs[i]),
                );
            }
            pass.encode(
                encoder,
                if index + 1 == self.passes.len() {
                    target
                } else {
                    &self.outputs[index].levels[0]
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
