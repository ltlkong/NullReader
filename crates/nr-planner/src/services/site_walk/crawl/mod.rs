//! A crawl: a page and the pages of its site found from it via links and sitemaps, up to the
//! request's `limit`.

mod frontier;
mod patterns;

use std::collections::{HashMap, HashSet};

use nr_shared::model::{ChildEnd, CrawlPage, CrawlSpec, Ended, Failure, Format, SitemapUse};
use serde::{Deserialize, Serialize};
use url::Url;

use self::frontier::{FoundBy, Frontier};
pub(crate) use self::patterns::{PatternError, Patterns};
use super::Reads;
use super::robots::{Robots, start_disallowed};
use super::running::{
    Ask, Asked, LinkRead, Over, Purpose, Rules, START_NOT_COLLECTED, Walked, failure_of,
    not_collected, replied,
};
use super::scope::Scope;
use super::sitemaps::{FileEnd, Walk};
use crate::services::addresses::{Addr, Found};
use crate::services::parent::Cut;
use crate::services::parent::ParentError;

/// How many addresses the crawl gathers ahead, as a multiple of its `limit`.
const QUEUE_LIMITS: u64 = 2;

/// What a crawl keeps between its turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Crawl {
    /// The start address, written one way.
    start: Addr,
    scope: Scope,
    /// Every address in scope found so far, followed or not, by identity: an address is weighed
    /// once.
    seen: HashSet<String>,
    /// The addresses its pages were collected at, as asked and as they replied, by identity.
    collected: HashSet<String>,
    /// The addresses found and not asked yet.
    frontier: Frontier,
    /// The sitemaps' addresses that came before the start page settled the scope.
    held: Vec<Addr>,
    /// The sitemap files it reads; none until it begins to, and for good when it reads none.
    sitemaps: Option<Walk>,
    /// The site's robots.txt, for a crawl that keeps to it.
    robots: Option<Robots>,
    /// Whether its start page was asked: by a crawl that keeps to its robots.txt, once that ended.
    start_asked: bool,
    /// When its last child was made (unix ms): its first turn's, then each turn's that asked one.
    made_ms: u64,
    /// Its robots.txt's `Crawl-delay`, in ms, once that was read.
    pace_ms: Option<u64>,
    /// Its pages asked and not ended, the sitemap files not among them.
    out: u64,
    done: u64,
    failed: u64,
    /// The addresses its robots.txt disallowed: those not noted, and the pages that replied at one.
    disallowed: u64,
    /// The sitemaps' addresses not held for the start page.
    passed_over: u64,
    /// The pages collected, in the order they ended.
    pages: Vec<CrawlPage>,
}

/// An address a page or a sitemap gave, written one way, and how it was found there.
struct Sighted {
    found: Found,
    by: FoundBy,
}

/// What a crawl would ask now, chosen of what it holds and not yet asked ([`Crawl::select`],
/// [`Crawl::take`]).
struct Selection {
    /// The sitemaps' walk it begins, and the places it looks at first.
    begins: Option<(Walk, Vec<Addr>)>,
    /// How many of the files the site names it asks.
    named: usize,
    /// Whether it asks its start page.
    start: bool,
    /// How many of the frontier's first addresses it takes, those collected meanwhile among them.
    taken: usize,
    /// How many of those it asks.
    pages: usize,
}

impl Selection {
    /// Whether it asks nothing.
    fn is_empty(&self) -> bool {
        self.begins
            .as_ref()
            .is_none_or(|(_, places)| places.is_empty())
            && self.named == 0
            && !self.start
            && self.pages == 0
    }
}

impl Crawl {
    /// The crawl as it begins at `start`.
    pub(crate) fn begin(
        rules: &Rules<'_>,
        request: &CrawlSpec,
        start: Found,
    ) -> Result<(Self, Vec<Ask>), ParentError> {
        let under = Rules::under(&request.reach)?;
        let scope = Scope::begin(
            &start.parsed,
            under.as_ref(),
            request.reach.include_subdomains,
        );
        let robots = if keeps_to_robots(request) {
            Robots::begin(&start.parsed, &rules.writing)
        } else {
            None
        };
        let mut crawl = Self {
            seen: HashSet::from([start.addr.identity.clone()]),
            start: start.addr,
            scope,
            collected: HashSet::new(),
            frontier: Frontier::default(),
            held: Vec::new(),
            sitemaps: None,
            robots,
            start_asked: false,
            made_ms: rules.now_ms,
            pace_ms: None,
            out: 0,
            done: 0,
            failed: 0,
            disallowed: 0,
            passed_over: 0,
            pages: Vec::new(),
        };
        let mut asks: Vec<Ask> = crawl
            .robots
            .iter()
            .map(|robots| rules.file(robots.file.clone()))
            .collect();
        if request.reach.sitemap == SitemapUse::Only && reads_sitemaps(request) {
            let (walk, files) = crawl.walk_begun(&start.parsed, rules);
            crawl.sitemaps = Some(walk);
            asks.extend(files.into_iter().map(|addr| rules.file(addr)));
        }
        if crawl.robots.is_none() {
            asks.push(crawl.ask_start(rules, request));
        }
        Ok((crawl, asks))
    }

    /// Takes a page that ended, asked as `asked`, with its links when they were read.
    pub(crate) fn take_page(
        &mut self,
        rules: &Rules<'_>,
        request: &CrawlSpec,
        asked: &Asked,
        end: &ChildEnd,
        links: &[LinkRead],
    ) -> Result<Option<Failure>, ParentError> {
        let is_start = asked.purpose == Purpose::Start;
        self.out = self.out.saturating_sub(1);
        if end.status != Ended::Success {
            self.failed += 1;
            if !is_start {
                return Ok(None);
            }
            return Ok(Some(not_collected(&failure_of(end)?)));
        }
        let (replied_url, landing) = replied(rules, end)?;
        let landing = match landing {
            Ok(landing) => landing,
            Err(failure) => {
                self.failed += 1;
                return Ok(is_start.then(|| not_collected(&failure)));
            }
        };
        if !self.allows(&landing.parsed) {
            if is_start {
                return Ok(Some(start_disallowed()));
            }
            self.failed += 1;
            self.disallowed += 1;
            return Ok(None);
        }
        if !is_start && self.collected.contains(&landing.addr.identity) {
            return Ok(None);
        }
        self.collected.insert(asked.addr.identity.clone());
        self.collected.insert(landing.addr.identity.clone());
        self.seen.insert(landing.addr.identity.clone());
        self.done += 1;
        self.pages.push(CrawlPage {
            task_id: end.task_id,
            url: end.url.clone(),
            replied_url: replied_url.to_owned(),
            // The formats the crawl asks besides the request's own (its links) are no part of the
            // result.
            artifacts: end
                .artifacts
                .iter()
                .filter(|artifact| rules.spec.formats.contains(&artifact.format))
                .cloned()
                .collect(),
        });
        let links = sighted_links(rules, links);
        if is_start {
            let start = self.start_url()?;
            self.scope.settle(
                &start,
                &landing.parsed,
                links.iter().map(|one| &one.found.parsed),
            );
        }
        if request.reach.sitemap != SitemapUse::Only {
            self.enqueue(rules, request, &links, asked.purpose.depth() + 1);
        }
        if is_start {
            let held: Vec<Found> = std::mem::take(&mut self.held)
                .iter()
                .filter_map(Addr::found)
                .collect();
            self.enqueue(rules, request, &listed_by_sitemap(held), 1);
        }
        Ok(None)
    }

    /// Takes a sitemap file that ended.
    pub(crate) fn take_file(
        &mut self,
        rules: &Rules<'_>,
        request: &CrawlSpec,
        asked: &Asked,
        end: FileEnd,
        notes: &mut Vec<String>,
    ) -> Option<Failure> {
        if let Some(robots) = &mut self.robots
            && robots.file.identity == asked.addr.identity
        {
            notes.extend(robots.take(&end));
            self.pace_ms = robots.delay_ms();
            if !self.start_asked
                && let Some(start) = self.start.found()
                && !robots.allows(&start.parsed)
            {
                return Some(start_disallowed());
            }
        }
        // A file is asked only by the walk, but the robots.txt of a crawl that keeps to it.
        let Some(walk) = &mut self.sitemaps else {
            return None;
        };
        let listed: Vec<Found> = walk
            .take(&asked.addr, end, &rules.writing)
            .iter()
            .filter_map(|url| rules.writing.of(url))
            .collect();
        if !self.scope.may_widen {
            self.enqueue(rules, request, &listed_by_sitemap(listed), 1);
            return None;
        }
        let most = QUEUE_LIMITS * u64::from(request.limit);
        for found in listed {
            if !self.scope.is_on_host(&found.parsed) {
                continue;
            }
            if self.held.len() as u64 >= most {
                self.passed_over += 1;
            } else {
                self.held.push(found.addr);
            }
        }
        None
    }

    /// What the crawl asks now, `open` children being open, sitemap files before pages, and whether
    /// it is over.
    pub(crate) fn next(
        &mut self,
        rules: &Rules<'_>,
        request: &CrawlSpec,
        open: usize,
    ) -> (Vec<Ask>, bool) {
        let most = match self.pace_ms {
            None => usize::MAX,
            Some(pace) if rules.now_ms >= self.made_ms.saturating_add(pace) => 1,
            Some(_) => 0,
        };
        let asks = self.asks(rules, request, open, most);
        if !asks.is_empty() {
            self.made_ms = rules.now_ms;
        }
        let limit = u64::from(request.limit);
        let wants_no_more = self.done >= limit || self.failed >= limit;
        let open = open + asks.len();
        let over = (open == 0 && !self.holds_back(rules, request, open))
            || (self.out == 0 && wants_no_more);
        (asks, over)
    }

    /// When the next child its pace holds back is due (unix ms).
    pub(crate) fn pace_due(
        &self,
        rules: &Rules<'_>,
        request: &CrawlSpec,
        open: usize,
    ) -> Option<u64> {
        let pace = self.pace_ms?;
        self.holds_back(rules, request, open)
            .then(|| self.made_ms.saturating_add(pace))
    }

    /// Whether the crawl is paced by its robots.txt's `Crawl-delay`.
    pub(crate) fn is_paced(&self) -> bool {
        self.pace_ms.is_some()
    }

    /// Whether its pace holds back what the crawl would ask now, `open` children being open.
    fn holds_back(&self, rules: &Rules<'_>, request: &CrawlSpec, open: usize) -> bool {
        self.pace_ms.is_some() && !self.select(rules, request, open, usize::MAX).is_empty()
    }

    /// What the crawl asks now, at most `most`, in its order.
    fn asks(
        &mut self,
        rules: &Rules<'_>,
        request: &CrawlSpec,
        open: usize,
        most: usize,
    ) -> Vec<Ask> {
        let selection = self.select(rules, request, open, most);
        self.take(rules, request, selection)
    }

    /// What the crawl would request now, at most `most`, without changing state.
    fn select(
        &self,
        rules: &Rules<'_>,
        request: &CrawlSpec,
        open: usize,
        most: usize,
    ) -> Selection {
        let limit = u64::from(request.limit);
        let begins = if most > 0
            && self.sitemaps.is_none()
            && reads_sitemaps(request)
            && self.collected.contains(&self.start.identity)
            && self.addresses() < limit
            && let Some(start) = self.start.found()
        {
            Some(self.walk_begun(&start.parsed, rules))
        } else {
            None
        };
        let places = begins.as_ref().map_or(0, |(_, files)| files.len());
        let wanted = (QUEUE_LIMITS * limit) as i64 - self.addresses() as i64;
        let named = begins
            .as_ref()
            .map(|(walk, _)| walk)
            .or(self.sitemaps.as_ref())
            .map_or(0, |walk| walk.wants(wanted, most.saturating_sub(places)));
        let files = places + named;
        // The children open that are not its pages are sitemap files, with those it asks now.
        let sitemaps_open = (open + files) as u64 > self.out;
        let left = most.saturating_sub(files);
        let start =
            left > 0 && !self.start_asked && !self.robots.as_ref().is_some_and(Robots::is_out);
        let (taken, pages) =
            if !self.collected.contains(&self.start.identity) || self.failed >= limit {
                (0, 0)
            } else {
                let out = self.done + self.out + u64::from(start);
                let room = (limit.saturating_sub(out) as usize).min(left - usize::from(start));
                let (mut taken, mut pages) = (0, 0);
                for next in self.frontier.in_order() {
                    if pages == room || (sitemaps_open && next.stands_behind_sitemaps()) {
                        break;
                    }
                    taken += 1;
                    pages += usize::from(!self.collected.contains(&next.addr.identity));
                }
                (taken, pages)
            };
        Selection {
            begins,
            named,
            start,
            taken,
            pages,
        }
    }

    /// Asks what `selection` chose ([`Crawl::select`]), in its order.
    fn take(&mut self, rules: &Rules<'_>, request: &CrawlSpec, selection: Selection) -> Vec<Ask> {
        let mut files = Vec::new();
        if let Some((walk, places)) = selection.begins {
            self.sitemaps = Some(walk);
            files = places;
        }
        if let Some(walk) = &mut self.sitemaps {
            files.extend(walk.ask(selection.named));
        }
        let mut asks: Vec<Ask> = files.into_iter().map(|addr| rules.file(addr)).collect();
        if selection.start {
            asks.push(self.ask_start(rules, request));
        }
        for next in self.frontier.take_first(selection.taken, |_| true) {
            if self.collected.contains(&next.addr.identity) {
                continue;
            }
            self.out += 1;
            asks.push(Ask {
                formats: self.formats_of(rules, request, next.depth),
                addr: next.addr,
                purpose: Purpose::Page(next.depth),
            });
        }
        asks
    }

    /// How the crawl closes, `cut` when its task reached its deadline or spent its traffic, `out`
    /// of its pages still out.
    pub(crate) fn close(self, request: &CrawlSpec, cut: Option<&Cut>, out: usize) -> Over {
        if let Some(cut) = cut
            && !self.collected.contains(&self.start.identity)
        {
            return Over::Failed(cut.failure(START_NOT_COLLECTED));
        }
        let limit = u64::from(request.limit);
        let stopped = match cut {
            Some(cut) => format!("{}, {out} pages still out or not begun", cut.why),
            None if self.done >= limit => format!("its limit of {limit} pages"),
            None if self.failed >= limit => {
                format!("{} pages failed, as many as its limit", self.failed)
            }
            None => format!(
                "no address is left to follow within {} links of the start",
                request.max_depth
            ),
        };
        let mut words = vec![
            format!("{} pages collected, {} failed", self.done, self.failed),
            format!("stopped: {stopped}"),
        ];
        if self.disallowed > 0 {
            words.push(format!(
                "{} addresses were disallowed by robots.txt",
                self.disallowed
            ));
        }
        let left = self.frontier.len() as u64 + self.passed_over;
        if left > 0 {
            words.push(format!("{left} addresses found were not followed"));
        }
        if let Some(widened) = &self.scope.widened_to {
            words.push(format!("the scope was widened to {widened}"));
        }
        if let Some(walk) = &self.sitemaps {
            words.extend(walk.no_sitemap());
            if walk.left_unread() {
                words.push("sitemap files the site names were left unread".to_owned());
            }
        }
        Over::Delivered {
            delivered: Walked::Pages(self.pages),
            words: words.join("; "),
        }
    }

    /// The formats a page `depth` links from the start is asked for.
    fn formats_of(&self, rules: &Rules<'_>, request: &CrawlSpec, depth: u32) -> Vec<Format> {
        let mut formats = rules.spec.formats.clone();
        if reads_links(request, depth, self.scope.may_widen) && !formats.contains(rules.links) {
            formats.push(rules.links.clone());
        }
        formats
    }

    /// Notes the addresses `sighted` (each once), found `depth` links from the start.
    fn enqueue(&mut self, rules: &Rules<'_>, request: &CrawlSpec, sighted: &[Sighted], depth: u32) {
        if depth > request.max_depth {
            return;
        }
        let mut entering = HashSet::new();
        for one in sighted {
            let identity = &one.found.addr.identity;
            if self.seen.contains(identity) || !self.scope.is_in(&one.found.parsed) {
                continue;
            }
            self.seen.insert(identity.clone());
            if !rules.patterns.follows(&one.found.parsed) {
                continue;
            }
            if self.allows(&one.found.parsed) {
                entering.insert(identity.clone());
            } else {
                self.disallowed += 1;
            }
        }
        // In the order sighted, those in the frontier already among the new.
        for one in sighted {
            let identity = &one.found.addr.identity;
            if entering.contains(identity) || self.frontier.contains(identity) {
                self.frontier.note(&one.found.addr, depth, one.by);
            }
        }
    }

    /// How many addresses the crawl has for its limit.
    fn addresses(&self) -> u64 {
        self.done + self.out + self.frontier.ahead_of_sitemaps() as u64 + self.held.len() as u64
    }

    /// The sitemaps' walk of the site `start` is on, begun, and the places it looks at first, to
    /// ask.
    fn walk_begun(&self, start: &Url, rules: &Rules<'_>) -> (Walk, Vec<Addr>) {
        let (mut walk, mut files) = Walk::begin(start, &rules.writing);
        if let Some(robots) = &self.robots {
            files.retain(|file| file.identity != robots.file.identity);
            if let Some(end) = robots.end() {
                walk.take(&robots.file, end, &rules.writing);
            }
        }
        (walk, files)
    }

    /// Asks the start page.
    fn ask_start(&mut self, rules: &Rules<'_>, request: &CrawlSpec) -> Ask {
        self.start_asked = true;
        self.out += 1;
        Ask {
            formats: self.formats_of(rules, request, 0),
            addr: self.start.clone(),
            purpose: Purpose::Start,
        }
    }

    /// Whether its robots.txt allows `url`: always for a crawl that reads no rule of it.
    fn allows(&self, url: &Url) -> bool {
        self.robots.as_ref().is_none_or(|robots| robots.allows(url))
    }

    fn start_url(&self) -> Result<Url, ParentError> {
        Url::parse(&self.start.url).map_err(|_| ParentError::Address(self.start.url.clone()))
    }
}

/// What a crawl starting at `start` within `under` asks its children for besides its request's
/// formats, by the rules its turns ask them by: its start page's links ([`reads_links`]), its
/// robots.txt and its sitemaps.
pub(crate) fn reads(request: &CrawlSpec, start: &Url, under: Option<&Url>) -> Reads {
    let may_widen = Scope::begin(start, under, request.reach.include_subdomains).may_widen;
    Reads {
        links: reads_links(request, 0, may_widen),
        files: keeps_to_robots(request) || reads_sitemaps(request),
    }
}

/// Whether a page `depth` links from the start is asked for its links, its scope as it stands
/// (`may_widen`): its links are followed while it is within `max_depth`, and with `sitemap: only`
/// only from a start page whose scope may widen.
fn reads_links(request: &CrawlSpec, depth: u32, may_widen: bool) -> bool {
    let followed = request.reach.sitemap != SitemapUse::Only || (depth == 0 && may_widen);
    depth < request.max_depth && followed
}

/// Whether a crawl keeps to the site's robots.txt, which it asks first.
fn keeps_to_robots(request: &CrawlSpec) -> bool {
    !request.ignore_robots
}

/// Whether a crawl may read the site's sitemaps.
fn reads_sitemaps(request: &CrawlSpec) -> bool {
    request.reach.sitemap != SitemapUse::Skip && request.max_depth > 0
}

/// The addresses a collected page links to, each once and written one way, in the order the page
/// writes them.
fn sighted_links(rules: &Rules<'_>, links: &[LinkRead]) -> Vec<Sighted> {
    let mut sighted: Vec<Sighted> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for link in links {
        let Some(found) = rules.writing.of(&link.url) else {
            continue;
        };
        let footer_only =
            !link.places.is_empty() && link.places.iter().all(|place| place == "footer");
        match at.get(&found.addr.identity) {
            Some(&known) if !footer_only => sighted[known].by = FoundBy::Link,
            Some(_) => {}
            None => {
                at.insert(found.addr.identity.clone(), sighted.len());
                sighted.push(Sighted {
                    found,
                    by: if footer_only {
                        FoundBy::FooterLink
                    } else {
                        FoundBy::Link
                    },
                });
            }
        }
    }
    sighted
}

/// The addresses a sitemap lists, each once, as sighted there.
fn listed_by_sitemap(listed: Vec<Found>) -> Vec<Sighted> {
    let mut once = HashSet::new();
    listed
        .into_iter()
        .filter(|found| once.insert(found.addr.identity.clone()))
        .map(|found| Sighted {
            found,
            by: FoundBy::Sitemap,
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/site_walk/crawl/mod.rs"]
mod tests;
