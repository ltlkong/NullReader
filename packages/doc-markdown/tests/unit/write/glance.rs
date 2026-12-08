//! The glance (`Options::glance`).

use crate::support::{self, PAGE, markdown_with};
use doc_markdown::{
    Element, FrameLines, KeepAll, LeaveOut, Links, Options, ParseOptions, ParsedPage, Reason,
    convert,
};
use pulldown_cmark::{Event, MetadataBlockKind, Parser, Tag, TagEnd};

const GLANCE: Options<'static> = Options {
    leave_out: None,
    links: Links::Inline,
    glance: true,
    stop: None,
};

fn glanced(html: &str) -> String {
    markdown_with(html.as_bytes(), None, &GLANCE, &mut KeepAll)
}

/// The glance's lines, between its two `---` lines.
fn glance_of(html: &str) -> String {
    let written = glanced(html);
    let (glance, _) = written
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n\n---"))
        .unwrap_or_else(|| panic!("a glance in {written:?}"));
    format!("{glance}\n")
}

#[test]
fn the_glance_is_front_matter_before_the_page() {
    let written = glanced("<title>A page</title><h1>Hello</h1><p>Some words here.</p>");
    assert_eq!(
        written,
        format!(
            "---\ntitle: A page\nurl: {PAGE}\nwords: 4\nsections:\n  - Hello\n\n---\n\n\
             # Hello\n\nSome words here."
        )
    );
    let mut options = pulldown_cmark::Options::empty();
    options.insert(pulldown_cmark::Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    let events: Vec<Event<'_>> = Parser::new_ext(&written, options).collect();
    assert_eq!(
        events[..3],
        [
            Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)),
            Event::Text(
                format!("title: A page\nurl: {PAGE}\nwords: 4\nsections:\n  - Hello\n\n").into()
            ),
            Event::End(TagEnd::MetadataBlock(MetadataBlockKind::YamlStyle)),
        ]
    );
    assert!(matches!(events[3], Event::Start(Tag::Heading { .. })));
}

/// A page with no address (a file uploaded): its glance names none, its relative link is written
/// as the page writes it and its absolute one as it is.
#[test]
fn a_page_with_no_address_names_none_and_keeps_its_relative_links_as_written() {
    let html = "<title>A page</title><p>See <a href=\"docs/next.html\">the next</a>, \
                <a href=\"https://example.com/a\">another</a> and <a href=\"#top\">the top</a>.</p>";
    let page = ParsedPage::parse(html, None, &ParseOptions::default()).expect("a parse");
    assert_eq!((page.url(), page.base()), (None, None));
    let options = Options {
        links: Links::Reference,
        ..GLANCE
    };
    let written = convert(&page, &options, &mut KeepAll).expect("a conversion");
    assert_eq!(
        written,
        "---\ntitle: A page\nwords: 7\nlinks: 2\n\n---\n\n\
         See [the next][1], [another][2] and the top.\n\n---\n\n\
         [1]: docs/next.html\n[2]: https://example.com/a"
    );
}

#[test]
fn a_reader_that_knows_no_front_matter_reads_it_between_two_rules() {
    let written = glanced("<title>A page</title><p>Words.</p>");
    let events = support::events(&written);
    assert_eq!(events[0], "rule");
    assert_eq!(events.iter().filter(|event| *event == "rule").count(), 2);
    assert_eq!(events[events.len() - 3..], ["<p>", "text:Words.", "</p>"]);
}

#[test]
fn an_empty_page_has_its_glance_alone() {
    assert_eq!(glanced(""), format!("---\nurl: {PAGE}\nwords: 0\n\n---"));
}

#[test]
fn what_the_head_says_is_written_only_where_the_page_gives_it() {
    let glance = glance_of(
        "<html lang=\" en-GB \"><head><title>The title</title>\
         <meta name=\"description\" content=\" What it is. \">\
         <meta property=\"og:site_name\" content=\"The Site\">\
         <meta property=\"og:type\" content=\"article\">\
         <meta name=\"author\" content=\"Ann Writer\">\
         <meta property=\"article:published_time\" content=\"2026-11-01T10:00:00Z\">\
         <meta property=\"article:modified_time\" content=\"2026-11-02T10:00:00Z\">\
         <link rel=\"canonical\" href=\"/canonical\">\
         </head><body><p>Hi.</p></body></html>",
    );
    assert_eq!(
        glance,
        format!(
            "title: The title\ndescription: What it is.\nurl: {PAGE}\n\
             canonical: https://example.com/canonical\nsite: The Site\ntype: article\n\
             language: en-GB\nauthor: Ann Writer\npublished: \"2026-11-01T10:00:00Z\"\n\
             modified: \"2026-11-02T10:00:00Z\"\nwords: 1\n"
        )
    );
}

#[test]
fn open_graph_comes_before_the_title_and_the_other_tags() {
    let glance = glance_of(
        "<head><title>Tab title</title>\
         <meta name=\"twitter:description\" content=\"Twitter's\">\
         <meta name=\"description\" content=\"The page's\">\
         <meta property=\"og:description\" content=\"\">\
         <meta property=\"og:title\" content=\"Shared title\">\
         <meta name=\"application-name\" content=\"App\">\
         <meta name=\"DATE\" content=\"Monday\">\
         </head><body></body>",
    );
    assert_eq!(
        glance,
        format!(
            "title: Shared title\ndescription: The page's\nurl: {PAGE}\nsite: App\n\
             published: Monday\nwords: 0\n"
        )
    );
}

#[test]
fn the_head_is_read_as_a_browser_reads_it() {
    let glance = glance_of(
        "<head><base href=\"https://example.com/base/\">\
         <link rel=\"Alternate CANONICAL\" href=\"page\"></head>\
         <body><svg><title>A drawing</title></svg><title>Second</title>\
         <meta property=\"OG:TITLE\" content=\"Not Open Graph's\">\
         <meta name=\"twitter:title\" content=\"Twitter's\"></body>",
    );
    assert_eq!(
        glance,
        format!("title: Second\nurl: {PAGE}\ncanonical: https://example.com/base/page\nwords: 0\n")
    );
}

#[test]
fn a_canonical_address_that_is_the_pages_own_is_not_written() {
    let glance = glance_of(&format!("<link rel=canonical href=\"{PAGE}\"><p>Hi.</p>"));
    assert_eq!(glance, format!("url: {PAGE}\nwords: 1\n"));
}

#[test]
fn words_are_counted_off_the_text_written() {
    let glance = glance_of(
        "<h2>Two words</h2><p>A <a href=\"/a\">linked phrase</a>, <code>code_span</code>, \
         don't 3.14 <img src=\"/i.png\" alt=\"an image\" width=\"300\"></p>\
         <pre><code>let x = 1;</code></pre><p>中文字</p>",
    );
    // Two, words; A, linked, phrase, code_span, don't, 3.14, an, image.
    assert!(glance.contains("\nwords: 16\n"), "{glance}");
}

#[test]
fn sections_are_the_first_and_second_level_headings_at_the_top() {
    let glance = glance_of(
        "<h1>Guide</h1><h2>Install</h2><h3>On Linux</h3><h2>Use <em>it</em></h2>\
         <blockquote><h2>Quoted</h2></blockquote>",
    );
    assert!(
        glance.ends_with("sections:\n  - Guide\n  - Install\n  - Use it\n"),
        "{glance}"
    );
}

#[test]
fn a_level_with_more_headings_than_an_outline_is_left_out() {
    let mut html = String::from("<h1>Results</h1>");
    for at in 0..21 {
        html.push_str(&format!("<h2>Item {at}</h2><p>About it.</p>"));
    }
    assert!(glance_of(&html).ends_with("sections:\n  - Results\n"));
    let mut html = String::from("<h1>Results</h1>");
    for at in 0..20 {
        html.push_str(&format!("<h2>Item {at}</h2>"));
    }
    assert!(glance_of(&html).ends_with("  - Item 19\n"));
}

#[test]
fn links_counts_the_addresses_listed_by_reference() {
    let options = Options {
        links: Links::Reference,
        ..GLANCE
    };
    let html = "<p><a href=\"/a\">a</a> <a href=\"/b\">b</a> <a href=\"/a\">c</a></p>";
    let written = markdown_with(html.as_bytes(), None, &options, &mut KeepAll);
    assert!(
        written.starts_with(&format!("---\nurl: {PAGE}\nwords: 3\nlinks: 2\n\n---\n\n")),
        "{written}"
    );
    assert!(!glance_of(html).contains("links:"));
}

/// A caller that keeps every element and leaves out the frame's lines.
struct Unframed;

impl LeaveOut for Unframed {
    fn leave_out(&mut self, _element: Element<'_>) -> Option<Reason> {
        None
    }

    fn frame_lines(&mut self) -> Option<FrameLines> {
        Some(FrameLines {
            line_most_links: 12,
            link_most_characters: 24,
            link_most_words: 4,
            most_links: 24,
        })
    }
}

#[test]
fn what_is_counted_is_what_is_kept_of_the_page() {
    let options = Options {
        links: Links::Reference,
        ..GLANCE
    };
    let html = "<div><a href=\"/\">Home</a> | <a href=\"/news\">News</a></div>\
                <p>Three <a href=\"/w\">words</a> here.</p>";
    let written = markdown_with(html.as_bytes(), None, &options, &mut Unframed);
    assert_eq!(
        written,
        format!(
            "---\nurl: {PAGE}\nwords: 3\nlinks: 1\n\n---\n\n\
             Three [words][1] here.\n\n---\n\n[1]: https://example.com/w"
        )
    );
}

#[test]
fn strings_a_yaml_reader_would_read_otherwise_are_quoted() {
    let title = |title: &str| {
        let html = format!("<title>{title}</title>");
        let glance = glance_of(&html);
        glance
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("title: "))
            .unwrap_or_else(|| panic!("a title in {glance:?}"))
            .to_owned()
    };
    let plain = [
        "Plain words",
        "C:\\path",
        "Ends with a question?",
        "Has a#hash",
        "it's \"quoted\" inside",
        "Snowman ☃",
        "https://example.com/x?y=1#z",
        "Yesterday",
    ];
    for words in plain {
        assert_eq!(title(words), words);
    }
    let quoted = [
        ("yes", "\"yes\""),
        ("No", "\"No\""),
        ("ON", "\"ON\""),
        ("y", "\"y\""),
        ("null", "\"null\""),
        ("~", "\"~\""),
        ("true", "\"true\""),
        ("2026-11-01", "\"2026-11-01\""),
        ("12:30", "\"12:30\""),
        ("1_000", "\"1_000\""),
        (".5", "\".5\""),
        ("+1", "\"+1\""),
        ("- item", "\"- item\""),
        ("key: value", "\"key: value\""),
        ("ends with:", "\"ends with:\""),
        ("a #comment", "\"a #comment\""),
        ("#tag", "\"#tag\""),
        ("&amp;anchor", "\"&anchor\""),
        ("*alias", "\"*alias\""),
        ("!tag", "\"!tag\""),
        ("|", "\"|\""),
        (">", "\">\""),
        ("%x", "\"%x\""),
        ("@x", "\"@x\""),
        ("`x`", "\"`x`\""),
        ("[x]", "\"[x]\""),
        ("{x}", "\"{x}\""),
        ("? x", "\"? x\""),
        ("'x'", "\"'x'\""),
        ("&quot;x&quot; said", "\"\\\"x\\\" said\""),
        ("<<", "\"<<\""),
        ("=", "\"=\""),
    ];
    for (words, written) in quoted {
        assert_eq!(title(words), written, "{words}");
    }
}

#[test]
fn characters_a_plain_string_may_not_hold_are_escaped_in_quotes() {
    let glance = glance_of(
        "<meta name=\"description\" content=\"Two&#10;lines\tand a \\ and &#x2028; and &#x81;\">",
    );
    assert_eq!(
        glance.lines().next(),
        Some("description: \"Two\\nlines\\tand a \\\\ and \\u2028 and \\u0081\"")
    );
}

#[test]
fn there_is_no_glance_by_default() {
    let written = support::markdown("<title>A page</title><p>Words.</p>");
    assert_eq!(written, "Words.");
}
