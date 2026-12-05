//! A conversion the caller stops (`Options::stop`).

use std::cell::Cell;

use crate::support::{self, markdown_with};
use html_markdown::{KeepAll, Options, Stopped};

/// A page of many elements: its walks take more than one asking each.
fn long_page() -> String {
    let mut html = String::from("<h1>Items</h1>");
    for at in 0..2_000 {
        html.push_str(&format!(
            "<div class=\"item\"><p>Item <b>{at}</b> of the list.</p></div>"
        ));
    }
    html
}

/// The conversion of `html` with a say on stopping that says so at its `stop_at`-th asking (never
/// with none).
fn converted(html: &str, stop_at: Option<usize>) -> (Result<String, Stopped>, usize) {
    let asked = Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        stop_at.is_some_and(|at| asked.get() >= at)
    };
    let options = Options {
        stop: Some(&stop),
        ..Options::default()
    };
    let page = support::parsed(html, support::PAGE);
    let done = html_markdown::convert(&page, &options, &mut KeepAll);
    (done, asked.get())
}

#[test]
fn a_conversion_told_to_stop_at_once_ends_before_it_reads_the_page() {
    assert_eq!(converted(&long_page(), Some(1)), (Err(Stopped), 1));
}

#[test]
fn a_conversion_told_to_stop_as_it_walks_the_page_ends_there() {
    let html = long_page();
    let (written, asked) = converted(&html, None);
    assert!(written.is_ok());
    // Asked as it walks the page, not only between its phases.
    assert!(asked > 20, "asked {asked} times");
    for stop_at in [asked / 4, asked / 2, asked] {
        assert_eq!(converted(&html, Some(stop_at)), (Err(Stopped), stop_at));
    }
}

#[test]
fn a_conversion_never_told_to_stop_writes_what_one_with_no_say_writes() {
    let html = long_page();
    let (written, _) = converted(&html, None);
    let without = markdown_with(html.as_bytes(), None, &Options::default(), &mut KeepAll);
    assert_eq!(written, Ok(without));
}

#[test]
fn stopped_says_why() {
    assert_eq!(Stopped.to_string(), "the conversion was told to stop");
}
