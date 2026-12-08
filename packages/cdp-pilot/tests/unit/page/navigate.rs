use super::*;

fn received(kind: &str, frame: &str, status: i64) -> EventResponseReceived {
    serde_json::from_value(serde_json::json!({
        "requestId": "1", "loaderId": "L", "timestamp": 1.0, "type": kind, "frameId": frame,
        "hasExtraInfo": false,
        "response": {
            "url": "http://site/x", "status": status, "statusText": "", "headers": {},
            "mimeType": "text/html", "charset": "utf-8", "connectionReused": false,
            "connectionId": 1, "encodedDataLength": 0, "securityState": "neutral"
        }
    }))
    .unwrap()
}

#[test]
fn only_main_frame_documents_count() {
    let main = FrameId::new("MAIN");
    assert!(is_document_of(&received("Document", "MAIN", 200), &main));
    assert!(!is_document_of(&received("Image", "MAIN", 404), &main));
    assert!(!is_document_of(&received("XHR", "MAIN", 500), &main));
    assert!(!is_document_of(&received("Document", "IFRAME", 403), &main));
}

#[test]
fn a_document_status_that_is_no_http_status_is_the_error() {
    let headers = serde_json::json!({});
    let read = response_of(&received("Document", "MAIN", 404), &headers).unwrap();
    assert_eq!(read.status, 404);
    assert!(matches!(
        response_of(&received("Document", "MAIN", -1), &headers),
        Err(Error::Other(_))
    ));
}

/// What the browser tells of the headers a reply to `request` of `status` came with over the wire.
fn over_the_wire(
    request: &str,
    status: i64,
    headers: serde_json::Value,
) -> Arc<EventResponseReceivedExtraInfo> {
    Arc::new(
        serde_json::from_value(serde_json::json!({
            "requestId": request, "blockedCookies": [], "headers": headers,
            "resourceIPAddressSpace": "Public", "statusCode": status
        }))
        .unwrap(),
    )
}

/// The cookies a document's reply sets come only with the headers told over the wire.
#[test]
fn a_documents_headers_are_those_it_came_with_over_the_wire() {
    let mut wire = Wire::default();
    wire.heard(over_the_wire(
        "1",
        200,
        serde_json::json!({"Set-Cookie": "a=1\nb=2", "content-type": "text/html"}),
    ));
    wire.heard(over_the_wire(
        "2",
        200,
        serde_json::json!({"set-cookie": "c=3"}),
    ));
    let event = received("Document", "MAIN", 200);
    assert!(event.response.headers.inner().get("set-cookie").is_none());
    wire.document(event.request_id.inner());
    let headers = wire.of(event.response.status).expect("told");
    let read = response_of(&event, headers).unwrap();
    let cookies: Vec<_> = read.headers.get_all("set-cookie").iter().collect();
    assert_eq!(cookies, ["a=1", "b=2"]);
    assert_eq!(read.headers["content-type"], "text/html");
    // Another request's are not the document's.
    assert_eq!(wire.others.len(), 1);
}

/// A redirect's headers are told under the document's request before those of the reply it led to.
#[test]
fn a_documents_reply_is_read_with_its_own_headers_not_its_redirects() {
    let mut wire = Wire::default();
    wire.document("1");
    wire.heard(over_the_wire(
        "1",
        302,
        serde_json::json!({"location": "/x", "set-cookie": "hop=1"}),
    ));
    assert!(wire.of(200).is_none(), "the reply's own are not told yet");
    wire.heard(over_the_wire(
        "1",
        200,
        serde_json::json!({"set-cookie": "a=1"}),
    ));
    assert_eq!(
        wire.of(200),
        Some(&serde_json::json!({"set-cookie": "a=1"}))
    );
}

#[test]
fn the_latest_others_are_kept() {
    let mut wire = Wire::default();
    for request in 0..=OTHERS {
        wire.heard(over_the_wire(
            &request.to_string(),
            200,
            serde_json::json!({}),
        ));
    }
    assert_eq!(wire.others.len(), OTHERS);
    wire.document("0");
    assert!(wire.document.is_empty(), "the oldest left out");
    wire.document(&OTHERS.to_string());
    assert_eq!(wire.document.len(), 1);
}

fn navigated(parent: Option<&str>, unreachable: Option<&str>) -> EventFrameNavigated {
    let mut frame = serde_json::json!({
        "id": "F", "loaderId": "L", "url": "http://site/", "domainAndRegistry": "site",
        "securityOrigin": "http://site", "mimeType": "text/html",
        "secureContextType": "Secure", "crossOriginIsolatedContextType": "NotIsolated",
        "gatedAPIFeatures": []
    });
    if let Some(parent) = parent {
        frame["parentId"] = parent.into();
    }
    if let Some(unreachable) = unreachable {
        frame["unreachableUrl"] = unreachable.into();
    }
    serde_json::from_value(serde_json::json!({ "frame": frame, "type": "Navigation" })).unwrap()
}

#[test]
fn only_the_main_frame_commits_and_its_error_page_is_told_apart() {
    assert_eq!(commit_of(&navigated(None, None)), Some(Commit::Document));
    assert_eq!(
        commit_of(&navigated(None, Some("http://site/"))),
        Some(Commit::ErrorPage)
    );
    assert_eq!(commit_of(&navigated(Some("MAIN"), None)), None);
}

/// A navigation that ended before its commit was read: one that loaded committed what its main
/// frame told; one that failed committed the browser's error page when that was told before its
/// end (an error status with no body), else it failed before it committed.
#[test]
fn a_navigation_that_ended_first_committed_what_was_told_before_its_end() {
    fn failed<T>() -> Result<T> {
        Err(Error::Message("net::ERR_HTTP_RESPONSE_CODE_FAILURE".into()))
    }
    let untold = || Err(Error::Other("no commit".into()));
    assert_eq!(
        ended_first(Ok(()), Ok(Commit::Document)),
        Ok(Commit::Document)
    );
    assert_eq!(ended_first(Ok(()), untold()), untold());
    assert_eq!(
        ended_first(failed(), Ok(Commit::ErrorPage)),
        Ok(Commit::ErrorPage)
    );
    assert_eq!(ended_first(failed(), untold()), failed());
    assert_eq!(ended_first(failed(), Ok(Commit::Document)), failed());
}

#[tokio::test]
async fn a_load_read_twice_tells_the_same() {
    let mut navigation = Navigation {
        load: AbortOnDrop(tokio::spawn(async {
            Err(chromey::error::CdpError::msg("net::ERR_EMPTY_RESPONSE"))
        })),
        outcome: None,
        commit: Commit::ErrorPage,
    };
    let failed = Err(Error::Message("net::ERR_EMPTY_RESPONSE".into()));
    assert_eq!(navigation.loaded().await, failed);
    assert!(navigation.is_over());
    assert_eq!(navigation.loaded().await, failed);
}
