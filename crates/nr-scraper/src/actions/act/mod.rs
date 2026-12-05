//! Acting on a page as the judge sees it.

use std::collections::HashSet;

use nr_shared::model::{Action, Failure, FailureReason, Verb};
use tokio::time::Instant;

use crate::actions::capture::Snapshots;
use crate::actions::page::{Page, PageError};
use crate::actions::program::{Programs, Seen, Set};
use crate::actions::run::{Sight, first_present};
use crate::actions::solve::{Given, Outside, Solvers};

/// The programs and the solver units an engine acts with.
#[derive(Debug, Clone, Default)]
pub struct Acting {
    programs: Programs,
    solvers: Solvers,
}

/// What a step has acted with so far.
#[derive(Debug, Default)]
pub struct Done {
    programs: HashSet<String>,
    /// The units that acted, by their place among the engine's.
    units: HashSet<usize>,
    /// The kinds of check a unit acted on.
    checks: HashSet<String>,
}

/// What [`Acting::on`] did.
#[derive(Debug)]
pub enum Act {
    /// Nothing is to be done about the page as it was seen.
    Nothing,
    /// Which program is the page's could not be read of it.
    Unread(PageError),
    /// The program `id` ran, with this outcome: the page is to be judged again.
    Program {
        /// The program's id.
        id: String,
        /// How the program ended: done, or the failure of the action that ended it.
        outcome: Result<(), Failure>,
    },
    /// The next unit for checks of kind `check` ran, with this outcome: the page is to be judged
    /// again.
    Solver {
        /// The kind of check the unit acted on.
        check: String,
        /// The unit asked an outside service ([`Outside`]).
        outside: bool,
        /// How the unit ended: done, or why it failed.
        outcome: Result<(), Failure>,
    },
}

impl Done {
    /// A unit acted on a check of kind `check` in this step.
    pub fn answered(&self, check: &str) -> bool {
        self.checks.contains(check)
    }
}

impl Acting {
    /// Acting with `programs` and the solver units `solvers`.
    pub fn new(programs: Programs, solvers: Solvers) -> Self {
        Self { programs, solvers }
    }

    /// The programs acted by.
    pub fn programs(&self) -> &Programs {
        &self.programs
    }

    /// Whether a unit is still to act on a check of kind `check` in a step that has done `done` and
    /// `may_ask` an outside service or not.
    pub fn solves(&self, check: &str, done: &Done, may_ask: bool) -> bool {
        self.solvers.next(check, &done.units, may_ask).is_some()
    }

    /// Let what the units' document scripts hold of the document `page` shows go on as the page
    /// made it.
    pub async fn let_go(&self, page: &dyn Page, check: Option<&str>, done: &Done) -> bool {
        let mut went = false;
        for (at, unit) in self.solvers.holding() {
            let keeps =
                check.is_some_and(|c| self.solvers.is_for(at, c)) && !done.units.contains(&at);
            if !keeps && unit.let_go(page).await {
                went = true;
            }
        }
        went
    }

    /// Runs a step's `actions` on `page` in order, each bounded by `deadline`, waiting for targets
    /// while the page is active (`sight`).
    ///
    /// # Errors
    /// The [`Failure`] of the first failing action.
    pub async fn request(
        &self,
        page: &mut dyn Page,
        sight: &mut dyn Sight,
        actions: &[Action],
        site_actions: Option<&str>,
        snapshots: &mut Snapshots,
        deadline: Instant,
    ) -> Result<(), Failure> {
        let misfit = match site_actions {
            Some(_) => FailureReason::SiteActionMisfit,
            None => FailureReason::ActionMisfit,
        };
        for (index, action) in actions.iter().enumerate() {
            let run = crate::actions::run::action(
                page, sight, index, action, misfit, snapshots, deadline,
            );
            if let Err(mut failure) = run.await {
                if let Some(id) = site_actions {
                    failure.message = format!("the site actions {id}: {}", failure.message);
                }
                return Err(failure);
            }
            let leads_nowhere = matches!(
                action,
                Action::Scroll { .. } | Action::Move { .. } | Action::Capture { .. }
            );
            if !leads_nowhere || index + 1 == actions.len() {
                self.let_go(page, None, &Done::default()).await;
            }
        }
        Ok(())
    }

    /// Act on `page`, seen as `seen` and through `sight`, with what a page running `can` can do,
    /// for a step for `country` (its task's market), by `deadline` (see the module).
    #[expect(
        clippy::too_many_arguments,
        reason = "what a page is acted on with, each its own: no group of them travels together"
    )]
    pub async fn on(
        &self,
        page: &mut dyn Page,
        sight: &mut dyn Sight,
        seen: Seen<'_>,
        can: &[Verb],
        country: &str,
        done: &mut Done,
        deadline: Instant,
        outside: Option<Outside<'_>>,
    ) -> Act {
        let set = self.programs.set();
        let candidates: Vec<_> = set
            .matching(&seen, can)
            .filter(|r| !done.programs.contains(&r.program.id))
            .collect();
        if !candidates.is_empty() {
            let present: Vec<Option<&str>> = candidates
                .iter()
                .map(|r| r.program.on.present.as_deref())
                .collect();
            let found = match page.read(&first_present(&present)).await {
                Ok(found) => found,
                Err(err) => return Act::Unread(err),
            };
            // The index of the first present, -1 when none is.
            let ready = match found.as_i64() {
                Some(-1) => None,
                Some(i) => match usize::try_from(i).ok().and_then(|i| candidates.get(i)) {
                    Some(ready) => Some(ready),
                    None => return Act::Unread(not_an_index(&found)),
                },
                None => return Act::Unread(not_an_index(&found)),
            };
            if let Some(ready) = ready {
                let id = ready.program.id.clone();
                done.programs.insert(id.clone());
                let steps = ready.steps(country);
                let outcome =
                    crate::actions::run::program(page, sight, &steps, country, deadline).await;
                return Act::Program { id, outcome };
            }
        }
        if let Some(check) = seen.check
            && let Some((at, unit)) = self.solvers.next(check, &done.units, outside.is_some())
        {
            done.units.insert(at);
            done.checks.insert(check.to_string());
            let (given, until) = match outside {
                Some(outside) if unit.asks_outside() => {
                    (Given { exit: outside.exit }, outside.deadline)
                }
                _ => (Given::default(), deadline),
            };
            let outcome = unit.solve(page, check, seen.drawn_in, given, until).await;
            return Act::Solver {
                check: check.to_string(),
                outside: unit.asks_outside(),
                outcome,
            };
        }
        Act::Nothing
    }
}

/// Checks that programs in `set` and units in `solvers` only name check kinds and vendors the
/// judge's seed declares (`check`, `vendor`).
///
/// # Errors
/// A message naming the first program or unit with an undeclared check kind or vendor.
pub fn check_names(
    set: &Set,
    solvers: &Solvers,
    check: impl Fn(&str) -> bool,
    vendor: impl Fn(&str) -> bool,
) -> Result<(), String> {
    for program in set.programs() {
        if let Some(c) = &program.on.check
            && !check(c)
        {
            return Err(format!(
                "program {:?} is on the kind of check {c:?}, which the judge's seed does not declare",
                program.id
            ));
        }
        if let Some(v) = &program.on.vendor
            && !vendor(v)
        {
            return Err(format!(
                "program {:?} is on the vendor {v:?}, which the judge's seed does not declare",
                program.id
            ));
        }
    }
    match solvers.checks().find(|c| !check(c)) {
        Some(c) => Err(format!(
            "a solver unit for the kind of check {c:?}: the judge's seed does not declare it"
        )),
        None => Ok(()),
    }
}

/// A reading of which program is the page's that is no index of one.
fn not_an_index(found: &serde_json::Value) -> PageError {
    PageError::Tool(format!("which program is the page's was answered {found}"))
}

#[cfg(test)]
#[path = "../../../tests/unit/actions/act/mod.rs"]
mod tests;
