//! Hydra overrides with public Mojang appearance fallback. Workers perform all HTTP, PNG decode and disk I/O.
//! The web build starts no workers, so every player keeps the default skin there.
#![cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, unused_imports, unused_variables)
)]
use crate::{
    entities::{Entities, Kind},
    mesh::Mesh,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::RgbaImage;
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime},
};

pub const MAX_PLAYERS: usize = 64;
const COMBINED_CACHE: &str = "hydra-mojang-v5";
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub layer: u32,
    pub cape: bool,
    pub modern: bool,
    pub slim: bool,
}
pub struct Download {
    pub skin: RgbaImage,
    pub cape: Option<RgbaImage>,
    pub modern: bool,
    pub slim: bool,
}
struct Entry {
    username: String,
    generation: u64,
    look: Option<Look>,
}
struct Job {
    osm_disabled: bool,
    cache_epoch: u64,
    username: String,
    name: String,
    generation: u64,
}
struct Done {
    name: String,
    generation: u64,
    result: Result<Download>,
}
struct CacheState {
    root: PathBuf,
    epoch: AtomicU64,
    disk: Mutex<()>,
}
impl CacheState {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            epoch: AtomicU64::new(0),
            disk: Mutex::new(()),
        }
    }
    fn clear(&self) -> Result<()> {
        let _guard = self
            .disk
            .lock()
            .map_err(|_| anyhow::anyhow!("Appearance cache is busy after a worker failure"))?;
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if !self.root.try_exists()? {
            return Ok(());
        }
        let base = self.root.canonicalize()?;
        for name in [
            "mojang",
            "hydra-mojang-v2",
            "hydra-mojang-v3",
            "hydra-mojang-v4",
            // Left by clients that asked the profile service for perks.
            "osm-perks",
            COMBINED_CACHE,
        ] {
            let target = base.join(name);
            let metadata = match std::fs::symlink_metadata(&target) {
                Ok(metadata) => metadata,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            ensure!(
                !metadata.file_type().is_symlink() && metadata.is_dir(),
                "Appearance cache folder must be a regular directory: {}",
                target.display()
            );
            ensure!(
                target.canonicalize()? == target,
                "Appearance cache path points outside its expected folder"
            );
            std::fs::remove_dir_all(&target)
                .with_context(|| format!("Could not clear {}", target.display()))?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Default)]
struct CacheAccess<'a> {
    state: Option<&'a CacheState>,
    epoch: u64,
}
impl<'a> CacheAccess<'a> {
    fn lock(self) -> Result<Option<std::sync::MutexGuard<'a, ()>>> {
        let Some(state) = self.state else {
            return Ok(None);
        };
        let guard = state
            .disk
            .lock()
            .map_err(|_| anyhow::anyhow!("Appearance cache worker failed"))?;
        ensure!(
            state.epoch.load(Ordering::SeqCst) == self.epoch,
            "Appearance request was invalidated by cache clearing"
        );
        Ok(Some(guard))
    }
}
pub struct Appearances {
    osm_disabled: Arc<AtomicBool>,
    cache: Arc<CacheState>,
    clear_reply: Option<mpsc::Receiver<Result<()>>>,
    entries: BTreeMap<String, Entry>,
    // Exact spelling in entity ID order, followed by our name and disguise.
    roster: Vec<String>,
    // At most one waiting job per texture slot when the worker queue fills.
    pending: VecDeque<Job>,
    jobs: mpsc::SyncSender<Job>,
    done: mpsc::Receiver<Done>,
    next: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Appearances {
    fn drop(&mut self) {
        // In-flight HTTP has an eight-second global timeout; queued names must
        // not start new HTTP work after the client has closed.
        self.stop.store(true, Ordering::Relaxed);
    }
}
pub fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn texture_url(url: &str) -> Result<String> {
    let hash = url
        .strip_prefix("https://textures.minecraft.net/texture/")
        .or_else(|| url.strip_prefix("http://textures.minecraft.net/texture/"))
        .context("Non-Mojang texture URL")?;
    ensure!(
        (32..=64).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid texture hash"
    );
    Ok(format!("https://textures.minecraft.net/texture/{hash}"))
}
fn image(bytes: &[u8], cape: bool) -> Result<(RgbaImage, bool)> {
    let (pixels, modern, _) = image_with_model(bytes, cape)?;
    Ok((pixels, modern))
}

fn image_with_model(bytes: &[u8], cape: bool) -> Result<(RgbaImage, bool, bool)> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader.decode()?.into_rgba8();
    let (w, h) = pixels.dimensions();
    if cape && w >= 22 && w.is_multiple_of(22) && h == 17 * (w / 22) {
        let cropped =
            image::imageops::resize(&pixels, 22, 17, image::imageops::FilterType::Nearest);
        let mut square = RgbaImage::new(64, 64);
        image::imageops::overlay(&mut square, &cropped, 0, 0);
        return Ok((square, false, false));
    }
    ensure!(
        w >= 64 && w.is_multiple_of(64) && (h == w / 2 || (!cape && h == w)),
        "Invalid player texture dimensions"
    );
    let modern = !cape && h == w;
    let scaled = image::imageops::resize(
        &pixels,
        64,
        if modern { 64 } else { 32 },
        image::imageops::FilterType::Nearest,
    );
    // Modern slim layouts leave two columns unused on each arm's base layer.
    // Inspect the original alpha before making the base skin regions opaque.
    let slim = modern
        && [(40, 20, 54), (32, 52, 46)]
            .into_iter()
            .all(|(start, y, unused)| {
                (unused..unused + 2).all(|x| (y..y + 12).all(|y| scaled.get_pixel(x, y)[3] == 0))
                    && (start..unused).any(|x| (y..y + 12).any(|y| scaled.get_pixel(x, y)[3] != 0))
            });
    let mut square = RgbaImage::new(64, 64);
    image::imageops::overlay(&mut square, &scaled, 0, 0);
    if !cape {
        // Base body regions are opaque, as ImageBufferDownload requires. Hat/outer
        // layers retain alpha. Legacy skins often fill the unused hat area solid.
        if !modern && (32..64).all(|x| (0..16).all(|y| square.get_pixel(x, y)[3] >= 128)) {
            for y in 0..16 {
                for x in 32..64 {
                    square.get_pixel_mut(x, y)[3] = 0;
                }
            }
        }
        for (x0, y0, x1, y1) in [(0, 0, 32, 16), (0, 16, 64, 32)] {
            for y in y0..y1 {
                for x in x0..x1 {
                    square.get_pixel_mut(x, y)[3] = 255;
                }
            }
        }
        if modern {
            for (x0, x1) in [(16, 32), (32, 48)] {
                for y in 48..64 {
                    for x in x0..x1 {
                        square.get_pixel_mut(x, y)[3] = 255;
                    }
                }
            }
        }
    }
    Ok((square, modern, slim))
}
#[cfg(not(target_arch = "wasm32"))]
fn get(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let mut response = agent.get(url).call()?;
    let mut data = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= 1024 * 1024, "Appearance response too large");
    Ok(data)
}
#[cfg(not(target_arch = "wasm32"))]
fn fetch(name: &str, agent: &ureq::Agent) -> Result<Download> {
    ensure!(valid_name(name), "Invalid username");
    let id: serde_json::Value = serde_json::from_slice(&get(
        agent,
        &format!("https://api.mojang.com/users/profiles/minecraft/{name}"),
    )?)?;
    let uuid = id["id"].as_str().context("Profile has no UUID")?;
    ensure!(
        uuid.len() == 32 && uuid.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid Mojang UUID"
    );
    let profile: serde_json::Value = serde_json::from_slice(&get(
        agent,
        &format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}"),
    )?)?;
    ensure!(
        profile["id"].as_str() == Some(uuid),
        "Mismatched profile UUID"
    );
    let encoded = profile["properties"]
        .as_array()
        .context("Missing properties")?
        .iter()
        .find(|p| p["name"] == "textures")
        .and_then(|p| p["value"].as_str())
        .context("Missing textures")?;
    let textures: serde_json::Value = serde_json::from_slice(&STANDARD.decode(encoded)?)?;
    let skin = &textures["textures"]["SKIN"];
    let skin_url = texture_url(skin["url"].as_str().context("No skin")?)?;
    let (pixels, modern) = image(&get(agent, &skin_url)?, false)?;
    // A missing or temporarily unavailable cape must not discard a valid skin.
    let cape = textures["textures"]["CAPE"]["url"]
        .as_str()
        .and_then(|u| texture_url(u).ok())
        .and_then(|u| get(agent, &u).ok())
        .and_then(|bytes| image(&bytes, true).ok())
        .map(|(p, _)| p);
    Ok(Download {
        skin: pixels,
        cape,
        modern,
        slim: modern && skin["metadata"]["model"] == "slim",
    })
}
#[derive(Default)]
struct HydraOverrides {
    skin: Option<(RgbaImage, bool, bool)>,
    cape: Option<RgbaImage>,
}
fn combine(
    mojang: Result<Download>,
    hydra: HydraOverrides,
    fallback: &RgbaImage,
) -> Result<Download> {
    let mut appearance = match mojang {
        Ok(appearance) => appearance,
        Err(error) => {
            let _ = error;
            let (w, h) = fallback.dimensions();
            let scaled = image::imageops::resize(
                fallback,
                64,
                if w == h { 64 } else { 32 },
                image::imageops::FilterType::Nearest,
            );
            let mut skin = RgbaImage::new(64, 64);
            image::imageops::overlay(&mut skin, &scaled, 0, 0);
            // Atlas padding does not change mob/char.png's legacy limb layout.
            Download {
                skin,
                cape: None,
                modern: false,
                slim: false,
            }
        }
    };
    if let Some((skin, modern, slim)) = hydra.skin {
        // An identical response must not discard Mojang's slim-arm metadata.
        appearance.slim = modern && (slim || (appearance.slim && appearance.skin == skin));
        appearance.skin = skin;
        appearance.modern = modern;
    }
    if let Some(cape) = hydra.cape {
        appearance.cape = Some(cape);
    }
    Ok(appearance)
}
#[cfg(not(target_arch = "wasm32"))]
fn resolved(
    name: &str,
    root: &Path,
    agent: &ureq::Agent,
    fallback: &RgbaImage,
    access: CacheAccess<'_>,
) -> Result<Download> {
    ensure!(valid_name(name), "Invalid username");
    std::thread::scope(|scope| {
        let mojang = scope.spawn(|| cached_access(name, root, || fetch(name, agent), access));
        // mod_SkinFix: current Hydra endpoints; each missing/invalid component falls back independently.
        let skin = get(
            agent,
            &format!("https://micro.os-mc.net/cosmetics/skin/{name}"),
        )
        .ok()
        .and_then(|bytes| image_with_model(&bytes, false).ok());
        let cape = get(
            agent,
            &format!("https://micro.os-mc.net/cosmetics/cloak/{name}"),
        )
        .ok()
        .and_then(|bytes| image(&bytes, true).ok())
        .map(|(pixels, _)| pixels);

        combine(
            mojang
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Appearance worker failed"))),
            HydraOverrides { skin, cape },
            fallback,
        )
    })
}
fn case_cache_key(name: &str) -> String {
    // Windows folds filename casing; isolate distinct Hydra requests before writing PNGs.
    let uppercase = name.bytes().enumerate().fold(0u16, |mask, (i, b)| {
        mask | if b.is_ascii_uppercase() { 1u16 << i } else { 0 }
    });
    format!("{uppercase:04x}")
}
#[cfg(test)]
fn cached(name: &str, root: &Path, agent: &ureq::Agent) -> Result<Download> {
    cached_with(name, root, || fetch(name, agent))
}
#[cfg(test)]
fn cached_with(
    name: &str,
    root: &Path,
    request: impl FnOnce() -> Result<Download>,
) -> Result<Download> {
    cached_access(name, root, request, CacheAccess::default())
}
fn cached_access(
    name: &str,
    root: &Path,
    request: impl FnOnce() -> Result<Download>,
    access: CacheAccess<'_>,
) -> Result<Download> {
    let manifest = root.join(format!("{name}.json"));
    let load = || -> Result<Download> {
        let info: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest)?)?;
        ensure!(
            info["lookup_name"]
                .as_str()
                .is_none_or(|cached| cached == name),
            "Cached appearance belongs to a different name casing"
        );
        let (skin, _) = image(
            &std::fs::read(root.join(format!("{name}-skin.png")))?,
            false,
        )?;
        let cape = if info["cape"] == true {
            Some(image(&std::fs::read(root.join(format!("{name}-cape.png")))?, true)?.0)
        } else {
            None
        };
        Ok(Download {
            skin,
            cape,
            modern: info["modern"] == true,
            slim: info["slim"] == true,
        })
    };
    {
        let _guard = access.lock()?;
        let fresh = std::fs::metadata(&manifest)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age < Duration::from_secs(3600));
        if fresh && let Ok(value) = load() {
            return Ok(value);
        }
    }
    match request() {
        Ok(value) => {
            let _guard = access.lock()?;
            if std::fs::create_dir_all(root).is_ok() {
                let _ = value.skin.save(root.join(format!("{name}-skin.png")));
                if let Some(cape) = &value.cape {
                    let _ = image::imageops::crop_imm(cape, 0, 0, 64, 32)
                        .to_image()
                        .save(root.join(format!("{name}-cape.png")));
                }
                let _=std::fs::write(&manifest,serde_json::json!({"lookup_name":name,"modern":value.modern,"slim":value.slim,"cape":value.cape.is_some()}).to_string());
            }
            Ok(value)
        }
        Err(error) => {
            let _guard = access.lock()?;
            load().or(Err(error))
        }
    }
}
impl Appearances {
    #[cfg(test)]
    pub fn fixture(looks: &[(&str, Look)]) -> Self {
        let (jobs, _) = mpsc::sync_channel(1);
        let (_, done) = mpsc::sync_channel(1);
        Self {
            cache: Arc::new(CacheState::new(crate::settings::root().join("cache"))),
            clear_reply: None,
            roster: Vec::new(),
            pending: VecDeque::new(),
            entries: looks
                .iter()
                .map(|(name, look)| {
                    (
                        name.to_ascii_lowercase(),
                        Entry {
                            username: (*name).into(),
                            generation: 0,
                            look: Some(*look),
                        },
                    )
                })
                .collect(),
            jobs,
            done,
            osm_disabled: Arc::new(AtomicBool::new(false)),
            next: 0,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn new(fallback: &RgbaImage) -> Result<Self> {
        let (jobs, rx) = mpsc::sync_channel::<Job>(32);
        let rx = Arc::new(Mutex::new(rx));
        let (tx, done) = mpsc::sync_channel(32);
        let root = crate::settings::root().join("cache/mojang");
        let cache = Arc::new(CacheState::new(crate::settings::root().join("cache")));
        let stop = Arc::new(AtomicBool::new(false));
        let osm_disabled = Arc::new(AtomicBool::new(false));
        #[cfg(not(target_arch = "wasm32"))]
        for i in 0..2 {
            let rx = rx.clone();
            let tx = tx.clone();
            let root = root.clone();
            let stop = stop.clone();
            let fallback = fallback.clone();
            let cache = cache.clone();
            let osm_disabled = osm_disabled.clone();
            std::thread::Builder::new()
                .name(format!("player-appearance-{i}"))
                .spawn(move || {
                    let agent: ureq::Agent = ureq::Agent::config_builder()
                        .timeout_global(Some(Duration::from_secs(8)))
                        .max_redirects(0)
                        .build()
                        .into();
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let job = match rx.lock().unwrap().recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        };
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if cache.epoch.load(Ordering::SeqCst) != job.cache_epoch {
                            continue;
                        }
                        if job.osm_disabled != osm_disabled.load(Ordering::SeqCst) {
                            continue;
                        }
                        let access = CacheAccess {
                            state: Some(&cache),
                            epoch: job.cache_epoch,
                        };
                        let resolved_root = root
                            .with_file_name(COMBINED_CACHE)
                            .join(case_cache_key(&job.username));
                        let result = if job.osm_disabled {
                            combine(
                                cached_access(
                                    &job.username,
                                    &root,
                                    || fetch(&job.username, &agent),
                                    access,
                                ),
                                HydraOverrides::default(),
                                &fallback,
                            )
                        } else {
                            cached_access(
                                &job.username,
                                &resolved_root,
                                || resolved(&job.username, &root, &agent, &fallback, access),
                                access,
                            )
                        };
                        if cache.epoch.load(Ordering::SeqCst) != job.cache_epoch {
                            continue;
                        }
                        if tx
                            .send(Done {
                                name: job.name,
                                generation: job.generation,
                                result,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })?;
        }
        Ok(Self {
            osm_disabled,
            cache,
            clear_reply: None,
            roster: Vec::new(),
            pending: VecDeque::new(),
            entries: BTreeMap::new(),
            jobs,
            done,
            next: 0,
            stop,
        })
    }
    pub fn set_osm_disabled(&mut self, disabled: bool) {
        if self.osm_disabled.swap(disabled, Ordering::SeqCst) != disabled {
            self.reset_roster();
        }
    }
    fn reset_roster(&mut self) {
        self.entries.clear();
        self.roster.clear();
        self.pending.clear();
    }
    pub fn clear_cache(&mut self, wake: impl FnOnce() + Send + 'static) -> Result<()> {
        if self.clear_reply.is_some() {
            return Ok(());
        }
        let cache = self.cache.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("clear-player-appearances".into())
            .spawn(move || {
                let _ = tx.send(cache.clear());
                wake();
            })?;
        self.clear_reply = Some(rx);
        Ok(())
    }
    pub fn poll_cache_clear(&mut self) -> Option<Result<()>> {
        let result = match self.clear_reply.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!(
                "Appearance cache clearing stopped unexpectedly"
            )),
        };
        self.clear_reply = None;
        if result.is_ok() {
            self.reset_roster();
        }
        Some(result)
    }
    /// Keeps a look for every player in `entities` and for each name in `own`: this
    /// player's, and the player they are disguised as. Then, while there are slots to spare,
    /// for each name in `listed`, the tab list's players, whose heads it draws: the players
    /// drawn in the world never wait for a slot behind them.
    pub fn sync<'a>(
        &mut self,
        entities: &'a Entities,
        own: impl IntoIterator<Item = &'a str>,
        listed: impl IntoIterator<Item = &'a str>,
        renderer: &mut crate::renderer::Renderer,
    ) {
        let drawn = entities
            .tracked
            .values()
            .filter_map(|e| {
                if let Kind::Player(name) = &e.kind {
                    Some(name.as_str())
                } else {
                    None
                }
            })
            .chain(own);
        let mut listed = listed.into_iter().peekable();
        if listed.peek().is_none() {
            self.sync_roster(drawn);
        } else {
            let mut names: Vec<&str> = drawn.collect();
            let mut taken: std::collections::BTreeSet<String> = names
                .iter()
                .filter(|name| valid_name(name))
                .map(|name| name.to_ascii_lowercase())
                .collect();
            for name in listed.filter(|name| valid_name(name)) {
                if taken.len() >= MAX_PLAYERS {
                    break;
                }
                if taken.insert(name.to_ascii_lowercase()) {
                    names.push(name);
                }
            }
            self.sync_roster(names.into_iter());
        }
        // Workers finish independently of joins, departures and disguises.
        while let Ok(done) = self.done.try_recv() {
            if let Some(entry) = self.entries.get_mut(&done.name)
                && entry.generation == done.generation
            {
                match done.result {
                    Ok(value) => {
                        let slot = (entry.generation >> 32) as u32;
                        renderer.upload_player_texture(slot * 2, &value.skin);
                        if let Some(cape) = &value.cape {
                            renderer.upload_player_texture(slot * 2 + 1, cape);
                        }
                        entry.look = Some(Look {
                            layer: slot * 2,
                            cape: value.cape.is_some(),
                            modern: value.modern,
                            slim: value.slim,
                        });
                    }
                    Err(e) => eprintln!("Player appearance unavailable for {}: {e}", done.name),
                }
            }
        }
    }

    fn sync_roster<'a>(&mut self, names: impl Iterator<Item = &'a str>) {
        let mut changed = false;
        let mut count = 0;
        for name in names.filter(|name| valid_name(name)) {
            if let Some(saved) = self.roster.get_mut(count) {
                if saved != name {
                    saved.clear();
                    saved.push_str(name);
                    changed = true;
                }
            } else {
                self.roster.push(name.to_owned());
                changed = true;
            }
            count += 1;
        }
        if changed || count != self.roster.len() {
            self.roster.truncate(count);
            self.reconcile_roster();
        }
        while let Some(job) = self.pending.pop_front() {
            if let Err(mpsc::TrySendError::Full(job)) = self.jobs.try_send(job) {
                self.pending.push_front(job);
                break;
            }
        }
    }

    fn reconcile_roster(&mut self) {
        // Preserve the original last-name-wins rule and alphabetical slot order.
        let active: BTreeMap<_, _> = self
            .roster
            .iter()
            .map(|name| (name.to_ascii_lowercase(), name))
            .collect();
        self.entries
            .retain(|name, entry| active.get(name).copied() == Some(&entry.username));
        self.pending.retain(|job| {
            self.entries
                .get(&job.name)
                .is_some_and(|e| e.generation == job.generation)
        });
        let mut used = [false; MAX_PLAYERS];
        for entry in self.entries.values() {
            used[(entry.generation >> 32) as usize] = true;
        }
        for (name, username) in active {
            if self.entries.contains_key(&name) {
                continue;
            }
            let Some(slot) = used.iter().position(|taken| !taken) else {
                break;
            };
            self.next = self.next.wrapping_add(1);
            let generation = ((slot as u64) << 32) | (self.next & 0xffffffff);
            self.pending.push_back(Job {
                osm_disabled: self.osm_disabled.load(Ordering::SeqCst),
                cache_epoch: self.cache.epoch.load(Ordering::SeqCst),
                username: username.clone(),
                name: name.clone(),
                generation,
            });
            self.entries.insert(
                name,
                Entry {
                    username: username.clone(),
                    generation,
                    look: None,
                },
            );
            used[slot] = true;
        }
    }
    /// The layer of each player's skin that has come, by the name in lower case.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn layers(&self) -> impl Iterator<Item = (&String, u32)> {
        self.entries
            .iter()
            .filter_map(|(name, entry)| Some((name, entry.look?.layer)))
    }
    pub fn look(&self, name: &str) -> Option<Look> {
        // Beta names fit on the stack. This also serves nameplates and the map.
        let mut key = [0; 16];
        let bytes = key.get_mut(..name.len())?;
        bytes.copy_from_slice(name.as_bytes());
        bytes.make_ascii_lowercase();
        self.entries
            .get(std::str::from_utf8(bytes).ok()?)
            .and_then(|e| e.look)
    }
}

pub fn remap_local(mesh: &mut Mesh, look: Option<Look>) {
    let Some(look) = look else {
        return;
    };
    for v in &mut mesh.vertices {
        if v.mode == 3. && v.tile & 31 == 0 {
            let packed = v.tile;
            let u = ((packed >> 5) & 63) as f32;
            let t = ((packed >> 11) & 63) as f32;
            let w = ((packed >> 17) & 63) as f32;
            let h = ((packed >> 23) & 63) as f32;
            v.uv = [(u + v.uv[0] * w) / 64., (t + v.uv[1] * h) / 64.];
            v.tile = look.layer;
            v.mode = 15.;
        }
    }
}

#[cfg(test)]
mod tests;
