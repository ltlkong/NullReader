//! The page side of the parsers' base seed (`seed/parser`), with no notice list or with one.

#![allow(
    unreachable_pub,
    reason = "compiled here and as a public module of nr-testing, which other crates' tests use"
)]

use std::path::{Path, PathBuf};

use doc_markdown::{ParseOptions, ParsedPage};
use nr_parser::{NoticeLists, PageParts, Pages, ParserSeed};
use nr_shared::seed::{NamedSet, SeedKind, fetched, files};
use url::Url;

/// The parsers' base seed directory.
pub fn parser_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|folder| folder.join("seed/parser"))
        .find(|dir| dir.is_dir())
        .expect("the parsers' base seed directory")
}

/// The page parts of the parsers' base seed.
pub fn parts() -> PageParts {
    let base = NamedSet {
        name: "base".into(),
        files: files::read_dir(&parser_dir()).expect("the parsers' base seed reads"),
    };
    ParserSeed::merge(&[base])
        .and_then(ParserSeed::compile)
        .expect("the parsers' base seed checks")
}

/// The page side of the parsers' base seed, with no notice list.
pub fn pages() -> Pages {
    Pages::new(parts(), NoticeLists::none())
}

/// The page side of the parsers' base seed, with one notice list whose text is `list`.
pub fn pages_with_list(list: &str) -> Pages {
    let lists = fetched::Compiled::<NoticeLists>::of(&[(
        "https://lists.example/notices.txt".into(),
        list.into(),
    )]);
    Pages::new(parts(), lists.lists)
}

/// `html` parsed at `url` as a parse parses its page, how it looks not read.
pub fn parsed(html: &str, url: &Url) -> ParsedPage {
    ParsedPage::parse(html, Some(url), &ParseOptions::default())
        .expect("a parse no one stops runs to its end")
}
