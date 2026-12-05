use nr_shared::learning::{Counter, Counts, Learned, State};
use nr_shared::model::{EngineClass, ProxyKind};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::light_a;

use super::*;
use crate::services::choice::routes;
use crate::services::choice::sample::{exit_row, kind, kind_row, seed, whole};

/// `documents` documents through an exit, `ms` in all, each of a visitor let in.
fn documents(documents: f64, ms: f64) -> Counts {
    let mut c = Counts::default();
    c.add(Counter::Passed, documents);
    c.add(Counter::Documents, documents);
    c.add(Counter::DocumentMs, ms);
    c
}

/// When light-a's new visitor through each of `seeds` is late, by what `learned` holds.
fn late_after(learned: &Learned, seeds: &[&str]) -> Vec<Option<u64>> {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let seeds: Vec<_> = seeds.iter().map(|id| seed(id, ProxyKind::Isp)).collect();
    routes::all(&kinds, &seeds, Exits::Any, learned)
        .iter()
        .map(after_ms)
        .collect()
}

#[test]
fn a_route_is_late_three_times_its_documents_time_at_its_exits_pace_and_never_under_two_seconds() {
    let mut learned = Learned::default();
    // The kind's usual document 800 ms: the slow exit's at 950, the fast one's at 500.
    learned
        .site
        .insert(exit_row(light_a(), false, "slow"), documents(3.0, 3_000.0));
    learned
        .site
        .insert(exit_row(light_a(), false, "fast"), documents(1.0, 200.0));
    // A page whole tells a time too, but the document's comes first.
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(1.0, 9_000.0));
    assert_eq!(
        late_after(&learned, &["slow", "fast", "new"]),
        [Some(2_850), Some(2_000), Some(2_400)],
        "an exit no document came through goes at the kind's usual pace"
    );
}

#[test]
fn before_any_document_a_route_is_late_three_times_its_time_to_a_page() {
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(1.0, 4_000.0));
    assert_eq!(late_after(&learned, &["isp"]), [Some(12_000)]);
}

#[test]
fn a_route_nothing_tells_a_time_of_is_never_late() {
    assert_eq!(late_after(&Learned::default(), &["isp"]), [None]);
}
