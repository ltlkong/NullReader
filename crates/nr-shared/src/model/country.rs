//! A country: one type for a task's country, an exit's market and place, and a session's country.

use std::fmt;
use std::str::FromStr;

/// A country by its ISO 3166-1 alpha-2 code, upper case (`US`). Read once, where it enters
/// ([`Country::parse`]: any case, spaces around), so that every reader compares it as it is.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(value_type = String, example = "US"))]
#[serde(try_from = "String", into = "String")]
pub struct Country([u8; 2]);

/// A code that is no country's: not two letters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no ISO 3166-1 alpha-2 country code")]
pub struct NoCountry(String);

impl Country {
    /// The country `code` names: two ASCII letters, any case, spaces around.
    ///
    /// # Errors
    /// [`NoCountry`] when `code` is not two letters.
    pub fn parse(code: &str) -> Result<Self, NoCountry> {
        match code.trim().as_bytes() {
            &[a, b] if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() => {
                Ok(Self([a.to_ascii_uppercase(), b.to_ascii_uppercase()]))
            }
            _ => Err(NoCountry(code.to_string())),
        }
    }

    /// A country as a constant (`Country::from_static("US")`): not two letters, the build fails.
    pub const fn from_static(code: &'static str) -> Self {
        match code.as_bytes() {
            &[a, b] if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() => {
                Self([a.to_ascii_uppercase(), b.to_ascii_uppercase()])
            }
            _ => panic!("a country is two letters"),
        }
    }

    /// Its code, upper case (`US`).
    pub fn as_str(&self) -> &str {
        // Two ASCII letters, as `parse` made them.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// Its code as learned rows are keyed by it, lower case (`us`).
    pub fn key(self) -> String {
        self.as_str().to_ascii_lowercase()
    }
}

impl fmt::Display for Country {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Country {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Country({})", self.as_str())
    }
}

impl FromStr for Country {
    type Err = NoCountry;

    fn from_str(code: &str) -> Result<Self, NoCountry> {
        Self::parse(code)
    }
}

impl TryFrom<String> for Country {
    type Error = NoCountry;

    fn try_from(code: String) -> Result<Self, NoCountry> {
        Self::parse(&code)
    }
}

impl From<Country> for String {
    fn from(country: Country) -> Self {
        country.as_str().to_string()
    }
}

impl PartialEq<str> for Country {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Country {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/country.rs"]
mod tests;
