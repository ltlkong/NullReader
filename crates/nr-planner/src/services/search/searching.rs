//! A search over an engine's result pages.

use std::collections::HashSet;

use nr_shared::model::{Failure, FailureReason, SearchSpec, TaskId};
use serde::{Deserialize, Serialize};

use super::apis::Hit;
use super::engines::{Engine, Form, Next};
use super::most_pages;
use crate::services::parent::Cut;

/// What a search keeps between its turns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Searching {
    /// The result page asked and not ended yet.
    open: Option<Open>,
    /// How many result pages were asked.
    asked: u32,
    /// How many were collected.
    collected: u32,
    /// The results listed so far, in the order the pages list them.
    results: Vec<Hit>,
    /// The page that was not collected, which ended the search.
    failed: Option<NotCollected>,
    /// Why the last page collected had none after it, while the list was short of its limit.
    last: Option<String>,
}

/// A result page asked: its child, and the offset of its first result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Open {
    task: TaskId,
    offset: u32,
}

/// A result page that was not collected: its offset, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct NotCollected {
    offset: u32,
    failure: Failure,
}

/// What a result page that ended brought.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Page {
    /// It was collected: the results it lists, in order, and what it says of the page after it.
    Collected(Vec<Hit>, Form),
    /// It was not: why.
    Failed(Failure),
}

/// How a search ends: its results, with its closing words, or its failure.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Over {
    List { results: Vec<Hit>, words: String },
    Failed(Failure),
}

impl Searching {
    /// Whether `task` is the result page open.
    pub(crate) fn is_open(&self, task: TaskId) -> bool {
        self.open.is_some_and(|open| open.task == task)
    }

    /// Whether a result page is open.
    pub(crate) fn waits(&self) -> bool {
        self.open.is_some()
    }

    /// Holds open the result page at `offset`, its child `task`.
    pub(crate) fn ask(&mut self, task: TaskId, offset: u32) {
        self.open = Some(Open { task, offset });
        self.asked += 1;
    }

    /// Takes the open page that ended, what it brought.
    pub(crate) fn take(
        &mut self,
        engine: &Engine,
        request: &SearchSpec,
        page: Page,
    ) -> Option<Next> {
        let open = self.open.take()?;
        let (hits, form) = match page {
            Page::Failed(failure) => {
                self.failed = Some(NotCollected {
                    offset: open.offset,
                    failure,
                });
                return None;
            }
            Page::Collected(hits, form) => (hits, form),
        };
        self.collected += 1;
        let limit = request.limit as usize;
        let mut listed: HashSet<String> = self.results.iter().map(|hit| hit.url.clone()).collect();
        let mut new = 0;
        for hit in hits {
            if self.results.len() >= limit {
                break;
            }
            if listed.insert(hit.url.clone()) {
                self.results.push(hit);
                new += 1;
            }
        }
        if self.results.len() >= limit || new == 0 || self.asked >= most_pages(request) {
            return None;
        }
        engine
            .next(&request.query, open.offset, &form)
            .map_err(|why| self.last = Some(why))
            .ok()
    }

    /// How the search closes, `cut` when its task reached its deadline or spent its traffic.
    pub(crate) fn close(self, cut: Option<&Cut>) -> Over {
        if self.collected == 0 {
            let failure = match (&self.failed, cut) {
                (Some(failed), _) => Failure {
                    message: format!(
                        "the result page was not collected: {}",
                        failed.failure.message
                    ),
                    ..failed.failure.clone()
                },
                (None, Some(cut)) => {
                    cut.failure(format!("the result page was not collected: {}", cut.why))
                }
                (None, None) => Failure::new(
                    FailureReason::Internal,
                    "the result page was not collected: it was never asked",
                ),
            };
            return Over::Failed(failure);
        }
        let mut words = vec![format!("{} results", self.results.len())];
        if let Some(cut) = cut {
            words.push(format!(
                "{}, {} pages still out",
                cut.why,
                usize::from(self.open.is_some())
            ));
        }
        if let Some(last) = &self.last {
            words.push(format!("no page after the last read: {last}"));
        }
        if let Some(failed) = &self.failed {
            words.push(format!(
                "the result page at {} was not collected: {}",
                failed.offset, failed.failure.message
            ));
        }
        Over::List {
            results: self.results,
            words: words.join("; "),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/search/searching.rs"]
mod tests;
