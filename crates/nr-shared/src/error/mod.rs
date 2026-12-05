//! How an error is shown: with its sources ([`chain`]).
//!
//! An error carries its cause as its source (`#[source]`), never written
//! into its own message, so a caller can still tell the cause; where an
//! error becomes text (a log line, a step's or task's failure, an API
//! answer), it is written with [`chain`], so the text holds every cause.

use std::error::Error;
use std::fmt;

/// `err` written with its sources, each after a colon: `what: why: cause`.
pub fn chain<'a>(err: &'a (dyn Error + 'static)) -> Chain<'a> {
    Chain(err)
}

/// An error written with its sources ([`chain`]).
#[derive(Debug, Clone, Copy)]
pub struct Chain<'a>(&'a (dyn Error + 'static));

impl fmt::Display for Chain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        let mut source = self.0.source();
        while let Some(cause) = source {
            write!(f, ": {cause}")?;
            source = cause.source();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/error/mod.rs"]
mod tests;
