//! A task's files removed at the end of its keeping, on `object_store`'s in-memory stores.

use nr_shared::model::FormatSpec;

use super::*;
use crate::services::storage::memory::{fixture, holds};

/// Made-up formats: the step's document and what a parse makes of it.
const DOC: FormatSpec = nr_testing::formats::DOC;
const TEXT_A: FormatSpec = nr_testing::formats::TEXT_A;

#[tokio::test]
async fn every_file_of_a_task_is_removed_and_no_other_tasks() {
    let fx = fixture(&["l1", "l2"], false);
    let (task, other) = (
        nr_shared::time::Clock::Wall.new_id(),
        nr_shared::time::Clock::Wall.new_id(),
    );
    // A losing step's artifact, the winner's document, the parse's artifact; and another task's
    // file.
    let files = [
        nr_shared::storage::key::artifact(task, 0, &DOC),
        nr_shared::storage::key::artifact(task, 1, &DOC),
        nr_shared::storage::key::artifact(task, 1, &TEXT_A),
        nr_shared::storage::key::snapshot(task, 1, 0),
    ];
    let kept = nr_shared::storage::key::artifact(other, 0, &DOC);
    for key in files.iter().chain([&kept]) {
        fx.put(key, "body").await;
    }
    let removed = remove_files(&fx.storage, task).await.unwrap();
    assert_eq!(removed, files.len());
    for key in &files {
        let staged = fx.storage.placed(key).to_string();
        assert!(!holds(fx.local(&staged), key).await, "{key}");
    }
    let staged = fx.storage.placed(&kept).to_string();
    assert!(holds(fx.local(&staged), &kept).await);
}
