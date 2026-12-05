//! The `branding` parser: the site's names, taglines, colours, logo candidates and style, read from
//! the requested page only (nothing is fetched).

mod outputs;
mod services;

pub(super) use services::dispatch::BrandingParser;
