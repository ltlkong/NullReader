use nr_shared::model::{ProxyKind, ProxySeed};
use nr_shared::proxy_pool::ProxyState;

use super::*;

fn written(id: &str, state: Option<ProxyState>) -> SeedWritten {
    SeedWritten {
        id: id.into(),
        state: state.map(Box::new),
    }
}

fn isp(url: &str) -> ProxySeed {
    ProxySeed {
        id: "isp-1".into(),
        kind: ProxyKind::Isp,
        url: Some(url.into()),
        market: None,
        sticky_ms: None,
        group: None,
    }
}

#[test]
fn a_seed_deleted_or_redefined_to_another_address_is_its_exit_gone() {
    assert_eq!(exit_gone(written("isp-1", None)), Some("isp-1".into()));
    let checked =
        ProxyState::new(isp("http://u:p@203.0.113.1:8080")).checked(Err("no answer".into()), 1_000);
    let moved = checked
        .clone()
        .redefined(isp("http://u:p@203.0.113.2:8080"));
    assert_eq!(
        exit_gone(written("isp-1", Some(moved))),
        Some("isp-1".into()),
        "another address"
    );
    let same = checked
        .clone()
        .redefined(isp("http://u:p@203.0.113.1:8080"));
    assert_eq!(
        exit_gone(written("isp-1", Some(same))),
        None,
        "the same address"
    );
    assert_eq!(
        exit_gone(written("isp-1", Some(checked))),
        None,
        "a check's write"
    );
    assert_eq!(exit_gone(written("", None)), None);
}
