use super::*;
use crate::learning::{Counter, State};
use crate::model::made_up_kinds::{heavy_a, heavy_b, light_a};
use crate::model::{GroupKey, ScraperKind};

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
fn an_exit_is_read_on_the_site_then_the_vendor() {
    let mut learned = Learned::default();
    learned.vendor.insert(exit_row("isp"), judged(0.0, 4.0));
    assert_eq!(exit(&learned, &exit_row("isp")), Some(judged(0.0, 4.0)));
    learned.site.insert(exit_row("isp"), judged(1.0, 0.0));
    assert_eq!(exit(&learned, &exit_row("isp")), Some(judged(1.0, 0.0)));
}

/// `light_a`'s row through the seeds of `dc`, for a new visitor.
fn dc_row() -> Row {
    Row::Group {
        scraper: light_a(),
        group: dc(),
    }
}

/// The node of `light_a`'s new visitor through `seed` of `group`: its route's chance over a door
/// that starts at even odds, on a site whose doors show nothing.
fn new_exit_node(learned: &Learned, seed: &str, group: &GroupKey) -> f64 {
    let light = light_a();
    let visitor = Visitor::of(learned, &light, State::New);
    let exit = Exit {
        seed,
        group,
        pace: 1.0,
    };
    route(learned, &visitor, Some(exit)).chance / EVEN_ODDS
}

/// 2026-12-08, logic fix: a new visitor's exit node is counted from its kind's start, its kind's
/// counts less its group's, its group's less its exit's, then its exit's own: each step's count
/// enters once, though its kind, its group and its exit all count a step through the seed.
#[test]
fn each_step_enters_a_new_visitors_exit_node_once() {
    let mut learned = Learned::default();
    // 10 new visitors: 6 through the group's seeds (4 of them through isp), 4 through others.
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(5.0, 5.0));
    learned.site.insert(dc_row(), judged(2.0, 4.0));
    learned.site.insert(exit_row("isp"), judged(1.0, 3.0));
    let outside = chance(3.0, 1.0, EVEN_ODDS);
    let in_group = chance(1.0, 1.0, outside);
    assert!(close(
        new_exit_node(&learned, "isp", &dc()),
        chance(1.0, 3.0, in_group)
    ));
    // A seed of no group the operator named: its kind's counts less its exit's.
    assert!(close(
        new_exit_node(&learned, "isp", &GroupKey::of("isp", None)),
        chance(1.0, 3.0, chance(4.0, 2.0, EVEN_ODDS))
    ));
    // A seed of the group the site never judged: the group's node.
    assert!(close(
        new_exit_node(&learned, "other", &GroupKey::of("other", Some("dc"))),
        chance(2.0, 4.0, outside)
    ));
}

/// 2026-12-08, logic fix: an exit whose refusals are all its kind's on the site lowers its route
/// once, to where a seed the site never judged stands: its refusals are its kind's, counted once.
#[test]
fn an_exits_refusals_lower_its_route_once() {
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(0.0, 7.0));
    learned.site.insert(exit_row("isp"), judged(0.0, 7.0));
    let once = chance(0.0, 7.0, EVEN_ODDS);
    let refused_through = new_exit_node(&learned, "isp", &GroupKey::of("isp", None));
    assert!(
        close(refused_through, once),
        "{refused_through}, not {}",
        chance(0.0, 7.0, once)
    );
    assert!(close(
        new_exit_node(&learned, "fresh", &GroupKey::of("fresh", None)),
        once
    ));
}

/// 2026-12-08, logic fix: a child row is taken off its parent's only where its steps are among
/// them. Read at the site under a kind read at the page's template, it is taken off whole, clamped
/// at none: no step counts twice. Read at the vendor, the site never judged it: nothing is taken
/// off.
#[test]
fn a_row_is_taken_off_its_parents_only_where_its_steps_are_among_them() {
    let alone = GroupKey::of("isp", None);
    let mut learned = Learned::default();
    learned
        .template
        .insert(kind_row(light_a(), State::New), judged(0.0, 3.0));
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(0.0, 8.0));
    learned.site.insert(exit_row("isp"), judged(0.0, 5.0));
    assert!(close(
        new_exit_node(&learned, "isp", &alone),
        chance(0.0, 5.0, EVEN_ODDS)
    ));
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(2.0, 0.0));
    learned.vendor.insert(exit_row("isp"), judged(0.0, 4.0));
    assert!(close(
        new_exit_node(&learned, "isp", &alone),
        chance(0.0, 4.0, chance(2.0, 0.0, EVEN_ODDS))
    ));
}

/// 2026-12-08, logic fix: a seed's door is counted from even odds, the site's doors pooled less its
/// group's door, its group's door less its own, then its own: each step's count enters once.
#[test]
fn a_door_is_read_on_the_site_alone_and_counts_each_step_once() {
    let door_of = |seed: &str| Row::Door { seed: seed.into() };
    let mut learned = Learned::default();
    learned.vendor.insert(door_of("isp"), judged(0.0, 4.0));
    assert_eq!(door(&learned, &door_of("isp")), None, "not the vendor's");
    assert_eq!(
        seed_door(&learned, "isp", &dc()).chance,
        EVEN_ODDS,
        "no door seen on the site"
    );
    // isp turned away 4 times; a seed of its group let in twice; a seed of no group once.
    learned.site.insert(door_of("isp"), judged(0.0, 4.0));
    learned.site.insert(door_of("b"), judged(2.0, 0.0));
    learned.site.insert(door_of("c"), judged(1.0, 0.0));
    learned
        .site
        .insert(Row::GroupDoor { group: dc() }, judged(2.0, 4.0));
    let outside = chance(1.0, 0.0, EVEN_ODDS);
    let in_group = chance(2.0, 0.0, outside);
    assert!(close(
        seed_door(&learned, "isp", &dc()).chance,
        chance(0.0, 4.0, in_group)
    ));
    // A seed of no group the operator named: the site's doors pooled less its own, then its own.
    assert!(close(
        seed_door(&learned, "isp", &GroupKey::of("isp", None)).chance,
        chance(0.0, 4.0, chance(3.0, 0.0, EVEN_ODDS))
    ));
    // Its refusals alone on the site: they lower it once.
    let mut alone = Learned::default();
    alone.site.insert(door_of("isp"), judged(0.0, 4.0));
    assert!(close(
        seed_door(&alone, "isp", &GroupKey::of("isp", None)).chance,
        chance(0.0, 4.0, EVEN_ODDS)
    ));
}

/// 2026-12-08, logic fix: a door never seen on a site starts from what the site's doors say, its
/// seeds' doors pooled, not from even odds. On a site whose doors let every seed in, an unseen door
/// is near those; on one whose doors turned most away, near those.
#[test]
fn a_door_never_seen_starts_from_the_sites_doors_pooled() {
    let door_of = |seed: &str| Row::Door { seed: seed.into() };
    let mut open = Learned::default();
    open.site.insert(door_of("a"), judged(10.0, 0.0));
    open.site.insert(door_of("b"), judged(8.0, 0.0));
    let unseen = seed_door(&open, "c", &GroupKey::of("c", None)).chance;
    assert!(close(unseen, 19.0 / 20.0), "{unseen}");
    let mut shut = Learned::default();
    shut.site.insert(door_of("a"), judged(0.0, 12.0));
    shut.site.insert(door_of("b"), judged(2.0, 0.0));
    let unseen = seed_door(&shut, "c", &GroupKey::of("c", None)).chance;
    assert!(close(unseen, 3.0 / 16.0), "{unseen}");
    // A group's door is not pooled again: its seeds' doors are.
    shut.site
        .insert(Row::GroupDoor { group: dc() }, judged(0.0, 12.0));
    let unseen = seed_door(&shut, "c", &GroupKey::of("c", None)).chance;
    assert!(close(unseen, 3.0 / 16.0), "{unseen}");
}

/// 2026-12-08, logic fix: a door's time to turn an address away is counted on the door's rows, and
/// read as its chance starts: its own, else its group's door's, else the site's doors' pooled.
#[test]
fn a_doors_time_to_turn_an_address_away_is_its_own_else_its_groups_else_the_sites() {
    let door_of = |seed: &str| Row::Door { seed: seed.into() };
    let mut learned = Learned::default();
    assert_eq!(
        seed_door(&learned, "isp", &dc()),
        Door {
            chance: EVEN_ODDS,
            failed_ms: None
        },
        "no door seen on the site"
    );
    learned.site.insert(door_of("a"), refused(2.0, 300.0));
    learned.site.insert(door_of("b"), refused(1.0, 600.0));
    learned.site.insert(door_of("c"), judged(4.0, 0.0));
    assert!(close(
        seed_door(&learned, "isp", &dc()).failed_ms.unwrap(),
        400.0
    ));
    learned
        .site
        .insert(Row::GroupDoor { group: dc() }, refused(1.0, 900.0));
    assert_eq!(seed_door(&learned, "isp", &dc()).failed_ms, Some(900.0));
    assert!(
        close(
            seed_door(&learned, "isp", &GroupKey::of("isp", None))
                .failed_ms
                .unwrap(),
            400.0
        ),
        "a seed of no group the operator named: the site's doors"
    );
    learned.site.insert(door_of("isp"), refused(1.0, 200.0));
    let isp = seed_door(&learned, "isp", &dc());
    assert_eq!(isp.failed_ms, Some(200.0));
    assert!(
        close(
            seed_door(&learned, "c", &GroupKey::of("c", None))
                .failed_ms
                .unwrap(),
            1_400.0 / 4.0
        ),
        "a door that never turned one away: the site's, isp's among them"
    );
}

/// A part's own row is at the first scope that judged it.
#[test]
fn a_parts_own_row_is_at_the_first_scope_that_judged_it() {
    let mut learned = Learned::default();
    learned.vendor.insert(exit_row("isp"), judged(5.0, 0.0));
    learned.site.insert(exit_row("isp"), Counts::default());
    assert_eq!(
        own(&learned, &exit_row("isp"), &EXIT_SCOPES),
        Some((judged(5.0, 0.0), Scope::Vendor)),
        "a row at the site that judged nothing"
    );
    learned.site.insert(exit_row("isp"), judged(2.0, 0.0));
    assert_eq!(
        own(&learned, &exit_row("isp"), &EXIT_SCOPES),
        Some((judged(2.0, 0.0), Scope::Site))
    );
    assert_eq!(
        own(&Learned::default(), &exit_row("isp"), &EXIT_SCOPES),
        None
    );
}

/// `documents` documents, `ms` in all.
fn documents(documents: f64, ms: f64) -> Counts {
    let mut c = Counts::default();
    c.add(Counter::Documents, documents);
    c.add(Counter::DocumentMs, ms);
    c
}

/// Owner, 2026-12-08: an exit's own time is not learned; its kind's time to the document is. It is
/// one of the kind's times, read as the others are (2026-12-08: logic fix), in the route's own
/// state: never pooled over states, and the template's before the site's.
#[test]
fn a_kinds_time_to_the_document_is_one_of_its_times_read_in_its_state() {
    let kind = |state| Row::Kind {
        scraper: light_a(),
        state,
    };
    let document = |learned: &Learned, state| kind_times(learned, &light_a(), state).document_ms;
    let mut learned = Learned::default();
    assert_eq!(document(&learned, State::New), None);
    learned
        .vendor
        .insert(kind(State::New), documents(1.0, 5_000.0));
    assert_eq!(
        document(&learned, State::New),
        Some(5_000.0),
        "a site that knows no time of it: the vendor's"
    );
    learned
        .site
        .insert(kind(State::New), documents(3.0, 3_000.0));
    learned
        .site
        .insert(kind(State::Session), documents(1.0, 200.0));
    // An exit's row's documents, as stored before, are not its kind's.
    learned
        .site
        .insert(exit_row("isp"), documents(4.0, 40_000.0));
    assert_eq!(
        document(&learned, State::New),
        Some(1_000.0),
        "never a kept state's"
    );
    assert_eq!(document(&learned, State::Session), Some(200.0));
    assert_eq!(
        document(&learned, State::Warm),
        Some(1_000.0),
        "a kept state with no time at any scope: its new visitor's"
    );
    learned
        .template
        .insert(kind(State::New), documents(1.0, 700.0));
    assert_eq!(
        document(&learned, State::New),
        Some(700.0),
        "the template's before the site's"
    );
}

#[test]
fn the_sites_own_scopes_are_its_template_and_itself() {
    assert!(Scope::Template.here() && Scope::Site.here());
    assert!(!Scope::Vendor.here() && !Scope::Everywhere.here());
}

/// The row of `kind` in `state`.
fn kind_row(kind: ScraperKind, state: State) -> Row {
    Row::Kind {
        scraper: kind,
        state,
    }
}

/// `pages` whole pages, each ready in `ms`.
fn whole(pages: f64, ms: f64) -> Counts {
    let mut c = judged(pages, 0.0);
    c.add(Counter::Collected, pages);
    c.add(Counter::Whole, pages);
    c.add(Counter::WholeMs, pages * ms);
    c
}

/// `refused` visitors turned away, each after `ms`.
fn refused(refused: f64, ms: f64) -> Counts {
    let mut c = judged(0.0, refused);
    c.add(Counter::RefusedMs, refused * ms);
    c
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
    let (counts, scope) = kind_own(&learned, &light_a(), State::New).unwrap();
    assert_eq!((counts.passed, scope), (3.0, Scope::Site));
    learned.site.clear();
    let (_, scope) = kind_own(&learned, &light_a(), State::New).unwrap();
    assert_eq!(scope, Scope::Vendor, "its like's, not the site's");
    assert_eq!(kind_own(&learned, &light_a(), State::Session), None);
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
        EVEN_ODDS
    );
}

#[test]
fn a_rows_times_to_a_page_and_to_a_failed_end() {
    let mut c = whole(3.0, 2_000.0);
    assert_eq!(usual_ms(&c), Some(2_000.0));
    c.add(Counter::Collected, 1.0);
    assert!(
        close(usual_ms(&c).unwrap(), 2_500.0),
        "made longer by a page collected not whole"
    );
    assert_eq!(usual_ms(&judged(5.0, 0.0)), None, "no page whole");
    let mut stopped = Counts::default();
    stopped.add(Counter::Stopped, 2.0);
    stopped.add(Counter::StoppedMs, 30_000.0);
    assert_eq!(stopped_ms(&stopped), Some(15_000.0));
    assert_eq!(stopped_ms(&c), None);
    assert_eq!(failed_ms(&refused(4.0, 16_500.0)), Some(16_500.0));
    assert_eq!(
        failed_ms(&judged(0.0, 4.0)),
        None,
        "no refusal's time counted"
    );
}

/// Owner, 2026-12-08: a kind's times are its own on the site; else the site's times of its other
/// kinds made its own by the ratio between the kinds everywhere; only on a site that knows no such
/// time of any kind, the vendor's, then everywhere.
#[test]
fn a_kinds_times_are_its_own_on_the_site_else_its_others_there_scaled_never_borrowed() {
    let mut learned = Learned::default();
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(9.0, 1_500.0));
    learned
        .everywhere
        .insert(kind_row(heavy_b(), State::New), whole(9.0, 6_000.0));
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New).usual_ms,
        Some(1_500.0),
        "a site that knows no time: everywhere's"
    );
    learned
        .vendor
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 2_000.0));
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New).usual_ms,
        Some(2_000.0),
        "the vendor's before everywhere"
    );
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), whole(3.0, 12_000.0));
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New).usual_ms,
        Some(3_000.0),
        "heavy-b's 12 s on the site, at heavy-a's quarter of heavy-b's time everywhere"
    );
    learned
        .site
        .insert(kind_row(heavy_a(), State::Session), whole(1.0, 900.0));
    learned
        .template
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 1_200.0));
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New).usual_ms,
        Some(1_200.0),
        "its own, the template's before the site's"
    );
    learned.template.clear();
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New).usual_ms,
        Some(3_000.0),
        "read in its state alone (2026-12-08: logic fix): its session's 900 ms is no new visitor's"
    );
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::Session).usual_ms,
        Some(900.0)
    );
    // Known on the site, but heavy-a not everywhere: no ratio, so no time.
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), whole(3.0, 12_000.0));
    learned
        .vendor
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 2_000.0));
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New).usual_ms,
        None,
        "never another scope's time as it is"
    );
}

/// 2026-12-08: the time to a failed end is read by the same rule.
#[test]
fn a_kinds_time_to_a_failed_end_is_read_the_same_way() {
    let mut learned = Learned::default();
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::New),
        KindTimes::default()
    );
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), refused(4.0, 8_000.0));
    learned
        .everywhere
        .insert(kind_row(heavy_b(), State::New), refused(2.0, 2_000.0));
    assert_eq!(
        kind_times(&learned, &heavy_b(), State::New).failed_ms,
        Some(2_000.0)
    );
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), refused(7.0, 16_500.0));
    let times = kind_times(&learned, &heavy_a(), State::New);
    assert_eq!(times.failed_ms, Some(16_500.0), "its own on the site");
    assert_eq!(times.usual_ms, None, "never whole anywhere");
    assert!(
        close(
            kind_times(&learned, &heavy_b(), State::New)
                .failed_ms
                .unwrap(),
            4_125.0
        ),
        "heavy-a's on the site at heavy-b's quarter of it everywhere"
    );
}

/// `pages` whole pages, each ready in `ms`, and `turned` visitors turned away, each after
/// `failed_ms`.
fn timed(pages: f64, ms: f64, turned: f64, failed_ms: f64) -> Counts {
    let mut c = whole(pages, ms);
    c.add_all(&refused(turned, failed_ms), 1.0);
    c
}

/// 2026-12-08, logic fix: a kind's times are read in the route's own state at every scope, another
/// kind's time on the site made this kind's by the two kinds' times everywhere in that state. A
/// light kind's least times everywhere were its warm page's, 819 ms to a page and 85 ms to a
/// failed end, against a new visitor's 1537 ms and 1250 ms: read against a new visitor's times on
/// the site, they made the borrowed times about twice and fifteen times too long.
#[test]
fn a_kinds_times_are_read_in_the_routes_state_alone() {
    let mut learned = Learned::default();
    learned.everywhere.insert(
        kind_row(light_a(), State::New),
        timed(9.0, 1_537.0, 2.0, 1_250.0),
    );
    learned.everywhere.insert(
        kind_row(light_a(), State::Warm),
        timed(9.0, 819.0, 2.0, 85.0),
    );
    learned.everywhere.insert(
        kind_row(heavy_a(), State::New),
        timed(9.0, 4_611.0, 2.0, 2_500.0),
    );
    learned.site.insert(
        kind_row(light_a(), State::New),
        timed(3.0, 1_000.0, 1.0, 500.0),
    );
    let times = kind_times(&learned, &heavy_a(), State::New);
    assert!(
        close(times.usual_ms.unwrap(), 3_000.0),
        "light-a's new visitor on the site at heavy-a's three times its new visitor everywhere, \
         not its warm page's 819 ms"
    );
    assert!(
        close(times.failed_ms.unwrap(), 1_000.0),
        "the same for a failed end: twice light-a's new visitor's 1250 ms, not its warm page's 85"
    );
    // Known on the site in another state alone: a new visitor's are everywhere's, nothing borrowed
    // from the warm page's.
    learned.site.clear();
    learned.site.insert(
        kind_row(light_a(), State::Warm),
        timed(3.0, 400.0, 1.0, 50.0),
    );
    let times = kind_times(&learned, &heavy_a(), State::New);
    assert!(close(times.usual_ms.unwrap(), 4_611.0), "{times:?}");
    assert!(close(times.failed_ms.unwrap(), 2_500.0), "{times:?}");
    // A warm page's: heavy-a has no warm time everywhere, so no ratio, and no time in its state:
    // a kept state with none is read as its new visitor.
    assert_eq!(
        kind_times(&learned, &heavy_a(), State::Warm),
        kind_times(&learned, &heavy_a(), State::New)
    );
    learned.everywhere.insert(
        kind_row(heavy_a(), State::Warm),
        timed(9.0, 1_638.0, 2.0, 170.0),
    );
    let times = kind_times(&learned, &heavy_a(), State::Warm);
    assert!(
        close(times.usual_ms.unwrap(), 800.0),
        "the warm page's 400 ms at twice"
    );
    assert!(
        close(times.failed_ms.unwrap(), 100.0),
        "the warm page's 50 ms at twice"
    );
}

/// 2026-12-08, logic fix: a door is a gate before the visitor, so its chance multiplies the exit's
/// node, which starts from the kind's: no mean of the two and no cap.
#[test]
fn a_routes_chance_is_its_doors_times_its_exits() {
    assert!(close(route_chance(0.5, Some(0.5), Some(0.5)), 0.25));
    assert!(
        close(route_chance(0.6, None, None), 0.6),
        "out directly: its kind's alone"
    );
    assert!(
        close(route_chance(0.4, Some(0.9), None), 0.9),
        "no door: its exit's, counted from its kind's"
    );
    // A door at 0.03 counts as 0.03, not as the 0.14 a cube root made of it.
    assert!(close(route_chance(0.5, Some(0.5), Some(0.03)), 0.03 * 0.5));
}

/// The exit through the seed `isp` of `group`, at twice the median's pace.
fn through(group: &GroupKey) -> Exit<'_> {
    Exit {
        seed: "isp",
        group,
        pace: 2.0,
    }
}

/// 2026-12-08: one reckoning of a route, the planner's and the earning service's. A new visitor
/// through a seed meets its door; its exit starts at its kind's node (2026-12-08: logic fix: on
/// realtor an exit never judged, at even odds, lifted a browser's 0 for 7 to 0.27).
#[test]
fn a_route_is_its_door_and_its_exit_counted_from_its_kind() {
    let mut learned = Learned::default();
    // The kind refused 7 times on the site, 16.5 s each; the site's doors let another seed in.
    learned.site.insert(
        kind_row(heavy_a(), State::New),
        refused(7.0, 16_500.0),
    );
    learned
        .site
        .insert(Row::Door { seed: "dc-1".into() }, judged(10.0, 0.0));
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(9.0, 1_500.0));
    let heavy = heavy_a();
    let visitor = Visitor::of(&learned, &heavy, State::New);
    let kind = chance(0.0, 7.0, EVEN_ODDS);
    assert!(close(visitor.chance, kind));
    let alone = GroupKey::of("isp", None);
    let r = route(&learned, &visitor, Some(through(&alone)));
    let door = chance(10.0, 0.0, EVEN_ODDS);
    assert!(close(r.door.unwrap().chance, door));
    assert!(
        close(r.chance, door * kind),
        "an exit never judged is at its kind's node, never above it"
    );
    assert_eq!(
        r.times,
        RouteTimes {
            own_ms: None,
            taken_ms: Some(3_000.0),
            failed_ms: Some(33_000.0),
            document_ms: None,
        },
        "everywhere's time to a page, its own to a failed end, at its exit's pace"
    );
    assert!(close(
        r.expected,
        expected(Some(3_000.0), r.chance, Some(33_000.0), r.door)
    ));
    // Its group judged on the site: the exit starts from the group's node, counted from the kind's.
    learned.site.insert(
        Row::Group {
            scraper: heavy_a(),
            group: dc(),
        },
        judged(2.0, 0.0),
    );
    let r = route(&learned, &visitor, Some(through(&dc())));
    assert!(close(r.chance, door * chance(2.0, 0.0, kind)));
    // Out directly: its kind's node, no door, at pace 1.
    let r = route(&learned, &visitor, None);
    assert_eq!(r.door, None);
    assert!(close(r.chance, kind));
    assert_eq!(r.times.taken_ms, Some(1_500.0));
}

/// A kept exit is counted from its kind's node in its state and the passes of the kind's new
/// visitors through its group's seeds and through the seed itself; it meets no door. 2026-12-08,
/// logic fix: each level counts its own steps alone, so each step's count enters once: the new
/// visitors' passes its kind's start counts less the group's, its kind's counts less the kept
/// exit's, the group's passes less the seed's.
#[test]
fn a_kept_route_counts_its_kinds_and_its_seeds_new_visitors_passes_once() {
    let light = light_a();
    let kept = |learned: &Learned| {
        let visitor = Visitor::of(learned, &light, State::Session);
        route(
            learned,
            &visitor,
            Some(Exit {
                seed: "isp",
                group: &dc(),
                pace: 1.0,
            }),
        )
    };
    let mut learned = Learned::default();
    let r = kept(&learned);
    assert_eq!(r.door, None);
    assert!(close(r.chance, EVEN_ODDS));
    // New visitors: 5 let in, 3 of them through the group's seeds, 2 of those through isp.
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(5.0, 2.0));
    learned.site.insert(dc_row(), judged(3.0, 2.0));
    learned.site.insert(exit_row("isp"), judged(2.0, 1.0));
    // Sessions: 4 let in and 1 turned away, 3 and 1 of them through isp.
    learned
        .site
        .insert(kind_row(light_a(), State::Session), judged(4.0, 1.0));
    learned.site.insert(
        Row::Exit {
            scraper: light_a(),
            kept: true,
            seed: "isp".into(),
        },
        judged(3.0, 1.0),
    );
    let from = chance(2.0, 0.0, EVEN_ODDS);
    let kind = chance(1.0, 0.0, from);
    let group = chance(1.0, 0.0, kind);
    let seed = chance(2.0, 0.0, group);
    assert!(close(kept(&learned).chance, chance(3.0, 1.0, seed)));
}

#[test]
fn a_routes_times_are_its_own_on_the_site_else_its_kinds_at_its_exits_pace() {
    let kind = KindTimes {
        usual_ms: Some(2_000.0),
        failed_ms: Some(10_000.0),
        document_ms: Some(500.0),
    };
    let none = route_times(None, kind, 1.5);
    assert_eq!(
        none,
        RouteTimes {
            own_ms: None,
            taken_ms: Some(3_000.0),
            failed_ms: Some(15_000.0),
            document_ms: Some(750.0),
        }
    );
    let mut own = whole(1.0, 4_000.0);
    own.add(Counter::Refused, 1.0);
    own.add(Counter::RefusedMs, 6_000.0);
    let here = route_times(Some(&(own, Scope::Site)), kind, 0.5);
    assert_eq!(
        here,
        RouteTimes {
            own_ms: Some(2_000.0),
            taken_ms: Some(2_000.0),
            failed_ms: Some(3_000.0),
            document_ms: Some(250.0),
        }
    );
    assert_eq!(
        route_times(Some(&(own, Scope::Vendor)), kind, 1.0),
        RouteTimes {
            own_ms: None,
            taken_ms: Some(2_000.0),
            failed_ms: Some(10_000.0),
            document_ms: Some(500.0),
        },
        "its like's row: its kind's times"
    );
    let mut stopped = judged(1.0, 0.0);
    stopped.add(Counter::Stopped, 1.0);
    stopped.add(Counter::StoppedMs, 20_000.0);
    assert_eq!(
        route_times(Some(&(stopped, Scope::Site)), kind, 1.0).taken_ms,
        Some(20_000.0),
        "never shorter than its stopped step ran"
    );
}

/// Owner, 2026-12-08: expected = usual + (1 / chance - 1) x the time to a failed end.
#[test]
fn a_routes_expected_time_counts_what_its_failures_cost() {
    assert!(close(
        expected(Some(1_000.0), 0.5, Some(9_000.0), None),
        10_000.0
    ));
    assert!(
        close(expected(Some(1_000.0), 0.5, None, None), 2_000.0),
        "a failure as long as its time where none is known"
    );
    assert!(close(
        expected(Some(1_000.0), 1.0, Some(9_000.0), None),
        1_000.0
    ));
    assert_eq!(expected(None, 0.9, Some(1.0), None), f64::INFINITY);
}

/// 2026-12-08, logic fix: a failure at the door costs the door's time to turn the address away,
/// one past it the route's time to a failed end.
#[test]
fn a_failure_at_the_door_costs_the_doors_time() {
    let door = |chance, failed_ms| Some(Door { chance, failed_ms });
    // Let in at the door half the time, then past it half the time: a quarter of the tries pass;
    // of the three that fail before one passes, two fail at the door, one past it.
    let at = expected(Some(1_000.0), 0.25, Some(9_000.0), door(0.5, Some(300.0)));
    assert!(close(at, 1_000.0 + 2.0 * 300.0 + 9_000.0), "{at}");
    assert!(
        close(
            expected(Some(1_000.0), 0.25, Some(9_000.0), door(0.5, None)),
            expected(Some(1_000.0), 0.25, Some(9_000.0), None)
        ),
        "a door's time not known: as the route's other failures"
    );
    assert!(
        close(
            expected(Some(1_000.0), 0.5, Some(9_000.0), door(1.0, Some(300.0))),
            10_000.0
        ),
        "a door that lets every address in costs nothing"
    );
}
