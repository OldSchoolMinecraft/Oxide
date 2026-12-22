use super::*;
use crate::modding::mod_pack::tests::{scratch, write_mod};

const BLOCK: &str = "oxide.blocks.add(97, { name = 'Gear box', tile = 1 })\nprint('gears up')";

fn host(name: &str, mods: &[(&str, &str, &str)]) -> (PathBuf, ModHost) {
    let root = scratch(name).join("mods");
    for (id, extra, main) in mods {
        write_mod(&root.join("local"), id, extra, main);
    }
    let host = ModHost::new(root.clone(), None, Vec::new());
    (root, host)
}

fn cleanup(root: &Path) {
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}

/// What `host` shares, as it arrives with a guest.
fn sent(host: &ModHost) -> Vec<Pack> {
    host.shared()
        .iter()
        .map(|pack| Pack::from_archive(&pack.archive().unwrap()).unwrap())
        .collect()
}

fn on(host: &ModHost) -> Vec<(String, Source)> {
    host.rows()
        .into_iter()
        .filter(|row| row.status == Status::Enabled)
        .map(|row| (row.id, row.source))
        .collect()
}

#[test]
fn a_pack_archives_the_same_and_reads_back_whole() {
    let (root, host) = host("session-archive", &[("gears", "", BLOCK)]);
    std::fs::create_dir_all(root.join("local/gears/assets")).unwrap();
    std::fs::write(root.join("local/gears/assets/a.json"), "{}").unwrap();
    std::fs::write(root.join("local/gears/assets/a.png"), [1, 2, 3]).unwrap();
    std::fs::write(root.join("local/gears/assets/a.ogg"), [4, 5]).unwrap();
    let pack = Pack::open(&root.join("local/gears")).unwrap();
    let bytes = pack.archive().unwrap();
    assert_eq!(bytes, pack.archive().unwrap());
    let read = Pack::from_archive(&bytes).unwrap();
    assert_eq!(read.manifest, pack.manifest);
    assert_eq!(read.scripts, pack.scripts);
    assert_eq!((read.images, read.sounds), (pack.images, pack.sounds));
    assert_eq!(read.source, pack.source);
    assert!(Pack::from_archive(&bytes[..bytes.len() / 2]).is_err());
    drop(host);
    cleanup(&root);
}

#[test]
fn only_what_the_world_is_made_of_is_shared() {
    let (root, host) = host(
        "session-shared",
        &[
            ("base", "", "return {}"),
            ("gears", r#","depends":{"base":"*"}"#, BLOCK),
            ("map", "", "return {}"),
            ("rules", r#","scope":"server""#, "return {}"),
        ],
    );
    let ids: Vec<String> = host.shared().into_iter().map(|p| p.manifest.id).collect();
    assert_eq!(ids, ["base", "gears", "rules"]);
    drop(host);
    cleanup(&root);
}

#[test]
fn a_visit_swaps_the_mods_and_puts_them_back() {
    let (theirs, owner) = host("session-host", &[("gears", "", BLOCK)]);
    let (root, mut mine) = host(
        "session-guest",
        &[
            // The same id with something else in it, one that adds a block of its own, one
            // that needs that, and one that only draws.
            ("gears", "", "oxide.storage.set('mine', true) return {}"),
            (
                "ores",
                "",
                "oxide.blocks.add(97, { name = 'Ore', tile = 1 })",
            ),
            ("ore.finder", r#","depends":{"ores":"*"}"#, "return {}"),
            ("map", "", "return {}"),
        ],
    );
    let before = on(&mine);
    assert_eq!(before.len(), 4);
    // Switched off here, it still runs in the world that needs it.
    mine.set_enabled("gears", false).unwrap();
    mine.begin_session("cafe01", sent(&owner)).unwrap();
    assert_eq!(
        on(&mine),
        [
            ("gears".to_owned(), Source::Session),
            ("map".to_owned(), Source::Local)
        ]
    );
    let content = mine.take_content().unwrap();
    assert_eq!(content.owners.get(&97).map(String::as_str), Some("gears"));
    // Nothing changes under a visit, and the folder is not read into it.
    assert!(mine.set_enabled("map", false).is_err());
    assert!(!mine.rescan());
    assert!(mine.command("/mods reload").unwrap()[0].contains("after leaving"));
    assert_eq!(on(&mine).len(), 2);
    mine.end_session();
    assert_eq!(on(&mine).len(), 3);
    assert!(on(&mine).iter().all(|(_, source)| *source == Source::Local));
    let content = mine.take_content().unwrap();
    assert_eq!(content.owners.get(&97).map(String::as_str), Some("ores"));
    mine.set_enabled("gears", true).unwrap();
    assert_eq!(on(&mine), before);
    drop((mine, owner));
    cleanup(&root);
    cleanup(&theirs);
}

#[test]
fn a_visiting_mod_stores_apart() {
    let main = "local n = oxide.storage.get('n') or 0\noxide.storage.set('n', n + 1)\nprint('n', n)\noxide.blocks.add(97, { name = 'A', tile = 1 })";
    let (theirs, owner) = host("session-store-host", &[("gears", "", main)]);
    let (root, mut mine) = host("session-store", &[("gears", "", main)]);
    for _ in 0..2 {
        mine.begin_session("cafe01", sent(&owner)).unwrap();
        mine.end_session();
    }
    mine.shutdown();
    let read = |scope: &str| {
        let path = root.join("data").join(scope).join("gears/storage.json");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        json["n"].as_f64().unwrap()
    };
    assert_eq!(read("cafe01"), 2.);
    // Its own three starts: at first, and after each visit.
    assert_eq!(read("local"), 3.);
    drop((mine, owner));
    cleanup(&root);
    cleanup(&theirs);
}

#[test]
fn a_mod_that_fails_ends_the_visit() {
    let (root, mut mine) = host("session-fails", &[("ores", "", BLOCK)]);
    let path = write_mod(&root.join("sent"), "bad", "", "error('no')");
    let bad = Pack::open(&path).unwrap();
    let path = write_mod(&root.join("sent"), "good", "", "return {}");
    let good = Pack::open(&path).unwrap();
    let error = mine
        .begin_session("cafe01", vec![bad, good.clone()])
        .unwrap_err();
    assert!(error.contains("bad"), "{error}");
    assert_eq!(on(&mine), [("ores".to_owned(), Source::Local)]);
    assert!(mine.begin_session("../up", vec![good.clone()]).is_err());
    assert!(ModHost::inactive().begin_session("a", vec![good]).is_err());
    assert!(ModHost::inactive().begin_session("a", Vec::new()).is_ok());
    let many = vec![Pack::open(&path).unwrap(); MAX_SESSION_PACKS + 1];
    assert!(mine.begin_session("a", many).is_err());
    assert_eq!(on(&mine), [("ores".to_owned(), Source::Local)]);
    drop(mine);
    cleanup(&root);
}
