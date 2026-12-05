//! The climb: where a task goes after the site refused one of its routes. Pure.
//!
//! A refusal counts against its kind (a failed check or block, not an exit-address refusal,
//! slowdown or fault). The task climbs from its highest refusal to a higher kind on `planner.ladder`.
//! At the top it stays and tries exits it was not refused through; when none are left it fails.
//! A refused session blames the session, not the kind.

use std::cmp::Reverse;

use nr_shared::learning::State;
use nr_shared::model::ScraperKind;
use nr_shared::registry::Ladder;

use super::Kind;
use super::course::Course;
use super::routes::Route;

/// A new visitor or warm route the site refused, which the task's next route climbs from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub scraper: ScraperKind,
    pub state: State,
    /// Its kind's place on the ladder.
    pub rung: usize,
}

/// The refusal the task's next route climbs from.
pub(crate) fn refused(course: &Course, ladder: &Ladder) -> Option<Refused> {
    course
        .refusals
        .iter()
        .filter_map(|route| {
            let rung = ladder.rung(&route.scraper)?;
            Some(Refused {
                scraper: route.scraper.clone(),
                state: route.state,
                rung,
            })
        })
        .max_by_key(|refused| refused.rung)
}

/// The kind a refused route climbs to, and how it was found.
#[derive(Debug)]
pub(super) struct Climbed<'k> {
    pub to: &'k Kind,
    how: How<'k>,
}

#[derive(Debug)]
enum How<'k> {
    /// The highest kind above, which has a free place.
    Highest,
    /// The next one down that has a free place: the highest has none.
    NextDown { highest: &'k Kind },
    /// No kind above has a free place: the highest, which waits for one.
    Waits,
    /// No kind above is left: the same kind, through an exit none of its routes on the task was
    /// refused through.
    OtherExit,
}

/// Where `refused` climbs to among the kinds of `routes`, by what `course` showed.
pub(super) fn up<'k>(
    routes: &[&Route<'k>],
    refused: &Refused,
    course: &Course,
) -> Option<Climbed<'k>> {
    let mut above: Vec<&'k Kind> = Vec::new();
    for route in routes {
        let kind = route.kind;
        if kind.rung > refused.rung && !above.iter().any(|k| k.scraper == kind.scraper) {
            above.push(kind);
        }
    }
    above.sort_by_key(|kind| Reverse(kind.rung));
    let Some(&highest) = above.first() else {
        let again = routes.iter().find(|route| {
            route.kind.scraper == refused.scraper && not_refused_through(route, course)
        })?;
        return Some(Climbed {
            to: again.kind,
            how: How::OtherExit,
        });
    };
    Some(match above.iter().find(|kind| !kind.full) {
        Some(free) if free.scraper == highest.scraper => Climbed {
            to: highest,
            how: How::Highest,
        },
        Some(free) => Climbed {
            to: free,
            how: How::NextDown { highest },
        },
        None => Climbed {
            to: highest,
            how: How::Waits,
        },
    })
}

/// Whether no route of `route`'s kind was refused on the task through its exit.
fn not_refused_through(route: &Route<'_>, course: &Course) -> bool {
    !course.refused_through(&route.kind.scraper, route.exit_id())
}

impl Climbed<'_> {
    /// Whether the climb takes `route`.
    pub(super) fn takes(&self, route: &Route<'_>, course: &Course) -> bool {
        route.kind.scraper == self.to.scraper
            && (!matches!(self.how, How::OtherExit) || not_refused_through(route, course))
    }

    /// Why the route climbed to is chosen, its `expectation` said after.
    pub(super) fn because(&self, refused: &Refused, expectation: &str) -> String {
        let from = format!(
            "the site refused {} ({})",
            refused.scraper,
            refused.state.as_str()
        );
        match self.how {
            How::Highest => format!(
                "{from}: the highest kind above it on the ladder with a free place, {expectation}"
            ),
            How::NextDown { highest } => format!(
                "{from}: {}, the highest kind above it on the ladder, has no free place; \
                 the next one down that has one, {expectation}",
                highest.scraper
            ),
            How::Waits => format!(
                "{from}: no kind above it on the ladder has a free place; the highest, \
                 which waits for its place, {expectation}"
            ),
            How::OtherExit => format!(
                "{from}: no kind above it on the ladder is left; the same kind, through an \
                 exit none of its routes was refused through, {expectation}"
            ),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/climb.rs"]
mod tests;
