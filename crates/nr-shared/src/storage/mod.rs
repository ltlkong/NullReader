//! Objects in the worker's storage: the keys they are stored under ([`key`]), the worker's
//! confirmations that they are ([`StoredBlob`], [`StoredBundle`]), and the client that puts and
//! reads them ([`WorkerClient`]).

mod client;
pub mod key;
mod stored;

pub use client::WorkerClient;
pub use stored::{StoredBlob, StoredBundle};
