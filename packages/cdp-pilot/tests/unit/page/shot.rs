use chromey::cdp::browser_protocol::dom::NodeId;
use serde_json::json;

use super::*;

fn node(id: i64, name: &str) -> Node {
    Node {
        node_id: NodeId::new(id),
        local_name: name.into(),
        ..Default::default()
    }
}

fn frame(id: i64, mark: Option<&str>) -> Node {
    let mut frame = node(id, "iframe");
    frame.attributes = Some(match mark {
        Some(mark) => vec![
            "src".into(),
            "https://b.test/".into(),
            "data-mark".into(),
            mark.into(),
        ],
        None => vec!["src".into(), "https://c.test/".into()],
    });
    frame.frame_id = Some(FrameId::new(format!("F{id}")));
    frame
}

#[test]
fn marked_frames_are_found_in_every_tree_and_told_where_they_are_drawn() {
    // A cross-site frame in a shadow root, one in a same-process frame's document, one the page's
    // process draws an error page in, one not marked, and a marked element that is no frame.
    let mut host = node(2, "div");
    host.shadow_roots = Some(vec![{
        let mut root = node(3, "");
        root.children = Some(vec![frame(4, Some("0"))]);
        root
    }]);
    let mut local = frame(5, None);
    local.content_document = Some(Box::new({
        let mut inner = node(6, "");
        inner.children = Some(vec![frame(7, Some("1"))]);
        inner
    }));
    let mut failed = frame(8, Some("2"));
    failed.content_document = Some(Box::new({
        let mut inner = node(9, "");
        inner.document_url = Some("chrome-error://chromewebdata/".into());
        inner
    }));
    let mut div = node(10, "div");
    div.attributes = Some(vec!["data-mark".into(), "3".into()]);
    let mut document = node(1, "");
    document.children = Some(vec![host, local, failed, div]);

    let mut found = marked(&document, "data-mark");
    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        found,
        [
            ("0".to_string(), Drawn::Elsewhere(FrameId::new("F4"))),
            ("1".to_string(), Drawn::Elsewhere(FrameId::new("F7"))),
            (
                "2".to_string(),
                Drawn::Here(Some("chrome-error://chromewebdata/".into()))
            ),
        ]
    );
}

#[test]
fn a_frame_tree_with_an_unreachable_address_is_an_error_page() {
    let failed = json!({ "frameTree": { "frame": {
        "id": "F", "url": "chrome-error://chromewebdata/", "unreachableUrl": "https://ads.test/x",
    } } });
    assert!(is_error_page(&failed));
    let shown = json!({ "frameTree": { "frame": { "id": "F", "url": "https://b.test/" } } });
    assert!(!is_error_page(&shown));
}
