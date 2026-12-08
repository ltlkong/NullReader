//! The way to a style sheet a light page never rendered links to (delivered as sent), which nothing
//! else loaded: fetched as the page would send it, through the step's session (its identity,
//! cookies and exit), asked of the page's request policy as a renderer's style sheet is (the block
//! lists, the interception and the resource store apply), its traffic the step's.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use http::header::{ACCEPT, REFERER};
use http::{HeaderMap, HeaderValue, Method};
use nr_shared::error::chain;
use nr_shared::site::{origin_of, same_site};
use tokio::sync::mpsc;
use url::Url;

use super::{SheetSource, within};
use crate::engine::live::PageEvent;
use crate::engine::requests::{
    Asked, Decision, PagePolicy, ReadCookies, Refused, RequestPolicy, reply_body,
};
use crate::interfaces::tool::{ClientHeaders, HttpRequest, HttpSession, Requester};
use crate::judge::{Ended, Listing, RequestKind};

/// What a style sheet's request is told as: what a browser sends for one.
const ACCEPT_STYLE: &str = "text/css,*/*;q=0.1";

/// The style sheets of a light page never rendered, fetched for it at one address.
pub(crate) struct Fetching {
    session: Arc<dyn HttpSession>,
    policy: Arc<PagePolicy>,
    /// The context the session is, as the page's requests are asked by.
    context: String,
    /// The page's address, which the requests are sent from.
    page: Url,
    /// What the policy is told of the requests sent, as a page's events.
    tell: mpsc::UnboundedSender<PageEvent>,
    told: tokio::task::JoinHandle<()>,
    ids: AtomicU64,
}

impl Fetching {
    /// The sheets of the page at `page` sent through `session` and asked of `policy`, in the
    /// context `context`.
    pub(crate) fn new(
        session: Arc<dyn HttpSession>,
        policy: Arc<PagePolicy>,
        context: String,
        page: Url,
    ) -> Self {
        let (tell, told) = mpsc::unbounded_channel();
        // The policy counts and keeps what the requests bring as it hears them end.
        let mut told = told;
        let events = policy.events(futures::stream::poll_fn(move |cx| told.poll_recv(cx)).boxed());
        let told = tokio::spawn(events.for_each(|_| std::future::ready(())));
        Self {
            session,
            policy,
            context,
            page,
            tell,
            told,
            ids: AtomicU64::new(0),
        }
    }

    /// Done: the policy has heard every request sent, and the step is noted what became of the
    /// page's requests.
    pub(crate) async fn done(self) -> nr_shared::model::PageRequests {
        drop(self.tell);
        let _ = self.told.await;
        self.policy.requests()
    }

    /// The headers a browser sends a style sheet's request at `url` with, from the page.
    fn headers(&self, url: &Url) -> HeaderMap {
        let same_origin = origin_of(url) == origin_of(&self.page);
        let site = if same_origin {
            "same-origin"
        } else if same_site(url, &self.page) {
            "same-site"
        } else {
            "cross-site"
        };
        // The referrer a browser sends by default: the whole address to its own origin, else the
        // origin alone.
        let referer = if same_origin {
            let mut page = self.page.clone();
            page.set_fragment(None);
            page.to_string()
        } else {
            format!("{}/", origin_of(&self.page))
        };
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static(ACCEPT_STYLE));
        if let Ok(referer) = HeaderValue::from_str(&referer) {
            headers.insert(REFERER, referer);
        }
        headers.insert("sec-fetch-site", HeaderValue::from_static(site));
        headers.insert("sec-fetch-mode", HeaderValue::from_static("no-cors"));
        headers.insert("sec-fetch-dest", HeaderValue::from_static("style"));
        headers
    }

    /// Tell the policy request `id` to `url` was sent.
    fn sent(&self, id: &str, url: &Url, headers: &HeaderMap) {
        let _ = self.tell.send(PageEvent::RequestSent {
            id: id.to_string(),
            url: url.to_string(),
            kind: RequestKind::Style,
            headers: headers.clone(),
            document: Some(self.page.to_string()),
            listing: Listing::Clear,
        });
    }

    /// Tell the policy request `id` ended so.
    fn ended(&self, id: &str, ended: Ended) {
        let _ = self.tell.send(PageEvent::RequestEnded {
            id: id.to_string(),
            ended,
        });
    }

    /// The sheet at `url` fetched, at most `most` bytes.
    async fn fetch(&self, url: &Url, most: usize) -> Result<Bytes, String> {
        let id = format!("sheet-{}", self.ids.fetch_add(1, Ordering::Relaxed));
        let headers = self.headers(url);
        let asked = Asked {
            id: Some(&id),
            method: Method::GET.as_str(),
            url: url.as_str(),
            kind: RequestKind::Style,
            main_frame: true,
            headers: &headers,
            body: None,
            context: &self.context,
        };
        let reply = Arc::new(OnceLock::new());
        match self
            .policy
            .decide(asked, Some(reply_body(&reply)), Some(self.cookies(url)))
            .await
        {
            Decision::Send => {}
            Decision::Serve(served) => {
                self.policy.given(&served);
                self.sent(&id, url, &headers);
                let body = served.body.clone();
                self.ended(
                    &id,
                    Ended {
                        headers: served.headers,
                        body: Some(served.body),
                        ..Ended::answered(200)
                    },
                );
                return within(body, most);
            }
            Decision::Refuse(refused) => return Err(refusal(refused).to_string()),
            Decision::Hold(_) => return Err("held by the page's request policy".to_string()),
        }
        self.sent(&id, url, &headers);
        let request = HttpRequest {
            method: Method::GET,
            url: url.to_string(),
            headers: headers.clone(),
            client_headers: ClientHeaders::default(),
            body: None,
            cookies: Vec::new(),
            requester: Requester::Page,
            kept_only: false,
        };
        let got = async {
            let resp = self
                .session
                .send(request)
                .await
                .map_err(|e| format!("its request failed: {}", chain(&e)))?;
            let mut body = BytesMut::new();
            let mut stream = resp.body;
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| format!("its body broke: {}", chain(&e)))?;
                if body.len() + chunk.len() > most {
                    return Err(format!("larger than the {most} bytes a step reads"));
                }
                body.extend_from_slice(&chunk);
            }
            Ok((resp.status, resp.headers, resp.final_url, body.freeze()))
        }
        .await;
        match got {
            Ok((status, headers, from, body)) => {
                let _ = reply.set(body.clone());
                self.ended(
                    &id,
                    Ended {
                        headers,
                        from: Some(from),
                        body: Some(body.clone()),
                        ..Ended::answered(status)
                    },
                );
                if (200..300).contains(&status) {
                    Ok(body)
                } else {
                    Err(format!("answered {status}"))
                }
            }
            Err(why) => {
                self.ended(&id, Ended::failed(false));
                Err(why)
            }
        }
    }

    /// What reads the cookies a request to `url` goes with: the session's.
    fn cookies(&self, url: &Url) -> ReadCookies {
        let (session, address) = (self.session.clone(), url.to_string());
        Box::new(move || {
            let cookies = session.cookies_for(&address).ok();
            Box::pin(std::future::ready(cookies))
        })
    }
}

#[async_trait]
impl SheetSource for Fetching {
    async fn get(&self, url: &Url, most: usize) -> Result<Bytes, String> {
        self.fetch(url, most).await
    }
}

/// What a refusal is, said of a sheet left out.
fn refusal(refused: Refused) -> &'static str {
    match refused {
        Refused::Unread => "refused: of a kind the step leaves unread",
        Refused::Blocked => "refused: blocked by the interception",
        Refused::Media => "refused: named as media by the interception",
        Refused::Vendor => "refused: an anti-bot vendor's",
        Refused::OtherSite => "refused: another site's",
        Refused::Unparsable => "refused: its address does not parse",
    }
}
