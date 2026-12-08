//! What a task that is not set to end still waits on: where its steps and parses stand in their
//! pools, said for its failure.

use super::{TaskSnapshot, Tasks, item_id};
use crate::error::chain;
use crate::model::{ParseSpec, StepId, TaskId, WaitedOn};
use crate::pool::{self, ItemState};

impl Tasks {
    /// Where the task's steps that have neither reported nor been given up stand in their pools.
    pub async fn in_pool(
        &self,
        id: TaskId,
        snapshot: &TaskSnapshot,
    ) -> Vec<(StepId, Result<ItemState, String>)> {
        let steps: Vec<(StepId, String, String)> = unreported(snapshot)
            .into_iter()
            .map(|(step, pool)| (step, pool, item_id(id, step)))
            .collect();
        let states = self.states_of(id, &steps).await;
        let mut out: Vec<(StepId, Result<ItemState, String>)> =
            steps.iter().map(|(step, _, _)| *step).zip(states).collect();
        out.sort_by_key(|(step, _)| *step);
        out
    }

    /// What a task that is not set to end was still waiting on, said for its failure.
    pub(super) async fn pending(
        &self,
        snapshot: &TaskSnapshot,
        task_item: Option<ItemState>,
    ) -> (WaitedOn, String) {
        let id = snapshot.spec.id;
        // A parse task has no plan: its parses were set as it was made.
        let parsing = snapshot.winner.is_some() || !snapshot.parses.is_empty();
        if snapshot.plan.is_none() && !parsing {
            let what = match task_item {
                Some(ItemState::Open) => "before a planner took it",
                Some(ItemState::Claimed) => "while a planner was planning it",
                Some(ItemState::Absent) | None => "before it was planned",
            };
            return (WaitedOn::Planner, what.to_string());
        }
        match task_item {
            Some(ItemState::Open) => {
                return (
                    WaitedOn::Planner,
                    "after it was handed back, before a planner took it again".to_string(),
                );
            }
            Some(ItemState::Claimed) => {
                return (
                    WaitedOn::Planner,
                    "while a planner was weighing it".to_string(),
                );
            }
            Some(ItemState::Absent) | None => {}
        }
        let mut said = Vec::new();
        let mut waited = None;
        if parsing {
            let out: Vec<&ParseSpec> = snapshot
                .parses
                .iter()
                .filter(|p| p.record.is_none())
                .map(|p| &p.spec)
                .collect();
            let items: Vec<(StepId, String, String)> = out
                .iter()
                .map(|p| (p.step_id, pool::parses(&p.parser), item_id(id, p.step_id)))
                .collect();
            let states = self.states_of(id, &items).await;
            for (parse, at) in out.into_iter().zip(states) {
                let parser = &parse.parser;
                let of = match snapshot.winner {
                    Some(_) => format!("the parse of step {}", parse.step_id),
                    None => "the parse of the uploaded file".to_string(),
                };
                said.push(match at {
                    Ok(ItemState::Open) => {
                        format!("{of} waiting for a parser of type {parser}")
                    }
                    Ok(ItemState::Claimed) => format!("{of} running on parser {parser}"),
                    Ok(ItemState::Absent) => {
                        format!("{of} by parser {parser} done without its record reaching the task")
                    }
                    Err(why) => format!("{of} by parser {parser} ({why})"),
                });
                waited.get_or_insert(WaitedOn::Parser {
                    parser: parser.clone(),
                });
            }
        } else if let Some(plan) = &snapshot.plan {
            for (id, at) in self.in_pool(id, snapshot).await {
                let Some(step) = plan.step(id) else {
                    continue;
                };
                let kind = step.scraper.clone();
                let (on, what) = match at {
                    Ok(ItemState::Open) => (
                        WaitedOn::Scraper {
                            scraper: kind.clone(),
                        },
                        format!("step {id} waiting for a scraper of kind {kind}"),
                    ),
                    Ok(ItemState::Claimed) => (
                        WaitedOn::Step {
                            scraper: kind.clone(),
                        },
                        format!("step {id} running on {kind}"),
                    ),
                    Ok(ItemState::Absent) => (
                        WaitedOn::Step {
                            scraper: kind.clone(),
                        },
                        format!("step {id} on {kind} done without its report reaching the task"),
                    ),
                    Err(why) => (
                        WaitedOn::Step {
                            scraper: kind.clone(),
                        },
                        format!("step {id} on {kind} ({why})"),
                    ),
                };
                waited.get_or_insert(on);
                said.push(what);
            }
        }
        match waited {
            Some(on) => (on, format!("with {}", said.join(", "))),
            None if snapshot.winner.is_some() => (
                WaitedOn::Planner,
                "with its winning step and its parses recorded, before a planner ended it"
                    .to_string(),
            ),
            None if parsing => (
                WaitedOn::Planner,
                "with its parses recorded, before a planner ended it".to_string(),
            ),
            None => (
                WaitedOn::Planner,
                "with its steps ended and none set after them".to_string(),
            ),
        }
    }

    /// Where each of `items` stands, in their order: for those of a pool that cannot be read, why.
    async fn states_of(
        &self,
        id: TaskId,
        items: &[(StepId, String, String)],
    ) -> Vec<Result<ItemState, String>> {
        let mut out: Vec<Option<Result<ItemState, String>>> = vec![None; items.len()];
        let mut pools: Vec<&str> = items.iter().map(|(_, pool, _)| pool.as_str()).collect();
        pools.sort_unstable();
        pools.dedup();
        for name in pools {
            let at: Vec<usize> = (0..items.len()).filter(|i| items[*i].1 == name).collect();
            let ids: Vec<String> = at.iter().map(|i| items[*i].2.clone()).collect();
            match self.backend.states(name, &ids).await {
                Ok(states) => {
                    for (i, state) in at.into_iter().zip(states) {
                        out[i] = Some(Ok(state));
                    }
                }
                Err(err) => {
                    tracing::error!(task_id = %id, pool = name, error = %chain(&err), "a pool was not read: its items' states are unknown");
                    let why = format!("the pool {name} was not read: {}", chain(&err));
                    for i in at {
                        out[i] = Some(Err(why.clone()));
                    }
                }
            }
        }
        out.into_iter()
            .map(|state| state.unwrap_or_else(|| Err("its pool did not say".to_string())))
            .collect()
    }
}

/// The task's steps that have not reported and were not given up, with their pools.
pub(super) fn unreported(snapshot: &TaskSnapshot) -> Vec<(StepId, String)> {
    let Some(plan) = &snapshot.plan else {
        return Vec::new();
    };
    plan.steps
        .iter()
        .filter(|step| !snapshot.attempts.iter().any(|a| a.step_id == step.id))
        .filter(|step| !snapshot.given_up.iter().any(|g| g.step_id == step.id))
        .map(|step| (step.id, pool::steps(&step.scraper)))
        .collect()
}
