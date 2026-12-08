use serde_json::json;
use url::Url;

use super::*;
use crate::page::pages::parsed;

#[test]
fn the_declared_feeds_and_sitemaps_each_once() {
    let html = r#"<html><head>
          <base href="https://site.example/blog/">
          <link rel="alternate" type="application/rss+xml; charset=UTF-8" title=" Posts " href="feed.xml">
          <link rel="Alternate" type="application/atom+xml" href="/atom">
          <link rel="alternate" type="application/feed+json" href="feed.json">
          <link rel="alternate" type="application/json" href="/wp-json/wp/v2/posts/1">
          <link rel="alternate" hreflang="fr" href="/fr/">
          <link rel="sitemap" type="application/xml" href="/sitemap.xml">
          <link rel="alternate" type="application/rss+xml" href="feed.xml">
          <link rel="alternate" type="application/rss+xml" href="javascript:void(0)">
        </head><body><link rel="sitemap" href="/sitemap.xml"></body></html>"#;
    let page = parsed(html, &Url::parse("https://site.example/blog/post").unwrap());
    assert_eq!(
        serde_json::to_value(of_page(&page)).unwrap(),
        json!({
            "feeds": [
                {"url": "https://site.example/blog/feed.xml", "format": "rss", "title": "Posts"},
                {"url": "https://site.example/atom", "format": "atom", "title": null},
                {"url": "https://site.example/blog/feed.json", "format": "json", "title": null},
            ],
            "sitemaps": [{"url": "https://site.example/sitemap.xml", "type": "application/xml"}],
        })
    );
}
