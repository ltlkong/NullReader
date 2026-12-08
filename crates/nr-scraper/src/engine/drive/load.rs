//! How much a page loads and waits for, by what its step delivers and how much it loads.

use nr_shared::model::{Delivers, Loads};

use crate::judge::RequestKind;

/// What every page leaves out, a picture or not.
const PLAYED: [RequestKind; 1] = [RequestKind::Media];

/// What a page draws and only its picture shows: its images. Never its fonts: the page lays its
/// text out by them and sees one that failed to load, as no person's browser shows it.
const DRAWN: [RequestKind; 1] = [RequestKind::Image];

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
    /// The step delivers the page. Then its page is waited for until ready (else the first
    /// document that is parsed and no challenge ends the wait), its request's own actions run once
    /// what is to be done about the page as judged is done, each document it shows is walked down
    /// once ready ([`crate::actions::Walk`]) when the request gives no actions, and it is handed
    /// over with the frames it shows read into its document (`LivePage::framed_html`). A step for a
    /// session or a reply does none of these: an earn needs only its challenge solved.
    pub delivers_page: bool,
    /// Requests the page never sends, whatever its step wants ([`Load::left_out`]).
    pub leaves_out: &'static [RequestKind],
    /// Send nothing to another site than the document asking for it (a sister site by brand and
    /// a shared hosting domain's host counted as its own), but an anti-bot vendor's request; the main document always goes
    /// ([`crate::judge::Interception::is_another_site`]).
    pub own_site_only: bool,
}

impl Load {
    pub(crate) fn of(delivers: Delivers, loads: Loads) -> Self {
        Load {
            delivers_page: delivers == Delivers::Page,
            leaves_out: match loads {
                Loads::Whole => &PLAYED,
                Loads::Least => &LEAST_LEAVES_OUT,
            },
            own_site_only: loads == Loads::Least,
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
