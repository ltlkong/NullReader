//! Declarative shadow roots: drawn as their host's content, the host's own children only where the
//! tree's slots take them, a slot that takes none drawing its fallback.

use crate::support::{fixture, markdown};

#[test]
fn a_shadow_root_is_drawn_where_its_host_stands() {
    assert_eq!(
        markdown(
            "<p>Before</p><card-box><template shadowrootmode=\"open\"><h2>Inside</h2>\
             <p>Shadow text.</p></template></card-box><p>After</p>"
        ),
        "Before\n\n## Inside\n\nShadow text.\n\nAfter"
    );
}

/// GitHub's dates: the host holds the date, its shadow root draws how long ago it was, with no
/// slot.
#[test]
fn a_hosts_own_children_no_slot_takes_are_not_drawn() {
    let date = |ago: &str, day: &str| {
        format!(
            "<relative-time datetime=\"2026-11-19T10:15:35.000Z\" title=\"{day}\">\
             <template shadowrootmode=\"open\"><span part=\"root\">{ago}</span></template>\
             {day}</relative-time>"
        )
    };
    let page = format!(
        "<p><a href=\"/commit/c01b66b\">c01b66b</a> · {}</p>\
         <table><thead><tr><th>Name</th><th>Last commit message</th><th>Last commit date</th>\
         </tr></thead><tbody>\
         <tr><td>.configurations</td><td>build: update WinGet</td><td>{}</td></tr>\
         <tr><td>.github</td><td>tools: set GHA cache</td><td>{}</td></tr>\
         </tbody></table>",
        date("53 minutes ago", "Nov 24, 2026"),
        date("5 days ago", "Nov 19, 2026"),
        date("8 hours ago", "Nov 24, 2026"),
    );
    assert_eq!(
        markdown(&page),
        "[c01b66b](https://example.com/commit/c01b66b) · 53 minutes ago\n\n\
         | Name | Last commit message | Last commit date |\n\
         | --- | --- | --- |\n\
         | .configurations | build: update WinGet | 5 days ago |\n\
         | .github | tools: set GHA cache | 8 hours ago |"
    );
}

#[test]
fn named_slots_take_their_children_and_the_default_slot_the_rest() {
    assert_eq!(
        markdown(
            "<user-card><template shadowrootmode=\"open\"><h2><slot name=\"name\"></slot></h2>\
             <p>Joined <slot name=\"joined\"></slot>.</p><div><slot></slot></div></template>\
             <p>Writes about trains.</p><span slot=\"joined\">in 2019</span>\
             <span slot=\"name\">Ada</span>Likes maps.</user-card>"
        ),
        "## Ada\n\nJoined in 2019.\n\nWrites about trains.\n\nLikes maps."
    );
}

#[test]
fn a_child_no_slot_takes_is_left_out() {
    assert_eq!(
        markdown(
            "<price-tag><template shadowrootmode=\"open\"><p><slot name=\"price\"></slot></p>\
             </template><span slot=\"price\">$12.99</span><span slot=\"old\">$15.00</span>\
             <span>Unnamed, and no default slot.</span></price-tag>"
        ),
        "$12.99"
    );
}

#[test]
fn a_distributed_tab_keeps_its_disconnected_code_panel() {
    let output = markdown(
        "<code-tabs><template shadowrootmode=open><div role=tablist><slot name=tab></slot></div>\
         <slot name=active></slot></template>\
         <button slot=tab role=tab aria-selected=false aria-controls=style>CSS</button>\
         <div id=style role=tabpanel><div role=textbox aria-multiline=true contenteditable=true data-language=css>\
         <div>p {</div><div>  color: red;</div><div>}</div></div></div>\
         <button slot=tab role=tab aria-selected=true aria-controls=markup>HTML</button>\
         <div id=markup slot=active role=tabpanel><pre><code>&lt;p&gt;Hi&lt;/p&gt;</code></pre></div>\
         <div role=tabpanel id=unused><pre>Private source</pre></div></code-tabs>",
    );
    let css = output
        .find("```css\np {\n  color: red;\n}\n```")
        .expect("CSS code with its indentation");
    let page = output.find("<p>Hi</p>").expect("HTML source");
    assert!(css < page && !output.contains("Private source"), "{output}");
}

#[test]
fn a_slot_that_takes_nothing_draws_its_fallback() {
    assert_eq!(
        markdown(
            "<order-status><template shadowrootmode=\"open\"><p>Status: \
             <slot name=\"status\">unknown</slot></p><p><slot>No notes.</slot></p></template>\
             <span slot=\"carrier\">Carrier</span></order-status>\
             <order-status><template shadowrootmode=\"open\"><p>Status: \
             <slot name=\"status\">unknown</slot></p></template>\
             <b slot=\"status\">shipped</b></order-status>"
        ),
        "Status: unknown\n\nNo notes.\n\nStatus: **shipped**"
    );
}

#[test]
fn the_older_attribute_and_nested_roots_are_read_too() {
    assert_eq!(
        markdown(
            "<outer-box><template shadowroot=\"open\"><p>Outer.</p><inner-box>\
             <template shadowrootmode=\"closed\"><p>Inner.</p><slot></slot></template>\
             <slot name=\"passed\"></slot></inner-box></template>\
             <p slot=\"passed\">Passed on.</p></outer-box>"
        ),
        "Outer.\n\nInner.\n\nPassed on."
    );
}

#[test]
fn a_template_kept_for_later_shows_nothing() {
    assert_eq!(
        markdown("<template><p>Later.</p></template><p>Shown.</p>"),
        "Shown."
    );
}

/// A product card, a price tag and a script's card, each in a declarative shadow root.
#[test]
fn components_drawn_in_shadow_roots_show_their_content() {
    let written = fixture(
        "local.test-shadow-roots.html",
        "https://local.test/shadow-roots",
    );
    assert_eq!(
        written,
        "# Shadow roots\n\n## Slotted card title\n\nDeclarative shadow text inside the card.\n\n\
         The card's own child, slotted by default.\n\n$12.99\n\n\
         Text a script put in an open shadow root."
    );
}

/// A page drawn wholly in shadow roots, with a template kept for a script.
#[test]
fn a_page_drawn_in_shadow_roots_is_not_empty() {
    let written = fixture(
        "local.test-page-in-shadow-roots.html",
        "https://local.test/page-in-shadow-roots",
    );
    assert!(written.contains("## Dauerhaft tiefe Preise."), "{written}");
    assert!(
        written.contains("Alles, immer und dauerhaft günstig."),
        "{written}"
    );
    assert!(!written.contains("Kept for later by a script"), "{written}");
}
