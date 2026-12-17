use super::*;
#[test]
fn presentation_follows_final_dependencies() {
    let stage = |input| Stage {
        name: String::new(),
        source: String::new(),
        input,
        mipmaps: false,
    };
    let mut candidate = Candidate {
        note: String::new(),
        stages: vec![stage(None), stage(None), stage(Some(0)), stage(Some(2))],
        dimension: None,
        terrain: None,
    };
    assert_eq!(candidate.presentation_stages().unwrap(), [0, 2, 3]);
    candidate.stages[3].input = None;
    assert_eq!(candidate.presentation_stages().unwrap(), [3]);
    candidate.stages[1].input = Some(1);
    assert!(candidate.presentation_stages().is_err());
    candidate.stages[1].input = Some(99);
    assert!(candidate.presentation_stages().is_err());
    candidate.stages.clear();
    assert!(candidate.presentation_stages().is_err());
}

/// Prism is built with the client, so this always runs; it needs no GPU.
#[test]
fn converter_abi_matches() {
    abi::check().unwrap();
    assert_eq!(abi::FINAL_HEADER, format!("// {}\n", abi::FINAL));
}

/// A folder of the tests' own under the ignored `.local` tree.
fn scratch(name: &str) -> PathBuf {
    let root = pack_directory().join(format!("{name}-{}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn a_pack_needs_no_options_file() {
    let root = scratch("options");
    let pack = root.join("Pack.zip");
    std::fs::write(&pack, b"").unwrap();
    // With no settings file a pack lights the world, as in Iris and OptiFine.
    let options = PackOptions::read(&pack).unwrap();
    assert!(options.terrain_pipeline && options.profile.is_none());
    // Older settings files still choose, and may turn the terrain pipeline off.
    std::fs::write(
        root.join("pack.zip.options"),
        br#"{"terrain_pipeline": false}"#,
    )
    .unwrap();
    assert!(!PackOptions::read(&pack).unwrap().terrain_pipeline);
    std::fs::write(root.join("pack.zip.options"), br#"{"profile": "LOW"}"#).unwrap();
    let options = PackOptions::read(&pack).unwrap();
    assert!(options.terrain_pipeline);
    assert_eq!(options.profile.as_deref(), Some("LOW"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn unzipped_packs_are_listed_and_read() {
    let root = scratch("folders");
    let shader = "void main(){gl_FragColor=vec4(1);}";
    for folder in ["Plain/shaders", "Nested/Nested/shaders/world-1"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("final.fsh"), shader).unwrap();
    }
    std::fs::create_dir_all(root.join("Screenshots")).unwrap();
    std::fs::create_dir_all(root.join(".prism-debug/shaders")).unwrap();
    std::fs::write(root.join("Other.zip"), b"").unwrap();
    let names: Vec<_> = entries(&root)
        .unwrap()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["Nested", "Other.zip", "Plain"]);
    assert!(is_pack(&root.join("Plain")));
    // What the converter reads of each: the same shaders as from a ZIP.
    let cache = root.join(".prism-debug");
    for (folder, finals) in [("Plain", 1), ("Nested", 1)] {
        let archive = zip_folder(&root.join(folder), &cache).unwrap();
        let report = prism::run(prism::Command::new("pack-report").arg(&archive)).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
        assert_eq!(report["text_files"], 1, "{folder}");
        assert_eq!(
            report["programs"].as_array().unwrap().len(),
            finals,
            "{folder}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}
