use nr_shared::api::{PAGE_LIMIT_DEFAULT, PAGE_LIMIT_MOST};

use super::*;

fn query(limit: Option<u32>, after: Option<&str>) -> PageQuery {
    PageQuery {
        limit,
        after: after.map(str::to_owned),
    }
}

#[test]
fn a_first_page_is_asked_with_nothing() {
    assert_eq!(
        page_asked(&query(None, None)).unwrap(),
        (None, PAGE_LIMIT_DEFAULT)
    );
}

#[test]
fn a_next_page_begins_after_the_task_the_page_before_named() {
    let id = nr_shared::time::Clock::Wall.new_id();
    assert_eq!(
        page_asked(&query(Some(5), Some(&id.to_string()))).unwrap(),
        (Some(id), 5)
    );
}

#[test]
fn a_limit_outside_its_range_is_refused() {
    for limit in [0, PAGE_LIMIT_MOST + 1] {
        let err = page_asked(&query(Some(limit), None)).unwrap_err();
        assert_eq!(err.code, "invalid_limit");
        assert_eq!(err.message, format!("limit is {limit}, not of 1 to 1000"));
    }
    assert!(page_asked(&query(Some(PAGE_LIMIT_MOST), None)).is_ok());
}

#[test]
fn an_after_no_page_gave_is_refused() {
    let err = page_asked(&query(None, Some("page-2"))).unwrap_err();
    assert_eq!(err.code, "invalid_after");
    assert_eq!(err.status, axum::http::StatusCode::BAD_REQUEST);
}
