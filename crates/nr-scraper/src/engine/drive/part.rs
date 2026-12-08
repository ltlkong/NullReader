//! What an engine says of its own page as it is driven ([`Part`]): the reply its document came
//! with, what its page failing means to the step and how it is handed over; and what the driver
//! gives it back: the page as it was judged ([`Look`]) and the document it is handed over of
//! ([`Watched`]).

use async_trait::async_trait;
use http::HeaderMap;
use tokio::time::Instant;

use crate::engine::live::{DocumentFailure, DocumentResponse, LivePage};
use crate::engine::ready::Watch;
use crate::interfaces::ScrapeError;
use crate::judge::{Judged, Judgement};

/// A page the driver drives: read as every live page is, and acted on by
/// the actions module. The driver is generic over a page that may be
/// unsized (a renderer's `dyn RenderPage`), which no coercion turns into a
/// `dyn crate::actions::Page`: each page says it here.
pub(crate) trait Driven: LivePage + crate::actions::Page {
    /// The page as the actions module acts on it.
    fn acted(&mut self) -> &mut dyn crate::actions::Page;

    /// The page as the actions module sees it.
    fn seen(&self) -> &dyn crate::actions::Page;
}

impl<T: LivePage + crate::actions::Page> Driven for T {
    fn acted(&mut self) -> &mut dyn crate::actions::Page {
        self
    }

    fn seen(&self) -> &dyn crate::actions::Page {
        self
    }
}

/// What the page failing on its own is, for its engine to say what that
/// is to the step ([`Part::failure`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failing {
    /// Its main thread answered no read past its time to become ready, at
    /// rest by what its watch measured, or for a step that delivers no page:
    /// a page still loading then is not whole (`Drive::unanswered`).
    Stuck,
    /// It went away (its events ended).
    Gone,
    /// It went to a document that failed, its tool's own error page in its
    /// place: which, the status of the reply it got and why, as the tool
    /// told it (none when it told none). One its tool failed for the
    /// site's reply alone is the site's reply ([`ScrapeError::WentTo`]).
    ErrorPage(Option<DocumentFailure>),
}

/// What is an engine's own in driving its page.
#[async_trait]
pub(crate) trait Part: Send + Sync {
    /// Its tool's page.
    type Page: Driven + ?Sized;
    /// What the page is handed over as.
    type Handed: Send;

    /// The reply the document the page shows came with (its status,
    /// headers and the address the page stands at by it, which the page is
    /// judged and handed over at): without it there is nothing to judge
    /// the page by, and none is made up.
    async fn reply(&self, page: &Self::Page) -> Result<DocumentResponse, ScrapeError>;

    /// What the page failing on its own is to the step.
    fn failure(&self, failing: Failing) -> ScrapeError;

    /// The headers of the site's own reply that `failure`'s document got,
    /// for which alone its tool failed it (an error status with no body:
    /// [`DocumentFailure::bodyless`]); none when it failed otherwise, or
    /// the reply was not the site's. By default, as the tool tells it.
    fn sites_reply<'f>(&self, failure: &'f DocumentFailure) -> Option<&'f HeaderMap> {
        failure.bodyless.as_ref()
    }

    /// The page read by `read`, as its engine has it read: by default, `read` alone. Each read
    /// of the page the driver makes goes through this, ended however it ends: answered, failed or
    /// cut short by its bound.
    async fn read<R: Send>(&self, read: impl Future<Output = R> + Send) -> R {
        read.await
    }

    /// Done as the page goes on after it was read: before the request's own actions act on it,
    /// and before it is watched again after anything done on it. A page closed after its read
    /// never goes on.
    fn goes_on(&self) {}

    /// Hand the page over as `look` judged it, all of the document `look`
    /// was read of: a page that went to another document since
    /// ([`Watched::held`]) hands over nothing ([`ScrapeError::Moved`]).
    async fn hand_over(
        &self,
        page: &mut Self::Page,
        look: Look,
        watched: Watched<'_>,
    ) -> Result<Self::Handed, ScrapeError>;
}

/// The page as it was judged in full.
pub(crate) struct Look {
    pub final_url: String,
    pub status: u16,
    /// Its reply's headers, but its framing (`Content-Length`,
    /// `Content-Encoding`): the document judged is the page's own bytes.
    pub headers: HeaderMap,
    /// Its document, all of it, as it was judged.
    pub judged: Judged,
}

impl Look {
    pub(crate) fn judgement(&self) -> Option<&Judgement> {
        self.judged.held.judgement.as_ref()
    }

    /// The kind of check the page shows.
    pub(super) fn check(&self) -> Option<&str> {
        self.judgement()
            .and_then(|j| j.check.as_ref())
            .map(|check| check.id.as_str())
    }

    /// Withheld: waiting does not make the page whole (any judgement but
    /// one of a page whose content is not all there yet).
    pub(super) fn withheld(&self) -> bool {
        self.judgement().is_some_and(|j| !j.is_incomplete())
    }
}

/// The page's documents as its watch counts them: how many its main frame
/// had committed before it was watched ([`LivePage::documents`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Documents {
    before: u64,
}

impl Documents {
    /// Of `page` before it is sent to its document.
    pub(crate) async fn of<P: LivePage + ?Sized>(page: &P) -> Self {
        Self {
            before: page.documents().await,
        }
    }

    /// Whether `page` still shows the document `watch` is on: it committed
    /// none the watch has not heard of, up to its last answer. Else what
    /// was read of it since the watch's last look is of no one document
    /// ([`ScrapeError::Moved`]).
    pub(super) async fn held<P: LivePage + ?Sized>(
        self,
        page: &P,
        watch: &Watch,
    ) -> Result<(), ScrapeError> {
        let shown = page.documents().await;
        let watched = self.before + u64::from(watch.documents());
        if shown == watched {
            Ok(())
        } else {
            Err(ScrapeError::Moved(format!(
                "document {shown} of the page, {watched} watched"
            )))
        }
    }
}

/// The document a page is handed over of: the one its watch is on.
pub(crate) struct Watched<'a> {
    pub(super) watch: &'a Watch,
    pub(super) documents: Documents,
}

impl Watched<'_> {
    /// Whether `page` still shows the document the watch is on; else what
    /// was read of it since is of no one document ([`ScrapeError::Moved`]).
    pub(crate) async fn held<P: LivePage + ?Sized>(&self, page: &P) -> Result<(), ScrapeError> {
        self.documents.held(page, self.watch).await
    }

    /// When the document the watch is on committed: its reply had come.
    pub(crate) fn committed(&self) -> Result<Instant, ScrapeError> {
        self.watch.committed().ok_or_else(|| {
            ScrapeError::engine("the document's reply", "the page told no commit of it")
        })
    }
}
