//! The identity of the browser that captured a session.

use serde::{Deserialize, Serialize};

/// Who the browser is and how it shows itself on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserIdentity {
    /// The product, as `Browser.getVersion` names it before the slash (`Chrome`).
    pub product: String,
    /// Its full version (`158.0.8127.88`).
    pub version: String,
    /// The platform its client hints name (`Linux`).
    pub platform: String,
    /// The platform `navigator.platform` reads (`Linux x86_64`).
    pub navigator_platform: String,
    /// The headers of a navigation the browser makes itself (an address typed in), names lower
    /// case, in the browser's order, pseudo-headers left out.
    pub headers: Vec<(String, String)>,
    /// What `navigator.userAgentData.getHighEntropyValues` answers.
    pub client_hints: ClientHints,
    /// What the browser's connections look like, measured.
    pub transport: Transport,
}

/// What a browser says of itself (`BrowserPage::report`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserReport {
    /// The product, as `Browser.getVersion` names it before the slash.
    pub product: String,
    /// Its full version.
    pub version: String,
    /// The platform its client hints name.
    pub platform: String,
    /// The platform `navigator.platform` reads.
    pub navigator_platform: String,
    /// The values of its high-entropy client hints.
    pub client_hints: ClientHints,
}

/// The high-entropy user-agent client hints, as the browser's JavaScript API reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientHints {
    /// `x86`, `arm`.
    pub architecture: String,
    /// `64`.
    pub bitness: String,
    /// Every brand with its full version, in the browser's order.
    pub full_version_list: Vec<Brand>,
    /// The device's model; empty on a desktop.
    pub model: String,
    /// The operating system's version.
    pub platform_version: String,
    /// Whether a 32-bit browser runs on 64-bit Windows.
    pub wow64: bool,
    /// `Desktop`...
    pub form_factors: Vec<String>,
}

/// A brand the browser names in its client hints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brand {
    /// The brand's name.
    pub brand: String,
    /// Its full version.
    pub version: String,
}

/// A connection's fingerprint in a form two clients can be compared by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transport {
    /// The TLS ClientHello's.
    pub tls: Tls,
    /// The HTTP/2 connection's start.
    pub http2: Http2,
}

/// What a TLS ClientHello shows of the client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tls {
    /// `JA4_r`: protocol, version, SNI, counts and ALPN.
    pub ja4_r: String,
    /// The supported groups in the browser's order, GREASE left out (JA4 does not include them).
    pub groups: Vec<u16>,
}

/// What the start of an HTTP/2 connection shows of the client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Http2 {
    /// The first SETTINGS frame: (identifier, value) in order.
    pub settings: Vec<(u16, u32)>,
    /// The connection's first `WINDOW_UPDATE` increment.
    pub window_update: u32,
    /// Pseudo-header order of a request's HEADERS frame (`m,a,s,p`).
    pub pseudo_header_order: String,
    /// The priority a request's HEADERS frame carries, if any.
    pub headers_priority: Option<Priority>,
}

/// An HTTP/2 stream priority, as a HEADERS frame carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Priority {
    /// 1..=256 (the wire value plus one).
    pub weight: u16,
    /// The stream it depends on.
    pub depends_on: u32,
    /// Whether the dependency is exclusive.
    pub exclusive: bool,
}

impl BrowserIdentity {
    /// Short description for logs and failure messages.
    pub fn describe(&self) -> String {
        format!("{} {} on {}", self.product, self.version, self.platform)
    }
}
