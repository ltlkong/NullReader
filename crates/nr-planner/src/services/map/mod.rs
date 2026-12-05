//! A map: a site's addresses (no pages collected) from the start page's links and its sitemaps, or
//! either alone per `sitemap`.

use std::collections::HashSet;

use nr_shared::model::{ChildEnd, Ended, Failure, FailureReason, FormatSpec, MapSpec, SitemapUse};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::services::addresses::{Addr, Found};
use crate::services::parent::Cut;
use crate::services::scope::Scope;
use crate::services::site_walk::running::{
    Ask, Asked, LinkRead, Over, Purpose, Rules, failure_of, replied,
};
use crate::services::site_walk::{Reads, SiteWalkError};
use crate::services::sitemaps::{FileEnd, Walk};

/// A map's list, its one artifact.
pub(crate) const MAP: FormatSpec = FormatSpec::new("map", "json", "application/json", true);

/// How many of the sitemaps' addresses are kept at most while the scope may still widen.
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
    /// The sitemaps' addresses kept so far, in the order read, each once.
    from_sitemaps: Vec<Addr>,
    /// The identities of the sitemaps' addresses kept.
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
    ) -> Result<(Self, Vec<Ask>), SiteWalkError> {
        let start_url = rules.start_url()?;
        let under = Rules::under(&request.reach)?;
        let (start, start_failed) = if request.reach.sitemap == SitemapUse::Only {
            (None, None)
        } else {
            match rules.start() {
                Ok(start) => (Some(start.addr), None),
                Err(failure) => (None, Some(failure)),
            }
        };
        let (sitemaps, files) = if request.reach.sitemap == SitemapUse::Skip {
            (None, Vec::new())
        } else {
            let (walk, files) = Walk::begin(&start_url, &rules.writing);
            (Some(walk), files)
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
    ) -> Result<(), SiteWalkError> {
        if end.status != Ended::Success {
            self.start_failed = Some(failure_of(end)?);
            self.scope.leave();
            return Ok(());
        }
        let landing = replied(rules, asked, end)?;
        let found: Vec<(Found, &str)> = links
            .iter()
            .filter_map(|link| Some((rules.writing.of(&link.url)?, link.text.as_str())))
            .collect();
        let start = Url::parse(&asked.addr.url)
            .map_err(|_| SiteWalkError::Address(asked.addr.url.clone()))?;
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
        Ok(())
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
            if self.from_sitemaps.len() as u64 >= most {
                self.cut = true;
                continue;
            }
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
        let wanted = self.most_kept(request) as i64 - self.from_sitemaps.len() as i64;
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

    /// How the map closes, `cut` when its task reached its deadline or spent its traffic.
    pub(crate) fn close(
        self,
        rules: &Rules<'_>,
        request: &MapSpec,
        cut: Option<&Cut>,
        open: usize,
    ) -> Over {
        let list = self.list(rules, request, cut.is_some());
        let failed = match cut {
            Some(cut) => {
                (list.total == 0).then(|| cut.failure(format!("no address was found: {}", cut.why)))
            }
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
            words.push(format!("{}, {open} pages still out", cut.why));
        }
        if let Some(widened) = &list.widened_to {
            words.push(format!("the scope was widened to {widened}"));
        }
        if let Some(failure) = &self.start_failed {
            words.push(format!(
                "the start page was not collected: {}",
                failure.message
            ));
        }
        if let Some(walk) = &self.sitemaps {
            words.extend(walk.no_sitemap());
        }
        Over::List {
            list,
            words: words.join("; "),
        }
    }

    /// How many of the sitemaps' addresses the map keeps at most.
    fn most_kept(&self, request: &MapSpec) -> u64 {
        let times = if self.scope.may_widen {
            KEPT_LIMITS_UNSETTLED
        } else {
            1
        };
        times * u64::from(request.limit)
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
            .filter(|one| {
                one.addr
                    .found()
                    .is_some_and(|found| self.scope.is_in(&found.parsed))
                    && searched(request, &one.addr.url, one.title.as_deref())
            })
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
            url: rules.spec.original_url.clone(),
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
            why.push(format!(
                "the start page was not collected: {}",
                failure.message
            ));
        }
        why.extend(no_sitemap.flatten());
        let message = format!("no address was found: {}", why.join("; "));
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

/// What a map asks its children for.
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
#[path = "../../../tests/unit/services/map/mod.rs"]
mod tests;
