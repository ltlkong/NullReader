//! The parser service: every parser ([`nr_parser::Parsers`]).

use nr_parser::{Config, Parsers};
use nr_shared::lifecycle::{Service, serve};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = Service {
        name: "parser",
        binary: env!("CARGO_BIN_NAME"),
        version: env!("CARGO_PKG_VERSION"),
    };
    serve(service, Config::load, |cfg, machine| {
        nr_parser::run(cfg, machine, Parsers::all())
    })
    .await
}
