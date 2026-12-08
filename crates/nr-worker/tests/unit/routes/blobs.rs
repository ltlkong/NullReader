//! The blob route as a producer stores its outputs through it, on a loopback port, the stores in
//! memory.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::put;
use nr_shared::http::internal_client;
use nr_shared::model::FormatSpec;
use nr_shared::producer::{OutputStore, file_channel};
use nr_shared::storage::WorkerClient;
use tokio::sync::mpsc;

use super::upload;
use crate::services::storage::memory::{Refusing, fixture, holds};
use crate::services::storage::{StorageService, StorageSet};

/// What the producer outputs.
const FORMAT: FormatSpec = nr_testing::formats::TEXT_A;

/// What the route did with one upload: called (its request's head came), then answered with a
/// status.
#[derive(Debug, PartialEq)]
enum Heard {
    Called,
    Answered(StatusCode),
}

/// The blob route on `storage`, served on a loopback port as the worker serves it.
async fn served(storage: StorageService) -> (OutputStore, mpsc::UnboundedReceiver<Heard>) {
    let (told, heard) = mpsc::unbounded_channel();
    let route =
        move |storage: State<StorageService>, key: Path<String>, headers: HeaderMap, body: Body| {
            let told = told.clone();
            async move {
                let _ = told.send(Heard::Called);
                let answer = upload(storage, key, headers, body).await;
                let status = answer
                    .as_ref()
                    .map_or_else(|err| err.status, |_| StatusCode::OK);
                let _ = told.send(Heard::Answered(status));
                answer
            }
        };
    let app = Router::new()
        .route("/internal/blobs/{*key}", put(route))
        .layer(DefaultBodyLimit::disable())
        .with_state(storage);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = OutputStore::new(WorkerClient::new(internal_client().unwrap(), &base));
    (output, heard)
}

/// A whole output is stored; one its producer drops unfinished is discarded, answered as a bad
/// request, and logged as no error.
#[tokio::test]
async fn an_upload_its_producer_cut_off_is_discarded_and_no_error_of_the_workers() {
    let fx = fixture(&["l1"], false);
    let (output, mut heard) = served(fx.storage.clone()).await;
    let errors = nr_testing::logs::errors();

    let (sink, file) = file_channel(4);
    sink.write("whole").await.unwrap();
    sink.finish().await;
    let stored = output
        .store(nr_shared::time::Clock::Wall.new_id(), 1, &FORMAT, file)
        .await
        .unwrap();
    assert_eq!(heard.recv().await, Some(Heard::Called));
    assert_eq!(heard.recv().await, Some(Heard::Answered(StatusCode::OK)));
    assert!(holds(fx.local("l1"), &stored.storage_key).await);

    let task = nr_shared::time::Clock::Wall.new_id();
    let (sink, file) = file_channel(4);
    let storing = {
        let output = output.clone();
        tokio::spawn(async move { output.store(task, 1, &FORMAT, file).await })
    };
    sink.write("half").await.unwrap();
    // Cut off once the worker has the upload in hand.
    assert_eq!(heard.recv().await, Some(Heard::Called));
    drop(sink);
    assert!(
        storing.await.unwrap().is_err(),
        "the producer's store failed"
    );
    assert_eq!(
        heard.recv().await,
        Some(Heard::Answered(StatusCode::BAD_REQUEST))
    );
    let key = nr_shared::storage::key::artifact(task, 1, &FORMAT);
    assert!(!holds(fx.local("l1"), &key).await, "nothing of it stored");
    assert_eq!(errors.lines(), Vec::<String>::new());
}

/// A whole output its store refuses is the worker's failure: answered 500 and logged as an error.
#[tokio::test]
async fn a_store_that_fails_an_upload_is_the_workers_error() {
    let storages = StorageSet::from_opened(vec![("l1".into(), Arc::new(Refusing))], None).unwrap();
    let (output, mut heard) = served(StorageService::new(storages)).await;
    let errors = nr_testing::logs::errors();

    let (sink, file) = file_channel(4);
    sink.write("whole").await.unwrap();
    sink.finish().await;
    let stored = output
        .store(nr_shared::time::Clock::Wall.new_id(), 1, &FORMAT, file)
        .await;
    assert!(stored.is_err(), "not stored");
    assert_eq!(heard.recv().await, Some(Heard::Called));
    assert_eq!(
        heard.recv().await,
        Some(Heard::Answered(StatusCode::INTERNAL_SERVER_ERROR))
    );
    assert!(
        errors.said(&["request failed", "refused"]),
        "{:?}",
        errors.lines()
    );
}

/// Only a task's files are read by the user.
#[test]
fn session_and_resource_keys_are_answered_as_missing_objects() {
    use super::check_key;
    use nr_shared::http::ApiError;

    const NOW: u64 = 1_796_126_400_000;
    let session = check_key(&nr_shared::storage::key::session(NOW)).unwrap_err();
    assert_eq!(session, ApiError::not_found("no such object"));
    let resource =
        check_key(&nr_shared::storage::key::resource(&"ab".repeat(32), NOW)).unwrap_err();
    assert_eq!(resource, ApiError::not_found("no such object"));
    assert!(check_key("a/20261129/t/0/text-a.txt").is_ok());
    assert_eq!(check_key("s/../x").unwrap_err().code, "invalid_storage_key");
}

/// Whether an object is stored, asked by its metadata alone: a stored one is there, one never
/// stored or removed is not.
#[tokio::test]
async fn a_service_asks_whether_an_object_is_stored() {
    let fx = fixture(&["l1"], false);
    let task = nr_shared::time::Clock::Wall.new_id();
    let stored = nr_shared::storage::key::artifact(task, 0, &FORMAT);
    fx.put(&stored, "body").await;
    let app = Router::new()
        .route(
            "/internal/blobs/{*key}",
            axum::routing::head(super::present),
        )
        .with_state(fx.storage.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let worker = WorkerClient::new(internal_client().unwrap(), &base);

    assert!(worker.head_blob(&stored).await.unwrap());
    let never = nr_shared::storage::key::artifact(task, 1, &FORMAT);
    assert!(!worker.head_blob(&never).await.unwrap());
    fx.storage.delete(&stored).await.unwrap();
    assert!(!worker.head_blob(&stored).await.unwrap(), "removed");
}
