//! The engines: each named, its selectors three a place and those of its form, each an XPath that
//! gives a string, a page's values read as its results and its form, and how many pages hold a
//! limit.

use std::collections::BTreeMap;

use super::*;

#[test]
fn each_engine_is_found_by_its_name() {
    assert_eq!(named("bing").map(|engine| engine.name), Some("bing"));
    assert_eq!(
        named("duckduckgo").map(|engine| engine.name),
        Some("duckduckgo")
    );
    assert!(named("Bing").is_none() && named("google").is_none());
    assert!(named(DEFAULT).is_some());
}

#[test]
fn its_selectors_are_three_a_place_each_an_xpath_that_gives_a_string() {
    for engine in ENGINES {
        let selectors = engine.selectors();
        let places = engine.first_size.max(engine.later_size);
        let form = (engine.form)();
        assert_eq!(selectors.len(), 3 * places as usize + form.len());
        for (name, _) in &form {
            let xpath = selectors[*name].xpath.as_deref().unwrap();
            assert!(xpath.starts_with("string("), "{xpath}");
            parsec_xpath::XPath::new(xpath).unwrap();
        }
        for i in 1..=places {
            for name in ["url", "title", "snippet"] {
                let selector = &selectors[&format!("{name}_{i}")];
                let xpath = selector.xpath.as_deref().unwrap();
                assert!(selector.css.is_none() && !selector.all && selector.attribute.is_none());
                // A string, never elements: never read by an element found on an earlier page.
                assert!(
                    xpath.starts_with("string(") || xpath.starts_with("normalize-space("),
                    "{xpath}"
                );
                assert!(xpath.contains(&format!(")[{i}]")), "{xpath}");
                parsec_xpath::XPath::new(xpath).unwrap();
            }
        }
    }
}

#[test]
fn a_pages_values_are_read_as_its_results_in_order_an_empty_place_passed_over() {
    let engine = named("duckduckgo").unwrap();
    let mut values: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut put = |i: u32, url: Option<&str>, title: &str, snippet: &str| {
        values.insert(format!("url_{i}"), url.map(str::to_owned));
        values.insert(format!("title_{i}"), Some(title.to_owned()));
        values.insert(format!("snippet_{i}"), Some(snippet.to_owned()));
    };
    put(
        1,
        Some("//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.example%2F&rut=1"),
        " A ",
        "first",
    );
    put(2, Some(""), "", "");
    put(3, None, "", "");
    put(4, Some("javascript:void(0)"), "D", "none");
    put(5, Some("https://e.example/"), "E", "");
    let hits = engine.hits(&values);
    assert_eq!(
        hits,
        [
            Hit {
                url: "https://a.example/".to_owned(),
                title: "A".to_owned(),
                snippet: "first".to_owned(),
            },
            Hit {
                url: "https://e.example/".to_owned(),
                title: "E".to_owned(),
                snippet: String::new(),
            },
        ]
    );
}

#[test]
fn a_pages_form_is_read_of_its_values_trimmed_those_empty_left_out() {
    let engine = named("duckduckgo").unwrap();
    let values: BTreeMap<String, Option<String>> = [
        ("url_1", Some("https://a.example/")),
        ("next_s", Some(" 25 ")),
        ("next_dc", Some("")),
        ("next_vqd", Some("4-225")),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.map(str::to_owned)))
    .collect();
    assert_eq!(
        engine.form(&values),
        Form::from([
            ("next_s".to_owned(), "25".to_owned()),
            ("next_vqd".to_owned(), "4-225".to_owned()),
        ])
    );
    assert!(named("bing").unwrap().form(&values).is_empty());
}

#[test]
fn the_pages_a_limit_fills_follow_the_engines_page_sizes() {
    let bing = named("bing").unwrap();
    assert_eq!(
        (bing.pages_for(10), bing.pages_for(11), bing.pages_for(50)),
        (1, 2, 5)
    );
    let duckduckgo = named("duckduckgo").unwrap();
    assert_eq!(
        (
            duckduckgo.pages_for(10),
            duckduckgo.pages_for(25),
            duckduckgo.pages_for(26),
            duckduckgo.pages_for(50)
        ),
        (1, 2, 3, 4)
    );
    assert_eq!((duckduckgo.size_at(0), duckduckgo.size_at(10)), (10, 15));
}
