//! The links of pages, with what the parsers' base seed says of where they stand and which lead to
//! the next and previous page.

use bytes::Bytes;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;
use crate::page::pages::parsed;

/// The `links` output of `html`, the page at `url`, as JSON.
fn links_at(url: &str, html: &str) -> Value {
    let page = parsed(html, &Url::parse(url).unwrap());
    let leaving = crate::page::pages::pages().leaving_out(page.url());
    let mut reading = leaving.page(&page);
    serde_json::from_slice(&of_page(&page, &mut reading).to_json()).unwrap()
}

fn links(html: &str) -> Value {
    links_at("https://site.example/list", html)
}

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/parsers/links/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The link to `url` in an output.
fn link<'a>(out: &'a Value, url: &str) -> &'a Value {
    out["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|link| link["url"] == url)
        .unwrap_or_else(|| panic!("no link to {url} in {out:#}"))
}

/// The addresses of an output's links, in order.
fn urls(out: &Value) -> Vec<&str> {
    out["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| link["url"].as_str().unwrap())
        .collect()
}

/// A page with no address (a file uploaded): its links written whole alone, each another site's.
#[test]
fn a_page_with_no_address_lists_only_its_absolute_web_links() {
    let page = doc_markdown::ParsedPage::parse(
        "<a href=\"/plans\">Plans</a><a href=\"docs/next.html\">Next</a>\
         <a href=\"https://site.example/a#top\">A</a><a href=\"mailto:a@site.example\">Mail</a>\
         <a href=\"http://other.example/b\">B</a>",
        None,
        &doc_markdown::ParseOptions::default(),
    )
    .unwrap();
    let leaving = crate::page::pages::pages().leaving_out(page.url());
    let mut reading = leaving.page(&page);
    let out: Value = serde_json::from_slice(&of_page(&page, &mut reading).to_json()).unwrap();
    assert_eq!(
        urls(&out),
        ["https://site.example/a", "http://other.example/b"]
    );
    assert_eq!(link(&out, "https://site.example/a")["site"], "external");
    assert_eq!(link(&out, "http://other.example/b")["site"], "external");
}

/// Another site's widget read into an iframe with a base of its own.
#[test]
fn a_frames_links_are_the_pages_resolved_against_its_own_base() {
    let out = links(
        "<a href=\"/plans\">Plans</a><iframe srcdoc=\"<head>\
         <base href=&quot;https://widget.example/reviews/&quot;></head>\
         <body><a href=&quot;all&quot;>Read all reviews</a></body>\"></iframe>",
    );
    assert_eq!(
        urls(&out),
        [
            "https://site.example/plans",
            "https://widget.example/reviews/all"
        ]
    );
    assert_eq!(
        link(&out, "https://widget.example/reviews/all"),
        &json!({
            "url": "https://widget.example/reviews/all",
            "text": "Read all reviews",
            "rel": [],
            "site": "external",
            "places": ["content"],
            "paging": null,
        })
    );
}

#[test]
fn a_book_marks_its_next_chapter_rel_next_its_table_of_contents_is_its_navigation() {
    let out = links_at(
        "https://docs.example/book/",
        &fixture("local.test-book-rel-next.html"),
    );
    let book = "https://docs.example/book/";
    assert_eq!(
        urls(&out),
        [
            format!("{book}title-page.html"),
            format!("{book}foreword.html"),
            format!("{book}ch00-00-introduction.html"),
            format!("{book}ch01-00-getting-started.html"),
            format!("{book}ch01-01-installation.html"),
            format!("{book}ch01-02-hello-world.html"),
            format!("{book}ch01-03-hello-tools.html"),
            format!("{book}print.html"),
            "https://code.example/org/book".into(),
            book.into(),
            format!("{book}appendix-05-editions.html"),
            "https://docs.example/stable/book/".into(),
            format!("{book}appendix-06-translation.html"),
            "https://publisher.example/example-book-3rd-edition".into(),
            "https://book.university.example/".into(),
        ]
    );
    // The next chapter: first linked from the table of contents, then by the two links marked
    // `rel="next"`.
    assert_eq!(
        link(&out, &format!("{book}foreword.html")),
        &json!({
            "url": format!("{book}foreword.html"),
            "text": "Foreword",
            "rel": ["next", "prefetch"],
            "site": "internal",
            "places": ["navigation"],
            "paging": "next",
        })
    );
    assert_eq!(out["next"], format!("{book}foreword.html"));
    assert_eq!(out["previous"], Value::Null);
    // A chapter linked from the table of contents and from the text.
    let installation = link(&out, &format!("{book}ch01-01-installation.html"));
    assert_eq!(installation["text"], "1.1. Installation");
    assert_eq!(installation["places"], json!(["navigation", "content"]));
    // An icon's link is named by its label; another site is external.
    let repository = link(&out, "https://code.example/org/book");
    assert_eq!(repository["text"], "Git repository");
    assert_eq!(repository["site"], "external");
    assert_eq!(repository["places"], json!(["content"]));
    // The heading's anchor is the page itself, which is no next page.
    let itself = link(&out, book);
    assert_eq!(itself["text"], "The Example Book");
    assert_eq!(itself["paging"], Value::Null);
    assert_eq!(
        link(&out, "https://docs.example/stable/book/")["site"],
        "internal"
    );
    assert_eq!(
        link(&out, "https://book.university.example/")["site"],
        "external"
    );
}

#[test]
fn a_section_marks_its_current_page_and_the_next_is_the_number_after_it() {
    let page = "https://news.example/section/health";
    let out = links_at(page, &fixture("local.test-numbers.html"));
    for number in 3..=10 {
        let url = format!("{page}?page={number}");
        assert_eq!(link(&out, &url)["paging"], Value::Null, "{url}");
        assert_eq!(link(&out, &url)["places"], json!(["navigation"]), "{url}");
    }
    let two = link(&out, &format!("{page}?page=2"));
    assert_eq!(two["text"], "2");
    assert_eq!(two["paging"], "next");
    assert_eq!(out["next"], format!("{page}?page=2"));
    assert_eq!(out["previous"], Value::Null);
    // The current page is the page itself, first linked by the masthead's "Skip to content", then
    // by the pager.
    let itself = link(&out, page);
    assert_eq!(itself["text"], "Skip to content");
    assert_eq!(itself["places"], json!(["header", "navigation"]));
    assert_eq!(itself["paging"], Value::Null);
    // The masthead shows no heading: the page's banner.
    assert_eq!(
        link(&out, "https://news.example/")["places"],
        json!(["header"])
    );
    assert_eq!(
        link(&out, "https://news.example/")["text"],
        "The Daily Example homepage"
    );
    // The section's own header holds its navigation; its stories are content.
    assert_eq!(
        link(&out, "https://news.example/section/health/policy")["places"],
        json!(["navigation"])
    );
    let story = link(
        &out,
        "https://news.example/2026/11/25/stories/family-care.html",
    );
    assert_eq!(story["places"], json!(["content"]));
    assert_eq!(story["site"], "internal");
}

#[test]
fn a_pager_with_a_label_alone_marks_its_next_page() {
    let page = "https://shop.example/search?q=copper+kettle";
    let out = links_at(page, &fixture("local.test-label.html"));
    let next = "https://shop.example/search?q=copper+kettle&ref=pagination&page=2";
    assert_eq!(
        out,
        json!({
            "links": [{
                "url": next,
                "text": "Next",
                "rel": [],
                "site": "internal",
                "places": ["navigation"],
                "paging": "next",
            }],
            "next": next,
            "previous": null,
        })
    );
}

#[test]
fn a_page_linked_by_its_label_and_its_number_is_one_link() {
    let page = "https://shop.example/search?q=copper+kettle";
    let out = links_at(page, &fixture("local.test-label-and-numbers.html"));
    let at =
        |n: u32| format!("https://shop.example/search?q=copper+kettle&ref=pagination&page={n}");
    assert_eq!(urls(&out), [at(2), at(1), at(3), at(4), at(5), at(6)]);
    let two = link(&out, &at(2));
    assert_eq!(two["text"], "Next");
    assert_eq!(two["paging"], "next");
    assert_eq!(link(&out, &at(1))["paging"], Value::Null);
    assert_eq!(link(&out, &at(6))["rel"], json!(["nofollow"]));
    assert_eq!(out["next"], at(2));
    assert_eq!(out["previous"], Value::Null);
}

#[test]
fn the_heads_declared_pages_come_before_a_link_to_them() {
    let out = links(
        "<html><head><link rel=\"next\" href=\"/list?page=3\">\
         <link rel=\"prev\" href=\"/list?page=1\"></head>\
         <body><a href=\"/list?page=2\" rel=\"next\">Next</a></body></html>",
    );
    assert_eq!(out["next"], "https://site.example/list?page=3");
    assert_eq!(out["previous"], "https://site.example/list?page=1");
    assert_eq!(
        link(&out, "https://site.example/list?page=2")["paging"],
        "next"
    );
}

#[test]
fn a_label_names_its_page_by_its_words_whole_in_any_case_or_by_arrows() {
    let out = links(
        "<main><a href=\"/p/2\">WEITER</a> <a href=\"/p/0\">‹ Previous</a> \
         <a href=\"/p/9\">Next steps</a> <a href=\"/p/3\"> » </a> <a href=\"/p/4\">下一页</a> \
         <a href=\"/p/5\"><span>Next</span> <span>page</span></a></main>",
    );
    let paging = |path: &str| link(&out, &format!("https://site.example{path}"))["paging"].clone();
    assert_eq!(paging("/p/2"), "next");
    assert_eq!(paging("/p/0"), "previous");
    assert_eq!(paging("/p/9"), Value::Null);
    assert_eq!(paging("/p/3"), "next");
    assert_eq!(paging("/p/4"), "next");
    assert_eq!(paging("/p/5"), "next");
    // The first link to each.
    assert_eq!(out["next"], "https://site.example/p/2");
    assert_eq!(out["previous"], "https://site.example/p/0");
}

#[test]
fn the_pagers_numbers_beside_its_current_page_are_the_next_and_previous() {
    let out = links_at(
        "https://site.example/p/3",
        "<nav><a href=\"/p/1\" aria-current=\"false\">1</a><a href=\"/p/2\">2</a>\
         <a href=\"/p/3\" aria-current=\"page\">3</a><a href=\"/p/4\">4</a></nav>",
    );
    let paging = |path: &str| link(&out, &format!("https://site.example{path}"))["paging"].clone();
    assert_eq!(paging("/p/1"), Value::Null);
    assert_eq!(paging("/p/2"), "previous");
    assert_eq!(paging("/p/3"), Value::Null);
    assert_eq!(paging("/p/4"), "next");
    // A current page that is no link, in the nearest block holding a numbered link.
    let out = links(
        "<div><a href=\"/q/9\">9</a><ul><li><a href=\"/q/1\">1</a></li>\
         <li><span aria-current=\"true\"> 2 </span></li><li><a href=\"/q/3\">3</a></li></ul></div>",
    );
    assert_eq!(out["next"], "https://site.example/q/3");
    assert_eq!(out["previous"], "https://site.example/q/1");
}

#[test]
fn every_page_once_its_first_label_its_places_and_its_rel_tokens_each_once() {
    let out = links(
        "<header><a href=\"/item#top\"><img src=\"i.png\" alt=\" Item \"></a></header>\
         <main><a href=\"/item#reviews\" rel=\"Nofollow  NOFOLLOW\">Reviews</a>\
         <a href=\"/item\" rel=\"external\" title=\"t\">Item again</a></main>",
    );
    assert_eq!(
        out["links"],
        json!([{
            "url": "https://site.example/item",
            "text": "Item",
            "rel": ["nofollow", "external"],
            "site": "internal",
            "places": ["header", "content"],
            "paging": null,
        }])
    );
    // An unlabelled link takes the next label given.
    let out = links("<a href=\"/x\"><img src=\"x.png\" alt=\"\"></a><a href=\"/x\">X</a>");
    assert_eq!(link(&out, "https://site.example/x")["text"], "X");
    // The name a link is read out by: its aria-label, an image's alt, its title.
    let out = links(
        "<a href=\"/a\" aria-label=\" Aria \" title=\"T\"><img alt=\"Alt\"></a>\
         <a href=\"/b\" title=\"T\"><img alt=\"Alt\"></a><a href=\"/c\" title=\" T \"></a>",
    );
    assert_eq!(link(&out, "https://site.example/a")["text"], "Aria");
    assert_eq!(link(&out, "https://site.example/b")["text"], "Alt");
    assert_eq!(link(&out, "https://site.example/c")["text"], "T");
    // What the page draws otherwise than its markup says is no part of a label.
    let out = links(
        "<a href=\"/v\">Seen <yt-animated-rolling-number><div>0</div><div>1</div>\
         </yt-animated-rolling-number> times</a>\
         <a href=\"/w\" aria-label=\"Watch\"><yt-animated-rolling-number><div>2</div>\
         </yt-animated-rolling-number></a>",
    );
    assert_eq!(link(&out, "https://site.example/v")["text"], "Seen times");
    assert_eq!(link(&out, "https://site.example/w")["text"], "Watch");
}

#[test]
fn only_web_addresses_of_the_pages_links_are_its_links() {
    let out = links(
        "<base href=\"https://cdn.example/dir/\"><a href=\"x\">X</a>\
         <a href=\"/#/deals\">Deals</a><a href=\"mailto:a@b.example\">Mail</a>\
         <a href=\"javascript:void(0)\">Script</a><a>No address</a>\
         <svg><a href=\"/drawn\">Drawn</a></svg><template><a href=\"/kept\">Kept</a></template>\
         <map><area href=\"/region\" alt=\"Region\"></map>\
         <link rel=\"stylesheet\" href=\"/s.css\">",
    );
    assert_eq!(
        urls(&out),
        [
            "https://cdn.example/dir/x",
            "https://cdn.example/#/deals",
            "https://cdn.example/region"
        ]
    );
    assert_eq!(link(&out, "https://cdn.example/dir/x")["site"], "external");
}

#[test]
fn a_link_to_the_page_itself_is_no_next_page() {
    // A carousel's "Next" (igrsup.gov.in's home page).
    let out = links(
        "<div id=\"myCarousel\"><a class=\"right carousel-control\" href=\"#myCarousel\" \
         role=\"button\" data-slide=\"next\"><span class=\"sr-only\">Next</span></a></div>",
    );
    assert_eq!(
        link(&out, "https://site.example/list")["paging"],
        Value::Null
    );
    assert_eq!(out["next"], Value::Null);
}

#[test]
fn a_site_is_its_scheme_and_registrable_domain() {
    let out = links_at(
        "https://www.example.co.uk/list",
        "<a href=\"https://shop.example.co.uk/\">Shop</a><a href=\"http://www.example.co.uk/\">Plain</a>\
         <a href=\"https://other.co.uk/\">Other</a>",
    );
    assert_eq!(
        link(&out, "https://shop.example.co.uk/")["site"],
        "internal"
    );
    assert_eq!(link(&out, "http://www.example.co.uk/")["site"], "external");
    assert_eq!(link(&out, "https://other.co.uk/")["site"], "external");
    // An address names a machine: it is its own site.
    let out = links_at(
        "http://10.0.0.5/",
        "<a href=\"http://192.168.0.5/\">Other</a><a href=\"http://10.0.0.5:8080/\">Same</a>",
    );
    assert_eq!(link(&out, "http://192.168.0.5/")["site"], "external");
    assert_eq!(link(&out, "http://10.0.0.5:8080/")["site"], "internal");
}

#[test]
fn a_link_stands_where_the_pages_own_marking_says() {
    let out = links(
        "<header><a href=\"/logo\">Logo</a><nav><a href=\"/menu\">Menu</a></nav></header>\
         <main><p><a href=\"/story\">Story</a></p>\
         <aside><a href=\"/related\">Related</a></aside>\
         <article><header><a href=\"/writer\">By a writer</a></header></article></main>\
         <aside><a href=\"/c/1\">Travel</a> <a href=\"/c/2\">Mystery</a></aside>\
         <footer><a href=\"/terms\">Terms</a><nav><a href=\"/map\">Site map</a></nav></footer>\
         <p><a href=\"/menu\">The menu again</a></p>",
    );
    let places = |path: &str| link(&out, &format!("https://site.example{path}"))["places"].clone();
    assert_eq!(places("/logo"), json!(["header"]));
    // The nearest marking: a navigation in the banner or the footer.
    assert_eq!(places("/menu"), json!(["navigation", "content"]));
    assert_eq!(places("/map"), json!(["navigation"]));
    assert_eq!(places("/story"), json!(["content"]));
    // A sidebar in the main content, and an article's header, are content.
    assert_eq!(places("/related"), json!(["content"]));
    assert_eq!(places("/writer"), json!(["content"]));
    assert_eq!(places("/c/1"), json!(["aside"]));
    assert_eq!(places("/terms"), json!(["footer"]));
    // A banner that titles the page is content; a navigation that holds the main content keeps it.
    let out = links(
        "<header><h1>Title</h1><a href=\"/home\">Home</a></header>\
         <nav><a href=\"/menu\">Menu</a><main><a href=\"/story\">Story</a></main></nav>\
         <div role=\"dialog\"><a href=\"/accept\">Accept</a></div>",
    );
    let places = |path: &str| link(&out, &format!("https://site.example{path}"))["places"].clone();
    assert_eq!(places("/home"), json!(["content"]));
    assert_eq!(places("/menu"), json!(["navigation"]));
    assert_eq!(places("/story"), json!(["content"]));
    // A dialog over the page is no part of its frame.
    assert_eq!(places("/accept"), json!(["content"]));
}

fn document(body: Vec<u8>, charset: Option<&str>) -> Document {
    Document {
        sheets: Vec::new(),
        url: Some(Url::parse("https://site.example/news").unwrap()),
        kind: nr_shared::model::ContentKind::from_static("html"),
        charset: charset.map(String::from),
        formats: vec![LINKS.format],
        body: Bytes::from(body),
        snapshots: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: crate::Stop::new(CancellationToken::new()),
    }
}

async fn links_of(doc: Document) -> serde_json::Value {
    let (sink, mut collected) = crate::interfaces::sink::sink();
    // Sinks are bounded: drain while the conversion runs.
    let mut out = crate::Outputs::default();
    out.insert(LINKS.format, sink);
    let page = DocumentPage::new(&doc, false);
    let (done, bytes) = tokio::join!(
        LinksParser.convert(doc, Some(page), out),
        collected.collect()
    );
    done.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// "Далее" ("further", a pager's next) in windows-1251.
const FURTHER_1251: &[u8] = b"\xC4\xE0\xEB\xE5\xE5";

#[tokio::test]
async fn reads_the_document_by_the_charset_its_reply_named() {
    let html = [
        b"<nav><a href=\"/news?page=2\">".as_slice(),
        FURTHER_1251,
        b"</a></nav>",
    ]
    .concat();
    let out = links_of(document(html.clone(), Some("windows-1251"))).await;
    assert_eq!(out["links"][0]["text"], "Далее");
    assert_eq!(out["next"], "https://site.example/news?page=2");
    // Read as UTF-8, its label is no word.
    let out = links_of(document(html, None)).await;
    assert_eq!(out["next"], serde_json::Value::Null);
}
