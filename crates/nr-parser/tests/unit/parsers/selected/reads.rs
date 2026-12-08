//! What a selector reads off a page, by its selector; a selector is found again by its trace only
//! while it has always been found.

use std::collections::BTreeMap;

use nr_shared::element_traces::{KeptTrace, Presence};
use scraper::Html;
use serde_json::json;

use super::*;

const PAGE: &str = r#"<html><head><title>Lamp</title></head><body>
<h1> Blue
   lamp <script>var x = 1</script></h1>
<a href="/new" class="tag">new</a><a class="tag">sale</a>
<ul>
<li><b>One</b><span class="price">$1</span></li>
<li><b>Two</b></li>
<li><b>Three</b><span class="price">$3</span></li>
</ul>
</body></html>"#;

fn selector(value: serde_json::Value) -> Selector {
    serde_json::from_value(value).unwrap()
}

/// `selector` read on [`PAGE`], nothing kept of it.
fn read(value: serde_json::Value) -> SelectorRead {
    let html = Html::parse_document(PAGE);
    let dom = NodeTable::of(&html);
    let mut likeness = Likeness::new(&dom);
    read_selector(&mut likeness, &selector(value), &KeptElement::default())
}

/// What the site learns of a selector read; none when it failed.
fn taught(read: &SelectorRead) -> Option<&Learned> {
    match read {
        SelectorRead::Failed(_) => None,
        SelectorRead::Found { learned, .. }
        | SelectorRead::Refound { learned, .. }
        | SelectorRead::Missing { learned, .. } => Some(learned),
    }
}

fn value(selector: serde_json::Value) -> serde_json::Value {
    serde_json::to_value(read(selector).value()).unwrap()
}

#[test]
fn each_selector_reads_its_value() {
    for (selector, read) in [
        (json!({ "css": "h1" }), json!("Blue lamp")),
        (
            json!({ "css": "h1", "html": true }),
            json!("<h1> Blue\n   lamp <script>var x = 1</script></h1>"),
        ),
        (
            json!({ "css": "a.tag", "attribute": "HREF" }),
            json!("/new"),
        ),
        (
            json!({ "css": "a.tag", "all": true }),
            json!(["new", "sale"]),
        ),
        // Those without the attribute left out.
        (
            json!({ "css": "a.tag", "attribute": "href", "all": true }),
            json!(["/new"]),
        ),
        (
            json!({ "xpath": "//a/@href", "all": true }),
            json!(["/new"]),
        ),
        (json!({ "xpath": "count(//li)" }), json!("3")),
        (
            json!({ "xpath": "count(//li) > 2", "all": true }),
            json!(["true"]),
        ),
        (json!({ "css": ".missing" }), json!(null)),
        (json!({ "css": ".missing", "all": true }), json!([])),
    ] {
        assert_eq!(value(selector.clone()), read, "{selector}");
    }
}

#[test]
fn a_selector_that_fails_reads_null_says_why_and_teaches_nothing() {
    let failed = read(json!({ "xpath": "//li[no-such-function()]", "all": true }));
    assert_eq!(failed.value(), Value::One(None));
    assert!(matches!(failed, SelectorRead::Failed(_)));
    assert_eq!(taught(&failed), None);
    assert!(!failed.read_some());
}

#[test]
fn what_a_page_shows_of_a_selector_is_learned() {
    // Found: its first element's trace.
    let found = read(json!({ "css": ".price" }));
    let learned = taught(&found).cloned().unwrap();
    assert_eq!(learned.trace.unwrap().text, "$1");
    assert_eq!(learned.presence, None);
    // Read as a list some of whose items lack it: optional.
    let some = read(json!({ "css": ".price", "all": true }));
    assert_eq!(taught(&some).unwrap().presence, Some(Presence::Optional));
    // Every item has it.
    let all = read(json!({ "css": "li b", "all": true }));
    assert_eq!(taught(&all).unwrap().presence, None);
    // Not found, never seen before: missed, and no trace to read it by.
    let none = read(json!({ "css": ".missing" }));
    assert!(!none.read_some());
    assert_eq!(taught(&none).unwrap().presence, Some(Presence::Missed));
}

fn trace() -> ElementTrace {
    ElementTrace {
        tag: "span".into(),
        attributes: BTreeMap::new(),
        text: "$5".into(),
        path: "html body span".into(),
        place: "1.0".into(),
        parent: None,
        siblings: String::new(),
        children: String::new(),
    }
}

fn kept(traced: bool, presence: Option<Presence>) -> KeptElement {
    KeptElement {
        trace: traced.then(|| KeptTrace {
            trace: trace(),
            forgotten_at_ms: 0,
        }),
        presence,
        place: 0,
    }
}

#[test]
fn only_a_selector_always_found_is_found_again_by_its_trace() {
    assert!(may_refind(&kept(true, None)));
    assert!(may_refind(&kept(true, Some(Presence::Missed))));
    assert!(!may_refind(&kept(true, Some(Presence::Optional))));
    assert!(!may_refind(&kept(false, None)));
}

#[test]
fn a_page_teaches_the_presence_it_shows_for_the_first_time() {
    use Presence::{Missed, Optional};
    for (before, seen, learned) in [
        (None, Seen::All, None),
        (None, Seen::Some, Some(Optional)),
        (None, Seen::None, Some(Missed)),
        // Lacking before, found now: optional.
        (Some(Missed), Seen::All, Some(Optional)),
        (Some(Missed), Seen::Some, Some(Optional)),
        (Some(Missed), Seen::None, None),
        // Optional stands over missed, and is never learned again.
        (Some(Optional), Seen::All, None),
        (Some(Optional), Seen::Some, None),
        (Some(Optional), Seen::None, None),
    ] {
        let taught = learned_of(&kept(true, before), Some(trace()), seen);
        assert_eq!(taught.presence, learned, "{before:?} {seen:?}");
        assert_eq!(taught.trace, Some(trace()));
    }
}
