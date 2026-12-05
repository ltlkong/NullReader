use super::*;

#[test]
fn a_line_heard_reads_as_the_field_a_count_wrote() {
    let of = Of::Site {
        country: "de".into(),
        key: "https://a.example".into(),
    };
    let line = format!("{}\tfield\t1", keys::learning(&of));
    assert_eq!(
        changed(&line),
        Ok(Changed {
            of,
            field: "field".into(),
            value: "1".into(),
        })
    );
}

#[test]
fn a_line_that_does_not_decode_is_the_readers_error() {
    let err = changed("nr:learn:nowhere\tfield\t1").unwrap_err();
    assert!(err.contains("no level of what is learned"), "{err}");
    assert!(err.contains("nr:learn:nowhere"), "{err}");
    assert!(changed("one part").is_err());
}
