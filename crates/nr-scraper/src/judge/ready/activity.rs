//! Which of a live page's requests count as activity (what it still loads), by the activity rules
//! (`activity.yaml`), fed requests as the engine reports them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use http::HeaderMap;
use nr_shared::site::site;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use url::Url;

use super::own::Kept;
use crate::judge::facts::OwnRequest;
use crate::judge::requests::{Ended, RequestKind};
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
    /// Counts until it comes.
    own_script: bool,
    /// Counts at all (while young, unless `own_script`).
    counts: bool,
    data: bool,
    own_site: bool,
    script_url: Option<String>,
    /// A renderer's script that came, waiting for its element to run it.
    came: bool,
}

#[derive(Default)]
struct Place {
    asked: VecDeque<Instant>,
    strikes: u8,
    /// Its data requests on their way.
    on_their_way: u32,
}

/// A request of the page sent, as its engine tells it ([`Activity::sent`]).
#[derive(Debug, Clone, Copy)]
pub struct Sent<'a> {
    /// The address it was sent to.
    pub url: &'a str,
    /// What it is for.
    pub kind: RequestKind,
    /// The document that sent it, when the tool tells (its host is the page's own); else the one
    /// committed.
    pub document: Option<&'a str>,
    /// The interception names it, as the engines' request policy asked it
    /// ([`crate::judge::Interception`]).
    pub named: bool,
}

/// The activity of one live page.
pub struct Activity {
    rules: Arc<ActivityRules>,
    runs: Runs,
    /// The host of the document committed.
    host: Option<String>,
    open: HashMap<String, Open>,
    places: HashMap<String, Place>,
    /// The places one of whose data requests ended since the last reading.
    ended_since_reading: HashSet<String>,
    got_scripts: HashSet<String>,
    /// The page's own data requests the site did not serve as asked and has not served since.
    unserved: Kept,
    /// A rule reads the start of an own request's body: it is kept.
    own_bodies: bool,
    /// Requests whose end was told before they were, so they are not taken as open.
    ended_early: HashSet<String>,
    /// A list's next parts held on the document.
    parts_held: u64,
    /// The page's script elements that have not run their script yet, by the script's address.
    waiting: HashMap<String, u32>,
    /// When a request of the activity last ended on the document: the page's last work of its
    /// requests.
    last_ended: Option<Instant>,
}

impl std::fmt::Debug for Activity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Activity")
            .field("rules", &self.rules)
            .field("runs", &self.runs)
            .field("host", &self.host)
            .field("ended_since_reading", &self.ended_since_reading)
            .field("got_scripts", &self.got_scripts)
            .field("own_bodies", &self.own_bodies)
            .field("ended_early", &self.ended_early)
            .field("parts_held", &self.parts_held)
            .field("waiting", &self.waiting)
            .field("last_ended", &self.last_ended)
            .finish_non_exhaustive()
    }
}

/// What the activity is at a moment.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    /// The requests of the activity on their way.
    pub requests_open: u64,
    /// Of those open, the scripts of the document's own site.
    pub own_scripts_open: u64,
    /// Of those open, the data requests to the page's own site.
    pub own_data_open: u64,
    /// How long ago the newest of those open was sent, ms; none when none is open.
    pub newest_request_ms: Option<u64>,
    /// The page's own data requests the site refused and has not served since.
    pub own_data_refused: u64,
    /// A list's next parts held on the document.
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
    let mut url = Url::parse(url).ok()?;
    url.set_fragment(None);
    Some(url.to_string())
}

fn place_of(url: &Url) -> String {
    format!("{}{}", url.host_str().unwrap_or(""), url.path())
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
    /// The activity of a page `runs` runs, by `rules`; `own_bodies`.
    pub(crate) fn new(rules: Arc<ActivityRules>, runs: Runs, own_bodies: bool) -> Self {
        Self {
            rules,
            runs,
            host: None,
            open: HashMap::new(),
            places: HashMap::new(),
            ended_since_reading: HashSet::new(),
            got_scripts: HashSet::new(),
            unserved: Kept::default(),
            own_bodies,
            ended_early: HashSet::new(),
            parts_held: 0,
            waiting: HashMap::new(),
            last_ended: None,
        }
    }

    /// How the tool that runs the page runs its scripts.
    pub fn runs(&self) -> Runs {
        self.runs
    }

    /// The main frame committed a document at `url`.
    pub fn document(&mut self, url: &str) {
        self.host = Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
        self.got_scripts.clear();
        self.unserved.clear();
        self.parts_held = 0;
        self.last_ended = None;
        self.ended_since_reading.clear();
        // What the last document's elements were to run is run by none.
        self.waiting.clear();
        self.open.retain(|_, open| !open.came);
        for place in self.places.values_mut() {
            place.strikes = 0;
            place.on_their_way = 0;
        }
    }

    /// The request `id` was sent at `at`.
    pub fn sent(&mut self, id: String, sent: Sent<'_>, at: Instant) {
        let Sent {
            url,
            kind,
            document,
            named,
        } = sent;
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
        let page_host = document
            .and_then(|d| Url::parse(d).ok())
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .or_else(|| self.host.clone());
        let place = place_of(&parsed);
        let host = parsed.host_str().map(str::to_ascii_lowercase);
        let own_site = match (&host, &page_host) {
            (Some(h), Some(d)) => site(h) == site(d),
            _ => false,
        };
        let rules = &self.rules;
        let script = kind == RequestKind::Script;
        let data = kind == RequestKind::Data;
        let heard = self.places.entry(place.clone()).or_default();
        heard.asked.push_back(at);
        while heard.asked.len() > rules.heartbeat.beats {
            heard.asked.pop_front();
        }
        let heartbeat = beats(rules, &heard.asked);
        if data {
            heard.on_their_way += 1;
        }
        let mut url_only = parsed.clone();
        url_only.set_fragment(None);
        let script_url = script.then(|| url_only.to_string());
        let image = data && RequestKind::by_extension(&parsed) == Some(RequestKind::Image);
        let activity = (script || data)
            && !named
            && !image
            && !script_url
                .as_ref()
                .is_some_and(|u| self.got_scripts.contains(u))
            && !heartbeat;
        let counts = activity || (script && self.runs == Runs::Renderer);
        self.open.insert(
            id,
            Open {
                url: url_only.to_string(),
                place,
                sent: at,
                own_script: activity && script && own_site,
                counts,
                data,
                own_site,
                script_url,
                came: false,
            },
        );
    }

    /// A request the engine held (a list's next part, [`crate::judge::ListParts`]).
    pub fn held(&mut self, id: &str) {
        self.parts_held += 1;
        match self.open.remove(id) {
            Some(open) => self.not_on_its_way(&open),
            None if self.ended_early.len() < ENDED_EARLY_AT_MOST => {
                self.ended_early.insert(id.to_string());
            }
            None => {}
        }
    }

    /// A data request of `open`'s place is no longer on its way.
    fn not_on_its_way(&mut self, open: &Open) {
        if open.data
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
        open.counts && !(open.data && self.brings_nothing(&open.place))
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

    /// A request ended at `at`; `true` when its end is an end of the page's activity.
    pub fn ended(&mut self, id: &str, ended: Ended, at: Instant) -> bool {
        let Ended {
            status,
            reset,
            headers,
            from,
            body,
        } = ended;
        let Some(open) = self.open.remove(id) else {
            if self.ended_early.len() < ENDED_EARLY_AT_MOST {
                self.ended_early.insert(id.to_string());
            }
            return false;
        };
        let activity = self.counts(&open);
        self.not_on_its_way(&open);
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
                own_script: false,
                came: true,
                ..open
            };
            self.open.insert(id.to_string(), came);
            return false;
        }
        if open.data {
            if open.own_site {
                // Sent on to another place by redirects the tool followed.
                let redirected = from
                    .as_deref()
                    .and_then(|from| Url::parse(from).ok())
                    .is_some_and(|from| place_of(&from) != open.place);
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
        let ran = came.is_some_and(|id| self.open.remove(&id).is_some());
        if ran {
            self.last_ended = Some(at);
        }
        ran
    }

    /// A reading of the page found `new_content` pieces of content new since the one before.
    pub fn reading(&mut self, new_content: u64) {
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

    /// What the activity is at `now`.
    pub fn counted(&self, now: Instant) -> Counted {
        let mut c = Counted::default();
        let mut newest: Option<Instant> = None;
        for open in self.open.values().filter(|o| self.counts(o)) {
            c.requests_open += 1;
            if open.own_script {
                c.own_scripts_open += 1;
            }
            if open.data && open.own_site {
                c.own_data_open += 1;
            }
            newest = Some(newest.map_or(open.sent, |n| n.max(open.sent)));
        }
        c.newest_request_ms = newest.map(|n| now.saturating_duration_since(n).as_millis() as u64);
        c.own_data_refused = self.unserved.refused(&self.rules);
        c.parts_held = self.parts_held;
        c.since_ended_ms = self
            .last_ended
            .map(|at| now.saturating_duration_since(at).as_millis() as u64);
        c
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
