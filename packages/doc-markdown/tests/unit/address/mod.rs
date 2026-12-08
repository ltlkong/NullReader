//! The addresses a page writes, read as a browser reads them.

use doc_markdown::address::{base_href, base_of, image_address, link_address, web_address};
use scraper::{Html, Selector};
use url::Url;

fn base() -> Url {
    Url::parse("https://site.example/dir/page").expect("an address")
}

#[test]
fn a_web_address_is_resolved_against_the_base_and_only_the_webs_kept() {
    let at = |written: &str| web_address(written, Some(&base())).map(String::from);
    assert_eq!(
        at("  next?p=2 ").as_deref(),
        Some("https://site.example/dir/next?p=2")
    );
    assert_eq!(at("/x").as_deref(), Some("https://site.example/x"));
    assert_eq!(
        at("#top").as_deref(),
        Some("https://site.example/dir/page#top")
    );
    assert_eq!(
        at("//cdn.example/a").as_deref(),
        Some("https://cdn.example/a")
    );
    for other in [
        "",
        "  ",
        "mailto:a@b.example",
        "javascript:void(0)",
        "tel:+1",
        "data:text/html,x",
    ] {
        assert_eq!(at(other), None, "{other}");
    }
}

#[test]
fn a_link_address_is_any_a_reader_can_follow() {
    let at = |written: &str| link_address(written, Some(&base())).map(String::from);
    assert_eq!(
        at("mailto:a@b.example").as_deref(),
        Some("mailto:a@b.example")
    );
    assert_eq!(at("tel:+1").as_deref(), Some("tel:+1"));
    assert_eq!(at("/x").as_deref(), Some("https://site.example/x"));
    for other in [
        "",
        "#top",
        "javascript:void(0)",
        "data:text/html,x",
        "blob:x",
    ] {
        assert_eq!(at(other), None, "{other}");
    }
}

#[test]
fn the_base_is_the_first_base_element_with_an_address() {
    let html = Html::parse_document(
        r#"<head><base target="_blank"><base href="/root/"><base href="/other/"></head>"#,
    );
    assert_eq!(base_href(&html), Some("/root/"));
    assert_eq!(
        base_of(&html, Some(&base())).as_ref().map(Url::as_str),
        Some("https://site.example/root/")
    );
    let script = Html::parse_document(r#"<head><base href="javascript:x()"></head>"#);
    assert_eq!(base_of(&script, Some(&base())), Some(base()));
}

#[test]
fn with_no_address_the_base_is_a_base_element_that_writes_one_whole() {
    let relative = Html::parse_document(r#"<head><base href="/root/"></head>"#);
    assert_eq!(base_of(&relative, None), None);
    let whole = Html::parse_document(r#"<head><base href=" https://site.example/root/ "></head>"#);
    assert_eq!(
        base_of(&whole, None).as_ref().map(Url::as_str),
        Some("https://site.example/root/")
    );
    let script = Html::parse_document(r#"<head><base href="javascript:x()"></head>"#);
    assert_eq!(base_of(&script, None), None);
}

#[test]
fn with_no_base_only_an_address_written_whole_is_one() {
    assert_eq!(
        web_address(" https://site.example/a ", None)
            .map(String::from)
            .as_deref(),
        Some("https://site.example/a")
    );
    assert_eq!(
        link_address("mailto:a@b.example", None)
            .map(String::from)
            .as_deref(),
        Some("mailto:a@b.example")
    );
    for relative in ["next", "/x", "//cdn.example/a", "#top"] {
        assert_eq!(web_address(relative, None), None, "{relative}");
        assert_eq!(link_address(relative, None), None, "{relative}");
    }
}

#[test]
fn an_image_is_read_from_its_source_then_a_lazy_loaders_then_its_srcset() {
    let image = |html: &str| {
        let page = Html::parse_fragment(html);
        let img = page
            .select(&Selector::parse("img").expect("a selector"))
            .next()
            .expect("an image");
        image_address(img.value(), Some(&base())).map(String::from)
    };
    assert_eq!(
        image(r#"<img src="a.png" data-src="b.png">"#).as_deref(),
        Some("https://site.example/dir/a.png")
    );
    assert_eq!(
        image(r##"<img src="#" data-lazy-src="b.png">"##).as_deref(),
        Some("https://site.example/dir/b.png")
    );
    assert_eq!(
        image(r#"<img srcset="small.png 1x, big.png 2x">"#).as_deref(),
        Some("https://site.example/dir/small.png")
    );
    assert_eq!(image(r#"<img src="data:image/png;base64,x">"#), None);
}
