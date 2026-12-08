//! The scripts a browser's page loaded, by their place: a request a vendor's script sends back to
//! the place it came from is that vendor's, whatever its address (2026-12-07: Akamai's
//! sensor script, served from a scrambled path of the site's own, posts what it measured to that
//! same address, and its posts were counted the site's activity, so the page never came to rest).
//! A script is the vendor's by its text, read once as its load ends (2026-12-08: logic fix; read
//! only when a request first went to its place, a script's text was gone once its page had
//! committed another document meanwhile, as the browser keeps no body of a document it left:
//! uniqlo's Akamai sensor script, amazon's AWS WAF script). What the page learned is kept for its
//! whole life, over the steps it serves: a script the browser takes from its memory cache is never
//! paused nor read, and its place is known from its first load.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use futures::future::BoxFuture;
use tokio::sync::OnceCell;
use url::{Position, Url};

use super::{ReadBody, Vendors};

/// The scripts a browser's page loaded, each by its place ([`place`]), told by its text as its load
/// ended: one per page, for its whole life ([`crate::judge::Interception::of_page`]).
#[derive(Default)]
pub(crate) struct PageScripts {
    /// The scripts on their way, by the request that loads each.
    loading: Mutex<HashMap<String, Arc<Text>>>,
    /// What each place is known by.
    by_place: Mutex<HashMap<String, Place>>,
}

/// What a place is known by.
#[derive(Clone)]
enum Place {
    /// A script loaded from it is a vendor's: it stays the vendor's.
    Vendors,
    /// The script last loaded from it, its text not known a vendor's (yet).
    Loaded(Arc<Text>),
}

impl Place {
    /// Whether it is known a vendor's by now.
    fn is_vendors(&self) -> bool {
        match self {
            Self::Vendors => true,
            Self::Loaded(text) => matches!(text.vendors.get(), Some(Ok(true))),
        }
    }
}

/// A script told by its text.
struct Text {
    /// Where it was loaded from.
    url: Url,
    /// Reads its reply's body.
    read: Arc<ReadBody>,
    /// Its load ended, as the page's events told: its body is the tool's to give from then.
    ended: AtomicBool,
    /// Whether its text is a vendor's, once read, or why it was not read.
    vendors: OnceCell<Result<bool, String>>,
}

impl Text {
    /// Whether its text is a vendor's, read once: the body, when this call read it.
    async fn told(&self, vendors: &Vendors) -> (bool, Option<Bytes>) {
        let mut read = None;
        let body = &mut read;
        let told = self
            .vendors
            .get_or_init(|| async move {
                match (self.read)().await {
                    Ok(text) => {
                        let is = vendors.is_script(&text);
                        if is {
                            tracing::debug!(url = %self.url, "a vendor's script, by its text: a request to its place is the vendor's");
                        }
                        *body = Some(text);
                        Ok(is)
                    }
                    Err(why) => {
                        tracing::warn!(url = %self.url, %why, "a script's text was not read as its load ended: a request to its place is not known a vendor's by it");
                        Err(why)
                    }
                }
            })
            .await;
        (matches!(told, Ok(true)), read)
    }
}

impl std::fmt::Debug for PageScripts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageScripts")
            .field("loading", &lock(&self.loading).len())
            .field("places", &lock(&self.by_place).len())
            .finish()
    }
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a request goes, its query left out: its origin and path.
fn place(url: &Url) -> &str {
    &url[..Position::AfterPath]
}

impl PageScripts {
    /// The page sends for a script from `url` as its request `id`, its reply's body read by `read`
    /// once it came: told by its text as its load ends ([`PageScripts::ended`]), unless its place is
    /// known a vendor's already. A reader of the same body is given back.
    pub(super) fn loads(&self, id: &str, url: &Url, read: ReadBody) -> ReadBody {
        let read = Arc::new(read);
        let reader = read.clone();
        let mut by_place = lock(&self.by_place);
        let at = place(url);
        if !by_place.get(at).is_some_and(Place::is_vendors) {
            let text = Arc::new(Text {
                url: url.clone(),
                read,
                ended: AtomicBool::new(false),
                vendors: OnceCell::new(),
            });
            by_place.insert(at.to_string(), Place::Loaded(text.clone()));
            drop(by_place);
            lock(&self.loading).insert(id.to_string(), text);
        }
        Box::new(move || reader())
    }

    /// The load of the page's request `id` ended (`failed`: with no reply). A script it sent for
    /// is read now, once, while the tool holds its body: the reading, which gives the body it read.
    /// Its place is a vendor's once its text is, whatever loaded there since. One whose load
    /// failed ran nothing, and is none of a vendor's.
    pub(super) fn ended(
        self: &Arc<Self>,
        id: &str,
        failed: bool,
        vendors: Arc<Vendors>,
    ) -> Option<BoxFuture<'static, Option<Bytes>>> {
        let text = lock(&self.loading).remove(id)?;
        text.ended.store(true, Ordering::Release);
        if failed {
            let _ = text.vendors.set(Ok(false));
            return None;
        }
        let scripts = self.clone();
        Some(Box::pin(async move {
            let (is, body) = text.told(&vendors).await;
            if is {
                lock(&scripts.by_place).insert(place(&text.url).to_string(), Place::Vendors);
            }
            body
        }))
    }

    /// Whether a request to `url` goes to the place a script of one of `vendors` came from, by its
    /// text, read as its load ended. A script still on its way has sent nothing: a request to its
    /// place is none of its.
    pub(super) async fn sent_back_to(&self, url: &Url, vendors: &Vendors) -> bool {
        let known = lock(&self.by_place).get(place(url)).cloned();
        match known {
            None => false,
            Some(Place::Vendors) => true,
            Some(Place::Loaded(text)) => {
                text.ended.load(Ordering::Acquire) && text.told(vendors).await.0
            }
        }
    }
}
