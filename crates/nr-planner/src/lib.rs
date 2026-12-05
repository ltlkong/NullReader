//! Planner: makes, plans and ends every task. Scrapers run steps and parsers
//! run parses ([`nr_shared::tasks`]); the planner decides the rest.
//!
//! It does a task's two Postgres writes (create and end); everything else is in Valkey. Writes are
//! conditional on the task being unchanged, so retries and races never apply twice.

mod app;
mod config;
mod helpers;
mod middleware;
mod records;
mod routes;
mod services;

pub use app::run;
pub use config::Config;
