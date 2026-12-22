//! Singleplayer world folders. Worlds run natively in the game (`local_world`), or on a
//! user-supplied vanilla server over loopback when one is configured.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::Write,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};
use web_time::{Duration, Instant};
#[derive(Clone, Debug)]
pub struct World {
    pub path: PathBuf,
    pub name: String,
    pub seed: String,
}
pub fn worlds_root() -> PathBuf {
    crate::settings::root().join("saves")
}
/// The world folder's name and seed. Worlds saved before the rename to Oxide keep theirs in
/// `hydra-world.json`.
fn world_metadata(world: &Path) -> PathBuf {
    let (path, legacy) = (
        world.join("oxide-world.json"),
        world.join("hydra-world.json"),
    );
    if !crate::fs::is_file(&path) && crate::fs::is_file(&legacy) {
        legacy
    } else {
        path
    }
}
pub fn list(root: &Path) -> Result<Vec<World>> {
    crate::fs::create_dir_all(root)?;
    let mut worlds = Vec::new();
    for entry in crate::fs::read_dir(root)?.flatten() {
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        // An import still copying, or one that a build from before the rename left unfinished.
        if [".oxide-importing", ".hydra-importing"]
            .iter()
            .any(|marker| crate::fs::exists(&path.join(marker)))
        {
            continue;
        }
        if regular_metadata(&path).is_err() {
            continue;
        }
        if let Ok(text) = crate::fs::read_to_string(world_metadata(&path))
            && let Ok(meta) = serde_json::from_str::<serde_json::Value>(&text)
        {
            worlds.push(World {
                path,
                name: meta["name"].as_str().unwrap_or("World").into(),
                seed: meta["seed"].as_str().unwrap_or("").into(),
            });
        } else if let Ok((name, seed)) = java_world_info(&path) {
            worlds.push(World { path, name, seed });
        }
    }
    worlds.sort_by(|a, b| a.name.cmp(&b.name).then(a.path.cmp(&b.path)));
    Ok(worlds)
}
/// GuiCreateWorld.func_22129_j: the folder a world of this name is saved in. The characters a
/// file name can't hold become underscores, and a taken name grows dashes.
pub fn folder_name(root: &Path, name: &str) -> String {
    let mut folder = file_name(name);
    while crate::fs::exists(&root.join(&folder)) {
        folder.push('-');
    }
    folder
}
/// `folder_name` before it looks for a name not taken: `name` as a file may be called.
pub fn file_name(name: &str) -> String {
    let mut folder: String = name
        .trim()
        .chars()
        .map(|c| {
            if "/\n\r\t\0\u{c}`?*\\<>|\":".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Not Beta: a name of dots alone would be the saves folder itself, or the one above it.
    if folder.trim_end_matches(['.', ' ']).is_empty() {
        folder = "World".into();
    }
    folder
}
pub fn create(root: &Path, name: &str, seed: &str) -> Result<World> {
    ensure!(!name.is_empty(), "Enter a world name");
    crate::fs::create_dir_all(root)?;
    let path = root.join(folder_name(root, name));
    crate::fs::create_dir(&path)?;
    let world = World {
        path,
        name: name.chars().take(32).collect(),
        seed: seed.into(),
    };
    write_whole(
        &world.path.join("oxide-world.json"),
        &serde_json::to_vec_pretty(&serde_json::json!({"name":world.name,"seed":world.seed}))?,
    )?;
    Ok(world)
}
/// A file is whole or as it was: written beside itself, then moved into place. A world whose
/// metadata was cut short would not be listed.
fn write_whole(path: &Path, contents: &[u8]) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    crate::fs::write(&tmp, contents)?;
    crate::fs::rename(&tmp, path)?;
    Ok(())
}
/// `create` for a world with rules of its own, which are saved in its folder before anything
/// opens it: its land is made by them from the first chunk.
pub fn create_with_rules(
    root: &Path,
    name: &str,
    seed: &str,
    rules: &crate::rules::RuleSet,
) -> Result<World> {
    // Rules that can't be used are found out before there is a folder.
    crate::rules::Rules::resolve(rules)?;
    let world = create(root, name, seed)?;
    if let Err(error) = crate::rules::store::save(&world.path, rules) {
        let _ = crate::fs::remove_dir_all(&world.path);
        return Err(error.context("Saving the world's rules"));
    }
    Ok(world)
}
/// What a world plays by: its `oxide-rules.json`, and Beta 1.7.3 where it has none. A file
/// that can't be read is an error for whoever opens the world; `list` never reads it.
pub fn rules(world: &World) -> Result<crate::rules::Rules> {
    crate::rules::store::rules(&world.path)
}
fn validate(root: &Path, world: &World) -> Result<PathBuf> {
    ensure!(
        regular_metadata(&world.path)?.is_dir(),
        "World is not a directory"
    );
    let path = crate::fs::canonical(&world.path)?;
    ensure!(
        path.parent() == Some(crate::fs::canonical(root)?.as_path()),
        "World is outside the save folder"
    );
    ensure!(
        crate::fs::is_file(&world_metadata(&path)) || java_world_info(&path).is_ok(),
        "Missing compatible world metadata"
    );
    Ok(path)
}
/// ISaveFormat.func_22170_a: the world's new name, in its metadata and level.dat's LevelName.
pub fn rename(root: &Path, world: &World, name: &str) -> Result<()> {
    let path = validate(root, world)?;
    // Whatever else the file holds is kept. The world's rules are a file of their own, which
    // a rename leaves alone.
    let metadata = world_metadata(&path);
    let mut meta = crate::fs::read_to_string(&metadata)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({"seed":world.seed}));
    meta["name"] = name.into();
    write_whole(&metadata, &serde_json::to_vec_pretty(&meta)?)?;
    let dir = level_dir(world);
    let level = if crate::fs::is_file(&dir.join("level.dat")) {
        dir.join("level.dat")
    } else {
        dir.join("level.dat_old")
    };
    if crate::fs::is_file(&level) {
        let mut data = crate::nbt::read_gzip(&crate::fs::read(&level)?)?;
        if let Some(tag) = data.compound_mut("Data") {
            tag.set("LevelName", crate::nbt::Tag::String(name.into()));
        }
        crate::fs::write(&level, crate::nbt::write_gzip(&data)?)?;
    }
    Ok(())
}
/// What GuiSelectWorld shows of a world: when it was last played, in milliseconds, and the
/// bytes its region files take (which is what Beta's SizeOnDisk adds up).
pub fn details(world: &World) -> (i64, u64) {
    let level = level_dir(world);
    let played = crate::fs::read(level.join("level.dat"))
        .ok()
        .and_then(|bytes| crate::nbt::read_gzip(&bytes).ok())
        .and_then(|root| root.compound("Data").map(|data| data.long("LastPlayed")))
        .unwrap_or(0);
    let size = [level.join("region"), level.join("DIM-1").join("region")]
        .iter()
        .filter_map(|dir| crate::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .map(|file| file.len())
        .sum();
    (played, size)
}
pub fn delete(root: &Path, world: &World) -> Result<()> {
    crate::fs::remove_dir_all(validate(root, world)?).context("Deleting world")
}
/// The Beta level folder inside a world folder, `world` as the vanilla server names it.
pub fn level_dir(world: &World) -> PathBuf {
    if crate::fs::is_file(&world.path.join("level.dat"))
        || crate::fs::is_file(&world.path.join("level.dat_old"))
    {
        world.path.clone()
    } else {
        world.path.join("world")
    }
}

fn java_world_info(path: &Path) -> Result<(String, String)> {
    let read = |name| -> Result<crate::nbt::Tag> {
        let root = crate::nbt::read_gzip(&crate::fs::read(path.join(name))?)?;
        ensure!(
            root.compound("Data").is_some(),
            "World has no Data compound"
        );
        Ok(root)
    };
    let root = read("level.dat").or_else(|_| read("level.dat_old"))?;
    let data = root.compound("Data").unwrap();
    ensure!(
        data.int("version") == 19132,
        "Only Beta McRegion worlds are supported; convert Alpha worlds in Java Beta 1.7.3 first. Modern Anvil worlds cannot be imported."
    );
    let name = match data.get("LevelName") {
        Some(crate::nbt::Tag::String(name)) if !name.is_empty() => name.clone(),
        _ => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    };
    Ok((name, data.long("RandomSeed").to_string()))
}

fn regular_metadata(path: &Path) -> Result<crate::fs::Metadata> {
    let meta = crate::fs::symlink_metadata(path)?;
    ensure!(
        !meta.file_type().is_symlink(),
        "Import does not follow symbolic links"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "Import does not follow reparse points"
        );
    }
    Ok(meta)
}

/// A modal native folder picker runs on the import worker, keeping Oxide responsive.
pub fn choose_world_folder() -> Result<Option<PathBuf>> {
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        Command::new("powershell.exe").args(["-NoProfile","-STA","-Command",r#"
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.Windows.Forms
$picker = New-Object System.Windows.Forms.FolderBrowserDialog
$picker.Description = 'Import a Java Beta world: select the folder containing level.dat'
$picker.ShowNewFolderButton = $false
try { if ($picker.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Write($picker.SelectedPath) } }
finally { $picker.Dispose() }
"#]).creation_flags(0x08000000).output().context("Opening world folder picker")?
    };
    #[cfg(target_os = "macos")]
    let output = Command::new("osascript")
        .args([
            "-e",
            r#"try
return POSIX path of (choose folder with prompt "Select a Java Beta world folder")
on error number -128
return ""
end try"#,
        ])
        .output()
        .context("Opening world folder picker")?;
    #[cfg(all(unix, not(target_os = "macos")))]
    let output = {
        let result = Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title=Import Java Beta world",
            ])
            .output();
        match result {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Command::new("kdialog")
                .args([
                    "--getexistingdirectory",
                    ".",
                    "--title",
                    "Import Java Beta world",
                ])
                .output()
                .context("Install zenity or kdialog to choose a folder")?,
            result => result.context("Opening world folder picker")?,
        }
    };
    #[cfg(not(any(windows, unix)))]
    anyhow::bail!("Folder picker is unsupported on this platform; use --import-world");
    #[cfg(any(windows, unix))]
    {
        if output.status.code() == Some(1) && cfg!(all(unix, not(target_os = "macos"))) {
            return Ok(None);
        }
        ensure!(
            output.status.success(),
            "Folder picker failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        let selected = String::from_utf8(output.stdout).context("Reading selected folder")?;
        let selected = selected.trim_end_matches(['\r', '\n']);
        Ok((!selected.is_empty()).then(|| PathBuf::from(selected)))
    }
}

/// Copies a Java Beta save; opening the copy never changes the original installation.
pub fn import_world(root: &Path, source: &Path) -> Result<World> {
    ensure!(
        regular_metadata(source)?.is_dir(),
        "Drop a Beta world folder containing level.dat"
    );
    let source = source.canonicalize()?;
    let (name, seed) = java_world_info(&source)?;
    let mut ancestor = std::path::absolute(root)?;
    let mut missing = Vec::new();
    while !ancestor.exists() {
        missing.push(
            ancestor
                .file_name()
                .context("Invalid saves destination")?
                .to_os_string(),
        );
        ancestor = ancestor
            .parent()
            .context("Invalid saves destination")?
            .to_path_buf();
    }
    let mut root = ancestor.canonicalize()?;
    for part in missing.into_iter().rev() {
        root.push(part);
    }
    ensure!(
        !root.starts_with(&source),
        "The saves destination cannot be inside the source world"
    );
    crate::fs::create_dir_all(&root)?;
    let world = create(&root, &name, &seed)?;
    fn copy_tree(source: &Path, target: &Path) -> Result<()> {
        crate::fs::create_dir(target)?;
        for entry in crate::fs::read_dir(source)? {
            let entry = entry?;
            if entry.file_name() == "session.lock" {
                continue;
            }
            let meta = regular_metadata(&entry.path())?;
            let dest = target.join(entry.file_name());
            if meta.is_dir() {
                copy_tree(&entry.path(), &dest)?;
            } else {
                ensure!(meta.is_file(), "World contains a non-regular file");
                crate::fs::copy(entry.path(), dest)?;
            }
        }
        Ok(())
    }
    // The rules the world was made by come with it, or its new chunks would be Beta 1.7.3's:
    // they are beside the level where it was dropped bare, and in the folder above it in a
    // world of Oxide's own.
    let rules_file = crate::rules::store::WORLD_FILE;
    let above = source.parent().filter(|parent| {
        ["oxide-world.json", "hydra-world.json"]
            .iter()
            .any(|name| crate::fs::is_file(&parent.join(name)))
    });
    let rules = [Some(source.as_path()), above]
        .into_iter()
        .flatten()
        .find(|folder| crate::fs::is_file(&folder.join(rules_file)));
    let complete = (|| -> Result<()> {
        crate::fs::write(world.path.join(".oxide-importing"), [])?;
        // Rules that can't be read stop the import: the world is not Beta 1.7.3's.
        if let Some(folder) = rules
            && let Some(set) = crate::rules::store::load(folder)?
        {
            crate::rules::store::save(&world.path, &set)?;
        }
        copy_tree(&source, &world.path.join("world"))?;
        // Nothing reads rules from inside the level.
        let inside = world.path.join("world").join(rules_file);
        if crate::fs::is_file(&inside) {
            crate::fs::remove_file(inside)?;
        }
        crate::fs::remove_file(world.path.join(".oxide-importing"))?;
        Ok(())
    })();
    if let Err(error) = complete {
        // Only the newly created direct child of the canonical saves root is removed.
        if world.path.parent() == Some(root.as_path()) {
            let _ = crate::fs::remove_dir_all(&world.path);
        }
        return Err(error.context("Importing Java world"));
    }
    Ok(world)
}
/// A vanilla server JAR to run worlds on instead, when one is configured.
pub fn server_jar(explicit: Option<&Path>) -> Result<Option<PathBuf>> {
    let configured =
        crate::fs::read_to_string(crate::settings::root().join("singleplayer-server.txt"))
            .ok()
            .map(|v| PathBuf::from(v.trim()));
    let path = explicit
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("OXIDE_BETA_SERVER").map(PathBuf::from))
        .or(configured)
        .or_else(|| {
            [
                crate::settings::root().join("server/b1.7.3.jar"),
                crate::settings::root().join("vanilla-server.jar"),
            ]
            .into_iter()
            .find(|p| p.is_file())
        });
    let Some(path) = path else { return Ok(None) };
    ensure!(
        path.is_file(),
        "Singleplayer server JAR not found: {}",
        path.display()
    );
    path.canonicalize().context("Opening server JAR").map(Some)
}
pub struct LocalServer {
    child: Child,
    input: Option<ChildStdin>,
    pub address: String,
    pub world: World,
    pub difficulty: u8,
    paused: bool,
}
impl LocalServer {
    pub fn start(
        root: &Path,
        world: &World,
        jar: &Path,
        difficulty: u8,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let dir = validate(root, world)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        drop(listener);
        // Names and seeds are metadata, never paths or shell text. Escape Java property syntax.
        let seed = world.seed.replace('\\', "\\\\").replace(['\n', '\r'], "");
        let level_name = if level_dir(world) == dir {
            "."
        } else {
            "world"
        };
        std::fs::write(
            dir.join("server.properties"),
            format!(
                "server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nlevel-name={level_name}\nlevel-seed={seed}\nallow-flight=true\nview-distance=10\nspawn-monsters={}\nspawn-animals=true\ndifficulty={difficulty}\npvp=false\nmax-players=1\n",
                difficulty > 0
            ),
        )?;
        let log = std::fs::File::create(dir.join("oxide-server.log"))?;
        let mut child = Command::new("java")
            .args(["-Xms128M", "-Xmx1024M", "-jar"])
            .arg(jar)
            .arg("nogui")
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .context("Starting Java for singleplayer")?;
        let input = child.stdin.take();
        let mut server = Self {
            child,
            input,
            address: format!("127.0.0.1:{port}"),
            world: world.clone(),
            difficulty,
            paused: false,
        };
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "World loading cancelled");
            if let Some(status) = server.child.try_wait()? {
                bail!(
                    "Local server exited ({status}). See {}",
                    dir.join("oxide-server.log").display()
                );
            }
            let log = std::fs::read_to_string(dir.join("oxide-server.log")).unwrap_or_default();
            if log
                .lines()
                .any(|l| l.contains("Done (") || l.contains("Done!"))
            {
                return Ok(server);
            }
            ensure!(
                Instant::now() < deadline,
                "World loading timed out. See {}",
                dir.join("oxide-server.log").display()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    pub fn set_paused(&mut self, paused: bool) -> Result<()> {
        if self.paused == paused {
            return Ok(());
        }
        pause_process(&self.child, paused)?;
        self.paused = paused;
        Ok(())
    }
    pub fn check(&mut self) -> Result<()> {
        if let Some(status) = self.child.try_wait()? {
            bail!("Local server exited ({status}); see oxide-server.log in the world folder");
        }
        Ok(())
    }
    pub fn stop(&mut self) -> Result<()> {
        self.set_paused(false)?;
        if self.child.try_wait()?.is_some() {
            return Ok(());
        }
        if let Some(mut input) = self.input.take() {
            writeln!(input, "stop")?;
            input.flush()?;
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.child.try_wait()?.is_none() {
            ensure!(
                Instant::now() < deadline,
                "Local server is still saving. See {}",
                self.world.path.join("oxide-server.log").display()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}
impl Drop for LocalServer {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("Singleplayer shutdown: {error:#}");
        }
    }
}
#[cfg(unix)]
fn pause_process(child: &Child, paused: bool) -> Result<()> {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    #[cfg(target_os = "linux")]
    let signal = if paused { 19 } else { 18 };
    #[cfg(not(target_os = "linux"))]
    let signal = if paused { 17 } else { 19 };
    // The owned, unreaped Child ID cannot be reused while this handle is alive.
    ensure!(
        unsafe { kill(child.id() as i32, signal) } == 0,
        "Cannot pause/resume local server: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}
#[cfg(windows)]
fn pause_process(child: &Child, paused: bool) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSuspendProcess(handle: *mut std::ffi::c_void) -> i32;
        fn NtResumeProcess(handle: *mut std::ffi::c_void) -> i32;
    }
    // Handle belongs to the owned local Java child, never an external server.
    let status = unsafe {
        if paused {
            NtSuspendProcess(child.as_raw_handle())
        } else {
            NtResumeProcess(child.as_raw_handle())
        }
    };
    ensure!(status >= 0, "Cannot pause/resume local server ({status})");
    Ok(())
}
#[cfg(not(any(unix, windows)))]
fn pause_process(_: &Child, _: bool) -> Result<()> {
    bail!("Singleplayer pause is unsupported on this platform")
}
#[cfg(test)]
mod tests;
