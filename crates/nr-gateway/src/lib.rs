//! Gateway: the public HTTP API and MCP server.
//!
//! HTTP routes forward to the planner or worker. MCP tools compose the same APIs.

mod app;
mod config;
mod middleware;
mod routes;
mod services;

pub use app::run;
pub use config::Config;
