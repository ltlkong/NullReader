//! What the crawl's and the map's tests and the intake's share.

use std::sync::Arc;

use nr_shared::model::{CrawlSpec, Format, MapSpec, Reach, SitemapUse, TaskSpec};
use nr_shared::time::Clock;
use nr_testing::site::PassThrough;
use serde::Serialize;

use crate::services::addresses::Writing;
use crate::services::child_files::sample::MemoryFiles;
use crate::services::crawl::Patterns;
use crate::services::parent::sample::{SCRAPE_MS, T0};
use crate::services::site_walk::SiteWalkService;
use crate::services::site_walk::running::Rules;

/// The format the site walk's tests read a page's links by.
pub(crate) const LINKS: Format = Format::from_static("page-links");

/// The format the site walk's tests read a sitemap file's addresses by.
pub(crate) const SITEMAP: Format = Format::from_static("site-files");

/// The two formats above held for as long as the tests run, for what is given them by reference.
pub(crate) static LINKS_HELD: Format = LINKS;
pub(crate) static SITEMAP_HELD: Format = SITEMAP;

/// The site walk over `files`, writing every address as it is.
pub(crate) fn site_walk_service(files: Arc<MemoryFiles>) -> SiteWalkService {
    SiteWalkService::new(
        files,
        Arc::new(PassThrough),
        false,
        LINKS,
        SITEMAP,
        SCRAPE_MS,
        Clock::simulated(T0),
    )
}

/// A crawl's own fields: `limit` pages, `max_depth` links, its sitemaps read as `sitemap`, the
/// whole site, no rule of its robots.txt read (one that keeps to them: [`keeping_robots`]).
pub(crate) fn crawl_of(limit: u32, max_depth: u32, sitemap: SitemapUse) -> CrawlSpec {
    CrawlSpec {
        limit,
        max_depth,
        include: Vec::new(),
        exclude: Vec::new(),
        reach: Reach {
            under: None,
            include_subdomains: false,
            sitemap,
        },
        ignore_robots: true,
    }
}

/// `request`, keeping to its site's robots.txt (a request's default).
pub(crate) fn keeping_robots(request: CrawlSpec) -> CrawlSpec {
    CrawlSpec {
        ignore_robots: false,
        ..request
    }
}

/// A map's own fields: `limit` addresses, its sitemaps read as `sitemap`, the whole site.
pub(crate) fn map_of(limit: u32, sitemap: SitemapUse) -> MapSpec {
    MapSpec {
        limit,
        search: None,
        reach: Reach {
            under: None,
            include_subdomains: false,
            sitemap,
        },
    }
}

/// A page's link as the links format writes it.
#[derive(Serialize)]
pub(crate) struct LinkOut {
    url: String,
    text: String,
    places: Vec<String>,
}

/// A page's links as the links format writes them.
#[derive(Serialize)]
struct PageLinksOut {
    links: Vec<LinkOut>,
}

/// A link to `url` with words `text`, standing in `places`.
pub(crate) fn link(url: &str, text: &str, places: &[&str]) -> LinkOut {
    LinkOut {
        url: url.to_owned(),
        text: text.to_owned(),
        places: places.iter().map(|&place| place.to_owned()).collect(),
    }
}

/// The links artifact of a page linking `to`.
pub(crate) fn links_body(to: Vec<LinkOut>) -> Vec<u8> {
    serde_json::to_vec(&PageLinksOut { links: to }).unwrap()
}

/// A sitemap file's artifact: the files it names and the addresses it lists.
#[derive(Serialize)]
struct FileOut<'a> {
    sitemaps: &'a [&'a str],
    urls: &'a [&'a str],
}

/// The sitemap reading's artifact of a file naming `sitemaps` and listing `urls`.
pub(crate) fn file_body(sitemaps: &[&str], urls: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&FileOut { sitemaps, urls }).unwrap()
}

/// A robots.txt's artifact, as the sitemap reading writes it.
#[derive(Serialize)]
struct RobotsOut<'a> {
    sitemaps: &'a [&'a str],
    urls: [&'a str; 0],
    robots: &'a str,
}

/// The sitemap reading's artifact of a robots.txt of `text`, naming `sitemaps`.
pub(crate) fn robots_body(text: &str, sitemaps: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&RobotsOut {
        sitemaps,
        urls: [],
        robots: text,
    })
    .unwrap()
}

/// What a turn of `spec`'s made at [`T0`] decides by, with `patterns`, writing every address as it
/// is.
pub(crate) fn rules<'a>(spec: &'a TaskSpec, patterns: &'a Patterns) -> Rules<'a> {
    Rules {
        spec,
        links: &LINKS_HELD,
        sitemap: &SITEMAP_HELD,
        writing: Writing {
            cleaner: &PassThrough,
            allow_private: false,
        },
        patterns,
        now_ms: T0,
    }
}
