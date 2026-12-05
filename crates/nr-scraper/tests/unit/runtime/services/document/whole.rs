use super::*;
use crate::interfaces::NetError;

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
    let whole = read(held(&DOC[..1], false), body(vec![Ok(DOC[1]), Ok(DOC[2])]))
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
    assert!(read(held(&[], false), failing).await.is_err());
}

#[tokio::test]
async fn a_held_part_that_ended_the_document_is_all_of_it() {
    // Nothing after it is read.
    let rest = body(vec![Err(ScrapeError::network(NetError::Reset, "reset"))]);
    let one = Bytes::from(DOC.concat());
    let whole = read(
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
