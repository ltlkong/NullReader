//! The parsers' seed kind ([`nr_shared::seed`]; sets in `worker.seeds.parser`, directories in
//! `seed/parser`).

mod kind;
mod schema;

pub use self::kind::ParserSeed;
pub(crate) use self::schema::{FrameLines, PagingSeed, PartsSeed};
