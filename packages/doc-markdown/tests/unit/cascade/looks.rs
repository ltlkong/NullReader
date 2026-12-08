//! How a page's elements look ([`StyledPage`]).

use std::collections::HashMap;

use doc_markdown::{Colour, KeepAll, Options, ParseOptions, ParsedPage, StyledPage};
use url::Url;

/// The colour and the font size of each text a page shows, by its text.
fn looks_of(html: &str) -> HashMap<String, (Option<String>, Option<f32>)> {
    let url = Url::parse("https://example.com/").expect("an address");
    let looks = ParseOptions {
        looks: true,
        ..ParseOptions::default()
    };
    let page = ParsedPage::parse(html, Some(&url), &looks).expect("a parse to its end");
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

/// The colour of each text a page shows, by its text, the sheets `sheets` it links to given, and
/// whether the page shows each paragraph.
fn with_sheets(
    html: &str,
    sheets: &[doc_markdown::LinkedSheet<'_>],
) -> (HashMap<String, Option<String>>, Vec<bool>) {
    let url = Url::parse("https://example.com/shop/").expect("an address");
    let options = ParseOptions {
        looks: true,
        sheets,
        ..ParseOptions::default()
    };
    let page = ParsedPage::parse(html, Some(&url), &options).expect("a parse to its end");
    let p = scraper::Selector::parse("p").expect("a selector");
    let shown = page
        .html()
        .select(&p)
        .map(|element| page.shows(doc_markdown::Element::from(element)))
        .collect();
    let styled =
        StyledPage::read(&page, &Options::default(), &mut KeepAll).expect("a page read to its end");
    let colours = styled
        .texts()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(element, text)| {
            let look = styled.look(element).expect("a look for each element shown");
            (
                text.trim().to_string(),
                look.color().map(|colour| colour.hex()),
            )
        })
        .collect();
    (colours, shown)
}

#[test]
fn a_linked_sheet_gives_the_looks_in_the_page_order() {
    let page = "<link rel=stylesheet href=/site.css>
        <style>.own { color: #010203 }</style>
        <link rel=stylesheet href=late.css>
        <p class=\"brand own\">Brand</p><p class=other>Other</p>";
    let sheets = [
        doc_markdown::LinkedSheet {
            url: "https://example.com/site.css",
            text: ".brand { color: #aa0000 } .other { color: #00bb00 }",
        },
        doc_markdown::LinkedSheet {
            url: "https://example.com/shop/late.css",
            text: ".other { color: #0000cc }",
        },
    ];
    let (colours, _) = with_sheets(page, &sheets);
    // The page's own `<style>` comes after the first sheet, and wins as a browser's cascade says.
    assert_eq!(colours["Brand"].as_deref(), Some("#010203"));
    // The later sheet wins over the earlier one.
    assert_eq!(colours["Other"].as_deref(), Some("#0000cc"));
}

#[test]
fn a_linked_sheet_hides_nothing_and_lays_nothing_out() {
    let page = "<link rel=stylesheet href=/site.css><p class=gone>Kept</p><p>Plain</p>";
    let sheets = [doc_markdown::LinkedSheet {
        url: "https://example.com/site.css",
        text: ".gone { display: none; visibility: hidden; color: #123456 } p { float: left }",
    }];
    let (colours, shown) = with_sheets(page, &sheets);
    // What the page shows is the reading of its markup and its own style alone.
    assert_eq!(shown, [true, true]);
    assert_eq!(colours["Kept"].as_deref(), Some("#123456"));
    let url = Url::parse("https://example.com/shop/").expect("an address");
    let without = ParsedPage::parse(page, Some(&url), &ParseOptions::default()).expect("a parse");
    let with = ParsedPage::parse(
        page,
        Some(&url),
        &ParseOptions {
            looks: true,
            sheets: &sheets,
            ..ParseOptions::default()
        },
    )
    .expect("a parse");
    assert_eq!(
        doc_markdown::convert(&without, &Options::default(), &mut KeepAll),
        doc_markdown::convert(&with, &Options::default(), &mut KeepAll)
    );
}

#[test]
fn a_link_to_a_sheet_not_given_counts_for_nothing() {
    let page =
        "<link rel=stylesheet href=/missing.css><link rel=\"alternate stylesheet\" href=/alt.css>
        <link rel=stylesheet media=print href=/print.css><p>Text</p>";
    let sheets = [
        doc_markdown::LinkedSheet {
            url: "https://example.com/alt.css",
            text: "p { color: #ff0000 }",
        },
        doc_markdown::LinkedSheet {
            url: "https://example.com/print.css",
            text: "p { color: #00ff00 }",
        },
    ];
    let (colours, _) = with_sheets(page, &sheets);
    // Neither an alternate sheet nor one for print is read: the browser's own colour stands.
    assert_ne!(colours["Text"].as_deref(), Some("#ff0000"));
    assert_ne!(colours["Text"].as_deref(), Some("#00ff00"));
}

#[test]
fn a_linked_sheets_layers_move_none_of_the_pages_own() {
    let page = "<link rel=stylesheet href=/site.css>
        <style>@layer a { p { display: none } } @layer b { p { display: block } }</style>
        <p>Text</p>";
    let sheets = [doc_markdown::LinkedSheet {
        url: "https://example.com/site.css",
        text: "@layer b, a;",
    }];
    let (_, shown) = with_sheets(page, &sheets);
    // Without the sheet, layer b comes last and shows the paragraph; the sheet does not reorder it.
    assert_eq!(shown, [true]);
}

/// A text's colour, background, font families and font size, as hex and px.
type HintedLook = (Option<String>, Option<String>, Vec<String>, Option<f32>);

#[test]
fn the_markups_presentational_hints_colour_and_size_a_page_below_its_own_rules() {
    let url = Url::parse("https://example.com/").expect("an address");
    let looks = ParseOptions {
        looks: true,
        ..ParseOptions::default()
    };
    let html = r##"<style>td.own { background-color: #010203 }</style>
        <body text="#333333" link="ff0000"><table bgcolor="#f6f6ef">
        <tr><td bgcolor="#ff6600">Head</td><td class="own" bgcolor="red">Own</td></tr>
        <tr><td><font color="white" face="Verdana, sans-serif" size="+1">Font</font></td>
        <td><a href="/x">Link</a></td><td>Plain</td></tr></table></body>"##;
    let page = ParsedPage::parse(html, Some(&url), &looks).expect("a parse to its end");
    let styled =
        StyledPage::read(&page, &Options::default(), &mut KeepAll).expect("a page read to its end");
    let looks: HashMap<String, HintedLook> = styled
        .texts()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(element, text)| {
            let look = styled.look(element).expect("a look for each element shown");
            (
                text.trim().to_string(),
                (
                    look.color().map(|colour| colour.hex()),
                    look.background().map(|colour| colour.hex()),
                    look.font_families().to_vec(),
                    look.font_size_px(),
                ),
            )
        })
        .collect();
    assert_eq!(looks["Head"].1.as_deref(), Some("#ff6600"));
    // The page's own rule wins over the hint.
    assert_eq!(looks["Own"].1.as_deref(), Some("#010203"));
    assert_eq!(looks["Font"].0.as_deref(), Some("#ffffff"));
    assert_eq!(looks["Font"].2, ["Verdana", "sans-serif"]);
    assert_eq!(looks["Font"].3, Some(18.0));
    assert_eq!(looks["Link"].0.as_deref(), Some("#ff0000"));
    // The body's text colour, inherited.
    assert_eq!(looks["Plain"].0.as_deref(), Some("#333333"));
}
