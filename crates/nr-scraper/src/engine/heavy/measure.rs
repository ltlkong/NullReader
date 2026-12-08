//! Measures the browser's identity once per browser start: its page report
//! ([`BrowserPage::report`]: product, version, platform, high-entropy client
//! hints), the headers of a navigation it makes (order and cookie position),
//! and its connection fingerprint (TLS ClientHello, HTTP/2 preface and
//! HEADERS). Captured sessions are stored with this identity; a new browser
//! generation is measured again.
//!
//! The browser loads two typed-in pages from a local capture endpoint
//! ([`crate::net::capture`]) on the browser-facing interface: the first sets a cookie, the
//! second carries it. Its own context goes direct (no proxy) and alone
//! accepts the self-signed cert ([`BrowserPage::accept_any_certificate`]).
//! The fingerprint comes from the first fresh connection, headers and
//! report from the second (a secure context, needed for client hints).
//!
//! The measurement is made for a step: the first after a browser start,
//! and after a failed one the next that needs the identity. It runs in the
//! background, beside that step, bounded by its deadline alone: it wakes on
//! the page's events and the endpoint's captures, no wait of its own.
//!
//! On failure the browser still serves steps but session capture fails
//! with the reason; the next step that needs the identity retries.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use nr_shared::error::chain;
use nr_shared::model::{Delivers, Loads, Route, ScrapeJob, SiteKeys, TaskId};
use nr_shared::time::Clock;
use tokio::time::Instant;

use super::Browser;
use crate::engine::heavy::BrowserPage;
use crate::engine::requests::SendsAll;
use crate::interfaces::bundle::{BrowserIdentity, BrowserReport, Transport};
use crate::interfaces::{EngineNotes, FetchContext, Traffic};
use crate::net::capture::{Captured, Endpoint, Reply};

const COOKIE: &str = "nr_measure=1";

/// A measurement under way or done: the identity, or why there is none.
pub(super) type Pending = Shared<BoxFuture<'static, Result<Arc<BrowserIdentity>, String>>>;

/// The measurement of the current browser generation.
pub(super) struct Measurements<B: Browser> {
    browser: Arc<B>,
    current: Mutex<Option<(u64, Pending)>>,
}

impl<B: Browser> Measurements<B> {
    pub(super) fn new(browser: Arc<B>) -> Self {
        Self {
            browser,
            current: Mutex::new(None),
        }
    }

    /// The measurement of browser `generation`, started in the background
    /// for the asking step when this is the first ask for it, or when the
    /// last one failed and the step `needs` the identity, bounded by the
    /// step's `deadline`, the time read by its `clock`. Awaiting it waits
    /// for it to end; an error: it failed (logged), or `generation` is no
    /// longer the browser.
    pub(super) fn of(
        &self,
        generation: u64,
        needs: bool,
        deadline: Instant,
        clock: Clock,
    ) -> Pending {
        let mut current = self.current.lock().expect("current lock");
        match &*current {
            Some((measured, pending))
                if *measured == generation
                    && !(needs && pending.peek().is_some_and(std::result::Result::is_err)) =>
            {
                return pending.clone();
            }
            Some((measured, _)) if *measured > generation => {
                return futures::future::ready(Err(format!(
                    "browser generation {generation} was replaced"
                )))
                .boxed()
                .shared();
            }
            _ => {}
        }
        let pending = measure(self.browser.clone(), generation, deadline, clock)
            .boxed()
            .shared();
        tokio::spawn(pending.clone());
        *current = Some((generation, pending.clone()));
        pending
    }
}

async fn measure<B: Browser>(
    browser: Arc<B>,
    generation: u64,
    deadline: Instant,
    clock: Clock,
) -> Result<Arc<BrowserIdentity>, String> {
    let started = Instant::now();
    let measured = tokio::time::timeout_at(deadline, run(&*browser, generation, deadline, clock))
        .await
        .unwrap_or_else(|_| Err("not done by the deadline of the step it was made for".into()));
    let took_ms = started.elapsed().as_millis() as u64;
    match measured {
        Ok(identity) => {
            tracing::info!(
                generation,
                took_ms,
                browser = %identity.describe(),
                ja4_r = %identity.transport.tls.ja4_r,
                headers = identity.headers.len(),
                "browser measured: the sessions it captures carry its identity"
            );
            Ok(Arc::new(identity))
        }
        Err(err) => {
            tracing::warn!(
                generation,
                took_ms,
                error = %err,
                "browser not measured: it serves steps, but captures no session until measured"
            );
            Err(err)
        }
    }
}

/// The measurement page's step: no proxy, nothing replayed or captured,
/// its traffic counted with no limit (nothing of it crosses an exit; the
/// job's own limit is not read), and no market (nothing acts on its page);
/// its deadline and clock the step's it is made for.
fn context(url: &str, deadline: Instant, clock: Clock) -> FetchContext {
    FetchContext {
        job: ScrapeJob {
            task_id: TaskId::nil(),
            step_id: 0,
            delivers: Delivers::Page,
            loads: Loads::Whole,
            url: url.to_string(),
            site: SiteKeys {
                origin: url.to_string(),
                template: None,
            },
            // No market: the measurement is no step of a task or a
            // background job, and nothing acts on its page.
            country: None,
            proxy: None,
            route: Route::New,
            capture_session: false,
            session_keep_ms: None,
            actions: Vec::new(),
            site_actions: None,
            may_ask_outside: false,
            sheets: false,
            deadline_at_ms: 0,
            traffic_left_bytes: 0,
        },
        session: None,
        claimed_at_ms: 0,
        clock,
        files: Vec::new(),
        deadline,
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

async fn run<B: Browser>(
    browser: &B,
    generation: u64,
    deadline: Instant,
    clock: Clock,
) -> Result<BrowserIdentity, String> {
    // Only the requests for this measurement's own paths count.
    let bind = browser.callback_bind();
    let token = clock.new_id().simple().to_string();
    let (first, second) = (format!("/{token}/a"), format!("/{token}/b"));
    // Its place in the browser's room is kept apart from the steps' places (`HeavySizes`).
    let mut page = browser
        .open(
            &context("https://localhost/", deadline, clock),
            Arc::new(SendsAll),
            None,
        )
        .await
        .map_err(|e| format!("open the measurement page: {}", chain(&e)))?;
    if page.generation() != generation {
        return Err("the browser was replaced meanwhile".into());
    }
    let result = async {
        page.accept_any_certificate()
            .await
            .map_err(|e| format!("trust the endpoint: {}", chain(&e)))?;
        let sets_cookie = first.clone();
        let mut endpoint = Endpoint::start_on(bind, move |request| {
            let mut headers = vec![("content-type".to_string(), "text/html".to_string())];
            if request.path() == Some(sets_cookie.as_str()) {
                headers.push(("set-cookie".into(), format!("{COOKIE}; Path=/; Secure")));
            }
            Reply {
                headers,
                body: b"<!doctype html><title>nr</title>".to_vec(),
            }
        })
        .await
        .map_err(|e| format!("capture endpoint: {e}"))?;
        let authority = if bind.is_loopback() {
            format!("localhost:{}", endpoint.port)
        } else {
            SocketAddr::new(bind, endpoint.port).to_string()
        };
        let url = |path: &str| format!("https://{authority}{path}");
        let fresh = visit(&mut page, &mut endpoint, &url(&first), &first, deadline).await?;
        let navigation = visit(&mut page, &mut endpoint, &url(&second), &second, deadline).await?;
        let report = page
            .report()
            .await
            .map_err(|e| format!("the page's report of the browser: {}", chain(&e)))?;
        let (headers, transport) = measured(&fresh, &navigation)?;
        let BrowserReport {
            product,
            version,
            platform,
            navigator_platform,
            client_hints,
        } = report;
        Ok(BrowserIdentity {
            product,
            version,
            platform,
            navigator_platform,
            headers,
            client_hints,
            transport,
        })
    }
    .await;
    page.close().await;
    result
}

/// Navigate to `url` by `deadline` and return the endpoint's capture of it.
async fn visit<P: BrowserPage>(
    page: &mut P,
    endpoint: &mut Endpoint,
    url: &str,
    path: &str,
    deadline: Instant,
) -> Result<Captured, String> {
    // What the page shows is not read: the endpoint's capture of the request is.
    page.goto(url, deadline)
        .await
        .map_err(|e| format!("navigate to the endpoint: {}", chain(&e)))?;
    loop {
        let captured = endpoint
            .next()
            .await
            .ok_or_else(|| "the endpoint stopped".to_string())?;
        if captured.request.path() == Some(path) {
            return Ok(captured);
        }
    }
}

/// The fingerprint of the first, fresh connection; the headers of the
/// second navigation, its cookie's value left out.
fn measured(
    fresh: &Captured,
    navigation: &Captured,
) -> Result<(Vec<(String, String)>, Transport), String> {
    let mut cookie = false;
    let headers: Vec<(String, String)> = navigation
        .request
        .regular()
        .into_iter()
        .map(|(name, value)| {
            if name == "cookie" {
                cookie = value == COOKIE;
                (name, String::new())
            } else {
                (name, value)
            }
        })
        .collect();
    if !cookie {
        return Err("the browser did not send the endpoint's cookie back".into());
    }
    Ok((headers, fresh.transport()))
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/heavy/measure.rs"]
mod tests;
