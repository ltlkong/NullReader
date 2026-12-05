//! The addresses a file names, each once, in the order first found, each held once.

use std::collections::HashSet;
use std::rc::Rc;

use url::Url;

/// Addresses, each kept once, in the order first found.
#[derive(Debug, Default)]
pub(super) struct Found {
    seen: HashSet<Rc<str>>,
    order: Vec<Rc<str>>,
}

impl Found {
    /// Keep `address` unless it was found before.
    pub(super) fn add(&mut self, address: Url) {
        let address: Rc<str> = Rc::from(String::from(address));
        if self.seen.insert(address.clone()) {
            self.order.push(address);
        }
    }

    /// Whether none was found.
    pub(super) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The addresses, in the order first found.
    pub(super) fn into_list(self) -> Vec<Rc<str>> {
        self.order
    }
}
