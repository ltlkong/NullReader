use super::*;

/// The built-in identity tells a page what it sends.
#[test]
fn a_page_is_told_the_identitys_own_values() {
    let identity = crate::interfaces::bundle::sample::built_in();
    let agent = to_agent(&identity).unwrap();
    let header = |name: &str| {
        identity
            .headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(Some(agent.user_agent.clone()), header("user-agent"));
    assert_eq!(header("accept-language").as_deref(), Some("en-US,en;q=0.9"));
    assert_eq!(agent.accept_language.as_deref(), Some("en-US,en"));
    assert_eq!(
        agent.platform.as_deref(),
        Some(identity.navigator_platform.as_str())
    );
    let data = agent.data.unwrap();
    let brands: Vec<_> = data
        .brands
        .iter()
        .map(|b| (b.brand.as_str(), b.version.as_str()))
        .collect();
    // Its `sec-ch-ua`'s brands: those of its full version list, in its order, each with its
    // significant version.
    let significant: Vec<_> = identity
        .client_hints
        .full_version_list
        .iter()
        .map(|b| (b.brand.as_str(), b.version.split('.').next().unwrap()))
        .collect();
    assert_eq!(brands, significant);
    assert_eq!(
        data.full_version_list.len(),
        identity.client_hints.full_version_list.len()
    );
    assert_eq!(data.platform, identity.platform);
    assert_eq!(data.architecture, identity.client_hints.architecture);
    assert!(!data.mobile);
}

#[test]
fn a_brand_list_is_read_as_a_browser_writes_it() {
    let brands = brands_of(r#""Not)A;Brand";v="8", "Some \"Brand\"";v="138""#).unwrap();
    let read: Vec<_> = brands
        .iter()
        .map(|b| (b.brand.as_str(), b.version.as_str()))
        .collect();
    assert_eq!(read, [("Not)A;Brand", "8"), ("Some \"Brand\"", "138")]);
    assert!(brands_of(r#""Brand";v=158"#).is_none());
    assert!(brands_of(r#""Brand";v="158" "Other";v="1""#).is_none());
}

/// An identity that sends no client hints tells no `userAgentData`.
#[test]
fn an_identity_without_client_hints_tells_no_user_agent_data() {
    let mut identity = (*crate::interfaces::bundle::sample::built_in()).clone();
    identity
        .headers
        .retain(|(name, _)| !name.starts_with("sec-ch-ua"));
    assert_eq!(to_agent(&identity).unwrap().data, None);
    identity
        .headers
        .push(("sec-ch-ua-mobile".into(), "?0".into()));
    assert!(to_agent(&identity).is_err());
}
