use nr_shared::model::{Ended, FailureReason, TaskEnd};

const TEXT_A: nr_shared::model::FormatSpec =
    nr_shared::model::FormatSpec::new("text-a", "txt", "text/plain", true);

use super::*;

fn row(status: &str) -> EndRow {
    let artifact = Artifact {
        format: TEXT_A.format,
        storage_key: "a/k.txt".into(),
        size: 3,
        content_type: TEXT_A.content_type.into(),
    };
    let failure = Failure::new(FailureReason::Blocked, "403");
    EndRow {
        status: status.into(),
        artifacts: Json(vec![artifact]),
        error: Some(Json(failure)),
        ended: Some(Json(TaskEnd::NoRoute)),
        kind: Some("light-a".into()),
        total_ms: Some(42),
        pages: None,
        not_made: None,
        results: None,
        served_from: None,
        page_step: None,
        fetched_at_ms: None,
    }
}

#[test]
fn maps_the_three_stored_states() {
    let id = crate::time::Clock::Wall.new_id();
    assert!(matches!(result_of(id, row("todo")).unwrap(), Stored::Todo));
    let Stored::Finished(done) = result_of(id, row("success")).unwrap() else {
        panic!("finished")
    };
    assert_eq!(
        (done.task_id(), done.status(), done.total_ms()),
        (id, Ended::Success, 42)
    );
    assert_eq!(done.artifacts()[0].storage_key, "a/k.txt");
    assert_eq!(
        done.scraper(),
        Some(&crate::model::made_up_kinds::light_a())
    );
    let Stored::Finished(failed) = result_of(id, row("failed")).unwrap() else {
        panic!("finished")
    };
    let (cause, why) = failed.failure().expect("failed");
    assert_eq!(cause.reason, FailureReason::Blocked);
    assert_eq!(why, &TaskEnd::NoRoute);
    let TaskResult::Success { pages, .. } = *done else {
        panic!("a success")
    };
    assert!(pages.is_empty(), "a scrape holds no pages");
}

#[test]
fn a_failed_row_without_why_it_ended_does_not_read() {
    let id = crate::time::Clock::Wall.new_id();
    let held = EndRow {
        ended: None,
        ..row("failed")
    };
    assert!(result_of(id, held).is_err());
}

#[test]
fn a_crawls_row_holds_its_pages() {
    let id = crate::time::Clock::Wall.new_id();
    let page = crate::model::CrawlPage {
        task_id: uuid::Uuid::from_u128(71),
        url: "https://a.example/1".into(),
        replied_url: "https://a.example/one".into(),
        artifacts: Vec::new(),
    };
    let crawled = EndRow {
        pages: Some(Json(vec![page.clone()])),
        ..row("success")
    };
    let Stored::Finished(done) = result_of(id, crawled).unwrap() else {
        panic!("finished")
    };
    let TaskResult::Success { pages, .. } = *done else {
        panic!("a success")
    };
    assert_eq!(pages, [page]);
}

/// The formats a task asked that could not be made of what came are read back with it.
#[test]
fn a_rows_formats_not_made_are_read_back() {
    let id = crate::time::Clock::Wall.new_id();
    let not_made = crate::model::NotMade {
        format: TEXT_A.format,
        why: "the reply came as sheet-a (text/csv), and no parser makes text-a of sheet-a".into(),
    };
    let held = EndRow {
        not_made: Some(Json(vec![not_made.clone()])),
        ..row("success")
    };
    let not_made_of = |row| {
        let Ok(Stored::Finished(done)) = result_of(id, row) else {
            panic!("finished")
        };
        let TaskResult::Success { not_made, .. } = *done else {
            panic!("a success")
        };
        not_made
    };
    assert_eq!(not_made_of(held), [not_made]);
    assert!(not_made_of(row("success")).is_empty());
}

#[test]
fn rejects_states_postgres_does_not_hold() {
    let id = crate::time::Clock::Wall.new_id();
    for status in ["planned", "running", "canceled", ""] {
        assert!(result_of(id, row(status)).is_err(), "{status}");
    }
}

/// A winning kind that is no kind's name fails the read, saying which, rather than reading as no
/// kind.
#[test]
fn a_kind_that_does_not_read_fails_the_read() {
    let id = crate::time::Clock::Wall.new_id();
    let held = EndRow {
        kind: Some(String::new()),
        ..row("success")
    };
    let Err(Error::Failed(err)) = result_of(id, held) else {
        panic!("an unknown kind is no kind")
    };
    assert!(
        err.to_string().contains("unknown scraper kind in postgres"),
        "{err}"
    );
}

#[test]
fn a_finishing_write_answers_a_finished_task() {
    let id = crate::time::Clock::Wall.new_id();
    let written = |written, status| FinishRow {
        written,
        end: row(status),
    };
    assert!(matches!(finish_of(id, None).unwrap(), Finish::NoRow));
    assert!(matches!(
        finish_of(id, Some(written(true, "success"))).unwrap(),
        Finish::Stored(_)
    ));
    assert!(matches!(
        finish_of(id, Some(written(false, "failed"))).unwrap(),
        Finish::Before(_)
    ));
    assert!(finish_of(id, Some(written(false, "todo"))).is_err());
}

/// A task with no row is answered with one failure, ours, wherever its end found it.
#[test]
fn a_task_with_no_row_is_answered_with_our_failure() {
    let id = crate::time::Clock::Wall.new_id();
    let Stored::Finished(ended) = result_of(id, row("success")).unwrap() else {
        panic!("finished")
    };
    let ended = *ended;
    let answer = Finish::NoRow.answer(&ended);
    assert_eq!(
        (answer.task_id(), answer.status(), answer.total_ms()),
        (id, Ended::Failed, 42)
    );
    let (failure, why) = answer.failure().unwrap();
    assert_eq!(failure.reason, FailureReason::Storage);
    assert_eq!(why, &TaskEnd::Unrecorded);
    assert!(answer.artifacts().is_empty() && answer.scraper().is_none());
    let held = Finish::Before(ended.clone()).answer(&ended);
    assert_eq!((held.status(), held.total_ms()), (Ended::Success, 42));
}

#[test]
fn a_row_served_from_the_cache_names_the_step_its_page_came_from() {
    let id = crate::time::Clock::Wall.new_id();
    let from = uuid::Uuid::from_u128(71);
    let served = EndRow {
        served_from: Some(from),
        page_step: Some(2),
        fetched_at_ms: Some(1_000),
        ..row("success")
    };
    let Stored::Finished(done) = result_of(id, served).unwrap() else {
        panic!("finished")
    };
    let TaskResult::Success { served_from, .. } = *done else {
        panic!("a success")
    };
    assert_eq!(
        served_from,
        Some(crate::model::ServedFrom {
            task_id: from,
            step_id: 2,
            fetched_at_ms: 1_000,
        })
    );
    let no_step = EndRow {
        served_from: Some(from),
        ..row("success")
    };
    assert!(result_of(id, no_step).is_err());
}
