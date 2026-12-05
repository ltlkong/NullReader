//! How much a page loads and waits for, by what its step delivers and how much it loads.

use nr_shared::model::{Delivers, Loads};

use crate::judge::RequestKind;

/// What every page leaves out, a picture or not.
const PLAYED: [RequestKind; 1] = [RequestKind::Media];

/// What a page draws and only its picture shows.
const DRAWN: [RequestKind; 2] = [RequestKind::Image, RequestKind::Font];

/// What a page that loads the least leaves out.
const LEAST_LEAVES_OUT: [RequestKind; 4] = [
    RequestKind::Image,
    RequestKind::Media,
    RequestKind::Font,
    RequestKind::Prefetch,
];

/// What a page of this kind of step loads and waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Load {
    /// Wait for the page to be ready; otherwise end at the first document that is parsed and no
    /// challenge.
    pub ready: bool,
    /// Run the step's own actions (its request's) once what is to be done about the page as judged
    /// is done.
    pub request_actions: bool,
    /// Walk each document the page shows down once it is ready ([`crate::actions::Walk`]), when the
    /// step's request gives no actions.
    pub walks: bool,
    /// Requests the page never sends, whatever its step wants ([`Load::left_out`]).
    pub leaves_out: &'static [RequestKind],
    /// Hand the page over with the frames it shows read into its document
    /// (`LivePage::framed_html`).
    pub frames: bool,
}

impl Load {
    pub(crate) fn of(delivers: Delivers, loads: Loads) -> Self {
        let page = delivers == Delivers::Page;
        Load {
            ready: page,
            request_actions: page,
            walks: page,
            leaves_out: match loads {
                Loads::Whole => &PLAYED,
                Loads::Least => &LEAST_LEAVES_OUT,
            },
            frames: page,
        }
    }

    /// The requests the page never sends.
    pub(crate) fn left_out(&self, pictured: bool) -> Vec<RequestKind> {
        let mut left_out = self.leaves_out.to_vec();
        if !pictured {
            for kind in DRAWN {
                if !left_out.contains(&kind) {
                    left_out.push(kind);
                }
            }
        }
        left_out
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/drive/load.rs"]
mod tests;
