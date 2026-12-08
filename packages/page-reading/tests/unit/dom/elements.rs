use super::*;
use crate::sample::parse;

/// The page's first element named `tag`.
fn first<'a>(page: &'a ParsedPage, tag: &str) -> ElementRef<'a> {
    elements(page.html().root_element())
        .find(|element| element.value().name() == tag)
        .unwrap()
}

#[test]
fn reads_a_dimension_as_the_html_standard_does() {
    let page = parse(
        "<img width=' 12.5px' height='40%'><video width='x' height='7'></video><audio height=''>",
    );
    let (image, video, audio) = (
        first(&page, "img"),
        first(&page, "video"),
        first(&page, "audio"),
    );
    assert_eq!(declared_dimension(image, "width"), Some(12));
    assert_eq!(declared_dimension(image, "height"), None);
    assert_eq!(declared_dimension(video, "width"), None);
    assert_eq!(declared_dimension(video, "height"), Some(7));
    assert_eq!(declared_dimension(audio, "height"), None);
    assert_eq!(declared_dimension(audio, "width"), None);
}

#[test]
fn a_link_is_declared_in_the_head_or_in_what_the_body_shows() {
    let page = parse(
        "<head><link rel='alternate' title=' Feed '></head>\
         <body><div><link rel='icon'></div><div hidden><link rel='sitemap' title=' '></div></body>",
    );
    let links: Vec<ElementRef<'_>> = elements(page.html().root_element())
        .filter(|element| element.value().name() == "link")
        .collect();
    let declared: Vec<bool> = links
        .iter()
        .map(|link| is_declared_link(&page, *link))
        .collect();
    assert_eq!(declared, [true, true, false]);
    assert_eq!(filled(links[0], "title").as_deref(), Some("Feed"));
    assert_eq!(filled(links[2], "title"), None);
    assert_eq!(filled(links[1], "title"), None);
}

#[test]
fn a_heading_by_its_tag_or_its_role() {
    let page = parse("<h3>a</h3><div role='Heading'>b</div><div>c</div>");
    let divs: Vec<bool> = elements(page.html().root_element())
        .filter(|element| matches!(element.value().name(), "h3" | "div"))
        .map(is_heading)
        .collect();
    assert_eq!(divs, [true, true, false]);
}
