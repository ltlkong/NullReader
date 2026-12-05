//! A page a user's step delivered, filed among its origin's templates ([`nr_shared::templates`]),
//! off the step's path.

use std::sync::Arc;

use bytes::Bytes;
use html_markdown::{ParseOptions, ParsedPage};
use nr_shared::bus::BusError;
use nr_shared::error::chain;
use nr_shared::machine::Capacity;
use nr_shared::templates::{self, StoredTemplate, TemplateStore};
use nr_shared::time::Clock;
use url::Url;
use url_templates::Template;

/// Files the pages the scraper's steps delivered.
pub(crate) struct TemplateFiler {
    store: Arc<dyn TemplateStore>,
    clock: Clock,
    /// The filings at once.
    room: Capacity,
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
    /// Filing into `store`, `at_once` pages at a time, the time of each filing read by `clock`.
    pub(crate) fn new(store: Arc<dyn TemplateStore>, clock: Clock, at_once: Capacity) -> Arc<Self> {
        Arc::new(Self {
            store,
            clock,
            room: at_once,
        })
    }

    /// File the page `document` that a step of a task at `url` on `origin` delivered, in the
    /// background.
    pub(crate) fn file(
        self: &Arc<Self>,
        origin: String,
        url: String,
        document: Bytes,
        charset: Option<String>,
    ) {
        let filer = self.clone();
        tokio::spawn(async move {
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
    let page = ParsedPage::parse(&text, url, &ParseOptions::default())
        .expect("a parse no one stops runs to its end");
    url_templates::of_page(&page)
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/templates/mod.rs"]
mod tests;
