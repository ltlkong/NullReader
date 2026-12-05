use super::*;

/// The marks of the selectors of `set` that find `<tag attributes>`.
fn found(set: &ElementSelectors, tag: &str, attributes: &[(&str, &str)]) -> Vec<usize> {
    let mut carried = Carried::default();
    set.ready(&mut carried);
    for (name, value) in attributes {
        if let Some(at) = set.watched(name) {
            carried.carry(at, || value.to_string());
        }
    }
    let mut found = Vec::new();
    set.find(tag, &carried, &mut found);
    found.sort_unstable();
    found
}

#[test]
fn reads_selectors_of_an_element_by_itself_and_no_other() {
    let mut set = ElementSelectors::default();
    for (written, own) in [
        ("main, [role=main]", true),
        ("[hidden]:not([hidden=\"until-found\" i])", true),
        ("[style*=\"display: none\"]", true),
        ("dialog:not([open])", true),
        ("template:not([shadowrootmode]):not([shadowroot])", true),
        ("div[hidden][id^='S:']", true),
        ("script[type*=json i]:not([src])", true),
        ("[src]:not(script):not(img)", true),
        (":not(script)", false),
        ("[src]:not(a b)", false),
        ("body > [hidden]", false),
        ("ul template", false),
        ("a.b", false),
        ("#app", false),
        ("*", false),
        (":not([hidden])", false),
        ("li:first-child", false),
        ("p + p", false),
        ("[class~=a]", false),
    ] {
        assert_eq!(set.add(written).unwrap().is_some(), own, "{written}");
    }
    assert_eq!(
        set.add("main, [role=main]").unwrap(),
        Some(0),
        "the same mark"
    );
    assert!(set.add("[a=b").is_err());
}

const NONE: [usize; 0] = [];

#[test]
fn finds_by_tag_and_by_attribute() {
    let mut set = ElementSelectors::default();
    let main = set.add("main, [role=main]").unwrap().unwrap();
    let hidden = set
        .add("[hidden]:not([hidden=\"until-found\" i]), [style*=\"display:none\"], dialog:not([open])")
        .unwrap()
        .unwrap();
    let data = set
        .add("script[type*=\"json\" i]:not([src]):not([type*=\"ld+json\" i])")
        .unwrap()
        .unwrap();
    let parked = set.add("div[hidden][id^=\"S:\"]").unwrap().unwrap();
    assert_eq!(found(&set, "main", &[]), [main]);
    assert_eq!(found(&set, "div", &[("role", "main")]), [main]);
    assert_eq!(found(&set, "main", &[("role", "main")]), [main], "once");
    assert_eq!(
        found(&set, "div", &[("role", "Main")]),
        NONE,
        "case as written"
    );
    assert_eq!(found(&set, "div", &[]), NONE);
    assert_eq!(found(&set, "p", &[("hidden", "")]), [hidden]);
    assert_eq!(found(&set, "p", &[("hidden", "Until-Found")]), NONE);
    assert_eq!(
        found(&set, "p", &[("style", "color:red;display:none")]),
        [hidden]
    );
    assert_eq!(found(&set, "dialog", &[]), [hidden]);
    assert_eq!(found(&set, "dialog", &[("open", "")]), NONE);
    assert_eq!(
        found(&set, "script", &[("type", "application/JSON")]),
        [data]
    );
    assert_eq!(
        found(&set, "script", &[("type", "application/ld+json")]),
        NONE
    );
    assert_eq!(
        found(
            &set,
            "script",
            &[("type", "application/json"), ("src", "/a")]
        ),
        NONE
    );
    assert_eq!(
        found(&set, "div", &[("hidden", ""), ("id", "S:1")]),
        [hidden, parked]
    );
    assert_eq!(
        found(&set, "div", &[("hidden", ""), ("id", "s:1")]),
        [hidden]
    );
    let part = set.add("[src]:not(script):not(img)").unwrap().unwrap();
    assert_eq!(found(&set, "turbo-frame", &[("src", "/a")]), [part]);
    assert_eq!(found(&set, "img", &[("src", "/a")]), NONE);
}
