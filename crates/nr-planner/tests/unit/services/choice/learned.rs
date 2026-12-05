use nr_shared::learning::Counter;
use nr_testing::kinds::light_a;

use super::*;
use crate::services::choice::sample::{exit_row, judged, kind_row, whole};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_kinds_own_row_is_the_nearest_scope_that_judged_it() {
    let row = kind_row(light_a(), State::New);
    let mut learned = Learned::default();
    learned.site.insert(row.clone(), judged(3.0, 0.0));
    learned.vendor.insert(row.clone(), judged(0.0, 9.0));
    // A time alone at the template judged nothing.
    let mut timed = Counts::default();
    timed.add(Counter::WholeMs, 1_000.0);
    learned.template.insert(row.clone(), timed);
    let (counts, scope) = kind(&learned, &light_a(), State::New).unwrap();
    assert_eq!((counts.passed, scope), (3.0, Scope::Site));
    assert!(scope.here());
    learned.site.clear();
    let (_, scope) = kind(&learned, &light_a(), State::New).unwrap();
    assert_eq!(scope, Scope::Vendor);
    assert!(!scope.here(), "its like's, not the site's");
    assert_eq!(kind(&learned, &light_a(), State::Session), None);
}

#[test]
fn a_state_starts_from_what_its_kinds_other_states_say_for_it() {
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(4.0, 0.0));
    learned
        .site
        .insert(kind_row(light_a(), State::Session), judged(0.0, 4.0));
    // A new visitor's passes speak for every state, and every state's refusals against a new
    // visitor.
    assert!(close(
        kind_start(&learned, &light_a(), State::Session),
        5.0 / 6.0
    ));
    assert!(close(
        kind_start(&learned, &light_a(), State::New),
        1.0 / 6.0
    ));
    assert!(close(
        kind_start(&learned, &light_a(), State::Warm),
        5.0 / 6.0
    ));
    assert_eq!(
        kind_start(&Learned::default(), &light_a(), State::Warm),
        measure::EVEN_ODDS
    );
}

#[test]
fn a_kept_exit_starts_from_its_seeds_passes() {
    let mut learned = Learned::default();
    let group = Row::Group {
        scraper: light_a(),
        group: nr_shared::model::GroupKey::of("isp", Some("dc")),
    };
    learned.site.insert(group, judged(0.0, 2.0));
    // The group's refusals do not speak against a kept exit; the seed's new visitors' passes speak
    // for it.
    learned
        .site
        .insert(exit_row(light_a(), false, "isp"), judged(2.0, 5.0));
    assert!(close(
        kept_start(
            &learned,
            &light_a(),
            "isp",
            &nr_shared::model::GroupKey::of("isp", Some("dc"))
        ),
        0.75
    ));
}

#[test]
fn a_usual_time_is_made_longer_by_the_pages_collected_not_whole() {
    let mut c = whole(3.0, 2_000.0);
    assert_eq!(usual_ms(&c), Some(2_000.0));
    c.add(Counter::Collected, 1.0);
    assert!(close(usual_ms(&c).unwrap(), 2_500.0));
    assert_eq!(usual_ms(&judged(5.0, 0.0)), None, "no page whole");
    let mut stopped = Counts::default();
    stopped.add(Counter::Stopped, 2.0);
    stopped.add(Counter::StoppedMs, 30_000.0);
    assert_eq!(stopped_ms(&stopped), Some(15_000.0));
    assert_eq!(stopped_ms(&c), None);
}

#[test]
fn a_kinds_usual_time_is_read_where_it_is_known_nearest() {
    let mut learned = Learned::default();
    learned
        .everywhere
        .insert(kind_row(light_a(), State::New), whole(1.0, 9_000.0));
    assert_eq!(
        kind_usual_ms(&learned, &light_a(), State::Session),
        Some(9_000.0),
        "any state's, everywhere"
    );
    learned
        .site
        .insert(kind_row(light_a(), State::Warm), whole(1.0, 1_000.0));
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(1.0, 3_000.0));
    assert_eq!(
        kind_usual_ms(&learned, &light_a(), State::Session),
        Some(1_000.0),
        "the fastest state's on the site"
    );
    assert_eq!(
        kind_usual_ms(&learned, &light_a(), State::New),
        Some(3_000.0)
    );
}
