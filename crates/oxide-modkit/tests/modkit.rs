//! The tool as an author runs it, on the mods this repository ships and on broken ones.

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn modkit(folder: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oxide-modkit"))
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
}

fn mods() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods")
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("oxide-modkit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn every_mod_of_this_repository_is_sound() {
    let mut checked = 0;
    for entry in std::fs::read_dir(mods()).unwrap().flatten() {
        if !entry.path().join("mod.json").is_file() {
            continue;
        }
        let output = modkit(&mods(), &["check", entry.path().to_str().unwrap()]);
        assert!(output.status.success(), "{}", said(&output));
        checked += 1;
    }
    assert!(checked >= 8, "{checked}");
}

#[test]
fn a_packed_mod_is_the_same_each_time_and_checks_as_its_folder_does() {
    let folder = scratch("pack");
    let mod_folder = mods().join("toggle-sneak");
    let source = mod_folder.to_str().unwrap();
    let output = modkit(&folder, &["pack", source]);
    assert!(output.status.success(), "{}", said(&output));
    let written = folder.join("toggle-sneak-1.2.0.oxmod");
    let first = std::fs::read(&written).unwrap();
    assert!(
        modkit(&folder, &["pack", source, "again.oxmod"])
            .status
            .success()
    );
    assert_eq!(first, std::fs::read(folder.join("again.oxmod")).unwrap());
    let output = modkit(&folder, &["check", "again.oxmod"]);
    assert!(output.status.success(), "{}", said(&output));
    assert!(said(&output).contains("ToggleSneak 1.2.0"));
    // Nothing half written is left.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn mistakes_are_told_by_file_and_line_and_nothing_is_packed() {
    let folder = scratch("wrong");
    let write = |manifest: &str, script: &str| {
        let pack = folder.join("pack");
        std::fs::create_dir_all(pack.join("scripts")).unwrap();
        std::fs::write(pack.join("mod.json"), manifest).unwrap();
        std::fs::write(pack.join("scripts/main.luau"), script).unwrap();
        modkit(&folder, &["pack", "pack"])
    };
    let manifest =
        r#"{"format":1,"id":"a","name":"A","version":"1.0.0","api":"0.7","uses":["audio"]}"#;
    let output = write(manifest, "local x = = 1");
    assert!(!output.status.success() && said(&output).contains("does not compile"));
    let output = write(
        manifest,
        "-- oxide.not.this\nlocal s = \"oxide.nor.this\" --[[ oxide.nor.that ]]\noxide.player.postion()\noxide.player.position()",
    );
    let text = said(&output);
    assert!(!output.status.success());
    assert!(
        text.contains("main.luau:3: there is no oxide.player.postion"),
        "{text}"
    );
    assert!(!text.contains("this") && !text.contains("that"), "{text}");
    assert!(
        text.contains("uses the feature player.read") && text.contains("lists audio"),
        "{text}"
    );
    let output = write(&manifest.replace("0.7", "9.0"), "");
    assert!(!output.status.success(), "{}", said(&output));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert!(!modkit(&folder, &["nonsense"]).status.success());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_guides_examples_name_only_what_is_there() {
    let guide = std::fs::read_to_string(mods().join("../docs/MODDING.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let folder = scratch("guide");
    let pack = folder.join("pack");
    std::fs::create_dir_all(pack.join("scripts")).unwrap();
    std::fs::write(
        pack.join("mod.json"),
        r#"{"format":1,"id":"a","name":"A","version":"1.0.0","api":"0.7"}"#,
    )
    .unwrap();
    let mut examples = 0;
    for example in guide.split("```lua\n").skip(1) {
        let example = example.split("```").next().unwrap();
        std::fs::write(pack.join("scripts/main.luau"), example).unwrap();
        let output = modkit(&folder, &["check", "pack"]);
        assert!(output.status.success(), "{}\n{example}", said(&output));
        examples += 1;
    }
    assert!(examples >= 8, "{examples}");
    let _ = std::fs::remove_dir_all(folder);
}
