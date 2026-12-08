//! Heavy scraper: the standard heavy engine driving stock Chrome over CDP
//! ([`nr_scraper::engine::heavy::HeavyBrowser`]), configured by the `chrome` section
//! (`config`: where it is, and the window its pages are opened in) and
//! started with stock Chrome's switch (`launch`). Registers
//! as the `chrome` kind; what it outputs is the standard engine's (a reply
//! the browser takes, as `content`) and, from the browser, `screenshot`.

mod config;
mod launch;
#[cfg(test)]
#[path = "../tests/live/lib/mod.rs"]
mod live;

use nr_scraper::{HeavyBrowser, HeavyEngine, RuntimeConfig, Scraper};
use nr_shared::config::ConfigFile;

/// The kind this scraper registers as.
const KIND: &str = "chrome";

/// Run the scraper configured by `file` until told to stop. With `--check-config`, only load the
/// config and exit.
///
/// # Errors
/// When the config does not read, the machine cannot be read, Valkey cannot be reached, or the
/// stored seed data is missing or invalid.
pub async fn run(file: &ConfigFile) -> anyhow::Result<()> {
    let runtime = RuntimeConfig::load(file, KIND)?;
    let chrome = config::load(file)?;
    let scraper = Scraper::start(file, runtime)?;
    let engine = HeavyEngine::new(scraper.runtime().sizes.heavy.clone(), |on_lost| {
        HeavyBrowser::new(
            chrome.browser,
            launch::stock_chrome(),
            chrome.window,
            on_lost,
        )
    });
    scraper.serve(engine).await
}
