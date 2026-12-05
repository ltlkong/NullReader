//! What every parent shares: the traffic a task of each type may spend.

use nr_shared::model::{SitemapUse, TaskTypeSpec};
use nr_shared::tasks::TRAFFIC_LIMIT_BYTES;

use super::*;
use crate::services::site_walk::sample::{crawl_of, map_of};

#[test]
fn a_parents_traffic_is_a_page_it_may_fetch_each() {
    let limit = |kind: &TaskTypeSpec| traffic_limit(kind);
    assert_eq!(limit(&TaskTypeSpec::Scrape), TRAFFIC_LIMIT_BYTES);
    assert_eq!(
        limit(&TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Include))),
        10 * TRAFFIC_LIMIT_BYTES
    );
    assert_eq!(
        limit(&TaskTypeSpec::Map(map_of(10, SitemapUse::Include))),
        51 * TRAFFIC_LIMIT_BYTES
    );
}
