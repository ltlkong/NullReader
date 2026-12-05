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
    let url = "https://shop.example/p/12345";
    let doc = Document {
        url: Url::parse(url).unwrap(),
        charset: None,
        formats: vec![SELECTED.format],
        body: Bytes::from_static(page.as_bytes()),
        snapshots,
        pages: crate::page::pages::pages(),
        asked: asked_of(url, None, selectors),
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
