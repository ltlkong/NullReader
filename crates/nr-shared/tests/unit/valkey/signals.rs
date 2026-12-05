use std::sync::{Arc, Mutex};

use super::*;

/// What a hearer was told, as text.
fn told() -> (Hear<u64>, Arc<Mutex<Vec<String>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    let hear: Hear<u64> = Box::new(move |heard| {
        kept.lock().expect("told lock").push(format!("{heard:?}"));
    });
    (hear, heard)
}

fn read(message: &str) -> Result<Vec<u64>, String> {
    message
        .parse()
        .map(|n| vec![n])
        .map_err(|_| format!("{message:?} is no number"))
}

#[test]
fn each_change_read_is_told() {
    let (hear, heard) = told();
    let mut hearer = hearer("nr:test", read, hear);
    hearer(Heard::Subscribed);
    hearer(Heard::Change("7"));
    hearer(Heard::Lost);
    assert_eq!(*heard.lock().unwrap(), ["Subscribed", "Change(7)", "Lost"]);
}

/// A message that does not read is reported as an error, never skipped.
#[test]
fn a_message_that_does_not_read_is_an_error_and_what_is_held_is_read_again() {
    let errors = nr_testing::logs::errors();
    let (hear, heard) = told();
    let mut hearer = hearer("nr:test", read, hear);
    hearer(Heard::Subscribed);
    hearer(Heard::Change("seven"));
    assert_eq!(*heard.lock().unwrap(), ["Subscribed", "Subscribed"]);
    assert!(
        errors.said(&["does not read", "nr:test", "\"seven\" is no number"]),
        "{:?}",
        errors.lines()
    );
}
