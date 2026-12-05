//! A live page's own requests its site did not serve as asked, kept as the page's requests end.

use std::collections::HashMap;

use crate::judge::facts::{OWN_REQUESTS, OwnRequest};
use crate::judge::seed::ActivityRules;

struct Entry {
    /// The order they were kept in.
    order: u64,
    /// The request, as its tool names it.
    id: String,
    request: OwnRequest,
    /// The start of its reply's body is still to be read from the tool.
    body_wanted: bool,
}

#[derive(Default)]
pub(super) struct Kept {
    by_place: HashMap<String, Entry>,
    kept: u64,
}

impl Kept {
    /// Keep `request`, the tool's request `id`, as the last word on `place`.
    pub(super) fn keep(&mut self, place: String, id: &str, request: OwnRequest, body_wanted: bool) {
        if self.by_place.len() >= OWN_REQUESTS && !self.by_place.contains_key(&place) {
            return;
        }
        self.kept += 1;
        self.by_place.insert(
            place,
            Entry {
                order: self.kept,
                id: id.to_string(),
                request,
                body_wanted,
            },
        );
    }

    /// The site served `place` as asked.
    pub(super) fn served(&mut self, place: &str) {
        self.by_place.remove(place);
    }

    /// A new document: its requests are its own.
    pub(super) fn clear(&mut self) {
        self.by_place.clear();
    }

    /// How many of them are refusals by `rules` (`activity.yaml`'s `refused` statuses, a reset).
    pub(super) fn refused(&self, rules: &ActivityRules) -> u64 {
        self.by_place
            .values()
            .filter(|e| {
                let status = e.request.status();
                status.is_none_or(|s| rules.refused.iter().any(|r| r.contains(s)))
            })
            .count() as u64
    }

    /// The requests whose reply's body the tool is still to be asked for.
    pub(super) fn bodies_wanted(&self) -> Vec<String> {
        let mut wanted: Vec<&Entry> = self.by_place.values().filter(|e| e.body_wanted).collect();
        wanted.sort_by_key(|e| e.order);
        wanted.into_iter().map(|e| e.id.clone()).collect()
    }

    /// The body of request `id`'s reply, as the tool gave it (`None`: it has none to give).
    pub(super) fn body(&mut self, id: &str, body: Option<&[u8]>) {
        if let Some(entry) = self
            .by_place
            .values_mut()
            .find(|e| e.body_wanted && e.id == id)
        {
            entry.body_wanted = false;
            if let Some(body) = body {
                entry.request = entry.request.clone().with_body(body);
            }
        }
    }

    /// Them all, in the order they were kept.
    pub(super) fn list(&self) -> Vec<OwnRequest> {
        let mut entries: Vec<&Entry> = self.by_place.values().collect();
        entries.sort_by_key(|e| e.order);
        entries.into_iter().map(|e| e.request.clone()).collect()
    }
}
