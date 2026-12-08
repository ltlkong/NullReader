//! The notice lists: what their hiding rules tell of a page's notices, each list compiled on its
//! own.

use doc_markdown::Element;
use nr_shared::seed::fetched::Compiled;
use scraper::Html;

use super::*;
use crate::Pages;
use crate::page::pages::parts;

/// `texts` (address, text) compiled as the parser takes them, each list on its own.
fn compile(texts: &[(String, String)]) -> Compiled<NoticeLists> {
    Compiled::of(texts)
}

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// The page every test asks of: an element of each kind the lists below name.
const PAGE: &str = "<div class=\"subscribe-box\"></div><div aria-label=\"cookies\"></div>\
                    <div class=\"cookie-bar\"></div><p class=\"read\"></p>";

/// The elements of [`PAGE`] that the selectors the lists name for the page select.
fn selected(notices: &PageNotices) -> Vec<String> {
    let html = Html::parse_fragment(PAGE);
    let chosen = notices.selectors();
    html.root_element()
        .descendants()
        .filter_map(scraper::ElementRef::wrap)
        .filter(|element| Element::from(*element).matches_any(&chosen))
        .filter_map(|element| {
            element
                .value()
                .attrs()
                .next()
                .map(|(_, value)| value.to_string())
        })
        .collect()
}

/// The selectors the lists name by `classes` and `id`, by their text.
fn named<'a>(
    notices: &PageNotices,
    classes: impl IntoIterator<Item = &'a str>,
    id: Option<&'a str>,
) -> Vec<String> {
    notices
        .named_by(classes, id)
        .into_iter()
        .map(|place| {
            notices
                .selectors
                .places
                .iter()
                .find(|(_, at)| **at == place)
                .map(|(css, _)| css.clone())
                .expect("a place the lists' set holds")
        })
        .collect()
}

#[test]
fn the_notice_lists_tell_a_pages_notices_by_their_hiding_rules() {
    let text = "##.cookie-bar\n##.consent-wrap > .bar\n##div[aria-label=\"cookies\"]\n\
                news.example##.subscribe-box\nnews.example#@#.cookie-bar\n||consent.example^$script\n";
    let compiled = compile(&[("https://lists.example/n.txt".into(), text.into())]);
    assert_eq!(compiled.compiled, ["https://lists.example/n.txt"]);
    let lists = compiled.lists;
    assert_eq!(lists.unread(), 0);
    let news = lists.page(Some(&url("https://www.news.example/a")));
    assert_eq!(news.selectors().len(), 2);
    assert_eq!(selected(&news), ["subscribe-box", "cookies"]);
    assert!(
        named(&news, ["cookie-bar"], None).is_empty(),
        "lifted on its site"
    );
    let shop = lists.page(Some(&url("https://shop.example/")));
    assert_eq!(selected(&shop), ["cookies"]);
    assert_eq!(named(&shop, ["cookie-bar", "other"], None), [".cookie-bar"]);
    assert_eq!(
        named(&shop, ["consent-wrap"], None),
        [".consent-wrap > .bar"]
    );
    assert!(named(&shop, [], Some("cookie-bar")).is_empty());
    assert!(
        NoticeLists::none()
            .page(Some(&url("https://shop.example/")))
            .selectors()
            .is_empty()
    );
}

#[test]
fn a_page_with_no_address_is_told_the_generic_rules_alone() {
    let text = "##div[aria-label=\"cookies\"]\n##.cookie-bar\nnews.example##.subscribe-box\n";
    let lists = compile(&[("https://lists.example/n.txt".into(), text.into())]).lists;
    let uploaded = lists.page(None);
    assert_eq!(selected(&uploaded), ["cookies"]);
    assert_eq!(named(&uploaded, ["cookie-bar"], None), [".cookie-bar"]);
}

#[test]
fn the_notice_lists_selectors_are_compiled_once_per_write_and_chosen_for_each_page() {
    let text = "##div[aria-label=\"cookies\"]\nnews.example##.subscribe-box\n\
                shop.example#@#div[aria-label=\"cookies\"]\n##p:has(\n";
    let written = || compile(&[("https://lists.example/n.txt".into(), text.into())]).lists;
    let lists = written();
    // Compiled with the lists: each selector the rules name, once.
    assert_eq!(lists.selectors.set.len(), 3);
    let pages = Pages::new(parts(), lists);
    let held = pages.notices.load_full();
    // Every page, and every conversion of one, is given its own choice of that one set.
    let news = pages.leaving_out(Some(&url("https://news.example/a")));
    let shop = pages.leaving_out(Some(&url("https://shop.example/b")));
    let again = pages.leaving_out(Some(&url("https://news.example/a")));
    for leaving in [&news, &shop, &again] {
        assert!(Arc::ptr_eq(&leaving.notices.selectors, &held.selectors));
    }
    assert_eq!(selected(&news.notices), ["subscribe-box", "cookies"]);
    assert!(selected(&shop.notices).is_empty(), "lifted on its site");
    assert_eq!(news.selectors().len(), 2);
    assert_eq!(again.selectors().len(), 2);
    // A new write of the lists is compiled once more, and the pages after it are given their choice
    // of the new set.
    pages.replace_notices(written());
    let after = pages.leaving_out(Some(&url("https://news.example/a")));
    assert!(!Arc::ptr_eq(&after.notices.selectors, &held.selectors));
    assert!(Arc::ptr_eq(
        &after.notices.selectors,
        &pages.notices.load().selectors
    ));
}

#[test]
fn the_notice_lists_count_the_hiding_rules_that_tell_nothing() {
    // The hiding rules that are no CSS the parsers read are counted.
    let text = "##.read\n##div:has-text(Cookies)\n#@#.read\n\
                shop.example##+js(set-constant, x, 1)\n||consent.example^\n";
    let lists = compile(&[("https://lists.example/n.txt".into(), text.into())]).lists;
    assert_eq!(lists.unread(), 1);
    assert_eq!(NoticeLists::none().unread(), 0);
}

#[test]
fn each_notice_list_tells_its_notices_and_lifts_its_own() {
    let compiled = compile(&[
        (
            "https://lists.example/a.txt".into(),
            "##.cookie-bar\nshop.example#@#.cookie-bar\n".into(),
        ),
        (
            "https://lists.example/b.txt".into(),
            "##.cookie-bar\n##.subscribe-box\n".into(),
        ),
    ]);
    assert_eq!(compiled.compiled.len(), 2);
    assert!(compiled.refused.is_empty());
    let lists = compiled.lists;
    let shop = lists.page(Some(&url("https://shop.example/")));
    assert_eq!(
        named(&shop, ["cookie-bar", "subscribe-box"], None),
        [".cookie-bar", ".subscribe-box"],
        "the first list lifts its own rule on the site, the second names it still"
    );
    let other = lists.page(Some(&url("https://other.example/")));
    assert_eq!(
        named(&other, ["cookie-bar"], None),
        [".cookie-bar"],
        "named by each list, told once"
    );
}

#[test]
fn a_list_the_package_fails_on_is_refused_with_what_it_said() {
    let failed = adapt::alone(|| -> u8 { panic!("a rule it cannot read") }).unwrap_err();
    assert!(failed.contains("a rule it cannot read"), "{failed}");
    let failed = adapt::alone(|| -> u8 { std::panic::panic_any(7_u8) }).unwrap_err();
    assert!(failed.contains("saying nothing readable"), "{failed}");
    assert_eq!(adapt::alone(|| 7), Ok(7));
}
