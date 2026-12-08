//! Shared test support, a dev-dependency only: in-memory stand-ins for the
//! storage interfaces, a loopback worker API (`producer`), judges and their
//! corpus checks (`judge`, `markdown`), action programs, the light
//! renderers' live harness (`light`), a counting
//! allocator (`alloc`), log capture (`logs`), a fixed capacity (`machine`)
//! and a scratch Postgres for live tests (`records`).

#![allow(
    clippy::unwrap_used,
    reason = "test support: a failed unwrap fails the test that called it"
)]

// The shared files name this crate by its name too.
extern crate self as nr_testing;

pub mod actions;
pub mod alloc;
/// Counts by minute in memory ([`nr_shared::stores::MinuteCountStore`]).
#[path = "../../nr-shared/tests/support/stores/counts.rs"]
pub mod counts;
/// What the sites keep of the elements selectors found, in memory ([`nr_shared::element_traces`]).
#[path = "../../nr-shared/tests/support/element_traces/memory.rs"]
pub mod element_traces;
pub mod engine;
/// Made-up formats: a test scraper's document, what test parsers make of it, and a binary file only
/// a test heavy scraper outputs.
#[path = "../../nr-shared/tests/support/model/format.rs"]
pub mod formats;
pub mod judge;
/// Made-up scraper kinds, light and heavy.
#[path = "../../nr-shared/tests/support/model/kind.rs"]
pub mod kinds;
/// The learned rows' store in memory ([`nr_shared::learning`]).
#[path = "../../nr-shared/tests/support/learning/memory.rs"]
pub mod learning;
/// Leases in memory ([`nr_shared::stores::LeaseStore`]).
#[path = "../../nr-shared/tests/support/stores/lease.rs"]
pub mod lease;
pub mod light;
pub mod logs;
/// A capacity of a given number of places.
#[path = "../../nr-shared/tests/support/machine/places.rs"]
pub mod machine;
pub mod markdown;
pub mod parser;
/// Pools in memory ([`nr_shared::pool`]).
#[path = "../../nr-shared/tests/support/pool/memory.rs"]
pub mod pool;
/// A worker's storage API on a loopback port, for the output path of scrapers and parsers
/// ([`nr_shared::producer`]).
#[path = "../../nr-shared/tests/support/producer/worker.rs"]
pub mod producer;
/// The proxy pool's store in memory ([`nr_shared::proxy_pool`]).
#[path = "../../nr-shared/tests/support/proxy_pool/memory.rs"]
pub mod proxy_pool;
/// A scratch Postgres database with the tasks' schema, for the live tests ([`nr_shared::records`]).
#[path = "../../nr-shared/tests/support/records/scratch.rs"]
pub mod records;
/// The registry's store in memory ([`nr_shared::registry`]).
#[path = "../../nr-shared/tests/support/registry/memory.rs"]
pub mod registry;
/// The resource store's heads in memory ([`nr_shared::resources`]).
#[path = "../../nr-shared/tests/support/resources/memory.rs"]
pub mod resources;
/// A timetable in memory ([`nr_shared::sched`]).
#[path = "../../nr-shared/tests/support/sched/memory.rs"]
pub mod sched;
/// Seed data's store in memory ([`nr_shared::seed`]).
#[path = "../../nr-shared/tests/support/seed/memory.rs"]
pub mod seed;
/// The session pool's store in memory ([`nr_shared::sessions`]).
#[path = "../../nr-shared/tests/support/sessions/memory.rs"]
pub mod sessions;
/// URL cleaners ([`nr_shared::site`]).
#[path = "../../nr-shared/tests/support/site/clean.rs"]
pub mod site;
/// Task management's store in memory ([`nr_shared::tasks`]).
#[path = "../../nr-shared/tests/support/tasks/memory.rs"]
pub mod tasks;
/// Site templates' store in memory ([`nr_shared::templates`]).
#[path = "../../nr-shared/tests/support/templates/memory.rs"]
pub mod templates;
