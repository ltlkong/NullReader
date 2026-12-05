//! The high-entropy user-agent client hints, as a browser sends them.

use std::collections::{BTreeMap, BTreeSet};

use http::HeaderValue;
use http::header::InvalidHeaderValue;
use serde::{Deserialize, Serialize};

use super::BrowserIdentity;

/// One hint, by the header that carries it (its name in a bundle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Hint {
    /// The CPU's architecture.
    #[serde(rename = "sec-ch-ua-arch")]
    Arch,
    /// The CPU's bitness.
    #[serde(rename = "sec-ch-ua-bitness")]
    Bitness,
    /// The browser's full version.
    #[serde(rename = "sec-ch-ua-full-version")]
    FullVersion,
    /// Each brand with its full version.
    #[serde(rename = "sec-ch-ua-full-version-list")]
    FullVersionList,
    /// The device's model.
    #[serde(rename = "sec-ch-ua-model")]
    Model,
    /// The operating system's version.
    #[serde(rename = "sec-ch-ua-platform-version")]
    PlatformVersion,
    /// Whether a 32-bit browser runs on 64-bit Windows.
    #[serde(rename = "sec-ch-ua-wow64")]
    Wow64,
    /// The device's form factors.
    #[serde(rename = "sec-ch-ua-form-factors")]
    FormFactors,
}

impl Hint {
    const ALL: [Hint; 8] = [
        Hint::Arch,
        Hint::Bitness,
        Hint::FullVersion,
        Hint::FullVersionList,
        Hint::Model,
        Hint::PlatformVersion,
        Hint::Wow64,
        Hint::FormFactors,
    ];

    /// The header that carries it.
    pub fn header(self) -> &'static str {
        match self {
            Hint::Arch => "sec-ch-ua-arch",
            Hint::Bitness => "sec-ch-ua-bitness",
            Hint::FullVersion => "sec-ch-ua-full-version",
            Hint::FullVersionList => "sec-ch-ua-full-version-list",
            Hint::Model => "sec-ch-ua-model",
            Hint::PlatformVersion => "sec-ch-ua-platform-version",
            Hint::Wow64 => "sec-ch-ua-wow64",
            Hint::FormFactors => "sec-ch-ua-form-factors",
        }
    }

    /// The hint `token` names; none for a token that names none of them.
    pub fn named(token: &str) -> Option<Hint> {
        Self::ALL
            .into_iter()
            .find(|h| h.header().eq_ignore_ascii_case(token.trim()))
    }

    /// The header's value, in structured-field syntax as the browser writes it.
    ///
    /// # Errors
    /// [`InvalidHeaderValue`] when what `identity` holds for the hint makes no header value.
    pub fn value(self, identity: &BrowserIdentity) -> Result<HeaderValue, InvalidHeaderValue> {
        let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let hints = &identity.client_hints;
        let value = match self {
            Hint::Arch => quoted(&hints.architecture),
            Hint::Bitness => quoted(&hints.bitness),
            Hint::FullVersion => quoted(&identity.version),
            Hint::FullVersionList => hints
                .full_version_list
                .iter()
                .map(|b| format!("{};v={}", quoted(&b.brand), quoted(&b.version)))
                .collect::<Vec<_>>()
                .join(", "),
            Hint::Model => quoted(&hints.model),
            Hint::PlatformVersion => quoted(&hints.platform_version),
            Hint::Wow64 => if hints.wow64 { "?1" } else { "?0" }.to_string(),
            Hint::FormFactors => hints
                .form_factors
                .iter()
                .map(|f| quoted(f))
                .collect::<Vec<_>>()
                .join(", "),
        };
        HeaderValue::from_str(&value)
    }
}

/// What each origin asked for: origin -> hints.
pub type AskedByOrigin = BTreeMap<String, BTreeSet<Hint>>;
