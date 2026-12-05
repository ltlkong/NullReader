//! The parser service: every parser ([`nr_parser::Parsers`]).

use nr_parser::{Config, Parsers};
use nr_shared::config::ConfigFile;
use nr_shared::machine::Machine;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let file = ConfigFile::from_args(env!("CARGO_BIN_NAME"), env!("CARGO_PKG_VERSION"))?;
    let infra = file.infra()?;
    let machine = Machine::read()?;
    let cfg = Config::load(&file, infra, &machine)?;
    file.checked()?;
    nr_shared::telemetry::init("parser", cfg.infra.log_format);
    nr_parser::run(cfg, machine, Parsers::all()).await
}
