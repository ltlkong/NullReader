//! What an element's own style hides beside `display: none`.

use crate::support::markdown;

#[test]
fn an_inline_visibility_hidden_hides_an_element_and_what_it_holds() {
    assert_eq!(
        markdown(
            "<p>Shown</p><div style=\"visibility:hidden\"><p>Hidden</p><span>Held</span></div>\
             <p style=\"VISIBILITY: Collapse\">Collapsed</p><p style=\"visibility: visible\">Visible</p>"
        ),
        "Shown\n\nVisible"
    );
}

/// A visible child of a hidden parent is shown; the parent's own words are not.
#[test]
fn a_visible_element_inside_a_hidden_one_is_shown_without_the_hidden_ones_words() {
    assert_eq!(
        markdown(
            "<div style=\"visibility:hidden\">Hidden <span style=\"visibility:visible\">Shown</span>\
             <em>Inherited</em></div>"
        ),
        "Shown"
    );
}

/// The size is read as CSS reads numbers.
#[test]
fn a_box_of_at_most_one_px_that_clips_its_words_is_hidden() {
    let clipped = |size: &str| {
        markdown(&format!(
            "<div><div style=\"width: {size}; height: {size}; overflow: hidden\">a</div>b</div>"
        )) == "b"
    };
    assert!(clipped("1px"));
    assert!(clipped("+1px"));
    assert!(clipped("1e0px"));
    assert!(clipped("0"));
    assert!(!clipped("2px"));
    assert!(!clipped("1em"));
}

/// Words in their line are no box.
#[test]
fn words_in_their_line_are_no_box_to_clip_until_set_out_of_it() {
    assert_eq!(
        markdown("<p>A <span style=\"width:1px;height:1px;overflow:hidden\">kept</span> B</p>"),
        "A kept B"
    );
    assert_eq!(
        markdown(
            "<p>Before</p><span style=\"position: absolute; border: 0; width: 1px; height: 1px; \
             padding: 0px; margin: -1px; overflow: hidden; clip: rect(0, 0, 0, 0)\">\
             <h2>Account Hub</h2></span><p>After</p>"
        ),
        "Before\n\nAfter"
    );
}

#[test]
fn a_clip_that_leaves_nothing_hides_an_element_whatever_its_size() {
    for style in [
        "clip-path: inset(50%)",
        "clip-path: circle(0)",
        "clip-path: ellipse(0 0px)",
        "position: absolute; clip: rect(0 0 0 0)",
        "position: fixed; clip: rect(5px, 10px, 5px, 0)",
    ] {
        assert_eq!(
            markdown(&format!("<p style=\"{style}\">Clipped</p><p>Kept</p>")),
            "Kept",
            "{style}"
        );
    }
    for style in [
        "clip-path: inset(10%)",
        "clip: rect(0 0 0 0)",
        "position: absolute; clip: rect(0 10px 10px 0)",
    ] {
        assert_eq!(
            markdown(&format!("<p style=\"{style}\">Drawn</p>")),
            "Drawn",
            "{style}"
        );
    }
}
