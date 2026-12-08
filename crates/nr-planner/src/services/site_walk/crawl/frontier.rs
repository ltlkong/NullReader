//! A crawl's frontier: found addresses not yet requested, ordered by what
//! the site shows of each page:
//!
//! 1. fewer links from the start first;
//! 2. within a level: linked outside a footer, then sitemap-only, then
//!    footer-only;
//! 3. more inbound links from collected pages first (sitemaps do not count);
//! 4. found earlier first, in the page's link order.
//!
//! Pure: the crawl reports finds and takes what goes next.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::services::addresses::Addr;

/// How an address was come upon once, in the order they stand within a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FoundBy {
    Link,
    Sitemap,
    FooterLink,
}

/// An address found and not asked for yet, with what it is ordered by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub addr: Addr,
    /// How many links from the start, by the shortest way it was found.
    pub depth: u32,
    /// The best of the ways it was found.
    pub found_by: FoundBy,
    /// How many collected pages link to it.
    pub linked_by: u32,
    /// Its turn among the addresses found the way it stands by.
    pub found: u64,
}

impl Entry {
    /// Whether it stands behind the addresses a sitemap lists, within its level: a footer's links.
    pub(crate) fn stands_behind_sitemaps(&self) -> bool {
        self.found_by > FoundBy::Sitemap
    }

    fn key(&self) -> Key {
        (
            self.depth,
            self.found_by,
            Reverse(self.linked_by),
            self.found,
        )
    }
}

/// The order asked in: never equal for two entries, each turn (`found`) being given out once.
type Key = (u32, FoundBy, Reverse<u32>, u64);

/// The frontier: its addresses by identity and in the order asked, and how many turns were given
/// out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub(crate) struct Frontier {
    by_identity: HashMap<String, Entry>,
    order: BTreeMap<Key, String>,
    ever_found: u64,
}

/// The frontier as a parent keeps it: its entries in the order asked.
#[derive(Serialize, Deserialize)]
struct Kept {
    entries: Vec<Entry>,
    ever_found: u64,
}

impl From<Kept> for Frontier {
    fn from(kept: Kept) -> Self {
        let mut frontier = Frontier {
            ever_found: kept.ever_found,
            ..Frontier::default()
        };
        for entry in kept.entries {
            frontier
                .order
                .insert(entry.key(), entry.addr.identity.clone());
            frontier
                .by_identity
                .insert(entry.addr.identity.clone(), entry);
        }
        frontier
    }
}

impl From<Frontier> for Kept {
    fn from(mut frontier: Frontier) -> Self {
        let entries = frontier
            .order
            .values()
            .filter_map(|identity| frontier.by_identity.remove(identity))
            .collect();
        Kept {
            entries,
            ever_found: frontier.ever_found,
        }
    }
}

impl Frontier {
    /// Whether the address of `identity` is in the frontier.
    pub(crate) fn contains(&self, identity: &str) -> bool {
        self.by_identity.contains_key(identity)
    }

    /// How many addresses are in it.
    pub(crate) fn len(&self) -> usize {
        self.by_identity.len()
    }

    /// How many of its addresses do not stand behind a sitemap's.
    pub(crate) fn ahead_of_sitemaps(&self) -> usize {
        self.by_identity
            .values()
            .filter(|entry| !entry.stands_behind_sitemaps())
            .count()
    }

    /// Notes that `addr` was found `depth` links from the start, `found_by` that way.
    pub(crate) fn note(&mut self, addr: &Addr, depth: u32, found_by: FoundBy) {
        let linked_by = u32::from(found_by != FoundBy::Sitemap);
        if let Some(known) = self.by_identity.get_mut(&addr.identity) {
            self.order.remove(&known.key());
            known.depth = known.depth.min(depth);
            known.linked_by += linked_by;
            if found_by < known.found_by {
                known.found_by = found_by;
                known.found = self.ever_found;
                self.ever_found += 1;
            }
            self.order.insert(known.key(), addr.identity.clone());
            return;
        }
        let entry = Entry {
            addr: addr.clone(),
            depth,
            found_by,
            linked_by,
            found: self.ever_found,
        };
        self.ever_found += 1;
        self.order.insert(entry.key(), addr.identity.clone());
        self.by_identity.insert(addr.identity.clone(), entry);
    }

    /// Its addresses in the order asked, the frontier left as it is.
    pub(crate) fn in_order(&self) -> impl Iterator<Item = &Entry> {
        self.order
            .values()
            .map_while(|identity| self.by_identity.get(identity))
    }

    /// Takes the first `most` of its addresses in the order asked, none from the first that
    /// `may_go` holds back on.
    pub(crate) fn take_first(
        &mut self,
        most: usize,
        may_go: impl Fn(&Entry) -> bool,
    ) -> Vec<Entry> {
        let mut taken = Vec::new();
        while taken.len() < most {
            let Some((_, identity)) = self.order.first_key_value() else {
                break;
            };
            let Some(next) = self.by_identity.get(identity) else {
                break;
            };
            if !may_go(next) {
                break;
            }
            let Some((_, identity)) = self.order.pop_first() else {
                break;
            };
            if let Some(entry) = self.by_identity.remove(&identity) {
                taken.push(entry);
            }
        }
        taken
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/site_walk/crawl/frontier.rs"]
mod tests;
