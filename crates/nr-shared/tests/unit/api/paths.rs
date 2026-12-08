use super::*;

#[test]
fn a_pattern_is_filled_in_for_a_call() {
    assert_eq!(task("t1"), "/v1/tasks/t1");
    assert_eq!(task_detail("t1"), "/v1/tasks/t1/detail");
    assert_eq!(
        blob("a/20261129/t/0/text-a.txt"),
        "/v1/blobs/a/20261129/t/0/text-a.txt"
    );
    assert_eq!(proxy("isp-1"), "/v1/proxies/isp-1");
    assert_eq!(internal_blob("k/x"), "/internal/blobs/k/x");
    assert_eq!(internal_session("s/x"), "/internal/sessions/s/x");
    assert_eq!(BATCH_SCRAPE, "/v1/batch/scrape");
}

#[test]
fn a_blob_key_names_the_blob_route_alone() {
    assert!(is_blob_key("a/20261129/0193/0/page-a.md"));
    let long = "a".repeat(257);
    for bad in [
        "",
        "/a",
        "a/",
        "a//b",
        "a/../b",
        "..",
        "a?x",
        "a#b",
        "a b",
        long.as_str(),
    ] {
        assert!(!is_blob_key(bad), "{bad:?}");
    }
}
