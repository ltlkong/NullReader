use nr_shared::model::{Failure, FailureReason, ScraperKind};
use uuid::Uuid;

use super::*;

fn failed(reason: FailureReason, ended: TaskEnd) -> TaskResult {
    TaskResult::Failed {
        task_id: Uuid::now_v7(),
        total_ms: 0,
        cause: Failure::new(reason, "x"),
        ended,
    }
}

#[test]
fn a_success_is_200() {
    let result = TaskResult::Success {
        task_id: Uuid::now_v7(),
        total_ms: 0,
        artifacts: Vec::new(),
        scraper: None,
        pages: Vec::new(),
        not_made: Vec::new(),
    };
    assert_eq!(for_result(&result), StatusCode::OK);
}

#[test]
fn a_task_out_of_time_is_504_whatever_its_last_routes_failure() {
    for ended in [TaskEnd::Deadline, TaskEnd::OutOfTime] {
        for reason in [FailureReason::Blocked, FailureReason::NoSuchPage] {
            assert_eq!(
                for_result(&failed(reason, ended.clone())),
                StatusCode::GATEWAY_TIMEOUT,
                "{ended:?} {reason:?}"
            );
        }
    }
    assert_eq!(
        for_result(&failed(FailureReason::Timeout, TaskEnd::Deadline)),
        StatusCode::GATEWAY_TIMEOUT
    );
}

#[test]
fn a_failed_tasks_status_is_its_reasons_row() {
    use FailureReason as R;
    let cases = [
        (R::Timeout, StatusCode::GATEWAY_TIMEOUT),
        (R::NotTaken, StatusCode::GATEWAY_TIMEOUT),
        (R::Canceled, StatusCode::INTERNAL_SERVER_ERROR),
        // A crawl's start address robots.txt disallows: the request's.
        (R::Disallowed, StatusCode::UNPROCESSABLE_ENTITY),
        // A 404 is the request's: not an upstream failure.
        (R::NoSuchPage, StatusCode::UNPROCESSABLE_ENTITY),
        (R::NoSuchHost, StatusCode::UNPROCESSABLE_ENTITY),
        (R::ActionMisfit, StatusCode::UNPROCESSABLE_ENTITY),
        (R::HttpStatus, StatusCode::BAD_GATEWAY),
        (R::Blocked, StatusCode::BAD_GATEWAY),
        (R::ExitRefused, StatusCode::BAD_GATEWAY),
        (R::SessionExpired, StatusCode::BAD_GATEWAY),
        (R::RateLimited, StatusCode::BAD_GATEWAY),
        (R::ExitDns, StatusCode::BAD_GATEWAY),
        (R::Connect, StatusCode::BAD_GATEWAY),
        (R::Unavailable, StatusCode::SERVICE_UNAVAILABLE),
        (R::Storage, StatusCode::SERVICE_UNAVAILABLE),
        (R::TooLarge, StatusCode::INTERNAL_SERVER_ERROR),
        (R::UsageLimit, StatusCode::INTERNAL_SERVER_ERROR),
        (R::Parser, StatusCode::INTERNAL_SERVER_ERROR),
        (R::Engine, StatusCode::INTERNAL_SERVER_ERROR),
        (R::RenderFailed, StatusCode::INTERNAL_SERVER_ERROR),
    ];
    let refused = TaskEnd::Refused {
        scraper: ScraperKind::from_static("heavy"),
    };
    for (reason, want) in cases {
        for ended in [TaskEnd::NoRoute, refused.clone(), TaskEnd::OwnAnswer] {
            assert_eq!(
                for_result(&failed(reason, ended.clone())),
                want,
                "{reason:?} {ended:?}"
            );
        }
    }
}
