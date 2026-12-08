//! The judge's set and the action programs as a scraper holds them: one taker of both kinds, since
//! each is taken only while the programs and the solver units name what the judge's set declares.

use async_trait::async_trait;
use nr_shared::seed::{Following, SeedKind, SeedStore, Take};

use crate::actions::seed::ActionSeed;
use crate::actions::{Programs, Set, Solvers};
use crate::judge::seed::JudgeSeed;
use crate::judge::{Compiled, Judge};

/// Whether the action `programs` and the engine's solver units name only kinds of check and vendors
/// the judge's `set` declares ([`crate::actions::check_names`]).
pub(super) fn names(set: &Compiled, programs: &Set, solvers: &Solvers) -> Result<(), String> {
    crate::actions::check_names(
        programs,
        solvers,
        |c| set.declares_check(c),
        |v| set.declares_vendor(v),
    )
}

/// The judge's set and the action programs in use, following both kinds. A change of either reads
/// both: the newest sets of each that check are taken together when they name each other right,
/// else neither, and sets so refused are read again at the next change of either kind.
pub(super) struct JudgeAndPrograms<S> {
    judge_sets: Following<JudgeSeed, S>,
    program_sets: Following<ActionSeed, S>,
    judge: Judge,
    programs: Programs,
    solvers: Solvers,
}

impl<S: SeedStore> JudgeAndPrograms<S> {
    /// Following the sets of both kinds in `store`, the judge's in use at `judge_version` in
    /// `judge`, the programs' at `programs_version` in `programs`, beside the engine's `solvers`.
    pub(super) fn new(
        store: S,
        (judge, judge_version): (Judge, Option<String>),
        (programs, programs_version): (Programs, Option<String>),
        solvers: Solvers,
    ) -> Self
    where
        S: Clone,
    {
        Self {
            judge_sets: Following::new(store.clone(), judge_version),
            program_sets: Following::new(store, programs_version),
            judge,
            programs,
            solvers,
        }
    }
}

#[async_trait]
impl<S: SeedStore> Take for JudgeAndPrograms<S> {
    fn takes(&self, kind: &str) -> bool {
        kind == JudgeSeed::NAME || kind == ActionSeed::NAME
    }

    async fn take(&mut self) {
        let judge = self.judge_sets.changed().await;
        let programs = self.program_sets.changed().await;
        if judge.is_none() && programs.is_none() {
            return;
        }
        let (set_now, programs_now) = (self.judge.set(), self.programs.now());
        let set = judge.as_ref().map_or(&*set_now, |new| new.held());
        let set_programs = programs.as_ref().map_or(&*programs_now, |new| new.held());
        if let Err(why) = names(set, set_programs, &self.solvers) {
            tracing::error!(
                judge_in_use = ?self.judge_sets.taken(),
                actions_in_use = ?self.program_sets.taken(),
                judge_changed = judge.is_some(),
                actions_changed = programs.is_some(),
                %why,
                "seed sets changed but the programs or the solver units name what the judge's set \
                 does not declare: neither is taken; the ones in use stay, and these are read again \
                 at the next change of either kind"
            );
            return;
        }
        if let Some(new) = judge {
            self.judge.replace(self.judge_sets.accept(new));
        }
        if let Some(new) = programs {
            self.programs.replace(self.program_sets.accept(new));
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/runtime/app/seeds.rs"]
mod tests;
