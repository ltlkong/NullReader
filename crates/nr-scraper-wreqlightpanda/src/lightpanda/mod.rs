//! Light renderer adaptor for Lightpanda, driven over CDP
//! ([`nr_scraper::engine::light::LightRenderer`]), one connection per page.

mod config;
mod render;

pub(crate) use config::Config;
pub(crate) use render::Lightpanda;
