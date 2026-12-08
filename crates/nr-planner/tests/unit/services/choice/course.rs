use nr_shared::learning::Learned;
use nr_shared::model::{EngineClass, Failure, FailureReason, ProxyKind, SessionRef, StepId};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::*;
use crate::services::choice::routes::all;
use crate::services::choice::sample::{
    failure, kind, ladder, light_b, not_whole_step, read, seed, step,
};

fn course(task: &TaskSnapshot) -> Course {
    Course::of(&ended(task), 3)
}

fn route(kind: ScraperKind, exit: &str) -> RouteId {
    RouteId {
        scraper: kind,
        state: State::New,
        exit: Some(exit.into()),
        session: None,
    }
}

#[test]
fn what_runs_is_set_and_neither_reported_nor_given_up() {
    let task = read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, heavy_a(), Some("isp-2")),
        ],
        &[(0, failure(FailureReason::Blocked))],
    );
    let ended_ids: Vec<StepId> = ended(&task).iter().map(|e| e.step.id).collect();
    let running_ids: Vec<StepId> = running(&task).iter().map(|s| s.id).collect();
    assert_eq!((ended_ids, running_ids), (vec![0], vec![1]));
    assert_eq!(
        UnderWay::of(running(&task)[0]),
        UnderWay {
            scraper: heavy_a(),
            exit: Some("isp-2".into())
        }
    );
}

#[test]
fn the_routes_refused_are_held_once_each_in_the_order_refused() {
    let refused = || failure(FailureReason::Blocked);
    let course = course(&read(
        vec![
            step(0, heavy_a(), Some("isp-2")),
            step(1, heavy_a(), Some("isp-1")),
            step(2, heavy_a(), Some("isp-2")),
            step(3, light_a(), Some("isp-3")),
        ],
        &[
            (0, refused()),
            (1, refused()),
            (2, refused()),
            (3, failure(FailureReason::RateLimited)),
        ],
    ));
    assert_eq!(
        course.refusals,
        [route(heavy_a(), "isp-2"), route(heavy_a(), "isp-1")]
    );
    assert!(course.refused_through(&heavy_a(), Some("isp-1")));
    assert!(!course.refused_through(&heavy_a(), Some("isp-3")));
    assert!(
        !course.refused_through(&light_a(), Some("isp-3")),
        "a slowed exit is no refusal"
    );
    assert!(course.ends.is_none(), "a refusal ends nothing by itself");
}

/// A page not whole leaves its kind out for the rest of the task, whatever its class, and says
/// nothing of its exit.
#[test]
fn a_page_not_whole_leaves_its_kind_out_whatever_its_class() {
    let light = course(&read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, light_a(), Some("isp-2")),
        ],
        &[
            (0, failure(FailureReason::NotWhole)),
            (1, failure(FailureReason::NotWhole)),
        ],
    ));
    assert_eq!(
        light.kinds_left_out,
        [light_a()],
        "once, the other light kind stays"
    );
    assert!(light.avoided_exits.is_empty(), "the site's, not its exit's");
    let both = course(&read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, light_b(), Some("isp-1")),
        ],
        &[
            (0, failure(FailureReason::NotWhole)),
            (1, failure(FailureReason::NotWhole)),
        ],
    ));
    assert_eq!(both.kinds_left_out, [light_a(), light_b()]);
    let heavy = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, failure(FailureReason::NotWhole))],
    ));
    assert_eq!(heavy.kinds_left_out, [heavy_a()], "a browser's too");
    assert!(heavy.avoided_exits.is_empty());
}

/// A reply a browser does not take as a page leaves its kind out for the rest of the task, whatever
/// its class, and says nothing of its exit or the site.
#[test]
fn a_reply_that_is_no_page_to_its_kind_leaves_that_kind_out() {
    let not_a_page = || Failure::new(FailureReason::NotAPage, "no page");
    let course = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, not_a_page())],
    ));
    assert_eq!(course.kinds_left_out, [heavy_a()]);
    assert!(
        course.avoided_exits.is_empty(),
        "its kind's, not its exit's"
    );
    assert!(course.refusals.is_empty() && course.ends.is_none());
}

#[test]
fn what_a_route_marked_holds_for_the_task_at_once() {
    let mut steps = vec![
        step(0, heavy_a(), Some("isp-1")),
        step(1, heavy_a(), Some("isp-2")),
        step(2, heavy_a(), Some("isp-3")),
    ];
    steps[2].proxy.as_mut().unwrap().group = Some("dc".into());
    let marked = course(&read(
        steps,
        &[
            (0, failure(FailureReason::RateLimited)),
            (1, failure(FailureReason::ProxyUnavailable)),
            (2, failure(FailureReason::ProxyConnect)),
        ],
    ));
    assert_eq!(marked.slowed, ["isp-1"]);
    assert_eq!(marked.down, ["isp-2"]);
    assert_eq!(marked.left_out, [GroupKey::of("isp-3", Some("dc"))]);
}

#[test]
fn a_session_found_dead_is_held_by_the_course() {
    let mut steps = vec![step(0, light_a(), Some("isp-1"))];
    steps[0].route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_a(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let expired = Failure::new(FailureReason::SessionExpired, "stale");
    let dead = course(&read(steps, &[(0, expired)]));
    assert_eq!(dead.dead_sessions, ["s/1"]);
    assert!(dead.refusals.is_empty(), "an expired session is no refusal");
}

/// Owner, 2026-12-08: a session whose page met a check before its page, which the step got past, is
/// dead whatever the step then ended with: a failure whose row kills no session bars it from the
/// task's next routes all the same.
#[test]
fn a_failed_step_past_a_check_bars_its_session_from_the_next_routes() {
    let carried = |passed_check: Option<&'static str>| {
        let mut one = step(0, heavy_a(), Some("isp-1"));
        one.route = nr_shared::model::Route::Session(SessionRef {
            storage_key: "s/1".into(),
            scraper: heavy_a(),
            created_at_ms: 0,
            expires_at_ms: 1,
            proven: false,
        });
        let mut task = read(vec![one], &[]);
        task.attempts.push(StepRecord {
            state: nr_shared::model::RouteState::Session,
            proxy_id: Some("isp-1".into()),
            passed_check: passed_check.map(nr_shared::model::CheckId::from_static),
            failure: Some(failure(FailureReason::Timeout)),
            ..not_whole_step(heavy_a())
        });
        course(&task)
    };
    assert_eq!(carried(Some("passes-by-itself")).dead_sessions, ["s/1"]);
    assert!(
        carried(None).dead_sessions.is_empty(),
        "a timeout's row kills no session"
    );
}

/// A session the site refused is blamed, not the kind or the route.
#[test]
fn a_session_the_site_refused_counts_no_refusal_and_another_session_is_another_route() {
    let carrying = |id: StepId, key: &str| {
        let mut one = step(id, light_a(), Some("isp-1"));
        one.route = nr_shared::model::Route::Session(SessionRef {
            storage_key: key.into(),
            scraper: heavy_a(),
            created_at_ms: 0,
            expires_at_ms: 1,
            proven: false,
        });
        one
    };
    let task = read(
        vec![carrying(0, "s/1"), carrying(1, "s/2")],
        &[
            (0, failure(FailureReason::Blocked)),
            (1, failure(FailureReason::Captcha)),
        ],
    );
    let routes: Vec<RouteId> = ended(&task).iter().map(Ended::route).collect();
    assert_eq!(routes[0].session.as_deref(), Some("s/1"));
    assert_eq!(routes[1].session.as_deref(), Some("s/2"));
    assert_ne!(routes[0], routes[1], "two sessions through one exit");
    let refused = course(&task);
    assert!(refused.refusals.is_empty());
    assert!(refused.ends.is_none());
    assert_eq!(refused.dead_sessions, ["s/1", "s/2"]);
}

/// A refused visitor is its kind's: it climbs, and counts on no exit (owner, 2026-12-08). An address
/// denied is its exit's.
#[test]
fn a_refused_visitor_counts_on_no_exit_and_an_address_denied_on_its_own() {
    let refused = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, failure(FailureReason::Blocked))],
    ));
    assert!(refused.avoided_exits.is_empty(), "the kind's");
    assert_eq!(refused.refusals, [route(heavy_a(), "isp-1")], "it climbs");
    assert!(refused.slowed.is_empty() && refused.refused_groups.is_empty());

    let denied = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, failure(FailureReason::ExitRefused))],
    ));
    assert_eq!(denied.avoided_exits.get(&Some("isp-1".into())), Some(&1));
    assert!(denied.refusals.is_empty(), "no climb");

    let mut carrying = step(0, heavy_a(), Some("isp-1"));
    carrying.route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_a(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let session = course(&read(
        vec![carrying],
        &[(0, failure(FailureReason::Blocked))],
    ));
    assert!(session.avoided_exits.is_empty(), "the session is blamed");
}

/// The addresses denied through an exit count on its group (2026-12-07). A visitor refused,
/// new or carrying a session, is its kind's or its session's and counts on no group (owner,
/// 2026-12-08), and a rate limit is no refusal.
#[test]
fn the_addresses_denied_through_an_exit_count_on_its_group() {
    let mut steps = vec![
        step(0, heavy_a(), Some("isp-1")),
        step(1, light_a(), Some("isp-2")),
        step(2, heavy_a(), Some("dc-1")),
        step(3, light_a(), Some("isp-3")),
        step(4, heavy_a(), Some("isp-4")),
    ];
    for one in [0, 1, 3, 4] {
        steps[one].proxy.as_mut().unwrap().group = Some("isp".into());
    }
    steps[3].route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_a(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let refused = course(&read(
        steps,
        &[
            (0, failure(FailureReason::Blocked)),
            (1, failure(FailureReason::ExitRefused)),
            (2, failure(FailureReason::Captcha)),
            (3, failure(FailureReason::Blocked)),
            (4, failure(FailureReason::RateLimited)),
        ],
    ));
    assert_eq!(
        refused.refused_groups,
        HashMap::from([(GroupKey::of("isp-2", Some("isp")), 1)])
    );
}

/// The same status ends the task as the site's own reply through three exit groups, never through
/// three seeds of one (2026-12-08: news.ycombinator.com answered `503` through three ISP seeds of
/// one group, the addresses it rate-limits), whatever the status (2026-12-08: github.com answers
/// `406` to `/sitemap.xml` through every exit; a page sent home is a `200`).
#[test]
fn the_same_status_is_the_sites_own_reply_through_three_exit_groups() {
    let answered = |status: u16, groups: [Option<&str>; 3], serving_groups| {
        let steps: Vec<Step> = (0..3)
            .zip(groups)
            .map(|(id, group)| {
                let mut one = step(id, light_a(), Some(&format!("isp-{id}")));
                one.proxy.as_mut().unwrap().group = group.map(str::to_string);
                one
            })
            .collect();
        let mut task = read(steps, &[]);
        for id in 0..3 {
            task.attempts.push(StepRecord {
                step_id: id,
                proxy_id: Some(format!("isp-{id}")),
                http_status: Some(status),
                failure: Some(failure(FailureReason::HttpStatus)),
                ..not_whole_step(light_a())
            });
        }
        Course::of(&ended(&task), serving_groups).ends
    };
    let one_group = [Some("evomi"), Some("evomi"), Some("evomi")];
    let three_groups = [Some("evomi"), Some("decodo"), None];
    assert!(
        answered(503, one_group, 3).is_none(),
        "one group's seeds, other groups serving"
    );
    assert_eq!(
        answered(503, three_groups, 3).map(|f| f.message).as_deref(),
        Some("the site's own reply: status 503 through 3 exit groups"),
        "a seed of no group is a group of its own"
    );
    assert!(
        answered(503, one_group, 1).is_some(),
        "through the one group serving the site"
    );
    assert_eq!(
        answered(406, three_groups, 3).map(|f| f.message).as_deref(),
        Some("the site's own reply: status 406 through 3 exit groups")
    );
    assert!(
        answered(200, three_groups, 3).is_some(),
        "a page sent home through three groups"
    );
}

#[test]
fn a_warm_route_whose_page_was_gone_is_held_as_gone() {
    let mut warm = step(0, heavy_a(), Some("isp-1"));
    warm.route = nr_shared::model::Route::Warm {
        instance: "heavy-a-1".into(),
    };
    let gone = course(&read(
        vec![warm],
        &[(0, failure(FailureReason::NoParkedPage))],
    ));
    assert_eq!(gone.warm_gone, [(heavy_a(), Some("isp-1".to_string()))]);
    assert!(gone.kinds_left_out.is_empty());
    assert!(gone.avoided_exits.is_empty());
    assert!(gone.refusals.is_empty() && gone.ends.is_none());
}

/// A cached route whose stored page was gone leaves the cached route out for the rest of the task,
/// counting nothing else.
#[test]
fn a_cached_route_whose_page_was_gone_is_held_as_gone() {
    let mut cached = step(0, heavy_a(), None);
    cached.route = nr_shared::model::Route::Cached {
        step: nr_shared::model::ServedFrom {
            task_id: uuid::Uuid::from_u128(70),
            step_id: 0,
            fetched_at_ms: 0,
        },
    };
    let gone = course(&read(
        vec![cached],
        &[(0, failure(FailureReason::NoStoredPage))],
    ));
    assert!(gone.cached_gone);
    assert!(gone.warm_gone.is_empty() && gone.kinds_left_out.is_empty());
    assert!(gone.avoided_exits.is_empty());
    assert!(gone.refusals.is_empty() && gone.ends.is_none());
}

fn on_ladder() -> Ladder {
    Ladder(vec![light_a(), heavy_a(), heavy_b()])
}

/// What the ended routes of `task` showed.
fn course_of(task: &TaskSnapshot) -> Course {
    Course::of(&ended(task), 2)
}

#[test]
fn the_highest_new_visitor_or_warm_route_the_site_refused_on_the_task_is_climbed_from() {
    let mut carrying = step(3, heavy_b(), Some("isp-1"));
    carrying.route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_b(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let task = read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, heavy_a(), Some("isp-1")),
            step(2, heavy_a(), Some("isp-2")),
            carrying,
        ],
        &[
            (0, failure(FailureReason::Captcha)),
            (1, failure(FailureReason::Blocked)),
            (2, Failure::new(FailureReason::Timeout, "slow")),
            (3, failure(FailureReason::Blocked)),
        ],
    );
    let course = course_of(&task);
    assert_eq!(
        refused(&course, &on_ladder()),
        Some(Refused {
            scraper: heavy_a(),
            state: State::New,
            rung: 1,
        }),
        "the highest on the task, whatever ended last; the session's refusal is the session's"
    );
    assert_eq!(
        refused(&course, &Ladder(vec![light_a()])),
        Some(Refused {
            scraper: light_a(),
            state: State::New,
            rung: 0,
        }),
        "a kind the ladder does not list climbs nothing"
    );
    let faults = read(
        vec![step(0, light_a(), None), step(1, light_a(), None)],
        &[
            (0, failure(FailureReason::RateLimited)),
            (1, Failure::new(FailureReason::Timeout, "slow")),
        ],
    );
    assert_eq!(
        refused(&course_of(&faults), &on_ladder()),
        None,
        "a slowed exit and no answer are no refusal"
    );
}

#[test]
fn a_refusal_climbs_to_the_highest_with_a_free_place_else_the_next_down_else_waits() {
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ]);
    let from = |rung| Refused {
        scraper: kinds_name(rung),
        state: State::New,
        rung,
    };
    let climbed_to = |kinds: &[Kind], refused: &Refused| {
        let routes = all(kinds, &[], Exits::Direct, &Learned::default());
        let refs: Vec<&Route<'_>> = routes.iter().collect();
        climb(&refs, refused, &Course::default()).map(|c| {
            let words = c.because(refused, "...");
            (c.to.scraper.to_string(), words)
        })
    };
    let (to, why) = climbed_to(&kinds, &from(0)).unwrap();
    assert_eq!(to, "heavy-b");
    assert_eq!(
        why,
        "the site refused light-a (new): the highest kind above it on the ladder with a free place, ..."
    );
    kinds[2].full = true;
    let (to, why) = climbed_to(&kinds, &from(0)).unwrap();
    assert_eq!(to, "heavy-a", "the highest has no free place");
    assert!(why.contains("heavy-b, the highest kind above it"), "{why}");
    kinds[1].full = true;
    let (to, why) = climbed_to(&kinds, &from(0)).unwrap();
    assert_eq!(to, "heavy-b", "none above has one: the highest waits");
    assert!(why.contains("which waits for its place"), "{why}");
}

fn kinds_name(rung: usize) -> ScraperKind {
    on_ladder().0[rung].clone()
}

/// light-a, heavy-a and heavy-b on the ladder, with a free place each.
fn three() -> [Kind; 3] {
    ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ])
}

/// A course where the site refused `kind` (new) through each of `exits`.
fn refused_through(kind: &ScraperKind, exits: &[&str]) -> Course {
    let refusals = exits.iter().map(|exit| RouteId {
        scraper: kind.clone(),
        state: State::New,
        exit: Some((*exit).into()),
        session: None,
    });
    Course {
        refusals: refusals.collect(),
        ..Course::default()
    }
}

/// The routes the climb from `refused` takes over two seeds, by what `course` showed.
fn taken(refused: &Refused, course: &Course) -> Option<(Vec<(String, String)>, String)> {
    let kinds = three();
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let routes = all(&kinds, &seeds, Exits::Any, &Learned::default());
    let refs: Vec<&Route<'_>> = routes.iter().collect();
    let climbed = climb(&refs, refused, course)?;
    let taken = refs
        .iter()
        .filter(|r| climbed.takes(r, course))
        .map(|r| {
            (
                r.kind.scraper.to_string(),
                r.exit_id().unwrap_or("").to_string(),
            )
        })
        .collect();
    Some((taken, climbed.because(refused, "...")))
}

fn new_visitor(kind: ScraperKind, rung: usize) -> Refused {
    Refused {
        scraper: kind,
        state: State::New,
        rung,
    }
}

#[test]
fn the_top_refused_through_one_exit_goes_again_through_another() {
    let top = new_visitor(heavy_b(), 2);
    let (taken, why) = taken(&top, &refused_through(&heavy_b(), &["isp-1"])).unwrap();
    assert_eq!(taken, [("heavy-b".to_string(), "isp-2".to_string())]);
    assert_eq!(
        why,
        "the site refused heavy-b (new): no kind above it on the ladder is left; the same kind, \
         through an exit none of its routes was refused through, ..."
    );
}

#[test]
fn the_top_refused_through_every_exit_has_no_route() {
    let top = new_visitor(heavy_b(), 2);
    let everywhere = refused_through(&heavy_b(), &["isp-1", "isp-2"]);
    assert!(taken(&top, &everywhere).is_none(), "nothing above it");
    let mut warm = refused_through(&heavy_b(), &["isp-1"]);
    let warm_route = RouteId {
        scraper: heavy_b(),
        state: State::Warm,
        exit: Some("isp-2".into()),
        session: None,
    };
    warm.refusals.push(warm_route);
    assert!(
        taken(&top, &warm).is_none(),
        "a warm route refused through an exit counts it in every state"
    );
}

#[test]
fn a_kind_above_still_left_climbs_as_before() {
    let below = new_visitor(heavy_a(), 1);
    let everywhere = refused_through(&heavy_a(), &["isp-1", "isp-2"]);
    let (taken, why) = taken(&below, &everywhere).unwrap();
    assert_eq!(
        taken,
        [
            ("heavy-b".to_string(), "isp-1".to_string()),
            ("heavy-b".to_string(), "isp-2".to_string())
        ],
        "the kind above, through every exit"
    );
    assert_eq!(
        why,
        "the site refused heavy-a (new): the highest kind above it on the ladder with a free \
         place, ..."
    );
}
