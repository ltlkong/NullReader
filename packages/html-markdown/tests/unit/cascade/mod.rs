//! The page's own style: what the rules of its `<style>` elements and its `style` attributes take
//! off the page, cascaded as a browser does.

use crate::support::markdown;

/// The Markdown of a page whose `<style>` holds `css` and whose body is `body`.
fn styled(css: &str, body: &str) -> String {
    markdown(&format!("<style>{css}</style><body>{body}</body>"))
}

/// Whether the paragraph `#it` of a page whose `<style>` holds `css` is shown.
fn shown(css: &str, body: &str) -> bool {
    let written = styled(css, body);
    assert!(
        written.contains("Kept"),
        "the page's other words: {written}"
    );
    written.contains("It")
}

/// Whether `<p id="it" class="x">` is shown under `css`.
fn x_shown(css: &str) -> bool {
    shown(css, "<p>Kept</p><p id=\"it\" class=\"x\">It</p>")
}

/// Whether `<p id="it" class="x">` is shown under the rule hiding it in a `@media` block of
/// `query`.
fn shown_under_media(query: &str) -> bool {
    x_shown(&format!("@media {query} {{ .x {{ display: none }} }}"))
}

#[test]
fn a_rule_of_a_style_element_hides_what_it_selects() {
    assert_eq!(
        styled(
            ".closed { display: none }",
            "<p>Kept</p><p class=\"closed\">Gone</p>"
        ),
        "Kept"
    );
}

#[test]
fn closed_tab_panels_and_a_tab_the_page_does_not_show_are_left_out() {
    let written = markdown(include_str!("../../fixtures/tab-panels.html"));
    for gone in [
        "size chart",
        "options menu",
        "a tab the page does not show",
        "Unseen",
    ] {
        assert!(!written.contains(gone), "{gone}: {written}");
    }
    assert!(
        written.contains("A paragraph shown before the tabs"),
        "{written}"
    );
}

#[test]
fn a_style_element_whose_media_do_not_hold_is_not_read() {
    let page = |media: &str| {
        markdown(&format!(
            "<style media=\"{media}\">.x {{ display: none }}</style><p>Kept</p><p class=\"x\">It</p>"
        ))
    };
    assert_eq!(page("print"), "Kept\n\nIt");
    assert_eq!(page("screen and (min-width: 1000px)"), "Kept");
    assert_eq!(page(""), "Kept");
}

#[test]
fn a_style_element_of_another_language_is_not_read() {
    let page = |kind: &str| {
        markdown(&format!(
            "<style type=\"{kind}\">.x {{ display: none }}</style><p>Kept</p><p class=\"x\">It</p>"
        ))
    };
    assert_eq!(page("text/less"), "Kept\n\nIt");
    assert_eq!(page(" TEXT/CSS "), "Kept");
}

#[test]
fn a_style_element_a_template_holds_is_not_read() {
    let html =
        "<template><style>.x { display: none }</style></template><p>Kept</p><p class=\"x\">It</p>";
    assert_eq!(markdown(html), "Kept\n\nIt");
}

#[test]
fn a_linked_sheet_is_not_downloaded() {
    let html = "<link rel=\"stylesheet\" href=\"https://example.com/hide.css\"><p>Kept</p><p class=\"x\">It</p>";
    assert_eq!(markdown(html), "Kept\n\nIt");
}

#[test]
fn media_queries_are_read_for_a_window_1280_by_839_on_a_1920_by_1080_screen() {
    assert!(!shown_under_media("(min-width: 1280px)"));
    assert!(shown_under_media("(min-width: 1281px)"));
    assert!(!shown_under_media("(max-height: 839px)"));
    assert!(shown_under_media("(max-height: 838px)"));
    assert!(!shown_under_media("(width >= 1024px)"));
    assert!(!shown_under_media("(1000px < width <= 1280px)"));
    assert!(shown_under_media("(1280px < width)"));
    assert!(!shown_under_media(
        "(min-device-width: 1920px) and (device-height: 1080px)"
    ));
    assert!(!shown_under_media("(orientation: landscape)"));
    assert!(shown_under_media("(orientation: portrait)"));
    assert!(!shown_under_media("(min-aspect-ratio: 3/2)"));
    assert!(shown_under_media("(min-aspect-ratio: 16/10)"));
    assert!(!shown_under_media("(resolution: 1dppx)"));
    assert!(shown_under_media("(min-resolution: 2dppx)"));
    assert!(!shown_under_media("(max-resolution: 96dpi)"));
}

#[test]
fn a_media_length_in_another_unit_is_read_by_fixed_factors() {
    // An em is 16 px: 80em is the window's 1280 px.
    assert!(!shown_under_media("(min-width: 80em)"));
    assert!(shown_under_media("(min-width: 80.1em)"));
    // A vw is 19.2 px, read off a 1920 px wide window.
    assert!(!shown_under_media("(max-width: 67vw)"));
    // A number with no unit is a length only when it is 0.
    assert!(!shown_under_media("(min-width: 0)"));
    assert!(shown_under_media("(min-width: 100)"));
}

#[test]
fn a_light_desktop_with_a_mouse_answers_the_discrete_media_features() {
    assert!(!shown_under_media("(prefers-color-scheme: light)"));
    assert!(shown_under_media("(prefers-color-scheme: dark)"));
    assert!(!shown_under_media("(hover: hover) and (pointer: fine)"));
    assert!(shown_under_media("(any-pointer: coarse)"));
    assert!(shown_under_media("(prefers-reduced-motion: reduce)"));
    assert!(!shown_under_media("(scripting: enabled)"));
    assert!(!shown_under_media("(color-gamut: srgb)"));
    assert!(shown_under_media("(color-gamut: p3)"));
    assert!(!shown_under_media("(color)"));
    assert!(shown_under_media("(monochrome)"));
    assert!(!shown_under_media("(grid: 0)"));
    assert!(shown_under_media("(grid)"));
}

#[test]
fn media_types_and_their_prefixes_are_read_for_a_screen() {
    assert!(!shown_under_media("screen"));
    assert!(!shown_under_media("only screen and (min-width: 1px)"));
    assert!(shown_under_media("print"));
    assert!(!shown_under_media("not print"));
    assert!(shown_under_media("not screen"));
    assert!(shown_under_media("not all and (min-width: 1px)"));
    assert!(!shown_under_media("not screen and (max-width: 1px)"));
    assert!(!shown_under_media("not (max-width: 1px)"));
    assert!(!shown_under_media("screen and not (max-width: 1px)"));
    // A deprecated type stands for all, its `not` turned over.
    assert!(shown_under_media("tv"));
    assert!(!shown_under_media("not tv"));
}

#[test]
fn a_media_feature_not_known_holds_for_nothing_not_even_negated() {
    assert!(shown_under_media("(foo)"));
    assert!(shown_under_media("not (foo)"));
    assert!(shown_under_media("not all and (min-foo: 1px)"));
    assert!(!shown_under_media("(foo) or (min-width: 1px)"));
    assert!(shown_under_media("not ((foo) or (max-width: 1px))"));
    assert!(shown_under_media("(width: auto)"));
    assert!(shown_under_media("(min-hover: hover)"));
}

#[test]
fn a_media_query_that_does_not_parse_is_not_all_and_its_list_read_on() {
    assert!(shown_under_media("screen and"));
    assert!(shown_under_media(
        "(min-width: 1px) and (max-width: 99999px) or (color)"
    ));
    assert!(!shown_under_media("screen and, (min-width: 1px)"));
    assert!(shown_under_media("(width: calc(100px))"));
    assert!(!shown_under_media("(min-width: 1px) , print"));
}

#[test]
fn a_media_list_that_does_not_tokenize_holds_for_nothing() {
    let page = |media: &str| {
        markdown(&format!(
            "<style media=\"{media}\">.x {{ display: none }}</style><p>Kept</p><p class=\"x\">It</p>"
        ))
    };
    assert_eq!(page("all; print"), "Kept\n\nIt");
    assert_eq!(page("(min-width: 600px"), "Kept\n\nIt");
    assert_eq!(page("(min-width: 600px)"), "Kept");
}

#[test]
fn rules_in_supports_are_read_and_in_other_at_rules_not() {
    assert!(!x_shown(
        "@supports (display: grid) { .x { display: none } }"
    ));
    assert!(x_shown(
        "@container (min-width: 1px) { .x { display: none } }"
    ));
    assert!(x_shown("@starting-style { .x { display: none } }"));
    assert!(x_shown(
        "@import url(hide.css); @font-face { font-family: a } p.y { display: none }"
    ));
}

#[test]
fn a_later_rule_wins_over_an_earlier_one_of_the_same_weight() {
    assert!(x_shown(".x { display: none } .x { display: block }"));
    assert!(!x_shown(".x { display: block } .x { display: none }"));
    // Of two declarations in one rule, the later.
    assert!(x_shown(".x { display: none; display: block }"));
}

#[test]
fn a_later_style_element_wins_over_an_earlier_one() {
    let page = |first: &str, second: &str| {
        markdown(&format!(
            "<style>{first}</style><style>{second}</style><p>Kept</p><p id=\"it\">It</p>"
        ))
    };
    assert_eq!(
        page("#it { display: none }", "#it { display: block }"),
        "Kept\n\nIt"
    );
    assert_eq!(
        page("#it { display: block }", "#it { display: none }"),
        "Kept"
    );
}

#[test]
fn a_more_specific_selector_wins_over_a_later_one() {
    assert!(!x_shown("#it { display: none } p.x { display: block }"));
    assert!(!x_shown("p.x { display: none } .x { display: block }"));
    assert!(!x_shown(
        "p.x { display: none } :where(#it) { display: block } :where(.x) { display: block }"
    ));
}

#[test]
fn a_class_whose_name_starts_with_an_escaped_digit_outweighs_a_later_element_selector() {
    let css =
        ".\\32xl\\:hidden, :not(.\\31 x) > .\\32xl\\:hidden { display: none } p { display: block }";
    assert!(!shown(
        css,
        "<p>Kept</p><p id=\"it\" class=\"2xl:hidden\">It</p>"
    ));
}

#[test]
fn an_important_declaration_wins_over_a_normal_one() {
    assert!(!x_shown(
        ".x { display: none !important } #it.x { display: block }"
    ));
    assert!(!x_shown(
        ".x { display: none ! IMPORTANT } .x { display: block }"
    ));
}

#[test]
fn a_style_attribute_wins_over_the_sheets_but_their_important_declarations() {
    let page = |css: &str, style: &str| {
        shown(
            css,
            &format!("<p>Kept</p><p id=\"it\" style=\"{style}\">It</p>"),
        )
    };
    assert!(page("#it { display: none }", "display: block"));
    assert!(!page("#it { display: none !important }", "display: block"));
    assert!(page(
        "#it { display: none !important }",
        "display: block !important"
    ));
    assert!(page("#it { display: block !important }", "display: none"));
}

#[test]
fn a_later_layer_wins_and_rules_outside_any_layer_win_over_every_layer() {
    assert!(!x_shown(
        "@layer a { .x { display: block } } @layer b { .x { display: none } }"
    ));
    assert!(x_shown(
        "@layer a, b; @layer b { .x { display: block } } @layer a { #it { display: none } }"
    ));
    assert!(x_shown(
        "@layer a { #it { display: none } } .x { display: block }"
    ));
    // A layer's own rules come after its sublayers'.
    assert!(!x_shown(
        "@layer a { .x { display: none } @layer b { #it { display: block } } }"
    ));
}

#[test]
fn of_important_declarations_an_earlier_layer_wins_and_any_layer_over_none() {
    assert!(!x_shown(
        "@layer a { .x { display: none !important } } @layer b { .x { display: block !important } }"
    ));
    assert!(!x_shown(
        "@layer a { .x { display: none !important } } .x { display: block !important }"
    ));
}

#[test]
fn an_anonymous_layer_is_a_layer_of_its_own_where_it_stands() {
    assert!(x_shown(
        ".x { display: block } @layer { .x { display: none } }"
    ));
    assert!(x_shown(
        "@layer base { .x { display: none } } @layer { .x { display: block } }"
    ));
    assert!(!x_shown(
        "@layer { .x { display: block } } @layer base { .x { display: none } }"
    ));
    assert!(x_shown(
        "@layer { .x { display: none } } @layer { .x { display: block } }"
    ));
}

#[test]
fn two_style_elements_anonymous_layers_are_two_layers() {
    let html = "<style>@layer { .x { display: block } } @layer later { .x { display: none } }</style>\
                <style>@layer { .x { display: block } }</style><p>Kept</p><p class=\"x\">It</p>";
    assert_eq!(markdown(html), "Kept\n\nIt");
}

#[test]
fn each_selector_of_a_nested_list_is_nested_on_its_own() {
    let css = ".card { > .a, .b { display: none } &.on, .x & { display: none } }";
    let body = "<div class=\"card\"><p class=\"a\">A</p><div><p class=\"b\">B</p></div></div>\
                <div class=\"card on\"><p>On</p></div><div class=\"x\"><div class=\"card\"><p>Under</p></div></div>\
                <p class=\"b\">Kept</p><div><p class=\"a\">Kept too</p></div>";
    assert_eq!(styled(css, body), "Kept\n\nKept too");
}

#[test]
fn an_ampersand_in_a_quoted_string_is_no_nesting_selector() {
    let css = ".card { [data-x=\"a&b\"] { display: none } }";
    let body =
        "<div class=\"card\"><p data-x=\"a&amp;b\">In</p></div><p data-x=\"a&amp;b\">Kept</p>";
    assert_eq!(styled(css, body), "Kept");
}

#[test]
fn declarations_in_a_conditional_rule_nested_in_a_rule_apply_to_its_selector() {
    assert!(!x_shown(".x { @media screen { display: none } }"));
    assert!(x_shown(".x { @media print { display: none } }"));
    assert!(!x_shown(
        ".x { @supports (display: grid) { display: none } }"
    ));
}

#[test]
fn an_invisible_element_with_nothing_visible_inside_is_left_out() {
    let css = ".v { visibility: hidden } .s { visibility: visible }";
    assert_eq!(
        styled(css, "<p>Kept</p><div class=\"v\"><p>Gone</p></div>"),
        "Kept"
    );
    let written = styled(
        css,
        "<p>Kept</p><div class=\"v\"><p class=\"s\">Seen</p></div>",
    );
    assert!(written.contains("Seen"), "{written}");
    assert_eq!(
        styled(
            ".v { visibility: collapse }",
            "<p>Kept</p><p class=\"v\">Gone</p>"
        ),
        "Kept"
    );
}

#[test]
fn a_transparent_element_is_left_out_only_when_set_over_the_page() {
    let page = |css: &str| shown(css, "<p>Kept</p><div><p id=\"it\" class=\"x\">It</p></div>");
    assert!(!page(".x { position: fixed; opacity: 0 }"));
    assert!(!page(".x { position: absolute; opacity: 4% }"));
    assert!(page(".x { position: absolute; opacity: 0.1 }"));
    assert!(page(".x { opacity: 0 }"));
    assert!(page(".x { position: fixed; opacity: var(--shown) }"));
}

/// Beside words drawn (no icon's name, tests/names.rs).
#[test]
fn a_box_of_at_most_1_px_that_clips_what_it_holds_is_left_out() {
    let clipped = |size: &str| {
        !shown(
            &format!(".x {{ width: {size}; height: {size}; overflow: hidden }}"),
            "<div><p>Kept</p><div id=\"it\" class=\"x\">It</div></div>",
        )
    };
    assert!(clipped("1px"));
    assert!(clipped("+1px"));
    assert!(clipped("1e0px"));
    assert!(clipped("0"));
    assert!(!clipped("2px"));
    assert!(!clipped("1em"));
}

#[test]
fn an_inline_box_is_never_clipped_by_its_size() {
    let css = ".x { width: 1px; height: 1px; overflow: hidden } .b { display: block }";
    assert!(shown(
        css,
        "<p>Kept <span id=\"it\" class=\"x\">It</span></p>"
    ));
    assert!(!shown(
        css,
        "<p>Kept <span id=\"it\" class=\"x b\">It</span></p>"
    ));
    assert!(!shown(
        ".x { width: 1px; height: 1px; clip: rect(0 0 0 0); position: absolute }",
        "<p>Kept <span id=\"it\" class=\"x\">It</span></p>"
    ));
}

#[test]
fn a_clip_that_leaves_nothing_hides_its_element() {
    assert!(!x_shown(".x { clip-path: inset(50%) }"));
    assert!(!x_shown(".x { clip-path: circle(0) }"));
    assert!(x_shown(".x { clip-path: inset(10%) }"));
    assert!(!x_shown(
        ".x { position: absolute; clip: rect(1px, 1px, 1px, 1px) }"
    ));
    assert!(x_shown(".x { clip: rect(1px, 1px, 1px, 1px) }"));
}

#[test]
fn what_an_element_whose_content_is_skipped_holds_is_left_out() {
    let css = ".x { content-visibility: hidden }";
    assert_eq!(
        styled(css, "<p>Kept</p><div class=\"x\"><p>Gone</p></div>"),
        "Kept"
    );
}

#[test]
fn what_a_hidden_element_holds_is_left_out_whatever_its_own_style() {
    let css = ".x { display: none } .y { display: block; visibility: visible }";
    assert_eq!(
        styled(
            css,
            "<p>Kept</p><div class=\"x\"><p class=\"y\">Gone</p></div>"
        ),
        "Kept"
    );
}

#[test]
fn nothing_is_hovered_focused_or_open_and_every_element_is_defined() {
    assert!(!x_shown(
        ".x:not(:hover):not(:focus-within) { display: none }"
    ));
    assert!(x_shown(".x:focus { display: none }"));
    assert!(x_shown(
        "dialog:modal ~ .x, .x:popover-open { display: none }"
    ));
    assert!(!x_shown(".x:defined { display: none }"));
    assert!(!x_shown(
        ".x:not(:visited):link, .x:not(:active) { display: none }"
    ));
}

#[test]
fn a_selector_naming_a_pseudo_class_not_read_is_left_out_and_its_list_kept() {
    assert!(!x_shown(".x:dir(rtl), #it { display: none }"));
    assert!(x_shown(
        ":not(:-moz-focusring) .x, .x:target { display: none }"
    ));
    assert!(x_shown(
        ".x:host, .x:not(:-webkit-autofill) { display: none }"
    ));
    assert!(!x_shown(".x:matches(p) { display: none }"));
}

#[test]
fn a_selector_of_a_pseudo_element_styles_no_element() {
    assert!(x_shown(".x::before { display: none }"));
    assert!(!x_shown(
        ".x::before, .x::-webkit-scrollbar, #it { display: none }"
    ));
    assert!(x_shown(".x:before { display: none }"));
}

#[test]
fn a_selector_list_that_does_not_parse_is_no_rule() {
    assert!(x_shown(".x, 1p { display: none }"));
    assert!(!x_shown(".x, .y { display: none }"));
}

#[test]
fn form_controls_are_checked_as_their_markup_says() {
    let css = ":checked + label { display: none }";
    let body = "<p>Kept</p>\
                <input type=\"checkbox\" checked><label>Box</label>\
                <input type=\"radio\" name=\"r\" checked><label>First</label>\
                <input type=\"radio\" name=\"r\" checked><label>Second</label>\
                <input type=\"radio\" checked><label>Unnamed</label>\
                <input type=\"checkbox\"><label>Unchecked</label>";
    let written = styled(css, body);
    for gone in ["Box", "Second", "Unnamed"] {
        assert!(!written.contains(gone), "{gone}: {written}");
    }
    for kept in ["First", "Unchecked"] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
}

#[test]
fn an_option_is_checked_as_its_list_selects_it() {
    let css = "p:has(option:checked) .o { display: none }";
    assert!(!shown(
        css,
        "<p>Kept</p><p><select><option>A</option></select><span class=\"o\" id=\"it\">It</span></p>"
    ));
    assert!(shown(
        css,
        "<p>Kept</p><p><select size=\"3\"><option>A</option></select><span class=\"o\">It</span></p>"
    ));
    assert!(!shown(
        css,
        "<p>Kept</p><p><select size=\"3\"><option selected>A</option></select><span class=\"o\">It</span></p>"
    ));
}

#[test]
fn form_controls_are_disabled_as_their_markup_says() {
    let css = ":disabled + label, :enabled + b { display: none }";
    let body = "<p>Kept</p>\
                <fieldset disabled><legend><input><label>In legend</label></legend>\
                <input><label>In fieldset</label></fieldset>\
                <input disabled><label>Disabled</label>\
                <input><label>Enabled</label><input><b>Bold</b><span></span><b>Not a control</b>";
    let written = styled(css, body);
    for gone in ["In fieldset", "Disabled", "Bold"] {
        assert!(!written.contains(gone), "{gone}: {written}");
    }
    for kept in ["In legend", "Enabled", "Not a control"] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
}

#[test]
fn read_write_required_and_optional_are_read_from_the_markup() {
    let page = |css: &str, control: &str| {
        shown(
            css,
            &format!("<p>Kept</p>{control}<label id=\"it\">It</label>"),
        )
    };
    assert!(!page(":read-write + label { display: none }", "<input>"));
    assert!(page(
        ":read-write + label { display: none }",
        "<input readonly>"
    ));
    assert!(!page(
        ":read-only + label { display: none }",
        "<input type=\"checkbox\">"
    ));
    assert!(!page(
        ":read-write + label { display: none }",
        "<div contenteditable>x</div>"
    ));
    assert!(!page(
        ":required + label { display: none }",
        "<input required>"
    ));
    assert!(page(
        ":required + label { display: none }",
        "<input type=\"HIDDEN\" required>"
    ));
    assert!(!page(
        ":optional + label { display: none }",
        "<select></select>"
    ));
}

#[test]
fn links_and_empty_elements_are_read_from_the_markup() {
    assert!(!shown(
        ":any-link + .x { display: none }",
        "<p>Kept</p><a href=\"/a\">A</a><p class=\"x\">It</p>"
    ));
    assert!(shown(
        ":any-link + .x { display: none }",
        "<p>Kept</p><a>A</a><p class=\"x\">It</p>"
    ));
    assert!(!shown(
        ".e:empty + .x { display: none }",
        "<p>Kept</p><div class=\"e\"><!-- a note --></div><p class=\"x\">It</p>"
    ));
    assert!(shown(
        ".e:empty + .x { display: none }",
        "<p>Kept</p><div class=\"e\"> </div><p class=\"x\">It</p>"
    ));
}

#[test]
fn a_language_is_the_nearest_lang_else_the_pages_pragma() {
    let css = ":lang(de) { display: none } :lang(\"en-US\") .x { display: none }";
    assert!(!shown(
        css,
        "<p>Kept</p><div lang=\"de-CH\"><p id=\"it\">It</p></div>"
    ));
    assert!(!shown(
        css,
        "<p lang=\"en\">Kept</p><div lang=\"en-us\"><p class=\"x\">It</p></div>"
    ));
    assert!(shown(
        css,
        "<p>Kept</p><div lang=\"en\"><p class=\"x\">It</p></div>"
    ));
    let pragma = "<meta http-equiv=\"content-language\" content=\"de\"><style>p:lang(de) { display: none }</style>\
                  <p>Gone</p><div lang=\"fr\"><p>Kept</p></div>";
    assert_eq!(markdown(pragma), "Kept");
}

#[test]
fn a_selector_asking_ancestors_matches_only_under_them() {
    let css = ".gone .x, .a + .b .x, .c > p > .x { display: none }";
    assert!(shown(
        css,
        "<p>Kept</p><div><p id=\"it\" class=\"x\">It</p></div>"
    ));
    assert!(!shown(
        css,
        "<p>Kept</p><div class=\"gone\"><div><p id=\"it\" class=\"x\">It</p></div></div>"
    ));
    assert!(!shown(
        css,
        "<p class=\"a\">Kept</p><div class=\"b\"><p id=\"it\" class=\"x\">It</p></div>"
    ));
    assert!(shown(
        css,
        "<p class=\"b\">Kept</p><div class=\"a\"><p id=\"it\" class=\"x\">It</p></div>"
    ));
    assert!(!shown(
        css,
        "<p>Kept</p><div class=\"c\"><p><span id=\"it\" class=\"x\">It</span></p></div>"
    ));
}

#[test]
fn attribute_selectors_match_as_html_reads_attributes() {
    assert!(!x_shown("[id=it] { display: none }"));
    assert!(!x_shown("[class~=x] { display: none }"));
    assert!(!x_shown("p[ID=\"IT\" i] { display: none }"));
    assert!(x_shown("[id=IT] { display: none }"));
    assert!(!shown(
        "[data-state=closed] { display: none }",
        "<p>Kept</p><p id=\"it\" data-state=\"closed\">It</p>"
    ));
    assert!(!shown(
        "input[type=HIDDEN] + p { display: none }",
        "<p>Kept</p><input type=\"hidden\"><p id=\"it\">It</p>"
    ));
}

/// Whether `It`, held as `inside` in a declarative shadow root of a host with `host` as its
/// attributes, is shown under `css`.
fn shown_in_shadow_root(css: &str, host: &str, inside: &str) -> bool {
    shown(
        css,
        &format!(
            "<p>Kept</p><x-card {host}><template shadowrootmode=\"open\">{inside}</template></x-card>"
        ),
    )
}

#[test]
fn a_style_attribute_in_a_shadow_root_is_read() {
    assert!(!shown_in_shadow_root(
        "",
        "",
        "<p style=\"display: none\">It</p>"
    ));
    assert!(!shown_in_shadow_root(
        "",
        "",
        "<div style=\"visibility: hidden\"><p>It</p></div>"
    ));
    assert!(shown_in_shadow_root(
        "",
        "",
        "<p style=\"display: block\">It</p>"
    ));
}

#[test]
fn the_pages_sheets_do_not_reach_into_a_shadow_root() {
    assert!(shown_in_shadow_root(
        "p.x { display: none }",
        "",
        "<p class=\"x\">It</p>"
    ));
    assert!(!shown_in_shadow_root(
        "x-card { display: none }",
        "",
        "<p>It</p>"
    ));
}

/// A shadow root's own sheet reaches its own tree alone.
#[test]
fn a_shadow_roots_own_sheet_reaches_its_tree() {
    let own = "<style>.gone { display: none }</style>";
    assert!(!shown_in_shadow_root(
        "",
        "",
        &format!("{own}<div class=\"gone\"><p>It</p></div>")
    ));
    assert!(!shown_in_shadow_root(
        "",
        "",
        "<style>main p { display: none }</style><main><p>It</p></main>"
    ));
    assert!(shown(
        "",
        &format!(
            "<p class=\"gone\" id=\"it\">It</p><x-card><template shadowrootmode=\"open\">{own}<p>Kept</p></template></x-card>"
        )
    ));
    assert!(shown_in_shadow_root(
        "",
        "",
        &format!(
            "{own}<x-inner><template shadowrootmode=\"open\"><p class=\"gone\">It</p></template></x-inner>"
        )
    ));
    assert!(shown_in_shadow_root(
        "",
        "",
        "<style>:host { display: none }</style><p>It</p>"
    ));
}

#[test]
fn what_a_shadow_root_holds_inherits_from_its_host() {
    assert!(!shown_in_shadow_root(
        "",
        "style=\"visibility: hidden\"",
        "<p>It</p>"
    ));
    assert!(shown_in_shadow_root(
        "",
        "style=\"visibility: hidden\"",
        "<p style=\"visibility: visible\">It</p>"
    ));
}
