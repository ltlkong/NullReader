use super::*;
use crate::model::made_up_formats::{DOC, TEXT_A, TEXT_B};
use crate::model::{CrawlSpec, MapSpec, Reach, Selector, SitemapUse, TaskId};

/// A scrape of `https://a.example/p` in `US`, asking for text-a and doc-a, with one action and one
/// selector.
fn scrape() -> TaskSpec {
    let mut spec = super::super::items::sample::spec(30_000);
    spec.formats = vec![TEXT_A.format, DOC.format];
    spec.actions = vec![Action::Click {
        selector: "#more".into(),
        optional: false,
    }];
    spec.selectors.insert(
        "title".into(),
        Selector {
            css: Some("h1".into()),
            xpath: None,
            attribute: None,
            html: false,
            all: false,
            capture: None,
        },
    );
    spec
}

fn key(spec: &TaskSpec) -> String {
    follow_key(spec).expect("a scrape has a key")
}

#[test]
fn the_same_request_has_the_same_key_whatever_else_its_task_holds() {
    let first = scrape();
    let mut second = scrape();
    second.id = TaskId::from_u128(8);
    second.parent = Some(TaskId::from_u128(70));
    second.deadline_at_ms = 90_000;
    second.created_at_ms = 5_000;
    second.traffic_limit_bytes = 1;
    second.reply_to = Some("planner-1".into());
    second.original_url = "https://a.example/p?utm_source=x".into();
    assert_eq!(key(&first), key(&second));
}

#[test]
fn formats_are_a_set() {
    let mut reordered = scrape();
    reordered.formats = vec![DOC.format, TEXT_A.format, DOC.format];
    assert_eq!(key(&scrape()), key(&reordered));
}

#[test]
fn another_url_country_format_action_or_selector_is_another_request() {
    let base = key(&scrape());
    let mut url = scrape();
    url.url = "https://a.example/q".into();
    let mut country = scrape();
    country.country = "GB".into();
    let mut format = scrape();
    format.formats.push(TEXT_B.format);
    let mut action = scrape();
    action.actions.push(Action::Press {
        key: "Enter".into(),
    });
    let mut selector = scrape();
    selector.selectors.get_mut("title").unwrap().all = true;
    let mut no_selector = scrape();
    no_selector.selectors.clear();
    for other in [url, country, format, action, selector, no_selector] {
        assert_ne!(base, key(&other), "{other:?}");
    }
}

#[test]
fn a_crawl_or_a_map_has_no_key() {
    let reach = Reach {
        under: None,
        include_subdomains: false,
        sitemap: SitemapUse::Include,
    };
    let crawl = TaskSpec {
        type_spec: TaskTypeSpec::Crawl(CrawlSpec {
            limit: 10,
            max_depth: 2,
            include: Vec::new(),
            exclude: Vec::new(),
            reach: reach.clone(),
            ignore_robots: false,
        }),
        ..scrape()
    };
    let map = TaskSpec {
        type_spec: TaskTypeSpec::Map(MapSpec {
            limit: 10,
            search: None,
            reach,
        }),
        ..scrape()
    };
    assert_eq!(follow_key(&crawl), None);
    assert_eq!(follow_key(&map), None);
}
