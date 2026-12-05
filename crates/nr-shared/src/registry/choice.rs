//! Which registered kinds serve a request, in order ([`Snapshot::serving`]).

use serde::Deserialize;

use super::Snapshot;
use crate::model::{Feature, Format, ScraperKind, Verb};

/// `planner.ladder`: the kinds that serve user requests, in one order across classes, the lightest
/// first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Ladder(pub Vec<ScraperKind>);

impl Ladder {
    /// A kind's place on the ladder (its first, from the foot), or `None` when the ladder does not
    /// list it.
    pub fn rung(&self, kind: &ScraperKind) -> Option<usize> {
        self.0.iter().position(|listed| listed == kind)
    }
}

/// What a step needs of the kind that runs it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Needs<'a> {
    /// Features the kind must have declared.
    pub features: &'a [Feature],
    /// Action verbs the kind must run.
    pub verbs: &'a [Verb],
    /// Formats a step on the kind must be able to deliver (itself, or through a registered parser).
    pub formats: &'a [Format],
}

impl Snapshot {
    /// The registered kinds the ladder lists that can serve `needs`, in its order, each once (see
    /// the module).
    pub fn serving(&self, needs: Needs<'_>, ladder: &Ladder) -> Vec<ScraperKind> {
        let mut order: Vec<ScraperKind> = Vec::new();
        for kind in &ladder.0 {
            let able = self.class_of(kind).is_some() && self.kind_supports(kind, needs);
            if able && !order.contains(kind) {
                order.push(kind.clone());
            }
        }
        order
    }
}

#[cfg(test)]
#[path = "../../tests/unit/registry/choice.rs"]
mod tests;
