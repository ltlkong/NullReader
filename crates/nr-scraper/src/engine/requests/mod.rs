//! The engines' one request policy.

mod encoding;
mod policy;
pub(crate) mod resources;

pub(crate) use self::policy::{
    Asked, Decision, GivenFrom, Held, ReadBody, ReadCookies, Refused, RequestPolicy, Served,
    context_id, reply_body,
};

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::judge::seed::Prefetch;
use crate::judge::{Interception, Judge, ListParts, Listing, PageScripts};
use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use futures::future::BoxFuture;
use http::HeaderMap;
use http::header::{ORIGIN, REFERER};
use nr_shared::model::PageRequests;
use nr_shared::resources::entry_key;
use strum::VariantArray;
use tokio::sync::{mpsc, watch};
use url::Url;

use self::resources::{Answer, ResourceStore, cache, rules};
use crate::engine::live::{PageEvent, PageEvents};
use crate::engine::sheets::{Loaded, LoadedSheets};
use crate::interfaces::helpers::AbortOnDrop;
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
    /// Refused by the policy, for any reason: a browser told them sent, then failed them.
    refused: AtomicU64,
    /// Blocked, or failed as media.
    blocked: AtomicU64,
    /// An anti-bot vendor's requests not sent.
    vendor_requests: AtomicU64,
    /// Another site's requests not sent, on a page that sends only its own site's.
    other_site: AtomicU64,
    /// An anti-bot vendor's scripts not given to the page.
    vendor_scripts: AtomicU64,
    /// Given from the resource store, and their bytes.
    from_store: AtomicU64,
    from_store_bytes: AtomicU64,
    /// Style sheets given again from what their document's load of each brought, and their bytes.
    from_memory: AtomicU64,
    from_memory_bytes: AtomicU64,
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
    /// What the page's main frame's data requests were served, each with the act it was sent in.
    parts: Arc<ListParts>,
    /// The most of a data request's body read for the values it carries, decoded: as many bytes as
    /// the judge's bound on a document's markup ([`crate::judge::Limits::inspect_max_bytes`]), all
    /// of them counted, since a data request's body has no scripts or style sheets.
    read_most: usize,
    /// The page's acts, by number: 0 while it loads, each act of the request's own actions the
    /// next ([`crate::actions::Acts`]). Gone with the policy, when the requests it holds are held
    /// for good.
    acts: watch::Sender<u64>,
    unread: Vec<RequestKind>,
    /// Send nothing to another site than the document asking for it (a sister site by brand and
    /// a shared hosting domain's host counted as its own), but an anti-bot vendor's request: a page that loads the least.
    own_site_only: bool,
    asks: Vec<RequestKind>,
    /// What the policy tells of the page: an act begun, a request held or let go, what a request
    /// refused left standing on it.
    tell: mpsc::UnboundedSender<PageEvent>,
    /// What it tells, among the page's events (taken once).
    telling: Mutex<Option<mpsc::UnboundedReceiver<PageEvent>>>,
    /// The resource store it asks and offers to.
    storing: Storing,
    /// The requests sent for the store to keep what they bring.
    records: Mutex<Records>,
    counts: Counts,
    /// The hosts of another site's requests not sent (counted `other_site`), each once.
    other_site_hosts: Mutex<BTreeSet<String>>,
    /// What the page's current document's requests for style sheets came to: read for its parses,
    /// and given again ([`PagePolicy::loaded_again`]).
    sheets: Mutex<LoadedSheets>,
}

impl std::fmt::Debug for PagePolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PagePolicy")
            .field("tool", &self.tool)
            .field("interception", &self.interception)
            .field("prefetch", &self.prefetch)
            .field("page", &self.page)
            .field("parts", &self.parts)
            .field("read_most", &self.read_most)
            .field("acts", &self.acts)
            .field("unread", &self.unread)
            .field("own_site_only", &self.own_site_only)
            .field("asks", &self.asks)
            .field("tell", &self.tell)
            .field("telling", &self.telling)
            .field("counts", &self.counts)
            .field("other_site_hosts", &self.other_site_hosts)
            .finish_non_exhaustive()
    }
}

impl PagePolicy {
    fn new(
        tool: Tool,
        judge: &Judge,
        url: &str,
        unread: Vec<RequestKind>,
        store: Arc<ResourceStore>,
    ) -> Self {
        let interception = judge.interception();
        let storing = Storing {
            store,
            kinds: match tool {
                Tool::Relay => &RELAY_STORED,
                Tool::Browser => &BROWSER_STORED,
            },
        };
        let asks = RequestKind::VARIANTS
            .iter()
            .copied()
            .filter(|kind| {
                // A main frame's document is always sent: only a frame's is asked about.
                let may = interception.may_name(*kind, false);
                unread.contains(kind)
                    || *kind == RequestKind::Data
                    || may.media
                    || (may.rule && BLOCKABLE.contains(kind))
                    || storing.kinds.contains(kind)
            })
            .collect();
        let (tell, telling) = mpsc::unbounded_channel();
        Self {
            tool,
            interception,
            prefetch: judge.set().activity().prefetch.clone(),
            page: Mutex::new(Url::parse(url).ok()),
            parts: Arc::new(judge.list_parts()),
            read_most: judge.limits().inspect_max_bytes,
            acts: watch::Sender::new(0),
            unread,
            own_site_only: false,
            asks,
            tell,
            telling: Mutex::new(Some(telling)),
            storing,
            records: Mutex::new(Records::default()),
            counts: Counts::default(),
            other_site_hosts: Mutex::new(BTreeSet::new()),
            sheets: Mutex::new(LoadedSheets::default()),
        }
    }

    /// The policy of a renderer's page behind the relay, for a step at `url`, asking and offering
    /// to `store`.
    pub(crate) fn relay(judge: &Judge, url: &str, store: Arc<ResourceStore>) -> Self {
        Self::new(Tool::Relay, judge, url, RENDERER_UNREAD.to_vec(), store)
    }

    /// The policy of a browser's page for a step at `url`, leaving out what is `unread`, sending
    /// only its own site's and its anti-bot vendors' requests when `own_site_only`
    /// ([`crate::engine::drive::Load`]), asking and offering to `store`. The page's `scripts`
    /// are what it learned of the scripts it loaded in its earlier steps, kept for its whole life.
    pub(crate) fn browser(
        judge: &Judge,
        url: &str,
        unread: Vec<RequestKind>,
        own_site_only: bool,
        store: Arc<ResourceStore>,
        scripts: Arc<PageScripts>,
    ) -> Self {
        let mut policy = Self::new(Tool::Browser, judge, url, unread, store);
        policy.interception = policy.interception.of_page(scripts);
        if own_site_only {
            // A request of any kind may go to another site: the page asks about every kind.
            policy.own_site_only = true;
            policy.asks = RequestKind::VARIANTS.to_vec();
        }
        policy
    }

    fn records(&self) -> std::sync::MutexGuard<'_, Records> {
        self.records.lock().expect("records lock")
    }

    /// What the interception makes of a request to `url` of `kind` (of the main frame:
    /// `main_frame`) with `headers`, and the document it is asked by.
    async fn listing(
        &self,
        url: &Url,
        headers: &HeaderMap,
        kind: RequestKind,
        main_frame: bool,
    ) -> (Listing, Option<Url>) {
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
        (
            self.interception
                .of(url, from.as_ref(), kind, main_frame)
                .await,
            from,
        )
    }

    /// The page's `events` with what the policy tells among them, ending as they end, each request
    /// sent told as what it is ([`RequestPolicy::kind`]) and whether the interception names it
    /// ([`PagePolicy::listing`]).
    ///
    /// The policy hears them as the tool tells them, in a task of its own, whatever the page's
    /// driver is doing meanwhile (2026-12-08: logic fix): a request's end is acted on (a script's
    /// text read, what the store keeps) before the page can commit another document, whose commit
    /// takes the bodies of the one it left. The task ends with the tool's events, or once no one
    /// reads what it heard.
    pub(crate) fn events(self: &Arc<Self>, events: PageEvents) -> PageEvents {
        let mut heard = self.heard(events);
        let (hand_on, mut handed) = mpsc::unbounded_channel();
        let hearing = AbortOnDrop(tokio::spawn(async move {
            while let Some(event) = heard.next().await {
                if hand_on.send(event).is_err() {
                    return;
                }
            }
        }));
        let page = futures::stream::poll_fn(move |cx| {
            let _hearing = &hearing;
            handed.poll_recv(cx)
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

    /// The page's `events` as the policy hears them ([`PagePolicy::events`]).
    fn heard(self: &Arc<Self>, events: PageEvents) -> PageEvents {
        let policy = self.clone();
        let telling = self.clone();
        let recording = self.clone();
        events
            .then(move |mut event| {
                let telling = telling.clone();
                async move {
                    match &mut event {
                        PageEvent::RequestSent {
                            url,
                            kind,
                            headers,
                            listing,
                            ..
                        } => {
                            *kind = telling.kind(*kind, headers);
                            // A main frame's document is always sent, never named: the tool tells
                            // no frame, and a document is asked as a frame's.
                            *listing = match Url::parse(url) {
                                Ok(url) => telling.listing(&url, headers, *kind, false).await.0,
                                Err(_) => Listing::Clear,
                            };
                        }
                        PageEvent::Committed { url, .. } => {
                            *telling.page.lock().unwrap_or_else(PoisonError::into_inner) =
                                Url::parse(url).ok();
                        }
                        _ => {}
                    }
                    event
                }
            })
            .inspect(move |event| {
                recording
                    .sheets
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .event(event);
            })
            .inspect(move |event| match event {
                PageEvent::Committed { .. } => policy.parts.document(),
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
                    let script = policy.interception.script_ended(id, ended.status.is_none());
                    if record.is_some() || script.is_some() {
                        let (policy, ended) = (policy.clone(), ended.clone());
                        tokio::spawn(async move { policy.ended(record, script, ended).await });
                    }
                }
                _ => {}
            })
            .boxed()
    }

    /// Whether a script whose text so far is `body` (the whole of it, or what came of it yet) is
    /// kept from a renderer's page: an anti-bot vendor's, by what it says of itself, whatever
    /// address the site served it from. Counted once it is.
    pub(crate) fn keeps_out(&self, kind: RequestKind, body: &[u8]) -> bool {
        let out = self.tool == Tool::Relay
            && kind == RequestKind::Script
            && self.interception.is_vendor_script(body);
        if out {
            Counts::add(&self.counts.vendor_scripts, 1);
        }
        out
    }

    /// What the page's current document's requests for style sheets came to, by their addresses.
    pub(crate) fn loaded_sheets(&self) -> HashMap<String, Loaded> {
        self.sheets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .loaded()
    }

    /// `asked` given again as the page's current document's load of the same style sheet brought
    /// it, when it brought the body in hand (the relay's), as a browser's memory cache gives a
    /// document what it loaded, whatever its cache headers: a renderer may ask for an address once
    /// more, for every shadow root that links it; `interception.md` says which. The same body and
    /// headers, but the cookies it set.
    fn loaded_again(&self, asked: &Asked<'_>) -> Option<Served> {
        if asked.kind != RequestKind::Style || asked.method != http::Method::GET.as_str() {
            return None;
        }
        let sheets = self.sheets.lock().unwrap_or_else(PoisonError::into_inner);
        let (headers, body) = sheets.body(asked.url)?;
        Some(Served {
            headers: cache::stored_headers(headers),
            body: body.clone(),
            from: GivenFrom::Memory,
        })
    }

    /// What became of the page's requests so far.
    pub(crate) fn requests(&self) -> PageRequests {
        let counts = &self.counts;
        let blocked = Counts::read(&counts.blocked);
        let body_unread = Counts::read(&counts.body_unread);
        let other_site = Counts::read(&counts.other_site);
        let from_store = Counts::read(&counts.from_store);
        let from_memory = Counts::read(&counts.from_memory);
        let told = Counts::read(&counts.told)
            .saturating_sub(Counts::read(&counts.redirected))
            .saturating_sub(from_store)
            .saturating_sub(from_memory);
        PageRequests {
            // A browser tells a request it paused as sent, then fails what was refused or whose
            // body was not read; the relay tells only what it sends.
            sent: match self.tool {
                Tool::Browser => told
                    .saturating_sub(Counts::read(&counts.refused))
                    .saturating_sub(body_unread),
                Tool::Relay => told,
            },
            blocked,
            vendor_requests: Counts::read(&counts.vendor_requests),
            other_site,
            other_site_hosts: self
                .other_site_hosts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .cloned()
                .collect(),
            vendor_scripts: Counts::read(&counts.vendor_scripts),
            from_store,
            from_store_bytes: Counts::read(&counts.from_store_bytes),
            from_memory,
            from_memory_bytes: Counts::read(&counts.from_memory_bytes),
            offered: Counts::read(&counts.offered),
            body_unread,
        }
    }

    /// The interception refused the request `asked` to `url`, asked for by the document at `from`.
    fn refused(&self, url: &Url, from: Option<&Url>, asked: &Asked<'_>) {
        Counts::add(&self.counts.blocked, 1);
        for selector in self
            .interception
            .leaves(url, from, asked.kind, asked.main_frame)
        {
            let _ = self.tell.send(PageEvent::LeftBehind { selector });
        }
    }

    /// `asked`, which the store may give and keep: given from it, or sent.
    async fn ask_store(
        &self,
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
        let answer = self
            .storing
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
                let body = self.sends(&asked, url, body);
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
            Answer::Send => {
                drop(self.sends(&asked, url, body));
                Decision::Send
            }
        }
    }

    /// `asked` to `url` is sent, its reply's body read by `body`: a browser's script is told by its
    /// text as its load ends, a request to its place a vendor's when it is
    /// ([`Interception::loads_script`]); a reader of the same body is given back. A renderer never
    /// runs a vendor's script: one its address says is refused, any other kept out by its text
    /// ([`PagePolicy::keeps_out`]).
    fn sends(&self, asked: &Asked<'_>, url: &Url, body: Option<ReadBody>) -> Option<ReadBody> {
        match (body, asked.id) {
            (Some(read), Some(id))
                if asked.kind == RequestKind::Script && self.tool == Tool::Browser =>
            {
                Some(self.interception.loads_script(id, url, read))
            }
            (body, _) => body,
        }
    }

    /// What a request sent brought, as it `ended`: a browser's script told by its text (`script`,
    /// [`Interception::script_ended`]), and what the store keeps offered it (`record`), the body
    /// read once for both.
    async fn ended(
        &self,
        record: Option<Record>,
        script: Option<BoxFuture<'static, Option<Bytes>>>,
        ended: Ended,
    ) {
        let read = match script {
            Some(script) => script.await,
            None => None,
        };
        if let Some(record) = record {
            self.keep(record, ended, read).await;
        }
    }

    /// Offer the store what the request of `record` brought, as it `ended` (its body `read`
    /// already, when it was), when its rules keep it.
    async fn keep(&self, record: Record, ended: Ended, read: Option<Bytes>) {
        let storing = &self.storing;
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
        let body = match (ended.body.or(read), &record.body) {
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

impl PagePolicy {
    /// `asked` to `url`, which carried `sent` (decoded), held in the act `act`: once an act lets it
    /// go, kept as a data request sent in that act, its reply read by `body`, and told let go.
    fn held(
        &self,
        asked: Asked<'_>,
        url: Url,
        sent: Option<Vec<u8>>,
        body: Option<ReadBody>,
        act: u64,
    ) -> Held {
        let parts = self.parts.clone();
        let tell = self.tell.clone();
        let method = asked.method.to_string();
        let id = asked.id.map(str::to_string);
        Held::new(
            self.acts.subscribe(),
            act,
            Box::new(move |act| {
                tracing::debug!(url = %url, act, "a list's next part: let go by an act");
                if let Some(body) = body {
                    parts.keep(&method, &url, sent.as_deref(), body, act);
                }
                if let Some(id) = id {
                    let _ = tell.send(PageEvent::RequestReleased { id });
                }
            }),
        )
    }
}

/// Each act of the request's own actions begins the page's next, told among its events.
impl crate::actions::Acts for PagePolicy {
    fn begin(&self) {
        self.acts.send_modify(|act| *act += 1);
        let _ = self.tell.send(PageEvent::Acted);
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
        let decision = self.decision(asked, body, cookies).await;
        if matches!(decision, Decision::Refuse(_)) {
            Counts::add(&self.counts.refused, 1);
        }
        decision
    }

    fn given(&self, served: &Served) {
        let (given, bytes) = match served.from {
            GivenFrom::Store => (&self.counts.from_store, &self.counts.from_store_bytes),
            GivenFrom::Memory => (&self.counts.from_memory, &self.counts.from_memory_bytes),
        };
        Counts::add(given, 1);
        Counts::add(bytes, served.body.len() as u64);
    }

    fn body_unread(&self) {
        Counts::add(&self.counts.body_unread, 1);
    }
}

impl PagePolicy {
    /// What to do with `asked` ([`RequestPolicy::decide`]).
    async fn decision(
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
        let (listing, from) = self
            .listing(&url, asked.headers, asked.kind, asked.main_frame)
            .await;
        let from = from.as_ref();
        if listing == Listing::AntiBot {
            if self.tool == Tool::Browser {
                return Decision::Send;
            }
            tracing::debug!(url = asked.url, "an anti-bot vendor's request: not sent");
            Counts::add(&self.counts.vendor_requests, 1);
            return Decision::Refuse(Refused::Vendor);
        }
        if self.own_site_only && self.interception.is_another_site(&url, from) {
            tracing::debug!(url = asked.url, kind = ?asked.kind, "another site's: not sent");
            Counts::add(&self.counts.other_site, 1);
            if let Some(host) = url.host_str() {
                let mut hosts = self
                    .other_site_hosts
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !hosts.contains(host) {
                    hosts.insert(host.to_string());
                }
            }
            return Decision::Refuse(Refused::OtherSite);
        }
        if listing == Listing::Media {
            tracing::debug!(url = asked.url, kind = ?asked.kind, "brings media: not sent");
            self.refused(&url, from, &asked);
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
            self.refused(&url, from, &asked);
            return Decision::Refuse(Refused::Blocked);
        }
        if let Some(served) = self.loaded_again(&asked) {
            tracing::debug!(
                url = asked.url,
                "a style sheet the document loaded: given again"
            );
            return Decision::Serve(served);
        }
        if self.storing.kinds.contains(&asked.kind)
            && listing.is_clear()
            && rules::shareable(asked.method, asked.headers)
            && let Some(cookies) = cookies
        {
            return self.ask_store(asked, &url, body, cookies).await;
        }
        let body = self.sends(&asked, &url, body);
        if asked.kind == RequestKind::Data && asked.main_frame {
            let sent = encoding::decoded(asked.url, asked.headers, asked.body, self.read_most);
            let gave = self
                .parts
                .next_part(asked.method, &url, sent.as_deref())
                .await;
            let act = *self.acts.borrow();
            // A list's next part whose cursor came of a request sent in this act: the page asks on
            // by itself, and it waits for the next act.
            if gave == Some(act) {
                tracing::debug!(
                    url = asked.url,
                    act,
                    "a list's next part: held until an act"
                );
                if let Some(id) = asked.id {
                    let _ = self
                        .tell
                        .send(PageEvent::RequestHeld { id: id.to_string() });
                }
                return Decision::Hold(self.held(
                    asked,
                    url,
                    sent.map(std::borrow::Cow::into_owned),
                    body,
                    act,
                ));
            }
            if let Some(body) = body {
                self.parts
                    .keep(asked.method, &url, sent.as_deref(), body, act);
            }
        }
        Decision::Send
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
