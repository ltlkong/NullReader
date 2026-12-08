//! What a step's page pauses and how each paused request is answered.

use std::sync::Arc;

use arc_swap::ArcSwap;
use async_trait::async_trait;
use cdp_pilot::{
    CookieReader, FailReason, Interception, Page, Pattern, PauseHandler, Paused, ResourceType,
};

use super::kind::{kind_of, resource_types};
use super::traffic::Served as InBrowser;
use crate::engine::requests::{Asked, Decision, ReadBody, ReadCookies, RequestPolicy, Served};

/// A step's answers to its page's paused requests: the step's policy, and the page's context.
struct Answers {
    /// Swapped whole for each new job on the page.
    policy: ArcSwap<Arc<dyn RequestPolicy>>,
    /// The id of the browser context the page is in.
    context: String,
    /// The page's meter, told of each request given in the browser.
    in_browser: InBrowser,
}

/// Running interceptor; stops when dropped, so it must live as long as the page.
pub(crate) struct Interceptor {
    interception: Interception,
    answers: Arc<Answers>,
}

/// What the page pauses for this policy, each type once; empty when it asks about nothing.
fn patterns(policy: &dyn RequestPolicy) -> Vec<Pattern> {
    let mut types: Vec<ResourceType> = Vec::new();
    for kind in policy.asks().iter().flat_map(|kind| resource_types(*kind)) {
        if !types.contains(kind) {
            types.push(*kind);
        }
    }
    types.into_iter().map(Pattern::of).collect()
}

impl Interceptor {
    /// The page's requests answered by `policy`, the page being in the browser context whose id is
    /// `context`, each given in the browser told to the page's meter (`in_browser`).
    pub(crate) async fn start(
        page: &Page,
        policy: Arc<dyn RequestPolicy>,
        context: String,
        in_browser: InBrowser,
    ) -> cdp_pilot::Result<Self> {
        let answers = Arc::new(Answers {
            policy: ArcSwap::from_pointee(policy.clone()),
            context,
            in_browser,
        });
        let interception = page.intercept(answers.clone()).await?;
        let mut interceptor = Self {
            interception,
            answers,
        };
        interceptor.reset(policy).await?;
        Ok(interceptor)
    }

    /// Start a new job on the same page.
    pub(crate) async fn reset(&mut self, policy: Arc<dyn RequestPolicy>) -> cdp_pilot::Result<()> {
        let wanted = patterns(policy.as_ref());
        self.answers.policy.store(Arc::new(policy));
        self.interception.pause(&wanted).await
    }
}

/// How the cookies the browser sends with `url` are read.
fn cookies(reader: CookieReader, url: String) -> ReadCookies {
    Box::new(move || {
        let (reader, url) = (reader.clone(), url.clone());
        Box::pin(async move {
            reader
                .cookies_for(&url)
                .await
                .inspect_err(|err| tracing::debug!(error = %nr_shared::error::chain(err), "cookies not read"))
                .ok()
        })
    })
}

/// The headers a request given `served` is fulfilled with.
fn fulfilment(served: &Served) -> Vec<(&str, &[u8])> {
    served
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_bytes()))
        .collect()
}

/// Fulfil `request` with what was `served`, `200`, told to `policy` as given.
async fn serve(
    policy: &dyn RequestPolicy,
    mut request: Paused,
    served: Served,
) -> cdp_pilot::Result<()> {
    let fulfilled = request
        .fulfil(200, &fulfilment(&served), &served.body)
        .await;
    match fulfilled {
        Ok(()) => {
            policy.given(&served);
            Ok(())
        }
        Err(err) => {
            tracing::warn!(url = request.url(), error = %nr_shared::error::chain(&err), "the browser refused what the store gives: failed");
            request.fail(FailReason::Failed).await
        }
    }
}

/// An answer to the request for `url` the browser did not take, said with why.
fn told(url: &str, answer: cdp_pilot::Result<()>) {
    if let Err(err) = answer {
        tracing::warn!(url, error = %nr_shared::error::chain(&err), "the browser did not take a paused request's answer");
    }
}

#[async_trait]
impl PauseHandler for Answers {
    async fn paused(&self, request: Paused) {
        let policy: Arc<dyn RequestPolicy> = Arc::clone(&**self.policy.load());
        let url = request.url().to_owned();
        let headers = request.request_headers();
        let kind = policy.kind(kind_of(request.kind()), &headers);
        if !policy.asks().contains(&kind) {
            told(&url, request.proceed().await);
            return;
        }
        let body: Option<ReadBody> = request.reply_body().map(|reply| -> ReadBody {
            Box::new(move || {
                let reply = reply.clone();
                Box::pin(async move {
                    reply
                        .read()
                        .await
                        .map_err(|err| nr_shared::error::chain(&err).to_string())
                })
            })
        });
        let read_cookies = cookies(request.cookies(), request.url().to_string());
        let sent = match request.request_body().await {
            Ok(sent) => sent,
            Err(err) => {
                // Nothing can be decided of it without what it carries.
                tracing::warn!(url = %url, error = %nr_shared::error::chain(&err), "the body a paused request carries was not read: failed");
                policy.body_unread();
                told(&url, request.fail(FailReason::Failed).await);
                return;
            }
        };
        let asked = Asked {
            id: request.network_id(),
            method: request.method(),
            url: request.url(),
            kind,
            main_frame: request.in_main_frame(),
            headers: &headers,
            body: sent.as_deref(),
            context: &self.context,
        };
        let answered = match policy.decide(asked, body, Some(read_cookies)).await {
            Decision::Hold(held) => {
                // Waited for apart, holding up no other request and keeping neither the page's
                // answers nor its policy, whose end holds it for good.
                tokio::spawn(async move {
                    if held.released().await {
                        told(&url, request.proceed().await);
                    } else {
                        request.hold();
                    }
                });
                return;
            }
            Decision::Refuse(_) => request.fail(FailReason::BlockedByClient).await,
            Decision::Serve(served) => {
                if let Some(id) = request.network_id() {
                    self.in_browser.tell(id);
                } else {
                    tracing::warn!(
                        url,
                        "a request given in the browser has no network id: what the page is given of it is counted"
                    );
                }
                serve(&*policy, request, served).await
            }
            Decision::Send => request.proceed().await,
        };
        told(&url, answered);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/intercept.rs"]
mod tests;
