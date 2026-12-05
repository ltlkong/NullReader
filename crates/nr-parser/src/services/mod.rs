//! * `parses`: the parses picked from this parser's pool, each run (its
//!   work: its document read, converted, its formats stored) and its
//!   record written into its task (its report)
//! * `notice_lists`: the notice lists the worker downloaded, compiled and
//!   followed

pub(crate) mod notice_lists;
pub(crate) mod parses;
