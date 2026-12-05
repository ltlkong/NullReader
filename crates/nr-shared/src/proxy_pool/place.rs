//! The place a browser page shows for its exit.

use thiserror::Error;

use super::ProxyState;
use crate::model::{ExitPlace, GeoPoint, ProxyKind, ProxyRef};

/// The place a page shows of its exit.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownPlace {
    /// Its IANA time zone (`America/Vancouver`).
    pub timezone: String,
    /// Its position.
    pub location: GeoPoint,
}

/// The place a page must show of its exit is not known.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlaceUnknown {
    /// The step goes out with no seed.
    #[error("the step has no exit seed: where it goes out from is not known")]
    NoSeed,
    /// What the seed's check did not measure.
    #[error("the place of exit seed {seed} is not known: no {missing}")]
    Missing {
        /// The seed's id.
        seed: String,
        /// What is missing: its country, time zone, position.
        missing: String,
    },
}

impl ProxyRef {
    /// The place a page through this exit shows ([`shown_place`]).
    ///
    /// # Errors
    /// [`PlaceUnknown`] when `required` and the place is not known whole.
    pub fn shown_place(&self, required: bool) -> Result<Option<ShownPlace>, PlaceUnknown> {
        rule(
            &self.id,
            self.kind,
            self.market.as_deref(),
            self.place.as_ref(),
            required,
        )
    }
}

impl ProxyState {
    /// The place a page through the seed shows now ([`shown_place`]).
    ///
    /// # Errors
    /// [`PlaceUnknown`] when `required` and the place is not known whole.
    pub fn shown_place(&self, required: bool) -> Result<Option<ShownPlace>, PlaceUnknown> {
        rule(
            &self.seed.id,
            self.seed.kind,
            self.seed.market.as_deref(),
            self.exit_place.as_ref(),
            required,
        )
    }
}

/// The place a page going out through `proxy` (none: with no seed) shows.
///
/// # Errors
/// [`PlaceUnknown`] when `required` and the place is not known whole.
pub fn shown_place(
    proxy: Option<&ProxyRef>,
    required: bool,
) -> Result<Option<ShownPlace>, PlaceUnknown> {
    match proxy {
        Some(proxy) => proxy.shown_place(required),
        None if required => Err(PlaceUnknown::NoSeed),
        None => Ok(None),
    }
}

fn rule(
    seed: &str,
    kind: ProxyKind,
    market: Option<&str>,
    place: Option<&ExitPlace>,
    required: bool,
) -> Result<Option<ShownPlace>, PlaceUnknown> {
    let country = place.and_then(|p| p.country.as_deref());
    let not_its_market =
        country.is_some_and(|c| !market.is_some_and(|m| m.eq_ignore_ascii_case(c)));
    if kind == ProxyKind::Rotating && not_its_market {
        return Ok(None);
    }
    let timezone = place.and_then(|p| p.timezone.clone());
    let location = place.and_then(|p| p.location);
    if let (Some(_), Some(timezone), Some(location)) = (country, &timezone, location) {
        return Ok(Some(ShownPlace {
            timezone: timezone.clone(),
            location,
        }));
    }
    if !required {
        return Ok(None);
    }
    let missing: Vec<&str> = [
        ("country", country.is_none()),
        ("time zone", timezone.is_none()),
        ("position", location.is_none()),
    ]
    .into_iter()
    .filter_map(|(what, missing)| missing.then_some(what))
    .collect();
    Err(PlaceUnknown::Missing {
        seed: seed.to_string(),
        missing: missing.join(", no "),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/place.rs"]
mod tests;
