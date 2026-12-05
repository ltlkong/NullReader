//! The identity a page's scripts are told, as the package's.

use cdp_pilot::{BrandVersion, UserAgent, UserAgentData};

use crate::interfaces::bundle::BrowserIdentity;

/// Who `identity` tells a page's scripts it is.
pub(crate) fn to_agent(identity: &BrowserIdentity) -> Result<UserAgent, String> {
    let header = |name: &str| {
        identity
            .headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let user_agent = header("user-agent").ok_or("the identity sends no user-agent")?;
    let hints = &identity.client_hints;
    let data = match (header("sec-ch-ua"), header("sec-ch-ua-mobile")) {
        (None, None) => None,
        (Some(brands), Some(mobile)) => Some(UserAgentData {
            brands: brands_of(brands)
                .ok_or_else(|| format!("the identity's sec-ch-ua lists no brands: {brands}"))?,
            full_version_list: hints
                .full_version_list
                .iter()
                .map(|b| BrandVersion {
                    brand: b.brand.clone(),
                    version: b.version.clone(),
                })
                .collect(),
            platform: identity.platform.clone(),
            platform_version: hints.platform_version.clone(),
            architecture: hints.architecture.clone(),
            model: hints.model.clone(),
            mobile: match mobile {
                "?1" => true,
                "?0" => false,
                other => {
                    return Err(format!(
                        "the identity's sec-ch-ua-mobile is no boolean: {other}"
                    ));
                }
            },
            bitness: hints.bitness.clone(),
            wow64: hints.wow64,
            form_factors: hints.form_factors.clone(),
        }),
        _ => return Err("the identity sends one of sec-ch-ua and sec-ch-ua-mobile alone".into()),
    };
    Ok(UserAgent {
        user_agent: user_agent.to_string(),
        accept_language: header("accept-language").map(languages_of),
        platform: Some(identity.navigator_platform.clone()),
        data,
    })
}

/// The languages an `Accept-Language` value lists, most preferred first, without their weights.
fn languages_of(accept_language: &str) -> String {
    accept_language
        .split(',')
        .filter_map(|range| range.split(';').next())
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// The brands a `sec-ch-ua` value lists, each with its version.
fn brands_of(list: &str) -> Option<Vec<BrandVersion>> {
    let mut rest = list.trim();
    let mut brands = Vec::new();
    loop {
        let (brand, after) = string_of(rest)?;
        let (version, after) = string_of(after.strip_prefix(";v=")?)?;
        brands.push(BrandVersion { brand, version });
        let after = after.trim_start();
        if after.is_empty() {
            return Some(brands);
        }
        rest = after.strip_prefix(',')?.trim_start();
    }
}

/// The string a structured field writes at the start of `s`, and what follows it.
fn string_of(s: &str) -> Option<(String, &str)> {
    let body = s.strip_prefix('"')?;
    let mut string = String::new();
    let mut chars = body.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => string.push(chars.next()?.1),
            '"' => return Some((string, &body[at + 1..])),
            c => string.push(c),
        }
    }
    None
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/agent.rs"]
mod tests;
