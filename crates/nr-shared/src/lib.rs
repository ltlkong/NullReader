//! Contracts and infrastructure shared by every nullreader service. No business decisions live here.
//!
//! Without the default `server` feature it is only the API client model, with no Valkey, Postgres
//! or HTTP server dependencies.

// The stand-ins in `tests/support/` name this crate by its name.
#[cfg(test)]
extern crate self as nr_shared;

pub mod api;
#[cfg(feature = "server")]
pub mod bus;
#[cfg(feature = "server")]
pub mod cancel;
#[cfg(feature = "server")]
pub mod clients;
#[cfg(feature = "server")]
pub mod config;
#[cfg(feature = "server")]
pub mod counts;
#[cfg(feature = "server")]
pub mod element_traces;
pub mod error;
#[cfg(feature = "server")]
pub mod held;
#[cfg(feature = "server")]
pub mod http;
#[cfg(feature = "server")]
pub mod learning;
#[cfg(feature = "server")]
pub mod lease;
#[cfg(feature = "server")]
pub mod lifecycle;
#[cfg(feature = "server")]
pub mod machine;
pub mod mask;
pub mod model;
#[cfg(feature = "server")]
pub mod pool;
pub mod producer;
pub mod proxy_pool;
#[cfg(any(test, feature = "postgres"))]
pub mod records;
#[cfg(feature = "server")]
pub mod registry;
#[cfg(feature = "server")]
pub mod resources;
#[cfg(feature = "server")]
pub mod retry;
#[cfg(feature = "server")]
pub mod sched;
#[cfg(feature = "server")]
pub mod seed;
#[cfg(feature = "server")]
pub mod sessions;
#[cfg(feature = "server")]
pub mod site;
#[cfg(feature = "server")]
pub mod storage_key;
#[cfg(feature = "server")]
pub mod stores;
#[cfg(feature = "server")]
pub mod tasks;
#[cfg(feature = "server")]
pub mod telemetry;
#[cfg(feature = "server")]
pub mod templates;
#[cfg(feature = "server")]
pub mod time;
#[cfg(feature = "server")]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the storage layer's folder: the one place that speaks to Valkey"
)]
pub mod valkey;
