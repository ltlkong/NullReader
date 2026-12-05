//! The packages behind the tree layer's interfaces, the only place in the
//! judge that names them:
//!
//! * `html`: `scraper` parses a document; its tree is copied once into flat
//!   tables in document order (the judge's [`super::Tree`])
//! * `css`: `scraper`'s selectors, matched over the tree it parsed
//! * `xpath`: `parsec-xpath`, evaluated over any [`super::Tree`]
//!
//! To replace one, write another implementation of its interface and name
//! it in [`packages`].

mod css;
mod html;
mod xpath;

use std::sync::Arc;

use super::Packages;

/// The packages the judge works by.
pub fn packages() -> Packages {
    Packages {
        tree: Arc::new(html::Builder),
        css: Arc::new(css::Engine),
        xpath: Arc::new(xpath::Engine),
    }
}
