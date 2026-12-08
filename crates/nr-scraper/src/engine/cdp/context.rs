use cdp_pilot::{Context, ContextId, ContextOptions, Link};
use nr_shared::error::chain;
use nr_shared::machine::Place;
use nr_shared::time::Clock;
use tokio::task::JoinHandle;

use crate::net::forward::{BrowserProxy, Forwarded};

/// What a context takes of its tool's room while it is there: a renderer's tab, a browser's place
/// among its open pages. It is given back (dropped) only once the context is gone: by the end of
/// the context's make, when the tool did not make it, or of its disposal, whichever way the
/// context's page ended (closed, dropped, its close cut short).
pub(crate) trait Room: Send + Sync + 'static {
    /// The tool, reached through `link`, did not make the context: `err`.
    fn unmade(&mut self, _link: &Link, _err: &cdp_pilot::Error) {}

    /// The tool, reached through `link`, did not dispose the context, `context` in it: `err`.
    fn undisposed(&mut self, _link: &Link, _context: ContextId, _err: &cdp_pilot::Error) {}
}

/// A browser's place among its open pages: given back once its page's context is gone, whatever
/// came of its make or its disposal.
impl Room for Place {}

/// One isolated browser context (its own cookies, storage, cache and proxy), and what it takes of
/// its tool's room ([`Room`]).
pub(crate) struct ContextGuard {
    link: Link,
    context: Option<Context>,
    forwarded: Option<Forwarded>,
    /// A heavy browser's context's own id ([`crate::engine::requests::context_id`]).
    id: Option<String>,
    /// What the context takes of its tool's room, given back by its disposal.
    room: Option<Box<dyn Room>>,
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
    /// [`crate::net::forward`]) or direct, its id made by the step's `clock`, its page holding
    /// `place` among the browser's open pages (none for the page that measures the browser).
    pub(crate) async fn browser(
        link: Link,
        proxy: Option<BrowserProxy>,
        clock: &Clock,
        place: Option<Place>,
    ) -> cdp_pilot::Result<Self> {
        let (server, forwarded) = match proxy {
            Some(BrowserProxy { server, forwarded }) => (Some(server), forwarded),
            None => (None, None),
        };
        let id = crate::engine::requests::context_id(clock);
        let room = place.map(|place| Box::new(place) as Box<dyn Room>);
        Self::make(link, options(server), forwarded, Some(id), room).await
    }

    /// A renderer's context, which keeps its cookies and storage to itself, sends its every request
    /// to `proxy`, and takes `room` of the renderer (its tab).
    pub(crate) async fn render(
        link: Link,
        proxy: &str,
        room: impl Room,
    ) -> cdp_pilot::Result<Self> {
        let options = ContextOptions {
            proxy_server: Some(proxy.to_string()),
            ..ContextOptions::default()
        };
        Self::make(link, options, None, None, Some(Box::new(room))).await
    }

    /// A context made with `options` in a task of its own, which holds `room` until the context is
    /// there: one made for a caller gone meanwhile is disposed there, and its room given back after;
    /// one the tool did not make gives its room back once the room heard why ([`Room::unmade`]).
    async fn make(
        link: Link,
        options: ContextOptions,
        forwarded: Option<Forwarded>,
        id: Option<String>,
        room: Option<Box<dyn Room>>,
    ) -> cdp_pilot::Result<Self> {
        let made = tokio::spawn(async move {
            match link.browser().new_context(options).await {
                Ok(context) => Ok(Self {
                    link,
                    context: Some(context),
                    forwarded,
                    id,
                    room,
                }),
                Err(err) => {
                    if let Some(mut room) = room {
                        room.unmade(&link, &err);
                    }
                    Err(err)
                }
            }
        });
        made.await.unwrap_or_else(|err| {
            Err(cdp_pilot::Error::Other(format!(
                "the browser context's make ended: {err}"
            )))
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

    /// The context takes `room` of its tool from now on, given back once it is gone.
    pub(crate) fn hold(&mut self, room: impl Room) {
        self.room = Some(Box::new(room));
    }

    /// Give back what the context takes of its tool's room, the context staying.
    pub(crate) fn vacate(&mut self) {
        self.room = None;
    }

    /// Dispose the context; return once it is disposed, its forwarder released and its room given
    /// back ([`ContextGuard::disposal`]).
    pub(crate) async fn dispose(mut self) {
        if let Some(disposal) = self.disposal() {
            // A disposal that did not end is a runtime that stops, which takes the room with it.
            drop(disposal.await);
        }
    }

    /// The context's disposal, in a task of its own, which a caller gone meanwhile cuts nothing
    /// short of: the context disposed, then its forwarder released and its room given back, told
    /// first what the tool did not dispose ([`Room::undisposed`]). The one disposal of every
    /// context, closed or dropped.
    fn disposal(&mut self) -> Option<JoinHandle<()>> {
        let context = self.context.take()?;
        let (forwarded, room) = (self.forwarded.take(), self.room.take());
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => Some(rt.spawn(dispose(self.link.clone(), context, forwarded, room))),
            // Every context is made and dropped on the engine's runtime.
            Err(err) => {
                tracing::error!(
                    error = %chain(&err),
                    "BUG: a browser context was dropped where no runtime runs: it is not disposed"
                );
                if let Some(mut room) = room {
                    let err = cdp_pilot::Error::Other("no runtime runs to dispose it".into());
                    room.undisposed(&self.link, context.context_id(), &err);
                }
                None
            }
        }
    }
}

/// Dispose `context` through `link`, then release its forwarder and give back its room.
async fn dispose(
    link: Link,
    context: Context,
    forwarded: Option<Forwarded>,
    mut room: Option<Box<dyn Room>>,
) {
    let id = context.context_id();
    if let Err(err) = context.dispose().await {
        tracing::warn!(error = %chain(&err), "a browser context was not disposed");
        if let Some(room) = room.as_mut() {
            room.undisposed(&link, id, &err);
        }
    }
    drop(forwarded);
    drop(room);
}

impl Drop for ContextGuard {
    fn drop(&mut self) {
        drop(self.disposal());
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/context.rs"]
mod tests;
