use nr_shared::model::EngineClass;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::*;
use crate::services::choice::sample::{judged, kind, kind_row, whole};

#[test]
fn a_site_is_seen_once_a_kind_of_the_choice_was_judged_on_it() {
    let kinds = [
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ];
    let mut learned = Learned::default();
    learned
        .everywhere
        .insert(kind_row(light_a(), State::New), whole(5.0, 4_000.0));
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), judged(1.0, 0.0));
    assert!(
        !site_seen(&learned, &kinds),
        "judged elsewhere, or a kind not of the choice"
    );
    learned
        .template
        .insert(kind_row(heavy_a(), State::Session), judged(0.0, 1.0));
    assert!(site_seen(&learned, &kinds), "turned away on its template");
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(1.0, 0.0));
    assert!(site_seen(&learned, &kinds), "let in on the site");
}
