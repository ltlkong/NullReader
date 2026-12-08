use super::*;
use crate::dom::elements::elements;
use crate::sample::parse;

/// The page's first element named `tag`.
fn first<'a>(page: &'a ParsedPage, tag: &str) -> ElementRef<'a> {
    elements(page.html().root_element())
        .find(|element| element.value().name() == tag)
        .unwrap()
}

#[test]
fn what_the_page_does_not_show_is_not_shown() {
    let page = parse(
        r#"<body><div><p hidden>gone</p><p hidden="until-found">found</p>
            <section style="display: none"><b>gone too</b></section><dialog>closed</dialog>
            <dialog open>open</dialog> <p>shown</p></div></body>"#,
    );
    let div = first(&page, "div");
    let words: Vec<String> = shown_children(&page, div)
        .map(|child| child.text().collect::<String>())
        .collect();
    assert_eq!(words, ["found", "open", "shown"]);
}

#[test]
fn passes_over_what_holds_no_content() {
    let page = parse(
        r#"<body><div><script>x()</script><p>a</p><iframe src="/f"></iframe>
            <iframe srcdoc="<p>b</p>"></iframe></div></body>"#,
    );
    let shown: Vec<&str> = shown_children(&page, first(&page, "div"))
        .map(|e| e.value().name())
        .collect();
    assert_eq!(shown, ["p", "iframe"]);
}

#[test]
fn a_frames_body_stands_under_its_iframe_as_the_pages_content() {
    let page = parse(
        "<div><iframe srcdoc=\"<head><title>Widget</title></head>\
         <body><p>Rated excellent</p></body>\">No frames.</iframe></div>",
    );
    let iframe = first(&page, "iframe");
    assert!(shows(&page, iframe));
    let shown: Vec<&str> = shown_children(&page, iframe)
        .map(|child| child.value().name())
        .collect();
    assert_eq!(shown, ["p"]);
    assert_eq!(iframe.text().collect::<String>(), "Rated excellent");
}

#[test]
fn an_iframe_that_writes_no_frame_is_no_content() {
    let page = parse("<div><iframe src=\"https://widget.example/\">No frames.</iframe></div>");
    assert!(!shows(&page, first(&page, "iframe")));
}

#[test]
fn a_drawing_a_drop_down_and_a_formula_hold_no_content() {
    let page = parse(
        "<div><p>a<b>b</b></p><svg><text>c</text></svg><select><option>d</option></select>\
         <math><mi>e</mi></math></div>",
    );
    let div = first(&page, "div");
    let shown: Vec<&str> = shown_children(&page, div)
        .map(|e| e.value().name())
        .collect();
    assert_eq!(shown, ["p"]);
    let below: Vec<&str> = shown_below(&page, div).map(|e| e.value().name()).collect();
    assert_eq!(below.len(), 2);
    assert!(below.contains(&"p") && below.contains(&"b"));
}
