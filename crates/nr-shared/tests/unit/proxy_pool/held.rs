use super::*;
use crate::model::ProxySeed;
use crate::proxy_pool::Probe;

fn state(id: &str, speed: Option<u64>) -> ProxyState {
    let seed = ProxySeed {
        id: id.into(),
        ..ProxySeed::local()
    };
    let probe = speed
        .map(|download_ms| Probe {
            latency_ms: 10,
            download: Ok(download_ms),
            exit_ip: None,
            place: None,
        })
        .ok_or_else(|| "no answer".to_string());
    ProxyState::new(seed).checked(probe, 1)
}

fn written(id: &str, state: Option<ProxyState>) -> SeedWritten {
    SeedWritten {
        id: id.into(),
        state: state.map(Box::new),
    }
}

fn ids(seeds: &[ProxyState]) -> Vec<&str> {
    seeds.iter().map(|s| s.seed.id.as_str()).collect()
}

#[test]
fn a_seed_written_takes_its_place_by_speed_and_leaves_when_unhealthy() {
    let mut seeds = Vec::new();
    apply(&mut seeds, written("b", Some(state("b", Some(40)))));
    apply(&mut seeds, written("a", Some(state("a", Some(40)))));
    apply(&mut seeds, written("c", Some(state("c", Some(10)))));
    assert_eq!(ids(&seeds), ["c", "a", "b"], "ties by id");
    apply(&mut seeds, written("c", Some(state("c", Some(90)))));
    assert_eq!(ids(&seeds), ["a", "b", "c"]);
    apply(&mut seeds, written("a", Some(state("a", None))));
    assert_eq!(ids(&seeds), ["b", "c"], "failed its check");
    apply(&mut seeds, written("b", None));
    assert_eq!(ids(&seeds), ["c"], "deleted");
}
