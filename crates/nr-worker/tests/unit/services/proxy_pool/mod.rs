//! Which writes of a seed are checked at once.

use super::*;

fn written(state: Option<ProxyState>) -> SeedWritten {
    SeedWritten {
        id: "local".into(),
        state: state.map(Box::new),
    }
}

#[test]
fn only_a_seed_written_unchecked_is_checked_at_once() {
    let new = ProxyState::new(ProxySeed::local());
    let id = unchecked;
    assert_eq!(id(written(Some(new.clone()))), Some("local".into()));
    let checked = new.checked(Err("no answer".into()), 1_000);
    assert_eq!(id(written(Some(checked))), None, "its check's own write");
    assert_eq!(id(written(None)), None, "deleted");
}
