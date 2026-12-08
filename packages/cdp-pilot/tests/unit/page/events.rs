use std::sync::Arc;

use super::*;

#[test]
fn every_resource_type_goes_both_ways() {
    use network::ResourceType as R;
    for kind in [
        R::Document,
        R::Stylesheet,
        R::Image,
        R::Media,
        R::Font,
        R::Script,
        R::TextTrack,
        R::Xhr,
        R::Fetch,
        R::Prefetch,
        R::EventSource,
        R::WebSocket,
        R::Manifest,
        R::SignedExchange,
        R::Ping,
        R::CspViolationReport,
        R::Preflight,
        R::FedCm,
        R::Other,
    ] {
        assert_eq!(ResourceType::from_cdp(&kind).cdp(), kind);
    }
}

#[test]
fn a_request_ends_with_the_reply_told_for_it_and_none_when_none_was_told() {
    let mut replies = Replies::default();
    let mut headers = HeaderMap::new();
    headers.insert("content-type", "text/html".parse().unwrap());
    replies.received("1".into(), Some(304), headers.clone());
    assert_eq!(replies.ended("1"), (Some(304), headers));
    // Told once: ended again, nothing is left of it.
    assert_eq!(replies.ended("1"), (None, HeaderMap::new()));
    // A request the browser told no reply for has no status.
    assert_eq!(replies.ended("2"), (None, HeaderMap::new()));
}

#[test]
fn a_status_that_is_no_http_status_is_none() {
    assert_eq!(status_of(200), Some(200));
    assert_eq!(status_of(-1), None);
    assert_eq!(status_of(70_000), None);
}

/// What the browser tells a test's [`Events`], each kind of event on its own channel.
struct Told {
    navigated: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    sent: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    received: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    data: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    finished: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    failed: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    elsewhere_received: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    elsewhere_data: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    elsewhere_finished: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    elsewhere_failed: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    detached: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    attached: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    changed: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    destroyed: mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
    /// The other kinds' channels, kept open.
    _others: Vec<mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>>,
}

const MAIN: &str = "MAIN";

fn told() -> (Told, Events) {
    fn channel<T: chromey::cdp::IntoEventKind>() -> (
        mpsc::UnboundedSender<Arc<dyn chromey::cdp::Event>>,
        EventStream<T>,
    ) {
        let (tell, told) = mpsc::unbounded_channel();
        (tell, EventStream::new(told))
    }
    let (started_tell, started) = channel();
    let (requested_tell, requested) = channel();
    let (navigated_tell, navigated) = channel();
    let (sent_tell, sent) = channel();
    let (received_tell, received) = channel();
    let (data_tell, data) = channel();
    let (finished_tell, finished) = channel();
    let (failed_tell, failed) = channel();
    let (elsewhere_received_tell, elsewhere_received) = channel();
    let (elsewhere_data_tell, elsewhere_data) = channel();
    let (elsewhere_finished_tell, elsewhere_finished) = channel();
    let (elsewhere_failed_tell, elsewhere_failed) = channel();
    let (parsed_tell, parsed) = channel();
    let (loaded_tell, loaded) = channel();
    let (stopped_tell, stopped) = channel();
    let (detached_tell, detached) = channel();
    let (attached_tell, attached) = channel();
    let (changed_tell, changed) = channel();
    let (destroyed_tell, destroyed) = channel();
    let told = Told {
        navigated: navigated_tell,
        sent: sent_tell,
        received: received_tell,
        data: data_tell,
        finished: finished_tell,
        failed: failed_tell,
        elsewhere_received: elsewhere_received_tell,
        elsewhere_data: elsewhere_data_tell,
        elsewhere_finished: elsewhere_finished_tell,
        elsewhere_failed: elsewhere_failed_tell,
        detached: detached_tell,
        attached: attached_tell,
        changed: changed_tell,
        destroyed: destroyed_tell,
        _others: vec![
            started_tell,
            requested_tell,
            parsed_tell,
            loaded_tell,
            stopped_tell,
        ],
    };
    let events = Events {
        main: FrameId::new(MAIN),
        started,
        requested,
        navigated,
        sent,
        received,
        data,
        finished,
        failed,
        elsewhere_received,
        elsewhere_data,
        elsewhere_finished,
        elsewhere_failed,
        parsed,
        loaded,
        stopped,
        detached,
        attached,
        changed,
        destroyed,
        cross_site: HashMap::new(),
        replies: Replies::default(),
        documents: HashMap::new(),
        asked: HashSet::new(),
        queued: VecDeque::new(),
    };
    (told, events)
}

fn sent(id: &str, url: &str, frame: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventRequestWillBeSent = serde_json::from_value(serde_json::json!({
        "requestId": id, "loaderId": id, "documentURL": url,
        "request": {
            "url": url, "method": "GET", "headers": {},
            "initialPriority": "VeryHigh", "referrerPolicy": "strict-origin-when-cross-origin"
        },
        "timestamp": 1.0, "wallTime": 1.0, "initiator": { "type": "other" },
        "redirectHasExtraInfo": false, "type": "Document", "frameId": frame
    }))
    .unwrap();
    Arc::new(event)
}

fn received(id: &str, url: &str, frame: &str, status: u16) -> Arc<dyn chromey::cdp::Event> {
    let event: EventResponseReceived = serde_json::from_value(serde_json::json!({
        "requestId": id, "loaderId": id, "timestamp": 1.0, "type": "Document",
        "response": {
            "url": url, "status": status, "statusText": "", "headers": {},
            "mimeType": "text/html", "charset": "utf-8", "connectionReused": false,
            "connectionId": 1.0, "encodedDataLength": 0.0, "securityState": "secure"
        },
        "hasExtraInfo": false, "frameId": frame
    }))
    .unwrap();
    Arc::new(event)
}

fn data(id: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventDataReceived = serde_json::from_value(serde_json::json!({
        "requestId": id, "timestamp": 1.5, "dataLength": 120, "encodedDataLength": 120
    }))
    .unwrap();
    Arc::new(event)
}

fn finished(id: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventLoadingFinished = serde_json::from_value(serde_json::json!({
        "requestId": id, "timestamp": 2.0, "encodedDataLength": 5339.0
    }))
    .unwrap();
    Arc::new(event)
}

fn failed(id: &str, error: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventLoadingFailed = serde_json::from_value(serde_json::json!({
        "requestId": id, "timestamp": 2.0, "type": "Document", "errorText": error
    }))
    .unwrap();
    Arc::new(event)
}

fn error_page(url: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventFrameNavigated = serde_json::from_value(serde_json::json!({
        "frame": {
            "id": MAIN, "loaderId": "E", "url": "chrome-error://chromewebdata/",
            "unreachableUrl": url, "domainAndRegistry": "",
            "securityOrigin": "://", "mimeType": "text/html",
            "secureContextType": "InsecureScheme", "crossOriginIsolatedContextType": "NotIsolated",
            "gatedAPIFeatures": []
        },
        "type": "Navigation"
    }))
    .unwrap();
    Arc::new(event)
}

/// Every event told by now, in order.
fn now_told(events: &mut Events) -> Vec<PageEvent> {
    let mut told = Vec::new();
    let waker = futures::task::noop_waker();
    let mut cx = Context::from_waker(&waker);
    while let Poll::Ready(Some(event)) = events.next_ready(&mut cx) {
        told.push(event);
    }
    told
}

#[test]
fn an_error_page_is_told_after_the_failure_of_the_document_it_stands_for() {
    let (tell, mut events) = told();
    let next = "https://a.example/next";
    tell.sent.send(sent("1", next, MAIN)).unwrap();
    // A frame's document, and the main frame's one that got a reply.
    tell.sent
        .send(sent("2", "https://frame.example/", "CHILD"))
        .unwrap();
    tell.sent
        .send(sent("3", "https://a.example/", MAIN))
        .unwrap();
    tell.received
        .send(received("3", "https://a.example/", MAIN, 200))
        .unwrap();
    assert_eq!(now_told(&mut events).len(), 3);
    tell.failed.send(failed("2", "net::ERR_ABORTED")).unwrap();
    tell.failed
        .send(failed("3", "net::ERR_CONNECTION_RESET"))
        .unwrap();
    // The error page's commit, handed over with the failure it stands for.
    tell.navigated.send(error_page(next)).unwrap();
    tell.failed
        .send(failed("1", "net::ERR_CONNECTION_CLOSED"))
        .unwrap();
    let ended = |id: &str, error: &str| PageEvent::RequestEnded {
        id: id.into(),
        status: None,
        headers: HeaderMap::new(),
        error: Some(error.into()),
    };
    assert_eq!(
        now_told(&mut events),
        [
            ended("2", "net::ERR_ABORTED"),
            ended("3", "net::ERR_CONNECTION_RESET"),
            // The main frame's document that got a reply: told with it.
            PageEvent::DocumentFailed {
                url: "https://a.example/".into(),
                status: Some(200),
                error: "net::ERR_CONNECTION_RESET".into(),
                bodyless: None,
            },
            ended("1", "net::ERR_CONNECTION_CLOSED"),
            PageEvent::DocumentFailed {
                url: next.into(),
                status: None,
                error: "net::ERR_CONNECTION_CLOSED".into(),
                bodyless: None,
            },
            PageEvent::Committed {
                url: "chrome-error://chromewebdata/".into(),
                error_page: true,
            },
        ]
    );
}

/// A site's error status with no body.
#[test]
fn a_document_failed_after_its_reply_is_told_with_the_replys_status() {
    let (tell, mut events) = told();
    let url = "https://a.example/next";
    tell.sent.send(sent("1", url, MAIN)).unwrap();
    tell.received.send(received("1", url, MAIN, 403)).unwrap();
    assert_eq!(now_told(&mut events).len(), 1);
    // The failure, handed over with the error page's commit.
    tell.navigated.send(error_page(url)).unwrap();
    tell.failed
        .send(failed("1", "net::ERR_HTTP_RESPONSE_CODE_FAILURE"))
        .unwrap();
    assert_eq!(
        now_told(&mut events),
        [
            PageEvent::RequestEnded {
                id: "1".into(),
                status: None,
                headers: HeaderMap::new(),
                error: Some("net::ERR_HTTP_RESPONSE_CODE_FAILURE".into()),
            },
            PageEvent::DocumentFailed {
                url: url.into(),
                status: Some(403),
                error: "net::ERR_HTTP_RESPONSE_CODE_FAILURE".into(),
                bodyless: Some(HeaderMap::new()),
            },
            PageEvent::Committed {
                url: "chrome-error://chromewebdata/".into(),
                error_page: true,
            },
        ]
    );
}

fn navigated(frame: &str, parent: Option<&str>, url: &str) -> Arc<dyn chromey::cdp::Event> {
    let mut frame = serde_json::json!({
        "id": frame, "loaderId": "L", "url": url, "domainAndRegistry": "",
        "securityOrigin": "://", "mimeType": "text/html",
        "secureContextType": "Secure", "crossOriginIsolatedContextType": "NotIsolated",
        "gatedAPIFeatures": []
    });
    if let Some(parent) = parent {
        frame["parentId"] = parent.into();
    }
    let event: EventFrameNavigated =
        serde_json::from_value(serde_json::json!({ "frame": frame, "type": "Navigation" }))
            .unwrap();
    Arc::new(event)
}

fn detached(frame: &str, reason: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventFrameDetached =
        serde_json::from_value(serde_json::json!({ "frameId": frame, "reason": reason })).unwrap();
    Arc::new(event)
}

fn target(id: &str, kind: &str, url: &str) -> serde_json::Value {
    serde_json::json!({
        "targetId": id, "type": kind, "title": "", "url": url,
        "attached": true, "canAccessOpener": false
    })
}

fn attached(id: &str, kind: &str, url: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventAttachedToTarget = serde_json::from_value(serde_json::json!({
        "sessionId": format!("S-{id}"), "targetInfo": target(id, kind, url),
        "waitingForDebugger": false
    }))
    .unwrap();
    Arc::new(event)
}

fn changed(id: &str, kind: &str, url: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventTargetInfoChanged =
        serde_json::from_value(serde_json::json!({ "targetInfo": target(id, kind, url) })).unwrap();
    Arc::new(event)
}

fn destroyed(id: &str) -> Arc<dyn chromey::cdp::Event> {
    let event: EventTargetDestroyed =
        serde_json::from_value(serde_json::json!({ "targetId": id })).unwrap();
    Arc::new(event)
}

fn at(frame: &str, url: &str) -> PageEvent {
    PageEvent::FrameAt {
        frame: frame.into(),
        url: url.into(),
    }
}

fn gone(frame: &str) -> PageEvent {
    PageEvent::FrameGone {
        frame: frame.into(),
    }
}

#[test]
fn where_a_frames_document_stands_is_told_as_it_goes_on() {
    let (tell, mut events) = told();
    let page = "https://a.example/";
    let interstitial = "https://geo.example/interstitial/?a=1";
    let blocked = "https://geo.example/captcha/?a=1&t=bv";
    tell.navigated.send(navigated(MAIN, None, page)).unwrap();
    // A frame of the page's process, and a cross-site one in a target of its own.
    tell.navigated
        .send(navigated("SAME", Some(MAIN), "https://a.example/widget"))
        .unwrap();
    tell.attached
        .send(attached("CROSS", "iframe", interstitial))
        .unwrap();
    tell.attached
        .send(attached("WORKER", "worker", "https://a.example/w.js"))
        .unwrap();
    assert_eq!(
        now_told(&mut events),
        [
            PageEvent::Committed {
                url: page.into(),
                error_page: false
            },
            at("SAME", "https://a.example/widget"),
            at("CROSS", interstitial),
        ]
    );
    // The cross-site frame's document went on, its element's address unchanged.
    tell.changed
        .send(changed("CROSS", "iframe", interstitial))
        .unwrap();
    tell.changed
        .send(changed("ELSEWHERE", "iframe", "https://b.example/"))
        .unwrap();
    tell.changed
        .send(changed("CROSS", "iframe", blocked))
        .unwrap();
    assert_eq!(now_told(&mut events), [at("CROSS", blocked)]);
    // A frame swapped out for a target of its own lives on there: told where it stands once
    // attached.
    tell.detached.send(detached("SAME", "swap")).unwrap();
    tell.attached
        .send(attached("SAME", "iframe", "https://c.example/"))
        .unwrap();
    assert_eq!(now_told(&mut events), [at("SAME", "https://c.example/")]);
    tell.detached.send(detached("SAME", "remove")).unwrap();
    tell.destroyed.send(destroyed("CROSS")).unwrap();
    tell.destroyed.send(destroyed("ELSEWHERE")).unwrap();
    assert_eq!(now_told(&mut events), [gone("CROSS"), gone("SAME")]);
    // Gone, its target's changes are no more the page's.
    tell.changed
        .send(changed("CROSS", "iframe", "https://geo.example/"))
        .unwrap();
    assert!(now_told(&mut events).is_empty());
}

/// Chrome loads a dedicated worker's script for it: the page tells it sent, the worker's own
/// session its reply and its end.
#[test]
fn a_request_the_page_sent_ends_where_the_browser_tells_its_end() {
    let (tell, mut events) = told();
    let script = "https://a.example/worker.js";
    tell.sent.send(sent("W", script, MAIN)).unwrap();
    assert_eq!(now_told(&mut events).len(), 1);
    tell.elsewhere_received
        .send(received("W", script, MAIN, 200))
        .unwrap();
    tell.elsewhere_finished.send(finished("W")).unwrap();
    // Another page's worker, and the worker's own request, which the page never told sent.
    tell.elsewhere_received
        .send(received("OTHER", script, MAIN, 200))
        .unwrap();
    tell.elsewhere_finished.send(finished("OTHER")).unwrap();
    tell.elsewhere_failed
        .send(failed("OWN", "net::ERR_ABORTED"))
        .unwrap();
    assert_eq!(
        now_told(&mut events),
        [PageEvent::RequestEnded {
            id: "W".into(),
            status: Some(200),
            headers: HeaderMap::new(),
            error: None,
        }]
    );
    // Ended, told again elsewhere: no more the page's.
    tell.elsewhere_finished.send(finished("W")).unwrap();
    assert!(now_told(&mut events).is_empty());
}

/// A stream's reply: its first bytes tell that it began, once, with its head; later bytes tell
/// nothing, and its end is told as any end.
#[test]
fn a_reply_is_told_begun_once_with_its_first_bytes() {
    let (tell, mut events) = told();
    let url = "https://a.example/stream";
    tell.sent.send(sent("S", url, MAIN)).unwrap();
    assert_eq!(now_told(&mut events).len(), 1);
    // Bytes with no reply told: nothing to tell.
    tell.data.send(data("S")).unwrap();
    assert!(now_told(&mut events).is_empty());
    tell.received.send(received("S", url, MAIN, 200)).unwrap();
    tell.data.send(data("S")).unwrap();
    tell.data.send(data("S")).unwrap();
    let began = PageEvent::ReplyBegan {
        id: "S".into(),
        status: Some(200),
        headers: HeaderMap::new(),
    };
    assert_eq!(now_told(&mut events), [began]);
    tell.data.send(data("S")).unwrap();
    tell.finished.send(finished("S")).unwrap();
    assert_eq!(
        now_told(&mut events),
        [PageEvent::RequestEnded {
            id: "S".into(),
            status: Some(200),
            headers: HeaderMap::new(),
            error: None,
        }]
    );
}

/// Bytes told elsewhere are the page's only for a request the page told sent.
#[test]
fn a_reply_told_elsewhere_begins_only_for_a_request_the_page_sent() {
    let (tell, mut events) = told();
    let script = "https://a.example/worker.js";
    tell.sent.send(sent("W", script, MAIN)).unwrap();
    assert_eq!(now_told(&mut events).len(), 1);
    tell.elsewhere_received
        .send(received("W", script, MAIN, 200))
        .unwrap();
    tell.elsewhere_received
        .send(received("OWN", script, MAIN, 200))
        .unwrap();
    tell.elsewhere_data.send(data("OWN")).unwrap();
    tell.elsewhere_data.send(data("W")).unwrap();
    assert_eq!(
        now_told(&mut events),
        [PageEvent::ReplyBegan {
            id: "W".into(),
            status: Some(200),
            headers: HeaderMap::new(),
        }]
    );
}
