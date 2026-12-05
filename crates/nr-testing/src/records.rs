//! A scratch Postgres database with the tasks' schema, for the live tests ([`nr_shared::records`]).

#[path = "../../nr-shared/tests/support/records/scratch.rs"]
mod scratch;

pub use scratch::*;
