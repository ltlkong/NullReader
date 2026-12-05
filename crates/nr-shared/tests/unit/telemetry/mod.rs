use std::env::VarError;

use super::*;

#[test]
fn rust_log_unset_is_info_and_one_that_does_not_read_stops_the_start() {
    assert_eq!(
        filter(Err(VarError::NotPresent)).unwrap().to_string(),
        "info"
    );
    assert_eq!(
        filter(Ok("nr_worker=debug".into())).unwrap().to_string(),
        "nr_worker=debug"
    );
    let why = filter(Ok("nr_worker=loud".into())).unwrap_err();
    assert!(
        why.starts_with("RUST_LOG \"nr_worker=loud\" does not read: "),
        "{why}"
    );
    assert!(why.ends_with("; the service does not start"), "{why}");
}
