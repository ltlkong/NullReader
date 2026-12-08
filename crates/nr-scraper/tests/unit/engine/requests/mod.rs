use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures::FutureExt;
use http::HeaderMap;
use nr_shared::resources::{ResourceHeadStore, entry_key};
use nr_shared::time::Clock;
use nr_testing::resources::MemoryResourceHeadStore;

use super::resources::MemoryBodies;
use super::*;
use crate::actions::Acts;

#[expect(
    clippy::unnecessary_wraps,
    reason = "a body's reader, as the request policy takes it"
)]
fn body(text: &'static str) -> Option<ReadBody> {
    Some(Box::new(move || {
        Box::pin(async move { Ok(Bytes::from_static(text.as_bytes())) })
    }))
}

/// No headers.
static NONE: std::sync::LazyLock<HeaderMap> = std::sync::LazyLock::new(HeaderMap::new);

fn asked<'a>(id: &'a str, url: &'a str, kind: RequestKind) -> Asked<'a> {
    Asked {
        id: Some(id),
        method: "GET",
        url,
        kind,
        main_frame: true,
        headers: &NONE,
        body: None,
        context: "c",
    }
}

/// A judge whose own interception rule names a tracker's scripts on any site, and whose list (none
/// compiled) names nothing.
fn tracker_judge() -> Judge {
    crate::judge::judges::layered(&[(
        "interception.yaml",
        "block:\n- id: t\n  rule: '||tracker.example^$script,ping,xhr,image'\n  why: a tracker\n",
    )])
}

fn sent(id: &str, url: &str) -> PageEvent {
    PageEvent::RequestSent {
        id: id.into(),
        url: url.into(),
        kind: RequestKind::Script,
        headers: HeaderMap::new(),
        document: None,
        listing: crate::judge::Listing::Clear,
    }
}

/// The page's events, as a test tells them, through `policy`.
fn told_through(policy: &Arc<PagePolicy>) -> (mpsc::UnboundedSender<PageEvent>, PageEvents) {
    let (tell, page) = mpsc::unbounded_channel();
    let mut page = Some(page);
    let page: PageEvents =
        futures::stream::poll_fn(move |cx| page.as_mut().unwrap().poll_recv(cx)).boxed();
    (tell, policy.events(page))
}

/// Whether the request told sent next among `events` is told named.
async fn named(events: &mut PageEvents) -> bool {
    match events.next().await {
        Some(PageEvent::RequestSent { listing, .. }) => !listing.is_clear(),
        other => panic!("not a request sent: {other:?}"),
    }
}

#[tokio::test]
async fn a_request_sent_is_told_named_as_it_is_decided() {
    // A list's rules block only another site's requests, but name the page's own too.
    let judge = crate::judge::judges::base();
    judge.replace_block_lists(crate::judge::BlockLists::of(vec![
        crate::judge::BlockList::compile("||w3-reporting.example.com^\n/svc/app/perfMetrics\n")
            .unwrap(),
    ]));
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://www.example.com/r/a/comments/1",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, mut events) = told_through(&policy);
    for (url, is_named) in [
        ("https://w3-reporting.example.com/reports", true),
        ("https://www.example.com/svc/app/perfMetrics", true),
        ("https://www.example.com/svc/app/graphql", false),
    ] {
        tell.send(PageEvent::RequestSent {
            id: "1".into(),
            url: url.into(),
            kind: RequestKind::Data,
            headers: HeaderMap::new(),
            document: None,
            listing: crate::judge::Listing::Clear,
        })
        .unwrap();
        assert_eq!(named(&mut events).await, is_named, "{url}");
    }
}

#[tokio::test]
async fn a_request_with_no_referer_is_asked_by_the_document_committed_last() {
    const SCRIPT: &str = "https://ads.example.net/a.js";
    // A list's rule names a host's requests only from another site.
    let judge = crate::judge::judges::base();
    judge.replace_block_lists(crate::judge::BlockLists::of(vec![
        crate::judge::BlockList::compile("||ads.example.net^$third-party\n").unwrap(),
    ]));
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://ads.example.net/",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, mut events) = told_through(&policy);
    tell.send(sent("1", SCRIPT)).unwrap();
    assert!(!named(&mut events).await);
    assert_eq!(
        policy
            .decide(asked("1", SCRIPT, RequestKind::Script), None, None)
            .await,
        Decision::Send
    );
    tell.send(PageEvent::Committed {
        url: "https://news.example.com/".into(),
        error_page: false,
    })
    .unwrap();
    assert!(matches!(
        events.next().await,
        Some(PageEvent::Committed { .. })
    ));
    tell.send(sent("2", SCRIPT)).unwrap();
    assert!(named(&mut events).await);
    assert_eq!(
        policy
            .decide(asked("2", SCRIPT, RequestKind::Script), None, None)
            .await,
        Decision::Refuse(Refused::Blocked)
    );
}

#[tokio::test]
async fn a_request_failed_as_its_body_was_not_read_is_counted_and_not_sent() {
    let policy = Arc::new(PagePolicy::browser(
        &crate::judge::judges::base(),
        "https://a.example/",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, mut events) = told_through(&policy);
    // A browser tells a request it paused as sent first.
    tell.send(sent("1", "https://a.example/api")).unwrap();
    events.next().await;
    policy.body_unread();
    let requests = policy.requests();
    assert_eq!((requests.sent, requests.body_unread), (0, 1));
}

/// A browser tells every request it paused as sent: what the policy refused, for any reason, is
/// failed and not counted sent.
#[tokio::test]
async fn a_request_a_browser_fails_as_unread_or_unparsable_is_not_counted_sent() {
    let policy = Arc::new(PagePolicy::browser(
        &crate::judge::judges::base(),
        "https://a.example/",
        vec![RequestKind::Image],
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, mut events) = told_through(&policy);
    let image = asked("1", "https://a.example/i.png", RequestKind::Image);
    let unparsable = asked("2", "http://[::1", RequestKind::Script);
    let script = asked("3", "https://a.example/app.js", RequestKind::Script);
    for (asked, decided) in [
        (image, Decision::Refuse(Refused::Unread)),
        (unparsable, Decision::Refuse(Refused::Unparsable)),
        (script, Decision::Send),
    ] {
        tell.send(sent(asked.id.unwrap(), asked.url)).unwrap();
        events.next().await;
        assert_eq!(policy.decide(asked, None, None).await, decided);
    }
    assert_eq!(policy.requests().sent, 1);
}

#[tokio::test]
async fn a_next_part_is_held_and_told_until_a_new_document() {
    const FIRST: &str = "https://a.example/svc/more/?after=t3_first0001";
    const NEXT: &str = "https://a.example/svc/more/?after=t3_second002";
    let judge = crate::judge::judges::base();
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://a.example/",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    assert!(policy.asks().contains(&RequestKind::Data));
    let (tell, page) = mpsc::unbounded_channel();
    let mut page = Some(page);
    let page: PageEvents =
        futures::stream::poll_fn(move |cx| page.as_mut().unwrap().poll_recv(cx)).boxed();
    let mut events = policy.events(page);

    let data = RequestKind::Data;
    assert_eq!(
        policy
            .decide(
                asked("1", FIRST, data),
                body("{\"after\":\"t3_second002\"}"),
                None
            )
            .await,
        Decision::Send
    );
    assert!(matches!(
        policy
            .decide(asked("2", NEXT, data), body("{}"), None)
            .await,
        Decision::Hold(_)
    ));
    assert!(matches!(
        events.next().await,
        Some(PageEvent::RequestHeld { id }) if id == "2"
    ));
    // Another document: what was served before tells nothing.
    tell.send(PageEvent::Committed {
        url: "https://a.example/b".into(),
        error_page: false,
    })
    .unwrap();
    assert!(matches!(
        events.next().await,
        Some(PageEvent::Committed { .. })
    ));
    assert_eq!(
        policy
            .decide(asked("3", NEXT, data), body("{}"), None)
            .await,
        Decision::Send
    );
    // The page's events end: so do these.
    drop(tell);
    assert!(events.next().await.is_none());
}

/// A browser's page asking for a list's next part by the cursor its POST's body carries, read from
/// the paused request.
#[tokio::test]
async fn a_next_part_a_body_asks_for_is_held() {
    const NEXT: &str = "https://www.youtube.example/youtubei/v1/next";
    let judge = crate::judge::judges::base();
    let policy = PagePolicy::browser(
        &judge,
        "https://www.youtube.example/",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    let post = |id: &'static str, sent: &'static str| Asked {
        method: "POST",
        body: Some(sent.as_bytes()),
        ..asked(id, NEXT, RequestKind::Data)
    };
    assert_eq!(
        policy
            .decide(
                post("1", "{\"continuation\":\"from-the-document-1\"}"),
                body("{\"token\":\"from-the-first-part-2\"}"),
                None
            )
            .await,
        Decision::Send
    );
    assert!(matches!(
        policy
            .decide(
                post("2", "{\"continuation\":\"from-the-first-part-2\"}"),
                body("{}"),
                None
            )
            .await,
        Decision::Hold(_)
    ));
}

/// `body` sent with `Content-Encoding: coding` (`gzip`, `br`, `zstd`).
fn encoded(coding: &str, body: &[u8]) -> (HeaderMap, Vec<u8>) {
    use std::io::Write;
    let sent = match coding {
        "gzip" => {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(body).unwrap();
            gz.finish().unwrap()
        }
        "br" => {
            let mut out = Vec::new();
            {
                let mut br = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
                br.write_all(body).unwrap();
            }
            out
        }
        "zstd" => zstd::encode_all(body, 3).unwrap(),
        other => panic!("{other}"),
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::CONTENT_ENCODING,
        http::HeaderValue::from_str(coding).unwrap(),
    );
    (headers, sent)
}

/// A POST of `sent` with `headers` to `url`, from the main frame.
fn posted<'a>(id: &'a str, url: &'a str, headers: &'a HeaderMap, sent: &'a [u8]) -> Asked<'a> {
    Asked {
        method: "POST",
        headers,
        body: Some(sent),
        ..asked(id, url, RequestKind::Data)
    }
}

/// A page's POST whose body is compressed and says so.
#[tokio::test]
async fn a_next_part_an_encoded_body_asks_for_is_held() {
    const NEXT: &str = "https://www.youtube.example/youtubei/v1/next";
    let judge = crate::judge::judges::base();
    for coding in ["gzip", "br", "zstd"] {
        let (headers, first) = encoded(coding, b"{\"continuation\":\"from-the-document-1\"}");
        let (_, next) = encoded(
            coding,
            b"{\"context\":{},\"continuation\":\"from-the-first-part-2\"}",
        );

        let browser = PagePolicy::browser(
            &judge,
            "https://www.youtube.example/",
            Vec::new(),
            false,
            crate::engine::equipped::store(),
            Arc::default(),
        );
        assert_eq!(
            browser
                .decide(
                    posted("1", NEXT, &headers, &first),
                    body("{\"token\":\"from-the-first-part-2\"}"),
                    None
                )
                .await,
            Decision::Send,
            "{coding}"
        );
        assert!(
            matches!(
                browser
                    .decide(posted("2", NEXT, &headers, &next), body("{}"), None)
                    .await,
                Decision::Hold(_)
            ),
            "{coding}"
        );

        let relay = PagePolicy::relay(
            &judge,
            "https://www.youtube.example/",
            crate::engine::equipped::store(),
        );
        assert_eq!(
            relay
                .decide(
                    posted("1", NEXT, &headers, &first),
                    body("{\"token\":\"from-the-first-part-2\"}"),
                    None
                )
                .await,
            Decision::Send,
            "{coding}"
        );
        assert!(
            matches!(
                relay
                    .decide(posted("2", NEXT, &headers, &next), body("{}"), None)
                    .await,
                Decision::Hold(_)
            ),
            "{coding}"
        );
    }
}

/// A body that says it is compressed but does not decode carries no values.
#[tokio::test]
async fn a_body_that_does_not_decode_carries_no_values() {
    const NEXT: &str = "https://www.youtube.example/youtubei/v1/next";
    let judge = crate::judge::judges::base();
    let policy = PagePolicy::browser(
        &judge,
        "https://www.youtube.example/",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    let (gzipped, _) = encoded("gzip", b"");
    assert_eq!(
        policy
            .decide(
                posted(
                    "1",
                    NEXT,
                    &gzipped,
                    b"{\"continuation\":\"from-the-document-1\"}"
                ),
                body("{\"token\":\"from-the-first-part-2\"}"),
                None
            )
            .await,
        Decision::Send
    );
    assert_eq!(
        policy
            .decide(
                posted(
                    "2",
                    NEXT,
                    &gzipped,
                    b"{\"continuation\":\"from-the-first-part-2\"}"
                ),
                body("{}"),
                None
            )
            .await,
        Decision::Send
    );
}

const FIRST: &str = "https://a.example/svc/more/?after=t3_first0001";
const NEXT: &str = "https://a.example/svc/more/?after=t3_second002";
const THIRD: &str = "https://a.example/svc/more/?after=t3_third0003";

/// Both engines' policies of a page at `a.example`.
fn both(judge: &Judge) -> [Arc<PagePolicy>; 2] {
    [
        Arc::new(PagePolicy::browser(
            judge,
            "https://a.example/",
            Vec::new(),
            false,
            crate::engine::equipped::store(),
            Arc::default(),
        )),
        Arc::new(PagePolicy::relay(
            judge,
            "https://a.example/",
            crate::engine::equipped::store(),
        )),
    ]
}

/// What `policy` decides of the list's part `url` (request `id`), its reply giving `gives`.
async fn part(policy: &PagePolicy, id: &str, url: &str, gives: &'static str) -> Decision {
    policy
        .decide(asked(id, url, RequestKind::Data), body(gives), None)
        .await
}

/// A next part asked in an act with a cursor a reply to a request sent before it gave is sent at
/// once: the act asked for it.
#[tokio::test(start_paused = true)]
async fn a_next_part_asked_in_an_act_after_its_cursor_came_is_sent() {
    let judge = crate::judge::judges::base();
    for policy in both(&judge) {
        let first = part(&policy, "1", FIRST, "{\"after\":\"t3_second002\"}").await;
        assert_eq!(first, Decision::Send, "{policy:?}");
        policy.begin();
        let next = part(&policy, "2", NEXT, "{}").await;
        assert_eq!(next, Decision::Send, "{policy:?}");
    }
}

/// A next part whose cursor came of a request sent in the act in force is the page asking on by
/// itself: held, and let go (sent) as the next act begins, told so, and kept as sent in that act.
#[tokio::test(start_paused = true)]
async fn a_next_part_whose_cursor_came_in_the_act_is_held_until_the_next() {
    let judge = crate::judge::judges::base();
    for policy in both(&judge) {
        let (_tell, mut events) = told_through(&policy);
        policy.begin();
        // Each act is told among the page's events as it begins.
        assert!(matches!(events.next().await, Some(PageEvent::Acted)));
        let first = part(&policy, "1", FIRST, "{\"after\":\"t3_second002\"}").await;
        assert_eq!(first, Decision::Send, "{policy:?}");
        let Decision::Hold(held) = part(&policy, "2", NEXT, "{\"after\":\"t3_third0003\"}").await
        else {
            panic!("not held: {policy:?}");
        };
        assert!(matches!(
            events.next().await,
            Some(PageEvent::RequestHeld { id }) if id == "2"
        ));
        let mut released = tokio::spawn(held.released());
        tokio::task::yield_now().await;
        assert!((&mut released).now_or_never().is_none(), "no act yet");
        policy.begin();
        assert!(released.await.unwrap(), "let go by the act");
        assert!(matches!(events.next().await, Some(PageEvent::Acted)));
        assert!(matches!(
            events.next().await,
            Some(PageEvent::RequestReleased { id }) if id == "2"
        ));
        // Kept as sent in the act that let it go: its reply's cursor, asked for in that act, is
        // held in turn.
        let third = part(&policy, "3", THIRD, "{}").await;
        assert!(matches!(third, Decision::Hold(_)), "{policy:?}");
    }
}

/// With no act (the page loading, the default walk, a request without actions) every next part
/// is held, and held for good once the page's policy is gone.
#[tokio::test(start_paused = true)]
async fn with_no_act_every_next_part_is_held_for_good() {
    let judge = crate::judge::judges::base();
    for policy in both(&judge) {
        let first = part(&policy, "1", FIRST, "{\"after\":\"t3_second002\"}").await;
        assert_eq!(first, Decision::Send, "{policy:?}");
        let Decision::Hold(held) = part(&policy, "2", NEXT, "{}").await else {
            panic!("not held: {policy:?}");
        };
        drop(policy);
        assert!(!held.released().await, "no act can come");
    }
}

#[tokio::test]
async fn an_address_that_does_not_parse_is_refused() {
    let judge = tracker_judge();
    let policy = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    assert_eq!(
        policy
            .decide(asked("1", "http://[::1", RequestKind::Script), None, None)
            .await,
        Decision::Refuse(Refused::Unparsable)
    );
    assert!(policy.records().sent.is_empty());
}

#[tokio::test]
async fn the_interception_blocks_what_it_names_but_the_document_data_and_images() {
    let judge = tracker_judge();
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let to = "https://tracker.example/t";
    assert_eq!(
        policy
            .decide(asked("1", to, RequestKind::Script), None, None)
            .await,
        Decision::Refuse(Refused::Blocked)
    );
    assert_eq!(
        policy
            .decide(asked("2", to, RequestKind::Ping), None, None)
            .await,
        Decision::Refuse(Refused::Blocked)
    );
    for kind in [RequestKind::Data, RequestKind::Image, RequestKind::Document] {
        assert_eq!(
            policy.decide(asked("3", to, kind), None, None).await,
            Decision::Send,
            "{kind:?}"
        );
    }
    assert_eq!(
        policy
            .decide(
                asked("4", "https://shop.example/app.js", RequestKind::Script),
                None,
                None
            )
            .await,
        Decision::Send
    );

    // A browser tells a blocked request as sent, then failed.
    let events = futures::stream::iter([
        sent("1", "https://tracker.example/t.js"),
        sent("5", "https://shop.example/app.js"),
        PageEvent::RequestRedirected {
            id: "5".into(),
            status: Some(302),
            headers: HeaderMap::new(),
        },
        sent("5", "https://shop.example/app.2.js"),
    ])
    .boxed();
    let told: Vec<_> = policy.events(events).collect().await;
    assert_eq!(told.len(), 4);
    let now = policy.requests();
    assert_eq!((now.sent, now.blocked), (0, 2));
}

/// A judge whose `media` item names a player's video segments, data requests among them, on any
/// site, leaving its player.
fn segments_judge() -> Judge {
    crate::judge::judges::layered(&[(
        "interception.yaml",
        "block:\n- id: s\n  media: '||video.example/videoplayback$xhr,media'\n  why: segments\n  leaves: '#player'\n",
    )])
}

const SEGMENT: &str = "https://r1.video.example/videoplayback?n=1";

#[tokio::test]
async fn a_data_request_a_media_item_names_fails_as_media_on_both_engines() {
    let judge = segments_judge();
    let page = "https://video.example/watch";
    // A browser's whose step's actions scroll asks of data requests all the same.
    let browser = PagePolicy::browser(
        &judge,
        page,
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    let relay = PagePolicy::relay(&judge, page, crate::engine::equipped::store());
    for policy in [&browser, &relay] {
        assert!(policy.asks().contains(&RequestKind::Data), "{policy:?}");
        for kind in [RequestKind::Data, RequestKind::Media] {
            assert_eq!(
                policy.decide(asked("1", SEGMENT, kind), None, None).await,
                Decision::Refuse(Refused::Media),
                "{kind:?}"
            );
        }
        // A data request it does not name is sent; the page's own document never fails.
        assert_eq!(
            policy
                .decide(
                    asked("2", "https://video.example/api/comments", RequestKind::Data),
                    None,
                    None
                )
                .await,
            Decision::Send
        );
        assert_eq!(
            policy
                .decide(asked("3", SEGMENT, RequestKind::Document), None, None)
                .await,
            Decision::Send
        );
        assert_eq!(policy.requests().blocked, 2, "counted blocked");
    }
}

#[tokio::test]
async fn what_a_request_refused_leaves_is_told_among_the_pages_events() {
    let judge = crate::judge::judges::layered(&[(
        "interception.yaml",
        "block:
- id: s
  media: '||video.example/videoplayback$xhr,media'
  why: segments
  leaves: '#player'
- id: p
  rule: '||video.example/s/player/$script'
  why: a player
  leaves: '#player.skeleton'
- id: t
  rule: '||tracker.example^$script'
  why: a tracker
",
    )]);
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://video.example/watch",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, page) = mpsc::unbounded_channel();
    let mut page = Some(page);
    let page: PageEvents =
        futures::stream::poll_fn(move |cx| page.as_mut().unwrap().poll_recv(cx)).boxed();
    let mut events = policy.events(page);
    let decide = |id, url, kind| policy.decide(asked(id, url, kind), None, None);
    assert_eq!(
        decide("1", SEGMENT, RequestKind::Data).await,
        Decision::Refuse(Refused::Media)
    );
    assert_eq!(
        decide(
            "2",
            "https://video.example/s/player/a1/base.js",
            RequestKind::Script
        )
        .await,
        Decision::Refuse(Refused::Blocked)
    );
    // Blocked by an item that says nothing of what it leaves: nothing told; nor of a request sent.
    assert_eq!(
        decide("3", "https://tracker.example/t.js", RequestKind::Script).await,
        Decision::Refuse(Refused::Blocked)
    );
    assert_eq!(
        decide("4", "https://video.example/app.js", RequestKind::Script).await,
        Decision::Send
    );
    for selector in ["#player", "#player.skeleton"] {
        assert!(
            matches!(
                events.next().await,
                Some(PageEvent::LeftBehind { selector: told }) if told == selector
            ),
            "{selector}"
        );
    }
    assert!(events.next().now_or_never().is_none(), "nothing more told");
    assert_eq!(policy.requests().blocked, 3);
    drop(tell);
    assert!(events.next().await.is_none());
}

#[tokio::test]
async fn a_renderer_gets_no_media_and_no_vendors_request() {
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  hosts: ['vendor.example']\n",
    )]);
    let relay = PagePolicy::relay(
        &judge,
        "https://shop.example/p",
        crate::engine::equipped::store(),
    );
    for kind in [RequestKind::Image, RequestKind::Font, RequestKind::Socket] {
        assert_eq!(
            relay
                .decide(asked("1", "https://shop.example/a", kind), None, None)
                .await,
            Decision::Refuse(Refused::Unread),
            "{kind:?}"
        );
    }
    let vendors = "https://vendor.example/s.js";
    assert_eq!(
        relay
            .decide(asked("2", vendors, RequestKind::Script), None, None)
            .await,
        Decision::Refuse(Refused::Vendor)
    );
    assert_eq!(relay.requests().vendor_requests, 1);
    // A browser sends a vendor's request, and leaves out only what its step does.
    let unpictured = crate::engine::drive::Load::of(
        nr_shared::model::Delivers::Page,
        nr_shared::model::Loads::Whole,
    )
    .left_out(false);
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        unpictured,
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    assert_eq!(
        browser
            .decide(asked("3", vendors, RequestKind::Script), None, None)
            .await,
        Decision::Send
    );
    assert_eq!(
        browser
            .decide(
                asked("4", "https://shop.example/a.png", RequestKind::Image),
                None,
                None
            )
            .await,
        Decision::Refuse(Refused::Unread)
    );
    // A font goes to a browser's page whether a picture is wanted or not
    // (2026-12-07: the page sees a font left out fail).
    assert_eq!(
        browser
            .decide(
                asked("6", "https://shop.example/a.woff2", RequestKind::Font),
                None,
                None
            )
            .await,
        Decision::Send
    );
    assert_eq!(
        browser
            .decide(
                asked("5", "https://shop.example/a", RequestKind::Style),
                None,
                None
            )
            .await,
        Decision::Send
    );
}

#[tokio::test]
async fn a_renderer_sends_no_prefetch_but_a_document() {
    let judge = crate::judge::judges::base();
    let relay = PagePolicy::relay(
        &judge,
        "https://shop.example/p",
        crate::engine::equipped::store(),
    );
    let mut prefetch = HeaderMap::new();
    prefetch.insert("sec-purpose", "prefetch".parse().unwrap());
    let next = "https://shop.example/next";
    assert_eq!(
        relay
            .decide(asked("1", next, RequestKind::Prefetch), None, None)
            .await,
        Decision::Refuse(Refused::Unread)
    );
    // A document asked ahead is where the page goes: sent; so is a data request.
    let document = Asked {
        headers: &prefetch,
        main_frame: false,
        ..asked("2", next, relay.kind(RequestKind::Document, &prefetch))
    };
    assert_eq!(relay.decide(document, None, None).await, Decision::Send);
    assert_eq!(
        relay
            .decide(asked("3", next, RequestKind::Data), None, None)
            .await,
        Decision::Send
    );
    // A browser's prefetch goes on.
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    assert_eq!(
        browser
            .decide(asked("4", next, RequestKind::Prefetch), None, None)
            .await,
        Decision::Send
    );
}

/// What a request asks for tells no stream: one whose Accept names event-stream is a data request,
/// sent as any other, on both engines; its reply tells whether it is a stream (2026-12-08: logic
/// fix; the owner picked recognition by the request header, and is asked).
#[tokio::test]
async fn a_request_asking_for_an_event_stream_is_a_data_request() {
    let judge = crate::judge::judges::base();
    let mut accept = HeaderMap::new();
    accept.insert(
        "accept",
        "application/json, text/event-stream".parse().unwrap(),
    );
    let live = "https://shop.example/live/stream";
    for policy in [
        PagePolicy::relay(
            &judge,
            "https://shop.example/p",
            crate::engine::equipped::store(),
        ),
        PagePolicy::browser(
            &judge,
            "https://shop.example/p",
            Vec::new(),
            false,
            crate::engine::equipped::store(),
            Arc::default(),
        ),
    ] {
        let kind = policy.kind(RequestKind::Data, &accept);
        assert_eq!(kind, RequestKind::Data);
        let stream = Asked {
            headers: &accept,
            ..asked("1", live, kind)
        };
        assert_eq!(policy.decide(stream, None, None).await, Decision::Send);
    }
}

#[tokio::test]
async fn a_browser_never_leaves_out_a_vendors_request() {
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  hosts: ['vendor.example']\n",
    )]);
    let unread = vec![RequestKind::Image, RequestKind::Font, RequestKind::Media];
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        unread,
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    for kind in [RequestKind::Image, RequestKind::Font] {
        assert_eq!(
            browser
                .decide(asked("1", "https://vendor.example/c.png", kind), None, None)
                .await,
            Decision::Send,
            "{kind:?}"
        );
        assert_eq!(
            browser
                .decide(asked("2", "https://shop.example/c.png", kind), None, None)
                .await,
            Decision::Refuse(Refused::Unread),
            "{kind:?}"
        );
    }
    assert_eq!(browser.requests().vendor_requests, 0);
}

/// A browser's page sends a vendor's script's posts back to the place it came from, a scrambled
/// path of the site's own, as the vendor's: named, so no activity, and sent as they are. A renderer
/// never runs a vendor's script, and learns no place.
#[tokio::test]
async fn what_a_vendors_script_sends_back_to_its_own_place_is_the_vendors() {
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  scripts: ['\\bsensorMark\\b']\n",
    )]);
    let place = "https://shop.example/v8PzNv/Ctl1/aQ9Ghy";
    let script = || body("(function () { var sensorMark = {}; })()");
    let data = |id: &str, url: &str| PageEvent::RequestSent {
        id: id.into(),
        url: url.into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        listing: crate::judge::Listing::Clear,
    };
    let browser = Arc::new(PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, mut events) = told_through(&browser);
    tell.send(data("1", place)).unwrap();
    assert!(!named(&mut events).await, "no script came from it yet");
    assert_eq!(
        browser
            .decide(asked("2", place, RequestKind::Script), script(), None)
            .await,
        Decision::Send
    );
    tell.send(data("3", place)).unwrap();
    assert!(!named(&mut events).await, "the script on its way sent nothing");
    // Its load ended: its text is read then, and its posts are the vendor's.
    tell.send(PageEvent::RequestEnded {
        id: "2".into(),
        ended: Ended::answered(200),
    })
    .unwrap();
    assert!(matches!(
        events.next().await,
        Some(PageEvent::RequestEnded { .. })
    ));
    tell.send(data("4", place)).unwrap();
    assert!(named(&mut events).await);
    let sensor = posted("4", place, &NONE, b"sensor_data=1");
    assert_eq!(
        browser.decide(sensor, body("{}"), None).await,
        Decision::Send
    );
    tell.send(data("5", "https://shop.example/api/cart"))
        .unwrap();
    assert!(!named(&mut events).await, "the site's own");

    let relay = Arc::new(PagePolicy::relay(
        &judge,
        "https://shop.example/p",
        crate::engine::equipped::store(),
    ));
    let (tell, mut events) = told_through(&relay);
    assert_eq!(
        relay
            .decide(asked("2", place, RequestKind::Script), script(), None)
            .await,
        Decision::Send
    );
    tell.send(data("3", place)).unwrap();
    assert!(!named(&mut events).await);
}

/// The policy hears a page's events as its tool tells them, whatever the page's driver does: a
/// script's text is read as its load ends though no one reads the events yet, while the browser
/// still holds it, and its posts are the vendor's once the browser no longer does (2026-12-08:
/// logic fix; the page committed another document meanwhile).
#[tokio::test]
async fn a_scripts_text_is_read_as_its_load_ends_though_the_driver_reads_nothing() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  scripts: ['\\bsensorMark\\b']\n",
    )]);
    let place = "https://shop.example/v8PzNv/Ctl1/aQ9Ghy";
    // The browser holds the script's body until the page commits another document.
    let held = Arc::new(AtomicBool::new(true));
    let reads = Arc::new(AtomicUsize::new(0));
    let script: Option<ReadBody> = {
        let (held, reads) = (held.clone(), reads.clone());
        Some(Box::new(move || {
            reads.fetch_add(1, Ordering::SeqCst);
            let held = held.load(Ordering::SeqCst);
            Box::pin(async move {
                if held {
                    Ok(Bytes::from_static(b"var sensorMark = {};"))
                } else {
                    Err("No resource with given identifier found".to_string())
                }
            })
        }))
    };
    let browser = Arc::new(PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        crate::engine::equipped::store(),
        Arc::default(),
    ));
    let (tell, mut events) = told_through(&browser);
    assert_eq!(
        browser
            .decide(asked("2", place, RequestKind::Script), script, None)
            .await,
        Decision::Send
    );
    tell.send(PageEvent::RequestEnded {
        id: "2".into(),
        ended: Ended::answered(200),
    })
    .unwrap();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert_eq!(reads.load(Ordering::SeqCst), 1, "read as its load ended");
    // The page commits another document: the body is gone, and its posts are the vendor's.
    held.store(false, Ordering::SeqCst);
    tell.send(PageEvent::RequestSent {
        id: "3".into(),
        url: place.into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        listing: crate::judge::Listing::Clear,
    })
    .unwrap();
    assert!(matches!(
        events.next().await,
        Some(PageEvent::RequestEnded { .. })
    ));
    assert!(named(&mut events).await, "its post");
    assert_eq!(reads.load(Ordering::SeqCst), 1, "read once");
}

/// A page that loads the least (an earn) sends nothing to another site than the document asking
/// for it, but an anti-bot vendor's: its own site's and a sister site's go, and its main document;
/// what it withholds is counted.
#[tokio::test]
async fn a_page_sending_only_its_own_site_refuses_and_counts_another_sites_requests() {
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  hosts: ['vendor.example']\n",
    )]);
    let page = "https://www.amazon.com/dp/1";
    let policy = |own_site_only| {
        PagePolicy::browser(
            &judge,
            page,
            Vec::new(),
            own_site_only,
            crate::engine::equipped::store(),
            Arc::default(),
        )
    };
    let (own_only, every_site) = (policy(true), policy(false));
    // It asks about every kind, any of which may go to another site.
    for kind in RequestKind::VARIANTS {
        assert!(own_only.asks().contains(kind), "{kind:?}");
    }
    let frame = |id, url| Asked {
        main_frame: false,
        ..asked(id, url, RequestKind::Document)
    };
    let other = [
        asked(
            "1",
            "https://www.googletagmanager.com/gtm.js",
            RequestKind::Script,
        ),
        asked("2", "https://fonts.example/f.css", RequestKind::Style),
        asked(
            "3",
            "https://api.tracker.example/collect",
            RequestKind::Data,
        ),
        asked("4", "https://px.tracker.example/p", RequestKind::Ping),
        frame("5", "https://widgets.example/w.html"),
    ];
    for asked in other {
        assert_eq!(
            own_only.decide(asked, None, None).await,
            Decision::Refuse(Refused::OtherSite),
            "{}",
            asked.url
        );
        assert_eq!(
            every_site.decide(asked, None, None).await,
            Decision::Send,
            "{}",
            asked.url
        );
    }
    let sent = [
        // Its anti-bot vendor's, a frame of its own too.
        asked("6", "https://vendor.example/s.js", RequestKind::Script),
        frame("7", "https://captcha.vendor.example/c.html"),
        // Its own site's, and a sister site's by brand.
        asked("8", "https://images.amazon.com/a.css", RequestKind::Style),
        asked("9", "https://m.media-amazon.com/x.js", RequestKind::Script),
        asked("10", "https://www.amazon.com/api", RequestKind::Data),
        // Its main document, wherever it goes.
        asked("11", "https://www.other.example/", RequestKind::Document),
    ];
    for asked in sent {
        assert_eq!(
            own_only.decide(asked, None, None).await,
            Decision::Send,
            "{}",
            asked.url
        );
    }
    // A request a frame's document asks for is judged against that document, by its `Referer`.
    let mut by_frame = HeaderMap::new();
    by_frame.insert(REFERER, "https://widgets.example/w.html".parse().unwrap());
    let from_frame = |url| Asked {
        headers: &by_frame,
        main_frame: false,
        ..asked("12", url, RequestKind::Script)
    };
    assert_eq!(
        own_only
            .decide(from_frame("https://widgets.example/w.js"), None, None)
            .await,
        Decision::Send
    );
    assert_eq!(
        own_only
            .decide(from_frame("https://www.amazon.com/a.js"), None, None)
            .await,
        Decision::Refuse(Refused::OtherSite)
    );
    let counted = own_only.requests();
    assert_eq!((counted.other_site, counted.blocked), (6, 0));
    assert_eq!(every_site.requests().other_site, 0);
    assert!(every_site.requests().other_site_hosts.is_empty());
}

/// A page that loads the least sends a request to a shared hosting domain's host (the base seed's
/// `cloudfront.net`) as its own site's, and notes the hosts of another site's requests it
/// withheld, each once.
#[tokio::test]
async fn a_page_sending_only_its_own_site_sends_shared_hosting_and_notes_the_hosts_it_withheld() {
    let judge = crate::judge::judges::layered(&[]);
    let own_only = PagePolicy::browser(
        &judge,
        "https://www.shop.example/p/1",
        Vec::new(),
        true,
        crate::engine::equipped::store(),
        Arc::default(),
    );
    for asked in [
        asked(
            "1",
            "https://d1234.cloudfront.net/app.js",
            RequestKind::Script,
        ),
        asked("2", "https://cloudfront.net/app.css", RequestKind::Style),
    ] {
        assert_eq!(
            own_only.decide(asked, None, None).await,
            Decision::Send,
            "{}",
            asked.url
        );
    }
    for (id, url) in [
        ("3", "https://px.tracker.example/p.js"),
        ("4", "https://cdn.tracker.example/t.js"),
        ("5", "https://px.tracker.example/q.js"),
        ("6", "https://evilcloudfront.net/a.js"),
    ] {
        assert_eq!(
            own_only
                .decide(asked(id, url, RequestKind::Script), None, None)
                .await,
            Decision::Refuse(Refused::OtherSite),
            "{url}"
        );
    }
    let counted = own_only.requests();
    assert_eq!(counted.other_site, 4);
    assert_eq!(
        counted.other_site_hosts,
        [
            "cdn.tracker.example",
            "evilcloudfront.net",
            "px.tracker.example"
        ]
    );
}

// The resource store's row.

const APP: &str = "https://shop.example/static/app.js";
const APP_BODY: &[u8] = b"console.log(1);";

/// A store over memory, on a clock that moves with tokio's.
fn shared_store() -> (Arc<MemoryResourceHeadStore>, Arc<ResourceStore>) {
    let heads = Arc::new(MemoryResourceHeadStore::default());
    let store = Arc::new(ResourceStore::new(
        heads.clone(),
        Arc::new(MemoryBodies::default()),
        64 << 20,
        Clock::simulated(1_800_000_000_000),
    ));
    (heads, store)
}

type Jar = Arc<Mutex<Vec<(String, String)>>>;

/// How the tool reads the cookies sent with an address: as `jar` holds them when asked.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a cookies' reader, as the request policy takes it"
)]
fn jar_cookies(jar: Jar) -> Option<ReadCookies> {
    Some(Box::new(move || {
        let jar = jar.clone();
        Box::pin(async move { Some(jar.lock().unwrap().clone()) })
    }))
}

fn no_cookies() -> Option<ReadCookies> {
    jar_cookies(Arc::default())
}

fn asked_in<'a>(id: &'a str, url: &'a str, kind: RequestKind, context: &'a str) -> Asked<'a> {
    Asked {
        context,
        ..asked(id, url, kind)
    }
}

fn ended_with(body: Option<&'static [u8]>, cache_control: &str) -> Ended {
    let mut ended = Ended::answered(200);
    ended
        .headers
        .insert("cache-control", cache_control.parse().unwrap());
    ended.body = body.map(Bytes::from_static);
    ended
}

/// The page's events as they come, all told; then what the policy keeps as they ended runs.
async fn tell(policy: &Arc<PagePolicy>, events: Vec<PageEvent>) {
    let _: Vec<_> = policy
        .events(futures::stream::iter(events).boxed())
        .collect()
        .await;
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
}

/// A relay page in `context` asks for [`APP`]: what it decided, and its policy.
async fn relay_asks(
    judge: &Judge,
    store: &Arc<ResourceStore>,
    context: &str,
) -> (Decision, Arc<PagePolicy>) {
    let policy = Arc::new(PagePolicy::relay(
        judge,
        "https://shop.example/p",
        store.clone(),
    ));
    let decision = policy
        .decide(
            asked_in("1", APP, RequestKind::Script, context),
            None,
            no_cookies(),
        )
        .await;
    (decision, policy)
}

fn app_ended() -> PageEvent {
    PageEvent::RequestEnded {
        id: "1".into(),
        ended: ended_with(Some(APP_BODY), "public, max-age=600"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_relay_asks_the_store_of_scripts_and_styles_a_browser_of_fonts_too() {
    let judge = crate::judge::judges::base();
    let (_, store) = shared_store();
    let relay = PagePolicy::relay(&judge, "https://shop.example/p", store.clone());
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        store,
        Arc::default(),
    );
    for kind in [RequestKind::Script, RequestKind::Style] {
        assert!(relay.asks().contains(&kind));
        assert!(browser.asks().contains(&kind));
    }
    assert!(browser.asks().contains(&RequestKind::Font));
    let font = "https://shop.example/f.woff2";
    // A renderer reads no font: refused before the store.
    assert_eq!(
        relay
            .decide(asked("1", font, RequestKind::Font), None, no_cookies())
            .await,
        Decision::Refuse(Refused::Unread)
    );
    assert!(relay.records().sent.is_empty());
    assert_eq!(
        browser
            .decide(asked("2", font, RequestKind::Font), None, no_cookies())
            .await,
        Decision::Send
    );
    assert!(browser.records().sent.contains_key("2"));
}

#[tokio::test(start_paused = true)]
async fn a_body_is_brought_by_two_contexts_then_given_to_a_third() {
    let judge = crate::judge::judges::base();
    let (heads, store) = shared_store();
    for context in ["a", "b"] {
        let (decision, policy) = relay_asks(&judge, &store, context).await;
        assert_eq!(decision, Decision::Send);
        tell(&policy, vec![sent("1", APP), app_ended()]).await;
        assert_eq!(policy.requests().offered, 1);
    }
    let head = heads.head(&entry_key(None, APP)).await.unwrap().unwrap();
    assert_eq!(head.brought_by, ["a", "b"]);

    let (decision, policy) = relay_asks(&judge, &store, "c").await;
    let Decision::Serve(served) = decision else {
        panic!("given from the store: {decision:?}");
    };
    assert_eq!(&served.body[..], APP_BODY);
    // Not given yet by the tool (one it could not give never is): not counted.
    assert_eq!(policy.requests().from_store, 0);
    // Given, and told as sent and ended, it is counted as given, not as sent.
    policy.given(&served);
    tell(&policy, vec![sent("1", APP), app_ended()]).await;
    let counts = policy.requests();
    assert_eq!((counts.sent, counts.from_store), (0, 1));
    assert_eq!(counts.from_store_bytes, APP_BODY.len() as u64);
    assert_eq!(counts.offered, 0);
}

#[tokio::test(start_paused = true)]
async fn a_context_that_brought_it_already_only_sends() {
    let judge = crate::judge::judges::base();
    let (_, store) = shared_store();
    let (_, policy) = relay_asks(&judge, &store, "a").await;
    tell(&policy, vec![app_ended()]).await;
    let (decision, again) = relay_asks(&judge, &store, "a").await;
    assert_eq!(decision, Decision::Send);
    assert!(again.records().sent.is_empty());
    // A tool that cannot tell the cookies is not asked of the store.
    let other = PagePolicy::relay(&judge, "https://shop.example/p", store);
    assert_eq!(
        other
            .decide(asked_in("1", APP, RequestKind::Script, "b"), None, None)
            .await,
        Decision::Send
    );
    assert!(other.records().sent.is_empty());
}

// A style sheet the page's current document already loaded.

const SHEET: &str = "https://shop.example/shadow.css";

fn sheet_sent(id: &str) -> PageEvent {
    PageEvent::RequestSent {
        id: id.into(),
        url: SHEET.into(),
        kind: RequestKind::Style,
        headers: HeaderMap::new(),
        document: None,
        listing: crate::judge::Listing::Clear,
    }
}

fn sheet_ended(id: &str, ended: Ended) -> PageEvent {
    PageEvent::RequestEnded {
        id: id.into(),
        ended,
    }
}

/// How the relay tells a load of [`SHEET`] ended: its reply as it came, a cookie set, its body
/// decoded in hand.
fn sheet_came() -> Ended {
    let mut ended = Ended::answered(200);
    ended
        .headers
        .insert("content-type", "text/css".parse().unwrap());
    ended
        .headers
        .insert("content-encoding", "br".parse().unwrap());
    ended
        .headers
        .insert("set-cookie", "exp=1; Path=/".parse().unwrap());
    ended.body = Some(Bytes::from_static(b"p{}"));
    ended
}

/// What `policy` decides of the page's request `id` for [`SHEET`], `method` asked of `kind`, the
/// store not asked (no cookies told).
async fn sheet_asked(policy: &PagePolicy, id: &str, method: &str, kind: RequestKind) -> Decision {
    let asked = Asked {
        method,
        ..asked(id, SHEET, kind)
    };
    policy.decide(asked, None, None).await
}

#[tokio::test(start_paused = true)]
async fn a_sheet_the_document_loaded_is_given_again_until_another_commits() {
    let judge = crate::judge::judges::base();
    let (_, store) = shared_store();
    let policy = Arc::new(PagePolicy::relay(&judge, "https://shop.example/p", store));
    assert_eq!(
        sheet_asked(&policy, "1", "GET", RequestKind::Style).await,
        Decision::Send
    );
    tell(
        &policy,
        vec![sheet_sent("1"), sheet_ended("1", sheet_came())],
    )
    .await;

    let Decision::Serve(served) = sheet_asked(&policy, "2", "GET", RequestKind::Style).await else {
        panic!("given again");
    };
    assert_eq!(&served.body[..], b"p{}");
    assert_eq!(served.headers["content-type"], "text/css");
    // The load that brought it set its cookies, and its body is decoded.
    assert!(!served.headers.contains_key("set-cookie"));
    assert!(!served.headers.contains_key("content-encoding"));
    // Given, and told as sent and ended at once, it is counted as the store's are, not as sent.
    policy.given(&served);
    let given = Ended {
        headers: served.headers.clone(),
        body: Some(served.body.clone()),
        ..Ended::answered(200)
    };
    tell(&policy, vec![sheet_sent("2"), sheet_ended("2", given)]).await;
    let counts = policy.requests();
    assert_eq!(
        (
            counts.sent,
            counts.from_store,
            counts.from_memory,
            counts.from_memory_bytes
        ),
        (1, 0, 1, 3),
        "counted as given from memory, not the store's"
    );
    // A style sheet's GET alone.
    assert_eq!(
        sheet_asked(&policy, "3", "POST", RequestKind::Style).await,
        Decision::Send
    );
    assert_eq!(
        sheet_asked(&policy, "4", "GET", RequestKind::Script).await,
        Decision::Send
    );
    assert!(matches!(
        sheet_asked(&policy, "5", "GET", RequestKind::Style).await,
        Decision::Serve(_)
    ));

    // Another document begins anew: its load of the sheet is sent.
    tell(
        &policy,
        vec![PageEvent::Committed {
            url: "https://shop.example/q".into(),
            error_page: false,
        }],
    )
    .await;
    assert_eq!(
        sheet_asked(&policy, "6", "GET", RequestKind::Style).await,
        Decision::Send
    );
}

#[tokio::test(start_paused = true)]
async fn a_sheet_whose_load_failed_or_whose_body_a_browser_holds_is_sent_again() {
    let judge = crate::judge::judges::base();
    let not_found = Ended {
        body: Some(Bytes::from_static(b"not found")),
        ..Ended::answered(404)
    };
    for ended in [not_found, Ended::failed(false)] {
        let (_, store) = shared_store();
        let policy = Arc::new(PagePolicy::relay(&judge, "https://shop.example/p", store));
        tell(&policy, vec![sheet_sent("1"), sheet_ended("1", ended)]).await;
        assert_eq!(
            sheet_asked(&policy, "2", "GET", RequestKind::Style).await,
            Decision::Send
        );
    }
    // A browser tells no body as a request ends: it holds it, and gives a sheet its page asks for
    // again from its memory cache.
    let (_, store) = shared_store();
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        store,
        Arc::default(),
    ));
    let held = Ended {
        body: None,
        ..sheet_came()
    };
    tell(&policy, vec![sheet_sent("1"), sheet_ended("1", held)]).await;
    assert_eq!(
        sheet_asked(&policy, "2", "GET", RequestKind::Style).await,
        Decision::Send
    );
}

#[tokio::test(start_paused = true)]
async fn a_vendors_unread_or_blocked_request_never_reaches_the_store() {
    let judge = crate::judge::judges::layered(&[
        (
            "interception.yaml",
            "block:\n- id: t\n  rule: '||tracker.example^$script'\n  why: a tracker\n",
        ),
        ("vendors.yaml", "- id: v\n  hosts: ['vendor.example']\n"),
    ]);
    let (_, store) = shared_store();
    let relay = PagePolicy::relay(&judge, "https://shop.example/p", store.clone());
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        vec![RequestKind::Style],
        false,
        store,
        Arc::default(),
    );
    let script = RequestKind::Script;
    let vendors = "https://vendor.example/v.js";
    assert_eq!(
        relay
            .decide(asked("1", vendors, script), None, no_cookies())
            .await,
        Decision::Refuse(Refused::Vendor)
    );
    assert_eq!(
        browser
            .decide(asked("1", vendors, script), None, no_cookies())
            .await,
        Decision::Send
    );
    assert_eq!(
        browser
            .decide(
                asked("2", "https://tracker.example/t.js", script),
                None,
                no_cookies()
            )
            .await,
        Decision::Refuse(Refused::Blocked)
    );
    assert_eq!(
        browser
            .decide(
                asked("3", "https://shop.example/s.css", RequestKind::Style),
                None,
                no_cookies()
            )
            .await,
        Decision::Refuse(Refused::Unread)
    );
    assert!(relay.records().sent.is_empty());
    assert!(browser.records().sent.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_a_page_script_added_a_header_to_is_not_shared() {
    let judge = crate::judge::judges::base();
    let (_, store) = shared_store();
    let relay = PagePolicy::relay(&judge, "https://shop.example/p", store);
    let mut headers = HeaderMap::new();
    headers.insert("x-requested-with", "XMLHttpRequest".parse().unwrap());
    let asked = Asked {
        headers: &headers,
        ..asked("1", APP, RequestKind::Script)
    };
    assert_eq!(
        relay.decide(asked, None, no_cookies()).await,
        Decision::Send
    );
    assert!(relay.records().sent.is_empty());
}

/// A browser page in context `a` asks for [`APP`].
async fn browser_keeps(
    judge: &Judge,
    body: Result<&'static [u8], &'static str>,
    before: Vec<PageEvent>,
    change_to: Option<Vec<(String, String)>>,
) -> bool {
    let (heads, store) = shared_store();
    let policy = Arc::new(PagePolicy::browser(
        judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        store,
        Arc::default(),
    ));
    let read: Option<ReadBody> = Some(Box::new(move || {
        Box::pin(async move { body.map(Bytes::from_static).map_err(str::to_string) })
    }));
    let jar: Jar = Arc::default();
    let decision = policy
        .decide(
            asked_in("1", APP, RequestKind::Script, "a"),
            read,
            jar_cookies(jar.clone()),
        )
        .await;
    assert_eq!(decision, Decision::Send);
    if let Some(cookies) = change_to {
        *jar.lock().unwrap() = cookies;
    }
    let mut events = before;
    events.push(PageEvent::RequestEnded {
        id: "1".into(),
        ended: ended_with(None, "public, max-age=600"),
    });
    tell(&policy, events).await;
    heads.head(&entry_key(None, APP)).await.unwrap().is_some()
}

#[tokio::test(start_paused = true)]
async fn a_browsers_reply_is_kept_unless_redirected_cookies_changed_too_large_or_a_vendors() {
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  scripts: ['\\bGuardTag\\b']\n",
    )]);
    assert!(browser_keeps(&judge, Ok(APP_BODY), Vec::new(), None).await);
    assert!(
        !browser_keeps(
            &judge,
            Err("the browser no longer holds it"),
            Vec::new(),
            None
        )
        .await,
        "a body not read keeps nothing"
    );

    let redirected = PageEvent::RequestRedirected {
        id: "1".into(),
        status: Some(302),
        headers: HeaderMap::new(),
    };
    assert!(!browser_keeps(&judge, Ok(APP_BODY), vec![redirected], None).await);

    let set = Some(vec![("s".to_string(), "1".to_string())]);
    assert!(!browser_keeps(&judge, Ok(APP_BODY), Vec::new(), set).await);

    let most = rules::MOST_BODY_BYTES;
    let large: &'static [u8] = Box::leak(vec![b'a'; most + 1].into_boxed_slice());
    assert!(!browser_keeps(&judge, Ok(large), Vec::new(), None).await);

    assert!(!browser_keeps(&judge, Ok(b"var GuardTag = 1;"), Vec::new(), None).await);
}

#[tokio::test(start_paused = true)]
async fn a_redirect_told_before_its_next_hop_is_asked_keeps_nothing_either() {
    let judge = crate::judge::judges::base();
    let (_, store) = shared_store();
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        Vec::new(),
        false,
        store,
        Arc::default(),
    ));
    tell(
        &policy,
        vec![PageEvent::RequestRedirected {
            id: "1".into(),
            status: Some(302),
            headers: HeaderMap::new(),
        }],
    )
    .await;
    let read: Option<ReadBody> = Some(Box::new(|| {
        Box::pin(async { Ok(Bytes::from_static(APP_BODY)) })
    }));
    let decision = policy
        .decide(
            asked_in("1", APP, RequestKind::Script, "a"),
            read,
            no_cookies(),
        )
        .await;
    assert_eq!(decision, Decision::Send);
    assert!(policy.records().sent.is_empty());
}
