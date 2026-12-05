//! Cross-cutting HTTP layers, all stock tower: the in-flight limit.

mod limits;

pub(crate) use limits::with_load_shed;
