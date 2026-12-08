//! Tables: layout tables as blocks.

use crate::support::{self, markdown};
use doc_markdown::{KeepAll, Links, Options, convert};
use pulldown_cmark::{Event, Options as Read, Parser, Tag, TagEnd};

/// A fixture page's Markdown, read at its address.
fn fixture(name: &str, url: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/tables/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let html = std::fs::read(path).expect("a fixture");
    let page = support::parsed(&String::from_utf8_lossy(&html), url);
    convert(&page, &Options::default(), &mut KeepAll).expect("a conversion")
}

/// The tables GFM reads in Markdown: each a list of its rows, each row its cells' text.
fn tables_read(markdown: &str) -> Vec<Vec<Vec<String>>> {
    let mut tables = Vec::new();
    let mut cell: Option<String> = None;
    for event in Parser::new_ext(markdown, Read::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Table(_)) => tables.push(Vec::new()),
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                tables.last_mut().expect("a table").push(Vec::new());
            }
            Event::Start(Tag::TableCell) => cell = Some(String::new()),
            Event::End(TagEnd::TableCell) => {
                let row = tables.last_mut().and_then(|rows| rows.last_mut());
                row.expect("a row").push(cell.take().expect("a cell"));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(cell) = &mut cell {
                    cell.push_str(&text);
                }
            }
            Event::InlineHtml(html) if html.as_ref() == "<br>" => {
                if let Some(cell) = &mut cell {
                    cell.push('\n');
                }
            }
            _ => {}
        }
    }
    tables
}

fn rows(table: &[&[&str]]) -> Vec<Vec<String>> {
    table
        .iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect()
}

#[test]
fn a_data_table_is_a_gfm_table() {
    let html = "<table><thead><tr><th>Name</th><th>Price</th></tr></thead>\
                <tbody><tr><td>Tea</td><td>$3</td></tr><tr><td>Cake</td><td>$5</td></tr></tbody></table>";
    let written = markdown(html);
    assert_eq!(
        written,
        "| Name | Price |\n| --- | --- |\n| Tea | $3 |\n| Cake | $5 |"
    );
    assert_eq!(
        tables_read(&written),
        vec![rows(&[&["Name", "Price"], &["Tea", "$3"], &["Cake", "$5"]])]
    );
}

#[test]
fn a_blank_spanning_corner_keeps_grouped_column_headers() {
    let written = markdown(
        "<table><tr><td rowspan=2>&nbsp;</td><th colspan=2>West</th><th colspan=2>East</th></tr>\
        <tr><th>Actual</th><th>Target</th><th>Actual</th><th>Target</th></tr>\
        <tr><th scope=row>Q1</th><td>20</td><td>30</td><td>40</td><td>50</td></tr></table>",
    );
    assert_eq!(
        tables_read(&written),
        vec![rows(&[
            &[
                "",
                "West\nActual",
                "West\nTarget",
                "East\nActual",
                "East\nTarget"
            ],
            &["Q1", "20", "30", "40", "50"]
        ])]
    );
}

#[test]
fn responsive_column_copies_are_folded_only_when_the_cells_agree() {
    let html = "<table><thead><tr><th colspan=2>Item</th><th>Item</th><th>Status</th></tr></thead>\
        <tbody><tr><td colspan=2><a href='/tea'>Tea</a></td><td><a href='/tea'>Tea</a></td><td>In stock</td></tr>\
        <tr><td colspan=2><a href='/cake'>Cake</a></td><td><a href='/cake'>Cake</a></td><td>Sold out</td></tr>\
        <tr><td colspan=4>All items</td></tr></tbody></table>";
    assert_eq!(
        tables_read(&markdown(html)),
        vec![rows(&[
            &["Item", "Status"],
            &["Tea", "In stock"],
            &["Cake", "Sold out"],
            &["All items", ""],
        ])]
    );
    let other_link = html.replacen("<td><a href='/tea'>", "<td><a href='/green-tea'>", 1);
    assert_eq!(
        tables_read(&markdown(&other_link))[0][0],
        ["Item", "Item", "Status"]
    );
    let same_span = html.replace(" colspan=2", "");
    assert_eq!(
        tables_read(&markdown(&same_span))[0][0],
        ["Item", "Item", "Status"]
    );
}

#[test]
fn a_table_that_lays_the_page_out_is_its_blocks() {
    // Its role says so; a cell holding a table with no header anywhere.
    for html in [
        "<table role=presentation><tr><th>Menu</th></tr><tr><td>Body words</td></tr></table>",
        "<table><tr><td><table><tr><td>Inner</td></tr><tr><td>Lines</td></tr></table></td></tr>\
         <tr><td>Below</td></tr></table>",
        "<table><tr><td>Left column</td><td>Right column</td></tr></table>",
    ] {
        let written = markdown(html);
        assert!(!written.contains('|'), "{written}");
        assert!(written.contains("\n\n"), "each cell a block: {written}");
    }
}

#[test]
fn a_table_with_a_header_holds_data_whatever_it_holds() {
    let html = "<table><tr><th>Group</th><th>Links</th></tr>\
                <tr><td>Fruit</td><td><ul><li>Apple</li><li>Pear</li></ul></td></tr></table>";
    let written = markdown(html);
    assert_eq!(
        tables_read(&written),
        vec![rows(&[&["Group", "Links"], &["Fruit", "Apple\nPear"]])]
    );
}

#[test]
fn cells_stand_on_the_grid_of_their_row_and_column_spans() {
    let written = fixture(
        "local.test-paragraph-in-cell-row-spans.html",
        "https://wiki.local.test/wiki/board",
    );
    assert!(
        written
            .contains("| 型号 | Model | 内存 | 尺寸 | 以太网 | Wi-Fi | GPIO | 发布时间 | 停产 |")
    );
    assert!(written.contains("| 示例板 1 | B | 512 MB（256MB） | 标准<br>(85.60 mm × 56.5"));
    // A cell spanning rows stands where it starts, the slots it covers empty.
    assert!(
        written.contains("| | A | 256MB | | 否 | | | 2013 | 是 |"),
        "{written}"
    );
    assert!(!written.contains("\n\n标准\n\n"));
}

#[test]
fn a_cell_spanning_columns_heads_each_and_no_column_is_made_of_a_span_alone() {
    let html = "<table><tr><th colspan=2>Population</th><th>Area</th></tr>\
                <tr><th>2010</th><th>2020</th><th>km²</th></tr>\
                <tr><td>1</td><td>2</td><td colspan=1000>3</td></tr></table>";
    let written = markdown(html);
    assert_eq!(
        tables_read(&written),
        vec![rows(&[
            &["Population\n2010", "Population\n2020", "Area\nkm²"],
            &["1", "2", "3"],
        ])]
    );
}

#[test]
fn a_title_row_over_every_column_is_written_before_the_table() {
    let written = fixture(
        "local.test-climate-title-row.html",
        "https://wiki.local.test/wiki/Exampleton",
    );
    assert!(written.contains(
        "\nClimate data for Exampleton ([Old Town](https://wiki.local.test/wiki/Old_Town))"
    ));
    assert!(written.contains(
        "| Month | Jan | Feb | Mar | Apr | May | Jun | Jul | Aug | Sep | Oct | Nov | Dec | Year |\n| --- |"
    ));
    assert!(!written.contains("| Climate data for Exampleton"));
}

#[test]
fn cells_under_a_header_write_their_lines_parted_by_line_breaks_and_pipes_escaped() {
    let written = fixture(
        "local.test-comparison-grid.html",
        "https://shop.local.test/notebook-13/p/1",
    );
    assert!(written.contains("| PRICE | $939.99 | $2,049.00<br>Black Friday Deal"));
    assert!(written.contains("<br>List Price: $2,249.00 | Not available |"));
    assert!(
        written.contains(
            "| FINISH | Silver, Pink, Yellow, Indigo | Sky Blue, Silver, Gold, Dark Blue |"
        )
    );
    assert!(
        written.contains("| STORAGE | From \\| 256GB \\| storage | From \\| 512GB \\| storage |")
    );
    assert!(!written.contains("\n\nPRICE\n\n"));
    let tables = tables_read(&written);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0][3][1], "From | 256GB | storage");
}

#[test]
fn a_pipe_is_escaped_in_words_code_and_addresses() {
    let html = "<table><tr><th>a|b</th><th>Code</th></tr>\
                <tr><td><a href=\"/x?q=a|b\">x|y</a></td><td><code>p | q</code></td></tr></table>";
    let written = markdown(html);
    assert_eq!(
        written,
        "| a\\|b | Code |\n| --- | --- |\n\
         | [x\\|y](https://example.com/x?q=a\\|b) | `p \\| q` |"
    );
    assert_eq!(
        tables_read(&written),
        vec![rows(&[&["a|b", "Code"], &["x|y", "p | q"]])]
    );
}

#[test]
fn a_line_break_in_a_cell_is_written_br_with_no_space_at_its_lines_edges() {
    let written = fixture(
        "local.test-line-breaks-in-cell.html",
        "https://calendar.local.test/",
    );
    assert!(written.contains("| **Market Day** | 06-Nov-2026 Friday<br>22-Nov-2026 Sunday |"));
    assert!(!written.contains("<br> 22-Nov-2026"));
}

#[test]
fn cells_of_several_blocks_are_their_lines() {
    let written = fixture(
        "local.test-pricing-comparison-table.html",
        "https://code.local.test/pricing",
    );
    assert!(written.contains(
        "| Compare plans | Free<br>$0 USD<br>[Join for free](https://code.local.test/join?"
    ));
    assert!(written.contains("| Team<br>$4 USD per user/month<br>[Continue with Team]("));
    assert!(written.contains("| --- | --- | --- | --- |\n| Code management |"));
    assert!(written.contains(
        "\n| Public repositories<br>Host open source projects in public CodeHost repositories"
    ));
    assert!(written.contains("CodeHost online. | Unlimited | Unlimited | Unlimited |"));
    for lacking in [
        "Unlimited<br>Unlimited",
        "## Compare plans",
        "### Free",
        "### Code management",
    ] {
        assert!(!written.contains(lacking), "{lacking}");
    }
}

#[test]
fn a_table_with_no_header_is_a_gfm_table_when_each_cell_is_one_line() {
    let written = fixture(
        "local.test-nutrition-tables.html",
        "https://recipes.local.test/recipe/1/cookies/",
    );
    assert!(written.contains("| | |\n| --- | --- |\n| 146 | Calories |\n| 8g | Fat |"));
    assert!(
        written.contains("Nutrition Facts\n\n| | |\n| --- | --- |\n| Servings Per Recipe 48 | |")
    );
    assert!(!written.contains("| 146 | Calories |\n| --- |"));
    assert!(!written.contains("| Nutrition Facts | |"));
    let words = fixture(
        "local.test-word-break-chances.html",
        "https://docs.local.test/api/model/webhooks-notification",
    );
    assert!(words.contains("`retryNumber`") && words.contains("`timestamp`"));
}

#[test]
fn a_table_with_no_header_whose_cells_make_several_lines_is_its_blocks() {
    let html = "<table><tr><td><div>168</div><div>7</div></td><td><div>105</div><div>8</div></td></tr>\
                <tr><td>J</td><td>F</td></tr></table>";
    let written = markdown(html);
    assert!(!written.contains('|'), "{written}");
    assert_eq!(written, "168\n\n7\n\n105\n\n8\n\nJ\n\nF");
}

#[test]
fn rows_and_columns_that_show_nothing_are_left_out() {
    let html = "<table><tr><th>Rank</th><th></th><th>Title</th></tr>\
                <tr><td>1</td><td><img src=\"\"></td><td>First</td></tr>\
                <tr><td> </td><td></td><td>&nbsp;</td></tr>\
                <tr><td>2</td><td></td><td>Second</td></tr></table>";
    assert_eq!(
        markdown(html),
        "| Rank | Title |\n| --- | --- |\n| 1 | First |\n| 2 | Second |"
    );
}

#[test]
fn one_column_under_no_head_is_lines() {
    let html = "<table><tr><td><a href=\"/s\">Story title</a></td></tr>\
                <tr><td>42 points by someone</td></tr></table>";
    assert_eq!(
        markdown(html),
        "[Story title](https://example.com/s)\n\n42 points by someone"
    );
}

#[test]
fn a_table_whose_rows_lay_out_items_is_a_list() {
    let written = fixture(
        "local.test-front-page-items.html",
        "https://news.local.test/",
    );
    assert!(written.contains(
        "\n1. [Story one](https://site1.example/story-1) \
         ([site1.example](https://news.local.test/from?site=site1.example)) — 418 points by \
         [user1](https://news.local.test/user?id=user1) \
         [3 hours ago](https://news.local.test/item?id=1001) | \
         [106\u{a0}comments](https://news.local.test/item?id=1001)\n2. [Story two"
    ));
    assert!(written.contains("\n30. [1984 example story number 30"));
    assert!(written.contains("\n\n[More](https://news.local.test/?p=2)\n"));
    assert!(!written.contains("1\\."));
}

#[test]
fn items_not_numbered_by_their_first_cell_are_a_bulleted_list() {
    let html = "<table><tr><td>Alpha</td><td>first</td></tr><tr><td></td><td>more of alpha</td></tr>\
                <tr><td>Beta</td><td>second</td></tr><tr><td></td><td>more of beta</td></tr></table>";
    assert_eq!(
        markdown(html),
        "- Alpha first — more of alpha\n- Beta second — more of beta"
    );
}

#[test]
fn a_row_showing_many_cells_is_no_item() {
    let html = "<table><tr><td>1.</td><td>a</td><td>b</td><td>c</td></tr><tr><td></td><td>d</td></tr>\
                <tr><td>2.</td><td>e</td><td>f</td><td>g</td></tr><tr><td></td><td>h</td></tr></table>";
    assert!(markdown(html).starts_with("| | | | |\n| --- | --- | --- | --- |\n| 1. | a | b | c |"));
}

#[test]
fn a_table_whose_grid_does_not_hold_all_it_shows_is_its_blocks() {
    let html = "<div role=grid>Loose words<div role=row><span role=gridcell>A</span>\
                <span role=gridcell>B</span></div></div>";
    assert!(!markdown(html).contains('|'));
}

#[test]
fn an_aria_grid_is_read_by_its_roles() {
    let html = "<div role=grid><div role=row><span role=columnheader>Day</span>\
                <span role=columnheader>Low</span></div>\
                <div role=rowgroup><div role=row><span role=gridcell>Mon</span>\
                <span role=gridcell>3</span></div></div></div>";
    assert_eq!(markdown(html), "| Day | Low |\n| --- | --- |\n| Mon | 3 |");
}

#[test]
fn a_cell_holding_a_form_or_a_table_makes_its_table_blocks() {
    for inner in [
        "<form><input name=q><button>Go</button></form>",
        "<table><tr><th>In</th></tr><tr><td>x</td></tr></table>",
    ] {
        let html = format!("<table><tr><th>Search</th></tr><tr><td>{inner}</td></tr></table>");
        let written = markdown(&html);
        assert!(written.starts_with("Search\n\n"), "{written}");
    }
}

#[test]
fn a_caption_is_written_before_its_table() {
    let html = "<table><caption>Prices</caption><tr><th>Item</th></tr><tr><td>Tea</td></tr>\
                <tr><td>Cake</td></tr></table>";
    assert_eq!(
        markdown(html),
        "Prices\n\n| Item |\n| --- |\n| Tea |\n| Cake |"
    );
}

#[test]
fn a_heading_in_a_cell_is_its_words() {
    let html = "<h1>Plans</h1><table><tr><th><h3>Free</h3>$0</th><th><h3>Team</h3>$4</th></tr>\
                <tr><td>Yes</td><td>Yes</td></tr></table>";
    assert_eq!(
        markdown(html),
        "# Plans\n\n| Free<br>$0 | Team<br>$4 |\n| --- | --- |\n| Yes | Yes |"
    );
}

#[test]
fn addresses_in_cells_are_listed_in_order_by_reference() {
    let html = "<table><tr><th><a href=\"/a\">A</a></th><th>B</th></tr>\
                <tr><td><a href=\"/b\">x</a></td><td><a href=\"/a\">y</a></td></tr></table>";
    let options = Options {
        links: Links::Reference,
        ..Options::default()
    };
    let page = support::parsed(html, support::PAGE);
    assert_eq!(
        convert(&page, &options, &mut KeepAll).expect("a conversion"),
        "| [A][1] | B |\n| --- | --- |\n| [x][2] | [y][1] |\n\n---\n\n\
         [1]: https://example.com/a\n[2]: https://example.com/b"
    );
}

/// Whether Markdown holds each of `contains` and none of `lacks`.
fn holds(written: &str, contains: &[&str], lacks: &[&str]) {
    for each in contains {
        assert!(written.contains(each), "lacks {each:?} in:\n{written}");
    }
    for each in lacks {
        assert!(!written.contains(each), "holds {each:?} in:\n{written}");
    }
}

#[test]
fn items_ending_in_definition_lists_of_the_same_terms_are_a_table() {
    let written = fixture(
        "local.test-pricing-comparison-lists.html",
        "https://code.local.test/pricing",
    );
    holds(
        &written,
        &[
            "### Code management\n\n| | Free | Team | Enterprise |\n| --- | --- | --- | --- |\n\
             | Public repositories<br>Host open source projects",
            "### Code workflow\n\n| | Free | Team | Enterprise |",
            "| 500 MB<br>Free for public repositories | 2GB<br>Free for public repositories \
             | 50GB<br>Free for public repositories |",
        ],
        &["\n\nFree\n\n"],
    );
}

#[test]
fn items_that_are_their_lists_alone_have_no_first_column() {
    let html = "<div><div><dl><dt>Brand</dt><dd>UGG</dd><dt>Price</dt><dd>$99</dd></dl></div>\
                <div><dl><dt>Brand</dt><dd>On</dd><dt>Price</dt><dd>$159</dd></dl></div></div>";
    assert_eq!(
        markdown(html),
        "| Brand | Price |\n| --- | --- |\n| UGG | $99 |\n| On | $159 |"
    );
}

#[test]
fn a_run_of_definition_lists_needs_two_items_two_terms_and_the_same_terms() {
    for html in [
        // One item: a glossary.
        "<div><div>Tea<dl><dt>Brand</dt><dd>A</dd><dt>Price</dt><dd>1</dd></dl></div></div>",
        // One term a list.
        "<div><div><dl><dt>Brand</dt><dd>A</dd></dl></div><div><dl><dt>Brand</dt><dd>B</dd></dl></div></div>",
        // Other terms.
        "<div><div><dl><dt>Brand</dt><dd>A</dd><dt>Price</dt><dd>1</dd></dl></div>\
         <div><dl><dt>Size</dt><dd>B</dd><dt>Price</dt><dd>2</dd></dl></div></div>",
        // Words between them.
        "<div><div><dl><dt>Brand</dt><dd>A</dd><dt>Price</dt><dd>1</dd></dl></div>Or\
         <div><dl><dt>Brand</dt><dd>B</dd><dt>Price</dt><dd>2</dd></dl></div></div>",
        // Words after the list.
        "<div><div><dl><dt>Brand</dt><dd>A</dd><dt>Price</dt><dd>1</dd></dl>more</div>\
         <div><dl><dt>Brand</dt><dd>B</dd><dt>Price</dt><dd>2</dd></dl>more</div></div>",
        // A term with no details.
        "<div><div><dl><dt>Brand</dt><dt>Price</dt><dd>1</dd></dl></div>\
         <div><dl><dt>Brand</dt><dt>Price</dt><dd>2</dd></dl></div></div>",
    ] {
        assert!(!markdown(html).contains('|'), "{html}");
    }
}

#[test]
fn a_run_of_items_in_a_list_parts_the_list_numbered_on_after_it() {
    let html = "<ol><li>First</li>\
                <li><b>A</b><dl><dt>Brand</dt><dd>X</dd><dt>Price</dt><dd>1</dd></dl></li>\
                <li><b>B</b><dl><dt>Brand</dt><dd>Y</dd><dt>Price</dt><dd>2</dd></dl></li>\
                <li>Last</li></ol>";
    assert_eq!(
        markdown(html),
        "1. First\n\n| | Brand | Price |\n| --- | --- | --- |\n| **A** | X | 1 |\n| **B** | Y | 2 |\n\n4. Last"
    );
}

/// A plan card that shows its name and its features alone.
fn plan(name: &str, searches: &str, hourly: &str) -> String {
    format!(
        "<div><h3>{name}</h3>\
         <ul><li>{searches} searches per month</li><li>{hourly} throughput per hour</li></ul></div>"
    )
}

#[test]
fn cards_with_the_same_feature_keys_are_a_table_a_card_a_column() {
    let html = format!(
        "<div>{}{}{}</div>",
        plan("Starter", "1,000", "200"),
        plan("Developer", "5,000", "1,000"),
        plan("Production", "15,000", "3,000"),
    );
    assert_eq!(
        markdown(&html),
        "| | Starter | Developer | Production |\n| --- | --- | --- | --- |\n\
         | searches per month | 1,000 | 5,000 | 15,000 |\n\
         | throughput per hour | 200 | 1,000 | 3,000 |"
    );
}

#[test]
fn cards_that_show_much_beside_their_name_and_features_or_other_keys_are_no_table() {
    let described = "<div><h3>Hotel</h3><p>A quiet room by the sea with a garden, a pool, a bar \
                     and breakfast served every morning on the terrace.</p>\
                     <ul><li>2 beds</li><li>1 bath</li></ul></div>";
    let other_keys = format!(
        "<div>{}<div><h3>Team</h3><ul><li>5 seats per team</li><li>9 projects per seat</li></ul></div></div>",
        plan("Starter", "1,000", "200"),
    );
    let holding = |block: &str| {
        let card = |name: &str| {
            format!(
                "<div><h3>{name}</h3>{block}<ul><li>1,000 searches per month</li>\
                 <li>200 throughput per hour</li></ul></div>"
            )
        };
        format!("<div>{}{}</div>", card("Starter"), card("Developer"))
    };
    for html in [
        format!("<div>{described}{described}</div>"),
        other_keys,
        // A head no GFM cell holds.
        holding("<form><input name=q></form>"),
        holding("<table><tr><td>a</td><td>b</td></tr></table>"),
    ] {
        assert!(!markdown(&html).contains('|'), "{html}");
    }
}

#[test]
fn what_a_card_shows_beside_its_features_heads_its_column() {
    let card = |name: &str, shows: &str| {
        format!(
            "<div><h3>{name}</h3>{shows}<ul><li>1,000 searches per month</li>\
             <li>200 throughput per hour</li></ul></div>"
        )
    };
    let html = format!(
        "<div>{}{}</div>",
        card(
            "Starter",
            "<p>$25 / month</p><a href=\"/signup\">Sign up</a>"
        ),
        card(
            "Developer",
            "<p>Most popular</p><img src=\"/plan.png\" alt=\"Plan\">"
        ),
    );
    assert_eq!(
        markdown(&html),
        "| | Starter<br>$25 / month<br>[Sign up](https://example.com/signup) | \
         Developer<br>Most popular<br>![Plan](https://example.com/plan.png) |\n\
         | --- | --- | --- |\n\
         | searches per month | 1,000 | 1,000 |\n\
         | throughput per hour | 200 | 200 |"
    );
}

#[test]
fn a_feature_row_its_style_lays_out_in_boxes_reads_its_boxes_apart() {
    let card = |name: &str, price: &str| {
        format!(
            "<div><h3>{name}</h3><div><div>25 IPs</div>\
             <div style=\"display:flex\"><div>{price}</div><div>/IP</div></div></div></div>"
        )
    };
    let html = format!(
        "<div>{}{}</div>",
        card("Private", "$0.741"),
        card("Dedicated", "$2.10")
    );
    assert_eq!(
        markdown(&html),
        "| | Private | Dedicated |\n| --- | --- | --- |\n| IPs | 25 | 25 |\n| /IP | $0.741 | $2.10 |"
    );
}

#[test]
fn a_feature_row_showing_a_link_or_an_image_is_no_feature() {
    let card = |name: &str| {
        format!(
            "<div><h3>{name}</h3><ul><li>1,000 searches per month</li>\
             <li><a href=\"/api\">200 calls</a> per hour</li></ul></div>"
        )
    };
    let html = format!("<div>{}{}</div>", card("Starter"), card("Developer"));
    holds(
        &markdown(&html),
        &["[200 calls](https://example.com/api) per hour"],
        &["|"],
    );
}

#[test]
fn plan_cards_are_a_table_headed_by_their_names_prices_and_buttons() {
    let written = fixture("local.test-plan-cards.html", "https://api.local.test/");
    let tables = tables_read(&written);
    assert_eq!(tables.len(), 1, "{written}");
    let head = |name: &str, price: &str| format!("{name}\n${price}\n/ month\nGet started");
    assert_eq!(
        tables[0],
        vec![
            vec![
                String::new(),
                head("Starter", "25"),
                head("Developer", "75"),
                format!("Most popular\n{}", head("Production", "150")),
                head("Big Data", "275"),
            ],
            rows(&[&["searches per month", "1,000", "5,000", "15,000", "30,000"]]).remove(0),
            rows(&[&["throughput per hour", "200", "1,000", "3,000", "6,000"]]).remove(0),
            vec!["Legal Cover".to_owned(); 5],
        ]
    );
    holds(
        &written,
        &[
            "[Get started](https://api.local.test/users/sign_up?plan=starter_v4)",
            "[Get started](https://api.local.test/users/sign_up?plan=bigdata_v4)",
            // The free and the enterprise plans show other keys: their cards.
            "Free\n\n$0\n\n/ month",
            "Custom searches per month",
        ],
        &[],
    );
}

#[test]
fn plan_cards_with_images_are_tables_and_lose_nothing() {
    let written = fixture(
        "local.test-plan-cards-images.html",
        "https://proxies.local.test/",
    );
    let tables = tables_read(&written);
    assert_eq!(tables.len(), 2, "{written}");
    // Each head opens with the card's image, which reads as no text.
    let head = |kind: &str, says: &str| format!("\n{kind}\n{says}\nBuy Now");
    assert_eq!(
        tables[1],
        vec![
            vec![
                String::new(),
                head("Private", "Shared with 1-2 users"),
                head("Dedicated", "Fully owned by you"),
            ],
            rows(&[&["IPs", "25", "20"]]).remove(0),
            rows(&[&["/IP", "$0.926", "$2.10"]]).remove(0),
            rows(&[&["billed monthly", "$23.16", "$42.00"]]).remove(0),
        ]
    );
    holds(
        &written,
        &[
            "| | ![](https://proxies.local.test/marketing/home/premium-private.svg)<br>Private<br>\
             Shared with 1-2 users<br>[Buy Now](https://proxies.local.test/express-checkout?source=home_premium_products_buy",
        ],
        &[],
    );
    assert_eq!(written.matches("[Buy Now](").count(), 4);
}

#[test]
fn tab_panels_are_no_cards() {
    let panel = |name: &str| {
        format!(
            "<div role=tabpanel><h3>{name}</h3>\
             <ul><li>10 searches per month</li><li>2 throughput per hour</li></ul></div>"
        )
    };
    let html = format!("<div>{}{}</div>", panel("One"), panel("Two"));
    assert!(!markdown(&html).contains('|'));
}

#[test]
fn a_chart_drawn_with_boxes_is_a_table_a_category_a_row() {
    let written = fixture("local.test-box-charts.html", "https://local.test/");
    holds(
        &written,
        &[
            "0 500 1,000 1,500\n\n| | Downloads |",
            "| 2023 | 780 |",
            "| 2024 | 1,204 |",
            "| 2025 | 1,440 |",
            "Home Away\n\nGames\n\n| | |",
            "| 12 | 4 |",
            "| 5 | −3 |",
            "## Upload progress\n\n40%",
            "Red\n\nGreen\n\nBlue",
            "4.5\n\nBoils fast and quietly.",
            "### Basic\n\n$9\n\nFor one person",
            "| Q1 | Q2 | Q3 |\n| --- | --- | --- |\n| 40 | 55 | 61 |",
            "## Scores by test\n\n| | Maths | Art |",
            "| Ann | 70 | 65 |",
            "| Cy | 90 | 85 |",
            "| Alpha | 10 |",
            "| Alpha | 40 |",
            "Speed\n\nCost\n\nSize",
            "| North | 1 |",
            "| Oak | 4 |",
            "Spring\n\nAutumn",
        ],
        &[
            "| 40% |",
            "| Red |",
            "| 4.5 |",
            "| 3.0 |",
            "| $9 |",
            "| Basic |",
            "| Q1 | 40 |",
            "Ann Bob Cy",
            "| Alpha | 10 | 40 |",
            "| Speed |",
            "| North | 1 | 4 |",
            "| Spring |",
        ],
    );
}

#[test]
fn charts_side_by_side_are_one_table_a_chart_a_column() {
    let written = fixture(
        "local.test-box-bar-chart.html",
        "https://search.local.test/",
    );
    holds(
        &written,
        &[
            "0% 20% 40% 60% 80% 100%",
            "| | Accuracy (%) |",
            "| Acme | 44.5% |",
            "| Bluebird | 37.3% |",
            "| Cobalt | 27.7% |",
            "| Delta | 32.5% |",
            "[SuiteA](https://search.local.test/blog/suite-a)",
            "0% 20% 40% 60% 80% 100%\n\nAccuracy (%)\n\n\
             | | [SuiteB](https://search.local.test/blog/suite-b) | SuiteC \
             | [SuiteA](https://search.local.test/blog/suite-a) |",
            "| Acme | 85.5% | 71.4% | 44.5% |",
            "| Delta | 76.3% | 68% | 32.5% |",
        ],
        &[
            "0%20%40%",
            "Delta\n\nAccuracy (%)",
            "44.5%\n\n37.3%",
            "| Acme | 85.5% |\n",
            "| Acme | 71.4% |",
            "\n\nSuiteC\n\n",
            "[SuiteB](https://search.local.test/blog/suite-b)\n\n",
        ],
    );
}

#[test]
fn a_chart_in_cells_of_a_table_with_no_header_is_a_table_of_its_categories() {
    let written = fixture(
        "local.test-climate-chart.html",
        "https://wiki.local.test/wiki/Exampleton",
    );
    holds(
        &written,
        &[
            "| J | 168 | 7 | 1 |",
            "| F | 105 | 8 | 2 |",
            "| D | 162 | 6 | 1 |\n\n█ Average max. and min. temperatures in °C\n\n█ Precipitation totals in mm",
        ],
        &["J\n\nF\n\nM", "168\n\n7\n\n1"],
    );
}

#[test]
fn boxes_that_paint_nothing_are_no_bars() {
    let bars = |background: &str| {
        let category = |value: &str| {
            format!(
                "<div><div style=\"background: {background}; height: 1em\"></div><span>{value}</span></div>"
            )
        };
        format!(
            "<div><div><span>A</span><span>B</span><span>C</span></div>\
             <div>{}{}{}</div></div>",
            category("1"),
            category("2"),
            category("3")
        )
    };
    assert!(markdown(&bars("#36c")).contains("| A | 1 |"));
    for unpainted in [
        "transparent",
        "rgba(0, 0, 0, 0)",
        "rgb(0 0 0 / 0%)",
        "#0000",
        "none",
    ] {
        assert!(!markdown(&bars(unpainted)).contains('|'), "{unpainted}");
    }
}

#[test]
fn a_chart_its_sheet_draws_is_read_as_one_its_style_attributes_draw() {
    let category = |value: &str| format!("<div><div class=bar></div><span>{value}</span></div>");
    let html = format!(
        "<style>.bar {{ background: #36c; height: 1em }}</style>\
         <div><div><span>A</span><span>B</span><span>C</span></div>\
         <div>{}{}{}</div></div>",
        category("1"),
        category("2"),
        category("3")
    );
    assert!(markdown(&html).contains("| A | 1 |"));
}

#[test]
fn items_each_a_label_over_a_figure_are_a_table_a_row_an_item() {
    let html = "<div><div><div>Bounce Rate</div><div>28.4%</div></div>\
                <div><div>Avg Visit Duration</div><div>00:09:59</div></div>\
                <a href=\"https://example.com/us\"><div>United States</div><div>#1</div><div>of 190</div></a></div>";
    assert_eq!(
        markdown(html),
        "| | |\n| --- | --- |\n| Bounce Rate | 28.4% |\n| Avg Visit Duration | 00:09:59 |\n\
         | [United States](https://example.com/us) | #1 of 190 |"
    );
}

/// HTTP/2 settings as a test page shows them.
#[test]
fn http2_settings_are_a_table_of_their_names_and_values() {
    let html = "<table><tbody><tr><td>Settings</td><td class=\"uint-td\">\
                <div class=\"uint-row\"><div class=\"uint-cell\"><div class=\"uint-flex\">\
                <code>0x<span>01</span></code>SETTINGS_HEADER_TABLE_SIZE</div></div><div class=\"uint-cell\">65536</div></div>\
                <div class=\"uint-row\"><div class=\"uint-cell\"><div class=\"uint-flex\">\
                <code>0x<span>02</span></code>SETTINGS_ENABLE_PUSH</div></div><div class=\"uint-cell\">0</div></div>\
                </td></tr></tbody></table>";
    assert!(
        markdown(html).ends_with(
            "| | |\n| --- | --- |\n| `0x01`SETTINGS_HEADER_TABLE_SIZE | 65536 |\n| `0x02`SETTINGS_ENABLE_PUSH | 0 |"
        ),
        "{}",
        markdown(html)
    );
}

#[test]
fn items_that_are_no_label_over_a_figure_are_no_table() {
    for html in [
        // A label and its figure in one line read as a pair.
        "<div><div><span>Mug</span> <span>$10</span></div><div><span>Cup</span> <span>$8</span></div></div>",
        // A heading titles a card.
        "<div><div><h3>Basic</h3><div>$9</div></div><div><h3>Pro</h3><div>$29</div></div></div>",
        // Words, not a figure.
        "<div><div><div>Bounce Rate</div><div>high</div></div><div><div>Visits</div><div>many</div></div></div>",
        // A label that is a figure.
        "<div><div><div>2024</div><div>12</div></div><div><div>2025</div><div>14</div></div></div>",
        // One item.
        "<div><div><div>Bounce Rate</div><div>28.4%</div></div><p>More words here.</p></div>",
        // Words between the items.
        "<div><div><div>Bounce Rate</div><div>28.4%</div></div>and<div><div>Visits</div><div>3</div></div></div>",
        // A list's items stay a list.
        "<ul><li><div>Bounce Rate</div><div>28.4%</div></li><li><div>Visits</div><div>3</div></li></ul>",
    ] {
        assert!(!markdown(html).contains('|'), "{html}\n{}", markdown(html));
    }
}
