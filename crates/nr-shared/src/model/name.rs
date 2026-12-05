//! Open names: what an implementation calls the things it brings (a scraper kind, a format),
//! checked once where they enter.

/// Longest name accepted.
pub(crate) const MAX_LEN: usize = 64;

/// Whether `name` is a valid name (see [`check`]).
pub(crate) const fn is_valid(name: &str) -> bool {
    let b = name.as_bytes();
    if b.is_empty() || b.len() > MAX_LEN {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_') {
            return false;
        }
        i += 1;
    }
    true
}

/// A name is 1 to [`MAX_LEN`] lowercase ASCII letters, digits, `-` and `_`.
pub(crate) fn check(what: &str, name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(format!("{what} name is empty"));
    }
    if name.len() > MAX_LEN {
        return Err(format!(
            "{what} name `{name}` is longer than {MAX_LEN} characters"
        ));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err(format!(
            "{what} name `{name}` may only hold lowercase letters, digits, `-` and `_`"
        ));
    }
    Ok(())
}

/// A validated open name: a string newtype with `parse`, `as_str`, `Display`, `FromStr`, serde
/// through its string form and `from_static` for constants.
macro_rules! open_name {
    ($(#[$meta:meta])* $name:ident, $what:literal) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[cfg_attr(feature = "openapi", schema(value_type = String))]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(std::borrow::Cow<'static, str>);

        impl $name {
            /// The name, checked: 1 to 64 lowercase ASCII letters, digits, `-` and `_`.
            ///
            /// # Errors
            /// A message naming what is wrong when `name` is empty, longer than 64 characters, or
            /// holds another character.
            pub fn parse(name: impl Into<String>) -> Result<Self, String> {
                let name = name.into();
                $crate::model::name::check($what, &name)?;
                Ok(Self(std::borrow::Cow::Owned(name)))
            }

            /// A name written in the code.
            pub const fn from_static(name: &'static str) -> Self {
                assert!($crate::model::name::is_valid(name), "not a valid name");
                Self(std::borrow::Cow::Borrowed(name))
            }

            /// The name as written.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = String;

            fn try_from(name: String) -> Result<Self, String> {
                Self::parse(name)
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> String {
                name.0.into_owned()
            }
        }

        impl std::str::FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, String> {
                Self::parse(s)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

pub(crate) use open_name;

#[cfg(test)]
#[path = "../../tests/unit/model/name.rs"]
mod tests;
