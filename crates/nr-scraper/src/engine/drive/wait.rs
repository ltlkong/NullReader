//! Watching the page until it is ready by what its step is for, judging it as it goes
//! ([`Drive::wait_ready`]), and walking it ([`Drive::walking`]).

use tokio::time::Instant;

use super::{Documents, Drive, Driven, Failing, Load, Look, Part};
use crate::actions::pace::Hand;
use crate::actions::{Done, PageError, Walk};
use crate::engine::live::PageEvents;
use crate::engine::ready::{self, Moment, Want, Watch};
use crate::interfaces::ScrapeError;
use crate::judge::{Judge, Judgement};
use crate::judge::outcome::WentTo;

/// What a walk of the page does ([`Drive::walking`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stride {
    /// Down, once its document is ready ([`Walk::down`]).
    Down,
    /// What it does with the page at rest ([`Walk::at_rest`]).
    AtRest,
    /// Back to where it began ([`Walk::back`]).
    Back,
}

/// The page went to a document its tool showed its own error page for:
/// the step's own, its first (the address the step asked), or one it went
/// to after, each the same way. One its tool failed for the site's reply
/// alone (an error status with no body, [`Part::sites_reply`]) is the
/// site's reply, which the judge says what it is by what the page was
/// judged before it ([`ScrapeError::WentTo`]); any other (no reply, a body
/// that broke, a reply that was not the site's) is the page failing on its
/// own, as its engine says ([`Failing::ErrorPage`]).
fn went_to<T: Part>(part: &T, judge: &Judge, watch: &Watch) -> ScrapeError {
    let failure = watch.document_failure();
    let replied = failure.as_ref().and_then(|failure| {
        let headers = part.sites_reply(failure)?;
        Some((failure.status?, judge.proxy_wrote(headers)))
    });
    match (failure, replied) {
        (Some(failure), Some((status, proxy_wrote))) => ScrapeError::went_to(
            WentTo {
                status,
                proxy_wrote,
                asked: watch.documents() == 1,
                before: watch.last_judged(),
            },
            "the page went to a document its tool showed its own error page for",
            failure,
        ),
        (failure, _) => part.failure(Failing::ErrorPage(failure)),
    }
}

impl Drive<'_> {
    /// Take the `stride` of the page's `walk` within the page's time to
    /// become ready, the page watched through its events
    /// ([`ready::Sight`]: what the walk sees of it); whether the walk did
    /// something on the page, which is then waited for again. The walk is
    /// for what the page loads only once scrolled to: none is taken once
    /// that time is up; one cut short by it leaves the page where it is,
    /// judged as it is next (and walked no more); one the page went to
    /// another document under ([`PageError::Moved`]) is done with the page;
    /// one the tool failed on otherwise fails the step.
    pub(super) async fn walking<P: Driven + ?Sized>(
        &self,
        page: &P,
        (events, watch): (&mut PageEvents, &mut Watch),
        walk: &mut Walk,
        stride: Stride,
    ) -> Result<bool, ScrapeError> {
        let until = ready::watch_until(self.ctx.deadline).min(watch.time_up_at());
        if Instant::now() >= until {
            return Ok(false);
        }
        let rules = self.judge.set();
        let mut sight = ready::Sight::new(watch, events, &rules);
        let walked = tokio::time::timeout_at(until, async {
            match stride {
                // A walk down that moved nothing (a page its view shows
                // whole) left the page at rest as it was: what the walk
                // does at rest follows at once.
                Stride::Down => {
                    walk.down(page.seen(), Some(&mut sight)).await?;
                    if walk.moved() {
                        Ok(true)
                    } else {
                        walk.at_rest(page.seen(), &mut sight).await
                    }
                }
                Stride::AtRest => walk.at_rest(page.seen(), &mut sight).await,
                Stride::Back => walk.back(page.seen()).await.map(|()| false),
            }
        })
        .await;
        match &walked {
            Ok(Err(PageError::Moved(why))) => {
                tracing::debug!(url = %self.ctx.url(), %why, ?stride, "the page went to another document under the walk");
            }
            Ok(Err(err)) => {
                return Err(ScrapeError::engine(
                    format!("the walk ({stride:?})"),
                    err.clone(),
                ));
            }
            _ => {}
        }
        Ok(match walked {
            Ok(Ok(did)) => did,
            // The walk down cut short did something when it moved the
            // window.
            _ if stride == Stride::Down => walk.moved(),
            Ok(Err(_)) => false,
            Err(_) => true,
        })
    }

    /// Watch the page until it is ready by what its step is for (`load`),
    /// and judge it then, the document it shows, the page's times and its
    /// requests noted in the step's record after.
    pub(super) async fn wait_ready<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        watched: (&mut PageEvents, &mut Watch, Documents),
        load: Load,
        done: &Done,
        acted_on: bool,
    ) -> Result<(Look, Moment), ScrapeError> {
        let waited = self
            .waiting(
                part,
                page,
                (&mut *watched.0, &mut *watched.1, watched.2),
                load,
                done,
                acted_on,
            )
            .await;
        self.ctx.notes.shows(watched.1.documents());
        self.ctx.notes.watched(watched.1.times(self.started));
        self.ctx.notes.requests(self.policy.requests());
        waited
    }

    /// Whether the check `judgement` shows is waited out, a person's hand
    /// moving over the page while it is ([`Hand`]): one that clears by
    /// itself, no unit still to act on it (`done`), that did not come back
    /// after a unit's answer on a document the page went to since it was
    /// first watched (`moved_on`). The one decision of either judgement of
    /// a document: by its reply as it commits, and in full once parsed.
    fn waits_out(&self, judgement: Option<&Judgement>, done: &Done, moved_on: bool) -> bool {
        let Some(check) = judgement
            .filter(|judgement| judgement.clears_unattended())
            .and_then(|judgement| judgement.check.as_ref())
        else {
            return false;
        };
        let check = check.id.as_str();
        let solves = self.acting.solves(check, done, self.ctx.may_ask_outside());
        let came_back = moved_on && done.answered(check);
        !solves && !came_back
    }

    /// Judges each document by its reply as it commits (a check it shows
    /// is waited on, or looked at, at once) and in full once parsed:
    /// withheld ends the wait; a check waited out ([`Drive::waits_out`]) is
    /// waited on within its time, a person's hand moving over it until its
    /// document goes ([`Hand`]), and re-judged on change. Session steps end at the
    /// first parsed non-challenge document, or at rest once `acted_on`. Otherwise
    /// the page is judged at rest or when its time is up (renderers only
    /// then); a page its step delivers judged incomplete when its time is up
    /// fails there, not whole ([`Watch::unready`]). Looks of a document the
    /// page left (`moved`) or invalidated by released unit scripts (`let_go`)
    /// are dropped and watching continues. Returns the look and when it was
    /// taken.
    async fn waiting<T: Part>(
        &self,
        part: &T,
        page: &T::Page,
        (events, watch, documents): (&mut PageEvents, &mut Watch, Documents),
        load: Load,
        done: &Done,
        acted_on: bool,
    ) -> Result<(Look, Moment), ScrapeError> {
        let rules = self.judge.set();
        let reads_loading = !watch.rendered();
        let mut challenged = false;
        let mut hand = Hand::default();
        let watched = watch.documents();
        loop {
            let until = ready::watch_until(self.ctx.deadline);
            let want = Want {
                rest: (load.delivers_page || acted_on) && !challenged,
                changes: challenged,
            };
            let moment = hand
                .during(watch.wait(page, events, &rules, want, until))
                .await
                .map_err(|err| ScrapeError::engine("the hand on a check waited out", err))?;
            match moment {
                // A document the page got nothing to show for, its first
                // as any other.
                Moment::Committed { error_page: true } => {
                    return Err(went_to(part, self.judge, watch));
                }
                // Each engine says the step's document came as its reply
                // comes (`EngineNotes::document_came`). The hand rests on a
                // check's document alone: a new one is judged first. A
                // renderer's reply was judged as it was fetched.
                Moment::Committed { .. } if !reads_loading => {
                    hand.off();
                    continue;
                }
                // A check its reply alone shows is judged as the document
                // commits, not once it is parsed, which the check's own
                // script may hold back (2026-12-07: Kasada's 429
                // parsed after 3 s on realtor, or never). One waited out
                // has the hand put on it at once; any other is looked at
                // at once, to be acted on or to end the step.
                Moment::Committed { .. } => {
                    hand.off();
                    let (status, judgement) =
                        match self.replied(part, page, watch, documents).await {
                            Err(ScrapeError::Moved(why)) => {
                                self.moved(watch, &why)?;
                                challenged = false;
                                continue;
                            }
                            replied => replied?,
                        };
                    let Some(judgement) = judgement.filter(Judgement::is_challenge) else {
                        continue;
                    };
                    if self.waits_out(Some(&judgement), done, watch.documents() > watched) {
                        self.judged(watch, status, Some(&judgement));
                        challenged = true;
                        hand.on(page.seen());
                        continue;
                    }
                }
                Moment::KeptNavigating => return Err(watch.kept_navigating()),
                Moment::Gone => return Err(part.failure(Failing::Gone)),
                Moment::Failed => return Err(watch.failure()),
                Moment::DomContentLoaded | Moment::Changed if !reads_loading => continue,
                Moment::DomContentLoaded
                | Moment::Changed
                | Moment::Rest
                | Moment::TimeUp
                | Moment::Until => {}
            }
            let look = match self
                .look(part, page, watch, load.delivers_page, documents)
                .await
            {
                // The document it goes to is a page of its own.
                Err(ScrapeError::Moved(why)) => {
                    self.moved(watch, &why)?;
                    challenged = false;
                    hand.off();
                    continue;
                }
                look => look?,
            };
            // The page's time is up by what the look leaves of it: a check's bound
            // that ran out on a page the look finds showing none gives it its
            // document's time again.
            let time_up = match moment {
                Moment::TimeUp => Instant::now() >= watch.time_up_at(),
                Moment::Until => true,
                _ => false,
            };
            // A page its step delivers still incomplete when its time ran out
            // is not whole: the bound decides, and nothing more is done on it.
            if load.delivers_page
                && time_up
                && let Some(j) = look.judgement().filter(|j| j.is_incomplete())
            {
                return Err(watch.unready(&rules, &j.rule, Instant::now()));
            }
            if !reads_loading {
                return Ok((look, moment));
            }
            // What the units' scripts hold of the document goes on as the
            // page made it, but what a unit still to act on the check it
            // shows holds; the page goes on from what went: it is watched
            // on, to the document it goes to. Read of the page as the look
            // is, by the same time.
            let went = tokio::time::timeout_at(
                self.read_by(watch),
                self.acting.let_go(page.seen(), look.check(), done),
            )
            .await
            .map_err(|_| part.failure(Failing::Stuck))?;
            if went {
                challenged = false;
                hand.off();
                continue;
            }
            let last = moment == Moment::Rest || time_up;
            // A check that clears by itself reads whether a person is
            // there while it does (2026-12-07: Kasada's, AWS
            // WAF's): a hand rests on the page while it is waited on, to
            // its time. Any other check, one come back after its unit's
            // answer among them, is withheld below.
            if self.waits_out(look.judgement(), done, watch.documents() > watched) {
                if time_up {
                    return Ok((look, moment));
                }
                challenged = true;
                hand.on(page.seen());
                continue;
            }
            challenged = false;
            hand.off();
            let parsed = moment == Moment::DomContentLoaded;
            if look.withheld() || last || (!load.delivers_page && parsed) {
                return Ok((look, moment));
            }
        }
    }
}
