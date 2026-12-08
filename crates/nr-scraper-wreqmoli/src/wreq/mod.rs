//! HTTP client adaptor: `wreq` behind the light engine's `HttpClient`
//! ([`nr_scraper::interfaces::client`]).

mod fetch;

pub(crate) use fetch::WreqClient;
