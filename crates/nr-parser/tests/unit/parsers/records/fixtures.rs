//! End-to-end tests over realistic pages: HTML in, records JSON out.

use crate::{Pages, Stop};
use serde_json::{Value as Json, json};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::parsers::records::build;
use page_reading::{Dom, PathSets};

/// The page side the fixtures are read with.
fn pages() -> Pages {
    crate::page::pages::pages_with_list("###cookie-consent-banner\n")
}

fn extract(html: &str, page_url: &str) -> Json {
    let url = Url::parse(page_url).unwrap();
    let page = crate::page::pages::parsed(html, &url);
    let leaving = pages().leaving_out(Some(&url));
    let dom = Dom::build(&page);
    let paths = PathSets::compute(&dom);
    let never = Stop::new(CancellationToken::new());
    let bytes = build(&dom, &paths, &mut leaving.page(&page), &never)
        .unwrap()
        .to_json();
    if std::env::var_os("NR_RECORDS_DUMP").is_some() {
        println!("{}", String::from_utf8_lossy(&bytes));
    }
    serde_json::from_slice(&bytes).unwrap()
}

fn fixture(name: &str) -> Json {
    let path = format!(
        "{}/tests/fixtures/parsers/records/{name}.html",
        env!("CARGO_MANIFEST_DIR")
    );
    extract(
        &std::fs::read_to_string(path).unwrap(),
        "https://shop.example/catalog/lamps?sort=price",
    )
}

fn lists(json: &Json) -> &Vec<Json> {
    json["lists"].as_array().unwrap()
}

/// `(name, kind, named_by, present)` of a list's fields.
fn fields(list: &Json) -> Vec<(String, String, String, f64)> {
    list["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let s = |k: &str| f[k].as_str().unwrap().to_string();
            (
                s("name"),
                s("kind"),
                s("named_by"),
                f["present"].as_f64().unwrap(),
            )
        })
        .collect()
}

fn names(list: &Json) -> Vec<String> {
    fields(list).into_iter().map(|f| f.0).collect()
}

#[test]
fn product_grid() {
    let json = fixture("product_grid");
    let lists = lists(&json);
    assert_eq!(
        lists.len(),
        1,
        "only the grid: nav, pager and footer are chrome"
    );
    let grid = &lists[0];
    assert_eq!(grid["path"], "html>body>main>ul.grid>");
    assert_eq!(grid["kind"], "items");
    assert_eq!(
        names(grid),
        ["image", "title", "link", "price", "rating", "field_6"]
    );
    let f = fields(grid);
    assert_eq!((f[0].1.as_str(), f[0].2.as_str()), ("image", "markup"));
    assert_eq!((f[4].0.as_str(), f[4].3), ("rating", 0.8));
    assert_eq!((f[5].2.as_str(), f[5].3), ("position", 0.2));

    let records = grid["records"].as_array().unwrap();
    assert_eq!(records.len(), 5);
    // `<base href>` and lazy-loading attributes are honoured.
    assert_eq!(
        records[0]["image"],
        json!({"url": "https://shop.example/img/brass-arc.jpg", "alt": "Brass arc lamp"})
    );
    assert_eq!(
        records[2]["image"]["url"],
        "https://shop.example/img/glass-dome.jpg"
    );
    assert_eq!(
        records[0]["link"],
        json!({"text": "Brass arc desk lamp", "url": "https://shop.example/catalog/lamps/brass-arc"})
    );
    assert_eq!(records[2]["title"], "Glass dome lamp & dimmer");
    assert_eq!(records[1]["price"], "$49.50");
    assert_eq!(records[0]["rating"], "4.5 out of 5 stars");
    assert_eq!(records[2]["rating"], Json::Null, "missing field is null");
    assert_eq!(records[0]["field_6"], "New");
    assert!(
        records.iter().all(|r| r.as_object().unwrap().len() == 6),
        "every record has every field"
    );
}

#[test]
fn search_results_span_two_siblings() {
    let json = fixture("search_results");
    let lists = lists(&json);
    assert_eq!(lists.len(), 1);
    let results = &lists[0];
    assert_eq!(results["path"], "html>body>div#results>");
    assert_eq!(names(results), ["title", "link", "field_3", "field_4"]);
    let records = results["records"].as_array().unwrap();
    assert_eq!(records.len(), 4);
    assert_eq!(
        records[1]["link"]["url"],
        "https://registry.example/crates/scraper"
    );
    assert_eq!(records[1]["field_3"], "registry.example/crates/scraper");
    assert!(
        records[3]["field_4"]
            .as_str()
            .unwrap()
            .starts_with("We benchmark five")
    );
}

#[test]
fn article_list_split_across_columns() {
    let json = fixture("article_columns");
    let lists = lists(&json);
    assert_eq!(lists.len(), 1, "one joined list, not two columns");
    let articles = &lists[0];
    assert_eq!(articles["path"], "html>body>div.container>div.row>");
    assert_eq!(
        names(articles),
        ["title", "link", "author", "date", "description"]
    );
    let f = fields(articles);
    assert_eq!(f[2].3, 0.8);
    let records = articles["records"].as_array().unwrap();
    assert_eq!(records.len(), 5);
    assert_eq!(records[3]["author"], Json::Null);
    assert_eq!(records[3]["date"], "Apr 29, 2024");
    assert_eq!(
        records[4]["link"]["url"],
        "https://shop.example/2024/04/school-garden"
    );
}

#[test]
fn data_table_with_header() {
    let json = fixture("data_table");
    let lists = lists(&json);
    assert_eq!(
        lists.len(),
        1,
        "infobox (one row) and presentational table are not data"
    );
    let table = &lists[0];
    assert_eq!(table["path"], "html>body>main>table.wikitable>");
    assert_eq!(table["kind"], "table");
    let f = fields(table);
    let summary: Vec<(&str, &str, &str)> = f
        .iter()
        .map(|f| (f.0.as_str(), f.1.as_str(), f.2.as_str()))
        .collect();
    assert_eq!(
        summary,
        [
            ("rank", "text", "header"),
            ("city", "link", "header"),
            ("country", "text", "header"),
            ("population", "text", "header"),
            ("population_2", "text", "header"),
        ]
    );
    assert_eq!(f[4].3, 0.75);
    let records = table["records"].as_array().unwrap();
    assert_eq!(records.len(), 4);
    assert_eq!(
        records[3]["city"],
        json!({"text": "São Paulo", "url": "https://shop.example/wiki/S%C3%A3o_Paulo"})
    );
    assert_eq!(records[3]["population"], "12,325,232");
    assert_eq!(records[3]["population_2"], Json::Null);
}

#[test]
fn navigation_footer_and_consent_are_not_lists() {
    let json = fixture("chrome");
    let lists = lists(&json);
    assert_eq!(lists.len(), 1, "{json:#}");
    let jobs = &lists[0];
    assert_eq!(jobs["path"], "html>body>main>div.jobs>");
    assert_eq!(names(jobs), ["title", "link", "location", "field_4"]);
    assert_eq!(jobs["records"][2]["location"], "Lyon");
}

#[test]
fn plain_prose_has_no_lists() {
    let json = fixture("prose");
    assert_eq!(lists(&json).len(), 0, "{json:#}");
}

#[test]
fn records_rendered_over_three_table_rows() {
    // A news list: a layout table where each story is a title row, a subtext row and a spacer row.
    let story = |n: u32| {
        format!(
            r#"<tr class="athing submission" id="{n}"><td class="title"><span class="rank">{n}.</span></td>
            <td class="votelinks"><center><a href="vote?id={n}"><div class="votearrow"></div></a></center></td>
            <td class="title"><span class="titleline"><a href="https://news.example/{n}">Story number {n} about something</a>
            <span class="sitebit comhead"> (<a href="from?site=news.example"><span class="sitestr">news.example</span></a>)</span></span></td></tr>
            <tr><td colspan="2"></td><td class="subtext"><span class="subline"><span class="score">{n}0 points</span> by
            <a href="user?id=u{n}" class="hnuser">user{n}</a> <span class="age" title="2024-05-01T10:00:00"><a href="item?id={n}">{n} hours ago</a></span>
            | <a href="item?id={n}">{n} comments</a></span></td></tr>
            <tr class="spacer" style="height:5px"></tr>"#
        )
    };
    let rows: String = (1..=4).map(story).collect();
    let html = format!(
        r#"<html><body><center><table id="newsmain"><tr><td><table border="0"><tr><td><a href="news">Example News</a></td></tr></table></td></tr>
        <tr><td><table class="itemlist">{rows}</table></td></tr></table></center></body></html>"#
    );
    let json = extract(&html, "https://news.example/");
    let lists = lists(&json);
    assert_eq!(lists.len(), 1);
    let stories = &lists[0];
    assert_eq!(stories["kind"], "items");
    assert_eq!(stories["records"].as_array().unwrap().len(), 4);
    let names = names(stories);
    assert_eq!(&names[..3], ["rank", "title", "link"]);
    assert!(
        names.contains(&"score".to_string()) && names.contains(&"author".to_string()),
        "{names:?}"
    );
    let first = &stories["records"][0];
    assert_eq!(first["title"], "Story number 1 about something");
    assert_eq!(first["link"]["url"], "https://news.example/1");
    assert_eq!(first["score"], "10 points");
    assert_eq!(first["author"]["text"], "user1");
}

#[test]
fn empty_and_tiny_documents() {
    assert_eq!(lists(&extract("", "https://x.example/")).len(), 0);
    assert_eq!(
        lists(&extract("<p>hello</p>", "https://x.example/")).len(),
        0
    );
}
