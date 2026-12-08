//! A parent as its turns keep it.

use std::collections::BTreeMap;

use nr_shared::model::{
    ChildEnd, CrawlPage, Ended, Failure, FailureReason, Format, Reach, TaskId, TaskSpec,
    TaskTypeSpec,
};
use serde::{Deserialize, Serialize};
use url::Url;

use super::crawl::{Crawl, Patterns};
use super::map::{Map, MapList};
use super::sitemaps::FileEnd;
use crate::services::addresses::{Addr, Found, NOT_ASKED, Writing};
use crate::services::parent::{self, Cut, ParentError};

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
    /// The start address as its request was checked: a crawl's and a map's request names one.
    pub(crate) fn url(&self) -> &str {
        self.spec
            .url
            .as_deref()
            .expect("a crawl or a map is made of an address")
    }

    /// The start address as its request sent it.
    pub(crate) fn original_url(&self) -> &str {
        self.spec
            .original_url
            .as_deref()
            .expect("a crawl or a map is made of an address")
    }

    /// The start address, written one way.
    pub(crate) fn start(&self) -> Result<Found, Failure> {
        self.writing.of(self.url()).ok_or_else(|| {
            Failure::new(
                FailureReason::Internal,
                format!("{}: {NOT_ASKED}", self.url()),
            )
        })
    }

    /// The start address as its request was checked, parsed.
    pub(crate) fn start_url(&self) -> Result<Url, ParentError> {
        Url::parse(self.url()).map_err(|_| ParentError::Address(self.url().to_owned()))
    }

    /// The request's `under`, as the planner cleaned it.
    pub(crate) fn under(reach: &Reach) -> Result<Option<Url>, ParentError> {
        reach
            .under
            .as_deref()
            .map(|under| Url::parse(under).map_err(|_| ParentError::Address(under.to_owned())))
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

/// What a crawl or a map delivers: a crawl's pages, a map's list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Walked {
    Pages(Vec<CrawlPage>),
    List(MapList),
}

/// How a crawl or a map ends.
pub(crate) type Over = parent::Over<Walked>;

/// What a turn reads of a child that ended, by what it was asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Pending {
    /// Not a child the parent holds open: ignored.
    Unknown,
    /// A page: its links artifact's key, when its links are read.
    Page(Option<String>),
    /// A sitemap file: its artifact's key, or why it gave nothing (the child's failure, or its
    /// artifact not made).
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
    ) -> Result<Decided, ParentError> {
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
            TaskTypeSpec::Scrape
            | TaskTypeSpec::Search(_)
            | TaskTypeSpec::Batch(_)
            | TaskTypeSpec::Parse(_) => {
                return Err(ParentError::Kind);
            }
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
    ) -> Result<Vec<Pending>, ParentError> {
        ends.iter()
            .map(|end| {
                let Some(asked) = self.open.get(&end.task_id) else {
                    return Ok(Pending::Unknown);
                };
                let success = end.status == Ended::Success;
                Ok(match asked.purpose {
                    Purpose::File if success => Pending::File(
                        made(end, rules.sitemap).ok_or_else(|| not_made(rules.sitemap)),
                    ),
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
    ) -> Result<Decided, ParentError> {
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
    pub(crate) fn close(self, rules: &Rules<'_>, cut: Option<&Cut>) -> Result<Over, ParentError> {
        // Its pages still out: the sitemap files open are none of them.
        let out = self
            .open
            .values()
            .filter(|asked| asked.purpose != Purpose::File)
            .count();
        match (self.of, &rules.spec.type_spec) {
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request)) => Ok(crawl.close(request, cut, out)),
            (Of::Map(map), TaskTypeSpec::Map(request)) => Ok(map.close(rules, request, cut, out)),
            _ => Err(ParentError::Kind),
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
    ) -> Result<Option<Failure>, ParentError> {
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
            _ => Err(ParentError::Kind),
        }
    }

    /// What the parent asks now, and whether it is over.
    fn next(&mut self, rules: &Rules<'_>) -> Result<(Vec<Ask>, bool), ParentError> {
        let open = self.open.len();
        match (&mut self.of, &rules.spec.type_spec) {
            (Of::Crawl(crawl), TaskTypeSpec::Crawl(request)) => {
                Ok(crawl.next(rules, request, open))
            }
            (Of::Map(map), TaskTypeSpec::Map(request)) => Ok(map.next(rules, request, open)),
            _ => Err(ParentError::Kind),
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

/// Why a sitemap file that succeeded gave nothing: its artifact of `format` was not made, as a page
/// whose links were not made gives none.
fn not_made(format: &Format) -> Failure {
    Failure::new(
        FailureReason::NotMade,
        format!("its {format} artifact was not made"),
    )
}

/// The storage key of `end`'s artifact of `format`, when it was made.
fn made(end: &ChildEnd, format: &Format) -> Option<String> {
    end.artifacts
        .iter()
        .find(|artifact| &artifact.format == format)
        .map(|artifact| artifact.storage_key.clone())
}

/// Why a child that failed failed.
pub(crate) fn failure_of(end: &ChildEnd) -> Result<Failure, ParentError> {
    end.error.clone().ok_or_else(|| ParentError::End {
        task: end.task_id,
        what: "failed, with no failure",
    })
}

/// The address a child that was collected replied at, as it replied, and written one way or, when
/// it is none the planner writes, that page's failure.
pub(crate) fn replied<'e>(
    rules: &Rules<'_>,
    end: &'e ChildEnd,
) -> Result<(&'e str, Result<Found, Failure>), ParentError> {
    let url = end.replied_url.as_deref().ok_or(ParentError::End {
        task: end.task_id,
        what: "collected, with no address it replied at",
    })?;
    let written = rules.writing.of(url).ok_or_else(|| {
        Failure::new(
            FailureReason::BadAddress,
            format!("it replied at {url}, no address the planner writes"),
        )
    });
    Ok((url, written))
}

/// What a parent whose start page was not collected says before why.
pub(crate) const START_NOT_COLLECTED: &str = "the start page was not collected";

/// A parent's failure for its start page's.
pub(crate) fn not_collected(failure: &Failure) -> Failure {
    failure.said_after(START_NOT_COLLECTED)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/site_walk/running.rs"]
mod tests;
