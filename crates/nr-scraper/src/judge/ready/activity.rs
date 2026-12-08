//! Which of a live page's requests count as activity (what it still loads), by the activity rules
//! (`activity.yaml`), fed requests as the engine reports them; and whether a renderer's DOM that
//! changes still grows, by the same no-content strikes as its places.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use http::HeaderMap;
use http::header::CONTENT_TYPE;
use nr_shared::site::request_address;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use url::Url;

use crate::judge::own::{Kept, OwnRequest};
use crate::judge::requests::{Ended, Listing, OwnSites, RequestKind};
use crate::judge::seed::ActivityRules;

/// Requests told ended before they were sent are remembered up to this many (a bound, not a rule).
const ENDED_EARLY_AT_MOST: usize = 4096;

/// How a tool runs a page's scripts: the tool a live page is run by, as a rule names it (`runs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runs {
    /// A browser: scripts run as they come.
    Browser,
    /// A renderer: a script's requests go out only once it came, so every script counts.
    Renderer,
}

struct Open {
    url: String,
    place: String,
    sent: Instant,
    /// When it was told sent: its ask among its place's (the heartbeat's).
    asked: Instant,
    /// Counts at all (while young).
    counts: bool,
    data: bool,
    /// A script, a style sheet or a data request: its place is judged by what its requests bring
    /// (the no-content strikes).
    judged: bool,
    own_site: bool,
    script_url: Option<String>,
    /// A renderer's script that came, waiting for its element to run it.
    came: bool,
    /// An anti-bot vendor's ([`Listing::AntiBot`]).
    vendor: bool,
}

/// Where the page's requests go, as readiness judges them together: its asks (a heartbeat) and
/// what its requests bring (the no-content strikes).
#[derive(Default)]
struct Place {
    asked: VecDeque<Instant>,
    strikes: u8,
    /// Its scripts, style sheets and data requests on their way.
    on_their_way: u32,
}

/// A request of the page sent, as its engine tells it ([`Activity::sent`]).
#[derive(Debug, Clone, Copy)]
pub struct Sent<'a> {
    /// The address it was sent to.
    pub url: &'a str,
    /// What it is for.
    pub kind: RequestKind,
    /// The document that sent it, when the tool tells (its site is the page's own); else the one
    /// committed.
    pub document: Option<&'a str>,
    /// What the interception says of it, as the engines' request policy asked it
    /// ([`crate::judge::Interception`]).
    pub listing: Listing,
}

/// The activity of one live page.
pub struct Activity {
    rules: Arc<ActivityRules>,
    runs: Runs,
    /// What a document's own site is (the judge's one recognition, [`OwnSites`]).
    own_sites: OwnSites,
    /// The document committed, when it has a host.
    page: Option<Url>,
    open: HashMap<String, Open>,
    places: HashMap<String, Place>,
    /// The places one of whose scripts, style sheets or data requests ended since the last reading.
    ended_since_reading: HashSet<String>,
    got_scripts: HashSet<String>,
    /// The page's own data requests the site did not serve as asked and has not served since.
    unserved: Kept,
    /// A rule reads the start of an own request's body: it is kept.
    own_bodies: bool,
    /// Requests whose end was told before they were, so they are not taken as open.
    ended_early: HashSet<String>,
    /// A list's next parts held now on the document, by id, each with what it was told sent as once
    /// it was: no activity until let go.
    held: HashMap<String, Option<Open>>,
    /// The page's script elements that have not run their script yet, by the script's address.
    waiting: HashMap<String, u32>,
    /// When a request of the activity last ended on the document: the page's last work of its
    /// requests.
    last_ended: Option<Instant>,
    /// The readings running that found the page's DOM changed with no new content, since one found
    /// some ([`Activity::dom_grows`]).
    dom_strikes: u8,
}

impl std::fmt::Debug for Activity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Activity")
            .field("rules", &self.rules)
            .field("runs", &self.runs)
            .field("page", &self.page)
            .field("ended_since_reading", &self.ended_since_reading)
            .field("got_scripts", &self.got_scripts)
            .field("own_bodies", &self.own_bodies)
            .field("ended_early", &self.ended_early)
            .field("held", &self.held.keys().collect::<Vec<_>>())
            .field("waiting", &self.waiting)
            .field("last_ended", &self.last_ended)
            .field("dom_strikes", &self.dom_strikes)
            .finish_non_exhaustive()
    }
}

/// What the activity is at a moment.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// The requests of the activity on their way.
    pub requests_open: u64,
    /// Of those open, the data requests to the page's own site.
    pub own_data_open: u64,
    /// How long ago the newest of those open was sent, ms; none when none is open.
    pub newest_request_ms: Option<u64>,
    /// The page's own data requests the site refused and has not served since.
    pub own_data_refused: u64,
    /// A list's next parts held now on the document.
    pub parts_held: u64,
    /// How long ago a request of the activity last ended on the document, ms; none when none has.
    pub since_ended_ms: Option<u64>,
}

/// A data request on its way, as [`Activity::open_data`] tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenData<'a> {
    /// The request, by the id its engine told.
    pub id: &'a str,
    /// Its address, without its fragment.
    pub url: &'a str,
    /// How long it has been on its way, ms, from its sending.
    pub for_ms: u64,
    /// Whether it is the page's activity now, as [`Counted::requests_open`] counts it.
    pub counts: bool,
}

/// A script's address as the activity keeps it: without its fragment.
fn address(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()
        .map(|url| request_address(url).to_string())
}

/// The place of a request to `url`: on the page's own site (`own_site`, [`OwnSites`]: its sister
/// sites and shared hosting too) its host and path, on another site its host (owner, 2026-12-08: a tracker that asks a new random path each time is one
/// place, its requests judged together).
fn place_of(url: &Url, own_site: bool) -> String {
    let host = url.host_str().unwrap_or("");
    if own_site {
        format!("{host}{}", url.path())
    } else {
        host.to_string()
    }
}

/// Whether `types` (`activity.yaml`'s, each a type and subtype, or a type and `*`) name `mime`.
fn names(types: &[String], mime: &mime::Mime) -> bool {
    types.iter().any(|written| match written.split_once('/') {
        Some((type_, "*")) => type_ == mime.type_().as_str(),
        _ => written == mime.essence_str(),
    })
}

/// Whether the last asks of a place beat as a heartbeat does.
fn beats(rules: &ActivityRules, asked: &VecDeque<Instant>) -> bool {
    let beat = &rules.heartbeat;
    if asked.len() < beat.beats {
        return false;
    }
    let gaps: Vec<Duration> = asked
        .iter()
        .zip(asked.iter().skip(1))
        .map(|(a, b)| *b - *a)
        .collect();
    let (shortest, longest) = (
        gaps.iter().min().copied().unwrap_or_default(),
        gaps.iter().max().copied().unwrap_or_default(),
    );
    shortest >= Duration::from_millis(beat.least_gap_ms)
        && (longest - shortest).as_secs_f64() < beat.jitter * longest.as_secs_f64()
}

impl Activity {
    /// The activity of a page `runs` runs, by `rules`, its own site told by `own_sites`;
    /// `own_bodies`.
    pub(crate) fn new(
        rules: Arc<ActivityRules>,
        own_sites: OwnSites,
        runs: Runs,
        own_bodies: bool,
    ) -> Self {
        Self {
            rules,
            runs,
            own_sites,
            page: None,
            open: HashMap::new(),
            places: HashMap::new(),
            ended_since_reading: HashSet::new(),
            got_scripts: HashSet::new(),
            unserved: Kept::default(),
            own_bodies,
            ended_early: HashSet::new(),
            held: HashMap::new(),
            waiting: HashMap::new(),
            last_ended: None,
            dom_strikes: 0,
        }
    }

    /// How the tool that runs the page runs its scripts.
    pub fn runs(&self) -> Runs {
        self.runs
    }

    /// The main frame committed a document at `url`.
    pub fn document(&mut self, url: &str) {
        self.page = Url::parse(url).ok().filter(Url::has_host);
        self.got_scripts.clear();
        self.unserved.clear();
        self.held.clear();
        self.last_ended = None;
        self.ended_since_reading.clear();
        // What the last document's elements were to run is run by none.
        self.waiting.clear();
        self.open.retain(|_, open| !open.came);
        for place in self.places.values_mut() {
            place.strikes = 0;
            place.on_their_way = 0;
        }
        self.dom_strikes = 0;
    }

    /// The request `id` was sent at `at`.
    pub fn sent(&mut self, id: String, sent: Sent<'_>, at: Instant) {
        let Sent {
            url,
            kind,
            document,
            listing,
        } = sent;
        let named = !listing.is_clear();
        let Ok(parsed) = Url::parse(url) else {
            return;
        };
        if self.ended_early.remove(&id) {
            return;
        }
        // One with no host goes over no network.
        if parsed.host_str().is_none() {
            return;
        }
        let sent_from = document
            .and_then(|d| Url::parse(d).ok())
            .filter(Url::has_host);
        let from = sent_from.as_ref().or(self.page.as_ref());
        let own_site = !self.own_sites.is_another_site(&parsed, from);
        let place = place_of(&parsed, own_site);
        // Held: on its way only once let go.
        let held = self.held.contains_key(&id);
        let rules = &self.rules;
        let script = kind == RequestKind::Script;
        let style = kind == RequestKind::Style;
        let data = kind == RequestKind::Data;
        let judged = script || style || data;
        let heard = self.places.entry(place.clone()).or_default();
        heard.asked.push_back(at);
        while heard.asked.len() > rules.heartbeat.beats {
            heard.asked.pop_front();
        }
        let heartbeat = beats(rules, &heard.asked);
        if judged && !held {
            heard.on_their_way += 1;
        }
        let url_only = request_address(parsed.clone());
        let script_url = script.then(|| url_only.to_string());
        let image = data && RequestKind::by_extension(&parsed) == Some(RequestKind::Image);
        // A style sheet is waited for: a page's script that adds one may draw only once it came
        // (owner, 2026-12-07).
        let activity = judged
            && !named
            && !image
            && !script_url
                .as_ref()
                .is_some_and(|u| self.got_scripts.contains(u))
            && !heartbeat;
        let counts = activity || (script && self.runs == Runs::Renderer);
        let open = Open {
            url: url_only.to_string(),
            place,
            sent: at,
            asked: at,
            counts,
            data,
            judged,
            own_site,
            script_url,
            came: false,
            vendor: listing == Listing::AntiBot,
        };
        match self.held.get_mut(&id) {
            Some(held) => *held = Some(open),
            None => {
                // A redirect's next hop is told sent under the same id: the hop before ended at
                // its place.
                if let Some(before) = self.open.insert(id, open) {
                    self.not_on_its_way(&before);
                    if before.judged {
                        self.ended_since_reading.insert(before.place);
                    }
                }
            }
        }
    }

    /// An act of the request's own actions began: the judgement of every place starts anew. What
    /// the page asks after it is the act's, not a beat of its own timer, and what a place's
    /// requests brought before it says nothing of what they bring after: each place's beats and
    /// no-content strikes start anew (nothing else of a place changes), and so do the DOM's.
    pub fn acted(&mut self) {
        for place in self.places.values_mut() {
            place.asked.clear();
            place.strikes = 0;
        }
        self.dom_strikes = 0;
    }

    /// A request the engine held (a list's next part, [`crate::judge::ListParts`]): no activity
    /// while it is held, whether it was told sent yet or not.
    pub fn held(&mut self, id: &str) {
        let open = self.open.remove(id);
        if let Some(open) = &open {
            self.not_on_its_way(open);
        }
        self.held.insert(id.to_string(), open);
    }

    /// A request the engine held was let go at `at`: on its way from then, the page's activity
    /// again as what it was told sent as.
    pub fn released(&mut self, id: &str, at: Instant) {
        let Some(open) = self.held.remove(id) else {
            return;
        };
        if let Some(open) = open {
            if open.judged
                && let Some(heard) = self.places.get_mut(&open.place)
            {
                heard.on_their_way += 1;
            }
            self.open.insert(id.to_string(), Open { sent: at, ..open });
        }
    }

    /// A request of `open`'s place is no longer on its way.
    fn not_on_its_way(&mut self, open: &Open) {
        if open.judged
            && let Some(heard) = self.places.get_mut(&open.place)
        {
            heard.on_their_way = heard.on_their_way.saturating_sub(1);
        }
    }

    /// The requests to `place` brought no content some readings running, and count no more (until
    /// one brings some).
    fn brings_nothing(&self, place: &str) -> bool {
        self.places
            .get(place)
            .is_some_and(|p| p.strikes >= self.rules.no_content_strikes)
    }

    /// Whether `open` is the page's activity now.
    fn counts(&self, open: &Open) -> bool {
        open.counts && !self.brings_nothing(&open.place)
    }

    /// A request was redirected: answered `status` with `headers`, its next hop told as sent under
    /// the same `id`.
    pub fn redirected(&mut self, id: &str, status: u16, headers: &HeaderMap) {
        if let Some(open) = self.open.get(id)
            && open.data
            && open.own_site
        {
            let request = OwnRequest::replied(&open.url, None, status, headers);
            self.unserved.keep(open.place.clone(), id, request, false);
        }
    }

    /// Request `id`'s reply, answered `status` with `headers`, began to bring its body at `at`: its
    /// first bytes came, after its head. A data request answered `2xx` with a stream's type
    /// (`activity.yaml`'s `streams`) is a live channel from then (2026-12-08: logic fix; the owner
    /// picked recognition by the request header, and is asked), for as long as the page lives:
    /// none of the page's activity, of its own data on its way or of its place's, no ask of its
    /// place's heartbeat, no vendor's request working, and its later end ends nothing (owner,
    /// 2026-12-08). One answered `2xx` with media's type (`media`: video, audio, a stream's
    /// manifest) is so from then too: a player's bytes, no content of the page's (2026-12-08:
    /// logic fix). Its first bytes end what it was: `true` when that is an end of the page's
    /// activity, so the page is read for what they bring.
    pub fn began(
        &mut self,
        id: &str,
        status: Option<u16>,
        headers: &HeaderMap,
        at: Instant,
    ) -> bool {
        let told = self.open.get(id).is_some_and(|open| open.data)
            && status.is_some_and(|status| (200..300).contains(&status))
            && headers
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .and_then(crate::content::mime_of)
                .is_some_and(|mime| {
                    names(&self.rules.streams, &mime) || names(&self.rules.media, &mime)
                });
        if !told {
            return false;
        }
        let Some(open) = self.open.remove(id) else {
            return false;
        };
        let activity = self.counts(&open);
        self.not_on_its_way(&open);
        if let Some(heard) = self.places.get_mut(&open.place)
            && let Some(ask) = heard.asked.iter().position(|asked| *asked == open.asked)
        {
            heard.asked.remove(ask);
        }
        if open.own_site {
            self.unserved.served(&open.place);
        }
        self.ended_since_reading.insert(open.place.clone());
        if activity {
            self.last_ended = Some(at);
        }
        // Kept open with nothing of what it was, so its end, whenever it comes, ends nothing.
        let live = Open {
            counts: false,
            data: false,
            judged: false,
            vendor: false,
            ..open
        };
        self.open.insert(id.to_string(), live);
        activity
    }

    /// A request ended at `at`; `true` when its end is an end of the page's activity.
    pub fn ended(&mut self, id: &str, ended: Ended, at: Instant) -> bool {
        let Ended {
            status,
            reset,
            headers,
            from,
            body,
        } = ended;
        // Ended still held: failed by its tool, never let go.
        if self.held.remove(id).is_some() {
            return false;
        }
        let Some(open) = self.open.remove(id) else {
            if self.ended_early.len() < ENDED_EARLY_AT_MOST {
                self.ended_early.insert(id.to_string());
            }
            return false;
        };
        let activity = self.counts(&open);
        let ok = status.is_some_and(|s| (200..400).contains(&s));
        if let Some(url) = &open.script_url
            && ok
        {
            self.got_scripts.insert(url.clone());
        }
        if activity
            && self.runs == Runs::Renderer
            && open.script_url.is_some()
            && self.waiting.get(&open.url).is_some_and(|n| *n > 0)
        {
            let came = Open {
                sent: at,
                came: true,
                ..open
            };
            self.open.insert(id.to_string(), came);
            return false;
        }
        self.not_on_its_way(&open);
        if open.data && open.own_site {
            // Sent on to another place by redirects the tool followed: a host and path not the
            // request's.
            let redirected = from
                .as_deref()
                .and_then(|from| Url::parse(from).ok())
                .is_some_and(|from| place_of(&from, true) != open.place);
            match status {
                _ if reset => {
                    let request = OwnRequest::reset(&open.url);
                    self.unserved.keep(open.place.clone(), id, request, false);
                }
                Some(status) if status >= 400 || redirected => {
                    let mut request =
                        OwnRequest::replied(&open.url, from.as_deref(), status, &headers);
                    if let (true, Some(body)) = (self.own_bodies, &body) {
                        request = request.with_body(body);
                    }
                    let wanted = self.own_bodies && body.is_none();
                    self.unserved.keep(open.place.clone(), id, request, wanted);
                }
                Some(_) if ok => self.unserved.served(&open.place),
                _ => {}
            }
        }
        if open.judged {
            self.ended_since_reading.insert(open.place);
        }
        if activity {
            self.last_ended = Some(at);
        }
        activity
    }

    /// The page added an element for the script at `url`.
    pub fn script_added(&mut self, url: &str) {
        if let Some(url) = address(url) {
            *self.waiting.entry(url).or_default() += 1;
        }
    }

    /// The page's element for the script at `url` ran it (fired `load`, or `error`), as heard at
    /// `at`.
    pub fn script_ran(&mut self, url: &str, at: Instant) -> bool {
        let Some(url) = address(url) else {
            return false;
        };
        if let Some(waiting) = self.waiting.get_mut(&url) {
            *waiting -= 1;
            if *waiting == 0 {
                self.waiting.remove(&url);
            }
        }
        let came = self
            .open
            .iter()
            .find(|(_, open)| open.came && open.url == url)
            .map(|(id, _)| id.clone());
        // Its run is its end, of the page's activity and to its place.
        let Some(open) = came.and_then(|id| self.open.remove(&id)) else {
            return false;
        };
        self.not_on_its_way(&open);
        self.ended_since_reading.insert(open.place);
        self.last_ended = Some(at);
        true
    }

    /// A reading of the page found `new_content` pieces of content new since the one before, its DOM
    /// changed since then or not (`dom_changed`).
    pub fn reading(&mut self, new_content: u64, dom_changed: bool) {
        // A DOM change with no new content strikes the DOM; one with some forgives it. A reading
        // that finds the DOM unchanged does neither.
        if new_content > 0 {
            self.dom_strikes = 0;
        } else if dom_changed {
            self.dom_strikes = self.dom_strikes.saturating_add(1);
        }
        let ended = std::mem::take(&mut self.ended_since_reading);
        for place in ended {
            let heard = self.places.entry(place.clone()).or_default();
            if new_content > 0 {
                heard.strikes = 0;
            } else if heard.on_their_way > 0 {
                self.ended_since_reading.insert(place);
            } else {
                heard.strikes = heard.strikes.saturating_add(1);
            }
        }
    }

    /// Whether the page's DOM, when it changes, still grows: until `no_content_strikes` readings
    /// running found it changed with no new content. Past them its changes are animation, not
    /// growth, until one brings new content (owner, 2026-12-08: a video site's player moved its
    /// progress bar every 57 ms with nothing new, and a page that animates forever was held to its
    /// bound).
    pub fn dom_grows(&self) -> bool {
        self.dom_strikes < self.rules.no_content_strikes
    }

    /// What the activity is at `now`.
    pub fn counted(&self, now: Instant) -> Counted {
        let mut c = Counted::default();
        let mut newest: Option<Instant> = None;
        for open in self.open.values().filter(|o| self.counts(o)) {
            c.requests_open += 1;
            if open.data && open.own_site {
                c.own_data_open += 1;
            }
            newest = Some(newest.map_or(open.sent, |n| n.max(open.sent)));
        }
        c.newest_request_ms = newest.map(|n| now.saturating_duration_since(n).as_millis() as u64);
        c.own_data_refused = self.unserved.refused(&self.rules);
        c.parts_held = self.held.len() as u64;
        c.since_ended_ms = self
            .last_ended
            .map(|at| now.saturating_duration_since(at).as_millis() as u64);
        c
    }

    /// Whether an anti-bot vendor's request is on its way: the vendor's script still works.
    pub fn vendor_working(&self) -> bool {
        self.open.values().any(|o| o.vendor)
    }

    /// The addresses of the requests of the activity on their way (those [`Counted::requests_open`]
    /// counts), the oldest sent first.
    pub fn open_addresses(&self) -> Vec<&str> {
        let mut open: Vec<&Open> = self.open.values().filter(|o| self.counts(o)).collect();
        open.sort_by_key(|o| o.sent);
        open.into_iter().map(|o| o.url.as_str()).collect()
    }

    /// The data requests on their way at `now`, none of them answered yet, the oldest sent first,
    /// each with how long it has been on its way and whether it is the page's activity.
    pub fn open_data(&self, now: Instant) -> Vec<OpenData<'_>> {
        let mut open: Vec<(&String, &Open)> = self.open.iter().filter(|(_, o)| o.data).collect();
        open.sort_by_key(|(_, o)| o.sent);
        open.into_iter()
            .map(|(id, o)| OpenData {
                id,
                url: &o.url,
                for_ms: now.saturating_duration_since(o.sent).as_millis() as u64,
                counts: self.counts(o),
            })
            .collect()
    }

    /// The page's own requests its site did not serve as asked and has not served since, in the
    /// order they were kept.
    pub fn own_requests(&self) -> Vec<OwnRequest> {
        self.unserved.list()
    }

    /// The requests among them whose reply's body a rule reads and the tool has not given.
    pub fn bodies_wanted(&self) -> Vec<String> {
        self.unserved.bodies_wanted()
    }

    /// The body of request `id`'s reply, as the tool gave it when asked: its start is kept.
    pub fn body(&mut self, id: &str, body: Option<&[u8]>) {
        self.unserved.body(id, body);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/ready/activity.rs"]
mod tests;
