//! The `sitemap` parser: files a robots.txt or sitemap index names and the addresses a sitemap
//! lists, for crawl and map walks.

mod outputs;
mod services;

pub(super) use services::dispatch::SitemapParser;
