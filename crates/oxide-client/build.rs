fn main() {
    println!("cargo:rerun-if-changed=../../assets/client.ico");
    build_identity();
    built_in_emotes();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/client.ico")
            .set("ProductName", "Oxide Client")
            .set("FileDescription", "Oxide Client for Minecraft Beta 1.7.3")
            .set("FileVersion", env!("CARGO_PKG_VERSION"))
            .set("ProductVersion", env!("CARGO_PKG_VERSION"))
            .compile()
            .expect("compile the Windows executable icon resource");
        // Windows gives the main thread 1 MiB, which a debug build overflows while starting
        // the renderer and which Beta's nested fluid ticks can come near; 8 MiB as on Linux.
        let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
        let stack = if msvc {
            "/STACK:8388608"
        } else {
            "-Wl,--stack,8388608"
        };
        println!("cargo:rustc-link-arg-bins={stack}");
    }
    // The browser build's stack defaults to 1 MiB; give it the same 8 MiB.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-link-arg-bins=-zstack-size=8388608");
    }
}

/// Lists every `.json` of `assets/emotes` as a built-in emote, so a clip put there ships with
/// the client without being named anywhere. The clips of `FIRST` lead, in that order, as the
/// wheel and its saved layouts have known them; the rest follow in name order.
fn built_in_emotes() {
    const FIRST: [&str; 10] = [
        "wave",
        "clap",
        "dance",
        "sit",
        "facepalm",
        "shrug",
        "bow",
        "tip_hat",
        "rat_dance",
        "scuba_dance",
    ];
    let folder = "../../assets/emotes";
    // A directory makes Cargo rescan it, so a clip added, removed or edited is picked up.
    println!("cargo:rerun-if-changed={folder}");
    let mut ids: Vec<String> = std::fs::read_dir(folder)
        .expect("read assets/emotes")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let json = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            json.then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .collect();
    let place = |id: &str| {
        FIRST
            .iter()
            .position(|first| *first == id)
            .unwrap_or(FIRST.len())
    };
    ids.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.cmp(b)));
    let mut list = format!(
        "const BUILT_IN: [(&str, &str); {}] = [
",
        ids.len()
    );
    for id in &ids {
        list += &format!(
            "    ({id:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../assets/emotes/{id}.json\"))),
"
        );
    }
    list += "];
";
    let out = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR"))
        .join("built_in_emotes.rs");
    std::fs::write(out, list).expect("write the built-in emote list");
}

/// Records the build for benchmark reports: the git revision and whether tracked files
/// differ from it, the compiler, target and profile. Missing git or rustc leaves "unknown".
fn build_identity() {
    // A directory makes Cargo rescan it, so the dirty flag follows source edits.
    for path in ["src", "Cargo.toml", "../../.git/HEAD", "../../.git/index"] {
        println!("cargo:rerun-if-changed={path}");
    }
    let run = |program: &str, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let revision = run("git", &["rev-parse", "HEAD"]);
    let dirty = revision
        .as_ref()
        .and_then(|_| run("git", &["status", "--porcelain", "--untracked-files=no"]))
        .map(|status| if status.is_empty() { "false" } else { "true" });
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let env = |key: &str| std::env::var(key).unwrap_or_else(|_| "unknown".into());
    for (key, value) in [
        (
            "OXIDE_GIT_REVISION",
            revision.unwrap_or_else(|| "unknown".into()),
        ),
        ("OXIDE_GIT_DIRTY", dirty.unwrap_or("unknown").into()),
        (
            "OXIDE_RUSTC_VERSION",
            run(&rustc, &["-V"]).unwrap_or_else(|| "unknown".into()),
        ),
        ("OXIDE_BUILD_TARGET", env("TARGET")),
        ("OXIDE_BUILD_PROFILE", env("PROFILE")),
        ("OXIDE_OPT_LEVEL", env("OPT_LEVEL")),
    ] {
        println!("cargo:rustc-env={key}={value}");
    }
}
