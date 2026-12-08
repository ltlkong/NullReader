//! What keeps the judge from judging a document ([`Unjudged`]), and the failure that is.

use nr_shared::model::{Failure, FailureReason};

/// Why a document was not judged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unjudged {
    /// The tokenizer could not read the document's markup on.
    #[error("the document's markup could not be tokenized: {0}")]
    Tokenizer(String),
    /// A rule's expression could not be evaluated of the parsed document.
    #[error("rule `{rule}`: its expression could not be evaluated: {problem}")]
    Expression {
        /// The rule's id.
        rule: String,
        /// Why it could not be evaluated.
        problem: String,
    },
    /// What the page's browser drew of it cannot be lined up with the parse of its HTML.
    #[error("what the browser drew of the page cannot be lined up with its HTML: {0}")]
    Drawing(String),
    /// A rule reads an address that the URL cleaning rules refuse.
    #[error("rule `{rule}`: an address it reads could not be cleaned: {problem}")]
    Address {
        /// The rule's id.
        rule: String,
        /// Why the address could not be cleaned.
        problem: String,
    },
}

/// The failure of a step whose document could not be judged.
pub fn unjudged(unjudged: &Unjudged) -> Failure {
    Failure::new(FailureReason::Engine, unjudged.to_string())
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/outcome/unjudged.rs"]
mod tests;
