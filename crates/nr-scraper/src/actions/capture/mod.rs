//! The snapshots a request's `capture` actions take ([`nr_shared::model::Action::Capture`]).

use bytes::Bytes;
use tokio::time::Instant;

use crate::actions::page::{Page, PageError};

/// One capture's snapshot: the page's HTML as it stood, UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The capture's name.
    pub name: String,
    /// The page's HTML, its frames read into it.
    pub html: Bytes,
}

/// The snapshots a step's actions took, and what each read of its page is given.
#[derive(Debug)]
pub struct Snapshots {
    most: usize,
    until: Instant,
    taken: Vec<Snapshot>,
}

impl Snapshots {
    /// None taken yet; each read of the page reads its frames within `most` bytes of traffic by
    /// `until`.
    pub fn new(most: usize, until: Instant) -> Self {
        Self {
            most,
            until,
            taken: Vec::new(),
        }
    }

    /// The page read as it stands, by `deadline` at the latest, and kept as the capture `name`'s
    /// snapshot.
    pub(crate) async fn take(
        &mut self,
        page: &dyn Page,
        name: &str,
        deadline: Instant,
    ) -> Result<(), PageError> {
        let html = page.snapshot(self.most, self.until.min(deadline)).await?;
        self.taken.push(Snapshot {
            name: name.to_string(),
            html,
        });
        Ok(())
    }

    /// The snapshots taken, in the order taken.
    pub fn into_taken(self) -> Vec<Snapshot> {
        self.taken
    }
}
