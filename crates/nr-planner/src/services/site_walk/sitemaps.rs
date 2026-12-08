//! The sitemap walk for crawls and maps.

use std::collections::{HashSet, VecDeque};

use nr_shared::model::Failure;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::services::addresses::{Addr, NOT_ASKED, Writing};

/// The most sitemap files one parent reads, robots.txt and `/sitemap.xml` among them.
pub(crate) const MOST_FILES: usize = 50;

/// What a sitemap file that was read names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct FileRead {
    pub sitemaps: Vec<String>,
    pub urls: Vec<String>,
    /// A robots.txt's text as read; none for any other file.
    #[serde(default)]
    pub robots: Option<String>,
}

/// What a parent keeps of the sitemap files it reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Walk {
    /// The site's robots.txt, by its identity.
    robots: String,
    /// `/sitemap.xml` of the start's origin, by its identity.
    root: String,
    /// Every file asked for or named to be, by identity.
    files: HashSet<String>,
    /// The files named and not asked for yet, in the order named.
    named: VecDeque<Addr>,
    /// How many files were asked for and have not ended.
    out: usize,
    /// How many files listed addresses, and how many they listed together.
    listing_files: u64,
    listing_addresses: u64,
    /// Whether a sitemap was read: a file that is no robots.txt gave what it names.
    found: bool,
    /// Each file that gave no sitemap, and why (`<address>: <why>`), in the order they ended, a
    /// place or a name not asked as it came.
    missed: Vec<String>,
    /// Whether a file the site names failed, or a name came past [`MOST_FILES`].
    lost: bool,
    /// The failure of the first file that failed, for a map that found no address.
    first_failure: Option<Failure>,
}

/// A file that ended: what it names, or why it gave nothing.
#[derive(Debug, Clone)]
pub(crate) enum FileEnd {
    Read(FileRead),
    Failed(Failure),
}

impl Walk {
    /// Begins reading the sitemaps of the site `start` is on.
    pub(crate) fn begin(start: &Url, writing: &Writing<'_>) -> (Self, Vec<Addr>) {
        let mut missed = Vec::new();
        let mut place = |path: &str| {
            let url = start.join(path).ok()?;
            let found = writing.of(url.as_str()).map(|found| found.addr);
            if found.is_none() {
                missed.push(format!("{url}: {NOT_ASKED}"));
            }
            found
        };
        let robots = place("/robots.txt");
        let root = place("/sitemap.xml");
        let identity = |addr: Option<&Addr>| addr.map_or_default(|a| a.identity.clone());
        let walk_robots = identity(robots.as_ref());
        let walk_root = identity(root.as_ref());
        let files: Vec<Addr> = [robots, root].into_iter().flatten().collect();
        let walk = Self {
            robots: walk_robots,
            root: walk_root,
            files: files.iter().map(|addr| addr.identity.clone()).collect(),
            named: VecDeque::new(),
            out: files.len(),
            listing_files: 0,
            listing_addresses: 0,
            found: false,
            missed,
            lost: false,
            first_failure: None,
        };
        (walk, files)
    }

    /// The failure of the first file that failed.
    pub(crate) fn first_failure(&self) -> Option<&Failure> {
        self.first_failure.as_ref()
    }

    /// Takes the file `file` that ended as `end`: the addresses it lists.
    pub(crate) fn take(&mut self, file: &Addr, end: FileEnd, writing: &Writing<'_>) -> Vec<String> {
        self.out = self.out.saturating_sub(1);
        let is_robots = file.identity == self.robots;
        let read = match end {
            FileEnd::Failed(failure) => {
                self.missed
                    .push(format!("{}: {}", file.url, failure.message));
                if !is_robots && file.identity != self.root {
                    self.lost = true;
                }
                self.first_failure.get_or_insert(failure);
                return Vec::new();
            }
            FileEnd::Read(read) => read,
        };
        if is_robots && read.sitemaps.is_empty() {
            self.missed.push(format!("{}: names no sitemap", file.url));
        }
        if !is_robots {
            self.found = true;
        }
        if !read.urls.is_empty() {
            self.listing_files += 1;
            self.listing_addresses += read.urls.len() as u64;
        }
        for named in &read.sitemaps {
            let Some(found) = writing.of(named) else {
                self.missed.push(format!("{named}: {NOT_ASKED}"));
                continue;
            };
            if self.files.contains(&found.addr.identity) {
                continue;
            }
            if self.files.len() >= MOST_FILES {
                self.lost = true;
                continue;
            }
            self.files.insert(found.addr.identity.clone());
            self.named.push_back(found.addr);
        }
        read.urls
    }

    /// The named files to ask for now, at most `most`, for a parent that still wants `wanted`
    /// addresses (none at 0 or below), the first named first.
    pub(crate) fn next(&mut self, wanted: i64, most: usize) -> Vec<Addr> {
        let asked = self.wants(wanted, most);
        self.ask(asked)
    }

    /// How many of the named files [`Walk::next`] asks for now, the walk left as it is.
    pub(crate) fn wants(&self, wanted: i64, most: usize) -> usize {
        if wanted <= 0 || self.named.is_empty() {
            return 0;
        }
        let needed = if self.listing_files == 0 {
            1
        } else {
            let average = (self.listing_addresses as f64 / self.listing_files as f64).max(1.0);
            (wanted as f64 / average).ceil() as usize
        };
        needed
            .saturating_sub(self.out)
            .min(self.named.len())
            .min(most)
    }

    /// Asks for the first `asked` named files ([`Walk::wants`]).
    pub(crate) fn ask(&mut self, asked: usize) -> Vec<Addr> {
        let files: Vec<Addr> = self.named.drain(..asked.min(self.named.len())).collect();
        self.out += files.len();
        files
    }

    /// Why the site gave no sitemap, once every file asked for ended, none is left named and none
    /// read was a sitemap.
    pub(crate) fn no_sitemap(&self) -> Option<String> {
        if self.found || self.out > 0 || !self.named.is_empty() {
            return None;
        }
        Some(format!("no sitemap was found ({})", self.missed.join("; ")))
    }

    /// Whether files the site names were left unread.
    pub(crate) fn left_unread(&self) -> bool {
        self.lost || !self.named.is_empty()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/site_walk/sitemaps.rs"]
mod tests;
