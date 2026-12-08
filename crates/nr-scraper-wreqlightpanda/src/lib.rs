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

use nr_scraper::{LightConfig, LightEngine, LightRenderer, Renderer, RuntimeConfig, Scraper};
use nr_shared::config::ConfigFile;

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
    let runtime = RuntimeConfig::load(file, KIND)?;
    let render = file.optional_section::<lightpanda::Config>()?;
    let light = LightConfig::load(file)?;
    let scraper = Scraper::start(file, runtime)?;
    let renderer = render.map(|cfg| {
        Box::new(LightRenderer::new(
            Lightpanda::new(cfg),
            &scraper.runtime().sampler,
        )) as Box<dyn Renderer>
    });
    let sizes = scraper.runtime().sizes.light.clone();
    let engine = LightEngine::new(WreqClient::new()?, renderer, light, sizes)?;
    scraper.serve(engine).await
}
