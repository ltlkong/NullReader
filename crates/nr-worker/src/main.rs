//! The worker (`nr_worker`).

use nr_shared::lifecycle::{Service, serve};
use nr_worker::Config;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = Service {
        name: "worker",
        binary: env!("CARGO_BIN_NAME"),
        version: env!("CARGO_PKG_VERSION"),
    };
    serve(service, Config::load, nr_worker::run).await
}
