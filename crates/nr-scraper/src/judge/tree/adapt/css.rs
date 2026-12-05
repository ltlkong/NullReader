//! `scraper`'s CSS selectors, matched over the tree `html` parsed.

use scraper::Selector;

use super::html::HtmlTree;
use crate::judge::tree::{Css, CssEngine, NodeId, Tree};

pub(super) struct Engine;

struct Compiled(Selector);

impl CssEngine for Engine {
    fn compile(&self, selector: &str) -> Result<Box<dyn Css>, String> {
        Selector::parse(selector)
            .map(|s| Box::new(Compiled(s)) as Box<dyn Css>)
            .map_err(|e| format!("selector {selector:?}: {e}"))
    }
}

impl Css for Compiled {
    /// `tree` is this package's: the tree layer's packages are wired together (`Packages`).
    fn select(&self, tree: &dyn Tree) -> Vec<NodeId> {
        tree.as_any()
            .downcast_ref::<HtmlTree>()
            .expect("a CSS selector of `scraper` selects in a tree `scraper` parsed")
            .select(&self.0)
    }
}
