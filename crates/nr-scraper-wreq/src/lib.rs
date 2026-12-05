//! Light scraper of wreq alone: the standard light engine assembled from
//! the `wreq` HTTP client adaptor (`wreq`, with its drift check), with no
//! renderer. Registers as the `wreqonly` kind; what it outputs is the
//! standard engine's (a reply of any kind, as `content`, a robots.txt or a
//! sitemap among them). It serves no page a user asks for
//! (`planner.ladder` does not list it): it fetches a crawl's or a map's
//! robots.txt and sitemap files, the kind `planner.files_kind`
//! names, and background steps that only fetch a reply.

mod wreq;

use nr_scraper::{LightConfig, LightEngine, RuntimeConfig};
use nr_shared::config::ConfigFile;
use nr_shared::machine::Machine;
use nr_shared::model::ScraperKind;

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
    let infra = file.infra()?;
    let machine = Machine::read()?;
    let runtime = RuntimeConfig::load(
        file,
        infra,
        ScraperKind::parse(KIND).map_err(anyhow::Error::msg)?,
        &machine,
        &machine.sampler()?,
    )?;
    let light = LightConfig::load(file)?;
    file.checked()?;
    nr_shared::telemetry::init("scraper-wreq", runtime.infra.log_format);
    let http = WreqClient::new()?;
    let sizes = runtime.sizes.clone();
    let engine = LightEngine::new(http, None, light, sizes.light)?;
    nr_scraper::run(runtime, engine, nr_shared::lifecycle::shutdown_token()).await
}
