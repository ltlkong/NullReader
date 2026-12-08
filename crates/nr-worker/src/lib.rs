//! Worker: storage, side effects and backstops.
//!
//! * storage: local staging S3 stores plus one remote store, streamed by
//!   storage key, synced to remote on a timetable and expired
//! * public reads forwarded by the gateway: task state and files
//!   (Valkey first, then Postgres)
//! * the task timetable: deadlines, lease ends and store runs, handing tasks
//!   back to the planners
//! * the sweep: fails tasks still TODO `UNFINISHED_AFTER_MS` past their deadline
//! * session pool, proxy pool (seeds and health checks) and seed data

mod app;
mod config;
mod routes;
mod services;

pub use app::run;
pub use config::Config;
