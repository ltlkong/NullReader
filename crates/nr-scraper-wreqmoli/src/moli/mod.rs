//! Light renderer adaptor for moli (github.com/lexmount/moli), driven over CDP
//! ([`nr_scraper::engine::light::LightRenderer`]).

mod config;
mod render;

pub(crate) use config::Config;
pub(crate) use render::Moli;
