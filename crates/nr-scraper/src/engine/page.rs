use super::Sheet;
use crate::content::Content;
use crate::interfaces::ScrapeError;
use crate::interfaces::bundle::SessionCapture;
use crate::interfaces::tool::BodyStream;
use crate::judge::{Held, Judged};
use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use http::HeaderMap;
use nr_shared::model::Format;
use tokio::time::Instant;

/// A file the engine produced besides the step's file, one of its declared outputs.
#[derive(Debug)]
pub struct OutputFile {
    /// The output it is, as the engine declared it.
    pub format: Format,
    /// The file's bytes.
    pub data: Bytes,
}

/// What an engine hands the runtime of a step.
pub struct FetchedPage {
    /// The document's HTTP status.
    pub status: u16,
    /// The document's reply headers.
    pub headers: HeaderMap,
    /// URL after redirects; relative links in the document resolve against it.
    pub final_url: String,
    /// What the reply is: its kind and the type it is stored with.
    pub content: Content,
    /// The charset the document is written in, where known.
    pub charset: Option<String>,
    /// The document as it downloads.
    pub body: BodyStream,
    /// When the document's reply came.
    pub headers_at: Instant,
    /// The engine's judgement of this document, if it had it judged, with what was held of it and
    /// its inspection.
    pub judged: Option<Judged>,
    /// The files the step asked for besides the document (`FetchContext::files`).
    pub files: Vec<OutputFile>,
    /// The session captured from the step, when it asked for one, or why it could not be (the
    /// runtime makes the step's failure of it, as of any [`ScrapeError`]).
    pub session: Option<Result<SessionCapture, ScrapeError>>,
    /// Told whether the step succeeded once the runtime is done with it (document parsed, outputs
    /// stored).
    pub release: Option<Release>,
    /// Its tool did not show it (a browser's download): no page, whatever kind it is
    /// (`not_a_page`).
    pub unshown: bool,
    /// The style sheets the page links to, read for the parses that read how it looks
    /// (`ScrapeJob::sheets`), in the page's order; none when the step reads none.
    pub sheets: Vec<Sheet>,
}

impl std::fmt::Debug for FetchedPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FetchedPage")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .field("final_url", &self.final_url)
            .field("content", &self.content)
            .field("charset", &self.charset)
            .field("headers_at", &self.headers_at)
            .field("judged", &self.judged)
            .field("files", &self.files)
            .field("session", &self.session)
            .field("release", &self.release)
            .field("unshown", &self.unshown)
            .field("sheets", &self.sheets.len())
            .finish_non_exhaustive()
    }
}

/// Completion hook for a fetched page.
pub struct Release(Option<Box<dyn FnOnce(bool) + Send>>);

impl Release {
    /// A hook that calls `f` with whether the step succeeded.
    pub fn new(f: impl FnOnce(bool) + Send + 'static) -> Self {
        Self(Some(Box::new(f)))
    }

    /// Tell the hook whether the step succeeded.
    pub fn finish(mut self, success: bool) {
        if let Some(f) = self.0.take() {
            f(success);
        }
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f(false);
        }
    }
}

impl std::fmt::Debug for Release {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Release")
    }
}

impl FetchedPage {
    /// A reply as it downloads, not judged, its charset the one its headers name.
    pub fn streaming(
        status: u16,
        headers: HeaderMap,
        final_url: String,
        content: Content,
        body: BodyStream,
        headers_at: Instant,
    ) -> Self {
        Self {
            status,
            charset: crate::content::charset(&headers),
            headers,
            final_url,
            content,
            body,
            headers_at,
            judged: None,
            files: Vec::new(),
            session: None,
            release: None,
            unshown: false,
            sheets: Vec::new(),
        }
    }

    /// A document that is all in memory and judged (a page a tool drew, serialised as HTML in
    /// UTF-8).
    pub fn judged(
        status: u16,
        headers: HeaderMap,
        final_url: String,
        judged: Judged,
        headers_at: Instant,
    ) -> Self {
        let mut page = Self::streaming(
            status,
            headers,
            final_url,
            Content::serialised_page(),
            futures::stream::empty().boxed(),
            headers_at,
        );
        page.judged = Some(judged);
        page.charset = Some("utf-8".into());
        page
    }
}

/// The whole document: what the judge held of it (`held`), then the rest of it (`rest`) unless the
/// held part ended it, as one buffer. The one way a document is made whole: the runtime's, before
/// it is handed to its consumers, and the light engine's, before it is rendered.
///
/// # Errors
/// The body's own failure while the rest is read.
pub async fn whole(held: Held, mut rest: BodyStream) -> Result<Bytes, ScrapeError> {
    let mut chunks = held.chunks;
    if !held.ended {
        while let Some(chunk) = rest.next().await {
            chunks.push(chunk?);
        }
    }
    Ok(join(chunks))
}

/// Chunks as one buffer: the chunk itself when there is one, else one copy into a buffer of the
/// exact size, each chunk let go once copied.
pub(crate) fn join(mut chunks: Vec<Bytes>) -> Bytes {
    if chunks.len() <= 1 {
        return chunks.pop().unwrap_or_default();
    }
    let mut whole = BytesMut::with_capacity(chunks.iter().map(Bytes::len).sum());
    for chunk in chunks {
        whole.extend_from_slice(&chunk);
    }
    whole.freeze()
}

#[cfg(test)]
#[path = "../../tests/unit/engine/page.rs"]
mod tests;
