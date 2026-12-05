//! Who a page's scripts are told its browser is (`Emulation.setUserAgentOverride`).

use chromey::cdp::browser_protocol::emulation::{
    SetUserAgentOverrideParams, UserAgentBrandVersion, UserAgentMetadata,
};

/// Who a page's scripts are told its browser is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAgent {
    /// `navigator.userAgent`.
    pub user_agent: String,
    /// `navigator.language` and `navigator.languages`.
    pub accept_language: Option<String>,
    /// `navigator.platform`.
    pub platform: Option<String>,
    /// `navigator.userAgentData`.
    pub data: Option<UserAgentData>,
}

/// What `navigator.userAgentData` tells, its high-entropy values with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAgentData {
    /// Its `brands`, each with its significant version.
    pub brands: Vec<BrandVersion>,
    /// Its `fullVersionList`.
    pub full_version_list: Vec<BrandVersion>,
    /// Its `platform` (`Linux`).
    pub platform: String,
    /// Its `platformVersion`.
    pub platform_version: String,
    /// Its `architecture` (`x86`, `arm`).
    pub architecture: String,
    /// Its `model`; empty on a desktop.
    pub model: String,
    /// Its `mobile`.
    pub mobile: bool,
    /// Its `bitness` (`64`).
    pub bitness: String,
    /// Its `wow64`.
    pub wow64: bool,
    /// Its `formFactors` (`Desktop`).
    pub form_factors: Vec<String>,
}

/// A brand and its version, as `navigator.userAgentData` names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandVersion {
    /// The brand's name.
    pub brand: String,
    /// Its version: a brand list's significant one (`158`), a full version list's whole
    /// (`158.0.8127.88`).
    pub version: String,
}

impl UserAgent {
    /// The command that tells it.
    pub(super) fn cdp(&self) -> SetUserAgentOverrideParams {
        let brands = |list: &[BrandVersion]| {
            list.iter()
                .map(|b| UserAgentBrandVersion::new(b.brand.clone(), b.version.clone()))
                .collect()
        };
        SetUserAgentOverrideParams {
            user_agent: self.user_agent.clone(),
            accept_language: self.accept_language.clone(),
            platform: self.platform.clone(),
            user_agent_metadata: self.data.as_ref().map(|d| UserAgentMetadata {
                brands: Some(brands(&d.brands)),
                full_version_list: Some(brands(&d.full_version_list)),
                platform: d.platform.clone(),
                platform_version: d.platform_version.clone(),
                architecture: d.architecture.clone(),
                model: d.model.clone(),
                mobile: d.mobile,
                bitness: Some(d.bitness.clone()),
                wow64: Some(d.wow64),
                form_factors: Some(d.form_factors.clone()),
            }),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/agent.rs"]
mod tests;
