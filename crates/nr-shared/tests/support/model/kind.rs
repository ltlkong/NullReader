#![allow(
    unreachable_pub,
    reason = "compiled here and as a public module of nr-testing, which other crates' tests use"
)]

use nr_shared::model::ScraperKind;

/// A test light scraper kind, `light-a`.
pub fn light_a() -> ScraperKind {
    ScraperKind::parse("light-a").unwrap()
}

/// A test heavy scraper kind, `heavy-a`.
pub fn heavy_a() -> ScraperKind {
    ScraperKind::parse("heavy-a").unwrap()
}

/// A second test heavy scraper kind, `heavy-b`.
pub fn heavy_b() -> ScraperKind {
    ScraperKind::parse("heavy-b").unwrap()
}
