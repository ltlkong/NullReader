use crate::interfaces::bundle::SessionState;
use serde_json::json;

use super::*;

fn storage() -> Storage {
    BTreeMap::from([(
        "https://a.example".to_string(),
        BTreeMap::from([("k".to_string(), "v\"q".to_string())]),
    )])
}

#[test]
fn the_script_carries_the_sessions_storage() {
    let storage = storage();
    let script = LocalStorage(&storage).script();
    assert!(
        script.contains(r#"({"https://a.example":{"k":"v\"q"}});"#),
        "{script}"
    );
    assert!(script.starts_with("(// A session's"), "{script}");
}

#[test]
fn a_session_without_storage_plants_nothing() {
    let mut storage = storage();
    storage.get_mut("https://a.example").unwrap().clear();
    let identity = (*crate::interfaces::bundle::sample::built_in()).clone();
    let mut bundle = SessionBundle::new(
        "https://a.example",
        0,
        crate::interfaces::bundle::SessionCapture {
            identity,
            asked_hints: BTreeMap::default(),
            state: SessionState::default(),
        },
    );
    bundle.manifest.local_storage = storage;
    assert!(LocalStorage::of(Some(&bundle)).is_none());
    bundle.manifest.local_storage = self::storage();
    assert!(LocalStorage::of(Some(&bundle)).is_some());
    assert!(LocalStorage::of(None).is_none());
}

#[test]
fn a_document_has_the_sessions_storage_or_says_what_it_lacks() {
    let storage = storage();
    let local_storage = LocalStorage(&storage);
    let ok = json!(["https://a.example", {"failed": []}]);
    assert_eq!(local_storage.verdict(ok), Ok(()));
    // A document of another origin has nothing to have.
    assert_eq!(
        local_storage.verdict(json!(["https://b.example", null])),
        Ok(())
    );
    let none = local_storage
        .verdict(json!(["https://a.example", null]))
        .unwrap_err();
    assert!(none.contains("did not run"), "{none}");
    let key = json!(["https://a.example", {"failed": [{"key": "k", "why": "QuotaExceededError"}]}]);
    let key = local_storage.verdict(key).unwrap_err();
    assert!(
        key.contains("`k`") && key.contains("QuotaExceededError"),
        "{key}"
    );
    let all = json!(["https://a.example", {"failed": [{"key": null, "why": "SecurityError"}]}]);
    let all = local_storage.verdict(all).unwrap_err();
    assert!(all.contains("could not be reached"), "{all}");
    assert!(local_storage.verdict(json!("garbage")).is_err());
}
