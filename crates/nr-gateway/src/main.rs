//! The gateway, of either product.

use nr_gateway::Config;
use nr_shared::lifecycle::{Service, serve};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = Service {
        name: "gateway",
        binary: env!("CARGO_BIN_NAME"),
        version: env!("CARGO_PKG_VERSION"),
    };
    serve(service, Config::load, nr_gateway::run).await
}
