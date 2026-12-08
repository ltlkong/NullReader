use super::*;
use crate::interfaces::NetError;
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

const DOC: [&str; 3] = [
    r#"<html><body><header class="top"><nav><ul><li><a>x</a></li></ul></nav></header>"#,
    r#"<main class="list"><h1>t</h1><table><tr><td>a</td></tr></table><ul class="grid"><li><p>b</p></li></ul></main>"#,
    r#"<footer class="foot"><section><h4>y</h4></section></footer></body></html>"#,
];

fn body(parts: Vec<Result<&'static str, ScrapeError>>) -> BodyStream {
    futures::stream::iter(
        parts
            .into_iter()
            .map(|p| p.map(|s| Bytes::from_static(s.as_bytes()))),
    )
    .boxed()
}

fn held(chunks: &[&'static str], ended: bool) -> Held {
    Held {
        chunks: chunks
            .iter()
            .map(|c| Bytes::from_static(c.as_bytes()))
            .collect(),
        ended,
        judgement: None,
    }
}

#[tokio::test]
async fn the_held_part_and_the_rest_are_one_document() {
    let whole = whole(held(&DOC[..1], false), body(vec![Ok(DOC[1]), Ok(DOC[2])]))
        .await
        .unwrap();
    assert_eq!(whole, DOC.concat().as_bytes());
}

#[tokio::test]
async fn a_body_that_breaks_is_no_document() {
    let failing = body(vec![
        Ok("<html>"),
        Err(ScrapeError::network(NetError::Reset, "reset")),
    ]);
    assert!(whole(held(&[], false), failing).await.is_err());
}

#[tokio::test]
async fn a_held_part_that_ended_the_document_is_all_of_it() {
    // Nothing after it is read.
    let rest = body(vec![Err(ScrapeError::network(NetError::Reset, "reset"))]);
    let one = Bytes::from(DOC.concat());
    let whole = whole(
        Held {
            chunks: vec![one.clone()],
            ended: true,
            judgement: None,
        },
        rest,
    )
    .await
    .unwrap();
    assert_eq!(whole.as_ptr(), one.as_ptr(), "one chunk is not copied");
}
