use http::HeaderMap;

use super::*;

#[test]
fn a_failed_request_is_reset_only_when_its_connection_or_stream_was() {
    let ended = |error: Option<&str>| {
        page_event(cdp_pilot::PageEvent::RequestEnded {
            id: "1".into(),
            status: None,
            headers: HeaderMap::default(),
            error: error.map(str::to_string),
        })
    };
    assert!(matches!(
        ended(Some("net::ERR_CONNECTION_CLOSED")),
        PageEvent::RequestEnded {
            ended: Ended { reset: true, .. },
            ..
        }
    ));
    // The site reset its HTTP/2 stream.
    assert!(matches!(
        ended(Some("net::ERR_HTTP2_PROTOCOL_ERROR")),
        PageEvent::RequestEnded {
            ended: Ended { reset: true, .. },
            ..
        }
    ));
    assert!(matches!(
        ended(Some("net::ERR_NAME_NOT_RESOLVED")),
        PageEvent::RequestEnded {
            ended: Ended { reset: false, .. },
            ..
        }
    ));
    assert!(matches!(
        ended(None),
        PageEvent::RequestEnded {
            ended: Ended { reset: false, .. },
            ..
        }
    ));
}

#[test]
fn a_page_event_is_the_engines() {
    let ended = page_event(cdp_pilot::PageEvent::RequestEnded {
        id: "1".into(),
        status: None,
        headers: HeaderMap::default(),
        error: Some("net::ERR_CONNECTION_RESET".into()),
    });
    assert!(matches!(
        ended,
        PageEvent::RequestEnded {
            ended: Ended { reset: true, .. },
            ..
        }
    ));
    let sent = page_event(cdp_pilot::PageEvent::RequestSent {
        id: "2".into(),
        url: "https://a.example/s.css".into(),
        kind: Some(cdp_pilot::ResourceType::Stylesheet),
        headers: HeaderMap::default(),
        document: "https://a.example/".into(),
    });
    assert!(matches!(
        sent,
        PageEvent::RequestSent {
            kind: RequestKind::Style,
            document: Some(_),
            ..
        }
    ));
    let failed = page_event(cdp_pilot::PageEvent::DocumentFailed {
        url: "https://a.example/next".into(),
        status: None,
        error: "net::ERR_CONNECTION_CLOSED".into(),
        bodyless: None,
    });
    let PageEvent::DocumentFailed(failure) = failed else {
        panic!("not a document failed: {failed:?}");
    };
    assert_eq!(
        failure.to_string(),
        "https://a.example/next: no reply, net::ERR_CONNECTION_CLOSED"
    );
    // A reply the browser would not show: its status is told.
    let failed = page_event(cdp_pilot::PageEvent::DocumentFailed {
        url: "https://a.example/next".into(),
        status: Some(403),
        error: "net::ERR_HTTP_RESPONSE_CODE_FAILURE".into(),
        bodyless: Some(HeaderMap::default()),
    });
    let PageEvent::DocumentFailed(failure) = failed else {
        panic!("not a document failed: {failed:?}");
    };
    assert_eq!(failure.bodyless, Some(HeaderMap::default()));
    assert_eq!(
        failure.to_string(),
        "https://a.example/next: answered 403, net::ERR_HTTP_RESPONSE_CODE_FAILURE"
    );
    let mut headers = HeaderMap::new();
    headers.insert("content-type", "text/event-stream".parse().unwrap());
    let began = page_event(cdp_pilot::PageEvent::ReplyBegan {
        id: "3".into(),
        status: Some(200),
        headers: headers.clone(),
    });
    assert!(
        matches!(&began, PageEvent::ReplyBegan { id, status: Some(200), headers: told } if id == "3" && *told == headers),
        "{began:?}"
    );
}

#[test]
fn a_request_is_told_by_its_kind_and_an_untyped_one_is_other() {
    use cdp_pilot::ResourceType;
    let kind = |kind: Option<ResourceType>| match page_event(cdp_pilot::PageEvent::RequestSent {
        id: "1".into(),
        url: "https://a.example/".into(),
        kind,
        headers: HeaderMap::default(),
        document: "https://a.example/".into(),
    }) {
        PageEvent::RequestSent { kind, .. } => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(kind(Some(ResourceType::Xhr)), RequestKind::Data);
    assert_eq!(kind(Some(ResourceType::Stylesheet)), RequestKind::Style);
    assert_eq!(kind(Some(ResourceType::EventSource)), RequestKind::Data);
    assert_eq!(kind(None), RequestKind::Other);
}
