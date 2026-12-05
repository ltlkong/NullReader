//! A document the judge could not judge ([`Unjudged`]).

use nr_shared::model::{Failure, FailureReason};

use crate::judge::judging::judgement::Unjudged;

/// The failure of a step whose document could not be judged.
pub fn unjudged(unjudged: &Unjudged) -> Failure {
    Failure::new(FailureReason::Engine, unjudged.to_string())
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/outcome/unjudged.rs"]
mod tests;
