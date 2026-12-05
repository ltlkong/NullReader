//! Which of a live page's data requests ask for a list's next part, by the activity rules.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use futures::future::BoxFuture;
use tokio::sync::OnceCell;
use url::Url;
use url::form_urlencoded;

use crate::judge::seed::ActivityRules;

/// Reads the body of a reply the page was served, when it is asked for.
type ReadBody = Box<dyn Fn() -> BoxFuture<'static, Result<Bytes, String>> + Send + Sync>;

/// A data request the page was served: the values it carried and its reply's body, kept once read.
struct Served {
    values: HashSet<String>,
    body: OnceCell<Bytes>,
    read: Option<ReadBody>,
}

impl Served {
    async fn body(&self) -> Option<&Bytes> {
        if let Some(body) = self.body.get() {
            return Some(body);
        }
        let read = self.read.as_ref()?;
        match self.body.get_or_try_init(read).await {
            Ok(body) => Some(body),
            Err(why) => {
                tracing::debug!(%why, "a data request's reply was not read: read again when asked again");
                None
            }
        }
    }
}

/// The data a page was served, by where its data requests went.
pub struct ListParts {
    rules: Arc<ActivityRules>,
    served: Mutex<HashMap<String, Vec<Arc<Served>>>>,
}

impl std::fmt::Debug for ListParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListParts")
            .field("rules", &self.rules)
            .finish_non_exhaustive()
    }
}

/// Where a request goes across its queries.
fn place(method: &str, url: &Url) -> String {
    format!(
        "{method} {}{}",
        url.origin().ascii_serialization(),
        url.path()
    )
}

/// The values of `pairs` (`name=value&...`) whose name `named` takes, each as written and decoded.
fn pairs(pairs: &str, named: impl Fn(&str) -> bool, values: &mut HashSet<String>) {
    for pair in pairs.split('&') {
        let Some((name, value)) = form_urlencoded::parse(pair.as_bytes()).next() else {
            continue;
        };
        if named(&name) {
            values.insert(pair.split_once('=').map_or("", |(_, v)| v).to_string());
            values.insert(value.into_owned());
        }
    }
}

/// The values a JSON value holds under any of `names`, at any depth, each a string.
fn json_values(value: &serde_json::Value, names: &[String], values: &mut HashSet<String>) {
    let mut stack = vec![value];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::Object(fields) => {
                for (name, field) in fields {
                    match field {
                        serde_json::Value::String(s) if names.contains(name) => {
                            values.insert(s.clone());
                        }
                        _ => stack.push(field),
                    }
                }
            }
            serde_json::Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
}

fn contains(body: &[u8], value: &str) -> bool {
    let value = value.as_bytes();
    !value.is_empty() && body.windows(value.len()).any(|w| w == value)
}

impl ListParts {
    /// One page's, with nothing served yet; a cursor is as long as `rules` says
    /// (`list_cursor_characters`).
    pub fn new(rules: Arc<ActivityRules>) -> Self {
        Self {
            rules,
            served: Mutex::default(),
        }
    }

    fn served(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<Arc<Served>>>> {
        self.served.lock().expect("served lock")
    }

    /// The page went to another document: what was served is its last's.
    pub fn document(&self) {
        self.served().clear();
    }

    /// The values a request carries.
    fn values(&self, url: &Url, sent: Option<&[u8]>) -> HashSet<String> {
        let mut values = HashSet::new();
        if let Some(query) = url.query() {
            pairs(query, |_| true, &mut values);
        }
        let names = &self.rules.list_cursor_fields;
        if let Some(sent) = sent.filter(|s| !s.is_empty() && !names.is_empty()) {
            if let Ok(json) = serde_json::from_slice::<serde_json::Value>(sent) {
                json_values(&json, names, &mut values);
            } else if let Ok(form) = std::str::from_utf8(sent) {
                pairs(form, |name| names.iter().any(|n| n == name), &mut values);
            }
        }
        values
    }

    /// Keep what a data request, which carried the body `sent`, was served (`body`).
    pub fn keep(&self, method: &str, url: &Url, sent: Option<&[u8]>, body: Bytes) {
        self.kept(method, url, sent, OnceCell::new_with(Some(body)), None);
    }

    /// Keep a data request the page was served, which carried the body `sent`, its reply's body
    /// read by `read` when it is asked for.
    pub fn keep_unread(&self, method: &str, url: &Url, sent: Option<&[u8]>, read: ReadBody) {
        self.kept(method, url, sent, OnceCell::new(), Some(read));
    }

    fn kept(
        &self,
        method: &str,
        url: &Url,
        sent: Option<&[u8]>,
        body: OnceCell<Bytes>,
        read: Option<ReadBody>,
    ) {
        let served = Arc::new(Served {
            values: self.values(url, sent),
            body,
            read,
        });
        self.served()
            .entry(place(method, url))
            .or_default()
            .push(served);
    }

    /// Whether the data request, which carries the body `sent`, asks for the next part of a list.
    pub async fn asks_next_part(&self, method: &str, url: &Url, sent: Option<&[u8]>) -> bool {
        let Some(earlier) = self.served().get(&place(method, url)).cloned() else {
            return false;
        };
        let cursors: Vec<String> = self
            .values(url, sent)
            .into_iter()
            .filter(|v| v.chars().count() >= self.rules.list_cursor_characters)
            .filter(|v| !earlier.iter().any(|one| one.values.contains(v)))
            .collect();
        if cursors.is_empty() {
            return false;
        }
        for one in &earlier {
            if let Some(body) = one.body().await
                && cursors.iter().any(|c| contains(body, c))
            {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/requests/parts.rs"]
mod tests;
