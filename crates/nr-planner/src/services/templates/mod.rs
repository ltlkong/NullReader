//! Site templates: an origin's patterns of alike pages ([`nr_shared::templates`]), filed by the
//! scrapers that delivered them.

use std::sync::Arc;

use nr_shared::held::{self, Follow, Held};
use nr_shared::stores::BusError;
use nr_shared::templates::{Applied, OriginTemplates, TemplateChange, TemplateStore};
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Clone)]
pub(crate) struct HeldTemplates {
    store: Arc<dyn TemplateStore>,
    clock: Clock,
    /// Each origin's templates, as read and kept by the filings heard.
    held: Arc<Held<String, Arc<OriginTemplates>>>,
}

impl std::fmt::Debug for HeldTemplates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldTemplates")
            .field("clock", &self.clock)
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

impl HeldTemplates {
    /// Holding origins' templates that weigh `bytes` in all; the time read by `clock`.
    pub(crate) fn new(store: Arc<dyn TemplateStore>, clock: Clock, bytes: u64) -> Self {
        Self {
            store,
            clock,
            held: Arc::new(Held::new(bytes)),
        }
    }

    /// Hold the origins' templates, until `shutdown` ([`held::follow`]).
    pub(crate) async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow(token, hear),
            shutdown,
        )
        .await;
    }

    /// The id of the template a task's address is under before its page is fetched, when one
    /// matches.
    pub(crate) async fn match_url(
        &self,
        origin: &str,
        url: &str,
    ) -> Result<Option<String>, BusError> {
        let Ok(url) = Url::parse(url) else {
            return Ok(None);
        };
        let now_ms = self.clock.now_ms();
        let known = self.known(origin, now_ms).await?;
        let kept = known
            .templates
            .iter()
            .filter(|template| template.kept_at(now_ms));
        Ok(url_templates::match_of(kept, &url).map(|t| t.id.clone()))
    }

    /// The origin's templates: what is held while one of them is kept, or what the store has.
    async fn known(&self, origin: &str, now_ms: u64) -> Result<Arc<OriginTemplates>, BusError> {
        let key = origin.to_string();
        if self.held.get(&key).is_some_and(|held| held.gone_at(now_ms)) {
            self.held.forget(&key);
        }
        let read = async { self.store.read(origin).await.map(Arc::new) };
        self.held.get_or_read(&key, read).await
    }
}

/// What a planner holds of the templates, kept by the filings heard.
impl Follow for HeldTemplates {
    type Change = TemplateChange;

    async fn read(&self) -> Result<(), BusError> {
        self.held.read_afresh();
        Ok(())
    }

    fn apply(&self, change: TemplateChange) {
        let key = change.origin;
        let mut missed = false;
        self.held.change(&key, |held| {
            missed = Arc::make_mut(held).apply(change.version, &change.template) == Applied::Missed;
        });
        if missed {
            self.held.forget(&key);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/templates/mod.rs"]
mod tests;
