use futures::StreamExt;

use super::*;
use crate::model::made_up_formats::DOC;
use crate::producer::worker::{Stored, worker};

async fn store() -> (OutputStore, Stored) {
    let (worker, stored) = worker().await;
    (OutputStore::new(worker), stored)
}

#[tokio::test]
async fn a_finished_file_is_stored_and_described() {
    let (store, stored) = store().await;
    let task = crate::time::Clock::Wall.new_id();
    let (sink, file) = file_channel(4);
    let writer = async {
        sink.write("<html>").await.unwrap();
        sink.write("</html>").await.unwrap();
        sink.finish().await;
    };
    let doc = DOC;
    let (artifact, ()) = tokio::join!(store.store(task, 2, &doc, file), writer);
    let artifact = artifact.unwrap();
    assert_eq!(artifact.format, DOC.format);
    assert_eq!(artifact.storage_key, storage::key::artifact(task, 2, &DOC));
    assert_eq!(artifact.size, 13);
    assert_eq!(artifact.content_type, "text/html; charset=utf-8");
    assert_eq!(stored.all()[0].1, b"<html></html>");
}

#[tokio::test]
async fn an_unfinished_file_is_not_stored() {
    let (store, stored) = store().await;
    let (sink, file) = file_channel(4);
    let writer = async move {
        sink.write("<html>").await.unwrap();
        drop(sink);
    };
    let doc = DOC;
    let (artifact, ()) = tokio::join!(
        store.store(crate::time::Clock::Wall.new_id(), 0, &doc, file),
        writer
    );
    assert!(artifact.is_err());
    assert!(stored.all().is_empty());
}

#[tokio::test]
async fn the_read_side_ends_only_on_finish() {
    let (sink, file) = file_channel(4);
    sink.write("a").await.unwrap();
    sink.finish().await;
    let got: Vec<_> = file.collect().await;
    assert!(got.len() == 1 && got[0].is_ok());
    let (sink, file) = file_channel(4);
    drop(sink);
    let got: Vec<_> = file.collect().await;
    assert!(got.len() == 1 && got[0].is_err());
}
