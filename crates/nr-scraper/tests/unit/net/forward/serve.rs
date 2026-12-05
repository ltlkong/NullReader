use super::*;

#[test]
fn proxy_forms_only() {
    let uri = |s: &str| s.parse::<Uri>().unwrap();
    assert_eq!(
        authority_form(&uri("Example.com:443")).as_deref(),
        Some("example.com:443")
    );
    assert_eq!(
        authority_form(&uri("[::1]:8443")).as_deref(),
        Some("[::1]:8443")
    );
    assert_eq!(authority_form(&uri("example.com")), None, "no port");
    assert_eq!(authority_form(&uri("/x")), None);
    assert_eq!(authority_form(&uri("http://example.com:443/")), None);
    assert_eq!(authority_form(&uri("u:p@example.com:443")), None);

    assert_eq!(
        absolute_http(&uri("http://example.com/a?b")).as_deref(),
        Some("example.com:80")
    );
    assert_eq!(
        absolute_http(&uri("http://example.com:8080/")).as_deref(),
        Some("example.com:8080")
    );
    assert_eq!(absolute_http(&uri("https://example.com/")), None);
    assert_eq!(absolute_http(&uri("/index.html")), None);
    assert_eq!(absolute_http(&uri("http://u:p@example.com/")), None);
}
