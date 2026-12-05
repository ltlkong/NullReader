//! Folded sections, which a reader opens with a click, are written though the page does not draw
//! them until then.

use crate::support::{fixture, markdown};

/// A page whose main content is `html`, under a title.
fn written(html: &str) -> String {
    markdown(&format!("<main><h1>Kettle</h1>{html}</main>"))
}

/// Read from markup alone: a panel named by its control, a `details` body and a `hidden` tab panel
/// are written.
#[test]
fn a_pages_folded_sections_are_written() {
    let written = fixture(
        "local.test-folded-sections.html",
        "https://local.test/folded-sections",
    );
    for held in [
        "Delivery takes three to five working days across the country.",
        "Wipe clean with a damp cloth and keep the frame away from direct heat.",
        "Details body text that a reader opens.",
        "The second tab's text, folded away.",
    ] {
        assert!(written.contains(held), "{held}: {written}");
    }
    assert!(
        !written.contains("Hidden inside the named panel."),
        "{written}"
    );
}

#[test]
fn a_folded_section_a_control_opens_is_written_with_what_it_holds() {
    let written = written(
        "<a role=\"button\" aria-expanded=\"false\">Item details</a>\
         <div style=\"display:none\"><p>Material: steel</p><p>Hand wash only</p></div>",
    );
    assert!(written.contains("Material: steel"), "{written}");
    assert!(written.contains("Hand wash only"), "{written}");
}

#[test]
fn what_a_folded_section_hides_by_its_own_markup_stays_out() {
    let written = written(
        "<button aria-expanded=\"false\">Care</button>\
         <div hidden><p>Hand wash only</p><p hidden>Internal note</p></div>",
    );
    assert!(written.contains("Hand wash only"), "{written}");
    assert!(!written.contains("Internal note"), "{written}");
}

#[test]
fn a_menus_content_and_what_nothing_opens_are_not_written() {
    let written = written(
        "<button aria-expanded=\"false\" aria-haspopup=\"true\">Account</button>\
         <div hidden><p>Sign out</p></div><div style=\"display:none\"><p>Tracking text</p></div>",
    );
    assert!(!written.contains("Sign out"), "{written}");
    assert!(!written.contains("Tracking text"), "{written}");
}

#[test]
fn a_navigation_a_dialog_or_a_field_a_control_opens_is_no_folded_section() {
    let written = written(
        "<button aria-expanded=\"false\" aria-controls=\"menu\">Menu</button>\
         <nav id=\"menu\" hidden><a href=\"/a\">Hidden link</a></nav>\
         <button aria-expanded=\"false\" aria-controls=\"ask\">Ask</button>\
         <dialog id=\"ask\"><p>Dialog text</p></dialog>\
         <button aria-expanded=\"false\">More</button><input type=\"hidden\" value=\"Token\">\
         <div hidden><p>Not this</p></div>",
    );
    for lacked in ["Hidden link", "Dialog text", "Not this"] {
        assert!(!written.contains(lacked), "{lacked}: {written}");
    }
}

#[test]
fn a_tab_panel_is_written_when_one_of_its_tabs_is_shown() {
    let written = written(
        "<div role=\"tablist\"><button role=\"tab\" id=\"tab-1\">Specs</button></div>\
         <div role=\"tabpanel\" aria-labelledby=\"tab-1 note\" hidden><p>Weight 2 kg</p></div>\
         <span id=\"note\" hidden>n</span>",
    );
    assert!(written.contains("Weight 2 kg"), "{written}");
}

/// Tab panels folded by their own style.
#[test]
fn tab_panels_open_with_what_folds_them_unless_a_dialog_a_menu_or_an_unshown_tab() {
    let closed = "style=\"display: none\"";
    let written = written(&format!(
        "<div role=\"tablist\"><div role=\"tab\" aria-controls=\"aspect-0\">Performance</div>\
         <div role=\"tab\" aria-controls=\"aspect-1\">Battery life</div></div>\
         <div {closed}><div {closed}><div id=\"aspect-0\" role=\"tabpanel\" {closed}>\
         <p>Forty customers mention performance.</p></div>\
         <div id=\"aspect-1\" role=\"tabpanel\" {closed}><p>Seven customers mention battery life.</p>\
         </div></div></div>\
         <div role=\"tablist\"><button role=\"tab\" aria-controls=\"sheet-0\">Sizes</button></div>\
         <div role=\"dialog\" {closed}><div id=\"sheet-0\" role=\"tabpanel\" {closed}>\
         <p>The size chart drawn over the page.</p></div></div>\
         <div role=\"tablist\"><button role=\"tab\" aria-haspopup=\"menu\" aria-controls=\"menu-0\">\
         Options</button></div>\
         <div id=\"menu-0\" role=\"tabpanel\" {closed}><p>The options menu drawn over the page.</p></div>\
         <div {closed} role=\"tablist\"><button role=\"tab\" aria-controls=\"unseen-0\">Unseen</button></div>\
         <div id=\"unseen-0\" role=\"tabpanel\" {closed}><p>The panel of a tab not shown.</p></div>"
    ));
    assert!(
        written.contains(
            "Forty customers mention performance.\n\nSeven customers mention battery life."
        ),
        "{written}"
    );
    for lacked in ["size chart", "options menu", "a tab not shown"] {
        assert!(!written.contains(lacked), "{lacked}: {written}");
    }
}

#[test]
fn a_control_names_the_first_element_of_an_id_the_page_repeats() {
    let written = written(
        "<button aria-expanded=\"false\" aria-controls=\"care\">Care</button>\
         <div id=\"care\" hidden><p>Hand wash only</p></div>\
         <div id=\"care\" hidden><p>Second copy</p></div>",
    );
    assert!(written.contains("Hand wash only"), "{written}");
    assert!(!written.contains("Second copy"), "{written}");
}

#[test]
fn a_closed_details_body_hidden_by_its_markup_and_a_cloaked_answer_are_written() {
    let written = written(
        "<details><summary>Returns</summary><div hidden><p>Within thirty days.</p></div></details>\
         <button>Is it dishwasher safe?</button><div v-cloak style=\"display:none\">\
         <p>Yes, on the top rack.</p></div>\
         <button>Template</button><div v-cloak style=\"display:none\"><p>{{ answer }}</p></div>",
    );
    assert!(written.contains("Within thirty days."), "{written}");
    assert!(written.contains("Yes, on the top rack."), "{written}");
    assert!(!written.contains("answer"), "{written}");
}

/// What a control opens is shown, its content folded by its parts' own markup.
#[test]
fn the_parts_folded_under_what_a_control_opens_are_written_when_more_than_a_tip() {
    let written = written(
        "<button aria-expanded=\"false\">Specifications</button>\
         <div><div hidden><p>Frame of recycled aluminium, weighing one point two kilograms.</p></div></div>\
         <button aria-expanded=\"false\">Help</button>\
         <span><span style=\"display:none\">Short tip</span></span>",
    );
    assert!(written.contains("recycled aluminium"), "{written}");
    assert!(!written.contains("Short tip"), "{written}");
}

/// A popover is opened over the page, not folded in it.
#[test]
fn a_popover_a_collapsed_control_opens_is_no_folded_section() {
    let written = written(
        "<button aria-expanded=\"false\">Commit</button>\
         <span popover=\"auto\" aria-hidden=\"true\">Open commit details</span>\
         <button aria-expanded=\"false\" aria-controls=\"symbols\">Symbols</button>\
         <div id=\"symbols\" popover>The symbols panel lists every function and type of the file.</div>\
         <button aria-expanded=\"false\">Notes</button>\
         <div><div popover=\"manual\">A popover under what the control opens, more than a tip holds.</div></div>\
         <button aria-expanded=\"false\" aria-controls=\"care\">Care</button>\
         <div id=\"care\" hidden><p>Hand wash only</p></div>\
         <details><summary>Delivery</summary><p>Three to five working days.</p></details>\
         <div role=\"tablist\"><button role=\"tab\" aria-controls=\"specs\">Specs</button></div>\
         <div role=\"tabpanel\" id=\"specs\" hidden><p>Frame of recycled aluminium.</p></div>",
    );
    for lacked in [
        "Open commit details",
        "symbols panel",
        "more than a tip holds",
    ] {
        assert!(!written.contains(lacked), "{lacked}: {written}");
    }
    for held in [
        "Hand wash only",
        "Three to five working days.",
        "Frame of recycled aluminium.",
    ] {
        assert!(written.contains(held), "{held}: {written}");
    }
}
