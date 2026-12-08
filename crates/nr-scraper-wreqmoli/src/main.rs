//! The light scraper on wreq and moli (`nr_scraper_wreqmoli`).

use nr_shared::config::ConfigFile;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let file = ConfigFile::from_args(env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"))?;
    nr_scraper_wreqmoli::run(&file).await
}
