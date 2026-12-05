//! How a page's elements look ([`StyledPage`]).

use std::collections::HashMap;

use html_markdown::{Colour, KeepAll, Options, ParseOptions, ParsedPage, StyledPage};
use url::Url;

/// The colour and the font size of each text a page shows, by its text.
fn looks_of(html: &str) -> HashMap<String, (Option<String>, Option<f32>)> {
    let url = Url::parse("https://example.com/").expect("an address");
    let looks = ParseOptions {
        looks: true,
        ..ParseOptions::default()
    };
    let page = ParsedPage::parse(html, &url, &looks).expect("a parse to its end");
    let styled =
        StyledPage::read(&page, &Options::default(), &mut KeepAll).expect("a page read to its end");
    styled
        .texts()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(element, text)| {
            let look = styled.look(element).expect("a look for each element shown");
            (
                text.trim().to_string(),
                (look.color().map(|colour| colour.hex()), look.font_size_px()),
            )
        })
        .collect()
}

#[test]
fn custom_properties_inherit_and_fall_back() {
    let looks = looks_of(
        "<style>
        :root { --ink: #102030; --size: 20px }
        section { --ink: #405060 }
        p { color: var(--ink); font-size: var(--size) }
        .fallback { color: var(--missing, var(--also-missing, rgb(1 2 3))) }
        .cycle { --a: var(--b); --b: var(--a); color: var(--a, #fff) }
        </style>
        <p>One</p>
        <section><p>Two</p><p class=\"fallback\">Three</p><p class=\"cycle\">Four</p></section>
        <div style=\"--ink: teal\"><span><p>Five</p></span></div>",
    );
    let colour = |text: &str| looks[text].0.as_deref();
    // The root's, and a section's own over it.
    assert_eq!(colour("One"), Some("#102030"));
    assert_eq!(colour("Two"), Some("#405060"));
    // Neither named is declared: the fallback's fallback.
    assert_eq!(colour("Three"), Some("#010203"));
    // A cycle has no value, so the fallback stands.
    assert_eq!(colour("Four"), Some("#ffffff"));
    // A `style` attribute's, through an element that declares none.
    assert_eq!(colour("Five"), Some("#008080"));
    // The root's size, inherited by every paragraph.
    assert!(looks.values().all(|(_, size)| *size == Some(20.0)));
}

#[test]
fn a_colour_in_each_common_notation_is_hex() {
    for (written, hex) in [
        ("#abc", "#aabbcc"),
        ("#ABCD", "#aabbccdd"),
        ("#336699", "#336699"),
        ("#33669980", "#33669980"),
        ("RebeccaPurple", "#663399"),
        ("rgb(51, 102, 153)", "#336699"),
        ("rgba(51, 102, 153, 0.5)", "#33669980"),
        ("rgb(51 102 153 / 50%)", "#33669980"),
        ("hsl(210 50% 40%)", "#336699"),
        ("hsla(210, 50%, 40%, 1)", "#336699"),
        ("hwb(210 20% 40%)", "#336699"),
        ("transparent", "#00000000"),
    ] {
        assert_eq!(
            Colour::parse(written).map(|colour| colour.hex()).as_deref(),
            Some(hex),
            "{written}"
        );
    }
    // A colour the browser chooses, and hex without its `#`, are none.
    assert_eq!(Colour::parse("currentcolor"), None);
    assert_eq!(Colour::parse("Canvas"), None);
    assert_eq!(Colour::parse("336699"), None);
}
