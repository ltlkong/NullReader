//! What one step adds to the learned rows, and where.

use super::rows::{Counter, Counts, Row, State};
use crate::model::{EngineClass, GroupKey, Refusal, SiteKeys, StepRecord, Verdict};
use crate::tasks::ends::{self, Learns};

/// What one step adds, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Counted {
    /// The task's country; none for a step whose task was no longer read.
    pub country: Option<String>,
    /// The site's keys: its origin's, and its page's template's if known.
    pub site: SiteKeys,
    /// The anti-bot vendor the judge named on the page.
    pub vendor: Option<String>,
    /// Each row with what it adds.
    pub rows: Vec<(Row, Counts)>,
}

/// What the site said, of a visitor or of the seed it came through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saying {
    /// It let it in.
    In,
    /// It turned it away.
    Refused,
}

/// What the site said of a step ([`said`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Said {
    /// What it said of the visitor, its kind in its state; none when it said nothing of it.
    pub visitor: Option<Saying>,
    /// What its door said of the seed a new visitor went out through.
    pub door: Option<Saying>,
}

impl Said {
    /// What it said of the visitor past the door: none when the door turned the seed away.
    pub fn past_door(&self) -> Option<Saying> {
        if self.door == Some(Saying::Refused) {
            None
        } else {
            self.visitor
        }
    }
}

/// What the site said of `o`, a step of a kind of `class`.
pub fn said(o: &StepRecord, class: Option<EngineClass>) -> Said {
    let row = o.failure.as_ref().map(ends::of);
    let learns = row.as_ref().map(|r| r.learns);
    if o.sites_answer() || learns == Some(Learns::Nothing) {
        return Said::default();
    }
    let through_seed = class.is_some() && o.state == State::New && o.proxy_id.is_some();
    // Its page collected to its end: delivered, or come not whole.
    let refusal = if o.ok() || ends::not_whole(o) {
        return Said {
            visitor: Some(Saying::In),
            door: through_seed.then_some(Saying::In),
        };
    } else if learns == Some(Learns::Stopped) {
        match o.verdict.as_ref().and_then(Verdict::refusal) {
            None if o.page_opened => {
                return Said {
                    visitor: Some(Saying::In),
                    door: through_seed.then_some(Saying::In),
                };
            }
            refusal => refusal,
        }
    } else {
        row.as_ref().and_then(|r| r.refused)
    };
    match refusal {
        None => Said::default(),
        // The address turned away: the seed's door, not the visitor.
        Some(Refusal::Address) => Said {
            visitor: None,
            door: through_seed.then_some(Saying::Refused),
        },
        Some(Refusal::Visitor) => {
            let door = if !through_seed {
                None
            } else if o.page_opened {
                Some(Saying::In)
            } else if class == Some(EngineClass::Light)
                && o.verdict.as_ref().is_some_and(Verdict::is_challenge)
            {
                None
            } else {
                Some(Saying::Refused)
            };
            Said {
                visitor: Some(Saying::Refused),
                door,
            }
        }
    }
}

/// What `o` adds, for a task of `country`.
pub fn counted(
    o: &StepRecord,
    class: Option<EngineClass>,
    country: Option<&str>,
    group: Option<&GroupKey>,
) -> Option<Counted> {
    let group = group.filter(|g| g.named());
    // What its reason's row counts of a step that failed.
    let row = o.failure.as_ref().map(ends::of);
    let learns = row.as_ref().map(|r| r.learns);
    if o.sites_answer() || learns == Some(Learns::Nothing) {
        return None;
    }
    let state = o.state;
    let stopped = learns == Some(Learns::Stopped);
    // Its page collected to its end: delivered, or come not whole.
    let collected = o.ok() || ends::not_whole(o);
    let said = said(o, class);
    let verdict = counts_of(said.visitor);
    // What the seed's and its group's rows of the kind say of the visitor.
    let of_kind = counts_of(said.past_door());

    let mut kind = verdict;
    if collected {
        kind.add(Counter::Collected, 1.0);
        if o.whole() {
            let t = &o.timings;
            let ms = t.ready_ms.or(t.fetch_ms).unwrap_or(t.total_ms);
            kind.add(Counter::Whole, 1.0);
            kind.add(Counter::WholeMs, ms as f64);
        }
    } else if stopped && o.verdict.is_some() {
        kind.add(Counter::Stopped, 1.0);
        kind.add(Counter::StoppedMs, o.timings.total_ms as f64);
    }
    let mut rows = Vec::new();
    if kind != Counts::default() {
        rows.push((
            Row::Kind {
                scraper: o.scraper.clone(),
                state,
            },
            kind,
        ));
    }
    if let Some(seed) = &o.proxy_id {
        let mut exit = of_kind;
        let document_ms = o.timings.commit_ms.or(o.timings.ttfb_ms);
        let turned_away = said.visitor == Some(Saying::Refused)
            || said.door == Some(Saying::Refused)
            || learns == Some(Learns::TurnedAway);
        if let Some(ms) = document_ms
            && state != State::Warm
            && !turned_away
        {
            exit.add(Counter::Documents, 1.0);
            exit.add(Counter::DocumentMs, ms as f64);
        }
        if exit != Counts::default() {
            rows.push((
                Row::Exit {
                    scraper: o.scraper.clone(),
                    kept: state != State::New,
                    seed: seed.clone(),
                },
                exit,
            ));
        }
        if let Some(group) = group
            && state == State::New
            && of_kind != Counts::default()
        {
            rows.push((
                Row::Group {
                    scraper: o.scraper.clone(),
                    group: group.clone(),
                },
                of_kind,
            ));
        }
        if said.door.is_some() {
            let at_door = counts_of(said.door);
            rows.push((Row::Door { seed: seed.clone() }, at_door));
            if let Some(group) = group {
                rows.push((
                    Row::GroupDoor {
                        group: group.clone(),
                    },
                    at_door,
                ));
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    Some(Counted {
        country: country.map(str::to_ascii_lowercase),
        site: o.site.clone(),
        vendor: o.verdict.as_ref().and_then(|v| v.vendor.clone()),
        rows,
    })
}

/// A saying as counts: a pass or a refusal.
fn counts_of(said: Option<Saying>) -> Counts {
    let mut counts = Counts::default();
    match said {
        Some(Saying::In) => counts.add(Counter::Passed, 1.0),
        Some(Saying::Refused) => counts.add(Counter::Refused, 1.0),
        None => {}
    }
    counts
}

#[cfg(test)]
#[path = "../../tests/unit/learning/counted.rs"]
mod tests;
