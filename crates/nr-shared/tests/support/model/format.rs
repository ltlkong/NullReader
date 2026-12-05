#![allow(
    unreachable_pub,
    reason = "compiled here and as a public module of nr-testing, which other crates' tests use"
)]

use nr_shared::model::{ContentKind, FormatSpec};

/// The kind of file a test scraper's reply is, which test parsers read.
pub const PAGE: ContentKind = ContentKind::from_static("page-a");
/// A second kind of file a test scraper's reply may be.
pub const SHEET: ContentKind = ContentKind::from_static("sheet-a");
/// The file a test scraper outputs: its reply, as its kind.
pub const DOC: FormatSpec = FormatSpec::new("doc-a", "html", "text/html; charset=utf-8", true);
/// What a test parser makes from it.
pub const TEXT_A: FormatSpec = FormatSpec::new("text-a", "txt", "text/plain; charset=utf-8", true);
/// A second format a test parser makes from it.
pub const TEXT_B: FormatSpec = FormatSpec::new("text-b", "json", "application/json", true);
/// A binary file only a test heavy scraper outputs.
pub const PICTURE: FormatSpec = FormatSpec::new("picture-a", "png", "image/png", false);
