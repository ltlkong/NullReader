//! The site walk: a crawl's or map's turns, each one's own rules (`crawl`, `map`), over the scope,
//! robots.txt and the sitemaps.

pub(crate) mod crawl;
pub(crate) mod map;
pub(crate) mod robots;
pub(crate) mod running;
/// The crawl and map stand-ins shared by their modules' tests and the intake's.
#[cfg(test)]
#[path = "../../../tests/support/services/site_walk/mod.rs"]
pub(crate) mod sample;
pub(crate) mod scope;
pub(crate) mod sitemaps;

use std::sync::Arc;

use async_trait::async_trait;
use futures::future::try_join_all;
use nr_shared::model::{Format, Selectors, TaskSpec, TaskTypeSpec};
use nr_shared::tasks::TaskSnapshot;
use serde::Deserialize;
use url::Url;

use self::crawl::Patterns;
use self::map::MAP;
use self::running::{Decided, Heard, LinkRead, Pending, Rules, Running, Walked};
use self::sitemaps::{FileEnd, FileRead};
use crate::services::parent::files::{self, Files};
use crate::services::parent::{
    Child, Closed, Cut, Delivered, Making, Over, ParentError, ParentTurns, Turn, Turned,
};

/// What a parent's children are asked for besides its request's own formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reads {
    /// A page is asked for its links (`planner.formats.links`).
    pub links: bool,
    /// The site's robots.txt or its sitemap files are read.
    pub files: bool,
}

/// What the children of a parent of `kind`, starting at `start` within `under` (none: the whole
/// site), are asked for besides its request's formats.
pub(crate) fn reads(kind: &TaskTypeSpec, start: &Url, under: Option<&Url>) -> Reads {
    match kind {
        TaskTypeSpec::Crawl(request) => crawl::reads(request, start, under),
        TaskTypeSpec::Map(request) => map::reads(request),
        TaskTypeSpec::Scrape
        | TaskTypeSpec::Search(_)
        | TaskTypeSpec::Batch(_)
        | TaskTypeSpec::Parse(_) => Reads {
            links: false,
            files: false,
        },
    }
}

/// Plans parents' children: what it reads and writes by, held for every turn.
#[derive(Clone)]
pub(crate) struct SiteWalkService {
    /// Where the children's artifacts are read and a map's list written.
    files: Arc<dyn Files>,
    /// What every child is made by, every address written by.
    making: Making,
    /// The format a page's links are read by (`planner.formats.links`).
    links: Format,
    /// The format a sitemap file's addresses are read by (`planner.formats.sitemap`).
    sitemap: Format,
}

impl std::fmt::Debug for SiteWalkService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SiteWalkService")
            .field("making", &self.making)
            .field("links_format", &self.links)
            .field("sitemap_format", &self.sitemap)
            .finish_non_exhaustive()
    }
}

impl SiteWalkService {
    /// The site walk, reading and writing in `files`, its children made by `making`, reading a
    /// page's links by the links format and a sitemap file's addresses by the sitemap format, each
    /// as the planner's config names it.
    pub(crate) fn new(
        files: Arc<dyn Files>,
        making: Making,
        links: Format,
        sitemap: Format,
    ) -> Self {
        Self {
            files,
            making,
            links,
            sitemap,
        }
    }

    /// The rules a turn of `spec`'s parent made at `now_ms` decides by.
    fn rules<'a>(&'a self, spec: &'a TaskSpec, patterns: &'a Patterns, now_ms: u64) -> Rules<'a> {
        Rules {
            spec,
            links: &self.links,
            sitemap: &self.sitemap,
            writing: self.making.writing(),
            patterns,
            now_ms,
        }
    }

    /// Closes the parent that is `over`: a map's list stored, a crawl's pages, or its failure.
    async fn close(&self, turn: Turn<'_>, over: Over<Walked>) -> Result<Closed, ParentError> {
        let (walked, words) = match over {
            Over::Delivered { delivered, words } => (delivered, words),
            Over::Failed(failure) => return Ok(turn.fails(failure)),
        };
        let delivered = match walked {
            Walked::Pages(pages) => Delivered::Pages(pages),
            Walked::List(list) => {
                let body = serde_json::to_vec(&list).map_err(|source| ParentError::Json {
                    what: "the map's list",
                    source,
                })?;
                let stored = files::store(self.files.as_ref(), turn.spec().id, &MAP, body)
                    .await
                    .map_err(ParentError::Store)?;
                Delivered::List(stored)
            }
        };
        Ok(turn.delivers(delivered, words))
    }
}

#[async_trait]
impl ParentTurns for SiteWalkService {
    async fn turn(&self, task: &TaskSnapshot, now_ms: u64) -> Result<Turned, ParentError> {
        let (mut turn, kept) = Turn::begin::<Running>(task, now_ms)?;
        let spec = turn.spec();
        let patterns = patterns(spec)?;
        let rules = self.rules(spec, &patterns, now_ms);
        let mut new_id = || self.making.new_id();
        let (running, mut made) = match kept {
            Some(running) => (running, Vec::new()),
            None => match Running::begin(&rules, &mut new_id)? {
                Decided::Goes(running, made) => (running, made),
                Decided::Over(over) => return self.close(turn, over).await.map(Turned::Close),
            },
        };
        let pending = running.pending(&rules, &task.child_ends)?;
        let heard = hear(self.files.as_ref(), pending, &self.links, &self.sitemap).await?;
        let cut = turn.cut();
        let ends = task.child_ends.iter().cloned().zip(heard);
        match running.turn(
            &rules,
            ends,
            cut.as_ref(),
            &mut new_id,
            &mut turn.plan.notes,
        )? {
            Decided::Goes(running, more) => {
                made.extend(more);
                let pace_due_at_ms = running.pace_due(&rules);
                let asks = made
                    .iter()
                    .map(|(id, ask)| {
                        Child::of(spec, *id, &ask.addr, ask.formats.clone(), Selectors::new())
                    })
                    .collect();
                let children = turn.make(&self.making, asks);
                turn.goes(&running, children, pace_due_at_ms)
            }
            Decided::Over(over) => self.close(turn, over).await.map(Turned::Close),
        }
    }

    async fn cut(
        &self,
        task: &TaskSnapshot,
        cut: &Cut,
        now_ms: u64,
    ) -> Result<Closed, ParentError> {
        let (turn, kept) = Turn::begin::<Running>(task, now_ms)?;
        let spec = turn.spec();
        let patterns = patterns(spec)?;
        let rules = self.rules(spec, &patterns, now_ms);
        let running = match kept {
            Some(running) => running,
            None => match Running::begin(&rules, &mut || self.making.new_id())? {
                Decided::Goes(running, _) => running,
                Decided::Over(over) => return self.close(turn, over).await,
            },
        };
        let over = running.close(&rules, Some(cut))?;
        self.close(turn, over).await
    }
}

/// A page's links, as the links format writes them.
#[derive(Deserialize)]
struct PageLinks {
    links: Vec<LinkRead>,
}

/// Reads what each child that ended brought, all at once, in the order given, from the worker's
/// storage by their storage keys, before a turn decides.
///
/// # Errors
/// [`ParentError::Read`] when an artifact cannot be read or is not of its format's shape.
async fn hear(
    files: &dyn Files,
    pending: Vec<Pending>,
    links: &Format,
    sitemap: &Format,
) -> Result<Vec<Heard>, ParentError> {
    try_join_all(pending.into_iter().map(|one| async move {
        Ok(match one {
            Pending::Unknown => Heard::Unknown,
            Pending::Page(None) => Heard::Page(Vec::new()),
            Pending::Page(Some(key)) => {
                Heard::Page(files::read::<PageLinks>(files, &key, links).await?.links)
            }
            Pending::File(Err(failure)) => Heard::File(FileEnd::Failed(failure)),
            Pending::File(Ok(key)) => Heard::File(FileEnd::Read(
                files::read::<FileRead>(files, &key, sitemap).await?,
            )),
        })
    }))
    .await
}

/// A crawl's patterns, compiled (its request was checked); none for a map.
fn patterns(spec: &TaskSpec) -> Result<Patterns, ParentError> {
    match &spec.type_spec {
        TaskTypeSpec::Crawl(request) => {
            Patterns::compile(&request.include, &request.exclude).map_err(ParentError::Patterns)
        }
        TaskTypeSpec::Map(_)
        | TaskTypeSpec::Scrape
        | TaskTypeSpec::Search(_)
        | TaskTypeSpec::Batch(_)
        | TaskTypeSpec::Parse(_) => Ok(Patterns::default()),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/site_walk/mod.rs"]
mod tests;
