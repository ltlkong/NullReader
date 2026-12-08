//! A map: a site's addresses (no pages collected) from the start page's links and its sitemaps, or
//! either alone per `sitemap`.

use std::collections::HashSet;

use nr_shared::model::{ChildEnd, Ended, Failure, FailureReason, FormatSpec, MapSpec, SitemapUse};
use serde::{Deserialize, Serialize};
use url::Url;

use super::Reads;
use super::running::{
    Ask, Asked, LinkRead, Over, Purpose, Rules, START_NOT_COLLECTED, Walked, failure_of, replied,
};
use super::scope::Scope;
use super::sitemaps::{FileEnd, Walk};
use crate::services::addresses::{Addr, Found};
use crate::services::parent::{Cut, ParentError};

/// A map's list, its one artifact.
pub(crate) const MAP: FormatSpec = FormatSpec::new("map", "json", "application/json", true);

/// How many addresses are held at most while the scope may still widen, as a multiple of `limit`.
const KEPT_LIMITS_UNSETTLED: u64 = 2;

/// What a map keeps between its turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Map {
    /// The start address, written one way.
    start: Option<Addr>,
    /// Why the start page was not collected, when it was asked and failed or is no address to ask.
    start_failed: Option<Failure>,
    scope: Scope,
    /// The start page's links on the scope's hosts, in the order they stand, each once.
    from_page: Vec<Listed>,
    /// The sitemaps' addresses kept so far, in the order read, each once: those on the scope's
    /// host while the scope may widen, those in scope the start page does not link once it does
    /// not.
    from_sitemaps: Vec<Addr>,
    /// The identities of the sitemaps' addresses kept, and of the start page's links.
    seen: HashSet<String>,
    /// The sitemap files it reads; none when it reads none.
    sitemaps: Option<Walk>,
    /// Whether addresses were left out because enough were kept already.
    cut: bool,
}

/// An address of the start page, with the link's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Listed {
    addr: Addr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

/// The map's list, its one artifact (`map`, JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct MapList {
    /// The request's address.
    pub url: String,
    /// The directory the scope was widened to; null when it was not.
    pub widened_to: Option<String>,
    /// How many addresses it lists.
    pub total: usize,
    /// Whether the site has addresses it does not list.
    pub more: bool,
    pub links: Vec<MapLink>,
}

/// An address the list holds: for one the start page linked, the link's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct MapLink {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl Map {
    /// The map as it begins: the places the site's sitemaps are looked for, then the start page
    /// asked for its links alone.
    pub(crate) fn begin(
        rules: &Rules<'_>,
        request: &MapSpec,
    ) -> Result<(Self, Vec<Ask>), ParentError> {
        let start_url = rules.start_url()?;
        let under = Rules::under(&request.reach)?;
        let reads = reads(request);
        let (start, start_failed) = if reads.links {
            match rules.start() {
                Ok(start) => (Some(start.addr), None),
                Err(failure) => (None, Some(failure)),
            }
        } else {
            (None, None)
        };
        let (sitemaps, files) = if reads.files {
            let (walk, files) = Walk::begin(&start_url, &rules.writing);
            (Some(walk), files)
        } else {
            (None, Vec::new())
        };
        let mut scope = Scope::begin(&start_url, under.as_ref(), request.reach.include_subdomains);
        if start.is_none() {
            scope.leave();
        }
        let mut asks: Vec<Ask> = files.into_iter().map(|addr| rules.file(addr)).collect();
        if let Some(start) = &start {
            asks.push(Ask {
                addr: start.clone(),
                purpose: Purpose::Start,
                formats: vec![rules.links.clone()],
            });
        }
        let map = Self {
            start,
            start_failed,
            scope,
            from_page: Vec::new(),
            from_sitemaps: Vec::new(),
            seen: HashSet::new(),
            sitemaps,
            cut: false,
        };
        Ok((map, asks))
    }

    /// Takes the start page: it settles the scope and gives its links on the scope's hosts, each
    /// once, with its first link's words.
    pub(crate) fn take_start(
        &mut self,
        rules: &Rules<'_>,
        asked: &Asked,
        end: &ChildEnd,
        links: &[LinkRead],
    ) -> Result<(), ParentError> {
        let landing = if end.status == Ended::Success {
            replied(rules, end)?.1
        } else {
            Err(failure_of(end)?)
        };
        let landing = match landing {
            Ok(landing) => landing,
            Err(failure) => {
                self.start_failed = Some(failure);
                self.scope.leave();
                self.settled();
                return Ok(());
            }
        };
        let found: Vec<(Found, &str)> = links
            .iter()
            .filter_map(|link| Some((rules.writing.of(&link.url)?, link.text.as_str())))
            .collect();
        let start = Url::parse(&asked.addr.url)
            .map_err(|_| ParentError::Address(asked.addr.url.clone()))?;
        self.scope.settle(
            &start,
            &landing.parsed,
            found.iter().map(|(one, _)| &one.parsed),
        );
        let mut listed = HashSet::new();
        for (one, text) in found {
            if !self.scope.is_on_host(&one.parsed) || !listed.insert(one.addr.identity.clone()) {
                continue;
            }
            self.from_page.push(Listed {
                addr: one.addr,
                title: (!text.is_empty()).then(|| text.to_owned()),
            });
        }
        self.seen.extend(listed);
        self.settled();
        Ok(())
    }

    /// Drops, once the scope is settled, the sitemaps' addresses it holds out of scope and those
    /// the start page links: the list holds neither apart.
    fn settled(&mut self) {
        let linked: HashSet<&str> = self
            .from_page
            .iter()
            .map(|one| one.addr.identity.as_str())
            .collect();
        let scope = &self.scope;
        self.from_sitemaps.retain(|addr| {
            !linked.contains(addr.identity.as_str())
                && addr.found().is_some_and(|found| scope.is_in(&found.parsed))
        });
    }

    /// Takes a sitemap file that ended.
    pub(crate) fn take_file(
        &mut self,
        rules: &Rules<'_>,
        request: &MapSpec,
        asked: &Asked,
        end: FileEnd,
    ) {
        let most = self.most_kept(request);
        let mut held = self.held(request);
        // A file is asked only by the walk.
        let Some(walk) = &mut self.sitemaps else {
            return;
        };
        for listed in walk.take(&asked.addr, end, &rules.writing) {
            let Some(found) = rules.writing.of(&listed) else {
                continue;
            };
            let kept = if self.scope.may_widen {
                self.scope.is_on_host(&found.parsed)
            } else {
                self.scope.is_in(&found.parsed)
            };
            if !kept
                || self.seen.contains(&found.addr.identity)
                || !searched(request, &found.addr.url, None)
            {
                continue;
            }
            if held >= most {
                self.cut = true;
                continue;
            }
            held += 1;
            self.seen.insert(found.addr.identity.clone());
            self.from_sitemaps.push(found.addr);
        }
    }

    /// The sitemap files the map asks now, `open` children being open, and whether it is over.
    pub(crate) fn next(
        &mut self,
        rules: &Rules<'_>,
        request: &MapSpec,
        open: usize,
    ) -> (Vec<Ask>, bool) {
        let wanted = self.most_kept(request) as i64 - self.held(request) as i64;
        let files = self
            .sitemaps
            .as_mut()
            .map_or_else(Vec::new, |walk| walk.next(wanted, usize::MAX));
        let over = open + files.len() == 0;
        (
            files.into_iter().map(|addr| rules.file(addr)).collect(),
            over,
        )
    }

    /// How the map closes, `cut` when its task reached its deadline or spent its traffic, `out` of
    /// its pages (its start page) still out.
    pub(crate) fn close(
        self,
        rules: &Rules<'_>,
        request: &MapSpec,
        cut: Option<&Cut>,
        out: usize,
    ) -> Over {
        let list = self.list(rules, request, cut.is_some());
        let failed = match cut {
            Some(cut) => (list.total == 0).then(|| cut.failure(NOTHING_FOUND)),
            None => self.nothing_found(),
        };
        if let Some(failure) = failed {
            return Over::Failed(failure);
        }
        let mut words = vec![format!(
            "{} addresses listed{}",
            list.total,
            if list.more {
                ", and the site has more"
            } else {
                ""
            }
        )];
        if let Some(cut) = cut {
            words.push(format!("{}, {out} pages still out", cut.why));
        }
        if let Some(widened) = &list.widened_to {
            words.push(format!("the scope was widened to {widened}"));
        }
        if let Some(failure) = &self.start_failed {
            words.push(format!("{START_NOT_COLLECTED}: {}", failure.message));
        }
        if let Some(walk) = &self.sitemaps {
            words.extend(walk.no_sitemap());
        }
        Over::Delivered {
            delivered: Walked::List(list),
            words: words.join("; "),
        }
    }

    /// How many addresses the map holds at most: its `limit`, twice it while the scope may widen.
    fn most_kept(&self, request: &MapSpec) -> u64 {
        let times = if self.scope.may_widen {
            KEPT_LIMITS_UNSETTLED
        } else {
            1
        };
        times * u64::from(request.limit)
    }

    /// How many addresses the map holds for its list: the start page's in scope that hold
    /// `search`, and the sitemaps' it keeps (once the scope is settled, those in scope the page
    /// does not link).
    fn held(&self, request: &MapSpec) -> u64 {
        let from_page = self
            .from_page
            .iter()
            .filter(|one| self.listed(request, one))
            .count();
        (from_page + self.from_sitemaps.len()) as u64
    }

    /// Whether the list holds `one`: in scope, and holding `search`.
    fn listed(&self, request: &MapSpec, one: &Listed) -> bool {
        one.addr
            .found()
            .is_some_and(|found| self.scope.is_in(&found.parsed))
            && searched(request, &one.addr.url, one.title.as_deref())
    }

    /// The list: the start page's links first, then the sitemaps' addresses the page does not link,
    /// those in scope that hold `search`, cut at `limit`.
    fn list(&self, rules: &Rules<'_>, request: &MapSpec, unfinished: bool) -> MapList {
        let linked: HashSet<&str> = self
            .from_page
            .iter()
            .map(|one| one.addr.identity.as_str())
            .collect();
        let from_sitemaps = self
            .from_sitemaps
            .iter()
            .filter(|addr| !linked.contains(addr.identity.as_str()))
            .map(|addr| Listed {
                addr: addr.clone(),
                title: None,
            });
        let found: Vec<Listed> = self
            .from_page
            .iter()
            .cloned()
            .chain(from_sitemaps)
            .filter(|one| self.listed(request, one))
            .collect();
        let limit = request.limit as usize;
        let more = found.len() > limit
            || self.cut
            || self.sitemaps.as_ref().is_some_and(Walk::left_unread)
            || unfinished;
        let links: Vec<MapLink> = found
            .into_iter()
            .take(limit)
            .map(|one| MapLink {
                url: one.addr.url,
                title: one.title,
            })
            .collect();
        MapList {
            url: rules.original_url().to_owned(),
            widened_to: self.scope.widened_to.clone(),
            total: links.len(),
            more,
            links,
        }
    }

    /// The map's failure when no source it was to read gave anything.
    fn nothing_found(&self) -> Option<Failure> {
        let no_page = self.start.is_none() || self.start_failed.is_some();
        let no_sitemap = self.sitemaps.as_ref().map(Walk::no_sitemap);
        if !no_page || matches!(no_sitemap, Some(None)) {
            return None;
        }
        let mut why = Vec::new();
        if let Some(failure) = &self.start_failed {
            why.push(format!("{START_NOT_COLLECTED}: {}", failure.message));
        }
        why.extend(no_sitemap.flatten());
        let message = format!("{NOTHING_FOUND}: {}", why.join("; "));
        let first = self
            .start_failed
            .as_ref()
            .or_else(|| self.sitemaps.as_ref().and_then(Walk::first_failure));
        Some(match first {
            Some(failure) => Failure {
                message,
                ..failure.clone()
            },
            None => Failure::new(FailureReason::Internal, message),
        })
    }
}

/// What a map that found no address says before why.
const NOTHING_FOUND: &str = "no address was found";

/// What a map asks its children for: its start page's links, and its robots.txt and sitemaps, by
/// its `sitemap`.
pub(crate) fn reads(request: &MapSpec) -> Reads {
    Reads {
        links: request.reach.sitemap != SitemapUse::Only,
        files: request.reach.sitemap != SitemapUse::Skip,
    }
}

/// Whether an address, or its link's words, holds the request's `search`, case ignored.
fn searched(request: &MapSpec, url: &str, title: Option<&str>) -> bool {
    let Some(sought) = &request.search else {
        return true;
    };
    let sought = sought.to_lowercase();
    url.to_lowercase().contains(&sought)
        || title.is_some_and(|title| title.to_lowercase().contains(&sought))
}

#[cfg(test)]
#[path = "../../../tests/unit/services/site_walk/map.rs"]
mod tests;
