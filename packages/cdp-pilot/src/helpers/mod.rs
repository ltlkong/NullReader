//! Small things every part of the package uses.

use http::{HeaderMap, HeaderName, HeaderValue};
use tokio::task::JoinHandle;

/// A task that is aborted when its handle is dropped.
pub(crate) struct AbortOnDrop<T>(pub(crate) JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Headers as CDP gives them: a JSON object, repeated headers joined by newlines.
pub(crate) fn headers_of(value: &serde_json::Value) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(map) = value.as_object() {
        for (name, value) in map {
            let (Some(value), Ok(name)) = (value.as_str(), HeaderName::from_bytes(name.as_bytes()))
            else {
                continue;
            };
            for line in value.split('\n') {
                if let Ok(v) = HeaderValue::from_str(line) {
                    headers.append(name.clone(), v);
                }
            }
        }
    }
    headers
}

#[cfg(test)]
#[path = "../../tests/unit/helpers/mod.rs"]
mod tests;
