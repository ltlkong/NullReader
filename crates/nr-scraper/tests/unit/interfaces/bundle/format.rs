use std::collections::BTreeSet;

use super::*;
use crate::interfaces::bundle::{Hint, SameSite, SessionState};

fn state() -> SessionCapture {
    SessionCapture {
        identity: (*crate::interfaces::bundle::sample::built_in()).clone(),
        asked_hints: AskedByOrigin::from([(
            "https://example.com".to_string(),
            BTreeSet::from([Hint::Arch, Hint::Model]),
        )]),
        state: read(),
    }
}

fn read() -> SessionState {
    let mut storage = BTreeMap::new();
    storage.insert(
        "https://example.com".to_string(),
        BTreeMap::from([("k".to_string(), "v".to_string())]),
    );
    SessionState {
        cookies: vec![Cookie {
            name: "cf_clearance".into(),
            value: "abc".into(),
            domain: "example.com".into(),
            host_only: false,
            path: "/".into(),
            expires: Some(2_000_000_000.0),
            secure: true,
            http_only: true,
            same_site: Some(SameSite::None),
        }],
        local_storage: storage,
    }
}

#[test]
fn pack_unpack_round_trip() {
    let bundle = SessionBundle::new("https://example.com", 42, state());
    let packed = bundle.pack().unwrap();
    let back = SessionBundle::unpack(&packed, 1 << 20).unwrap();
    assert_eq!(back.manifest, bundle.manifest);
    assert_eq!(back.cookies()[0].name, "cf_clearance");
    // The manifest alone, as compact JSON: no resources in it.
    let raw = zstd::decode_all(packed.as_slice()).unwrap();
    assert_eq!(raw, serde_json::to_vec(&bundle.manifest).unwrap());
    let manifest = serde_json::to_value(&back.manifest).unwrap();
    assert!(manifest.get("resources").is_none());
}

#[test]
fn the_earning_browser_and_the_hints_asked_of_it_round_trip() {
    let bundle = SessionBundle::new("https://example.com", 1, state());
    let back = SessionBundle::unpack(&bundle.pack().unwrap(), 1 << 20).unwrap();
    assert_eq!(
        back.manifest.identity,
        *crate::interfaces::bundle::sample::built_in()
    );
    assert_eq!(
        back.manifest.asked_hints["https://example.com"],
        BTreeSet::from([Hint::Arch, Hint::Model])
    );
}

#[test]
fn a_manifest_without_an_identity_is_not_a_bundle() {
    let bundle = SessionBundle::new("https://example.com", 1, state());
    let mut anonymous = serde_json::to_value(&bundle.manifest).unwrap();
    anonymous.as_object_mut().unwrap().remove("identity");
    let packed = zstd::encode_all(anonymous.to_string().as_bytes(), ZSTD_LEVEL).unwrap();
    assert!(matches!(
        SessionBundle::unpack(&packed, 1 << 20),
        Err(BundleError::Manifest(_))
    ));
}

#[test]
fn refuses_oversized_bundles() {
    let bundle = SessionBundle::new("https://example.com", 1, state());
    let packed = bundle.pack().unwrap();
    assert!(matches!(
        SessionBundle::unpack(&packed, 1024),
        Err(BundleError::TooLarge(1024))
    ));
}

#[test]
fn rejects_garbage() {
    assert!(SessionBundle::unpack(b"not a bundle", 1 << 20).is_err());
}
