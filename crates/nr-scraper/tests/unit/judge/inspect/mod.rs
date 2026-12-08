use crate::judge::facts::{WINDOW_BYTES, bounds};
use crate::judge::seed::DocumentKind;

use super::*;

/// An inspection by the base seed's lists of a UTF-8 document.
fn new(document: Option<DocumentKind>, max_bytes: usize) -> Inspector {
    let base = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    Inspector::new(&base, document, Some("utf-8"), max_bytes)
}

fn inspect(html: &str) -> Inspector {
    let mut inspector = new(Some(DocumentKind::Sent), 2 << 20);
    inspector.feed(html.as_bytes());
    inspector.end();
    inspector
}

#[test]
fn shown_text_leaves_out_hidden_parts_kept_templates_and_code() {
    let i = inspect(
        r#"<html><head><title>T &amp; co</title><style>p{color:red}</style></head><body>
        <nav>Home Shop About</nav>
        <div hidden>secret</div><div style="display: none">gone</div>
        <div aria-hidden="true"><span>also gone</span></div>
        <template><p>later</p></template>
        <select><option>One</option></select>
        <script>var shown = "no";</script><noscript>Enable JavaScript</noscript>
        <p>Hello <b>world</b></p></body></html>"#,
    );
    let f = i.facts();
    // A menu's words, what `aria-hidden` marks and a select's options are drawn: they are shown.
    let shown = ["Home Shop About", "also gone", "One", "Hello", "world"];
    assert_eq!(
        f.shown_text,
        shown.iter().map(|t| t.len() as u64).sum::<u64>()
    );
    assert_eq!(
        f.texts,
        ["Home Shop About", "also gone", "One", "Hello", "world"]
    );
    assert_eq!(f.text, "Home Shop About also gone One Hello world");
    assert_eq!(f.title.as_deref(), Some("T & co"));
    assert_eq!(f.noscripts, ["Enable JavaScript"]);
    assert_eq!(f.inline_scripts, [r#"var shown = "no";"#]);
    assert_eq!(f.scripts, 1);
}

#[test]
fn headings_by_where_they_are() {
    let i = inspect(
        r#"<title>Shop</title><svg><title>icon</title></svg>
        <h2>First</h2><h1>Main</h1><h3 hidden>Hidden</h3>
        <div class="page-error"><h2>Gone</h2></div><h4>Small</h4>"#,
    );
    let f = i.facts();
    assert!(f.has_h1);
    assert_eq!(f.title.as_deref(), Some("Shop"));
    assert_eq!(f.headings, ["First", "Main", "Gone", "Small"]);
    assert_eq!(f.top_headings, ["Shop", "Main"]);
    assert_eq!(f.error_headings, ["Shop", "First", "Main", "Gone"]);
}

#[test]
fn what_a_page_offers_and_loads() {
    let i = inspect(
        r#"<head><meta http-equiv="Refresh" content="0; url=/next"><script src="/a.js?x=1&amp;y=2"></script>
        <script type="application/json">{"a":1}</script><script type="module">go()</script></head>
        <body id="top"><form action="/challenge/verify"><input type="hidden" name="t">
        <input name="q" class="search box"><input type="submit"><input name="captcha_code">
        <input type="password" name="captcha_pw"><textarea name="g-recaptcha-response"></textarea>
        <textarea name="comment"></textarea></form>
        <iframe src="https://example.com/frame"></iframe><img src="a.png"><img hidden src="b.png">
        <div class="cf-turnstile" data-sitekey="k"></div>
        <div class="grecaptcha-badge"><span class="inner"></span></div>
        <div data-size="invisible" class="g-recaptcha"></div></body>"#,
    );
    let f = i.facts();
    assert_eq!(f.meta_refreshes, ["0; url=/next"]);
    assert_eq!(f.script_srcs, ["/a.js?x=1&y=2"]);
    assert_eq!(f.scripts, 2, "an address and a module; JSON is no script");
    assert_eq!(f.form_actions, ["/challenge/verify"]);
    assert_eq!(f.frame_srcs, ["https://example.com/frame"]);
    assert_eq!(f.forms, 1);
    // q, the password and the comment; not the captcha's nor the response.
    assert_eq!(f.fields, 3);
    // Four shown inputs, two textareas, the frame and the shown image.
    assert_eq!(f.drawn, 8);
    assert_eq!(f.ids.items, ["top"]);
    let names = &f.shown_names.items;
    for name in ["top", "search", "box", "q", "cf-turnstile", "data-sitekey"] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    for name in ["t", "grecaptcha-badge", "inner", "g-recaptcha"] {
        assert!(!names.iter().any(|n| n == name), "{name}: {names:?}");
    }
}

#[test]
fn prose_and_products() {
    let long = "word ".repeat(50);
    let i = inspect(&format!(
        "<p>{long}</p><p>short</p><p><b>{long}</b> more</p>"
    ));
    assert_eq!(i.facts().prose_paragraphs, 2);
    assert!(!i.facts().declares_product);
    let ld = inspect(r#"<script type="application/ld+json">{"@type": "Product"}</script>"#);
    assert!(ld.facts().declares_product);
    assert_eq!(ld.facts().scripts, 0);
    let micro = inspect(r#"<div itemtype="https://schema.org/Product"></div>"#);
    assert!(micro.facts().declares_product);
}

#[test]
fn the_most_opaque_data_keys_an_element_that_may_hold_others_carries() {
    // A widget's slot: two opaque ids, beside a locale and a size.
    let slot = inspect(
        r#"<body><div data-locale="en-GB" data-template-id="54ad5defc6454f065c28af8b"
        data-businessunit-id="5e4ca2a8aa804e00017cebd7" data-style-height="240px">
        <a href="https://reviews.example/">Read our reviews</a></div></body>"#,
    );
    assert_eq!(slot.facts().most_data_keys, 2);
    // Too short, all letters, all digits, a character no id holds: none.
    let plain = inspect(
        r#"<div data-a="5e4ca2a8aa804e0" data-b="abcdefghijklmnopqrst"
        data-c="12345678901234567890" data-d="5e4ca2a8aa804e00 017cebd7"></div>"#,
    );
    assert_eq!(plain.facts().most_data_keys, 0);
    // A script's keys configure it, and an image holds nothing: neither counts.
    let others = inspect(
        r#"<script data-a="5e4ca2a8aa804e00017cebd7" data-b="54ad5defc6454f065c28af8b"></script>
        <img data-a="5e4ca2a8aa804e00017cebd7" data-b="54ad5defc6454f065c28af8b" src="a.png">
        <span data-a="5e4ca2a8aa804e00017cebd7"></span>"#,
    );
    assert_eq!(others.facts().most_data_keys, 1);
}

#[test]
fn the_window_closes_at_its_bound_whatever_the_chunks() {
    let filler = format!("<p>{}</p>", "x".repeat(WINDOW_BYTES));
    let html = format!("<h1>Before</h1>{filler}<h2>After</h2><img src=a><b>more</b>");
    let whole = inspect(&html);
    let mut pieces = new(Some(DocumentKind::Sent), 2 << 20);
    for chunk in html.as_bytes().chunks(997) {
        pieces.feed(chunk);
    }
    pieces.end();
    for i in [&whole, &pieces] {
        let f = i.facts();
        assert_eq!(f.headings, ["Before"]);
        assert!(f.texts.iter().all(|t| t != "more"));
        // Counts go on over the whole document.
        assert_eq!(f.drawn, 1);
        assert_eq!(f.shown_text, (6 + WINDOW_BYTES + 5 + 4) as u64);
        assert_eq!(f.source.len(), crate::judge::facts::SOURCE_BYTES);
    }
}

/// A `noscript` is read wherever it stands, past the window too, in a declarative shadow root's
/// template as well.
#[test]
fn a_noscript_is_read_past_the_window() {
    let filler = format!("<p>{}</p>", "x".repeat(WINDOW_BYTES));
    let html = format!(
        "<h1>Before</h1>{filler}<h2>After</h2><compat-table><template shadowrootmode=\"open\">\
         <p><noscript>Enable JavaScript to view this <b>table</b></noscript></p></template>\
         </compat-table><noscript><img src=pixel></noscript>"
    );
    let whole = inspect(&html);
    let mut pieces = new(Some(DocumentKind::Sent), 2 << 20);
    for chunk in html.as_bytes().chunks(997) {
        pieces.feed(chunk);
    }
    pieces.end();
    for i in [&whole, &pieces] {
        let f = i.facts();
        assert_eq!(f.headings, ["Before"]);
        // One that says nothing is no item.
        assert_eq!(f.noscripts, ["Enable JavaScript to view this table"]);
    }
}

#[test]
fn the_window_does_not_count_scripts_and_style_sheets() {
    let sheet = format!("<style>{}</style>", "a{color:red}".repeat(WINDOW_BYTES / 8));
    let code = format!("<script>{}</script>", "var a = 1;".repeat(WINDOW_BYTES / 8));
    let image = format!(
        "<img src='data:image/png;base64,{}'>",
        "A".repeat(2 * WINDOW_BYTES)
    );
    let html =
        format!("<head>{sheet}{code}<title>Shop</title></head>{image}<h1>Before</h1><p>word</p>");
    assert!(html.len() > 2 * WINDOW_BYTES);
    let whole = inspect(&html);
    let mut pieces = new(Some(DocumentKind::Sent), 2 << 20);
    for chunk in html.as_bytes().chunks(997) {
        pieces.feed(chunk);
    }
    pieces.end();
    for i in [&whole, &pieces] {
        let f = i.facts();
        assert_eq!(f.title.as_deref(), Some("Shop"));
        assert_eq!(f.headings, ["Before"]);
        assert_eq!(f.texts, ["Before", "word"]);
    }
}

#[test]
fn what_the_markup_hides_is_counted_apart_and_empty_elements_at_their_end() {
    let rules = "- id: x\n  means: incomplete\n  when:\n    - { fact: parked_text, at_least: 1 }\n    \
                 - { empty: 'ul, [role=tabpanel]', at_least: 2 }\n    \
                 - { empty: 'ul, ol', holding: template }\n    \
                 - { seen: '[role=tab]', unframed: true }\n    \
                 - { fact: main_drawn, is: 0 }\n    \
                 - { named: '(?i)skeleton', at_least: 2 }\n";
    let set = crate::judge::judges::with_rules(rules);
    let mut i = Inspector::new(&set, Some(DocumentKind::Sent), Some("utf-8"), 2 << 20);
    i.feed(
        br#"<ul></ul><ul><li>one</li></ul><ul><li><img src=a></li></ul>
        <div role=tabpanel><svg><title>Loading</title></svg><div class="row Skeleton"></div></div>
        <div hidden>kept &amp; for <b>later</b></div><x-skeleton></x-skeleton><p>shown</p>
        <div style="display:none">only hidden</div><ol><template><li>x</li></template></ol>
        <nav><a role=tab>menu</a></nav><a role=tab>tab</a><main><img src=b><input></main>"#,
    );
    i.end();
    let f = i.facts();
    assert_eq!(
        f.empty,
        [2, 1],
        "a list and the panel; one list holding a template"
    );
    assert_eq!(f.named, [2]);
    // A character reference is one character; the template's row is kept too.
    assert_eq!(
        f.parked_text,
        "kept & for".len() as u64 + "later".len() as u64 + 1
    );
    assert_eq!(f.seen[1], 1, "one tab outside the frame");
    assert_eq!(f.main_drawn, 1, "fields aside");
    let shown = ["one", "Loading", "shown", "menu", "tab"];
    assert_eq!(
        f.shown_text,
        shown.iter().map(|t| t.len() as u64).sum::<u64>()
    );
}

#[test]
fn a_list_the_data_names_is_read_against_what_is_shown() {
    let rules = "- id: x\n  means: incomplete\n  when:\n    \
                 - { fact: listed_unshown, at_least: 1 }\n    \
                 - { fact: data_lists_ids, is: true }\n";
    let set = crate::judge::judges::with_rules(rules);
    let items: Vec<String> = ["one", "two", "three", "four", "five", "six"]
        .iter()
        .map(|n| format!(r#"{{"@type":"ListItem","item":{{"name":"Blue enamel mug {n}"}}}}"#))
        .collect();
    let html = format!(
        r#"<script type="application/ld+json">{{"@type":"ItemList","itemListElement":[{}]}}</script>
        <p>Blue enamel mug one</p><p>Blue &amp; enamel mug two</p><p>Blue enamel mug two</p>
        <script type="application/json">{{"ids":["a1b2c3","d4e5f6","g7h8i9","j1k2l3","m4n5o6"]}}</script>"#,
        items.join(",")
    );
    let mut i = Inspector::new(&set, Some(DocumentKind::Sent), Some("utf-8"), 2 << 20);
    i.feed(html.as_bytes());
    i.end();
    let f = i.facts();
    assert!(f.declares_item_list && f.data_lists_ids);
    assert_eq!(f.listed(), (4, 2), "four names not shown, two shown");
}

#[test]
#[expect(
    clippy::format_collect,
    reason = "a test's page, built once from formatted parts"
)]
fn bounded_lists() {
    let html: String = (0..bounds::TEXTS + 10)
        .map(|n| format!("<div>t{n}</div>"))
        .collect();
    let i = inspect(&html);
    assert_eq!(i.facts().texts.len(), bounds::TEXTS);
    let html: String = (0..bounds::INLINE_SCRIPTS + 3)
        .map(|n| format!("<script>a{n}()</script>"))
        .collect();
    let i = inspect(&html);
    assert_eq!(i.facts().inline_scripts.len(), bounds::INLINE_SCRIPTS);
    assert_eq!(i.facts().scripts, (bounds::INLINE_SCRIPTS + 3) as u64);
}

#[test]
fn stops_at_the_cap_and_counts_what_was_offered() {
    let mut i = new(Some(DocumentKind::Sent), 10);
    i.feed(b"<p>abcdefghijklmnop</p>");
    assert!(i.ended());
    assert!(!i.whole());
    assert_eq!(i.seen(), 23);
    i.feed(b"<p>more</p>");
    assert_eq!(i.seen(), 34);
    assert_eq!(i.facts().source, b"<p>abcdefg");
}

/// A head of a script and a style sheet each longer than `bound`, then `body`.
fn script_head_then(body: &str, bound: usize) -> String {
    let code = format!("<script>{}</script>", "var a = 1;".repeat(bound / 8));
    let sheet = format!("<style>{}</style>", "a{color:red}".repeat(bound / 8));
    format!("<html><head>{code}{sheet}</head><body>{body}</body></html>")
}

#[test]
fn scripts_and_style_sheets_do_not_count_toward_the_bound() {
    let bound = 64 << 10;
    let html = script_head_then("<h1>News</h1><p>The story.</p>", bound);
    assert!(html.len() > 2 * bound);
    let mut pieces = new(Some(DocumentKind::Sent), bound);
    for chunk in html.as_bytes().chunks(997) {
        pieces.feed(chunk);
    }
    let mut whole = new(Some(DocumentKind::Sent), bound);
    whole.feed(html.as_bytes());
    for i in [&mut pieces, &mut whole] {
        assert!(!i.ended(), "its markup is within the bound");
        assert_eq!(i.inspected(), html.len());
        assert_eq!(
            i.facts().shown_text,
            ("News".len() + "The story.".len()) as u64
        );
        assert!(!i.facts().ended);
        i.end();
        let f = i.facts();
        assert!(f.ended);
        assert_eq!(f.headings, ["News"]);
        assert_eq!(f.scripts, 1);
    }
}

#[test]
fn markup_past_the_bound_after_a_long_script_is_not_read() {
    let bound = 64 << 10;
    let filler = format!("<p>{}</p>", "x".repeat(bound));
    let html = script_head_then(&format!("{}<p>last</p>", filler.repeat(3)), bound);
    let mut pieces = new(Some(DocumentKind::Sent), bound);
    for chunk in html.as_bytes().chunks(997) {
        pieces.feed(chunk);
    }
    let mut whole = new(Some(DocumentKind::Sent), bound);
    whole.feed(html.as_bytes());
    for i in [&pieces, &whole] {
        assert!(i.ended(), "its markup reached the bound");
        assert!(i.inspected() < html.len());
        let f = i.facts();
        let markup = i.inspected() - f.all_raw_bytes;
        assert!(
            (bound..bound + LEAST_PIECE).contains(&markup),
            "{markup} bytes of markup read"
        );
        assert!(f.shown_text < (3 * bound + "last".len()) as u64);
    }
    // Fed a piece at a time, a document is cut at the bound itself.
    assert_eq!(pieces.inspected() - pieces.facts().all_raw_bytes, bound);
}

#[test]
fn a_body_that_is_no_html_has_only_its_source() {
    let mut i = new(None, 1 << 20);
    i.feed(br#"{"blockScript": "<h1>x</h1>"}"#);
    i.end();
    let f = i.facts();
    assert!(f.headings.is_empty());
    assert_eq!(f.shown_text, 0);
    assert_eq!(f.source, br#"{"blockScript": "<h1>x</h1>"}"#);
}

/// "Доступ закрыт" in windows-1251.
const DENIED_1251: &[u8] = b"\xC4\xEE\xF1\xF2\xF3\xEF \xE7\xE0\xEA\xF0\xFB\xF2";

fn in_1251(before: &str, after: &str) -> Vec<u8> {
    [before.as_bytes(), DENIED_1251, after.as_bytes()].concat()
}

#[test]
fn a_document_is_read_by_the_charset_its_reply_named() {
    let base = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    let html = in_1251("<title>", "</title><h1>x</h1>");
    let mut i = Inspector::new(
        &base,
        Some(DocumentKind::Sent),
        Some("windows-1251"),
        2 << 20,
    );
    i.feed(&html[..2]);
    assert_eq!(i.sniffed(), None, "a label names it once three bytes came");
    i.feed(&html[2..]);
    assert_eq!(i.sniffed().map(|s| s.name()), Some("windows-1251"));
    i.end();
    let f = i.facts();
    assert_eq!(f.title.as_deref(), Some("Доступ закрыт"));
    assert_eq!(
        f.source,
        "<title>Доступ закрыт</title><h1>x</h1>".as_bytes()
    );
}

#[test]
fn a_document_whose_reply_named_no_charset_is_read_by_its_meta_or_as_utf8() {
    let base = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    let html = in_1251(r#"<meta charset="windows-1251"><title>"#, "</title>");
    let mut i = Inspector::new(&base, Some(DocumentKind::Sent), None, 2 << 20);
    i.feed(&html);
    assert_eq!(
        i.sniffed(),
        None,
        "held until its first 1024 bytes or its end"
    );
    assert_eq!(i.facts().title, None);
    i.end();
    assert_eq!(i.sniffed().map(|s| s.name()), Some("windows-1251"));
    assert_eq!(i.facts().title.as_deref(), Some("Доступ закрыт"));

    let html = in_1251("<title>", "</title>");
    let mut i = Inspector::new(&base, Some(DocumentKind::Sent), None, 2 << 20);
    i.feed(&html);
    i.end();
    assert_eq!(i.sniffed().map(|s| s.name()), Some("UTF-8"));
    assert_ne!(i.facts().title.as_deref(), Some("Доступ закрыт"));
}

#[test]
fn a_document_past_the_cap_is_read_to_the_cap() {
    let base = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    let html = in_1251("<title>", "</title>");
    let mut i = Inspector::new(&base, Some(DocumentKind::Sent), None, 7 + DENIED_1251.len());
    i.feed(&html);
    assert!(i.ended());
    assert_eq!(i.sniffed().map(|s| s.name()), Some("UTF-8"));
}
