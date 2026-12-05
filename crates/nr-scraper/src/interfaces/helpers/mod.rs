//! Small utilities several engines need.

mod proxy;
mod task;

pub use proxy::{Exit, proxy_url};
pub use task::AbortOnDrop;
