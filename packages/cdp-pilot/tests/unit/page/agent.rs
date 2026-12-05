use super::*;

#[test]
fn an_agent_is_told_whole_and_what_it_does_not_give_is_left_out() {
    let brand = |brand: &str, version: &str| BrandVersion {
        brand: brand.into(),
        version: version.into(),
    };
    let agent = UserAgent {
        user_agent: "Mozilla/5.0 (X11; Linux x86_64) Chrome/158.0.0.0".into(),
        accept_language: Some("en-US,en".into()),
        platform: None,
        data: Some(UserAgentData {
            brands: vec![brand("Chromium", "158"), brand("Not.A/Brand", "24")],
            full_version_list: vec![brand("Chromium", "158.0.8127.88")],
            platform: "Linux".into(),
            platform_version: String::new(),
            architecture: "x86".into(),
            model: String::new(),
            mobile: false,
            bitness: "64".into(),
            wow64: false,
            form_factors: vec!["Desktop".into()],
        }),
    };
    assert_eq!(
        serde_json::to_value(agent.cdp()).unwrap(),
        serde_json::json!({
            "userAgent": "Mozilla/5.0 (X11; Linux x86_64) Chrome/158.0.0.0",
            "acceptLanguage": "en-US,en",
            "userAgentMetadata": {
                "brands": [
                    {"brand": "Chromium", "version": "158"},
                    {"brand": "Not.A/Brand", "version": "24"}
                ],
                "fullVersionList": [{"brand": "Chromium", "version": "158.0.8127.88"}],
                "platform": "Linux",
                "platformVersion": "",
                "architecture": "x86",
                "model": "",
                "mobile": false,
                "bitness": "64",
                "wow64": false,
                "formFactors": ["Desktop"]
            }
        })
    );
}
