use super::*;

/// The main frame's document `loader` at `url` (a frame's, with `parent`).
fn frame(loader: &str, url: &str, parent: Option<&str>) -> Frame {
    serde_json::from_value(serde_json::json!({
        "id": parent.map_or("MAIN", |_| "CHILD"), "parentId": parent, "loaderId": loader,
        "url": url, "domainAndRegistry": "", "securityOrigin": url, "mimeType": "text/html",
        "secureContextType": "Secure", "crossOriginIsolatedContextType": "NotIsolated",
        "gatedAPIFeatures": []
    }))
    .unwrap()
}

/// Request `id` of the document `loader` to `url`, by `method`, of `kind`.
fn request(id: &str, loader: &str, url: &str, method: &str, kind: &str) -> EventRequestWillBeSent {
    serde_json::from_value(serde_json::json!({
        "requestId": id, "loaderId": loader, "documentURL": "https://a.example/",
        "request": {
            "url": url, "method": method, "headers": {},
            "initialPriority": "High", "referrerPolicy": "strict-origin-when-cross-origin"
        },
        "timestamp": 1.0, "wallTime": 1.0, "initiator": { "type": "script" },
        "redirectHasExtraInfo": false, "type": kind, "frameId": "MAIN"
    }))
    .unwrap()
}

const fn told(document: u64, sent: u64, open: u64) -> PostsSent {
    PostsSent {
        document,
        sent,
        open,
    }
}

#[test]
fn the_documents_posts_to_its_own_host_are_told_sent_and_ended() {
    let mut followed = Followed::default();
    // Before a document committed, nothing is the current document's.
    assert!(!followed.sent(&request("0", "L", "https://a.example/x", "POST", "XHR")));
    assert!(followed.committed(&frame("L", "https://a.example/page", None)));
    assert_eq!(followed.told, told(1, 0, 0));
    assert!(followed.sent(&request("1", "L", "https://a.example/s", "POST", "XHR")));
    assert!(followed.sent(&request("2", "L", "https://a.example/b", "POST", "Ping")));
    assert_eq!(followed.told, told(1, 2, 2));
    // Not one of them: a GET, another host, a navigation, a frame's document's request.
    assert!(!followed.sent(&request("3", "L", "https://a.example/d", "GET", "XHR")));
    assert!(!followed.sent(&request("4", "L", "https://b.example/s", "POST", "Fetch")));
    assert!(!followed.sent(&request(
        "5",
        "L",
        "https://a.example/f",
        "POST",
        "Document"
    )));
    assert!(!followed.sent(&request("6", "F", "https://a.example/s", "POST", "XHR")));
    // A frame's commit is not the page's.
    assert!(!followed.committed(&frame("F", "https://a.example/frame", Some("MAIN"))));
    // A redirect's next hop is the same request.
    assert!(!followed.sent(&request("1", "L", "https://a.example/t", "POST", "XHR")));
    assert_eq!(followed.told, told(1, 2, 2));
    assert!(followed.ended("1"));
    assert!(!followed.ended("3"));
    assert_eq!(followed.told, told(1, 2, 1));
    assert!(followed.sent(&request("7", "L", "https://a.example/s", "POST", "Fetch")));
    assert!(followed.ended("2"));
    assert!(followed.ended("7"));
    assert!(!followed.ended("7"));
    assert_eq!(followed.told, told(1, 3, 0));
}

#[test]
fn another_document_is_told_anew_and_the_last_ones_posts_are_not_its() {
    let mut followed = Followed::default();
    followed.committed(&frame("L", "https://a.example/page", None));
    followed.sent(&request("1", "L", "https://a.example/s", "POST", "XHR"));
    assert!(followed.committed(&frame("M", "https://a.example/page", None)));
    assert_eq!(followed.told, told(2, 0, 0));
    // The last document's: neither sent nor ended for this one.
    assert!(!followed.sent(&request("2", "L", "https://a.example/s", "POST", "XHR")));
    assert!(!followed.ended("1"));
    assert!(followed.sent(&request("3", "M", "https://a.example/s", "POST", "XHR")));
    assert_eq!(followed.told, told(2, 1, 1));
}
