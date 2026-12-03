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

/// Runs wherever the sibling converter is built; it needs no GPU.
#[test]
fn converter_abi_matches() {
    match compiler() {
        Ok(cli) => abi::check(&cli).unwrap(),
        Err(error) => eprintln!("SKIPPED converter_abi_matches: {error}"),
    }
    assert_eq!(abi::FINAL_HEADER, format!("// {}\n", abi::FINAL));
}
