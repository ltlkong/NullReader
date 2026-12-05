//! Cross-cutting HTTP layers: a request's body limit.

mod limits;

pub(crate) use limits::with_body_limit;
