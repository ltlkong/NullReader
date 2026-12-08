//! A page a user's step delivered, filed among its origin's templates ([`nr_shared::templates`]),
//! off the step's path.

use std::sync::Arc;

use bytes::Bytes;
use doc_markdown::{ParseOptions, ParsedPage};
use nr_shared::error::chain;
use nr_shared::held::weigh::weight;
use nr_shared::machine::Capacity;
use nr_shared::stores::BusError;
use nr_shared::templates::{self, StoredTemplate, TemplateStore};
use nr_shared::time::Clock;
use tokio::sync::Semaphore;
use url::Url;
use url_templates::Template;

use crate::runtime::config::machine::Filings;

/// Files the pages the scraper's steps delivered.
pub(crate) struct TemplateFiler {
    store: Arc<dyn TemplateStore>,
    clock: Clock,
    /// The filings at once.
    room: Capacity,
    /// What the pages waiting to be filed or being filed may still weigh, a permit a byte
    /// ([`weight`]).
    held: Arc<Semaphore>,
}

/// Why a page was not filed.
#[derive(Debug, thiserror::Error)]
enum NotFiled {
    #[error("its address does not read")]
    Address(#[source] url::ParseError),
    #[error("its template was not made")]
    Read(#[source] tokio::task::JoinError),
    #[error("the templates were not written")]
    Store(#[source] BusError),
}

impl TemplateFiler {
    /// Filing into `store` as `filings` says (how many at once, what they may hold), the time of
    /// each filing read by `clock`.
    pub(crate) fn new(store: Arc<dyn TemplateStore>, clock: Clock, filings: Filings) -> Arc<Self> {
        let bytes = usize::try_from(filings.bytes)
            .unwrap_or(usize::MAX)
            .min(Semaphore::MAX_PERMITS);
        Arc::new(Self {
            store,
            clock,
            room: filings.at_once,
            held: Arc::new(Semaphore::new(bytes)),
        })
    }

    /// File the page `document` that a step of a task at `url` on `origin` delivered, in the
    /// background, held until it is filed. One that does not fit in what the pages waiting or being
    /// filed may weigh is not filed: no step needs it.
    pub(crate) fn file(
        self: &Arc<Self>,
        origin: String,
        url: String,
        document: Bytes,
        charset: Option<String>,
    ) {
        let (address, page) = ((origin, url), (document, charset));
        let weighs = weight(&address, &page);
        let Ok(held) = self.held.clone().try_acquire_many_owned(weighs) else {
            let (origin, url) = &address;
            tracing::debug!(%origin, %url, bytes = weighs, "page not filed among its site's templates: the pages being filed hold all their room");
            return;
        };
        let ((origin, url), (document, charset)) = (address, page);
        let filer = self.clone();
        tokio::spawn(async move {
            let _held = held;
            match filer.filed(&origin, &url, document, charset).await {
                Ok(filed) => {
                    tracing::debug!(%origin, %url, template = %filed.id, text = %filed.template.text(), pages = filed.template.pages, "page filed among its site's templates");
                }
                Err(err) => {
                    tracing::warn!(%origin, %url, error = %chain(&err), "page not filed among its site's templates");
                }
            }
        });
    }

    async fn filed(
        &self,
        origin: &str,
        url: &str,
        document: Bytes,
        charset: Option<String>,
    ) -> Result<StoredTemplate, NotFiled> {
        let address = Url::parse(url).map_err(NotFiled::Address)?;
        let _turn = self.room.place().await;
        let page = tokio::task::spawn_blocking(move || {
            page_template(&document, charset.as_deref(), &address)
        })
        .await
        .map_err(NotFiled::Read)?;
        templates::file(self.store.as_ref(), origin, &page, self.clock.now_ms())
            .await
            .map_err(NotFiled::Store)
    }
}

/// The template of the page `document` by itself, read by `charset`, at `url`.
fn page_template(document: &[u8], charset: Option<&str>, url: &Url) -> Template {
    let text = html_encoding::decode(document, charset);
    let page = ParsedPage::parse(&text, Some(url), &ParseOptions::default())
        .expect("a parse no one stops runs to its end");
    url_templates::of_page(&page).expect("a page parsed at its address has a template")
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/templates/mod.rs"]
mod tests;
