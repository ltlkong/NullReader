//! Conventions for service-to-service HTTP, and the HTTP layer every service's API shares.

mod client;
mod error;
mod extract;
pub mod health;
mod observability;
mod page;
mod server;

pub use client::{internal_client, outside};
pub use error::ApiError;
pub use extract::{ApiJson, ApiQuery};
pub use observability::with_observability;
pub use page::{invalid_after, page_size};
pub use server::{bind, serve};
