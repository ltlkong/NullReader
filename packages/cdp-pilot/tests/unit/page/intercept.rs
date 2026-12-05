use super::*;

#[test]
fn a_pattern_is_typed_not_every_request() {
    let p = Pattern::of(ResourceType::Script).cdp();
    assert_eq!(
        serde_json::to_value(&p).unwrap(),
        serde_json::json!({"resourceType": "Script", "requestStage": "Request"})
    );
}

#[test]
fn a_fulfilments_headers_go_as_their_bytes_each_ended_by_a_nul() {
    let headers: [(&str, &[u8]); 2] =
        [("content-type", b"text/javascript"), ("x-name", b"caf\xe9")];
    assert_eq!(
        header_block(&headers),
        b"content-type:text/javascript\0x-name:caf\xe9\0".to_vec()
    );
}

#[test]
fn a_paused_requests_body_is_its_entries_bytes_one_after_the_other() {
    let entry = |base64: &str| network::PostDataEntry {
        bytes: Some(base64.to_string().into()),
    };
    let body = carried(&[entry("eyJhIjo="), entry("MX0=")]).unwrap();
    assert_eq!(&body[..], b"{\"a\":1}");
    assert!(carried(&[entry("not base64!")]).is_err());
}
