//! Reading the page and judging it in full ([`Drive::look`]), and reading its frames into the
//! document it is handed over with ([`Drive::framed`]).

use http::header::{CONTENT_ENCODING, CONTENT_LENGTH};
use tokio::time::Instant;

use super::{Documents, Drive, Failing, Look, Part};
use crate::engine::live::{DocumentResponse, LivePage};
use crate::engine::ready::{self, Watch};
use crate::interfaces::ScrapeError;
use crate::judge::{Judgement, Reply};

/// What the browser drew of the page ([`crate::judge::Drawing`]), as the engine's
/// in-page probe reads it: asked in the call that reads the page's HTML, so
/// that the two are of the same moment. A page with no probe has none.
const DRAWING: &str = "globalThis.__nrProbe ? __nrProbe.drawing() : null";

impl Drive<'_> {
    /// Re-reads `look`'s document with visible frames inlined
    /// ([`LivePage::framed_html`]) within the step's traffic, keeping the
    /// judgement unchanged (only the main document is judged). Frames not read
    /// by [`ready::watch_until`] keep their original `srcdoc`. Read as its
    /// engine has it read ([`Part::read`]). An unresponsive main thread fails
    /// ([`Failing::Stuck`]); navigation away is [`ScrapeError::Moved`].
    pub(super) async fn framed<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watch: &Watch,
        documents: Documents,
        look: &mut Look,
    ) -> Result<(), ScrapeError> {
        let ctx = self.ctx;
        let most = usize::try_from(ctx.job.traffic_left_bytes).unwrap_or(usize::MAX);
        let read = async {
            let framed = tokio::time::timeout_at(
                ctx.deadline,
                page.framed_html(most, ready::watch_until(ctx.deadline)),
            )
            .await
            .map_err(|_| part.failure(Failing::Stuck))??;
            documents.held(page, watch).await?;
            Ok::<_, ScrapeError>(framed)
        };
        if let Some(html) = part.read(read).await? {
            look.judged.held.chunks = vec![html];
        }
        Ok(())
    }

    /// When a read of the page has to be answered by: its time to become
    /// ready, or now when that is past, and [`ready::READ_TIME`] more, within
    /// the step's.
    pub(super) fn read_by(&self, watch: &Watch) -> Instant {
        self.ctx
            .deadline
            .min(watch.time_up_at().max(Instant::now()) + ready::READ_TIME)
    }

    /// What a read that judges the page fails as when it is not answered by
    /// its time ([`Drive::read_by`]): the page is past its time to become ready
    /// (or its step's), its document not judged. A page its step delivers
    /// (`live`) that the judge's readiness statement, on what its watch
    /// measured, still finds loading did not become whole in its time, named
    /// by what held it ([`Watch::unready`]); one it finds ready, or one no step
    /// delivers, has a main thread that answers nothing, as its engine says
    /// ([`Failing::Stuck`]).
    fn unanswered<T: Part>(&self, part: &T, watch: &Watch, live: bool) -> ScrapeError {
        let rules = self.judge.set();
        let now = Instant::now();
        match rules.ready().of(&watch.measurements(now)).loading {
            Some(loading) if live => {
                tracing::debug!(
                    url = %self.ctx.url(),
                    held = loading.as_str(),
                    "the page answered no read in its time, still loading"
                );
                watch.unready(&rules, &loading.rule(), now)
            }
            _ => part.failure(Failing::Stuck),
        }
    }

    /// The document `watch` is on, come with `status`, is taken as judged so
    /// (`judgement`), by its reply alone or in full: noted on the step
    /// (`EngineNotes::judged`) and told the watch, whose check's time runs
    /// from the first judgement that shows one.
    pub(super) fn judged(&self, watch: &mut Watch, status: u16, judgement: Option<&Judgement>) {
        self.ctx.notes.judged(watch.documents(), judgement);
        watch.judged(status, judgement, self.judge.set().ready());
    }

    /// What the page's reply alone shows as its document commits
    /// ([`crate::judge::Judge::replied`]), with the status it came with:
    /// none of the document is read, so a page whose scripts hold its parse
    /// back is judged by its reply at once. The reply is read by the page's
    /// time, as a look is ([`Drive::read_by`]); one of a document the page
    /// left since is [`ScrapeError::Moved`].
    pub(super) async fn replied<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watch: &Watch,
        documents: Documents,
    ) -> Result<(u16, Option<Judgement>), ScrapeError> {
        let read = async {
            let reply = part.reply(page).await?;
            documents.held(page, watch).await?;
            Ok::<_, ScrapeError>(reply)
        };
        let DocumentResponse {
            status,
            mut headers,
            url: final_url,
        } = tokio::time::timeout_at(self.read_by(watch), read)
            .await
            .map_err(|_| part.failure(Failing::Stuck))??;
        headers.remove(CONTENT_LENGTH);
        headers.remove(CONTENT_ENCODING);
        let judgement = self.judge.replied(
            Reply {
                status,
                headers: &headers,
                asked_url: self.ctx.url(),
                final_url: &final_url,
            },
            watch.measurements(Instant::now()),
        )?;
        Ok((status, judgement))
    }

    /// Reads and fully judges the page as it is now: HTML as a drawn document
    /// (with [`DRAWING`] for laid-out pages), plus measurements and unserved
    /// own requests when `live` (session steps only wait for the session), as
    /// its engine has it read ([`Part::read`]). The
    /// whole read must answer within [`ready::READ_TIME`] past the page's time;
    /// one that does not fails as [`Drive::unanswered`] says. Navigation away is
    /// [`ScrapeError::Moved`]; any failed part of the read, or an unjudgeable
    /// page ([`crate::judge::Unjudged`]), fails it.
    pub(super) async fn look<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watch: &mut Watch,
        live: bool,
        documents: Documents,
    ) -> Result<Look, ScrapeError> {
        let ctx = self.ctx;
        let bound = self.read_by(watch);
        let drawing = if watch.laid_out() { DRAWING } else { "null" };
        let read = async {
            let (html, drawing) = page.html(drawing).await?;
            let reply = part.reply(page).await;
            let own_requests = if live {
                watch.own_requests(page, bound).await
            } else {
                Ok(Vec::new())
            };
            documents.held(page, watch).await?;
            Ok::<_, ScrapeError>((html, drawing, reply, own_requests))
        };
        let (html, drawing, reply, own_requests) = tokio::time::timeout_at(bound, part.read(read))
            .await
            .map_err(|_| self.unanswered(part, watch, live))??;
        let DocumentResponse {
            status,
            mut headers,
            url: final_url,
        } = reply?;
        let own_requests = own_requests?;
        let drawing = serde_json::from_value(drawing).map_err(|e| {
            ScrapeError::engine("read drawing", format!("not the probe's drawing: {e}"))
        })?;
        headers.remove(CONTENT_LENGTH);
        headers.remove(CONTENT_ENCODING);
        let judged = self
            .judge
            .drawn(
                Reply {
                    status,
                    headers: &headers,
                    asked_url: ctx.url(),
                    final_url: &final_url,
                },
                html,
                live.then(|| watch.measurements(Instant::now())),
                &own_requests,
                drawing,
            )
            .await?;
        self.judged(watch, status, judged.held.judgement.as_ref());
        Ok(Look {
            final_url,
            status,
            headers,
            judged,
        })
    }
}
