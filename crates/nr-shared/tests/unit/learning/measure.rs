use super::*;
use crate::learning::Counter;
use crate::model::GroupKey;
use crate::model::made_up_kinds::light_a;

/// The operator's group `dc`, of the seed `isp`.
fn dc() -> GroupKey {
    GroupKey::of("isp", Some("dc"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// Counts that passed and refused so many visitors.
fn judged(passed: f64, refused: f64) -> Counts {
    let mut c = Counts::default();
    c.add(Counter::Passed, passed);
    c.add(Counter::Refused, refused);
    c
}

/// The row of `light_a` through `seed`, for a new visitor.
fn exit_row(seed: &str) -> Row {
    Row::Exit {
        scraper: light_a(),
        kept: false,
        seed: seed.into(),
    }
}

#[test]
fn a_chance_starts_where_its_start_says_and_moves_with_its_counts() {
    assert_eq!(chance(0.0, 0.0, 0.8), 0.8, "nothing counted: its start");
    assert!(close(chance(2.0, 0.0, EVEN_ODDS), 0.75));
    assert!(close(chance(0.0, 2.0, EVEN_ODDS), 0.25));
    assert_eq!(start(None), EVEN_ODDS);
    assert!(close(start(Some((2.0, 0.0))), 0.75));
}

#[test]
fn a_chances_start_weighs_as_two_routes() {
    assert!(close(chance(3.0, 1.0, EVEN_ODDS), 4.0 / 6.0));
}

#[test]
fn an_exit_is_read_on_the_site_then_the_vendor_and_starts_from_its_group() {
    let mut learned = Learned::default();
    learned.vendor.insert(exit_row("isp"), judged(0.0, 4.0));
    assert_eq!(exit(&learned, &exit_row("isp")), Some(judged(0.0, 4.0)));
    learned.site.insert(exit_row("isp"), judged(1.0, 0.0));
    assert_eq!(exit(&learned, &exit_row("isp")), Some(judged(1.0, 0.0)));
    let group = Row::Group {
        scraper: light_a(),
        group: dc(),
    };
    learned.site.insert(group, judged(0.0, 2.0));
    assert!(close(group_start(&learned, &light_a(), &dc()), 0.25));
    assert_eq!(
        group_start(&learned, &light_a(), &GroupKey::of("isp", None)),
        EVEN_ODDS,
        "a seed of no group the operator named"
    );
}

#[test]
fn a_door_is_read_on_the_site_alone_and_starts_from_its_groups() {
    let mut learned = Learned::default();
    let seeds_door = Row::Door { seed: "isp".into() };
    learned.vendor.insert(seeds_door.clone(), judged(0.0, 4.0));
    assert_eq!(door(&learned, &seeds_door), None, "not the vendor's");
    learned.site.insert(seeds_door.clone(), judged(1.0, 0.0));
    assert_eq!(door(&learned, &seeds_door), Some(judged(1.0, 0.0)));
    let group = Row::GroupDoor { group: dc() };
    learned.site.insert(group, judged(0.0, 2.0));
    assert!(close(door_start(&learned, &dc()), 0.25));
    assert_eq!(door_start(&learned, &GroupKey::of("isp", None)), EVEN_ODDS);
}

/// What a chooser adds of its own is counted at the first scope.
#[test]
fn what_is_added_counts_at_the_first_scope() {
    let mut learned = Learned::default();
    learned.vendor.insert(exit_row("isp"), judged(5.0, 0.0));
    let added = judged(0.0, 1.0);
    let (counts, scope) = own_with(&learned, &exit_row("isp"), &EXIT_SCOPES, &added).unwrap();
    assert_eq!((counts, scope), (judged(0.0, 1.0), Scope::Site));
    learned.site.insert(exit_row("isp"), judged(2.0, 0.0));
    let (counts, _) = own_with(&learned, &exit_row("isp"), &EXIT_SCOPES, &added).unwrap();
    assert_eq!(counts, judged(2.0, 1.0));
    assert_eq!(
        own(&learned, &exit_row("isp"), &EXIT_SCOPES),
        Some((judged(2.0, 0.0), Scope::Site))
    );
    assert_eq!(
        own(&Learned::default(), &exit_row("isp"), &EXIT_SCOPES),
        None
    );
}

#[test]
fn an_exits_pace_is_its_time_to_the_document_against_the_kinds_usual() {
    let mut learned = Learned::default();
    let mut slow = Counts::default();
    slow.add(Counter::Documents, 3.0);
    slow.add(Counter::DocumentMs, 3_000.0);
    let mut fast = Counts::default();
    fast.add(Counter::Documents, 1.0);
    fast.add(Counter::DocumentMs, 200.0);
    learned.site.insert(exit_row("slow"), slow);
    learned.site.insert(exit_row("fast"), fast);
    let typical = typical_document_ms(&learned, &light_a());
    assert_eq!(typical, Some(800.0));
    assert!(close(
        pace(Some(&slow), typical),
        (3_000.0 + 800.0) / 4.0 / 800.0
    ));
    assert!(pace(Some(&fast), typical) < 1.0);
    assert_eq!(pace(None, typical), 1.0);
    assert_eq!(pace(Some(&slow), None), 1.0);
}

#[test]
fn the_sites_own_scopes_are_its_template_and_itself() {
    assert!(Scope::Template.here() && Scope::Site.here());
    assert!(!Scope::Vendor.here() && !Scope::Everywhere.here());
}
