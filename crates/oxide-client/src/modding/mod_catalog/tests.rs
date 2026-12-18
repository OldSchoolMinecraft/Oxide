use super::*;
use serde_json::json;

fn temp(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "oxide-catalog-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn blob_sha_is_gits() {
    // `printf 'hello\n' | git hash-object --stdin`
    assert_eq!(
        blob_sha(b"hello\n"),
        "ce013625030ba8dba906f756967f9e9ca394464a"
    );
    // The empty blob.
    assert_eq!(blob_sha(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
}

#[test]
fn paths_stay_in_the_folder() {
    for good in ["mod.json", "scripts/main.luau", "assets/a/b.png"] {
        assert!(safe_path(good), "{good}");
    }
    for bad in [
        "",
        "../x",
        "a/../../x",
        "/etc/passwd",
        "a//b",
        "a\\b",
        "c:/x",
        ".git/config",
        "a/./b",
    ] {
        assert!(!safe_path(bad), "{bad}");
    }
}

#[test]
fn the_tree_is_grouped_by_mod_folder() {
    let tree = json!({
        "truncated": false,
        "tree": [
            {"path": "oxide.d.luau", "type": "blob", "mode": "100644", "sha": "AA", "size": 3},
            {"path": "no-fog", "type": "tree", "mode": "040000", "sha": "bb"},
            {"path": "no-fog/mod.json", "type": "blob", "mode": "100644", "sha": "11", "size": 10},
            {"path": "no-fog/scripts/main.luau", "type": "blob", "mode": "100644", "sha": "22", "size": 20},
            {"path": "no-fog/link", "type": "blob", "mode": "120000", "sha": "33", "size": 1},
            {"path": "notes/readme.md", "type": "blob", "mode": "100644", "sha": "44", "size": 1},
            {"path": "Bad Name/mod.json", "type": "blob", "mode": "100644", "sha": "55", "size": 1},
            {"path": "a-mod/mod.json", "type": "blob", "mode": "100755", "sha": "66", "size": 1},
        ]
    });
    let grouped = group_tree(&tree).unwrap();
    let names: Vec<&str> = grouped.iter().map(|(name, _)| name.as_str()).collect();
    // No mod.json, a name no mod may have, and files at the top are left out.
    assert_eq!(names, ["a-mod", "no-fog"]);
    let files = &grouped[1].1;
    assert_eq!(files.len(), 2, "the link is left out");
    assert_eq!(files[1].path, "scripts/main.luau");
    assert_eq!(files[1].sha, "22");
    assert_eq!(files[1].size, 20);
    assert!(group_tree(&json!({"truncated": true, "tree": []})).is_err());
}

fn manifest(api: &str) -> Vec<u8> {
    json!({
        "format": 1,
        "id": "no-fog",
        "name": "No Fog",
        "version": "1.2.0",
        "description": "Takes the fog away.",
        "api": api,
    })
    .to_string()
    .into_bytes()
}

fn files() -> Vec<RemoteFile> {
    vec![RemoteFile {
        path: "mod.json".into(),
        sha: "x".into(),
        size: 10,
    }]
}

#[test]
fn an_entry_says_whether_it_can_run() {
    let usable = entry("no-fog".into(), files(), &manifest("0.1"));
    assert_eq!(usable.id, "no-fog");
    assert_eq!(usable.name, "No Fog");
    assert_eq!(usable.version, "1.2.0");
    assert_eq!(usable.problem, None);
    let api = super::super::mod_pack::API_VERSION;
    let newer = entry(
        "no-fog".into(),
        files(),
        &manifest(&format!("{}.{}", api.0, api.1 + 1)),
    );
    assert!(newer.problem.unwrap().contains("needs API"));
    // What a broken manifest still says is shown; the folder stands in for the rest.
    let broken = entry("odd".into(), files(), b"{\"name\": \"Odd\"}");
    assert_eq!(broken.id, "odd");
    assert_eq!(broken.name, "Odd");
    assert!(broken.problem.is_some());
    let mut big = files();
    big[0].size = MAX_FILE + 1;
    assert!(
        entry("no-fog".into(), big, &manifest("0.1"))
            .problem
            .is_some()
    );
}

#[test]
fn a_mod_that_cannot_run_is_not_downloaded() {
    let staging = temp("refused");
    let mut refused = entry("no-fog".into(), files(), &manifest("0.1"));
    refused.problem = Some("no".into());
    assert!(download("0".repeat(40).as_str(), &refused, &staging).is_err());
    assert!(!staging.join("no-fog").exists());
}

fn write_mod(folder: &Path, marker: &str) {
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    std::fs::write(folder.join("mod.json"), manifest("0.1")).unwrap();
    std::fs::write(folder.join("scripts/main.luau"), marker).unwrap();
}

#[test]
fn swapping_in_replaces_the_installed_copy() {
    let root = temp("swap");
    let (local, staging) = (root.join("local"), root.join("downloads"));
    std::fs::create_dir_all(&staging).unwrap();
    // Installed by hand under another name.
    write_mod(&local.join("my-no-fog"), "old");
    write_mod(&staging.join("no-fog"), "new");
    let installed = swap_in(
        &staging.join("no-fog"),
        &local,
        "no-fog",
        Some(&local.join("my-no-fog")),
        &staging,
        || {},
    )
    .unwrap();
    assert_eq!(installed, local.join("no-fog"));
    assert_eq!(
        std::fs::read_to_string(installed.join("scripts/main.luau")).unwrap(),
        "new"
    );
    assert!(!local.join("my-no-fog").exists());
    assert!(Pack::open(&installed).is_ok());
    // Nothing is left aside.
    assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_failed_swap_puts_the_old_copy_back() {
    let root = temp("rollback");
    let (local, staging) = (root.join("local"), root.join("downloads"));
    std::fs::create_dir_all(&staging).unwrap();
    write_mod(&local.join("no-fog"), "old");
    // Nothing was staged: the move in fails.
    assert!(
        swap_in(
            &staging.join("no-fog"),
            &local,
            "no-fog",
            Some(&local.join("no-fog")),
            &staging,
            || {},
        )
        .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(local.join("no-fog/scripts/main.luau")).unwrap(),
        "old"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nothing_outside_the_mods_folder_is_moved() {
    let root = temp("outside");
    let (local, staging) = (root.join("local"), root.join("downloads"));
    std::fs::create_dir_all(&staging).unwrap();
    let dev = root.join("dev-copy");
    write_mod(&dev, "dev");
    write_mod(&staging.join("no-fog"), "new");
    swap_in(
        &staging.join("no-fog"),
        &local,
        "no-fog",
        Some(&dev),
        &staging,
        || {},
    )
    .unwrap();
    assert!(dev.join("mod.json").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn downloads_are_put_together_beside_the_mods_folder() {
    assert_eq!(
        staging_root(Path::new("/data/mods/local")),
        Path::new("/data/mods/downloads")
    );
}

/// The real repository, over the network: `cargo test -- --ignored catalog_of_the_repository`.
#[test]
#[ignore]
fn catalog_of_the_repository() {
    let catalog = fetch().unwrap();
    assert_eq!(catalog.commit.len(), 40);
    assert!(!catalog.entries.is_empty());
    for entry in &catalog.entries {
        eprintln!(
            "{} {} {} {:?}",
            entry.folder, entry.name, entry.version, entry.problem
        );
    }
    let installable = catalog
        .entries
        .iter()
        .find(|entry| entry.problem.is_none())
        .expect("one mod this client can run");
    let staging = temp("live");
    let folder = download(&catalog.commit, installable, &staging).unwrap();
    assert!(Pack::open(&folder).is_ok());
    let _ = std::fs::remove_dir_all(&staging);
}
