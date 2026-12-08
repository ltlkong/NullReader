use super::*;

fn parts() -> ListParts {
    ListParts::new(
        crate::judge::judges::compiled(&[crate::judge::judges::base_dir()])
            .activity
            .clone(),
    )
}

/// A reply's body, come.
fn given(body: Bytes) -> ReadBody {
    Box::new(move || {
        let body = body.clone();
        Box::pin(async move { Ok(body) })
    })
}

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[tokio::test]
async fn a_cursor_a_reply_gave_asks_for_the_next_part() {
    let p = parts();
    let first = url("https://a.example/svc/more/?after=t3_first0001&feed=28");
    // What the document named is asked: no reply gave it.
    assert_eq!(p.next_part("GET", &first, None).await, None);
    p.keep(
        "GET",
        &first,
        None,
        given(Bytes::from_static(
            b"<a src=\"/svc/more/?after=t3_second002&amp;feed=28\">",
        )),
        0,
    );
    let next = url("https://a.example/svc/more/?after=t3_second002&feed=28");
    assert_eq!(p.next_part("GET", &next, None).await, Some(0));
    // Another place, another method, a value no reply gave, a short value, the same values again:
    // none.
    let other = url("https://a.example/svc/other/?after=t3_second002");
    assert_eq!(p.next_part("GET", &other, None).await, None);
    assert_eq!(p.next_part("POST", &next, None).await, None);
    let unknown = url("https://a.example/svc/more/?after=t3_unknown99");
    assert_eq!(p.next_part("GET", &unknown, None).await, None);
    let short = url("https://a.example/svc/more/?feed=29");
    assert_eq!(p.next_part("GET", &short, None).await, None);
    assert_eq!(p.next_part("GET", &first, None).await, None);
    // A new document starts anew.
    p.document();
    assert_eq!(p.next_part("GET", &next, None).await, None);
}

#[tokio::test]
async fn a_cursor_is_found_as_written_or_decoded() {
    let p = parts();
    let first = url("https://a.example/api/list?page=1");
    p.keep(
        "GET",
        &first,
        None,
        given(Bytes::from_static(b"{\"next\":\"eyJpZCI6:42/x\"}")),
        0,
    );
    let next = url("https://a.example/api/list?cursor=eyJpZCI6%3A42%2Fx");
    assert_eq!(p.next_part("GET", &next, None).await, Some(0));
}

#[tokio::test]
async fn a_body_kept_unread_is_read_only_when_asked_until_it_came() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let p = parts();
    let reads = Arc::new(AtomicUsize::new(0));
    // No reply until it was read once: then it came.
    let read = |body: &'static [u8]| -> ReadBody {
        let reads = reads.clone();
        Box::new(move || {
            let reads = reads.clone();
            Box::pin(async move {
                let before = reads.fetch_add(1, Ordering::Relaxed);
                if before > 0 {
                    Ok(Bytes::from_static(body))
                } else {
                    Err("no reply yet".to_string())
                }
            })
        })
    };
    let first = Url::parse("https://a.example/svc/more/?after=t3_first0001").unwrap();
    p.keep(
        "GET",
        &first,
        None,
        read(b"{\"after\":\"t3_second002\"}"),
        0,
    );
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    // The same values again: nothing read.
    assert_eq!(p.next_part("GET", &first, None).await, None);
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    let next = Url::parse("https://a.example/svc/more/?after=t3_second002").unwrap();
    assert_eq!(p.next_part("GET", &next, None).await, None);
    assert_eq!(p.next_part("GET", &next, None).await, Some(0));
    assert_eq!(p.next_part("GET", &next, None).await, Some(0));
    assert_eq!(reads.load(Ordering::Relaxed), 2);
}

/// `youtubei/v1/next`: one address, each part asked by a `continuation` in the POST's JSON body,
/// the next one named by the last part's reply.
#[tokio::test]
async fn a_cursor_a_body_carries_under_its_name_asks_for_the_next_part() {
    let p = parts();
    let next = url("https://www.youtube.example/youtubei/v1/next?prettyPrint=false");
    let body = |cursor: &str| {
        format!("{{\"context\":{{\"client\":{{\"hl\":\"en\"}}}},\"continuation\":\"{cursor}\"}}")
    };
    let first = body("Eg0SC2Rmb3JfZmlyc3Q%3D");
    // What the document named is asked.
    assert_eq!(
        p.next_part("POST", &next, Some(first.as_bytes())).await,
        None
    );
    p.keep(
        "POST",
        &next,
        Some(first.as_bytes()),
        given(Bytes::from(
            "{\"onResponseReceivedEndpoints\":[{\"continuationCommand\":{\"token\":\"Eg0SC2Rmb3Jfc2Vjb25k%3D\"}}]}",
        )),
        0,
    );
    let second = body("Eg0SC2Rmb3Jfc2Vjb25k%3D");
    assert_eq!(
        p.next_part("POST", &next, Some(second.as_bytes())).await,
        Some(0)
    );
    // The same cursor again, or one no reply gave: none.
    assert_eq!(
        p.next_part("POST", &next, Some(first.as_bytes())).await,
        None
    );
    let unknown = body("Eg0SC2Rmb3JfdW5rbm93bg");
    assert_eq!(
        p.next_part("POST", &next, Some(unknown.as_bytes())).await,
        None
    );
    // A form carries it too.
    let form = "context=x&continuation=Eg0SC2Rmb3Jfc2Vjb25k%253D";
    assert_eq!(
        p.next_part("POST", &next, Some(form.as_bytes())).await,
        Some(0)
    );
}

/// A value a body carries under another name is no cursor, however long and whatever a reply gave.
#[tokio::test]
async fn a_value_a_body_carries_under_another_name_is_no_cursor() {
    let p = parts();
    let graphql = url("https://shop.example/gateway/graphql");
    p.keep(
        "POST",
        &graphql,
        Some(b"{\"variables\":{\"sku\":\"6505727\"}}"),
        given(Bytes::from_static(
            b"{\"seller\":{\"id\":\"seller-77812\"}}",
        )),
        0,
    );
    let seller = b"{\"variables\":{\"id\":\"seller-77812\"}}";
    assert_eq!(p.next_part("POST", &graphql, Some(seller)).await, None);
}

/// A cursor several replies gave asks for a next part of the earliest act one of them was sent in.
#[tokio::test]
async fn a_next_part_is_of_the_act_its_cursors_earliest_giver_was_sent_in() {
    let p = parts();
    let first = url("https://a.example/svc/more/?after=t3_first0001");
    let again = url("https://a.example/svc/more/?after=t3_again0001");
    let other = url("https://a.example/svc/more/?after=t3_other0001");
    let gives = || given(Bytes::from_static(b"{\"after\":\"t3_second002\"}"));
    p.keep("GET", &other, None, given(Bytes::from_static(b"{}")), 1);
    p.keep("GET", &first, None, gives(), 2);
    p.keep("GET", &again, None, gives(), 3);
    let next = url("https://a.example/svc/more/?after=t3_second002");
    assert_eq!(p.next_part("GET", &next, None).await, Some(2));
}
