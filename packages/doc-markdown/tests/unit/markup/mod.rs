use url::Url;

use super::shown_html;
use crate::{ParseOptions, ParsedPage};

/// The HTML of what the page `html` shows.
fn shown(html: &str) -> String {
    let url = Url::parse("https://example.com/teas/").unwrap();
    let page = ParsedPage::parse(html, Some(&url), &ParseOptions::default()).unwrap();
    shown_html(&page)
}

#[test]
fn what_markup_and_style_hide_is_left_out_and_the_frame_kept() {
    let html = shown(
        "<html><head><style>.gone { display: none } @media (max-width: 600px) { .wide { display: none } }</style></head>\
         <body><header><a href=\"/\">Home</a></header><nav><a href=\"/teas/\">Teas</a></nav>\
         <main><h1>Green</h1><p class=gone>Old price</p><p hidden>Soon</p>\
         <dialog>Closed</dialog><div popover>Pop</div><input type=hidden name=t value=1>\
         <p class=wide>Wide</p><details><summary>More</summary><p>Folded</p></details></main>\
         <div class=cookie-banner>We use cookies.</div><footer>Terms</footer></body></html>",
    );
    for kept in [
        "<header><a href=\"/\">Home</a></header>",
        "<nav><a href=\"/teas/\">Teas</a></nav>",
        "<h1>Green</h1>",
        "<p class=\"wide\">Wide</p>",
        "<p>Folded</p>",
        "<div class=\"cookie-banner\">We use cookies.</div>",
        "<footer>Terms</footer>",
    ] {
        assert!(html.contains(kept), "{kept} in {html}");
    }
    for left_out in ["Old price", "Soon", "Closed", "Pop", "type=\"hidden\""] {
        assert!(!html.contains(left_out), "{left_out} in {html}");
    }
}

#[test]
fn no_script_style_comment_or_event_handler_is_written() {
    let html = shown(
        "<!DOCTYPE html><html><head><meta charset=windows-1251><title>Teas</title>\
         <meta http-equiv=Content-Type content=\"text/html; charset=windows-1251\">\
         <link rel=canonical href=\"https://example.com/teas/\"><link rel=stylesheet href=a.css>\
         <link rel=modulepreload href=a.js><script>track()</script><noscript>Enable it</noscript></head>\
         <body onload=\"start()\"><!-- a note --><p style=\"color: red\" onclick=\"buy()\" nonce=x>Green</p>\
         <script>more()</script><style>p {}</style></body></html>",
    );
    assert_eq!(
        html,
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Teas</title>\
         <meta content=\"text/html; charset=utf-8\" http-equiv=\"Content-Type\">\
         <link href=\"https://example.com/teas/\" rel=\"canonical\"></head>\
         <body><p>Green</p></body></html>"
    );
}

#[test]
fn a_frame_is_written_in_its_iframes_place_as_the_reading_reads_it() {
    let html = shown(
        "<p>Plans</p><iframe src=\"https://ads.example/\"></iframe>\
         <iframe srcdoc=\"<head><base href='https://widget.example/'><style>p{}</style></head>\
         <body><p onclick='x()'>Rated <a href='reviews'>4.8</a></p><script>x()</script></body>\">\
         </iframe>",
    );
    assert_eq!(
        html,
        "<html><head></head><body><p>Plans</p>\
         <p>Rated <a href=\"https://widget.example/reviews\">4.8</a></p></body></html>"
    );
}

#[test]
fn a_drawing_shown_is_written_whole_and_a_shadow_root_in_its_host() {
    let html = shown(
        "<p>Logo <svg viewBox=\"0 0 1 1\"><title>Tea Co</title><path d=\"M0 0\"/>\
         <script>draw()</script></svg></p>\
         <div><template shadowrootmode=open><b>Within</b><slot></slot></template>Given</div>",
    );
    assert!(
        html.contains(
            "<svg viewBox=\"0 0 1 1\"><title>Tea Co</title><path d=\"M0 0\"></path></svg>"
        ),
        "{html}"
    );
    assert!(!html.contains("draw()"), "{html}");
    assert!(html.contains("<b>Within</b>"), "{html}");
    assert!(html.contains("Given"), "{html}");
    assert!(!html.contains("template"), "{html}");
}
