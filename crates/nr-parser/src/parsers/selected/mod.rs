//! The `selected` parser: what each requested selector (CSS or XPath, by name) reads off the page,
//! and for a selector that finds nothing, the element it found before on the same site and place,
//! refound by element likeness.

mod helpers;
mod outputs;
mod services;

pub(super) use services::dispatch::SelectedParser;
