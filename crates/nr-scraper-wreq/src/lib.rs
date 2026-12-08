//! HTTP scraper of wreq alone: the standard light engine assembled from
//! the `wreq` HTTP client adaptor (`wreq`, with its drift check), with no
//! renderer, so of class http. Registers as the `wreqonly` kind; what it outputs is the
//! standard engine's (a reply of any kind, as `content`, a robots.txt or a
//! sitemap among them). It serves no page a user asks for
//! (`planner.ladder` does not list it): it fetches a crawl's or a map's
//! robots.txt and sitemap files, the kind `planner.files_kind`
//! names, and background steps that only fetch a reply.

mod wreq;

use nr_scraper::{LightConfig, LightEngine, RuntimeConfig, Scraper};
use nr_shared::config::ConfigFile;

use crate::wreq::WreqClient;

/// The kind this scraper registers as.
const KIND: &str = "wreqonly";

/// Run the scraper configured by `file` until told to stop. With `--check-config`, only load the
/// config and exit.
///
/// # Errors
/// When the config does not read, the machine cannot be read, the HTTP client cannot be built,
/// Valkey cannot be reached, or the stored seed data is missing or invalid.
pub async fn run(file: &ConfigFile) -> anyhow::Result<()> {
    let runtime = RuntimeConfig::load(file, KIND)?;
    let light = LightConfig::load(file)?;
    let scraper = Scraper::start(file, runtime)?;
    let sizes = scraper.runtime().sizes.light.clone();
    let engine = LightEngine::new(WreqClient::new()?, None, light, sizes)?;
    scraper.serve(engine).await
}
