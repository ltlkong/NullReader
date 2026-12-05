//! The `records` parser: a page's repeated items read as rows, with no per-site selectors and no
//! LLM.

mod helpers;
mod outputs;
mod services;

pub(super) use services::dispatch::RecordsParser;
