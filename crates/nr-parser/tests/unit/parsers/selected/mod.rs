//! The parser reads each selector off the page into one JSON object.

use bytes::Bytes;
use nr_shared::model::Selectors;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;
use crate::interfaces::asks::{asked_of, element_traces_in_memory};
use nr_shared::element_traces::KEPT_MS;

const PRODUCT: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<span class="price" data-currency="usd">$25</span>
<span class="stock">In stock</span>
</div></body></html>"#;

/// The page after the site renamed the price's class.
const RENAMED: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<span class="cost" data-currency="usd">$30</span>
<span class="stock">In stock</span>
</div></body></html>"#;

fn selectors() -> Selectors {
    serde_json::from_value(json!({
        "price": { "css": ".price" },
        "title": { "xpath": "//h1" },
        "sale": { "css": ".sale", "all": true },
        "broken": { "xpath": "//h1[no-such-function()]" },
    }))
    .unwrap()
}

/// `page` read by the parser, of a product page of `https://shop.example`.
async fn read(page: &'static str, traces: &crate::ElementTraces) -> serde_json::Value {
    serde_json::from_slice(&read_by(page, traces, selectors()).await).unwrap()
}

/// What the parser writes of `page` asked with `selectors`.
async fn read_by(
    page: &'static str,
    traces: &crate::ElementTraces,
    selectors: Selectors,
) -> Vec<u8> {
    read_with(page, Vec::new(), traces, selectors).await
}

/// What the parser writes of `page`, with the `snapshots` the request's captures took, asked with
/// `selectors`.
async fn read_with(
    page: &'static str,
    snapshots: Vec<crate::Snapshot>,
    traces: &crate::ElementTraces,
    selectors: Selectors,
) -> Vec<u8> {
    read_asked(page, snapshots, traces, asked_of(URL, None, selectors)).await
}

/// The address of the pages read.
const URL: &str = "https://shop.example/p/12345";

/// What the parser writes of `page`, with the `snapshots` the request's captures took, `asked` so.
async fn read_asked(
    page: &'static str,
    snapshots: Vec<crate::Snapshot>,
    traces: &crate::ElementTraces,
    asked: std::sync::Arc<crate::Asked>,
) -> Vec<u8> {
    let url = URL;
    let doc = Document {
        sheets: Vec::new(),
        url: Some(Url::parse(url).unwrap()),
        kind: nr_shared::model::ContentKind::from_static("html"),
        charset: None,
        formats: vec![SELECTED.format],
        body: Bytes::from_static(page.as_bytes()),
        snapshots,
        pages: crate::page::pages::pages(),
        asked,
        element_traces: traces.clone(),
        stop: crate::Stop::new(CancellationToken::new()),
    };
    let (sink, mut collected) = crate::interfaces::sink::sink();
    // Sinks are bounded: drain while the conversion runs.
    let page = DocumentPage::new(&doc, false);
    let (done, bytes) = tokio::join!(run(doc, &page, sink), collected.collect());
    done.unwrap();
    bytes
}

/// Asked with no selectors, the parser writes its object with nothing in it and keeps nothing.
#[tokio::test(start_paused = true)]
async fn no_selectors_read_nothing() {
    let (traces, store) = element_traces_in_memory();
    let written = read_by(PRODUCT, &traces, Selectors::new()).await;
    assert_eq!(
        std::str::from_utf8(&written).unwrap(),
        r#"{"values":{},"refound":{},"failed":{}}"#
    );
    assert_eq!(store.written(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_selector_its_page_lost_is_read_by_what_an_earlier_page_taught() {
    let (traces, store) = element_traces_in_memory();

    let first = read(PRODUCT, &traces).await;
    let failed = first["failed"]["broken"].clone();
    assert!(failed.is_string(), "{first}");
    assert_eq!(
        first,
        json!({
            "values": { "broken": null, "price": "$25", "sale": [], "title": "Blue lamp" },
            "refound": {},
            "failed": { "broken": failed },
        })
    );
    // The price's and the title's traces, and the sale `missed`.
    assert_eq!(store.written(), 3);

    // The same page again: nothing new to keep.
    read(PRODUCT, &traces).await;
    assert_eq!(store.written(), 3);

    let renamed = read(RENAMED, &traces).await;
    assert_eq!(renamed["values"]["price"], json!("$30"), "{renamed}");
    let alike = renamed["refound"]["price"].as_f64().unwrap();
    assert!((0.75..=1.0).contains(&alike), "{renamed}");
    // Its title's trace is unchanged; its price taught `missed`.
    assert_eq!(store.written(), 4);

    // Past half their keep, the unchanged traces are written again.
    tokio::time::advance(std::time::Duration::from_millis(KEPT_MS / 2 + 1_000)).await;
    read(PRODUCT, &traces).await;
    assert_eq!(store.written(), 7);

    // Past its keep, what was taught is forgotten.
    tokio::time::advance(std::time::Duration::from_millis(KEPT_MS)).await;
    let forgotten = read(RENAMED, &traces).await;
    assert_eq!(forgotten["values"]["price"], json!(null), "{forgotten}");
    assert_eq!(forgotten["refound"], json!({}));
}

/// A product page whose reviews are a widget, its document written into its iframe (`srcdoc`).
const FRAMED: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<div class="reviews"><iframe srcdoc="<p class=&quot;rating&quot;>4.5 stars</p>">No frames.</iframe></div>
</div></body></html>"#;

/// A frame read into the page is its iframe's content, for a CSS selector and an XPath alike, and
/// teaches its traces as the page's own elements do.
#[tokio::test(start_paused = true)]
async fn a_frame_is_read_as_its_iframes_content() {
    let (traces, store) = element_traces_in_memory();
    let selectors = serde_json::from_value(json!({
        "rating": { "css": ".reviews iframe .rating" },
        "stars": { "xpath": "//iframe/p/text()" },
        "reviews": { "css": ".reviews", "html": true },
    }))
    .unwrap();
    let read: serde_json::Value =
        serde_json::from_slice(&read_by(FRAMED, &traces, selectors).await).unwrap();
    assert_eq!(
        read,
        json!({
            "values": {
                "rating": "4.5 stars",
                "stars": "4.5 stars",
                "reviews": "<div class=\"reviews\"><iframe srcdoc=\"&lt;p class=&quot;rating&quot;\
                            &gt;4.5 stars&lt;/p&gt;\"></iframe></div>",
            },
            "refound": {},
            "failed": {},
        })
    );
    // The rating's and the reviews' traces; a text an XPath found teaches none.
    assert_eq!(store.written(), 2);
}

/// The page at the end, its price lowered.
const DISCOUNTED: &str = r#"<html><body><div class="product">
<h1 class="title">Blue lamp</h1>
<span class="price" data-currency="usd">$20</span>
</div></body></html>"#;

/// A selector that names a capture is read on the snapshot it took alone, one that names none on
/// the page as it is at the end.
#[tokio::test(start_paused = true)]
async fn a_selector_is_read_on_the_snapshot_its_capture_took() {
    let (traces, _) = element_traces_in_memory();
    let selectors = serde_json::from_value(json!({
        "before": { "css": ".price", "capture": "page1" },
        "after": { "css": ".price" },
        "lost": { "css": ".price", "capture": "page2" },
    }))
    .unwrap();
    let snapshots = vec![crate::Snapshot {
        name: "page1".into(),
        body: Bytes::from_static(PRODUCT.as_bytes()),
    }];
    let read: serde_json::Value =
        serde_json::from_slice(&read_with(DISCOUNTED, snapshots, &traces, selectors).await)
            .unwrap();
    assert_eq!(
        read,
        json!({
            "values": { "after": "$20", "before": "$25", "lost": null },
            "refound": {},
            "failed": { "lost": "the capture \"page2\" was not taken" },
        })
    );
}

/// A selector that names a capture taken in a loop reads each turn's snapshot, a value a turn in
/// their order, a list even of one turn; one whose capture took none fails, as out of a loop.
#[tokio::test(start_paused = true)]
async fn a_selector_of_a_capture_in_a_loop_reads_a_value_a_turn() {
    let (traces, _) = element_traces_in_memory();
    let selectors: Selectors = serde_json::from_value(json!({
        "prices": { "css": ".price", "capture": "page" },
        "stock": { "css": ".stock", "all": true, "capture": "page" },
        "none": { "css": ".price", "capture": "never" },
    }))
    .unwrap();
    let asked = asked_of(URL, None, selectors);
    let asked = std::sync::Arc::new(crate::Asked {
        looped: ["page", "never"].map(String::from).into(),
        ..(*asked).clone()
    });
    let snapshot = |page: &'static str| crate::Snapshot {
        name: "page".into(),
        body: Bytes::from_static(page.as_bytes()),
    };
    let snapshots = vec![snapshot(PRODUCT), snapshot(DISCOUNTED)];
    let read: serde_json::Value =
        serde_json::from_slice(&read_asked(PRODUCT, snapshots, &traces, asked).await).unwrap();
    assert_eq!(
        read,
        json!({
            "values": {
                "prices": ["$25", "$20"],
                "stock": [["In stock"], []],
                "none": null,
            },
            "refound": {},
            "failed": { "none": "the capture \"never\" was not taken" },
        })
    );
}

/// A page with no address (a file uploaded) has no site: its selectors read what they find, and no
/// trace is read or kept.
#[tokio::test(start_paused = true)]
async fn a_page_with_no_address_reads_its_selectors_and_keeps_no_trace() {
    let (traces, store) = element_traces_in_memory();
    let asked = std::sync::Arc::new(crate::Asked {
        url: None,
        site: None,
        selectors: selectors(),
        looped: std::collections::BTreeSet::new(),
    });
    let doc = Document {
        url: None,
        kind: nr_shared::model::ContentKind::from_static("html"),
        charset: None,
        formats: vec![SELECTED.format],
        body: Bytes::from_static(PRODUCT.as_bytes()),
        snapshots: Vec::new(),
        sheets: Vec::new(),
        pages: crate::page::pages::pages(),
        asked,
        element_traces: traces.clone(),
        stop: crate::Stop::new(CancellationToken::new()),
    };
    let (sink, mut collected) = crate::interfaces::sink::sink();
    let page = DocumentPage::new(&doc, false);
    let (done, bytes) = tokio::join!(run(doc, &page, sink), collected.collect());
    done.unwrap();
    let read: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(read["values"]["price"], json!("$25"), "{read}");
    assert_eq!(read["values"]["title"], json!("Blue lamp"), "{read}");
    assert_eq!(store.written(), 0);
}
