//! The `tables` parser: every data table a page shows, as rows of cells on its grid.

mod helpers;
mod outputs;
mod services;

pub(super) use services::dispatch::TablesParser;
