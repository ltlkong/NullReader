//! The shared store of scripts, stylesheets and fonts ([`nr_shared::resources`]: heads in the head
//! store, bodies in storage by digest), used by the request policy so any step, light or heavy, can
//! be served a file once other contexts fetched the identical file.

mod bodies;
pub(crate) mod cache;
#[cfg(test)]
#[path = "../../../../tests/support/engine/requests/resources/memory.rs"]
mod memory;
pub(crate) mod rules;

use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use nr_shared::error::chain;
use nr_shared::held::weigh::{self, ALLOCATION, Weigh};
use nr_shared::resources::{Head, Kept, ResourceHeadStore, head_kept_ms};
use nr_shared::time::Clock;

pub use self::bodies::BodyStorage;
use self::cache::{Policy, Request};
#[cfg(test)]
pub use self::memory::MemoryBodies;
use self::rules::Keeping;
use crate::engine::requests::{GivenFrom, ReadCookies, Served};

/// What the process holds of the store.
#[derive(Clone)]
enum Held {
    Body(Bytes),
    Head(Arc<(Head, u64)>),
}

/// The bytes a JSON value owns beyond its own size.
fn json_heap(value: &serde_json::Value) -> usize {
    use serde_json::Value;
    match value {
        Value::String(text) => text.heap(),
        Value::Array(items) => {
            items.capacity() * size_of::<Value>()
                + ALLOCATION
                + items.iter().map(json_heap).sum::<usize>()
        }
        Value::Object(map) => map
            .iter()
            .map(|(name, value)| {
                size_of::<(String, Value)>() + ALLOCATION + name.heap() + json_heap(value)
            })
            .sum(),
        Value::Null | Value::Bool(_) | Value::Number(_) => 0,
    }
}

impl Weigh for Held {
    fn heap(&self) -> usize {
        match self {
            Held::Body(body) => body.heap(),
            Held::Head(held) => {
                let head = &held.0;
                ALLOCATION
                    + 2 * size_of::<usize>()
                    + size_of::<(Head, u64)>()
                    + json_heap(&head.kept.policy)
                    + head.kept.digest.heap()
                    + head.kept.body.heap()
                    + head.brought_by.heap()
            }
        }
    }
}

/// What the store answers a request asked of it.
#[derive(Debug)]
pub(crate) enum Answer {
    /// Given from the store.
    Serve(Served),
    /// Sent, and what it brings offered to the store; the cookies it went with
    /// ([`rules::cookie_state`]).
    Bring { cookies: String },
    /// Sent, and nothing kept.
    Send,
}

/// The resource store as a scraper asks and offers to it.
pub struct ResourceStore {
    heads: Arc<dyn ResourceHeadStore>,
    storage: Arc<dyn BodyStorage>,
    held: moka::sync::Cache<String, Held>,
    clock: Clock,
}

impl std::fmt::Debug for ResourceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceStore")
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

impl ResourceStore {
    /// The store over `heads` and `storage`, holding what it reads and keeps in `bytes` of memory,
    /// reading the time from `clock`.
    pub fn new(
        heads: Arc<dyn ResourceHeadStore>,
        storage: Arc<dyn BodyStorage>,
        bytes: u64,
        clock: Clock,
    ) -> Self {
        Self {
            heads,
            storage,
            held: weigh::cache(bytes),
            clock,
        }
    }

    /// The time now, as the cache rules read it.
    pub(crate) fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(self.clock.now_ms())
    }

    /// The entry's head with its cache policy.
    async fn head(&self, entry: &str) -> Option<(Head, Policy)> {
        let key = format!("h {entry}");
        if let Some(Held::Head(held)) = self.held.get(&key) {
            if held.1 > self.clock.now_ms() {
                return policed(entry, held.0.clone());
            }
            self.held.invalidate(&key);
        }
        let head = match self.heads.head(entry).await {
            Ok(head) => head?,
            Err(err) => {
                tracing::debug!(error = %chain(&err), "a stored head was not read");
                return None;
            }
        };
        let (head, policy) = policed(entry, head)?;
        let until = self.clock.now_ms() + head_kept_ms(policy.time_to_live(self.now()));
        self.held
            .insert(key, Held::Head(Arc::new((head.clone(), until))));
        Some((head, policy))
    }

    /// The body `head` names: held, or read from storage.
    async fn body(&self, head: &Head) -> Option<Bytes> {
        let key = format!("b {}", head.kept.digest);
        if let Some(Held::Body(body)) = self.held.get(&key) {
            return Some(body);
        }
        let body = bodies::read(self.storage.as_ref(), &head.kept.body, &head.kept.digest).await?;
        self.held.insert(key, Held::Body(body.clone()));
        Some(body)
    }

    /// What `request` (the store's `entry`), made by `context`, is answered.
    pub(crate) async fn answer(
        &self,
        request: &Request<'_>,
        entry: &str,
        context: &str,
        cookies: &ReadCookies,
    ) -> Answer {
        let head = self.head(entry).await;
        let now = self.now();
        let given = head
            .as_ref()
            .and_then(|(head, policy)| rules::serves(head, policy, request, now));
        let head = head.map(|(head, _)| head);
        let (Some(head), Some(headers)) = (&head, given) else {
            return if rules::wants_bringing(head.as_ref(), context) {
                bring(head.as_ref(), cookies).await
            } else {
                Answer::Send
            };
        };
        // Sent with the site's cookies, a file is given only when it is the same for every visitor.
        if !head.kept.every_visitor_alike && cookies().await.is_none_or(|c| !c.is_empty()) {
            return Answer::Send;
        }
        if let Some(body) = self.body(head).await {
            Answer::Serve(Served {
                headers,
                body,
                from: GivenFrom::Store,
            })
        } else {
            // Not as stored: the next keep stores it again.
            if let Err(err) = self.heads.forget_body(&head.kept.digest).await {
                tracing::debug!(error = %chain(&err), "a stored body's marker was not forgotten");
            }
            bring(Some(head), cookies).await
        }
    }

    /// Keep `body`, which `context` brought for the store's `entry`, as `keeping` says.
    pub(crate) async fn keep(
        &self,
        entry: &str,
        keeping: &Keeping,
        body: Bytes,
        context: &str,
    ) -> Result<(), String> {
        let digest = bodies::digest(&body);
        let stored = self
            .heads
            .body_put(&digest)
            .await
            .map_err(|e| chain(&e).to_string())?;
        let (key, put) = if let Some(key) = stored {
            (key, false)
        } else {
            let key = nr_shared::storage::key::resource(&digest, self.clock.now_ms());
            self.storage.put(&key, body.clone()).await?;
            (key, true)
        };
        self.held.insert(format!("b {digest}"), Held::Body(body));
        let kept = Kept {
            policy: keeping.policy.to_json()?,
            every_visitor_alike: keeping.every_visitor_alike,
            digest,
            body: key,
        };
        let ttl = keeping.policy.time_to_live(self.now());
        self.heads
            .keep(entry, &kept, context, rules::AGREEING_CONTEXTS, ttl, put)
            .await
            .map_err(|e| chain(&e).to_string())?;
        // The store of heads merged what was kept with what it held.
        self.held.invalidate(&format!("h {entry}"));
        Ok(())
    }
}

/// The request goes out to bring what it brings to the store, with the cookies it goes with read
/// now ([`rules::cookie_state`]).
fn policed(entry: &str, head: Head) -> Option<(Head, Policy)> {
    match Policy::from_json(&head.kept.policy) {
        Ok(policy) => Some((head, policy)),
        Err(why) => {
            tracing::warn!(entry, %why, "a stored head is not used");
            None
        }
    }
}

async fn bring(head: Option<&Head>, cookies: &ReadCookies) -> Answer {
    let Some(cookies) = cookies().await else {
        return Answer::Send;
    };
    if !cookies.is_empty() && head.is_some_and(|h| !h.kept.every_visitor_alike) {
        return Answer::Send;
    }
    Answer::Bring {
        cookies: rules::cookie_state(&cookies),
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine/requests/resources/mod.rs"]
mod tests;
