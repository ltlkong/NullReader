//! A parent as its turns keep it.

use std::collections::BTreeMap;

use nr_shared::model::{
    ChildEnd, CrawlPage, Ended, Failure, FailureReason, Format, Reach, TaskId, TaskSpec,
    TaskTypeSpec,
};
use serde::{Deserialize, Serialize};
use url::Url;

use super::SiteWalkError;
use crate::services::addresses::{Addr, Found, NOT_ASKED, Writing};
use crate::services::crawl::{Crawl, Patterns};
use crate::services::map::{Map, MapList};
use crate::services::parent::Cut;
use crate::services::sitemaps::FileEnd;

/// What a turn decides by: the parent's request, the formats a page's links and a sitemap file's
/// addresses are read by, how an address is written, a crawl's patterns, and when the turn is made.
pub(crate) struct Rules<'a> {
    pub spec: &'a TaskSpec,
    pub links: &'a Format,
    pub sitemap: &'a Format,
    pub writing: Writing<'a>,
    pub patterns: &'a Patterns,
    pub now_ms: u64,
}

impl Rules<'_> {
    /// The start address, written one way.
    pub(crate) fn start(&self) -> Result<Found, Failure> {
        self.writing.of(&self.spec.url).ok_or_else(|| {
            Failure::new(
                FailureReason::Internal,
                format!("{}: {NOT_ASKED}", self.spec.url),
            )
        })
    }

    /// The start address as its request was checked, parsed.
    pub(crate) fn start_url(&self) -> Result<Url, SiteWalkError> {
        Url::parse(&self.spec.url).map_err(|_| SiteWalkError::Address(self.spec.url.clone()))
    }

    /// The request's `under`, as the planner cleaned it.
    pub(crate) fn under(reach: &Reach) -> Result<Option<Url>, SiteWalkError> {
        reach
            .under
            .as_deref()
            .map(|under| Url::parse(under).map_err(|_| SiteWalkError::Address(under.to_owned())))
            .transpose()
    }

    /// A sitemap file to ask: the sitemap reading's format alone.
    pub(crate) fn file(&self, addr: Addr) -> Ask {
        Ask {
            addr,
            purpose: Purpose::File,
            formats: vec![self.sitemap.clone()],
        }
    }
}

/// What a child is asked as: the start page, another page a number of links from it, or a sitemap
/// file (robots.txt among them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Purpose {
    Start,
    Page(u32),
    File,
}

impl Purpose {
    /// How many links from the start a page is.
    pub(crate) fn depth(self) -> u32 {
        match self {
            Purpose::Page(depth) => depth,
            Purpose::Start | Purpose::File => 0,
        }
    }
}

/// A child a turn asks for: its address, as what, and its formats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub addr: Addr,
    pub purpose: Purpose,
    pub formats: Vec<Format>,
}

/// What a child open was asked for, as the parent keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub addr: Addr,
    pub purpose: Purpose,
    /// It was asked for the links format: its links are read once it is collected.
    #[serde(default)]
    pub links: bool,
}

/// A page's link, as the links format writes it (the parts a parent reads).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct LinkRead {
    pub url: String,
    /// Its label; empty when it has none.
    #[serde(default)]
    pub text: String,
    /// Where its links stand on the page (`footer`, ...).
    #[serde(default)]
    pub places: Vec<String>,
}

/// How a parent ends: a crawl's pages, a map's list, each with its closing words, or its failure.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Over {
    Pages {
        pages: Vec<CrawlPage>,
        words: String,
    },
    List {
        list: MapList,
        words: String,
    },
    Failed(Failure),
}

/// What a turn reads of a child that ended, by what it was asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Pending {
    /// Not a child the parent holds open: ignored.
    Unknown,
    /// A page: its links artifact's key, when its links are read.
    Page(Option<String>),
    /// A sitemap file: its artifact's key, or the child's failure.
    File(Result<String, Failure>),
}

/// What a child that ended brought, read.
#[derive(Debug, Clone)]
pub(crate) enum Heard {
    Unknown,
    /// A page's links (none for one that failed, or not asked for them).
    Page(Vec<LinkRead>),
    File(FileEnd),
}

/// A parent that runs, as it is kept between its turns: its children open, by id, and its own
/// state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Running {
    open: BTreeMap<TaskId, Asked>,
    of: Of,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Of {
    Crawl(Box<Crawl>),
    Map(Box<Map>),
}

/// What a turn decided.
#[derive(Debug)]
pub(crate) enum Decided {
    /// The parent goes on: its state, and the children it asks, each with its id.
    Goes(Running, Vec<(TaskId, Ask)>),
    /// It is over.
    Over(Over),
}

impl Running {
    /// The parent as it begins, and its first children, each given an id by `new_id`.
    pub(crate) fn begin(
        rules: &Rules<'_>,
        new_id: &mut dyn FnMut() -> TaskId,
    ) -> Result<Decided, SiteWalkError> {
        let (of, asks) = match &rules.spec.type_spec {
            TaskTypeSpec::Crawl(request) => {
                let start = match rules.start() {
                    Ok(start) => start,
                    Err(failure) => {
                        return Ok(Decided::Over(Over::Failed(not_collected(&failure))));
                    }
                };
                let (crawl, asks) = Crawl::begin(rules, request, start)?;
                (Of::Crawl(Box::new(crawl)), asks)
            }
            TaskTypeSpec::Map(request) => {
                let (map, asks) = Map::begin(rules, request)?;
                (Of::Map(Box::new(map)), asks)
            }
            TaskTypeSpec::Scrape | TaskTypeSpec::Search(_) => return Err(SiteWalkError::Kind),
        };
        let mut running = Self {
            open: BTreeMap::new(),
            of,
        };
        let made = running.record(rules, asks, new_id);
        Ok(Decided::Goes(running, made))
    }

    /// What to read of each child that ended in `ends`.
    pub(crate) fn pending(
        &self,
        rules: &Rules<'_>,
        ends: &[ChildEnd],
    ) -> Result<Vec<Pending>, SiteWalkError> {
        ends.iter()
            .map(|end| {
                let Some(asked) = self.open.get(&end.task_id) else {
                    return Ok(Pending::Unknown);
                };
                let success = end.status == Ended::Success;
                Ok(match asked.purpose {
                    Purpose::File if success => Pending::File(Ok(key(end, rules.sitemap)?)),
                    Purpose::File => Pending::File(Err(failure_of(end)?)),
                    Purpose::Start | Purpose::Page(_) if success && asked.links => {
                        Pending::Page(made(end, rules.links))
                    }
                    Purpose::Start | Purpose::Page(_) => Pending::Page(None),
                })
            })
            .collect()
    }

    /// Takes the ends heard, each with what it brought, in the order they came.
    pub(crate) fn turn(
        mut self,
        rules: &Rules<'_>,
        heard: impl IntoIterator<Item = (ChildEnd, Heard)>,
        cut: Option<&Cut>,
        new_id: &mut dyn FnMut() -> TaskId,
        notes: &mut Vec<String>,
    ) -> Result<Decided, SiteWalkError> {
        let mut made = Vec::new();
        for (end, brought) in heard {
            // A child it does not hold open is none of this parent's turns made.
            let Some(asked) = self.open.remove(&end.task_id) else {
                continue;
            };
            if let Some(failure) = self.take(rules, &asked, &end, brought, notes)? {
                return Ok(Decided::Over(Over::Failed(failure)));
            }
            if cut.is_some() {
                continue;
            }
            let (asks, over) = self.next(rules)?;
            if over {
                return Ok(Decided::Over(self.close(rules, None)?));
            }
            made.extend(self.record(rules, asks, new_id));
        }
        if let Some(cut) = cut {
            return Ok(Decided::Over(self.close(rules, Some(cut))?));
        }
        if self.open.is_empty() || self.is_paced() {
            let (asks, over) = self.next(rules)?;
            if over {
                return Ok(Decided::Over(self.close(rules, None)?));
            }
            made.extend(self.record(rules, asks, new_id));
        }
        Ok(Decided::Goes(self, made))
    }

    /// When the next child a crawl's pace held back is due (unix ms).
    pub(crate) fn pace_due(&self, rules: &Rules<'_>) -> Option<u64> {
        match (&self.of, &rules.spec.type_spec) {
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request)) => {
                crawl.pace_due(rules, request, self.open.len())
            }
            _ => None,
        }
    }

    /// Whether it is a crawl its robots.txt paces.
    fn is_paced(&self) -> bool {
        matches!(&self.of, Of::Crawl(crawl) if crawl.is_paced())
    }

    /// Closes the parent now (`cut`: why, before it is over by its own rules).
    pub(crate) fn close(self, rules: &Rules<'_>, cut: Option<&Cut>) -> Result<Over, SiteWalkError> {
        let open = self.open.len();
        match (self.of, &rules.spec.type_spec) {
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request)) => Ok(crawl.close(request, cut, open)),
            (Of::Map(map), TaskTypeSpec::Map(request)) => Ok(map.close(rules, request, cut, open)),
            _ => Err(SiteWalkError::Kind),
        }
    }

    /// Takes one child that ended, what the parent notes of it in `notes`.
    fn take(
        &mut self,
        rules: &Rules<'_>,
        asked: &Asked,
        end: &ChildEnd,
        brought: Heard,
        notes: &mut Vec<String>,
    ) -> Result<Option<Failure>, SiteWalkError> {
        match (&mut self.of, &rules.spec.type_spec, brought) {
            (_, _, Heard::Unknown) => Ok(None),
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request), Heard::File(file)) => {
                Ok(crawl.take_file(rules, request, asked, file, notes))
            }
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request), Heard::Page(links)) => {
                crawl.take_page(rules, request, asked, end, &links)
            }
            (Of::Map(map), TaskTypeSpec::Map(request), Heard::File(file)) => {
                map.take_file(rules, request, asked, file);
                Ok(None)
            }
            (Of::Map(map), TaskTypeSpec::Map(_), Heard::Page(links)) => {
                map.take_start(rules, asked, end, &links)?;
                Ok(None)
            }
            _ => Err(SiteWalkError::Kind),
        }
    }

    /// What the parent asks now, and whether it is over.
    fn next(&mut self, rules: &Rules<'_>) -> Result<(Vec<Ask>, bool), SiteWalkError> {
        let open = self.open.len();
        match (&mut self.of, &rules.spec.type_spec) {
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request)) => {
                Ok(crawl.next(rules, request, open))
            }
            (Of::Map(map), TaskTypeSpec::Map(request)) => Ok(map.next(rules, request, open)),
            _ => Err(SiteWalkError::Kind),
        }
    }

    /// Holds `asks` open, each under an id `new_id` gives.
    fn record(
        &mut self,
        rules: &Rules<'_>,
        asks: Vec<Ask>,
        new_id: &mut dyn FnMut() -> TaskId,
    ) -> Vec<(TaskId, Ask)> {
        asks.into_iter()
            .map(|ask| {
                let id = new_id();
                self.open.insert(
                    id,
                    Asked {
                        addr: ask.addr.clone(),
                        purpose: ask.purpose,
                        links: ask.formats.contains(rules.links),
                    },
                );
                (id, ask)
            })
            .collect()
    }
}

/// The key of the artifact of `format` a child that succeeded holds.
fn key(end: &ChildEnd, format: &Format) -> Result<String, SiteWalkError> {
    made(end, format).ok_or_else(|| SiteWalkError::End {
        task: end.task_id,
        what: format!("holding no {format} artifact"),
    })
}

/// The storage key of `end`'s artifact of `format`, when it was made.
fn made(end: &ChildEnd, format: &Format) -> Option<String> {
    end.artifacts
        .iter()
        .find(|artifact| &artifact.format == format)
        .map(|artifact| artifact.storage_key.clone())
}

/// Why a child that failed failed.
pub(crate) fn failure_of(end: &ChildEnd) -> Result<Failure, SiteWalkError> {
    end.error.clone().ok_or_else(|| SiteWalkError::End {
        task: end.task_id,
        what: "failed, with no failure".to_owned(),
    })
}

/// The address a child that was collected replied at, written one way.
pub(crate) fn replied(
    rules: &Rules<'_>,
    asked: &Asked,
    end: &ChildEnd,
) -> Result<Found, SiteWalkError> {
    end.replied_url
        .as_deref()
        .and_then(|url| rules.writing.of(url))
        .or_else(|| asked.addr.found())
        .ok_or_else(|| SiteWalkError::Address(asked.addr.url.clone()))
}

/// A parent's failure for its start page's.
pub(crate) fn not_collected(failure: &Failure) -> Failure {
    Failure {
        message: format!("the start page was not collected: {}", failure.message),
        ..failure.clone()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/site_walk/running.rs"]
mod tests;
