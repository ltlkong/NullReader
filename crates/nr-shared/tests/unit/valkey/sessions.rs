use super::*;

#[test]
fn changes_read_back_as_published() {
    assert_eq!(
        change("del\thttps://a.example\ts/k"),
        Ok(Change::Removed {
            origin: "https://a.example".into(),
            storage_key: "s/k".into(),
        })
    );
    assert_eq!(
        change("proven\thttps://a.example\ts/k"),
        Ok(Change::Proven {
            origin: "https://a.example".into(),
            storage_key: "s/k".into(),
        })
    );
    let known = KnownLifetime {
        ms: 600_000,
        forgotten_at_ms: 9_000_000,
    };
    assert_eq!(
        change(&format!("life\thttps://a.example\tDE\t{}", known.stored())),
        Ok(Change::Lifetime {
            origin: "https://a.example".into(),
            country: Country::from_static("DE"),
            lifetime: Some(known),
        })
    );
    assert_eq!(
        change("life\thttps://a.example\tDE"),
        Ok(Change::Lifetime {
            origin: "https://a.example".into(),
            country: Country::from_static("DE"),
            lifetime: None,
        })
    );
}

/// A change that does not read is the error, saying why.
#[test]
fn a_change_that_does_not_read_is_the_error() {
    for message in [
        "add\thttps://a.example\tnot json",
        "life\thttps://a.example\tDE\tlong\t9",
        "life\thttps://a.example\tDE\t1",
        "else",
    ] {
        let what = change(message).expect_err(message);
        assert!(!what.is_empty(), "{message}");
    }
    assert!(KnownLifetime::read(&["600000", "soon"]).is_err());
}

/// `session_common.lua` reads an origin off its hash's name, past what every origin's hash's name
/// begins with (`$SESSIONS_KEY`).
#[test]
fn the_origin_is_read_off_a_hash_name() {
    let key = keys::sessions("https://a.example");
    assert_eq!(
        key.strip_prefix(&keys::sessions("")),
        Some("https://a.example")
    );
}
