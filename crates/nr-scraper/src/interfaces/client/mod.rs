//! What every HTTP client's adaptor does the same way, whichever client it
//! is ([`crate::interfaces::tool::HttpClient`]):
//!
//! * `errors`: what an error says of the transport's failure: the types it
//!   came from ([`cause`]), else its message
//! * [`MOST_REDIRECTS`]: how many redirects a client follows, as far as a
//!   browser follows them (the judge's one number)

mod errors;

pub use self::errors::{cause, kind_from_message, proxy_kind};
pub use crate::judge::MOST_REDIRECTS;
