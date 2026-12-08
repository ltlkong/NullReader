//! A site's URL templates: addresses of alike pages, each path segment fixed
//! or a wildcard, with query parameter names part of the shape.
//!
//! [`merge`] joins two of the same shape whose fingerprints are at least [`SIMILARITY`] alike:
//! differing segments become wildcards and the newer fingerprint is kept. All functions are pure.
//!
//! ```
//! use doc_markdown::{ParseOptions, ParsedPage};
//! use url::Url;
//!
//! let page = |address: &str| {
//!     let page = ParsedPage::parse(
//!         "<body><main><h1>A thread</h1><section><article><p>a comment</p></article></section></main></body>",
//!         Some(&Url::parse(address).unwrap()),
//!         &ParseOptions::default(),
//!     )
//!     .unwrap();
//!     url_templates::of_page(&page).unwrap()
//! };
//! let one = page("https://forum.example/r/rust/comments/1a/one/");
//! let other = page("https://forum.example/r/tokio/comments/2b/two/");
//! let threads = url_templates::merge(&one, &other).unwrap();
//! assert_eq!(threads.text(), "/r/{a}/comments/{b}/{c}/");
//! assert_eq!(threads.pages, 2);
//! let next = Url::parse("https://forum.example/r/serde/comments/3c/three/").unwrap();
//! assert_eq!(url_templates::match_of([&one, &threads], &next), Some(&threads));
//! ```

mod shape;
mod template;

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;

pub use shape::{AddressShape, match_of, text_of};
pub use template::{SIMILARITY, Template, merge, of_page, similarity};
