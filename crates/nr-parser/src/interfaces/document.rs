use std::sync::Arc;

use bytes::Bytes;
use nr_shared::model::Format;
use url::Url;

use super::{Asked, ElementTraces, Stop};
use crate::page::Pages;

/// The input file, whole.
#[derive(Debug, Clone)]
pub struct Document {
    /// Where the file came from (a page's final URL); base for resolving relative links.
    pub url: Url,
    /// The charset the file is written in, where known.
    pub charset: Option<String>,
    /// Formats this parser makes for the task: those requested that it outputs.
    pub formats: Vec<Format>,
    /// All of the file.
    pub body: Bytes,
    /// The snapshots the request's captures took of the page that its selectors name, each whole.
    pub snapshots: Vec<Snapshot>,
    /// The page side: the page parts of the parsers' seed and the notices the notice lists name,
    /// what a converter leaves out of the page ([`Pages::leaving_out`]).
    pub pages: Pages,
    /// What the task asks of its page beyond its formats: its address, its site and its selectors.
    pub asked: Arc<Asked>,
    /// What the sites keep of the elements selectors found.
    pub element_traces: ElementTraces,
    /// Told once nothing waits for the document any more: the converter stops there.
    pub stop: Stop,
}

/// A snapshot a request's capture took of the page.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// The capture's name.
    pub name: String,
    /// All of it.
    pub body: Bytes,
}

impl Document {
    /// Whether the task asks this parser for `format`.
    pub fn wants(&self, format: &Format) -> bool {
        self.formats.contains(format)
    }
}
