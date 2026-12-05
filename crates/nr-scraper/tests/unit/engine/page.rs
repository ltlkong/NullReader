use super::*;
use http::header::CONTENT_TYPE;
use std::sync::{Arc, Mutex};

#[test]
fn release_reports_once_and_failure_on_drop() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    Release::new(move |ok| s.lock().unwrap().push(ok)).finish(true);
    let s = seen.clone();
    drop(Release::new(move |ok| s.lock().unwrap().push(ok)));
    assert_eq!(*seen.lock().unwrap(), vec![true, false]);
}

#[test]
fn a_document_is_in_the_charset_its_reply_names_or_utf8_drawn() {
    let page = |content_type: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, content_type.parse().unwrap());
        FetchedPage::streaming(
            200,
            headers,
            "https://a.example/".into(),
            crate::content::Content::serialised_page(),
            futures::stream::empty().boxed(),
            Instant::now(),
        )
    };
    // As `mime` reads a charset: lower-cased (a label names its encoding in any case).
    assert_eq!(
        page("text/html; charset=Shift_JIS").charset.as_deref(),
        Some("shift_jis")
    );
    assert_eq!(
        page("text/html;Charset=\"windows-1252\"")
            .charset
            .as_deref(),
        Some("windows-1252")
    );
    assert_eq!(page("text/html").charset, None);
    assert_eq!(page("text/html; charset=").charset, None);
}
