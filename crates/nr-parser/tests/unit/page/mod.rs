//! The page side asked of pages the package parsed.

use doc_markdown::{Options, convert};
use url::Url;

use super::Pages;
use crate::page::pages::{pages, pages_with_list, parsed};

/// The Markdown of `html` at `url` as the page side leaves it out.
fn markdown_at(pages: &Pages, url: &str, html: &str) -> String {
    let url = Url::parse(url).unwrap();
    let leaving = pages.leaving_out(Some(&url));
    let page = parsed(html, &url);
    convert(&page, &Options::default(), &mut leaving.page(&page))
        .expect("a conversion that runs to its end")
}

fn markdown(html: &str) -> String {
    markdown_at(&pages(), "https://site.example/page", html)
}

#[test]
fn the_frame_the_site_marks_is_left_out() {
    let html = "<header><a href=\"/\">Logo</a><nav><a href=\"/a\">About</a></nav></header>\
                <main><h1>Title</h1><p>Body.</p></main>\
                <footer><a href=\"/terms\">Terms</a></footer>";
    assert_eq!(markdown(html), "# Title\n\nBody.");
}

#[test]
fn a_banner_that_shows_a_heading_titles_the_page() {
    let html = "<header><h1>Page title</h1><nav><h2>Menu</h2></nav></header><p>Body.</p>";
    assert_eq!(markdown(html), "# Page title\n\nBody.");
    // A heading in its navigation titles the menu, not the page.
    let html = "<header><nav><h2>Menu</h2></nav></header><p>Body.</p>";
    assert_eq!(markdown(html), "Body.");
}

#[test]
fn a_header_and_footer_of_a_section_are_its_own() {
    let html = "<article><header><p>By a writer</p></header><p>Text.</p>\
                <footer><p>Filed under news</p></footer></article>";
    assert_eq!(markdown(html), "By a writer\n\nText.\n\nFiled under news");
    // Not a footer that names itself the page's.
    let html = "<article><p>Text.</p><div role=\"contentinfo\">Site footer</div></article>";
    assert_eq!(markdown(html), "Text.");
}

#[test]
fn a_navigation_keeps_the_main_content_it_holds() {
    let html = "<nav><ul><li><a href=\"/a\">Menu</a></li></ul>\
                <div><main><p>Body.</p></main></div><p>Aside words</p></nav>";
    assert_eq!(markdown(html), "Body.");
}

#[test]
fn directional_pagination_is_kept_outside_the_page_menu() {
    let out = markdown(
        r#"<nav><a href="/about">About</a></nav><p>Article.</p>
        <div role="navigation"><b><a href="?page=2" rel="next">Next page</a></b></div>"#,
    );
    assert!(
        out.contains("[Next page](https://site.example/page?page=2)"),
        "{out}"
    );
    assert!(!out.contains("About"), "{out}");
}

#[test]
#[expect(
    clippy::format_collect,
    reason = "a test's page, built once from formatted parts"
)]
fn a_navigation_with_a_heading_leading_to_other_sites_is_content() {
    let links: String = ["de", "fr", "ja"]
        .iter()
        .map(|l| format!("<li><a href=\"https://{l}.wiki.example/\">{l}</a></li>"))
        .collect();
    let html = format!("<nav><h2>1,000,000+ articles</h2><ul>{links}</ul></nav><p>Body.</p>");
    let out = markdown(&html);
    assert!(
        out.contains("1,000,000+ articles") && out.contains("[fr]"),
        "{out}"
    );
    // Its own site's links: a menu.
    let html = "<nav><h2>Docs</h2><ul><li><a href=\"/a\">A</a></li><li><a href=\"/b\">B</a></li></ul></nav>\
                <p>Body.</p>";
    assert_eq!(markdown(html), "Body.");
}

#[test]
fn a_sidebar_of_links_is_the_frame_but_not_a_note() {
    let html =
        "<aside><a href=\"/c/1\">Travel</a> <a href=\"/c/2\">Mystery</a></aside><p>Body.</p>";
    assert_eq!(markdown(html), "Body.");
    let html =
        "<aside><p>A note on the method, with <a href=\"/m\">a link</a>.</p></aside><p>Body.</p>";
    assert!(markdown(html).starts_with("A note on the method"));
    // In the main content a sidebar is the content's.
    let html = "<main><p>Body.</p><aside><a href=\"/c/1\">Travel</a></aside></main>";
    assert_eq!(
        markdown(html),
        "Body.\n\n[Travel](https://site.example/c/1)"
    );
}

#[test]
fn a_dialog_over_the_page_is_a_notice() {
    let html = "<main><p>Body text.</p></main>\
                <div class=\"backdrop\"><div role=\"dialog\"><p>We use cookies.</p>\
                <button>Accept</button></div></div>";
    assert_eq!(markdown(html), "Body text.");
}

#[test]
fn a_dialog_the_title_names_or_holding_the_page_is_content() {
    let html = "<html><head><title>Blue Kettle | Shop</title></head><body>\
                <main><p>A listing.</p></main>\
                <div role=\"dialog\"><h2>Blue  kettle</h2><p>Boils fast.</p></div></body></html>";
    assert!(markdown(html).contains("Boils fast."));
    let html = "<body><div role=\"dialog\"><p>All there is.</p></div></body>";
    assert_eq!(markdown(html), "All there is.");
    // A closed one is not shown.
    let html = "<main><p>Body.</p></main><dialog><p>Closed.</p></dialog>";
    assert_eq!(markdown(html), "Body.");
}

#[test]
fn a_page_with_no_main_content_loses_its_lines_of_short_links() {
    let menu =
        "<div><a href=\"/\">Home</a> | <a href=\"/new\">new</a> | <a href=\"/past\">past</a></div>";
    let html = format!("{menu}<p>A story worth reading today.</p>");
    assert_eq!(markdown(&html), "A story worth reading today.");
    // A page that marks its main content has its frame read by its markup.
    let html = format!("{menu}<article><p>A story worth reading today.</p></article>");
    assert!(markdown(&html).starts_with("[Home]"));
}

#[test]
fn the_notice_lists_name_notices_on_every_page_its_site_and_by_class() {
    let text = "##div[data-consent]\nsite.example##.promo\n##.cookie-bar\n##.wrap > .inner\n";
    let pages = pages_with_list(text);
    let html = "<p>Body.</p><div data-consent=\"1\">Consent</div><div class=\"promo\">Promo</div>\
                <div class=\"x cookie-bar\">Cookies</div>\
                <div class=\"wrap\"><p>Kept</p><div class=\"inner\">Inner</div></div>";
    assert_eq!(
        markdown_at(&pages, "https://www.site.example/", html),
        "Body.\n\nKept"
    );
    // Another site keeps its promotion.
    assert!(markdown_at(&pages, "https://other.example/", html).contains("Promo"));
}

#[test]
fn what_the_page_draws_otherwise_is_left_out_with_all_it_holds() {
    // A rolling number: each place holds every digit, of which the page's style sheets show one.
    let place = "<animated-rolling-character><div>&nbsp;</div><div>1</div><div>2</div>\
                 <div>3</div><div>0</div><div>&nbsp;</div></animated-rolling-character>";
    let html = format!(
        "<main><p>Before the count.</p><div id=\"view-count\" aria-label=\"12 views\">\
         <yt-animated-rolling-number><span>{place}{place}</span></yt-animated-rolling-number>\
         <span>views</span></div><p>After the count.</p></main>"
    );
    assert_eq!(
        markdown(&html),
        "Before the count.\n\nviews\n\nAfter the count."
    );
}
