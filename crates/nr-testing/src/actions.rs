//! Action programs read from seed directories ([`nr_scraper::actions::seed`]), and a page in memory
//! the module acts on ([`nr_scraper::actions::Page`]).

#[path = "../../nr-scraper/tests/support/actions/seed.rs"]
mod seed;

#[path = "../../nr-scraper/tests/support/actions/page.rs"]
mod page;

pub use page::*;
pub use seed::*;
