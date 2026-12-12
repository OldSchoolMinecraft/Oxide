use super::*;
use crate::modding::mod_pack::tests::scratch;
use serde_json::json;

#[test]
fn storage_survives_a_flush_and_reopen() {
    let root = scratch("storage-reopen");
    let path = root.join("data/local/demo/storage.json");
    let mut storage = Storage::open(path.clone());
    assert_eq!(storage.get("speed"), None);
    storage.set("speed", json!(10)).unwrap();
    storage.set("names", json!(["a", "b"])).unwrap();
    storage.set("gone", json!(true)).unwrap();
    storage.delete("gone");
    assert!(!path.exists());
    storage.flush().unwrap();
    assert!(path.exists());
    // Nothing changed since: the file is left alone.
    std::fs::remove_file(&path).unwrap();
    storage.flush().unwrap();
    assert!(!path.exists());
    storage.set("speed", json!(20)).unwrap();
    storage.flush().unwrap();
    let reopened = Storage::open(path.clone());
    assert_eq!(reopened.get("speed"), Some(&json!(20)));
    assert_eq!(reopened.keys().collect::<Vec<_>>(), ["names", "speed"]);
    assert!(!root.join("data/local/demo/storage.json.part").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn storage_holds_to_its_limits() {
    let mut storage = Storage::default();
    assert!(storage.set("", json!(1)).is_err());
    assert!(storage.set(&"k".repeat(65), json!(1)).is_err());
    for index in 0..STORAGE_KEYS {
        storage.set(&format!("key{index}"), json!(index)).unwrap();
    }
    assert!(storage.set("one-more", json!(1)).is_err());
    // A key it already has can still change, and deleting one makes room.
    storage.set("key0", json!("changed")).unwrap();
    storage.delete("key1");
    storage.set("one-more", json!(1)).unwrap();

    let mut storage = Storage::default();
    let half = json!("x".repeat(STORAGE_BYTES / 2));
    storage.set("a", half.clone()).unwrap();
    assert!(storage.set("b", half.clone()).is_err());
    // Replacing a value counts the room the old one gives back.
    storage.set("a", half.clone()).unwrap();
    storage.delete("a");
    storage.set("b", half).unwrap();
}

#[test]
fn storage_ignores_a_file_it_did_not_write() {
    let root = scratch("storage-bad");
    let path = root.join("storage.json");
    std::fs::write(&path, "not json").unwrap();
    assert_eq!(Storage::open(path.clone()).keys().count(), 0);
    std::fs::write(&path, "[1, 2, 3]").unwrap();
    assert_eq!(Storage::open(path.clone()).keys().count(), 0);
    std::fs::write(&path, vec![b' '; 3 * STORAGE_BYTES]).unwrap();
    assert_eq!(Storage::open(path).keys().count(), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn choices_are_remembered() {
    let root = scratch("choices");
    let path = root.join("mods/state.json");
    let mut choices = Choices::load(path.clone());
    assert!(!choices.disabled("demo"));
    assert_eq!(choices.key("demo", "toggle"), None);
    choices.set_disabled("demo", true);
    choices.set_key("demo", "toggle", Some(KeyCode::ControlLeft));
    choices.set_key("demo", "other", None);
    let choices = Choices::load(path.clone());
    assert!(choices.disabled("demo") && !choices.disabled("other"));
    assert_eq!(
        choices.key("demo", "toggle"),
        Some(Some(KeyCode::ControlLeft))
    );
    // Chosen to have no key, which is not the same as never chosen.
    assert_eq!(choices.key("demo", "other"), Some(None));
    assert_eq!(choices.key("demo", "unknown"), None);
    let mut choices = choices;
    choices.set_disabled("demo", false);
    assert!(!Choices::load(path.clone()).disabled("demo"));
    std::fs::write(&path, "{ broken").unwrap();
    assert!(!Choices::load(path).disabled("demo"));
    let _ = std::fs::remove_dir_all(root);
}
