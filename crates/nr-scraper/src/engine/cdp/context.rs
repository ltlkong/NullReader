use cdp_pilot::{Context, ContextOptions, Link};

use crate::net::forward::{BrowserProxy, Forwarded};

/// One isolated browser context (its own cookies, storage, cache and proxy).
pub(crate) struct ContextGuard {
    link: Link,
    context: Option<Context>,
    forwarded: Option<Forwarded>,
    /// A heavy browser's context's own id (a UUID v7).
    id: Option<String>,
}

/// A heavy browser's context behind `proxy_server` (`scheme://host:port`), or direct.
pub(super) fn options(proxy_server: Option<String>) -> ContextOptions {
    ContextOptions {
        // Also gone if our connection drops before we dispose it.
        dispose_on_detach: Some(true),
        // The browser sends loopback addresses around any proxy by default.
        proxy_bypass_list: proxy_server.is_some().then(|| "<-loopback>".to_string()),
        proxy_server,
    }
}

impl ContextGuard {
    /// A heavy browser's context, going out through `proxy` (a local forwarder,
    /// [`crate::net::forward`]) or direct.
    pub(crate) async fn browser(
        link: Link,
        proxy: Option<BrowserProxy>,
    ) -> cdp_pilot::Result<Self> {
        let (server, forwarded) = match proxy {
            Some(BrowserProxy { server, forwarded }) => (Some(server), forwarded),
            None => (None, None),
        };
        let context = link.browser().new_context(options(server)).await?;
        Ok(Self {
            link,
            context: Some(context),
            forwarded,
            id: Some(uuid::Uuid::now_v7().to_string()),
        })
    }

    /// A renderer's context, which keeps its cookies and storage to itself and sends its every
    /// request to `proxy`.
    pub(crate) async fn render(link: Link, proxy: &str) -> cdp_pilot::Result<Self> {
        let context = link
            .browser()
            .new_context(ContextOptions {
                proxy_server: Some(proxy.to_string()),
                ..ContextOptions::default()
            })
            .await?;
        Ok(Self {
            link,
            context: Some(context),
            forwarded: None,
            id: None,
        })
    }

    pub(crate) fn context(&self) -> &Context {
        self.context
            .as_ref()
            .expect("a guard has its context until it is disposed")
    }

    /// A heavy browser's context's id; none for a renderer's.
    pub(crate) fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub(crate) fn link(&self) -> &Link {
        &self.link
    }

    /// The forwarder the context's proxy is, if it goes out through one.
    pub(crate) fn forwarded(&self) -> Option<&Forwarded> {
        self.forwarded.as_ref()
    }

    /// Dispose the context and release its forwarder.
    pub(crate) async fn dispose(mut self) -> cdp_pilot::Result<()> {
        let disposed = match self.context.take() {
            Some(context) => context.dispose().await,
            None => Ok(()),
        };
        self.forwarded.take();
        disposed
    }
}

impl Drop for ContextGuard {
    fn drop(&mut self) {
        if let Some(context) = self.context.take() {
            let forwarded = self.forwarded.take();
            match tokio::runtime::Handle::try_current() {
                Ok(rt) => {
                    rt.spawn(async move {
                        if let Err(err) = context.dispose().await {
                            tracing::warn!(error = %nr_shared::error::chain(&err), "a dropped browser context was not disposed");
                        }
                        drop(forwarded);
                    });
                }
                // Every context is made and dropped on the engine's runtime.
                Err(err) => tracing::error!(
                    error = %nr_shared::error::chain(&err),
                    "BUG: a browser context was dropped where no runtime runs: it is not disposed"
                ),
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/context.rs"]
mod tests;
