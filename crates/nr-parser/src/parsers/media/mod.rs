//! The `media` parser: the images, videos and audio a page's HTML names, nothing downloaded or
//! measured.

mod helpers;
mod outputs;
mod services;

pub(super) use services::dispatch::MediaParser;
