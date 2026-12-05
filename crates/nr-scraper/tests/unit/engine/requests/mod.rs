use std::sync::{Arc, Mutex};

use futures::FutureExt;
use http::HeaderMap;
use nr_shared::resources::{ResourceHeadStore, entry_key};
use nr_shared::time::Clock;
use nr_testing::resources::MemoryResourceHeadStore;

use super::resources::MemoryBodies;
use super::*;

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
        named: false,
    }
}

#[test]
fn a_page_laid_out_holds_next_parts_unless_its_request_scrolls() {
    let scrolls = [Action::Wait { ms: 100 }, Action::Scroll { screens: None }];
    assert!(holds_next_parts(true, &[]));
    assert!(holds_next_parts(true, &[Action::Wait { ms: 100 }]));
    assert!(!holds_next_parts(true, &scrolls));
    // A page that lays nothing out holds them whatever the actions.
    assert!(holds_next_parts(false, &[]));
    assert!(holds_next_parts(false, &scrolls));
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
        Some(PageEvent::RequestSent { named, .. }) => named,
        other => panic!("not a request sent: {other:?}"),
    }
}

#[tokio::test]
async fn a_request_sent_is_told_named_as_it_is_decided() {
    // A list's rules block only another site's requests, but name the page's own too.
    let judge = crate::judge::judges::base();
    judge.replace_block_lists(crate::judge::BlockLists::compile(&[(
        "https://lists.example/privacy.txt".to_string(),
        "||w3-reporting.example.com^\n/svc/app/perfMetrics\n".to_string(),
    )]));
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://www.example.com/r/a/comments/1",
        &[],
        Vec::new(),
        None,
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
            named: false,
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
    judge.replace_block_lists(crate::judge::BlockLists::compile(&[(
        "https://lists.example/ads.txt".to_string(),
        "||ads.example.net^$third-party\n".to_string(),
    )]));
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://ads.example.net/",
        &[],
        Vec::new(),
        None,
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
        &[],
        Vec::new(),
        None,
    ));
    let (tell, mut events) = told_through(&policy);
    // A browser tells a request it paused as sent first.
    tell.send(sent("1", "https://a.example/api")).unwrap();
    events.next().await;
    policy.body_unread();
    let requests = policy.requests();
    assert_eq!((requests.sent, requests.body_unread), (0, 1));
}

#[tokio::test]
async fn a_next_part_is_held_and_told_until_a_new_document() {
    const FIRST: &str = "https://a.example/svc/more/?after=t3_first0001";
    const NEXT: &str = "https://a.example/svc/more/?after=t3_second002";
    let judge = crate::judge::judges::base();
    let policy = Arc::new(PagePolicy::browser(
        &judge,
        "https://a.example/",
        &[],
        Vec::new(),
        None,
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
    assert_eq!(
        policy
            .decide(asked("2", NEXT, data), body("{}"), None)
            .await,
        Decision::Hold
    );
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
        &[],
        Vec::new(),
        None,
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
    assert_eq!(
        policy
            .decide(
                post("2", "{\"continuation\":\"from-the-first-part-2\"}"),
                body("{}"),
                None
            )
            .await,
        Decision::Hold
    );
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
            &[],
            Vec::new(),
            None,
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
        assert_eq!(
            browser
                .decide(posted("2", NEXT, &headers, &next), body("{}"), None)
                .await,
            Decision::Hold,
            "{coding}"
        );

        let relay = PagePolicy::relay(&judge, "https://www.youtube.example/", &[], false, None);
        assert_eq!(
            relay
                .decide(posted("1", NEXT, &headers, &first), None, None)
                .await,
            Decision::Send,
            "{coding}"
        );
        relay.served(
            "POST",
            &Url::parse(NEXT).unwrap(),
            RequestKind::Data,
            &headers,
            Some(&first),
            &Bytes::from_static(b"{\"token\":\"from-the-first-part-2\"}"),
        );
        assert_eq!(
            relay
                .decide(posted("2", NEXT, &headers, &next), None, None)
                .await,
            Decision::Hold,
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
        &[],
        Vec::new(),
        None,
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

/// A renderer that lays nothing out holds a list's next part though the step's actions scroll.
#[tokio::test]
async fn a_light_page_holds_a_next_part_though_its_actions_scroll() {
    const FIRST: &str = "https://a.example/svc/more/?after=t3_first0001";
    const NEXT: &str = "https://a.example/svc/more/?after=t3_second002";
    let judge = crate::judge::judges::base();
    let policy = PagePolicy::relay(
        &judge,
        "https://a.example/",
        &[Action::Scroll { screens: None }],
        false,
        None,
    );
    assert!(policy.asks().contains(&RequestKind::Data));
    policy.served(
        "GET",
        &Url::parse(FIRST).unwrap(),
        RequestKind::Data,
        &NONE,
        None,
        &Bytes::from_static(b"{\"after\":\"t3_second002\"}"),
    );
    assert_eq!(
        policy
            .decide(asked("2", NEXT, RequestKind::Data), None, None)
            .await,
        Decision::Hold
    );
}

/// A browser's page whose step's actions scroll holds no list's next part.
#[tokio::test]
async fn a_browser_page_whose_actions_scroll_holds_nothing() {
    const FIRST: &str = "https://a.example/svc/more/?after=t3_first0001";
    const NEXT: &str = "https://a.example/svc/more/?after=t3_second002";
    let judge = crate::judge::judges::base();
    let policy = PagePolicy::browser(
        &judge,
        "https://a.example/",
        &[Action::Scroll { screens: None }],
        Vec::new(),
        None,
    );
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
    assert_eq!(
        policy
            .decide(asked("2", NEXT, data), body("{}"), None)
            .await,
        Decision::Send
    );
}

#[tokio::test]
async fn an_address_that_does_not_parse_is_refused() {
    let judge = tracker_judge();
    let policy = PagePolicy::browser(&judge, "https://shop.example/p", &[], Vec::new(), None);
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
        &[Action::Scroll { screens: None }],
        Vec::new(),
        None,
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
        &[Action::Scroll { screens: None }],
        Vec::new(),
        None,
    );
    let relay = PagePolicy::relay(&judge, page, &[], false, None);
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
        &[],
        Vec::new(),
        None,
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
    let relay = PagePolicy::relay(&judge, "https://shop.example/p", &[], false, None);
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
    let browser = PagePolicy::browser(&judge, "https://shop.example/p", &[], unpictured, None);
    assert_eq!(
        browser
            .decide(asked("3", vendors, RequestKind::Script), None, None)
            .await,
        Decision::Send
    );
    assert_eq!(
        browser
            .decide(
                asked("4", "https://shop.example/a", RequestKind::Font),
                None,
                None
            )
            .await,
        Decision::Refuse(Refused::Unread)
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
    let relay = PagePolicy::relay(&judge, "https://shop.example/p", &[], false, None);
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
    let browser = PagePolicy::browser(&judge, "https://shop.example/p", &[], Vec::new(), None);
    assert_eq!(
        browser
            .decide(asked("4", next, RequestKind::Prefetch), None, None)
            .await,
        Decision::Send
    );
}

#[tokio::test]
async fn a_browser_never_leaves_out_a_vendors_request() {
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: v\n  hosts: ['vendor.example']\n",
    )]);
    let unread = vec![RequestKind::Image, RequestKind::Font, RequestKind::Media];
    let browser = PagePolicy::browser(&judge, "https://shop.example/p", &[], unread, None);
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
        &[],
        false,
        Some(store.clone()),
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
    let relay = PagePolicy::relay(
        &judge,
        "https://shop.example/p",
        &[],
        false,
        Some(store.clone()),
    );
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        &[],
        Vec::new(),
        Some(store),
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
    let other = PagePolicy::relay(&judge, "https://shop.example/p", &[], false, Some(store));
    assert_eq!(
        other
            .decide(asked_in("1", APP, RequestKind::Script, "b"), None, None)
            .await,
        Decision::Send
    );
    assert!(other.records().sent.is_empty());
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
    let relay = PagePolicy::relay(
        &judge,
        "https://shop.example/p",
        &[],
        false,
        Some(store.clone()),
    );
    let browser = PagePolicy::browser(
        &judge,
        "https://shop.example/p",
        &[],
        vec![RequestKind::Style],
        Some(store),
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
    let relay = PagePolicy::relay(&judge, "https://shop.example/p", &[], false, Some(store));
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
        &[],
        Vec::new(),
        Some(store),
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
        &[],
        Vec::new(),
        Some(store),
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
