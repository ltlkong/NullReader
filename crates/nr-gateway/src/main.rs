//! The gateway, of either product.

use nr_gateway::Config;
use nr_shared::config::ConfigFile;
use nr_shared::machine::Machine;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let file = ConfigFile::from_args(env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"))?;
    let infra = file.infra()?;
    let machine = Machine::read()?;
    let cfg = Config::load(&file, infra, &machine)?;
    file.checked()?;
    nr_shared::telemetry::init("gateway", cfg.infra.log_format);
    nr_gateway::run(cfg, machine).await
}
