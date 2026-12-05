//! The storage service on `object_store`'s in-memory stores.

use std::collections::BTreeSet;
use std::sync::Arc;

use bytes::Bytes;
use futures::TryStreamExt;
use nr_shared::sched::Failed;
use nr_shared::storage_key;
use nr_shared::tasks::SyncDue;
use object_store::path::Path;
use object_store::{Attribute, Attributes, ObjectStore, ObjectStoreExt, PutOptions};
use tokio::sync::Semaphore;
use uuid::Uuid;

use super::memory::{REMOTE, Refusing, artifact, fixture, holds, memory};
use super::sync::{move_one, sync_task};
use super::{StorageService, StorageSet};
use crate::services::sessions::SESSION_TYPE;

/// Put `body` under `key` straight into `store`, with a content type.
async fn put_into(store: &Arc<dyn ObjectStore>, key: &str, body: &'static str) {
    let mut attributes = Attributes::new();
    attributes.insert(Attribute::ContentType, "text/plain".into());
    let opts = PutOptions {
        attributes,
        ..PutOptions::default()
    };
    store
        .put_opts(&Path::from(key), Bytes::from(body).into(), opts)
        .await
        .unwrap();
}

async fn keys_in(store: &Arc<dyn ObjectStore>) -> BTreeSet<String> {
    store
        .list(None)
        .map_ok(|meta| meta.location.to_string())
        .try_collect()
        .await
        .unwrap()
}

async fn read(blob: super::service::OpenBlob) -> String {
    let parts: Vec<Bytes> = blob.stream.try_collect().await.unwrap();
    String::from_utf8(parts.concat()).unwrap()
}

// ---- placement ----------------------------------------------------------------

#[tokio::test]
async fn a_tasks_artifacts_all_land_on_the_store_its_id_picks() {
    let fx = fixture(&["l1", "l2", "l3"], false);
    let task = Uuid::now_v7();
    let first = fx.put(&artifact(task, 1), "one").await;
    for step in 2..8 {
        assert_eq!(fx.put(&artifact(task, step), "more").await, first);
    }
    assert_eq!(first, fx.storage.storages().pick_local(task.as_bytes()));
    for (id, store) in &fx.locals {
        assert_eq!(keys_in(store).await.len(), if *id == first { 7 } else { 0 });
    }
}

#[tokio::test]
async fn placement_depends_only_on_the_key_and_the_ids_and_uses_every_store() {
    let one = fixture(&["l1", "l2", "l3"], false);
    let other = fixture(&["l1", "l2", "l3"], false);
    let mut used = BTreeSet::new();
    for _ in 0..64 {
        let task = Uuid::now_v7();
        let key = artifact(task, 1);
        let a = one.put(&key, "x").await;
        assert_eq!(a, other.put(&key, "x").await, "same ids, same place");
        assert_eq!(a, one.put(&key, "x").await, "and again");
        used.insert(a);
    }
    assert_eq!(used.len(), 3, "tasks are spread over all the local stores");

    // A key with no task (a session bundle) is placed by the key itself.
    let bundle = storage_key::session(NOON);
    let at = one.put(&bundle, "bundle").await;
    assert_eq!(at, one.storage.storages().pick_local(bundle.as_bytes()));
    assert_eq!(at, other.put(&bundle, "bundle").await);
}

#[tokio::test]
async fn placement_never_picks_the_remote_store() {
    let fx = fixture(&["l1", "l2"], true);
    for _ in 0..32 {
        let store = fx.put(&artifact(Uuid::now_v7(), 1), "x").await;
        assert!(store == "l1" || store == "l2");
    }
    assert!(keys_in(&fx.remote).await.is_empty());
}

#[test]
fn two_storages_of_one_id_are_refused() {
    let both =
        StorageSet::from_opened(vec![("l1".into(), memory()), ("l1".into(), memory())], None);
    assert!(both.is_err());
    let remote_clash =
        StorageSet::from_opened(vec![("l1".into(), memory())], Some(("l1".into(), memory())));
    assert!(remote_clash.is_err());
}

#[test]
fn a_store_that_did_not_answer_is_not_reached_and_an_unknown_one_is_a_fault() {
    let unanswered = || object_store::Error::Generic {
        store: "S3",
        source: "connection refused".into(),
    };
    let err = anyhow::Error::from(unanswered()).context("deleting s/20261130/a");
    assert!(matches!(super::failed(err), Failed::Unreached(_)));
    // As a writer gives it: an io error holding the store's.
    let written = anyhow::Error::from(std::io::Error::from(unanswered()));
    assert!(matches!(super::failed(written), Failed::Unreached(_)));
    let unknown = anyhow::anyhow!("unknown store l9");
    assert!(matches!(super::failed(unknown), Failed::Own(_)));
}

// ---- reading ------------------------------------------------------------------

/// The fixture's Postgres is never reachable.
#[tokio::test]
async fn an_object_is_read_where_its_key_places_it_with_its_content_type() {
    let fx = fixture(&["l1", "l2", "l3"], true);
    let key = artifact(Uuid::now_v7(), 1);
    fx.put(&key, "from staging").await;
    let blob = fx.storage.open(&key).await.unwrap().expect("found");
    assert_eq!((blob.size, blob.content_type.as_str()), (12, "text/plain"));
    assert_eq!(read(blob).await, "from staging");

    let bundle = storage_key::session(NOON);
    fx.storage
        .put(
            &bundle,
            SESSION_TYPE,
            futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from("b"))]),
        )
        .await
        .unwrap();
    let blob = fx.storage.open(&bundle).await.unwrap().expect("found");
    assert_eq!(blob.content_type, SESSION_TYPE);

    let resource = storage_key::resource(&"ab".repeat(32), NOON);
    fx.storage
        .put(
            &resource,
            "application/octet-stream",
            futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from("js"))]),
        )
        .await
        .unwrap();
    let blob = fx.storage.open(&resource).await.unwrap().expect("found");
    assert_eq!(blob.content_type, "application/octet-stream");
    assert_eq!(read(blob).await, "js");
}

#[tokio::test]
async fn an_object_stored_without_a_content_type_is_an_error_not_octet_stream() {
    let fx = fixture(&["l1"], false);
    let key = artifact(Uuid::now_v7(), 1);
    fx.local("l1")
        .put(&Path::from(key.as_str()), "untyped".into())
        .await
        .unwrap();
    let err = fx.storage.open(&key).await.err().expect("an error");
    assert!(
        err.to_string().contains("stored without a content type"),
        "{err:#}"
    );
}

#[tokio::test]
async fn a_read_falls_back_to_the_remote_store_once_the_object_moved() {
    let fx = fixture(&["l1", "l2"], true);
    let key = artifact(Uuid::now_v7(), 1);
    let staged = fx.put(&key, "body").await;
    move_one(&fx.storage, &staged, REMOTE, &key).await.unwrap();
    assert!(!holds(fx.local(&staged), &key).await);
    let blob = fx
        .storage
        .open(&key)
        .await
        .unwrap()
        .expect("found on the remote");
    assert_eq!(
        blob.content_type, "text/plain",
        "moved with its content type"
    );
    assert_eq!(read(blob).await, "body");

    // Held on both (copied, not yet deleted): the staging store answers.
    put_into(fx.local(&staged), &key, "staged").await;
    let blob = fx
        .storage
        .open_staged(&key, &staged)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read(blob).await, "staged");

    // Another local store is never asked.
    let elsewhere = artifact(Uuid::now_v7(), 1);
    let other = if staged == "l1" { "l2" } else { "l1" };
    fx.local(other)
        .put(&Path::from(elsewhere.as_str()), Bytes::from("x").into())
        .await
        .unwrap();
    assert!(
        fx.storage
            .open_staged(&elsewhere, &staged)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn an_object_nowhere_is_none_and_without_a_remote_only_staging_is_asked() {
    let fx = fixture(&["l1"], false);
    let key = artifact(Uuid::now_v7(), 1);
    assert!(fx.storage.open_staged(&key, "l1").await.unwrap().is_none());
    // A staging store the worker no longer knows is skipped, not an error.
    let gone = fixture(&["l1"], true);
    put_into(&gone.remote, &key, "r").await;
    let blob = gone
        .storage
        .open_staged(&key, "retired")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read(blob).await, "r");
}

// ---- sync to the remote store ---------------------------------------------------

/// 2026-12-01 12:00 UTC.
const NOON: u64 = 1_796_126_400_000;

/// Task `task`'s file `name`, under its one prefix.
fn stored_in(task: Uuid, name: &str) -> String {
    format!("{}{name}", storage_key::task_prefix(task))
}

/// The remote sync's entry of task `task`.
fn due(task: Uuid) -> SyncDue {
    SyncDue { task }
}

/// Every file a stored task left, on whichever local store holds it, moves.
#[tokio::test]
async fn a_stored_tasks_files_move_from_the_local_stores_and_nothing_else() {
    let fx = fixture(&["l1", "l2"], true);
    let (task, other) = (Uuid::now_v7(), Uuid::now_v7());
    let its = [
        stored_in(task, "1/text-a.txt"),
        stored_in(task, "1/doc-a.html"),
        stored_in(task, "parser-a/text-b.md"),
    ];
    let mut placed = String::new();
    for key in &its {
        placed = fx.put(key, "body").await;
    }
    // Staged on another local store before the local stores changed.
    let elsewhere = if placed == "l1" { "l2" } else { "l1" };
    let moved_before = stored_in(task, "0/text-a.txt");
    put_into(fx.local(elsewhere), &moved_before, "body").await;
    let theirs = stored_in(other, "1/text-a.txt");
    let theirs_on = fx.put(&theirs, "body").await;
    let bundle = storage_key::session(NOON);
    let bundle_on = fx.put(&bundle, "bundle").await;
    let resource = storage_key::resource(&"cd".repeat(32), NOON);
    let resource_on = fx.put(&resource, "js").await;

    let moves = Semaphore::new(1);
    assert_eq!(sync_task(&fx.storage, &moves, &due(task)).await.unwrap(), 4);
    let mut moved = BTreeSet::from(its.clone());
    moved.insert(moved_before.clone());
    assert_eq!(keys_in(&fx.remote).await, moved);
    for key in &its {
        assert!(!holds(fx.local(&placed), key).await, "moved, not copied");
    }
    assert!(!holds(fx.local(elsewhere), &moved_before).await);
    let copied = fx.remote.get(&Path::from(its[0].as_str())).await.unwrap();
    assert_eq!(copied.bytes().await.unwrap(), "body");
    assert!(holds(fx.local(&theirs_on), &theirs).await, "another task's");
    assert!(
        holds(fx.local(&bundle_on), &bundle).await,
        "bundles stay local"
    );
    assert!(
        holds(fx.local(&resource_on), &resource).await,
        "resource bodies stay local"
    );
    // Run again (as an entry put back after a failure): nothing is left.
    assert_eq!(sync_task(&fx.storage, &moves, &due(task)).await.unwrap(), 0);
}

#[tokio::test]
async fn without_a_remote_nothing_is_moved() {
    let fx = fixture(&["l1"], false);
    let task = Uuid::now_v7();
    let key = stored_in(task, "1/text-a.txt");
    fx.put(&key, "body").await;
    let moves = Semaphore::new(1);
    assert_eq!(sync_task(&fx.storage, &moves, &due(task)).await.unwrap(), 0);
    assert!(holds(fx.local("l1"), &key).await);
}

/// A remote store that does not answer leaves the file where it was, and the entry is run again
/// shortly.
#[tokio::test]
async fn a_move_the_remote_did_not_answer_runs_again() {
    let local = memory();
    let stores = StorageSet::from_opened(
        vec![("l1".to_string(), local.clone())],
        Some((
            REMOTE.to_string(),
            Arc::new(Refusing) as Arc<dyn ObjectStore>,
        )),
    )
    .unwrap();
    let storage = StorageService::new(stores);
    let task = Uuid::now_v7();
    let key = stored_in(task, "1/text-a.txt");
    put_into(&local, &key, "body").await;
    let moves = Semaphore::new(1);
    let failed = sync_task(&storage, &moves, &due(task)).await;
    assert!(matches!(failed, Err(Failed::Unreached(_))), "{failed:?}");
    assert!(holds(&local, &key).await, "the original stays");
}

#[tokio::test]
async fn a_move_finishes_a_copy_that_was_interrupted_and_one_already_made_is_done() {
    let fx = fixture(&["l1"], true);
    let key = artifact(Uuid::now_v7(), 1);
    fx.put(&key, "body").await;
    // An earlier move copied it and stopped before deleting the original.
    fx.storage
        .copy(&Path::from(key.as_str()), "l1", REMOTE)
        .await
        .unwrap();
    move_one(&fx.storage, "l1", REMOTE, &key).await.unwrap();
    assert!(!holds(fx.local("l1"), &key).await);
    assert_eq!(keys_in(&fx.remote).await, BTreeSet::from([key.clone()]));
    // Moved again: nothing left to move.
    move_one(&fx.storage, "l1", REMOTE, &key).await.unwrap();
    assert!(keys_in(fx.local("l1")).await.is_empty());
}

// ---- a bundle after the local stores changed --------------------------------

#[tokio::test]
async fn an_object_staged_before_the_local_stores_changed_is_still_found() {
    // It is looked for where its key places it, then on the other local stores.
    let fx = fixture(&["l1", "l2", "l3"], false);
    let bundle = storage_key::session(NOON);
    let placed = fx.storage.placed(&bundle).to_string();
    let elsewhere = ["l1", "l2", "l3"]
        .into_iter()
        .find(|id| *id != placed)
        .unwrap();
    put_into(fx.local(elsewhere), &bundle, "bundle").await;
    let blob = fx.storage.open(&bundle).await.unwrap().expect("found");
    assert_eq!(read(blob).await, "bundle");
    assert!(
        fx.storage
            .open(&storage_key::session(NOON))
            .await
            .unwrap()
            .is_none()
    );
}

/// A copy to a store that refuses the write fails, saying so, and does not abort a writer its
/// failed last write already shut down.
#[tokio::test]
async fn a_copy_its_destination_refuses_fails_without_a_panic() {
    let local = memory();
    let stores = StorageSet::from_opened(
        vec![("l1".to_string(), local.clone())],
        Some((
            REMOTE.to_string(),
            Arc::new(Refusing) as Arc<dyn ObjectStore>,
        )),
    )
    .unwrap();
    let storage = StorageService::new(stores);
    let key = artifact(Uuid::now_v7(), 1);
    put_into(&local, &key, "body").await;
    let copied = storage.copy(&Path::from(key.as_str()), "l1", REMOTE).await;
    assert!(copied.is_err(), "refused");
    assert!(holds(&local, &key).await, "the original stays");
}
