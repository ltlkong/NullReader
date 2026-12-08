//! The machine this process runs on, read once at start: its memory and usable cores, and the
//! process's sampler on it. One type, `load-pace`'s ([`Machine`]), named here so that every service
//! reads it from one place.

pub use load_pace::{Bytes, Capacity, Machine, Place, ReadError, Sampler, Source};

/// The share of the memory a process has that its holdings are given: more than 0 and at most 1,
/// checked once, when it is read (a service's `memory_share` key).
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(try_from = "f64")]
pub struct Share(f64);

/// A memory share out of its range.
#[derive(Debug, thiserror::Error)]
#[error("a memory share must be more than 0 and at most 1 (got {0})")]
pub struct ShareError(f64);

impl Share {
    /// `share`, when it is more than 0 and at most 1.
    ///
    /// # Errors
    /// [`ShareError`] when it is not.
    pub const fn new(share: f64) -> Result<Self, ShareError> {
        if share > 0.0 && share <= 1.0 {
            Ok(Self(share))
        } else {
            Err(ShareError(share))
        }
    }

    /// `share`, a constant: out of range, the build fails.
    pub const fn constant(share: f64) -> Self {
        match Self::new(share) {
            Ok(share) => share,
            Err(_) => panic!("a memory share must be more than 0 and at most 1"),
        }
    }

    /// The share, more than 0 and at most 1.
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Share {
    type Error = ShareError;

    fn try_from(share: f64) -> Result<Self, ShareError> {
        Self::new(share)
    }
}

#[cfg(test)]
#[path = "../../tests/support/machine/places.rs"]
pub(crate) mod places;
#[cfg(test)]
#[path = "../../tests/unit/machine/mod.rs"]
mod tests;
