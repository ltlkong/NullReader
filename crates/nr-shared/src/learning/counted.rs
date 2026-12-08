//! What one step adds to the learned rows, and where.

use super::rows::{Counter, Counts, Row, State};
use crate::model::{Country, GroupKey, Refusal, SiteKeys, StepRecord};
use crate::tasks::ends::{self, Learns};

/// What one step adds, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Counted {
    /// The task's country; none for a step whose task was no longer read.
    pub country: Option<Country>,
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

/// What the site said of `o`, a step `planned`: the plan that set it still holds it, so the seed
/// it went out through as a new visitor is its route's, and its door is counted; else nothing is
/// said of a door.
///
/// Whom a refusal turned away is the ends table's alone (2026-12-08: logic fix): its reason's row
/// ([`ends::Row::refused`]); for a step stopped, the row of the reason the judge's outcome gave
/// the page it stood on ([`StepRecord::stopped_on`]), read as a step that ended on that page is.
/// The address turned away is the door's, and says nothing of the visitor; the visitor turned away
/// is the visitor's, and its door let it in when its page opened, else said nothing.
pub fn said(o: &StepRecord, planned: bool) -> Said {
    let row = o.failure.as_ref().map(ends::of);
    let learns = row.as_ref().map(|r| r.learns);
    if o.sites_answer() || learns == Some(Learns::Nothing) {
        return Said::default();
    }
    let through_seed = planned && o.state == State::New && o.proxy_id.is_some();
    let let_in = Said {
        visitor: Some(Saying::In),
        door: through_seed.then_some(Saying::In),
    };
    // Its page collected to its end: delivered, or come not whole.
    let refusal = if o.ok() || ends::not_whole(o) {
        return let_in;
    } else if learns == Some(Learns::Stopped) {
        match o.stopped_on {
            Some(reason) => ends::row(reason).refused,
            None if o.page_opened => return let_in,
            None => None,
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
        Some(Refusal::Visitor) => Said {
            visitor: Some(Saying::Refused),
            door: (through_seed && o.page_opened).then_some(Saying::In),
        },
    }
}

/// What `o` adds, for a task of `country`, a step `planned` ([`said`]), through a seed of `group`.
pub fn counted(
    o: &StepRecord,
    planned: bool,
    country: Option<Country>,
    group: Option<&GroupKey>,
) -> Option<Counted> {
    // A step served from a stored page fetched nothing: the site said nothing of it.
    if o.state == State::Cached {
        return None;
    }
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
    let said = said(o, planned);
    let visitor = counts_of(said.visitor);
    // The address turned away: the door's rows alone count it, with its time (2026-12-08: logic
    // fix), and it says nothing of the kind.
    let at_door = said.door == Some(Saying::Refused);

    let mut kind = visitor;
    // What its failure cost, beside the refusal its kind's chance counts (owner, 2026-12-08).
    if said.visitor == Some(Saying::Refused) {
        kind.add(Counter::RefusedMs, o.timings.total_ms as f64);
    }
    // Its time to its document whole and parsed, the stage its late bound waits for
    // (2026-12-08), the kind's: an exit's own time is not learned (owner, 2026-12-08: its speed is
    // the upkeep check's).
    // A stopped step's page counts as a step that ended on it ([`StepRecord::stopped_on`]).
    let turned_away = said.visitor == Some(Saying::Refused)
        || at_door
        || learns == Some(Learns::TurnedAway)
        || o.stopped_on.map(|reason| ends::row(reason).learns) == Some(Learns::TurnedAway);
    if let Some(ms) = o.timings.document_ms
        && state != State::Warm
        && !turned_away
    {
        kind.add(Counter::Documents, 1.0);
        kind.add(Counter::DocumentMs, ms as f64);
    }
    if collected {
        kind.add(Counter::Collected, 1.0);
        if o.whole() {
            let ms = o.timings.page_ms();
            kind.add(Counter::Whole, 1.0);
            kind.add(Counter::WholeMs, ms as f64);
        }
    } else if stopped
        && !at_door
        && let Some(verdict) = &o.verdict
    {
        // A page judged whole had its time to become ready: what was done on it after (actions,
        // the walk) is not its route's.
        let ms = o
            .timings
            .ready_ms
            .filter(|_| verdict.is_whole())
            .unwrap_or(o.timings.total_ms);
        kind.add(Counter::Stopped, 1.0);
        kind.add(Counter::StoppedMs, ms as f64);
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
        // Its passes and refusals alone.
        if visitor != Counts::default() {
            rows.push((
                Row::Exit {
                    scraper: o.scraper.clone(),
                    kept: state != State::New,
                    seed: seed.clone(),
                },
                visitor,
            ));
        }
        if let Some(group) = group
            && state == State::New
            && visitor != Counts::default()
        {
            rows.push((
                Row::Group {
                    scraper: o.scraper.clone(),
                    group: group.clone(),
                },
                visitor,
            ));
        }
        if said.door.is_some() {
            let mut door = counts_of(said.door);
            // What turning the address away took (2026-12-08: logic fix): what a failure at the
            // door costs.
            if at_door {
                door.add(Counter::RefusedMs, o.timings.total_ms as f64);
            }
            rows.push((Row::Door { seed: seed.clone() }, door));
            if let Some(group) = group {
                rows.push((
                    Row::GroupDoor {
                        group: group.clone(),
                    },
                    door,
                ));
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    Some(Counted {
        country,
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
