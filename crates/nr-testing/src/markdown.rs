//! Checks the Markdown of the judge corpus's delivered pages.

use std::path::{Path, PathBuf};

use html_markdown::{Links, Options, ParseOptions, ParsedPage, convert};
use nr_parser::Pages;
use serde::Deserialize;
use url::Url;

use crate::judge::conformance::{Delivered, delivered};
use crate::parser::pages;

/// A page's case.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    #[expect(dead_code, reason = "required: no case is kept without why")]
    why: String,
    file: String,
    url: String,
    contains: Vec<String>,
    lacks: Vec<String>,
}

/// A page the set delivers, with its Markdown.
#[derive(Debug)]
pub struct Converted {
    /// The page, as its parser is given it.
    pub page: Delivered,
    /// Its Markdown, as the Markdown parser writes it.
    pub markdown: String,
}

/// The Markdown of every page of the corpus in `corpus` the judge set of `dirs` delivers, in the
/// corpus's order.
pub fn converted(corpus: &Path, dirs: &[PathBuf]) -> Vec<Converted> {
    let pages = pages();
    delivered(corpus, dirs)
        .into_iter()
        .map(|page| {
            let html = std::fs::read(corpus.join(&page.file))
                .unwrap_or_else(|e| panic!("{}: {e}", page.file));
            let url = Url::parse(&page.url).unwrap_or_else(|e| panic!("{}: {e}", page.url));
            let markdown = markdown_of(&pages, &url, &html, page.charset.as_deref());
            Converted { page, markdown }
        })
        .collect()
}

/// The page's Markdown, as the Markdown parser writes it.
fn markdown_of(pages: &Pages, url: &Url, html: &[u8], charset: Option<&str>) -> String {
    let text = html_encoding::decode(html, charset);
    let page = ParsedPage::parse(&text, url, &ParseOptions::default())
        .expect("a parse that runs to its end");
    let leaving = pages.leaving_out(url);
    let selectors = leaving.selectors();
    convert(
        &page,
        &Options {
            leave_out: Some(&selectors),
            links: Links::Reference,
            glance: true,
            stop: None,
        },
        &mut leaving.caller(&page),
    )
    .expect("a conversion that runs to its end")
}

/// What the checks read of a page's glance.
#[derive(Debug, Deserialize)]
struct Glance {
    url: String,
    #[expect(
        dead_code,
        reason = "required: a glance that does not count its words fails to read"
    )]
    words: usize,
    links: Option<usize>,
}

/// A page's Markdown parted: its glance's YAML, and what is written after it.
fn parted(markdown: &str) -> Option<(&str, &str)> {
    let (front, after) = markdown.strip_prefix("---\n")?.split_once("\n\n---")?;
    Some((front, after.strip_prefix("\n\n").unwrap_or(after)))
}

/// What is wrong with a page's glance (`front`), read back by a YAML reader.
fn glance_problem(front: &str, written: &str, url: &Url) -> Option<String> {
    let glance: Glance = match serde_saphyr::from_str(front) {
        Ok(glance) => glance,
        Err(e) => return Some(format!("its glance does not read: {e}")),
    };
    let listing = |line: &str| {
        line.strip_prefix('[')
            .and_then(|rest| rest.split_once("]: "))
            .is_some_and(|(number, _)| {
                !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
            })
    };
    let listed = written
        .lines()
        .rev()
        .take_while(|line| listing(line))
        .count();
    if glance.url != url.as_str() {
        Some(format!("its glance names {}", glance.url))
    } else if glance.links.unwrap_or(0) != listed {
        Some(format!(
            "its glance counts {:?} links, {listed} listed",
            glance.links
        ))
    } else {
        None
    }
}

/// The run's numbers.
#[derive(Debug)]
pub struct Checked {
    /// The pages the set delivers.
    pub pages: usize,
    /// The pages whose Markdown is as their case says.
    pub passed: usize,
}

/// [`converted`], each page checked against its case in `cases` (a JSON file).
pub fn check(corpus: &Path, dirs: &[PathBuf], cases: &Path) -> Checked {
    let converted = converted(corpus, dirs);
    let text =
        std::fs::read_to_string(cases).unwrap_or_else(|e| panic!("{}: {e}", cases.display()));
    let cases: Vec<Case> = serde_json::from_str(&text).expect("the Markdown cases read");
    let mut problems = Vec::new();
    let mut passed = 0;
    for Converted { page, markdown } in &converted {
        let Some(case) = cases.iter().find(|c| c.name == page.name) else {
            problems.push(format!("delivered, with no case: {}", page.name));
            continue;
        };
        if case.file != page.file || case.url != page.url {
            problems.push(format!(
                "{}: the case names {} at {}, the corpus {} at {}",
                case.name, case.file, case.url, page.file, page.url
            ));
            continue;
        }
        let Some((front, written)) = parted(markdown) else {
            problems.push(format!("{}: no glance", case.name));
            continue;
        };
        let url = Url::parse(&page.url).unwrap_or_else(|e| panic!("{}: {e}", page.url));
        let mut wrong: Vec<String> = glance_problem(front, written, &url).into_iter().collect();
        for text in &case.contains {
            if !written.contains(text.as_str()) {
                wrong.push(format!("lacks {text:?}"));
            }
        }
        for text in &case.lacks {
            if written.contains(text.as_str()) {
                wrong.push(format!("holds {text:?}"));
            }
        }
        if wrong.is_empty() {
            passed += 1;
        } else {
            problems.push(format!("{}: {}", case.name, wrong.join("; ")));
        }
    }
    for case in &cases {
        if !converted.iter().any(|c| c.page.name == case.name) {
            problems.push(format!("a case, but not delivered: {}", case.name));
        }
    }
    eprintln!(
        "Markdown of the corpus with {} seed directories: {passed} of {} delivered pages pass",
        dirs.len(),
        converted.len()
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Checked {
        pages: converted.len(),
        passed,
    }
}
