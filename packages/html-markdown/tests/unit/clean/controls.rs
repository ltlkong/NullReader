//! Controls side by side on a line are parted with ` · `.

use crate::support::{fixture, markdown};

/// A post's votes, comments link and Share button.
#[test]
fn a_rows_controls_and_links_are_parted_not_the_words_between_two_controls() {
    let written = fixture(
        "local.test-controls-in-line.html",
        "https://local.test/controls-in-line",
    );
    assert!(
        written.contains(
            "Upvote 2.2K Downvote · [375 Go to comments](https://local.test/comments/1) · Share"
        ),
        "{written}"
    );
    assert!(written.contains("30 votes • 0 comments"), "{written}");
    assert!(
        written
            .contains("Press Save to keep it, or read [the help](https://local.test/help) first."),
        "{written}"
    );
    assert!(!written.contains("Downvote [375"), "{written}");
    assert!(!written.contains("Save ·"), "{written}");
}

/// Elements with a control role are separated.
#[test]
fn controls_are_parted_only_where_white_space_alone_stands_between_them() {
    let written = fixture(
        "local.test-things-in-line.html",
        "https://local.test/things-in-line",
    );
    assert!(
        written.contains("First tab · Second tab · Menu entry"),
        "{written}"
    );
    assert!(
        written.contains("Press Share. Or Save, Keep it."),
        "{written}"
    );
    for parted in [
        "Before the break ·",
        "chance · Right",
        "here ·",
        "Share .",
        "Save ,",
    ] {
        assert!(!written.contains(parted), "{parted}: {written}");
    }
}

#[test]
fn buttons_side_by_side_are_parted_and_a_lone_one_is_not() {
    assert_eq!(
        markdown("<div><button>Like</button> <button>Reply</button> <button>Share</button></div>"),
        "Like · Reply · Share"
    );
    assert_eq!(markdown("<div><button>Like</button></div>"), "Like");
}

#[test]
fn controls_wrapped_in_spans_are_parted_at_their_edges() {
    assert_eq!(
        markdown(
            "<div><span class=\"a\"><button>Save</button></span> \
             <span><a href=\"/more\">More</a></span></div>"
        ),
        "Save · [More](https://example.com/more)"
    );
}

#[test]
fn links_alone_are_not_parted() {
    assert_eq!(
        markdown("<div><a href=\"/a\">One</a> <a href=\"/b\">Two</a></div>"),
        "[One](https://example.com/a) [Two](https://example.com/b)"
    );
}

#[test]
fn a_drop_down_after_its_label_reads_as_its_value() {
    assert_eq!(
        markdown(
            "<div><label for=\"q\">Quantity:</label> <select id=\"q\"><option>1</option>\
             <option>2</option></select> <button>Add to cart</button></div>"
        ),
        "Quantity: 1 Add to cart"
    );
}
