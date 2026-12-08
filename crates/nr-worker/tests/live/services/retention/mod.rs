//! Whose files go with the rows that expire, against a real Postgres.

use nr_shared::model::{ServedFrom, TaskId, TaskResult};
use nr_shared::records::{self, Db};
use nr_shared::time::id_at;
use nr_testing::records::{Scratch, snapshot, spec, succeeded};

use super::files_gone;

/// When the earlier task was made (unix ms).
const EARLIER_MS: u64 = 1_790_000_000_000;
/// When the finishing writes are made (unix ms).
const FINISHED_MS: u64 = 1_790_000_030_000;

/// Task `id`'s row, finished with `result`.
async fn finished(db: &Db, id: TaskId, result: &TaskResult) {
    let spec = spec(id);
    records::insert(db, &spec).await.unwrap();
    records::finish(db, &snapshot(&spec, result), result, FINISHED_MS)
        .await
        .unwrap();
}

/// A task served from the earlier task's page keeps the earlier task's files while its row is
/// kept, and counts that task among the owners of its own row when it expires.
#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_task_served_from_a_stored_page_keeps_its_files_while_its_row_is_kept() {
    let pg = Scratch::new("retention_served").await;
    let earlier = id_at(EARLIER_MS);
    let served = id_at(EARLIER_MS + 1_000);
    finished(&pg.db, earlier, &succeeded(earlier)).await;
    let from = ServedFrom {
        task_id: earlier,
        step_id: 0,
        fetched_at_ms: EARLIER_MS,
    };
    let TaskResult::Success {
        artifacts,
        scraper,
        total_ms,
        ..
    } = succeeded(earlier)
    else {
        panic!("a success")
    };
    let delivered = TaskResult::Success {
        task_id: served,
        artifacts,
        scraper,
        total_ms,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: Some(from),
    };
    finished(&pg.db, served, &delivered).await;

    assert!(
        files_gone(&pg.db, &[earlier]).await.unwrap().is_empty(),
        "a kept row was served from it"
    );
    assert_eq!(
        files_gone(&pg.db, &[served]).await.unwrap(),
        [served],
        "the earlier task's row is kept"
    );
    let mut both = files_gone(&pg.db, &[earlier, served]).await.unwrap();
    both.sort();
    let mut expected = vec![earlier, served];
    expected.sort();
    assert_eq!(both, expected, "the last row that delivers them");
    pg.drop_now().await;
}
