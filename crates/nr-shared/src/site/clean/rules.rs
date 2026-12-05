//! The rules' file format, ClearURLs'.

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// One provider's rules, as the file writes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Provider {
    /// The addresses the provider applies to.
    pub url_pattern: String,
    /// The whole address is the provider's: tracking alone.
    #[serde(default)]
    pub complete_provider: bool,
    /// Parameters of the query or the fragment, each by its whole name.
    #[serde(default)]
    pub rules: Vec<String>,
    /// Parts of the address, removed wherever they match.
    #[serde(default)]
    pub raw_rules: Vec<String>,
    /// Parameters that pay for a referral, by their whole name: removed as `rules` are.
    #[serde(default)]
    pub referral_marketing: Vec<String>,
    /// Addresses of the provider's it does not apply to.
    #[serde(default)]
    pub exceptions: Vec<String>,
    /// Redirect wrappers: the first group of the pattern that matches is the address the wrapper
    /// carries.
    #[serde(default)]
    pub redirections: Vec<String>,
    /// How ClearURLs' browser add-on follows a redirection (it loads the address in the tab).
    #[serde(default)]
    pub force_redirection: bool,
}

/// A provider with its name: what the sets merge into, in their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedProvider {
    /// The provider's name, as its set's file keys it.
    pub name: String,
    /// What the provider does.
    pub provider: Provider,
}

/// One file of rules.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    providers: InOrder,
}

/// A file's providers, in the file's order.
struct InOrder(Vec<NamedProvider>);

impl<'de> Deserialize<'de> for InOrder {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ByName)
    }
}

/// Reads the providers' object entry by entry, so its order is kept and a name it writes twice is
/// seen.
struct ByName;

impl<'de> Visitor<'de> for ByName {
    type Value = InOrder;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the providers, each by its name")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<InOrder, A::Error> {
        let mut read: Vec<NamedProvider> = Vec::new();
        while let Some(name) = entries.next_key::<String>()? {
            if read.iter().any(|p| p.name == name) {
                return Err(de::Error::custom(format!(
                    "provider {name:?} is written twice"
                )));
            }
            let provider = entries.next_value()?;
            read.push(NamedProvider { name, provider });
        }
        Ok(InOrder(read))
    }
}

/// The providers a file's `text` writes, in its order.
pub(super) fn read(text: &str) -> Result<Vec<NamedProvider>, String> {
    serde_json::from_str::<RuleFile>(text)
        .map(|file| file.providers.0)
        .map_err(|e| e.to_string())
}
