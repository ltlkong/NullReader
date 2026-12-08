//! A records document made of a saved page, for a manual check of its quality (not run by default).

use tokio_util::sync::CancellationToken;
use url::Url;

use crate::Stop;
use crate::parsers::records::build;
use page_reading::{Dom, PathSets};

/// Manual quality check against a saved page (not run by default).
#[test]
#[ignore = "a measurement: set NR_RECORDS_PAGE"]
fn real_page() {
    let path = std::env::var("NR_RECORDS_PAGE").expect("NR_RECORDS_PAGE");
    let url = std::env::var("NR_RECORDS_URL").unwrap_or_else(|_| "https://example.com/".into());
    let bytes = std::fs::read(path).unwrap();
    let started = tokio::time::Instant::now();
    let url = Url::parse(&url).unwrap();
    let page = crate::page::pages::parsed(&String::from_utf8_lossy(&bytes), &url);
    let leaving = crate::page::pages::pages().leaving_out(Some(&url));
    let dom = Dom::build(&page);
    let paths = PathSets::compute(&dom);
    let never = Stop::new(CancellationToken::new());
    let json = build(&dom, &paths, &mut leaving.page(&page), &never)
        .unwrap()
        .to_json();
    eprintln!(
        "{} bytes, {} elements, {:?}",
        bytes.len(),
        dom.len(),
        started.elapsed()
    );
    println!("{}", String::from_utf8(json).unwrap());
}
