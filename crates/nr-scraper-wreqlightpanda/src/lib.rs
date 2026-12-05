//! Light scraper: the standard light engine assembled from the `wreq` HTTP
//! client adaptor (`wreq`) and, when the config file has a `lightpanda`
//! section, the engine's renderer on Lightpanda (`lightpanda`). Registers
//! as the `wreqlightpanda` kind; what it outputs is the standard engine's
//! (a reply of any kind, as `content`).

mod lightpanda;
#[cfg(test)]
#[path = "../tests/live/lib/mod.rs"]
mod live;
mod wreq;

use nr_scraper::{LightConfig, LightEngine, LightRenderer, Renderer, RuntimeConfig};
use nr_shared::config::ConfigFile;
use nr_shared::machine::Machine;
use nr_shared::model::ScraperKind;

use crate::lightpanda::Lightpanda;
use crate::wreq::WreqClient;

/// The kind this scraper registers as.
const KIND: &str = "wreqlightpanda";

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
    let render_cfg = file.optional_section::<lightpanda::Config>()?;
    let light = LightConfig::load(file)?;
    file.checked()?;
    nr_shared::telemetry::init("scraper-wreqlightpanda", runtime.infra.log_format);
    let http = WreqClient::new()?;
    let sizes = runtime.sizes.clone();
    let renderer = render_cfg.map(|cfg| {
        tracing::info!(cdp_url = %cfg.cdp_url, "lightpanda rendering enabled");
        Box::new(LightRenderer::new(Lightpanda::new(cfg), &runtime.sampler)) as Box<dyn Renderer>
    });
    let engine = LightEngine::new(http, renderer, light, sizes.light)?;
    nr_scraper::run(runtime, engine, nr_shared::lifecycle::shutdown_token()).await
}
