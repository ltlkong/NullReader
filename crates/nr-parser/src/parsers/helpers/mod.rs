//! What the parsers share that is no parser:
//!
//! * `page`: what the parsers that read a page take, and the one way each
//!   of them that writes one JSON format converts

mod page;

pub(crate) use self::page::{PAGE, page_json};
