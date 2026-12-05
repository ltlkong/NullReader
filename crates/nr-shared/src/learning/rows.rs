//! What is learned of a site.

use std::collections::HashMap;

use crate::model::{GroupKey, ScraperKind};

/// What a scraper was to the site when its step went.
pub use crate::model::RouteState as State;

impl State {
    /// Every state.
    pub const ALL: [State; 3] = [State::New, State::Session, State::Warm];

    /// Its name in a field of the store.
    pub fn as_str(self) -> &'static str {
        match self {
            State::New => "new",
            State::Session => "session",
            State::Warm => "warm",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == s)
    }

    /// Whether a pass of `other` speaks for this state.
    pub fn passes_of(self, other: State) -> bool {
        other == State::New || other == self
    }

    /// Whether a refusal of `other` speaks for this state.
    pub fn refusals_of(self, other: State) -> bool {
        self == State::New || other == self
    }
}

/// A row of what was learned: what one part of a route did on a site.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Row {
    /// A scraper kind in a state.
    Kind {
        /// The scraper kind.
        scraper: ScraperKind,
        /// What it was to the site.
        state: State,
    },
    /// A seed as a kind went out through it.
    Exit {
        /// The scraper kind that went.
        scraper: ScraperKind,
        /// Whether the site had seen the visitor through the seed before.
        kept: bool,
        /// The seed's id.
        seed: String,
    },
    /// A seed group the operator named, as a kind's new visitors went out through its seeds.
    Group {
        /// The scraper kind that went.
        scraper: ScraperKind,
        /// The group's key ([`GroupKey`]).
        group: GroupKey,
    },
    /// What the site's door did with a new visitor through a seed, of every kind.
    Door {
        /// The seed's id.
        seed: String,
    },
    /// The same of every seed of a group the operator named.
    GroupDoor {
        /// The group's key ([`GroupKey`]).
        group: GroupKey,
    },
}

impl Row {
    /// As a field of the store names it.
    pub fn stored(&self) -> String {
        match self {
            Row::Kind {
                scraper: kind,
                state,
            } => format!("kind:{kind}:{}", state.as_str()),
            Row::Exit {
                scraper: kind,
                kept,
                seed,
            } => {
                let kept = if *kept { "kept" } else { "plain" };
                format!("exit:{kind}:{kept}:{seed}")
            }
            Row::Group {
                scraper: kind,
                group,
            } => format!("group:{kind}:{group}"),
            Row::Door { seed } => format!("door:{seed}"),
            Row::GroupDoor { group } => format!("door-group:{group}"),
        }
    }

    /// A row as [`Row::stored`] wrote it.
    pub fn parse(s: &str) -> Option<Self> {
        let (of, rest) = s.split_once(':')?;
        match of {
            "door" => {
                return (!rest.contains(':')).then(|| Row::Door {
                    seed: rest.to_string(),
                });
            }
            "door-group" => {
                return Some(Row::GroupDoor {
                    group: GroupKey::from_written(rest.to_string()),
                });
            }
            _ => {}
        }
        let (kind, rest) = rest.split_once(':')?;
        let kind = ScraperKind::parse(kind).ok()?;
        match of {
            "kind" => Some(Row::Kind {
                scraper: kind,
                state: State::parse(rest)?,
            }),
            "exit" => {
                let (kept, seed) = rest.split_once(':')?;
                let kept = match kept {
                    "kept" => true,
                    "plain" => false,
                    _ => return None,
                };
                Some(Row::Exit {
                    scraper: kind,
                    kept,
                    seed: seed.to_string(),
                })
            }
            "group" => Some(Row::Group {
                scraper: kind,
                group: GroupKey::from_written(rest.to_string()),
            }),
            _ => None,
        }
    }

    /// Whether the row is counted and read on every level (a kind's).
    pub fn of_kind(&self) -> bool {
        matches!(self, Row::Kind { .. })
    }

    /// Whether the row is a door's, counted and read on the site's level alone.
    pub fn of_door(&self) -> bool {
        matches!(self, Row::Door { .. } | Row::GroupDoor { .. })
    }
}

/// What a row counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Counter {
    /// The site let the visitor in.
    Passed,
    /// The site turned the visitor away.
    Refused,
    /// The visitor collected its page to its end: delivered, or come not whole.
    Collected,
    /// Of those, a page the judge found whole, delivered.
    Whole,
    /// The time to those pages ready, added up.
    WholeMs,
    /// The documents that came through an exit.
    Documents,
    /// The time to those documents, added up.
    DocumentMs,
    /// Steps stopped before they collected their page, once their page was judged.
    Stopped,
    /// How long those ran until then, added up.
    StoppedMs,
}

impl Counter {
    /// Every counter.
    pub const ALL: [Counter; 9] = [
        Counter::Passed,
        Counter::Refused,
        Counter::Collected,
        Counter::Whole,
        Counter::WholeMs,
        Counter::Documents,
        Counter::DocumentMs,
        Counter::Stopped,
        Counter::StoppedMs,
    ];

    /// Its name in a field of the store.
    pub fn as_str(self) -> &'static str {
        match self {
            Counter::Passed => "passed",
            Counter::Refused => "refused",
            Counter::Collected => "collected",
            Counter::Whole => "whole",
            Counter::WholeMs => "whole_ms",
            Counter::Documents => "documents",
            Counter::DocumentMs => "document_ms",
            Counter::Stopped => "stopped",
            Counter::StoppedMs => "stopped_ms",
        }
    }

    /// A counter by the name [`Counter::as_str`] gives it.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// A row's counts: whole numbers as a step adds them, weighed by their days' age as a reader takes
/// them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Counts {
    /// The times the site let the visitor in.
    pub passed: f64,
    /// The times the site turned the visitor away.
    pub refused: f64,
    /// The pages collected to their end, delivered or not whole.
    pub collected: f64,
    /// Of those, the pages the judge found whole.
    pub whole: f64,
    /// The time to those pages ready, added up (ms).
    pub whole_ms: f64,
    /// The documents that came through an exit.
    pub documents: f64,
    /// The time to those documents, added up (ms).
    pub document_ms: f64,
    /// The steps stopped before they collected their page.
    pub stopped: f64,
    /// How long those ran until then, added up (ms).
    pub stopped_ms: f64,
}

impl Counts {
    /// One counter's value.
    pub fn get(&self, counter: Counter) -> f64 {
        match counter {
            Counter::Passed => self.passed,
            Counter::Refused => self.refused,
            Counter::Collected => self.collected,
            Counter::Whole => self.whole,
            Counter::WholeMs => self.whole_ms,
            Counter::Documents => self.documents,
            Counter::DocumentMs => self.document_ms,
            Counter::Stopped => self.stopped,
            Counter::StoppedMs => self.stopped_ms,
        }
    }

    /// Add `by` to one counter.
    pub fn add(&mut self, counter: Counter, by: f64) {
        let slot = match counter {
            Counter::Passed => &mut self.passed,
            Counter::Refused => &mut self.refused,
            Counter::Collected => &mut self.collected,
            Counter::Whole => &mut self.whole,
            Counter::WholeMs => &mut self.whole_ms,
            Counter::Documents => &mut self.documents,
            Counter::DocumentMs => &mut self.document_ms,
            Counter::Stopped => &mut self.stopped,
            Counter::StoppedMs => &mut self.stopped_ms,
        };
        *slot += by;
    }

    /// Every counter added, `weight` times.
    pub fn add_all(&mut self, other: &Counts, weight: f64) {
        for counter in Counter::ALL {
            self.add(counter, other.get(counter) * weight);
        }
    }

    /// The counters that are not zero.
    pub fn counted(&self) -> impl Iterator<Item = (Counter, f64)> + '_ {
        Counter::ALL
            .into_iter()
            .map(|c| (c, self.get(c)))
            .filter(|(_, by)| *by != 0.0)
    }

    /// The site judged the row: it let it in, turned it away or outlasted it.
    pub fn judged(&self) -> bool {
        self.passed + self.refused + self.stopped > 0.0
    }
}

/// A level's rows.
pub type Rows = HashMap<Row, Counts>;

/// What was learned of a site in a country, each level's rows weighed by their days' age.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Learned {
    /// The rows of the page's template on the site (none: no template).
    pub template: Rows,
    /// The rows of the site (its origin).
    pub site: Rows,
    /// The rows of the anti-bot vendor last seen on the site (none: no vendor seen).
    pub vendor: Rows,
    /// The rows of every site of the country.
    pub everywhere: Rows,
}

#[cfg(test)]
#[path = "../../tests/unit/learning/rows.rs"]
mod tests;
