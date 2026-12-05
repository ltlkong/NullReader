use super::*;

fn query(limit: Option<u32>) -> PageQuery {
    PageQuery { limit, after: None }
}

#[test]
fn a_limit_outside_one_to_the_most_is_refused() {
    assert_eq!(page_size(&query(None)).unwrap(), 100);
    assert_eq!(page_size(&query(Some(1_000))).unwrap(), 1_000);
    for limit in [0, 1_001] {
        let err = page_size(&query(Some(limit))).unwrap_err();
        assert_eq!(
            (err.status, err.code),
            (StatusCode::BAD_REQUEST, "invalid_limit")
        );
        assert_eq!(err.message, format!("limit is {limit}, not of 1 to 1000"));
    }
}

#[test]
fn a_cursor_no_page_gave_names_its_list() {
    let err = invalid_after("x", "the tasks");
    assert_eq!(
        (err.status, err.code),
        (StatusCode::BAD_REQUEST, "invalid_after")
    );
    assert_eq!(
        err.message,
        "after \"x\" is no `next` a page of the tasks gave"
    );
}
