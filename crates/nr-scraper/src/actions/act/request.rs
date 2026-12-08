//! A step's own actions, run in order, as far as the next `judge`.

use std::sync::Arc;

use nr_shared::model::{Action, Failure, FailureReason, LoopRun};
use tokio::time::Instant;

use super::capture::{Snapshot, Snapshots};
use super::{Acting, Done};
use crate::actions::page::{Acts, Page};
use crate::actions::run::{self, Place, Ran, Sight};

/// A step's actions as they run: where they stand, the snapshots they took and how each loop went.
/// A `judge` among them hands the page back to its engine, which waits until it is ready and
/// judges it; the actions go on from where they stand once the page is whole.
#[derive(Debug)]
pub struct Requested<'a> {
    actions: &'a [Action],
    /// The id of the site actions they are, none for a request's own.
    site_actions: Option<&'a str>,
    snapshots: Snapshots,
    /// What is told as each of their acts begins.
    acts: Arc<dyn Acts>,
    /// The next action to run, by its index.
    next: usize,
    /// The loop the next action is in, as it has gone so far.
    looping: Option<Looping>,
    /// How each loop went, in their order.
    loops: Vec<LoopRun>,
}

/// A loop under way: how it has gone, its turn, and the next of its actions.
#[derive(Debug)]
struct Looping {
    went: LoopRun,
    turn: u32,
    at: usize,
}

/// Where a step's actions stopped ([`Acting::request`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requesting {
    /// At a `judge`: the page is to be judged once it is ready, then the actions go on.
    Judge,
    /// Every action ran.
    Done,
}

impl<'a> Requested<'a> {
    /// A step's `actions`, the site actions `site_actions` names (none: the request's own), not yet
    /// run, their captures taken into `snapshots`, each of their acts told to `acts` as it begins.
    pub fn new(
        actions: &'a [Action],
        site_actions: Option<&'a str>,
        snapshots: Snapshots,
        acts: Arc<dyn Acts>,
    ) -> Self {
        Self {
            actions,
            site_actions,
            snapshots,
            acts,
            next: 0,
            looping: None,
            loops: Vec::new(),
        }
    }

    /// The snapshots taken and how each loop went, in their order: a loop the step ended in, at a
    /// `judge` whose page was not whole, with the turns it ran whole and where it ended.
    pub fn into_taken(mut self) -> (Vec<Snapshot>, Vec<LoopRun>) {
        if let Some(Looping { mut went, turn, at }) = self.looping.take() {
            let place = Place::looped(went.action, at.saturating_sub(1), turn);
            went.ended = Some(format!(
                "the page judged at action {place} judge ended the step"
            ));
            self.loops.push(went);
        }
        (self.snapshots.into_taken(), self.loops)
    }
}

impl Acting {
    /// Runs a step's actions on `page` in order from where they stand, each bounded by `deadline`,
    /// waiting for targets while the page is active (`sight`), as far as the next `judge` or their
    /// end. A loop runs its actions turn after turn, until a turn meets an action whose target the
    /// page lacks or its `times` turns ran, its last turn ending at its last `capture`.
    ///
    /// # Errors
    /// The [`Failure`] of the first failing action.
    pub async fn request(
        &self,
        page: &mut dyn Page,
        sight: &mut dyn Sight,
        requested: &mut Requested<'_>,
        deadline: Instant,
    ) -> Result<Requesting, Failure> {
        let misfit = match requested.site_actions {
            Some(_) => FailureReason::SiteActionMisfit,
            None => FailureReason::ActionMisfit,
        };
        let ran = self
            .requested(page, sight, requested, misfit, deadline)
            .await;
        ran.map_err(|mut failure| {
            if let Some(id) = requested.site_actions {
                failure.message = format!("the site actions {id}: {}", failure.message);
            }
            failure
        })
    }

    /// [`Acting::request`], an action that does not fit the page failing as `misfit`.
    async fn requested(
        &self,
        page: &mut dyn Page,
        sight: &mut dyn Sight,
        requested: &mut Requested<'_>,
        misfit: FailureReason,
        deadline: Instant,
    ) -> Result<Requesting, Failure> {
        let actions = requested.actions;
        while let Some(action) = actions.get(requested.next) {
            let index = requested.next;
            let last = index + 1 == actions.len();
            let Action::Loop {
                times,
                actions: body,
            } = action
            else {
                requested.next += 1;
                if matches!(action, Action::Judge {}) {
                    return Ok(Requesting::Judge);
                }
                let place = Place::of(index);
                let own = run::Own {
                    snapshots: &mut requested.snapshots,
                    acts: &requested.acts,
                };
                let runs = run::Runs::Request(own);
                run::action(page, sight, place, action, misfit, runs, deadline).await?;
                if !leads_nowhere(action) || last {
                    self.let_go(page, None, &Done::default()).await;
                }
                continue;
            };
            let looping = requested.looping.get_or_insert(Looping {
                went: LoopRun {
                    action: index,
                    turns: 0,
                    ended: None,
                },
                turn: 1,
                at: 0,
            });
            // The last turn ends at its last capture: what follows one in a turn only leads to the
            // next turn's page, and no turn follows the last.
            let last_turn = body
                .iter()
                .rposition(|step| matches!(step, Action::Capture { .. }))
                .map_or(&body[..], |capture| &body[..=capture]);
            let ended = 'turns: loop {
                if looping.turn > *times {
                    break None;
                }
                let turn = if looping.turn == *times {
                    last_turn
                } else {
                    &body[..]
                };
                while let Some(step) = turn.get(looping.at) {
                    let place = Place::looped(index, looping.at, looping.turn);
                    looping.at += 1;
                    if matches!(step, Action::Judge {}) {
                        return Ok(Requesting::Judge);
                    }
                    let own = run::Own {
                        snapshots: &mut requested.snapshots,
                        acts: &requested.acts,
                    };
                    let runs = run::Runs::Request(own);
                    let ran = run::action(page, sight, place, step, misfit, runs, deadline).await?;
                    if let Ran::Lacked(why) = ran {
                        let action = step.describe();
                        break 'turns Some(format!("action {place} {action} ended it: {why}"));
                    }
                    if !leads_nowhere(step) {
                        self.let_go(page, None, &Done::default()).await;
                    }
                }
                looping.went.turns = looping.turn;
                looping.turn += 1;
                looping.at = 0;
            };
            let mut went = requested.looping.take().expect("the loop under way").went;
            went.ended = ended;
            requested.loops.push(went);
            requested.next += 1;
            if last {
                self.let_go(page, None, &Done::default()).await;
            }
        }
        Ok(Requesting::Done)
    }
}

/// Whether nothing is held for `action` to let go of when another follows it: it takes the page
/// nowhere.
fn leads_nowhere(action: &Action) -> bool {
    matches!(
        action,
        Action::Scroll { .. } | Action::Move { .. } | Action::Capture { .. }
    )
}
