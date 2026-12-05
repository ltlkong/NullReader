//! Frames a page writes into its iframes (`srcdoc`).

use crate::support::{self, PAGE, markdown};
use html_markdown::{KeepAll, Options, StyledPage, html_as_written, read_frames};
use scraper::{Html, Selector};

/// A reviews widget: another site's widget, its document written into its iframe with a base of its
/// own address.
#[test]
fn a_frame_is_read_in_its_iframes_place() {
    assert_eq!(
        markdown(
            "<p>Plans</p><div><iframe src=\"https://widget.example/reviews\" \
             srcdoc=\"<html><head><base href=&quot;https://widget.example/reviews/&quot;>\
             <title>Widget</title><style>p { display: none }</style></head>\
             <body><p>Rated <a href=&quot;all&quot;>Excellent</a></p></body></html>\">\
             Your browser draws no frames.</iframe></div><p>After</p>"
        ),
        "Plans\n\nRated [Excellent](https://widget.example/reviews/all)\n\nAfter"
    );
}

#[test]
fn a_frame_with_no_base_of_its_own_resolves_against_the_pages() {
    assert_eq!(
        markdown("<iframe srcdoc=\"<p><a href=&quot;/plans&quot;>Plans</a></p>\"></iframe>"),
        "[Plans](https://example.com/plans)"
    );
}

#[test]
fn a_frame_in_a_frame_is_read_into_it() {
    assert_eq!(
        markdown(
            "<iframe srcdoc=\"<p>Outer</p><iframe srcdoc=&quot;<p>Inner</p>&quot;>\
             </iframe>\"></iframe>"
        ),
        "Outer\n\nInner"
    );
}

#[test]
fn an_iframe_that_writes_no_frame_shows_nothing() {
    assert_eq!(
        markdown(
            "<p>Text</p><iframe src=\"https://widget.example/\">Your browser draws no frames.</iframe>"
        ),
        "Text"
    );
}

#[test]
fn a_frame_a_template_keeps_for_later_is_not_read() {
    let mut html =
        Html::parse_document("<template><iframe srcdoc=\"<p>Later</p>\"></iframe></template>");
    read_frames(&mut html);
    let paragraph = Selector::parse("p").expect("a selector");
    assert_eq!(html.select(&paragraph).count(), 0);
}

#[test]
fn a_frames_addresses_are_made_absolute_against_its_own_base() {
    let mut html = Html::parse_document(
        "<iframe srcdoc=\"<head><base href=&quot;https://widget.example/a/&quot;></head>\
         <body><img src=&quot;one.png&quot; srcset=&quot;one.png 1x, two.png 2x&quot; \
         data-src=&quot;lazy.png&quot;><video poster=&quot;still.jpg&quot;></video>\
         <a href=&quot;javascript:void(0)&quot;>Open</a></body>\"></iframe>",
    );
    read_frames(&mut html);
    let attr = |selector: &str, name: &str| -> String {
        let selector = Selector::parse(selector).expect("a selector");
        html.select(&selector)
            .next()
            .and_then(|element| element.attr(name))
            .expect("the attribute")
            .to_string()
    };
    assert_eq!(
        attr("iframe > img", "src"),
        "https://widget.example/a/one.png"
    );
    assert_eq!(
        attr("iframe > img", "srcset"),
        "https://widget.example/a/one.png 1x, https://widget.example/a/two.png 2x"
    );
    assert_eq!(
        attr("iframe > img", "data-src"),
        "https://widget.example/a/lazy.png"
    );
    assert_eq!(
        attr("iframe > video", "poster"),
        "https://widget.example/a/still.jpg"
    );
    assert_eq!(attr("iframe > a", "href"), "javascript:void(0)");
    // The frame's head is not kept.
    let base = Selector::parse("base").expect("a selector");
    assert_eq!(html.select(&base).count(), 0);
}

#[test]
fn a_frames_words_are_the_pages_to_how_it_looks() {
    let page = support::parsed(
        "<p>Page</p><iframe srcdoc=\"<p>Framed</p>\"></iframe>",
        PAGE,
    );
    let styled =
        StyledPage::read(&page, &Options::default(), &mut KeepAll).expect("a reading to its end");
    let texts: Vec<&str> = styled.texts().map(|(_, text)| text).collect();
    assert_eq!(texts, ["Page", "Framed"]);
}

#[test]
fn an_element_is_written_as_the_page_wrote_it() {
    let mut html = Html::parse_document(
        "<div id=\"shop\"><p>Plans</p><iframe title=\"Reviews\" \
         srcdoc=\"<p>Rated <iframe srcdoc=&quot;<b>Inner</b>&quot;></iframe></p>\">\
         No frames.</iframe><p>After</p></div>",
    );
    read_frames(&mut html);
    let written = |selector: &str| -> String {
        let selector = Selector::parse(selector).expect("a selector");
        html_as_written(html.select(&selector).next().expect("the element"))
    };
    // Its attributes in the order the parsed tree keeps them, by name.
    let iframe = "<iframe srcdoc=\"&lt;p&gt;Rated &lt;iframe \
                  srcdoc=&quot;&lt;b&gt;Inner&lt;/b&gt;&quot;&gt;&lt;/iframe&gt;&lt;/p&gt;\" \
                  title=\"Reviews\"></iframe>";
    // The frame's content, read under its iframe, is not written twice.
    assert_eq!(
        written("#shop"),
        format!("<div id=\"shop\"><p>Plans</p>{iframe}<p>After</p></div>")
    );
    // An element of the frame is written as its frame wrote it, its own frame with its `srcdoc`
    // too.
    assert_eq!(
        written("iframe > p"),
        "<p>Rated <iframe srcdoc=\"&lt;b&gt;Inner&lt;/b&gt;\"></iframe></p>"
    );
}
