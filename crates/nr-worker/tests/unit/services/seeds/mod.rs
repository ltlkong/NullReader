//! The kinds' sets at a worker's start, on the in-memory store.

use std::path::{Path, PathBuf};

use nr_shared::seed::{NamedSet, upload};
use nr_testing::seed::MemorySeedStore;

use super::*;

const RULES: &str = "rules";

/// A folder of the repository's public seeds (`seed/`).
fn seed(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../seed")
        .join(path)
}

/// A directory of the test's own holding `files`.
fn layer(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nr-worker-seed-{}",
        nr_shared::time::Clock::Wall.new_id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    dir
}

fn set(name: &str, dir: PathBuf) -> SetDir {
    SetDir {
        name: name.into(),
        dir,
    }
}

/// The kind `rules`, as `rules` sets, and the repository's URL cleaning rules, as the kind
/// `url-clean`.
fn seeds(store: &MemorySeedStore, rules: Vec<SetDir>) -> Seeds<MemorySeedStore> {
    let configured = [
        (RULES.to_string(), rules),
        (
            "url-clean".to_string(),
            vec![set("base", seed("url-clean"))],
        ),
    ]
    .into();
    Seeds::new(store.clone(), &configured)
}

/// `base` holding `a.yaml`, then `mine` holding `rules.yaml` with `text`.
fn world(text: &str) -> (MemorySeedStore, Seeds<MemorySeedStore>, PathBuf) {
    let (store, mine) = (MemorySeedStore::new(), layer(&[("rules.yaml", text)]));
    let base = layer(&[("a.yaml", "x")]);
    let seeds = seeds(&store, vec![set("base", base), set("mine", mine.clone())]);
    (store, seeds, mine)
}

#[tokio::test]
async fn a_start_with_an_empty_valkey_stores_every_kinds_directories_as_they_are() {
    // What no service would take is stored all the same: the services that take the kind check it.
    let (store, seeds, _) = world("- id: [");
    seeds.start().await.unwrap();
    let stored = store.stored(RULES);
    assert_eq!(stored.order, ["base", "mine"]);
    assert_eq!(stored.sets["base"], r#"{"a.yaml":"x"}"#);
    assert_eq!(stored.sets["mine"], r#"{"rules.yaml":"- id: ["}"#);
    let clean = store.stored("url-clean");
    assert_eq!(clean.order, ["base"]);
    assert!(clean.sets["base"].contains("rules.json"));
    assert!(store.stored("judge").version.is_none(), "a kind not named");
}

#[tokio::test]
async fn a_restart_does_not_overwrite_an_uploaded_set_from_its_files() {
    let (store, seeds, mine) = world("a");
    seeds.start().await.unwrap();
    // An upload, as the seed routes make it.
    let uploaded = NamedSet {
        name: "mine".into(),
        files: [("rules.yaml".to_string(), "b".to_string())].into(),
    };
    let version = upload(&store, RULES, uploaded).await.unwrap();
    assert_eq!(Some(&version), store.stored(RULES).version.as_ref());

    // Restarted, the directory still holding `a`, then changed, then gone.
    let uploaded = store.stored(RULES);
    seeds.start().await.unwrap();
    std::fs::write(mine.join("rules.yaml"), "c").unwrap();
    seeds.start().await.unwrap();
    std::fs::remove_dir_all(&mine).unwrap();
    seeds.start().await.unwrap();
    assert_eq!(store.stored(RULES), uploaded);
}

#[tokio::test]
async fn a_directory_that_cannot_be_read_is_a_startup_error_and_writes_nothing() {
    let store = MemorySeedStore::new();
    let gone = std::env::temp_dir().join(format!(
        "nr-worker-seed-gone-{}",
        nr_shared::time::Clock::Wall.new_id()
    ));
    let err = seeds(&store, vec![set("base", gone)])
        .start()
        .await
        .unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.starts_with("rules seed (base: ") && message.contains("is not there"),
        "{message}"
    );
    assert!(store.stored(RULES).version.is_none());
}
