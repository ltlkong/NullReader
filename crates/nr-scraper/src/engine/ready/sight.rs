//! What the actions module sees of a watched page beyond the window ([`Sight`]).

use crate::actions::{Below, Page, PageError, Sighting};
use crate::engine::live::PageEvents;
use crate::interfaces::ScrapeError;
use crate::judge::Compiled;
use async_trait::async_trait;
use futures::StreamExt;
use serde::Deserialize;
use tokio::time::Instant;

use super::{Moment, Probe, Probes, Want, Watch, probe_call};

/// Where the window and the loaders stand (`probe.js` `sight()`).
const SIGHT: &str = "sight()";

/// The walk brought the loaders in the view back (`probe.js` `broughtBack()`).
const BROUGHT_BACK: &str = "broughtBack()";

/// What the probe reads for the walk.
#[derive(Debug, Deserialize)]
struct Read {
    top: f64,
    width: f64,
    view: f64,
    height: f64,
    in_view: u64,
    /// Below the view: count, the highest one's top, the lowest one's bottom.
    below: (u64, f64, f64),
    above_top: Option<f64>,
    pieces: u64,
}

/// The actions module's sight of a page watched by `watch` through `events`, its readiness told by
/// `rules`.
pub(crate) struct Sight<'a> {
    watch: &'a mut Watch,
    events: &'a mut PageEvents,
    rules: &'a Compiled,
    /// The pieces of content the last sighting counted.
    pieces: Option<u64>,
    /// What the watch told while the page's rest was waited for, given back to it when the sight
    /// ends.
    kept: Vec<Moment>,
}

impl<'a> Sight<'a> {
    pub(crate) fn new(
        watch: &'a mut Watch,
        events: &'a mut PageEvents,
        rules: &'a Compiled,
    ) -> Self {
        Self {
            watch,
            events,
            rules,
            pieces: None,
            kept: Vec::new(),
        }
    }
}

impl Drop for Sight<'_> {
    fn drop(&mut self) {
        // Told before whatever the watch holds now.
        let mut kept = std::mem::take(&mut self.kept);
        kept.append(&mut self.watch.pending);
        self.watch.pending = kept;
    }
}

/// The page as the actions module reads it, asked the watch's probe.
struct Acted<'a>(&'a dyn Page);

impl Probes for Acted<'_> {
    fn probe(&self, expression: String) -> Probe<'_> {
        Box::pin(async move {
            self.0.read(&expression).await.map_err(|err| match err {
                PageError::Moved(why) => ScrapeError::Moved(why),
                err => ScrapeError::engine("probe", err),
            })
        })
    }
}

/// What the probe answers to `expression` on `page`.
async fn probe(page: &dyn Page, expression: &str) -> Result<serde_json::Value, PageError> {
    match page.read(expression).await {
        Ok(serde_json::Value::Null) => Err(PageError::Tool(
            "the probe is not on the page's document".into(),
        )),
        Ok(value) => Ok(value),
        Err(PageError::Misfit(why)) => Err(PageError::Tool(why)),
        Err(err) => Err(err),
    }
}

#[async_trait]
impl crate::actions::Sight for Sight<'_> {
    async fn sight(&mut self, page: &dyn Page) -> Result<Sighting, PageError> {
        let value = probe(page, &probe_call(&self.watch.left_behind, SIGHT)).await?;
        let read: Read = serde_json::from_value(value)
            .map_err(|e| PageError::Tool(format!("not the probe's sight: {e}")))?;
        self.watch.drain(self.events);
        let requests_open = self.watch.activity.counted(Instant::now()).requests_open;
        let new_content = self
            .pieces
            .map_or(0, |before| read.pieces.saturating_sub(before));
        self.pieces = Some(read.pieces);
        let (below, first_top, lowest_bottom) = read.below;
        Ok(Sighting {
            top: read.top,
            width: read.width,
            view: read.view,
            height: read.height,
            in_view: read.in_view,
            below: (below > 0).then_some(Below {
                first_top,
                lowest_bottom,
            }),
            above: read.above_top,
            new_content,
            requests_open,
        })
    }

    async fn brought_back(&mut self, page: &dyn Page) -> Result<(), PageError> {
        probe(page, &probe_call(&self.watch.left_behind, BROUGHT_BACK)).await?;
        // What the watch read of the page before counts none of them.
        self.watch.read_anew = true;
        Ok(())
    }

    /// The page's events are taken as they come meanwhile (kept for the watch's next wait), so
    /// that the check's bound moves with its vendor's requests and ends with its document.
    #[expect(
        clippy::disallowed_methods,
        reason = "the check's bound, an upper bound the watch says, moved by the page's events"
    )]
    async fn check_over(&mut self) {
        loop {
            self.watch.drain(self.events);
            let over = self.watch.check_over_at();
            if over.is_some_and(|over| Instant::now() >= over) {
                return;
            }
            let gone = self.watch.pending.contains(&Moment::Gone);
            let bound = async {
                match over {
                    Some(over) => tokio::time::sleep_until(over).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                event = self.events.next(), if !gone => match event {
                    Some(event) => self.watch.event(event, Instant::now()),
                    None => self.watch.pending.push(Moment::Gone),
                },
                () = bound => {}
            }
        }
    }

    /// The page is read as it is first.
    async fn rest(&mut self, page: &dyn Page, until: Instant) -> Result<bool, PageError> {
        self.watch.read_anew = true;
        let want = Want {
            rest: true,
            changes: false,
        };
        loop {
            match self
                .watch
                .wait(&Acted(page), self.events, self.rules, want, until)
                .await
            {
                Moment::Rest => return Ok(true),
                Moment::Until => return Ok(false),
                moment
                @ (Moment::Committed { .. } | Moment::DomContentLoaded | Moment::Changed) => {
                    self.kept.push(moment);
                }
                moment => {
                    if matches!(moment, Moment::Gone | Moment::Failed) {
                        self.kept.push(moment);
                    }
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "an action's target waited for on a page whose readiness can no longer be told (its time up, gone, unmeasured): the target's own bound, raced against the target coming"
                    )]
                    tokio::time::sleep_until(until).await;
                    return Ok(false);
                }
            }
        }
    }
}
