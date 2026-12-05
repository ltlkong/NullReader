//! Dividers a page draws in a line between two things are written as the mark that parts them.

use crate::support::{fixture, markdown};

/// A thin painted box between two things in a line is ` · `.
#[test]
fn a_line_drawn_between_two_things_parts_them() {
    let written = fixture(
        "local.test-drawn-dividers.html",
        "https://local.test/drawn-dividers",
    );
    for part in [
        "[Style: English Keyboard · Size: 512GB storage · Colour: Midnight](https://local.test/formats) · Verified Purchase",
        "\n\nMidnight colour\n\n",
        "First choice Second choice",
        "Ends with a rule\n\n## Reviews you can trust\n\nAfter the bar.",
    ] {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
    for part in [
        "· Midnight colour",
        "rule ·",
        "·\n",
        "Reviews ·",
        "· Words after the block",
        "Flat rule ·",
    ] {
        assert!(!written.contains(part), "{part:?} in:\n{written}");
    }
}

/// A divider paints: a colour the `background` shorthand names or an image it holds does.
#[test]
fn a_divider_paints_its_line() {
    let line = |style: &str| {
        markdown(&format!(
            "<style>i{{display:inline-block;width:1px;height:12px;{style}}}</style>\
             <p><span>2d ago</span><i></i><span>By a writer</span></p>"
        ))
    };
    for style in [
        "background:#ddd",
        "background:currentcolor no-repeat",
        "background:url(line.png) 0 0",
        "background-color:var(--line)",
    ] {
        assert_eq!(line(style), "2d ago · By a writer", "{style}");
    }
    for style in [
        "background:0 0",
        "background-color:transparent",
        "background-color:rgba(0,0,0,0)",
        "background-color:rgb(0 0 0 / 0%)",
        "background-color:#0000",
        "background:none",
    ] {
        assert_eq!(line(style), "2d ago By a writer", "{style}");
    }
}
