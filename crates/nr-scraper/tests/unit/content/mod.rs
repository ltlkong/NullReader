use super::*;

use bytes::Bytes;
use http::HeaderValue;
use http::header::CONTENT_TYPE;

/// A reply whose type tells its kind is handed on untouched.
#[tokio::test]
async fn a_reply_is_told_and_its_body_kept_whole() {
    let body = |chunks: Vec<&'static [u8]>| -> BodyStream {
        futures::stream::iter(chunks.into_iter().map(|c| Ok(Bytes::from_static(c)))).boxed()
    };
    let whole = |body: BodyStream| async move {
        body.map(|c| c.unwrap().to_vec())
            .collect::<Vec<_>>()
            .await
            .concat()
    };
    let mut headers = HeaderMap::new();
    let (content, rest) = of_reply(&headers, body(vec![b"%PDF-", b"1.7 rest"]))
        .await
        .unwrap();
    assert_eq!(content.kind, Kind::Pdf);
    assert_eq!(whole(rest).await, b"%PDF-1.7 rest");

    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let (content, rest) = of_reply(&headers, body(vec![b"{}"])).await.unwrap();
    assert_eq!(content.kind, Kind::Json);
    assert_eq!(whole(rest).await, b"{}");
}
