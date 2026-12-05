//! What a crawl's or a map's children brought, read from the worker's storage by their storage keys
//! before a turn decides.

use futures::future::try_join_all;
use nr_shared::model::Format;
use serde::Deserialize;

use super::SiteWalkError;
use super::running::{Heard, LinkRead, Pending};
use crate::services::child_files::{Files, read};
use crate::services::sitemaps::{FileEnd, FileRead};

/// A page's links, as the links format writes them.
#[derive(Deserialize)]
struct PageLinks {
    links: Vec<LinkRead>,
}

/// Reads what each child that ended brought, all at once, in the order given.
///
/// # Errors
/// [`SiteWalkError::Read`] when an artifact cannot be read or is not of its format's shape.
pub(super) async fn hear(
    files: &dyn Files,
    pending: Vec<Pending>,
    links: &Format,
    sitemap: &Format,
) -> Result<Vec<Heard>, SiteWalkError> {
    try_join_all(pending.into_iter().map(|one| async move {
        Ok(match one {
            Pending::Unknown => Heard::Unknown,
            Pending::Page(None) => Heard::Page(Vec::new()),
            Pending::Page(Some(key)) => {
                Heard::Page(read::<PageLinks>(files, &key, links).await?.links)
            }
            Pending::File(Err(failure)) => Heard::File(FileEnd::Failed(failure)),
            Pending::File(Ok(key)) => {
                Heard::File(FileEnd::Read(read::<FileRead>(files, &key, sitemap).await?))
            }
        })
    }))
    .await
}
