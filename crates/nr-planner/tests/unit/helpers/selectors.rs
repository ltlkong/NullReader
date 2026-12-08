use serde_json::json;

use super::*;

fn selectors(value: serde_json::Value) -> Selectors {
    serde_json::from_value(value).unwrap()
}

#[test]
fn none_or_well_formed_ones_pass() {
    assert!(check(&Selectors::new(), &[]).is_ok());
    let some = selectors(json!({
        "title": { "css": "h1" },
        "hrefs": { "xpath": "//a/@href", "all": true },
        "image": { "css": "img", "attribute": "src" },
        "body": { "css": "main", "html": true },
    }));
    assert!(check(&some, &[]).is_ok());
}

#[test]
fn each_selector_is_refused_with_why() {
    let refused = |value| check(&selectors(value), &[]).unwrap_err();
    for (value, why) in [
        (
            json!({ "a": { "css": "h1", "xpath": "//h1" } }),
            "one of them",
        ),
        (json!({ "a": { "attribute": "href" } }), "one of them"),
        (json!({ "a": { "css": " " } }), "css is empty"),
        (json!({ "a": { "css": "h1[" } }), "css is no CSS selector"),
        (
            json!({ "a": { "xpath": "//h1[" } }),
            "no XPath 1.0 expression",
        ),
        (
            json!({ "a": { "css": "a", "attribute": "href", "html": true } }),
            "attribute or html, not both",
        ),
        (
            json!({ "a": { "css": "a", "attribute": "" } }),
            "1 to 100 characters",
        ),
        (
            json!({ "": { "css": "a" } }),
            "a selector's name is 1 to 100",
        ),
    ] {
        let err = refused(value.clone());
        assert!(err.contains(why), "{value}: {err}");
    }
    let named = refused(json!({ "price": { "css": "h1[" } }));
    assert!(named.starts_with("selector \"price\": "), "{named}");
    let long_name = "n".repeat(MAX_NAME_CHARS + 1);
    let long = refused(json!({ long_name: { "css": "a" } }));
    assert!(long.contains("got 101"), "{long}");
}

#[test]
fn a_request_names_at_most_a_hundred() {
    let many = |n: usize| -> Selectors {
        (0..n)
            .map(|i| {
                let selector = Selector {
                    css: Some("p".into()),
                    xpath: None,
                    attribute: None,
                    html: false,
                    all: false,
                    capture: None,
                };
                (format!("s{i}"), selector)
            })
            .collect()
    };
    assert!(check(&many(MAX_SELECTORS), &[]).is_ok());
    let err = check(&many(MAX_SELECTORS + 1), &[]).unwrap_err();
    assert!(err.contains("at most 100"), "{err}");
}

#[test]
fn the_selector_is_strict() {
    let unknown = serde_json::from_value::<Selectors>(json!({ "a": { "css": "a", "text": true } }));
    assert!(unknown.is_err());
}

#[test]
fn a_selector_names_a_capture_the_requests_actions_take() {
    let actions = [Action::Capture {
        name: "page1".into(),
    }];
    let on = |capture: &str| selectors(json!({ "title": { "css": "h1", "capture": capture } }));
    assert!(check(&on("page1"), &actions).is_ok());
    let none = check(&on("page2"), &actions).unwrap_err();
    assert_eq!(
        none,
        "selector \"title\": the request's actions take no capture \"page2\""
    );
    assert!(check(&on("page1"), &[]).is_err());
}

#[test]
fn each_capture_the_requests_actions_take_is_read_by_a_selector() {
    let capture = |name: &str| Action::Capture { name: name.into() };
    let read = selectors(json!({
        "title": { "css": "h1", "capture": "page1" },
        "price": { "css": ".price" },
    }));
    assert!(check(&read, &[capture("page1")]).is_ok());
    let unread = check(&read, &[capture("page1"), capture("page2")]).unwrap_err();
    assert_eq!(unread, "no selector reads the capture \"page2\"");
    assert!(check(&Selectors::new(), &[capture("page1")]).is_err());
}

#[test]
fn the_captures_a_loop_takes_are_read_and_named_as_any() {
    let pager = Action::Loop {
        times: 3,
        actions: vec![
            Action::Capture {
                name: "page".into(),
            },
            Action::Click {
                selector: "a.next".into(),
                optional: false,
            },
        ],
    };
    let reads = selectors(json!({ "titles": { "css": "h2", "all": true, "capture": "page" } }));
    assert!(check(&reads, std::slice::from_ref(&pager)).is_ok());
    let unread = check(&Selectors::new(), std::slice::from_ref(&pager)).unwrap_err();
    assert_eq!(unread, "no selector reads the capture \"page\"");
    let other = selectors(json!({ "titles": { "css": "h2", "capture": "other" } }));
    let none = check(&other, &[pager]).unwrap_err();
    assert_eq!(
        none,
        "selector \"titles\": the request's actions take no capture \"other\""
    );
}
