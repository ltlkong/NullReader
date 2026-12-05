use super::*;

fn vendors(yaml: &str) -> Vendors {
    let items: Vec<Vendor> = serde_saphyr::from_str(yaml).unwrap();
    Vendors::compile(&items).unwrap()
}

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[test]
fn a_request_is_a_vendors_by_its_host_or_its_path() {
    let v = vendors(
        "- id: a\n  hosts: ['vendor.example', { host: 'big.example', path: '/check/' }]\n\
         - id: b\n  paths: ['^/_guard/']\n- id: c\n",
    );
    assert!(v.is_request(&url("https://vendor.example/x.js")));
    assert!(v.is_request(&url("https://cdn.Vendor.example/x.js")));
    assert!(!v.is_request(&url("https://notvendor.example/x.js")));
    assert!(v.is_request(&url("https://www.big.example/check/api.js")));
    assert!(!v.is_request(&url("https://www.big.example/fonts/a.woff2")));
    assert!(v.is_request(&url("https://shop.example/_guard/s.js?v=1")));
    assert!(!v.is_request(&url("https://shop.example/app/_guard/s.js")));
}

#[test]
fn a_script_is_a_vendors_by_its_text() {
    let v = vendors("- id: a\n  scripts: ['\\bGuardTag\\b']\n");
    assert!(v.is_script(b"var GuardTag = 1;"));
    assert!(v.is_script(b"\xff\xfe;GuardTag(1)"));
    assert!(!v.is_script(b"var GuardTags = 1;"));
    assert!(!vendors("- id: a\n").is_script(b"var GuardTag;"));
}

#[test]
fn a_bad_host_or_pattern_is_an_error() {
    let bad = |yaml: &str| {
        let items: Vec<Vendor> = serde_saphyr::from_str(yaml).unwrap();
        Vendors::compile(&items).is_err()
    };
    assert!(bad("- id: a\n  hosts: ['Vendor.example']\n"));
    assert!(bad(
        "- id: a\n  hosts: [{ host: 'v.example', path: 'x/' }]\n"
    ));
    assert!(bad("- id: a\n  paths: ['(']\n"));
    assert!(bad("- id: a\n  scripts: ['(']\n"));
}
