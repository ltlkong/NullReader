use super::*;

/// A registration with no value expired: none.
#[test]
fn a_registration_that_does_not_read_is_the_error_and_one_without_a_value_is_none() {
    let key = "nr:registry:light:a-1";
    assert!(
        decode(key, &[redis::Value::Nil, redis::Value::Int(-2)])
            .unwrap()
            .is_none()
    );
    let unread = [
        redis::Value::BulkString(b"not json".to_vec()),
        redis::Value::Int(9_000),
    ];
    match decode(key, &unread) {
        Err(BusError::Decode { key: named, .. }) => assert_eq!(named, key),
        other => panic!("{other:?}"),
    }
    assert!(decode(key, &[redis::Value::Nil]).is_err());
}

#[test]
fn a_message_that_does_not_read_is_the_error() {
    assert!(said("not json").is_err());
}
