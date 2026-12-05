//! The engines' one request policy.

mod encoding;
mod policy;
pub(crate) mod resources;

pub(crate) use self::policy::{
    Asked, Decision, ReadBody, ReadCookies, Refused, RequestPolicy, Served,
};

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::judge::seed::Prefetch;
use crate::judge::{Destination, Interception, Judge, ListParts, Listing};
use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use http::HeaderMap;
use http::header::{ORIGIN, REFERER};
use nr_shared::model::{Action, PageRequests};
use nr_shared::resources::entry_key;
use strum::VariantArray;
use tokio::sync::mpsc;
use url::Url;

use self::resources::{Answer, ResourceStore, cache, rules};
use crate::engine::live::{PageEvent, PageEvents};
use crate::judge::{Ended, RequestKind};

/// The tool a page's requests go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    /// The light relay, which serves a renderer's every request.
    Relay,
    /// A browser's pause handler.
    Browser,
}

/// What a renderer's page never gets.
const RENDERER_UNREAD: [RequestKind; 6] = [
    RequestKind::Image,
    RequestKind::Prefetch,
    RequestKind::Font,
    RequestKind::Media,
    RequestKind::TextTrack,
    RequestKind::Socket,
];

/// What the interception may block: never the page document, a data request or an image.
const BLOCKABLE: [RequestKind; 7] = [
    RequestKind::Document,
    RequestKind::Script,
    RequestKind::Style,
    RequestKind::Font,
    RequestKind::Media,
    RequestKind::Ping,
    RequestKind::Other,
];

/// What a request is for, as the interception's rules tell requests apart.
fn destination(kind: RequestKind, main_frame: bool) -> Destination {
    match kind {
        RequestKind::Document if main_frame => Destination::Document,
        RequestKind::Document => Destination::Frame,
        RequestKind::Script => Destination::Script,
        RequestKind::Style => Destination::Style,
        RequestKind::Image => Destination::Image,
        RequestKind::Media | RequestKind::TextTrack => Destination::Media,
        RequestKind::Font => Destination::Font,
        RequestKind::Data => Destination::Data,
        RequestKind::Ping => Destination::Ping,
        RequestKind::Manifest
        | RequestKind::Prefetch
        | RequestKind::Socket
        | RequestKind::Other => Destination::Other,
    }
}

/// Whether a page holds its lists' next parts, for a step whose request has `actions`.
fn holds_next_parts(lays_out: bool, actions: &[Action]) -> bool {
    !lays_out || !actions.iter().any(|a| matches!(a, Action::Scroll { .. }))
}

/// What the relay asks the resource store about: a renderer's page reads no font.
const RELAY_STORED: [RequestKind; 2] = [RequestKind::Script, RequestKind::Style];

/// What a browser asks the resource store about.
const BROWSER_STORED: [RequestKind; 3] =
    [RequestKind::Script, RequestKind::Style, RequestKind::Font];

/// The resource store a page asks and offers to, and the kinds it asks about.
struct Storing {
    store: Arc<ResourceStore>,
    kinds: &'static [RequestKind],
}

/// A request sent for the store to keep what it brings, until it ends.
struct Record {
    method: String,
    url: String,
    headers: HeaderMap,
    kind: RequestKind,
    /// The store's entry it is.
    entry: String,
    /// Its address names its content.
    hashed: bool,
    /// The context that brings it.
    context: String,
    /// The cookies it went with ([`resources::rules::cookie_state`]).
    cookies_sent: String,
    body: Option<ReadBody>,
    cookies: ReadCookies,
}

/// The requests sent for the store to keep what they bring, by id, and the ids a browser told
/// redirected.
#[derive(Default)]
struct Records {
    sent: HashMap<String, Record>,
    redirected: HashSet<String>,
}

/// What became of a page's requests, counted as they pass ([`PagePolicy::requests`]).
#[derive(Debug, Default)]
struct Counts {
    /// Requests told as sent (a redirect's next hop too).
    told: AtomicU64,
    /// Redirects told.
    redirected: AtomicU64,
    /// Blocked, or failed as media.
    blocked: AtomicU64,
    /// An anti-bot vendor's requests not sent.
    vendor_requests: AtomicU64,
    /// An anti-bot vendor's scripts not given to the page.
    vendor_scripts: AtomicU64,
    /// Given from the resource store, and their bytes.
    from_store: AtomicU64,
    from_store_bytes: AtomicU64,
    /// Whose reply was offered to the store.
    offered: AtomicU64,
    /// Failed unasked, their body not read of the tool.
    body_unread: AtomicU64,
}

impl Counts {
    fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Ordering::Relaxed);
    }

    fn read(counter: &AtomicU64) -> u64 {
        counter.load(Ordering::Relaxed)
    }
}

/// One page's request policy, for one step.
pub(crate) struct PagePolicy {
    tool: Tool,
    interception: Interception,
    /// What tells a prefetch by its headers (the judge's seed).
    prefetch: Prefetch,
    /// The document the main frame committed last: whom a request with no `Referer` is asked by.
    page: Mutex<Option<Url>>,
    /// What the page's data requests were served; none: nothing is held.
    parts: Option<ListParts>,
    unread: Vec<RequestKind>,
    asks: Vec<RequestKind>,
    /// What the policy tells of the page: a request held, what a request refused left standing on
    /// it.
    tell: mpsc::UnboundedSender<PageEvent>,
    /// What it tells, among the page's events (taken once).
    telling: Mutex<Option<mpsc::UnboundedReceiver<PageEvent>>>,
    /// The resource store; none: nothing is given or kept.
    storing: Option<Storing>,
    /// The requests sent for the store to keep what they bring.
    records: Mutex<Records>,
    counts: Counts,
}

impl std::fmt::Debug for PagePolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PagePolicy")
            .field("tool", &self.tool)
            .field("interception", &self.interception)
            .field("prefetch", &self.prefetch)
            .field("page", &self.page)
            .field("parts", &self.parts)
            .field("unread", &self.unread)
            .field("asks", &self.asks)
            .field("tell", &self.tell)
            .field("telling", &self.telling)
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

impl PagePolicy {
    fn new(
        tool: Tool,
        judge: &Judge,
        url: &str,
        actions: &[Action],
        lays_out: bool,
        unread: Vec<RequestKind>,
        store: Option<Arc<ResourceStore>>,
    ) -> Self {
        let interception = judge.interception();
        let parts = holds_next_parts(lays_out, actions).then(|| judge.list_parts());
        let storing = store.map(|store| Storing {
            store,
            kinds: match tool {
                Tool::Relay => &RELAY_STORED,
                Tool::Browser => &BROWSER_STORED,
            },
        });
        let asks = RequestKind::VARIANTS
            .iter()
            .copied()
            .filter(|kind| {
                let may = interception.may_name(destination(*kind, false));
                unread.contains(kind)
                    || (parts.is_some() && *kind == RequestKind::Data)
                    || may.media
                    || (may.rule && BLOCKABLE.contains(kind))
                    || storing.as_ref().is_some_and(|s| s.kinds.contains(kind))
            })
            .collect();
        let (tell, telling) = mpsc::unbounded_channel();
        Self {
            tool,
            interception,
            prefetch: judge.set().activity().prefetch.clone(),
            page: Mutex::new(Url::parse(url).ok()),
            parts,
            unread,
            asks,
            tell,
            telling: Mutex::new(Some(telling)),
            storing,
            records: Mutex::new(Records::default()),
            counts: Counts::default(),
        }
    }

    /// The policy of a renderer's page behind the relay, for a step at `url` whose request has
    /// `actions`, on a renderer that lays its pages out or not, asking and offering to `store`.
    pub(crate) fn relay(
        judge: &Judge,
        url: &str,
        actions: &[Action],
        lays_out: bool,
        store: Option<Arc<ResourceStore>>,
    ) -> Self {
        Self::new(
            Tool::Relay,
            judge,
            url,
            actions,
            lays_out,
            RENDERER_UNREAD.to_vec(),
            store,
        )
    }

    /// The policy of a browser's page for a step at `url` whose request has `actions`, leaving out
    /// what is `unread`, asking and offering to `store`.
    pub(crate) fn browser(
        judge: &Judge,
        url: &str,
        actions: &[Action],
        unread: Vec<RequestKind>,
        store: Option<Arc<ResourceStore>>,
    ) -> Self {
        Self::new(Tool::Browser, judge, url, actions, true, unread, store)
    }

    fn records(&self) -> std::sync::MutexGuard<'_, Records> {
        self.records.lock().expect("records lock")
    }

    /// What the interception makes of a request to `url` of kind `to` with `headers`, and the
    /// document it is asked by.
    fn listing(&self, url: &Url, headers: &HeaderMap, to: Destination) -> (Listing, Option<Url>) {
        let referer = headers
            .get(REFERER)
            .and_then(|r| r.to_str().ok())
            .and_then(|r| Url::parse(r.trim()).ok());
        // No `Referer` the request names.
        let from = referer.or_else(|| {
            self.page
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        });
        (self.interception.of(url, from.as_ref(), to), from)
    }

    /// The page's `events` with what the policy tells among them, ending as they end, each request
    /// sent told as what it is ([`RequestPolicy::kind`]) and whether the interception names it
    /// ([`PagePolicy::listing`]).
    pub(crate) fn events(self: &Arc<Self>, events: PageEvents) -> PageEvents {
        let policy = self.clone();
        let telling = self.clone();
        let page = events
            .map(move |mut event| {
                match &mut event {
                    PageEvent::RequestSent {
                        url,
                        kind,
                        headers,
                        named,
                        ..
                    } => {
                        *kind = telling.kind(*kind, headers);
                        *named = Url::parse(url).is_ok_and(|url| {
                            !telling
                                .listing(&url, headers, destination(*kind, false))
                                .0
                                .is_clear()
                        });
                    }
                    PageEvent::Committed { url, .. } => {
                        *telling.page.lock().unwrap_or_else(PoisonError::into_inner) =
                            Url::parse(url).ok();
                    }
                    _ => {}
                }
                event
            })
            .inspect(move |event| match event {
                PageEvent::Committed { .. } => {
                    if let Some(parts) = &policy.parts {
                        parts.document();
                    }
                }
                PageEvent::RequestSent { .. } => {
                    Counts::add(&policy.counts.told, 1);
                }
                PageEvent::RequestRedirected { id, .. } => {
                    Counts::add(&policy.counts.redirected, 1);
                    let mut records = policy.records();
                    records.sent.remove(id);
                    records.redirected.insert(id.clone());
                }
                PageEvent::RequestEnded { id, ended } => {
                    let record = policy.records().sent.remove(id);
                    if let Some(record) = record {
                        let (policy, ended) = (policy.clone(), ended.clone());
                        tokio::spawn(async move { policy.keep(record, ended).await });
                    }
                }
                _ => {}
            })
            .map(Some)
            .chain(futures::stream::once(std::future::ready(None)));
        let telling = self.telling.lock().expect("telling lock").take();
        let told = match telling {
            Some(mut told) => futures::stream::poll_fn(move |cx| told.poll_recv(cx)).boxed(),
            None => futures::stream::empty().boxed(),
        }
        .map(Some);
        futures::stream::select(page, told)
            .take_while(|event| std::future::ready(event.is_some()))
            .filter_map(std::future::ready)
            .boxed()
    }

    /// A data request, which carried the body `sent` with `headers`, was served `body` (a relay
    /// holds it whole).
    pub(crate) fn served(
        &self,
        method: &str,
        url: &Url,
        kind: RequestKind,
        headers: &HeaderMap,
        sent: Option<&[u8]>,
        body: &Bytes,
    ) {
        if kind == RequestKind::Data
            && let Some(parts) = &self.parts
        {
            let sent = encoding::decoded(url.as_str(), headers, sent);
            parts.keep(method, url, sent.as_deref(), body.clone());
        }
    }

    /// Whether a script that came (`body`) is an anti-bot vendor's, by what it says of itself,
    /// whatever address the site served it from.
    pub(crate) fn keeps_out(&self, kind: RequestKind, body: &[u8]) -> bool {
        let out = self.tool == Tool::Relay
            && kind == RequestKind::Script
            && self.interception.is_vendor_script(body);
        if out {
            Counts::add(&self.counts.vendor_scripts, 1);
        }
        out
    }

    /// What became of the page's requests so far.
    pub(crate) fn requests(&self) -> PageRequests {
        let counts = &self.counts;
        let blocked = Counts::read(&counts.blocked);
        let body_unread = Counts::read(&counts.body_unread);
        let from_store = Counts::read(&counts.from_store);
        let told = Counts::read(&counts.told)
            .saturating_sub(Counts::read(&counts.redirected))
            .saturating_sub(from_store);
        PageRequests {
            sent: match self.tool {
                Tool::Browser => told.saturating_sub(blocked).saturating_sub(body_unread),
                Tool::Relay => told,
            },
            blocked,
            vendor_requests: Counts::read(&counts.vendor_requests),
            vendor_scripts: Counts::read(&counts.vendor_scripts),
            from_store,
            from_store_bytes: Counts::read(&counts.from_store_bytes),
            offered: Counts::read(&counts.offered),
            body_unread,
        }
    }

    /// The interception refused the request to `url` of kind `to`, asked for by the document at
    /// `from`.
    fn refused(&self, url: &Url, from: Option<&Url>, to: Destination) {
        Counts::add(&self.counts.blocked, 1);
        for selector in self.interception.leaves(url, from, to) {
            let _ = self.tell.send(PageEvent::LeftBehind { selector });
        }
    }

    /// `asked`, which the store may give and keep: given from it, or sent.
    async fn ask_store(
        &self,
        storing: &Storing,
        asked: Asked<'_>,
        url: &Url,
        body: Option<ReadBody>,
        cookies: ReadCookies,
    ) -> Decision {
        let origin = asked.headers.get(ORIGIN).and_then(|v| v.to_str().ok());
        let entry = entry_key(origin, asked.url);
        let request = cache::Request {
            method: asked.method,
            url: asked.url,
            headers: asked.headers,
        };
        let answer = storing
            .store
            .answer(&request, &entry, asked.context, &cookies)
            .await;
        match answer {
            Answer::Serve(served) => {
                tracing::debug!(url = asked.url, "to be given from the store");
                Decision::Serve(served)
            }
            Answer::Bring {
                cookies: cookies_sent,
            } => {
                if let Some(id) = asked.id {
                    let record = Record {
                        method: asked.method.to_string(),
                        url: asked.url.to_string(),
                        headers: asked.headers.clone(),
                        kind: asked.kind,
                        entry,
                        hashed: self.interception.is_content_hashed(url),
                        context: asked.context.to_string(),
                        cookies_sent,
                        body,
                        cookies,
                    };
                    let mut records = self.records();
                    if !records.redirected.contains(id) {
                        records.sent.insert(id.to_string(), record);
                    }
                }
                Decision::Send
            }
            Answer::Send => Decision::Send,
        }
    }

    /// Offer the store what the request of `record` brought, as it `ended`, when its rules keep it.
    async fn keep(&self, record: Record, ended: Ended) {
        let Some(storing) = &self.storing else {
            return;
        };
        let request = cache::Request {
            method: &record.method,
            url: &record.url,
            headers: &record.headers,
        };
        let with_cookies = !record.cookies_sent.is_empty();
        let now = storing.store.now();
        let Some(keeping) = rules::keeping(&request, &ended, with_cookies, record.hashed, now)
        else {
            return;
        };
        let body = match (ended.body, &record.body) {
            (Some(body), _) => body,
            (None, Some(read)) => match read().await {
                Ok(body) => body,
                Err(why) => {
                    tracing::warn!(url = record.url, %why, "what the request brought was not read: nothing kept");
                    return;
                }
            },
            (None, None) => return,
        };
        let vendor =
            record.kind == RequestKind::Script && self.interception.is_vendor_script(&body);
        if !rules::keeps_body(&body, vendor) {
            return;
        }
        // A cookie the response set is in the jar by now, though its `Set-Cookie` is not shown.
        if !keeping.every_visitor_alike {
            match (record.cookies)().await {
                Some(now) if rules::cookie_state(&now) == record.cookies_sent => {}
                _ => return,
            }
        }
        Counts::add(&self.counts.offered, 1);
        let kept = storing
            .store
            .keep(&record.entry, &keeping, body, &record.context)
            .await;
        if let Err(err) = kept {
            tracing::warn!(url = record.url, error = %err, "not kept in the store");
        }
    }
}

#[async_trait]
impl RequestPolicy for PagePolicy {
    fn asks(&self) -> &[RequestKind] {
        &self.asks
    }

    fn kind(&self, named: RequestKind, headers: &HeaderMap) -> RequestKind {
        named.told(headers, &self.prefetch)
    }

    async fn decide(
        &self,
        asked: Asked<'_>,
        body: Option<ReadBody>,
        cookies: Option<ReadCookies>,
    ) -> Decision {
        if asked.kind == RequestKind::Document && asked.main_frame {
            return Decision::Send;
        }
        let Ok(url) = Url::parse(asked.url) else {
            tracing::warn!(url = asked.url, "an address that does not parse: not sent");
            return Decision::Refuse(Refused::Unparsable);
        };
        let to = destination(asked.kind, asked.main_frame);
        let (listing, from) = self.listing(&url, asked.headers, to);
        let from = from.as_ref();
        if listing == Listing::AntiBot {
            if self.tool == Tool::Browser {
                return Decision::Send;
            }
            tracing::debug!(url = asked.url, "an anti-bot vendor's request: not sent");
            Counts::add(&self.counts.vendor_requests, 1);
            return Decision::Refuse(Refused::Vendor);
        }
        if listing == Listing::Media {
            tracing::debug!(url = asked.url, kind = ?asked.kind, "brings media: not sent");
            self.refused(&url, from, to);
            return Decision::Refuse(Refused::Media);
        }
        if self.unread.contains(&asked.kind) {
            return Decision::Refuse(Refused::Unread);
        }
        if let Listing::Named {
            own_rule,
            other_site,
        } = listing
            && (own_rule || other_site)
            && BLOCKABLE.contains(&asked.kind)
        {
            tracing::debug!(url = asked.url, kind = ?asked.kind, "blocked: not sent");
            self.refused(&url, from, to);
            return Decision::Refuse(Refused::Blocked);
        }
        if let Some(storing) = &self.storing
            && storing.kinds.contains(&asked.kind)
            && listing.is_clear()
            && rules::shareable(asked.method, asked.headers)
            && let Some(cookies) = cookies
        {
            return self.ask_store(storing, asked, &url, body, cookies).await;
        }
        if asked.kind == RequestKind::Data
            && asked.main_frame
            && let Some(parts) = &self.parts
        {
            let sent = encoding::decoded(asked.url, asked.headers, asked.body);
            let sent = sent.as_deref();
            if parts.asks_next_part(asked.method, &url, sent).await {
                tracing::debug!(url = asked.url, "a list's next part: held");
                if let Some(id) = asked.id {
                    let _ = self
                        .tell
                        .send(PageEvent::RequestHeld { id: id.to_string() });
                }
                return Decision::Hold;
            }
            if let Some(body) = body {
                parts.keep_unread(asked.method, &url, sent, body);
            }
        }
        Decision::Send
    }

    fn given(&self, served: &Served) {
        Counts::add(&self.counts.from_store, 1);
        Counts::add(&self.counts.from_store_bytes, served.body.len() as u64);
    }

    fn body_unread(&self) {
        Counts::add(&self.counts.body_unread, 1);
    }
}

/// The policy of a page whose every request is sent unasked.
#[derive(Debug)]
pub(crate) struct SendsAll;

#[async_trait]
impl RequestPolicy for SendsAll {
    fn asks(&self) -> &[RequestKind] {
        &[]
    }

    /// As its tool named it: asking about no kind, it tells none apart.
    fn kind(&self, named: RequestKind, _: &HeaderMap) -> RequestKind {
        named
    }

    async fn decide(&self, _: Asked<'_>, _: Option<ReadBody>, _: Option<ReadCookies>) -> Decision {
        Decision::Send
    }

    fn given(&self, _: &Served) {}

    fn body_unread(&self) {}
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/requests/mod.rs"]
mod tests;
