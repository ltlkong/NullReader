//! Reading a page: its bytes decoded by the Encoding Standard, what never shows and what its markup
//! hides left out, and each tag laid out by the browser's own sheet.

use crate::support::{markdown, markdown_with};
use doc_markdown::{KeepAll, Options};

fn decoded(html: &[u8], charset: Option<&str>) -> String {
    markdown_with(html, charset, &Options::default(), &mut KeepAll)
}

#[test]
fn a_byte_order_mark_wins_over_the_charset_given() {
    let html = b"\xEF\xBB\xBF<meta charset=\"windows-1252\"><p>caf\xC3\xA9</p>";
    assert_eq!(decoded(html, Some("windows-1252")), "café");
}

#[test]
fn the_charset_given_wins_over_the_page_meta() {
    let html = b"<meta charset=\"utf-8\"><p>caf\xE9</p>";
    assert_eq!(decoded(html, Some("windows-1252")), "café");
}

#[test]
fn a_charset_given_that_names_no_encoding_is_passed_over() {
    let html = b"<meta charset=\"windows-1252\"><p>caf\xE9</p>";
    assert_eq!(decoded(html, Some("no-such-encoding")), "café");
}

#[test]
fn the_meta_charset_is_found_by_the_prescan() {
    // Shift_JIS for 日本.
    let html = b"<!-- a comment first --><meta charset='shift_jis'><p>\x93\xFA\x96\x7B</p>";
    assert_eq!(decoded(html, None), "日本");
}

#[test]
fn the_meta_content_type_is_found_by_the_prescan() {
    // windows-1251 for Привет.
    let html = b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\"><p>\xCF\xF0\xE8\xE2\xE5\xF2</p>";
    assert_eq!(decoded(html, None), "Привет");
}

#[test]
fn a_meta_content_without_http_equiv_is_no_charset() {
    let html = b"<meta content=\"text/html; charset=windows-1251\"><p>caf\xC3\xA9</p>";
    assert_eq!(decoded(html, None), "café");
}

#[test]
fn a_meta_naming_utf_16_is_read_as_utf_8() {
    let html = b"<meta charset=\"utf-16\"><p>caf\xC3\xA9</p>";
    assert_eq!(decoded(html, None), "café");
}

#[test]
fn without_any_charset_the_page_is_utf_8() {
    assert_eq!(decoded(b"<p>caf\xC3\xA9 \xFF</p>", None), "café \u{FFFD}");
}

#[test]
fn scripts_styles_templates_and_comments_show_nothing() {
    let html = "<head><title>T</title><style>p{}</style></head><body><script>var a = 1;</script>\
                <template><p>later</p></template><!-- note --><p>Shown</p></body>";
    assert_eq!(markdown(html), "Shown");
}

#[test]
fn noscript_is_read_with_scripting_on() {
    assert_eq!(
        markdown("<noscript><p>Turn on scripts</p></noscript><p>Shown</p>"),
        "Shown"
    );
}

#[test]
fn embedded_content_shows_no_text() {
    let html = "<p>A</p><svg><text>drawn</text></svg><iframe>frame</iframe><canvas>no canvas</canvas><p>B</p>";
    assert_eq!(markdown(html), "A\n\nB");
}

#[test]
fn graphic_labels_survive_without_svg_icon_titles() {
    let out = markdown(
        r#"<p>Results</p><svg><path d="M0 0"/><defs><text>Template</text></defs>
        <text>January</text><text>Visits <tspan>42</tspan></text><text display="none">Hidden</text></svg>
        <svg><title>Icon title</title><path d="M0 0"/></svg>"#,
    );
    assert!(out.contains("January · Visits 42"), "{out}");
    assert!(!out.contains("Template") && !out.contains("Hidden") && !out.contains("Icon title"));
}

#[test]
fn captured_frame_table_uses_its_own_column_visibility() {
    let out = markdown(
        r#"<p>Results</p><iframe srcdoc="<head><style>
        @media (min-width: 600px) { .mobile-only { display: none } }
        </style></head><body><table><tr><th>Name</th><th class='mobile-only'>Name</th></tr>
        <tr><td>Alpha</td><td class='mobile-only'>Alpha</td></tr></table></body>"></iframe>"#,
    );
    assert!(out.contains("| Alpha |"), "{out}");
    assert_eq!(out.matches("Alpha").count(), 1, "{out}");
}

#[test]
fn line_breaks_stay_inside_table_cells_and_break_prose() {
    let out = markdown(
        "<p>First<br>Second</p><table><tr><th>Notes</th></tr><tr><td>A<br>B</td></tr></table>",
    );
    assert!(out.contains("First\\\nSecond"), "{out}");
    assert!(out.contains("| A<br>B |"), "{out}");
}

#[test]
fn the_hidden_attribute_hides() {
    assert_eq!(markdown("<p hidden>Gone</p><p>Shown</p>"), "Shown");
}

#[test]
fn hidden_until_found_is_shown() {
    assert_eq!(markdown("<p hidden=\"until-found\">Found</p>"), "Found");
}

#[test]
fn an_own_style_of_display_none_hides() {
    let html = "<p style=\"color: red; display: none\">Gone</p>\
                <p style=\"DISPLAY:NONE !important\">Gone</p>\
                <p>Shown</p>";
    assert_eq!(markdown(html), "Shown");
}

#[test]
fn the_display_that_wins_in_an_own_style_decides() {
    let html = "<p style=\"display: none; display: block\">Later wins</p>\
                <p style=\"display: block !important; display: none\">Important wins</p>\
                <p style=\"display: /* a comment */ none\">Gone</p>\
                <p style=\"display: none inline\">Not none</p>";
    assert_eq!(markdown(html), "Later wins\n\nImportant wins\n\nNot none");
}

#[test]
fn a_dialog_shows_only_when_open() {
    assert_eq!(
        markdown("<dialog><p>Closed</p></dialog><dialog open><p>Open</p></dialog>"),
        "Open"
    );
}

/// A popover is drawn only once a click or a script opens it, and a parsed page has none open.
#[test]
fn a_popover_is_hidden_with_all_it_holds_but_an_open_dialog() {
    let html = "<p>Shown</p>\
                <div popover><p>A tip</p><p>Its second line</p></div>\
                <span popover=\"auto\" aria-hidden=\"true\">Copy path</span>\
                <span popover=\"manual\">Manual tip</span>\
                <span popover=\"hint\">Hint tip</span>\
                <dialog popover><p>Closed</p></dialog>\
                <dialog popover open><p>Open</p></dialog>";
    assert_eq!(markdown(html), "Shown\n\nOpen");
}

#[test]
fn aria_hidden_is_shown() {
    assert_eq!(markdown("<p aria-hidden=\"true\">Drawn</p>"), "Drawn");
}

#[test]
fn blocks_are_paragraphs_and_inline_elements_run_on() {
    let html = "<div>One</div><section>Two <span>and</span><em>three</em></section>";
    assert_eq!(markdown(html), "One\n\nTwo and*three*");
}

#[test]
fn anonymous_blocks_are_paragraphs() {
    assert_eq!(
        markdown("<div>Before<p>Inside</p>After</div>"),
        "Before\n\nInside\n\nAfter"
    );
}

#[test]
fn custom_elements_take_their_place_in_a_line_or_stand_alone() {
    let html = "<p>Hi <user-name>Ann</user-name>, welcome.</p><info-card>First</info-card><info-card>Second</info-card>";
    assert_eq!(markdown(html), "Hi Ann, welcome.\n\nFirst\n\nSecond");
}

#[test]
fn white_space_collapses_as_html_shows_it() {
    assert_eq!(
        markdown("<p>  one\n\t two  \u{a0}three </p>"),
        "one two \u{a0}three"
    );
}

#[test]
fn relative_addresses_resolve_against_the_page_and_its_base() {
    assert_eq!(
        markdown("<a href=\"next.html\">Next</a>"),
        "[Next](https://example.com/dir/next.html)"
    );
    assert_eq!(
        markdown("<base href=\"https://other.example/root/\"><a href=\"next.html\">Next</a>"),
        "[Next](https://other.example/root/next.html)"
    );
}

#[test]
fn links_that_go_nowhere_are_their_words() {
    let html = "<p><a href=\"javascript:void(0)\">One</a> <a href=\"#\">Two</a> <a>Three</a></p>";
    assert_eq!(markdown(html), "One Two Three");
}

#[test]
fn footnotes_keep_links_to_the_source_page() {
    let output = markdown(
        "<p>Proof <a href='#note-a'>[1]</a> and <a href='#body'>discussion</a>.</p>\
         <section id=body><h2>Discussion</h2></section>\
         <aside role=doc-footnote id=note-a><p>Supporting publication.</p></aside>",
    );
    assert!(
        output.contains("(https://example.com/dir/page.html#note-a)"),
        "{output}"
    );
    assert!(output.contains("Supporting publication."), "{output}");
    assert!(!output.contains("#body"), "{output}");
}

#[test]
fn ruby_annotations_keep_their_base_elements_written_in_order() {
    let output = markdown(
        "<p>これは<ruby><rb>日</rb><rt>に</rt><rb>本</rb><rp>(</rp><rt lang='ja'>ほん</rt><rp>)</rp>\
         <rb>語</rb><rt></rt>\
         <rtc><rt>Japan</rt></rtc></ruby>です。</p>\
         <p><ruby><ruby>京<rt>きょう</rt></ruby><rt>capital</rt></ruby></p>",
    );
    assert_eq!(
        output,
        "これは<ruby><rb>日</rb><rt>に</rt><rb>本</rb><rp>(</rp><rt lang=\"ja\">ほん</rt><rp>)</rp>\
         <rb>語</rb><rt></rt>\
         <rtc><rt>Japan</rt></rtc></ruby>です。\n\n\
         <ruby><ruby>京<rt>きょう</rt></ruby><rt>capital</rt></ruby>"
    );
}

#[test]
fn pagination_links_are_a_line_and_numbered_content_keeps_its_structure() {
    let output = markdown(
        "<div role=navigation><ul><li><span role=button>Previous</span></li>\
         <li aria-current=page>1</li><li><a href='?page=2'>2</a></li>\
         <li><a href='?page=3'>3</a></li><li>…</li>\
         <li><a href='?page=2' rel=next>Next</a></li></ul></div>\
         <ol><li>01</li><li>02</li><li>03</li></ol>",
    );
    let line = output.lines().next().expect("a pager line");
    assert_eq!(
        line,
        "Previous 1 [2](https://example.com/dir/page.html?page=2) [3](https://example.com/dir/page.html?page=3) … [Next](https://example.com/dir/page.html?page=2)"
    );
    assert!(output.contains("1. 01\n2. 02\n3. 03"), "{output}");

    let menu = markdown(
        "<nav><ul><li aria-current=page>2024</li><li><a href='/25'>2025</a></li>\
         <li><a href='/26'>2026</a></li><li><a href='/about'>About</a></li></ul></nav>",
    );
    assert_eq!(menu.lines().count(), 4, "{menu}");
}

#[test]
fn math_keeps_fraction_and_script_structure_without_active_markup() {
    let output = markdown(
        "<p>Let <math onclick='ignored' href='https://other.test'>\
         <mfrac><msup><mi>x</mi><mn>2</mn></msup><mi>y</mi></mfrac>\
         <mo>|</mo><semantics><mi>z</mi><annotation encoding='application/x-tex'>Alternate</annotation>\
         <annotation-xml encoding='application/xml'><mi>Foreign</mi></annotation-xml></semantics>\
         </math> be the value.</p>",
    );
    assert_eq!(
        output,
        "Let <math><mfrac><msup><mi>x</mi><mn>2</mn></msup><mi>y</mi></mfrac>\
         <mo>&#124;</mo><semantics><mi>z</mi></semantics></math> be the value."
    );
}

#[test]
fn math_keeps_matrix_cells_and_comparison_operators_inside_gfm_tables() {
    let written = markdown(
        "<table><tr><th>Formula</th><th>Meaning</th></tr><tr><td>\
         <math display=block><mtable><mtr><mtd><mi>a_b</mi><mo>&lt;</mo><mi>c</mi></mtd>\
         <mtd><mo>|</mo></mtd></mtr></mtable></math></td><td>Bounds</td></tr></table>",
    );
    assert!(written.contains("<math display=\"block\"><mtable><mtr><mtd><mi>a&#95;b</mi><mo>&#60;</mo><mi>c</mi></mtd><mtd><mo>&#124;</mo></mtd></mtr></mtable></math> | Bounds |"), "{written}");
    assert_eq!(written.lines().count(), 3);
}
