use serde_json::json;
use url::Url;

use super::*;
use crate::LeavingOut;
use crate::page::pages::parsed;

/// The tables of `page`, of which the page side leaves out `leaving`.
fn tables_of(page: &ParsedPage, leaving: &LeavingOut) -> TablesPart {
    let dom = Dom::build(page);
    let paths = PathSets::compute(&dom);
    of_page(page, &mut leaving.page(page), &|| Ok((&dom, &paths))).unwrap()
}

#[test]
fn every_data_table_shown_on_its_grid() {
    let html = r#"<html><body>
          <h2>Prices</h2>
          <table>
            <caption>Fruit <b>prices</b></caption>
            <thead><tr><th rowspan="2">Fruit</th><th colspan="2">Price</th></tr>
                   <tr><th>Net</th><th>Gross</th></tr></thead>
            <tbody>
              <tr><th scope="row"><a href="/apple">Apple</a></th><td>1</td><td>1.2<br>incl.
                tax</td></tr>
              <tr hidden><th>Hidden</th><td>0</td><td>0</td></tr>
              <tr><th scope="row">Pear</th><td colspan="2">n/a
                <div role="grid" aria-label="Scores">
                  <div role="row"><span role="columnheader">Team</span><span role="columnheader">Score</span></div>
                  <div role="row"><span role="rowheader">Red</span><span role="gridcell">3</span></div>
                </div></td></tr>
            </tbody>
          </table>
          <table><tr><td><table><tr><td>a</td><td>b</td></tr></table></td><td>c</td></tr></table>
          <div id="onetrust-banner">
            <table><tr><th>Cookie</th><th>Use</th></tr><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>
          </div>
        </body></html>"#;
    let url = Url::parse("https://site.example/fruit").unwrap();
    let page = parsed(html, &url);
    let leaving =
        crate::page::pages::pages_with_list("###onetrust-banner\n").leaving_out(Some(&url));
    let cell = |text: &str, header: bool| json!({"text": text, "header": header, "links": [], "tables": []});
    let spanned = |row: usize, column: usize| json!({"spanned_from": [row, column]});
    assert_eq!(
        serde_json::to_value(tables_of(&page, &leaving)).unwrap(),
        json!({"tables": [
            {
                "kind": "html",
                "caption": "Fruit prices",
                "heading": "Prices",
                "columns": 3,
                "header_rows": 2,
                "header_columns": 1,
                "in": null,
                "rows": [
                    [cell("Fruit", true), cell("Price", true), spanned(0, 1)],
                    [spanned(0, 0), cell("Net", true), cell("Gross", true)],
                    [
                        {
                            "text": "Apple",
                            "header": true,
                            "links": [{"text": "Apple", "url": "https://site.example/apple"}],
                            "tables": [],
                        },
                        cell("1", false),
                        cell("1.2\nincl. tax", false),
                    ],
                    [
                        cell("Pear", true),
                        {"text": "n/a", "header": false, "links": [], "tables": [1]},
                        spanned(3, 1),
                    ],
                ],
            },
            {
                "kind": "aria",
                "caption": "Scores",
                "heading": "Prices",
                "columns": 2,
                "header_rows": 1,
                "header_columns": 1,
                "in": {"table": 0, "row": 3, "column": 1},
                "rows": [
                    [cell("Team", true), cell("Score", true)],
                    [cell("Red", true), cell("3", false)],
                ],
            },
        ]})
    );
}

#[test]
fn rows_listing_items_of_several_rows_are_no_table() {
    let story = |n: usize| {
        format!(
            r#"<tr class="athing"><td class="title"><span class="rank">{n}.</span></td>
                 <td class="title"><a href="https://news.example/{n}">Story {n}</a></td></tr>
               <tr><td></td><td class="subtext"><span class="score">{n}0 points</span>
                 by <a href="/user?id=u{n}">u{n}</a></td></tr>
               <tr class="spacer"></tr>"#
        )
    };
    let html = format!(
        r#"<html><body>
          <table class="itemlist">{}{}{}</table>
          <table><tr><td>Red</td><td>3</td></tr><tr><td>Blue</td><td>5</td></tr><tr><td>Green</td><td>4</td></tr></table>
        </body></html>"#,
        story(1),
        story(2),
        story(3),
    );
    let url = Url::parse("https://news.example/").unwrap();
    let page = parsed(&html, &url);
    let leaving = crate::page::pages::pages_with_list("").leaving_out(Some(&url));
    let tables = tables_of(&page, &leaving).tables;
    let texts: Vec<Vec<String>> = tables
        .iter()
        .flat_map(|table| &table.rows)
        .map(|row| {
            row.iter()
                .map(|slot| match slot {
                    Some(Slot::Cell(cell)) => cell.text.clone(),
                    _ => String::new(),
                })
                .collect()
        })
        .collect();
    assert_eq!(tables.len(), 1);
    assert_eq!(texts, [["Red", "3"], ["Blue", "5"], ["Green", "4"]]);
}
