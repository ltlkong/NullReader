use super::*;

#[test]
fn changes_read_back_as_published() {
    let down = keys::PROXY_DOWN;
    assert_eq!(
        mark_change(&format!("{down}\ts1\t90")),
        Ok(MarkChange::Set {
            set: MarkSet::Down,
            field: "s1".into(),
            ends_at_ms: 90,
        })
    );
    assert_eq!(
        mark_change(&format!("{down}\ts1")),
        Ok(MarkChange::Removed {
            set: MarkSet::Down,
            field: "s1".into(),
        })
    );
    let refused = keys::proxy_origin_refused("https://a.example");
    assert_eq!(
        mark_change(&format!("{refused}\ts1\t90")),
        Ok(MarkChange::Set {
            set: MarkSet::Refused("https://a.example".into()),
            field: "s1".into(),
            ends_at_ms: 90,
        })
    );
    assert_eq!(hash(&MarkSet::Refused("https://a.example".into())), refused);
    assert_eq!(
        seed_written("s1"),
        Ok(SeedWritten {
            id: "s1".into(),
            state: None,
        })
    );
}

/// A change that does not read is the error, saying why, never a change skipped or a mark
/// forgotten.
#[test]
fn a_change_that_does_not_read_is_the_error() {
    let down = keys::PROXY_DOWN;
    for message in [
        format!("{down}\ts1\tsoon"),
        "nr:else\ts1\t90".to_string(),
        "one\ttwo\tthree\tfour".to_string(),
    ] {
        assert!(mark_change(&message).is_err(), "{message}");
    }
    assert!(seed_written("s1\tnot json").is_err());
    let exit = keys::exit_of_origin_prefix();
    for message in [
        format!("{exit}light:https://a.example\t1000\tnot json"),
        format!("{exit}light:https://a.example\tlong\t{{}}"),
        "nr:else\t1000\t{}".to_string(),
    ] {
        assert!(exit_bound(&message).is_err(), "{message}");
    }
}

/// A binding gone is none; one that does not read is the error.
#[test]
fn a_binding_that_does_not_read_is_the_error_and_one_gone_is_none() {
    assert!(matches!(kept("not json", -2), Ok(None)));
    assert!(kept("not json", 1000).is_err());
}

/// A seed's state that does not read is the error, with its key and id.
#[test]
fn a_seed_state_that_does_not_read_is_the_error_naming_it() {
    match state_of("not json", "s1") {
        Err(BusError::Decode { key, what, .. }) => {
            assert_eq!(key, keys::PROXY_SEEDS);
            assert!(what.starts_with("s1: "), "{what}");
        }
        other => panic!("{other:?}"),
    }
}
