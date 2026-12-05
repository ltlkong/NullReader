//! Heavy scraper: the standard heavy engine driving stock Chrome over CDP
//! ([`nr_scraper::engine::heavy::HeavyBrowser`]), configured by the `chrome` section
//! (`config`) and started with stock Chrome's switch (`launch`). Registers
//! as the `chrome` kind; what it outputs is the standard engine's (a reply
//! the browser takes, as `content`) and, from the browser, `screenshot`.

mod config;
mod launch;
#[cfg(test)]
#[path = "../tests/live/lib/mod.rs"]
mod live;

use nr_scraper::{HeavyEngine, RuntimeConfig};
use nr_shared::config::ConfigFile;
use nr_shared::machine::Machine;
use nr_shared::model::ScraperKind;

use crate::config::Config;

/// The kind this scraper registers as.
const KIND: &str = "chrome";

/// Run the scraper configured by `file` until told to stop. With `--check-config`, only load the
/// config and exit.
///
/// # Errors
/// When the config does not read, the machine cannot be read, Valkey cannot be reached, or the
/// stored seed data is missing or invalid.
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
    let cfg = Config::load(file)?;
    file.checked()?;
    nr_shared::telemetry::init("scraper-chrome", runtime.infra.log_format);
    let engine = HeavyEngine::new(runtime.sizes.heavy.clone(), |on_lost| {
        launch::browser(cfg, on_lost)
    });
    nr_scraper::run(runtime, engine, nr_shared::lifecycle::shutdown_token()).await
}
