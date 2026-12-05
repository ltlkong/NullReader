//! Images, and those left out as decoration by the HTML alone.

use crate::support::markdown;

#[test]
fn an_image_is_written_with_its_address_and_alternative_text() {
    assert_eq!(
        markdown("<img src=\"/photo.jpg\" alt=\"A  photo\">"),
        "![A photo](https://example.com/photo.jpg)"
    );
}

#[test]
fn an_image_without_alternative_text_is_written_with_none() {
    assert_eq!(
        markdown("<img src=\"photo.jpg\">"),
        "![](https://example.com/dir/photo.jpg)"
    );
}

#[test]
fn a_lazy_image_is_read_from_its_data_address_or_its_source_set() {
    assert_eq!(
        markdown(
            "<img data-src=\"/lazy.jpg\" alt=\"Lazy\"><img srcset=\"/small.jpg 1x, /big.jpg 2x\" alt=\"Set\">"
        ),
        "![Lazy](https://example.com/lazy.jpg) ![Set](https://example.com/small.jpg)"
    );
}

#[test]
fn an_image_with_no_web_address_is_none() {
    assert_eq!(
        markdown("<p>A <img src=\"data:image/gif;base64,R0lGOD\" alt=\"Dot\"> B</p>"),
        "A B"
    );
}

#[test]
fn a_small_image_without_alternative_text_is_left_out() {
    let html = "<p>Rated <img src=\"/star.png\" width=\"16\" height=\"16\"> \
                <img src=\"/dot.png\" style=\"width: 64px\"> \
                <img src=\"/icon.png\" height=\"20px\"> well</p>";
    assert_eq!(markdown(html), "Rated well");
}

#[test]
fn an_image_is_small_only_when_every_side_set_is_small() {
    let html = "<img src=\"/wide.png\" width=\"16\" height=\"300\">\
                <img src=\"/rel.png\" style=\"width: 50%\" height=\"10\">\
                <img src=\"/big.png\" width=\"65\">";
    assert_eq!(
        markdown(html),
        "![](https://example.com/wide.png) ![](https://example.com/rel.png) ![](https://example.com/big.png)"
    );
}

#[test]
fn a_style_set_side_wins_over_the_attribute() {
    let html = "<img src=\"/a.png\" width=\"500\" style=\"width: 20px\"><img src=\"/b.png\" width=\"20\" style=\"width: 500px\">";
    assert_eq!(markdown(html), "![](https://example.com/b.png)");
}

#[test]
fn a_small_image_with_alternative_text_is_kept() {
    assert_eq!(
        markdown("<img src=\"/flag.png\" width=\"16\" alt=\"France\">"),
        "![France](https://example.com/flag.png)"
    );
}

#[test]
fn an_image_repeated_without_alternative_text_is_left_out() {
    let html = "<p>A <img src=\"/sep.png\"> B <img src=\"../sep.png\"> C <img src=\"https://example.com/sep.png\"> D</p>\
                <p><img src=\"/sep.png\" alt=\"Separator\"></p>\
                <p><img src=\"/twice.png\"><img src=\"/twice.png\"></p>";
    assert_eq!(
        markdown(html),
        "A B C D\n\n![Separator](https://example.com/sep.png)\n\n\
         ![](https://example.com/twice.png) ![](https://example.com/twice.png)"
    );
}

#[test]
fn a_link_that_shows_only_a_small_image_is_written_with_its_name() {
    assert_eq!(
        markdown(
            "<a href=\"/home\" aria-label=\"Home page\"><img src=\"/logo.png\" width=\"32\" height=\"32\"></a>"
        ),
        "[Home page](https://example.com/home)"
    );
    assert_eq!(
        markdown("<a href=\"/home\" title=\"Home\"><img src=\"/logo.png\" width=\"32\"></a>"),
        "[Home](https://example.com/home)"
    );
}

#[test]
fn a_link_that_shows_only_a_small_image_without_a_name_is_written_with_the_image() {
    assert_eq!(
        markdown("<a href=\"/home\"><img src=\"/logo.png\" width=\"32\"></a>"),
        "[![](https://example.com/logo.png)](https://example.com/home)"
    );
}

#[test]
fn a_link_that_shows_nothing_is_none() {
    assert_eq!(
        markdown("<p>A<a href=\"/x\" aria-label=\"Empty\"></a>B</p>"),
        "AB"
    );
}

/// A shop's card (a search page).
#[test]
fn an_image_named_by_its_cards_title_is_written_without_that_name() {
    let html = "<div class=\"card\"><div><div><div><img src=\"/tv.jpg\" alt=\"TCL 55 inch 4K  UHD Smart TV\">\
                </div></div></div><a href=\"/tv\"><span>TCL 55 inch 4K UHD smart TV</span></a>\
                <div>$199.00</div></div>";
    assert_eq!(
        markdown(html),
        "![](https://example.com/tv.jpg)\n\n[TCL 55 inch 4K UHD smart TV](https://example.com/tv)\n\n$199.00"
    );
}

/// A news site's card (thehackernews): the story's link around all of it,
/// the photo named by the story's title, which the card's heading shows.
#[test]
fn an_image_in_a_linked_card_named_by_its_heading_is_written_without_that_name() {
    let html = "<a href=\"/story\"><div><div><div><img src=\"/story.jpg\" \
                alt=\"Critical Flaw Enables Code Injection\"></div></div>\
                <h2>Critical Flaw Enables Code Injection</h2><p>A flaw was disclosed.</p></div></a>";
    let written = markdown(html);
    assert!(
        written.contains("![](https://example.com/story.jpg)"),
        "{written}"
    );
    assert!(
        written.contains("## [Critical Flaw Enables Code Injection](https://example.com/story)"),
        "{written}"
    );
}

/// A photo that is all its link shows names the link: its text is kept, whatever the card's title
/// says.
#[test]
fn an_image_that_is_all_its_link_shows_keeps_its_name() {
    let html = "<div><a href=\"/story\"><img src=\"/story.jpg\" alt=\"Critical Flaw Enables Code Injection\"></a>\
                <h2><a href=\"/story\">Critical Flaw Enables Code Injection</a></h2></div>";
    assert_eq!(
        markdown(html),
        "[![Critical Flaw Enables Code Injection](https://example.com/story.jpg)](https://example.com/story)\n\n\
         ## [Critical Flaw Enables Code Injection](https://example.com/story)"
    );
}

/// A short name is no title (`Logo`); a title further up than the card, or on two lines, is
/// another's.
#[test]
fn a_short_name_or_a_title_outside_the_card_is_kept() {
    assert_eq!(
        markdown("<div><img src=\"/a.jpg\" alt=\"Short name\"><p>Short name</p></div>"),
        "![Short name](https://example.com/a.jpg)\n\nShort name"
    );
    let far = "<div><p>A long title of the whole page</p><div><div><div><div>\
               <img src=\"/a.jpg\" alt=\"A long title of the whole page\"></div></div></div></div></div>";
    assert_eq!(
        markdown(far),
        "A long title of the whole page\n\n![A long title of the whole page](https://example.com/a.jpg)"
    );
    let broken = "<div><img src=\"/a.jpg\" alt=\"A long title on two lines\"><p>A long title<br>on two lines</p></div>";
    assert!(
        markdown(broken).starts_with("![A long title on two lines]"),
        "{}",
        markdown(broken)
    );
}
