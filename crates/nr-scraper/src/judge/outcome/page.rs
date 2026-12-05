//! What a judgement asks of the tool that runs the page.

use nr_shared::model::Means;

use crate::judge::judging::judgement::Judgement;
use crate::judge::seed::Passes;

impl Judgement {
    /// The page's content is not all there.
    pub fn is_incomplete(&self) -> bool {
        self.means == Means::Incomplete
    }

    /// The page is a check put before the page asked for.
    pub fn is_challenge(&self) -> bool {
        self.means == Means::Challenged
    }

    /// Whether a page so judged (`None`: whole) opened to the visitor.
    pub fn opens_page(judgement: Option<&Judgement>) -> bool {
        judgement.is_none_or(|j| j.is_incomplete() || j.own_requests)
    }

    /// A challenge that clears with no hand on the page.
    pub fn clears_unattended(&self) -> bool {
        self.is_challenge()
            && self
                .check
                .as_ref()
                .is_some_and(|c| c.passes == Passes::Unattended)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/outcome/page.rs"]
mod tests;
