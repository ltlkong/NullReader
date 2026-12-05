//! The client's session presenting a browser identity.

use std::sync::Arc;

use async_trait::async_trait;

use super::headers::compose;
use crate::interfaces::ScrapeError;
use crate::interfaces::bundle::BrowserIdentity;
use crate::interfaces::bundle::SessionState;
use crate::interfaces::tool::{HttpRequest, HttpResponse, HttpSession, Requester};

use crate::engine::hints::AskedHints;

pub(super) struct IdentitySession {
    inner: Arc<dyn HttpSession>,
    identity: Arc<BrowserIdentity>,
    asked: Arc<AskedHints>,
}

impl IdentitySession {
    pub(super) fn new(
        inner: Arc<dyn HttpSession>,
        identity: Arc<BrowserIdentity>,
        asked: Arc<AskedHints>,
    ) -> Self {
        Self {
            inner,
            identity,
            asked,
        }
    }
}

#[async_trait]
impl HttpSession for IdentitySession {
    async fn send(&self, mut req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        let requester = req.requester;
        req.client_headers = compose(
            &self.identity,
            requester,
            &req.url,
            &self.asked.for_url(&req.url),
        )?;
        let resp = self.inner.send(req).await?;
        if requester == Requester::Navigation {
            self.asked.observe(&resp.final_url, &resp.headers);
        }
        Ok(resp)
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        self.inner.state()
    }

    fn cookies_for(&self, url: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        self.inner.cookies_for(url)
    }
}
